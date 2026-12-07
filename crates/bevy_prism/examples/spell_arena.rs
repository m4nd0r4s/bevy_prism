//! **Spell arena** (prism-cdw.7): three casters on a circular stone arena at night trade spells in a loop. Every
//! spell is a `.vfx.ron` asset (`assets/vfx/spells/`) with hot reload; the code only moves the projectiles and
//! listens. Original art, all of it procedural.
//!
//! - **A projectile** (`ember_bolt`, `frost_lance`, `void_orb`, all inheriting `bolt.vfx.ron`): a glowing head
//!   (soft HDR discs), a **ribbon trail** that frays in a curl noise, motes it sheds, a light that rides with it
//!   and **stretched shards** on its head. The `VfxPlayer` sits on the projectile entity; the example flies it
//!   along an arc and writes its velocity into the effect's `dir` parameter every frame.
//! - **Hit detection on the GPU.** The shards are the projectile's head *and* its collision test: the module
//!   says `collide = Colliders` and the emitter collides only with the shield layer, where each caster has a
//!   `ParticleCollider::sphere`. A shard that touches a shield writes a **typed GPU event** (`SpellHit`: speed,
//!   which shield, which projectile) from its `on_collide` hook and dies. The event reaches Bevy about two
//!   frames later as a `ParticleEvent<SpellHit>` message; **that message is what the game reacts to**.
//! - **The impact** (`ember_impact`, `frost_impact`, `void_impact`, inheriting `impact.vfx.ron`), played where the
//!   shard hit: a flare, **stretched sparks** that **collide with the arena** (the stone floor and the pillars are
//!   colliders on another layer) and skip across it, a **sub-emitter** that leaves two embers where each spark
//!   dies, and tracks: a **light** (sharp rise, slow fall), a shockwave shell, a **scorch decal** on the stone,
//!   **camera shake** and an event for the game's audio.
//! - **The shield** (`materials/spell/shield.pgraph`, a **graph material**): a Fresnel rim and shimmering Voronoi
//!   cell walls; a `dissolve` **`Param`** that the example drives from the hits (each message kicks the shield's
//!   energy, the param follows it up fast and down slowly) eats it away from the point of impact first, with a
//!   glowing edge, and a `hit` Param (where, and how long ago) runs a ring of light over the cells.
//! - **The arena** (`materials/arena_floor.wesl`): radial flagstones, inlaid runes, a sigil under each caster
//!   and a ring of light over the stone from every impact (the example hands the material the last three hits).
//!
//! The loop is 10 s: six spells, the first at 1 s and the last landing before 8 s, so the arena is quiet at both
//! ends. Keys 1, 2 and 3 cast from a caster by hand (Shift: at the other target).
//!
//! Check (`PRISM_EXIT_AFTER=1200`, fixed 1/60 s step): five spells (three isolated, two overlapping), then
//! 1. **projectiles hit**: every projectile launched produces a `SpellHit` from the GPU, on the right shield, and
//!    none misses;
//! 2. **events are delivered, none lost**: the rings' counters (`written == delivered`, `lost == 0`) and the
//!    messages that reached Bevy agree;
//! 3. **the light flash rises and decays**: the strongest light in the scene around each of the three isolated
//!    impacts (before, the peak and when it came, when it fell to a quarter, a second and a half later);
//! 4. **the shield's dissolve Param follows the hits**: before each hit it is at rest, it rises within a few
//!    frames of the event and it is back at rest later; and each shield's rises match its hits;
//! 5. **a hot reload of one spell file applies**: a copy of a looping effect is rewritten while it plays (the
//!    spawn rate five times higher), reloaded, and the live player spawns at the new rate without restarting;
//!
//! and it reports the timing (flight, event latency, the light's and the shield's rise and decay).
//!
//!   cargo run --release -p bevy_prism --example spell_arena
//!   PRISM_EXIT_AFTER=1200 cargo run -p bevy_prism --example spell_arena   # exits and prints PASS
//!   scripts/record.sh spell_arena
use std::collections::HashSet;
use std::f32::consts::TAU;
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::camera::Hdr;
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, RecordClock, RecordPreset,
    fixed_step_under_check,
};
use bevy_prism::particles::{ParticleEvent, ParticleLayers};
use bevy_prism::prelude::*;

#[path = "support/look.rs"]
mod look;
#[path = "support/shapes.rs"]
mod shapes;

// ---------------------------------------------------------------------------------------------
// The particle modules (the effects' only Rust: their parameters are in the `.vfx.ron` files)
// ---------------------------------------------------------------------------------------------

/// What a shard writes when it touches a shield.
#[gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SpellHit {
    /// Speed along the shield's normal (m/s).
    speed: f32,
    /// The collider's tag: `TAG_SHIELD + the caster's index`.
    tag: u32,
    /// The projectile (the instance's `user`).
    projectile: u32,
}

/// The shards on a projectile's head: its stretched streaks and its hit detection.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(
    name = "spell_bolt",
    shader = "vfx/spell_bolt.wesl",
    capacity = 512,
    collide = Colliders,
    on_collide,
    events(SpellHit, capacity = 1024)
)]
struct SpellBolt {
    #[param]
    radius: f32,
    #[param]
    lead: f32,
    #[param]
    spread: f32,
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[param]
    glow: f32,
    #[gradient]
    heat: ParticleGradient,
}

/// The projectile's glow: soft HDR discs along its path.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_core", shader = "vfx/spell_core.wesl", capacity = 256)]
struct SpellCore {
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[param]
    glow: f32,
    #[param]
    white: f32,
}

/// The points of a trail's ribbon.
#[derive(ParticleLayout, Clone, Copy)]
struct SpellPoint {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(ribbon_id)]
    trail: u32,
    #[particle(ribbon_order)]
    seq: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_trail", layout = SpellPoint, shader = "vfx/spell_trail.wesl", capacity = 768)]
struct SpellTrail {
    #[param]
    life: f32,
    #[param]
    width: f32,
    #[param]
    swirl: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    fade: ParticleGradient,
}

/// Motes a projectile sheds.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_mote", shader = "vfx/spell_mote.wesl", capacity = 512)]
struct SpellMote {
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[param]
    speed: f32,
    #[param]
    rise: f32,
    #[gradient]
    fade: ParticleGradient,
}

/// The hot-reload check's emitter: a steady stream of soft discs (nothing else uses this module, so its
/// counters are the copy's alone).
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_hot", shader = "vfx/spell_hot.wesl", capacity = 512)]
struct SpellHot {
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[param]
    speed: f32,
    #[param]
    rise: f32,
    #[gradient]
    fade: ParticleGradient,
}

/// The sparks of an impact: stretched streaks that collide with the arena.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_sparks", shader = "vfx/spell_sparks.wesl", capacity = 512, collide = Colliders)]
struct SpellSparks {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[param]
    drag: f32,
    #[param]
    glow: f32,
    #[gradient]
    heat: ParticleGradient,
}

/// The sub-emitter of the sparks: embers where each one died.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_embers", shader = "vfx/spell_embers.wesl", capacity = 1024)]
struct SpellEmbers {
    #[param]
    speed: f32,
    #[param]
    rise: f32,
    #[param]
    life: f32,
    #[param]
    size: f32,
    #[param]
    glow: f32,
    #[gradient]
    fade: ParticleGradient,
}

/// The flash of an impact.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(name = "spell_flare", shader = "vfx/spell_flare.wesl", capacity = 16)]
struct SpellFlare {
    #[param]
    size: f32,
    #[param]
    life: f32,
    #[param]
    drift: f32,
    #[param]
    intensity: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    glow: ParticleGradient,
}

/// The stone of the arena (`assets/materials/arena_floor.wesl`).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
#[material(shader = "materials/arena_floor.wesl", name = "arena_floor")]
struct ArenaFloor {
    #[param]
    stone_a: LinearRgba,
    #[param]
    stone_b: LinearRgba,
    /// `x` radius, `y` rune glow, `z` wetness.
    #[param]
    arena: Vec4,
    #[param]
    sigil0: Vec4,
    #[param]
    sigil1: Vec4,
    #[param]
    sigil2: Vec4,
    #[param]
    tone0: LinearRgba,
    #[param]
    tone1: LinearRgba,
    #[param]
    tone2: LinearRgba,
    #[param]
    pulse0: Vec4,
    #[param]
    pulse1: Vec4,
    #[param]
    pulse2: Vec4,
    #[param]
    pcol0: LinearRgba,
    #[param]
    pcol1: LinearRgba,
    #[param]
    pcol2: LinearRgba,
}

// ---------------------------------------------------------------------------------------------
// The arena
// ---------------------------------------------------------------------------------------------

const FRAME: f32 = 1.0 / 60.0;
const LOOP: f32 = 10.0;
const ARENA_R: f32 = 9.4;
const SHIELD_R: f32 = 1.55;
const SHIELD_Y: f32 = 1.15;
const CASTER_R: f32 = 5.2;
/// Collider tags: what a hook or an event can say a particle touched.
const TAG_FLOOR: u32 = 1;
const TAG_PILLAR: u32 = 2;
const TAG_SHIELD: u32 = 10;
/// Collider layers (`collide_layers` in the `.vfx.ron`: 1 = the arena, 2 = the shields).
const LAYER_ARENA: u32 = 0;
const LAYER_SHIELD: u32 = 1;

const TONES: [LinearRgba; 3] = [
    LinearRgba::new(1.0, 0.34, 0.05, 1.0),
    LinearRgba::new(0.1, 0.55, 1.0, 1.0),
    LinearRgba::new(0.62, 0.15, 1.0, 1.0),
];

/// One spell: the files, and how its projectile flies.
struct Spell {
    name: &'static str,
    bolt: &'static str,
    impact: &'static str,
    /// Meters a second.
    speed: f32,
    /// Height of the arc (m), and the sideways wobble (m).
    arc: f32,
    wobble: f32,
}

const SPELLS: [Spell; 3] = [
    Spell {
        name: "Ember Bolt",
        bolt: "vfx/spells/ember_bolt.vfx.ron",
        impact: "vfx/spells/ember_impact.vfx.ron",
        speed: 9.5,
        arc: 1.5,
        wobble: 0.0,
    },
    Spell {
        name: "Frost Lance",
        bolt: "vfx/spells/frost_lance.vfx.ron",
        impact: "vfx/spells/frost_impact.vfx.ron",
        speed: 17.0,
        arc: 0.0,
        wobble: 0.0,
    },
    Spell {
        name: "Void Orb",
        bolt: "vfx/spells/void_orb.vfx.ron",
        impact: "vfx/spells/void_impact.vfx.ron",
        speed: 6.5,
        arc: 0.4,
        wobble: 0.9,
    },
];

/// Where caster `i` stands: a triangle, two near the camera and one far.
fn home(i: usize) -> Vec3 {
    let a = [150.0f32, 30.0, -90.0][i].to_radians();
    Vec3::new(CASTER_R * a.cos(), 0.0, CASTER_R * a.sin())
}

/// The duel of the loop: `(time, from, to)`; the spells land before 8 s.
const DUEL: [(f32, usize, usize); 6] =
    [(1.0, 0, 1), (2.4, 1, 2), (3.6, 2, 0), (4.9, 0, 2), (5.4, 1, 0), (6.3, 2, 1)];

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Interactive: the duel repeats until you cast by hand.
    Free,
    /// `PRISM_RECORD`: the duel at the recording clock.
    Record,
    /// `PRISM_EXIT_AFTER`: the check's own schedule.
    Check,
}

#[derive(Component)]
struct Caster {
    index: usize,
    /// 1 right after a cast, decaying: the orb swells and the halos spin up.
    cast: f32,
}

#[derive(Component)]
struct Orb;

#[derive(Component)]
struct Halo {
    speed: f32,
}

#[derive(Component)]
struct Head {
    index: usize,
}

/// A shield's state: the dissolve follows the energy the hits gave it.
#[derive(Component)]
struct Shield {
    index: usize,
    energy: f32,
    shown: f32,
    hit: Vec3,
    age: f32,
}

#[derive(Component)]
struct Projectile {
    id: u32,
    spell: usize,
    start: Vec3,
    end: Vec3,
    age: f32,
    duration: f32,
    landed: bool,
    /// Whether the projectile has been inside the shield's radius yet (the CPU's own count).
    reached: bool,
}

#[derive(Resource)]
struct Spells {
    bolts: [Handle<Vfx>; 3],
    impacts: [Handle<Vfx>; 3],
    shields: [Handle<DynamicSurfaceMaterial>; 3],
    floor: Handle<ArenaFloor>,
}

/// The last three impacts, for the stone.
#[derive(Resource, Default)]
struct Pulses {
    slots: [Vec4; 3],
    colors: [LinearRgba; 3],
    next: usize,
}

/// Everything the check reads.
#[derive(Resource, Default)]
struct Log {
    frame: u32,
    next_id: u32,
    /// `(id, launch frame, from, to)`.
    launched: Vec<(u32, u32, usize, usize)>,
    landed: HashSet<u32>,
    /// Per projectile: the frame its first event arrived, the frame the GPU wrote it in, the shield.
    first_event: Vec<(u32, u32, u32, usize)>,
    /// `(id, frame)` the CPU saw a projectile inside a shield's radius.
    reached: Vec<(u32, u32)>,
    messages: u32,
    missed: u32,
    /// Per frame: the strongest visible light, and each shield's `dissolve`.
    light: Vec<f32>,
    shown: [Vec<f32>; 3],
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_ARENA_FREE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — spell_arena".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        DynamicSurfaceMaterialPlugin,
        PrismExamplePlugin,
    ))
    .add_surface_material::<look::SkyDome>()
    .add_surface_material::<ArenaFloor>()
    .add_vfx_module_data::<SpellBolt>()
    .add_vfx_module_data::<SpellCore>()
    .add_vfx_module_data::<SpellTrail>()
    .add_vfx_module_data::<SpellMote>()
    .add_vfx_module_data::<SpellHot>()
    .add_vfx_module_data::<SpellSparks>()
    .add_vfx_module_data::<SpellEmbers>()
    .add_vfx_module_data::<SpellFlare>()
    .insert_resource(mode)
    .insert_resource(ClearColor(Color::srgb(0.008, 0.01, 0.018)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.4, 0.5, 0.9),
        brightness: 55.0,
        ..default()
    })
    .insert_resource(VfxQuality::from_level(QualityLevel::High))
    .init_resource::<Pulses>()
    .init_resource::<Log>()
    .insert_resource(record_preset())
    .add_systems(Startup, setup)
    .add_systems(
        Update,
        (schedule, fly, react, tick_shields, tick_casters, camera_path, look::sky_follow, record)
            .chain(),
    );
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

/// A torus from its ring radius and its tube radius (`Torus::new` takes the inner and outer radii).
fn ring(major: f32, minor: f32) -> Torus {
    Torus::new(major - minor, major + minor)
}

/// A surface of revolution around Y from `(radius, y)` points, for the robes.
fn lathe(profile: &[(f32, f32)], segments: u32) -> Mesh {
    let (mut pos, mut nor, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    let n = profile.len();
    for (i, &(r, y)) in profile.iter().enumerate() {
        let (r0, y0) = profile[i.saturating_sub(1)];
        let (r1, y1) = profile[(i + 1).min(n - 1)];
        let (dr, dy) = (r1 - r0, y1 - y0);
        let len = (dr * dr + dy * dy).sqrt().max(1e-6);
        let (nr, ny) = (dy / len, -dr / len);
        for s in 0..=segments {
            let a = s as f32 / segments as f32 * TAU;
            let (sa, ca) = a.sin_cos();
            pos.push([r * ca, y, r * sa]);
            nor.push([nr * ca, ny, nr * sa]);
            uv.push([s as f32 / segments as f32, i as f32 / (n - 1) as f32]);
        }
    }
    for i in 0..n as u32 - 1 {
        for s in 0..segments {
            let a = i * (segments + 1) + s;
            let b = a + segments + 1;
            idx.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nor)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut floors: ResMut<Assets<ArenaFloor>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    look::spawn_sky(&mut commands, &mut meshes, &mut skies, look::SkyDome::night());

    // The stone, and the dark ground around it.
    let floor = floors.add(ArenaFloor {
        stone_a: LinearRgba::rgb(0.035, 0.04, 0.06),
        stone_b: LinearRgba::rgb(0.09, 0.095, 0.13),
        arena: Vec4::new(ARENA_R, 1.0, 0.35, 0.0),
        sigil0: Vec4::new(home(0).x, home(0).z, 0.0, 0.0),
        sigil1: Vec4::new(home(1).x, home(1).z, 0.0, 0.0),
        sigil2: Vec4::new(home(2).x, home(2).z, 0.0, 0.0),
        tone0: TONES[0],
        tone1: TONES[1],
        tone2: TONES[2],
        pulse0: Vec4::new(0.0, 0.0, 99.0, 0.0),
        pulse1: Vec4::new(0.0, 0.0, 99.0, 0.0),
        pulse2: Vec4::new(0.0, 0.0, 99.0, 0.0),
        pcol0: LinearRgba::BLACK,
        pcol1: LinearRgba::BLACK,
        pcol2: LinearRgba::BLACK,
    });
    commands.spawn((
        Mesh3d(meshes.add(Circle::new(ARENA_R))),
        MeshMaterial3d(floor.clone()),
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(240.0, 240.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.012, 0.015, 0.024),
            perceptual_roughness: 0.95,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.03, 0.0),
    ));
    // A low rim around the stone, and pillars with a crystal on each.
    let metal = standard.add(StandardMaterial {
        base_color: Color::srgb(0.03, 0.035, 0.05),
        metallic: 0.8,
        perceptual_roughness: 0.4,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(ring(ARENA_R + 0.1, 0.16))),
        MeshMaterial3d(metal.clone()),
        Transform::from_xyz(0.0, 0.05, 0.0),
    ));
    let pillar = meshes.add(Cuboid::new(0.9, 4.0, 0.9));
    for k in 0..16 {
        let a = TAU * (k as f32 + 0.5) / 16.0;
        // Only the far half: the near half would stand between the camera and the arena.
        if a.sin() > 0.15 {
            continue;
        }
        let p = Vec3::new(a.cos(), 0.0, a.sin()) * (ARENA_R + 1.0);
        let tone = TONES[k % 3];
        commands.spawn((
            Mesh3d(pillar.clone()),
            MeshMaterial3d(metal.clone()),
            Transform::from_translation(p + Vec3::Y * 2.0).with_rotation(Quat::from_rotation_y(-a)),
            ParticleCollider::cuboid(Vec3::new(0.45, 2.0, 0.45))
                .with_tag(TAG_PILLAR)
                .on_layers(ParticleLayers::layer(LAYER_ARENA)),
        ));
        // A strip of light down the face that looks at the arena.
        commands.spawn((
            Mesh3d(meshes.add(Cuboid::new(0.07, 3.2, 0.07))),
            MeshMaterial3d(standard.add(StandardMaterial {
                base_color: Color::BLACK,
                emissive: tone * 1.4,
                ..default()
            })),
            Transform::from_translation(p * (1.0 - 0.5 / p.length()) + Vec3::Y * 2.1),
        ));
        commands.spawn((
            Mesh3d(meshes.add(shapes::crystal(0.34, k as f32 * 1.7))),
            MeshMaterial3d(standard.add(StandardMaterial {
                base_color: Color::BLACK,
                emissive: tone * 2.6,
                ..default()
            })),
            Transform::from_translation(p + Vec3::Y * 4.6),
        ));
    }
    // The floor is a collider too: a plane, on the arena's layer.
    commands.spawn((
        ParticleCollider::plane().with_tag(TAG_FLOOR).on_layers(ParticleLayers::layer(LAYER_ARENA)),
        Transform::IDENTITY,
    ));

    // The casters, their shields and the shield colliders.
    let shield_materials = ["ember", "frost", "void"].map(|n| {
        server.load::<DynamicSurfaceMaterial>(format!("materials/spell/shield_{n}.mat.ron"))
    });
    let shield_mesh = meshes.add(Sphere::new(SHIELD_R).mesh().uv(64, 32));
    for (i, material) in shield_materials.iter().enumerate() {
        spawn_caster(&mut commands, &mut meshes, &mut standard, i);
        let c = home(i) + Vec3::Y * SHIELD_Y;
        commands.spawn((
            Shield { index: i, energy: 0.0, shown: 0.0, hit: c, age: 99.0 },
            Mesh3d(shield_mesh.clone()),
            DynamicMaterial3d(material.clone()),
            Transform::from_translation(c),
            bevy::light::NotShadowCaster,
            ParticleCollider::sphere(SHIELD_R)
                .with_tag(TAG_SHIELD + i as u32)
                .on_layers(ParticleLayers::layer(LAYER_SHIELD)),
        ));
    }

    // The moon.
    commands.spawn((
        DirectionalLight {
            illuminance: 2600.0,
            color: Color::srgb(0.55, 0.68, 1.0),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(7.0, 9.0, -6.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 40.0, ..default() }.build(),
    ));
    commands.insert_resource(Spells {
        bolts: SPELLS.map(|s| server.load(s.bolt)),
        impacts: SPELLS.map(|s| server.load(s.impact)),
        shields: shield_materials,
        floor,
    });
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 38f32.to_radians(), ..default() }),
        camera_pose(0.0, LOOP),
        Msaa::Off,
        Hdr,
        Bloom { intensity: 0.3, ..Bloom::NATURAL },
        DepthPrepass,
        CameraShake::default(),
        DistanceFog {
            color: Color::srgb(0.014, 0.022, 0.045),
            falloff: FogFalloff::Exponential { density: 0.018 },
            ..default()
        },
    ));
}

/// A robed figure with a floating crystal for a head, halos and an orb in its hand.
fn spawn_caster(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    standard: &mut Assets<StandardMaterial>,
    i: usize,
) {
    let tone = TONES[i];
    let (width, height) = [(1.05, 0.95), (0.85, 1.18), (1.12, 1.02)][i];
    let robe_color = [
        Color::srgb(0.2, 0.08, 0.05),
        Color::srgb(0.07, 0.14, 0.22),
        Color::srgb(0.14, 0.07, 0.24),
    ][i];
    let profile: Vec<(f32, f32)> = [
        (0.0, 0.0),
        (0.62, 0.0),
        (0.58, 0.18),
        (0.44, 0.65),
        (0.3, 1.1),
        (0.27, 1.3),
        (0.36, 1.5),
        (0.3, 1.66),
        (0.12, 1.78),
        (0.0, 1.8),
    ]
    .iter()
    .map(|&(r, y)| (r * width, y * height))
    .collect();
    let robe = standard.add(StandardMaterial {
        base_color: robe_color,
        perceptual_roughness: 0.6,
        metallic: 0.1,
        emissive: tone * 0.07,
        ..default()
    });
    let glow = standard.add(StandardMaterial {
        base_color: Color::BLACK,
        emissive: tone * 3.2,
        ..default()
    });
    let at = home(i);
    let face = Transform::from_translation(at).looking_at(Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
    commands
        .spawn((
            Caster { index: i, cast: 0.0 },
            Visibility::default(),
            Transform::from_translation(at).with_rotation(face.rotation),
        ))
        .with_children(|c| {
            c.spawn((Mesh3d(meshes.add(lathe(&profile, 40))), MeshMaterial3d(robe.clone())));
            // A collar of three shards around the neck, a sash of light at the waist.
            for k in 0..3 {
                let a = TAU * k as f32 / 3.0 + i as f32;
                c.spawn((
                    Mesh3d(meshes.add(Cone::new(0.07, 0.42))),
                    MeshMaterial3d(glow.clone()),
                    Transform::from_xyz(
                        0.34 * a.cos() * width,
                        1.66 * height,
                        0.34 * a.sin() * width,
                    )
                    .with_rotation(
                        Quat::from_rotation_z(-a.cos() * 0.5)
                            * Quat::from_rotation_x(a.sin() * 0.5),
                    ),
                ));
            }
            c.spawn((
                Mesh3d(meshes.add(ring(0.33 * width, 0.018))),
                MeshMaterial3d(glow.clone()),
                Transform::from_xyz(0.0, 1.12 * height, 0.0),
            ));
            // The head: a crystal that floats and turns.
            c.spawn((
                Head { index: i },
                Mesh3d(meshes.add(shapes::crystal(0.3, 2.0 + i as f32 * 3.0))),
                MeshMaterial3d(glow.clone()),
                Transform::from_xyz(0.0, 2.2 * height, 0.0),
            ))
            .with_children(|h| {
                for (k, speed) in [(0, 1.1f32), (1, -1.7), (2, 2.3)].into_iter().take(1 + i) {
                    h.spawn((
                        Halo { speed },
                        Mesh3d(meshes.add(ring(0.5 + 0.12 * k as f32, 0.016))),
                        MeshMaterial3d(glow.clone()),
                        Transform::from_rotation(Quat::from_rotation_x(0.5 + 0.5 * k as f32)),
                    ));
                }
            });
            // The orb in the hand, and a light of its own color.
            c.spawn((
                Orb,
                Mesh3d(meshes.add(Sphere::new(0.12))),
                MeshMaterial3d(glow.clone()),
                Transform::from_xyz(0.5 * width, 1.25 * height, 0.38),
            ))
            .with_children(|o| {
                o.spawn((
                    PointLight {
                        color: Color::from(tone),
                        intensity: 9_000.0,
                        range: 6.0,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::default(),
                ));
            });
        });
}

fn camera_pose(t: f32, period: f32) -> Transform {
    let a = TAU * t / period.max(1e-3);
    let yaw = 0.3 * a.sin();
    let eye =
        Quat::from_rotation_y(yaw) * Vec3::new(0.0, 6.6 + 0.6 * a.cos(), 14.6 - 0.9 * a.cos());
    Transform::from_translation(eye).looking_at(Vec3::new(0.0, 1.5, 0.2), Vec3::Y)
}

fn record_preset() -> RecordPreset {
    RecordPreset::new(LOOP)
        .warmup(1.0)
        .xfade(1.0)
        .poster(0.2)
        .camera(|t, period, tf, _| *tf = camera_pose(t, period))
}

// ---------------------------------------------------------------------------------------------
// The duel
// ---------------------------------------------------------------------------------------------

/// What the check does: the frames (after the pipelines are ready) at which it casts, `(frame, from, to)`.
const CHECK_CASTS: [(u32, usize, usize); 5] =
    [(40, 0, 1), (200, 1, 2), (360, 2, 0), (560, 0, 2), (585, 1, 0)];

/// Starts the casts of the mode: the duel (looping) in `Free` and `Record`, nothing in `Check` (the check
/// starts its own); keys 1, 2 and 3 cast by hand.
#[allow(clippy::too_many_arguments)]
fn schedule(
    mut commands: Commands,
    mode: Res<Mode>,
    time: Res<Time>,
    rec: Res<RecordClock>,
    keys: Res<ButtonInput<KeyCode>>,
    spells: Res<Spells>,
    mut log: ResMut<Log>,
    mut casters: Query<&mut Caster>,
    mut last: Local<f32>,
    mut window: Single<&mut Window, With<bevy::window::PrimaryWindow>>,
) {
    log.frame += 1;
    let mut casts: Vec<(usize, usize)> = vec![];
    if matches!(*mode, Mode::Record | Mode::Free) {
        let t = match *mode {
            Mode::Record => rec.t,
            _ => Some(time.elapsed_secs() % LOOP),
        };
        if let Some(t) = t {
            for &(at, from, to) in &DUEL {
                if *last <= at && t > at {
                    casts.push((from, to));
                }
            }
            *last = t;
        } else {
            *last = -1.0;
        }
    }
    if *mode == Mode::Free {
        for (n, key) in [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3].into_iter().enumerate()
        {
            if keys.just_pressed(key) {
                let shift = keys.pressed(KeyCode::ShiftLeft);
                casts.push((n, (n + if shift { 2 } else { 1 }) % 3));
            }
        }
        let title = "Prism — spell_arena | the duel plays by itself; 1, 2, 3 cast from a caster (Shift: at the other)";
        if window.title != title {
            window.title = title.into();
        }
    }
    for (from, to) in casts {
        launch(&mut commands, &spells, &mut log, &mut casters, from, to);
    }
}

fn launch(
    commands: &mut Commands,
    spells: &Spells,
    log: &mut Log,
    casters: &mut Query<&mut Caster>,
    from: usize,
    to: usize,
) {
    let spell = from;
    let toward = (home(to) - home(from)).normalize();
    // The spell forms at the edge of the caster's own shield, so its shards never touch it.
    let start = home(from) + toward * (SHIELD_R + 0.55) + Vec3::Y * 1.45;
    let end = home(to) + Vec3::Y * SHIELD_Y;
    let id = log.next_id;
    log.next_id += 1;
    let duration = start.distance(end) / SPELLS[spell].speed;
    for mut c in casters {
        if c.index == from {
            c.cast = 1.0;
        }
    }
    log.launched.push((id, log.frame, from, to));
    commands.spawn((
        Projectile { id, spell, start, end, age: 0.0, duration, landed: false, reached: false },
        VfxPlayer::new(spells.bolts[spell].clone())
            .with_user(id)
            .despawn_when_finished()
            .with_param("dir", Vec4::new(toward.x, toward.y, toward.z, SPELLS[spell].speed)),
        Transform::from_translation(start),
    ));
}

fn path(p: &Projectile, u: f32) -> Vec3 {
    let s = &SPELLS[p.spell];
    let uc = u.clamp(0.0, 1.0);
    let line = p.end - p.start;
    let side = line.normalize().cross(Vec3::Y).normalize_or_zero();
    let ease = (uc * 4.0).min(1.0) * (1.0 - uc).min(0.3) / 0.3;
    p.start
        + line * u
        + Vec3::Y * s.arc * 4.0 * uc * (1.0 - uc)
        + side * s.wobble * (uc * TAU * 1.5).sin() * ease
}

/// Flies the projectiles: the transform, and the velocity the effect's shards ride on.
fn fly(
    mut commands: Commands,
    time: Res<Time>,
    mut log: ResMut<Log>,
    mut shots: Query<(Entity, &mut Projectile, &mut Transform, &mut VfxPlayer)>,
) {
    let dt = time.delta_secs();
    for (e, mut p, mut tf, mut player) in &mut shots {
        if p.landed {
            continue;
        }
        p.age += dt;
        let u = p.age / p.duration;
        tf.translation = path(&p, u);
        let du = 0.01;
        let v = (path(&p, u + du) - path(&p, u - du)) / (2.0 * du * p.duration);
        let speed = v.length();
        let d = v / speed.max(1e-3);
        player.set_named_param("dir", Vec4::new(d.x, d.y, d.z, speed));
        if !p.reached && tf.translation.distance(p.end) <= SHIELD_R {
            p.reached = true;
            let frame = log.frame;
            let id = p.id;
            log.reached.push((id, frame));
        }
        // No event after the shield was passed: a miss (never in the check).
        if u > 1.35 {
            p.landed = true;
            log.missed += 1;
            player.stop(StopMode::Graceful);
            commands.entity(e).insert(Name::new("missed"));
        }
    }
}

/// The game's answer to a hit: the GPU said a shard touched a shield, so the shield gives, the stone
/// pulses, the impact plays where it landed and the projectile ends.
#[allow(clippy::too_many_arguments)]
fn react(
    mut commands: Commands,
    mut events: MessageReader<ParticleEvent<SpellHit>>,
    spells: Res<Spells>,
    mut log: ResMut<Log>,
    mut pulses: ResMut<Pulses>,
    mut shields: Query<&mut Shield>,
    mut shots: Query<(&mut Projectile, &mut VfxPlayer)>,
) {
    for e in events.read() {
        log.messages += 1;
        let id = e.payload.projectile;
        if !log.landed.insert(id) {
            continue;
        }
        let shield_index = (e.payload.tag.saturating_sub(TAG_SHIELD) as usize).min(2);
        let mut spell = 0;
        for (mut p, mut player) in &mut shots {
            if p.id == id {
                p.landed = true;
                spell = p.spell;
                player.stop(StopMode::Graceful);
            }
        }
        let frame = log.frame;
        log.first_event.push((id, frame, e.frame, shield_index));
        for mut s in &mut shields {
            if s.index == shield_index {
                s.energy = (s.energy + 0.62).min(1.3);
                s.hit = e.position;
                s.age = 0.0;
            }
        }
        let centre = home(shield_index) + Vec3::Y * SHIELD_Y;
        let normal = (e.position - centre).normalize_or_zero();
        commands.spawn((
            VfxPlayer::new(spells.impacts[spell].clone())
                .despawn_when_finished()
                .with_param("normal", Vec4::new(normal.x, normal.y, normal.z, 0.0)),
            Transform::from_translation(e.position),
        ));
        let slot = pulses.next % 3;
        pulses.slots[slot] = Vec4::new(e.position.x, e.position.z, 0.0, 1.0);
        pulses.colors[slot] = TONES[shield_index];
        pulses.next += 1;
    }
}

/// Eases each shield's `dissolve` toward its energy (up fast, down slowly), ages the hit, and writes the
/// graph material's Params; the stone's pulses and sigils.
fn tick_shields(
    time: Res<Time>,
    spells: Res<Spells>,
    mut shields: Query<&mut Shield>,
    mut materials: ResMut<Assets<DynamicSurfaceMaterial>>,
    mut floors: ResMut<Assets<ArenaFloor>>,
    mut pulses: ResMut<Pulses>,
    casters: Query<&Caster>,
) {
    let dt = time.delta_secs();
    for mut s in &mut shields {
        s.age = (s.age + dt).min(99.0);
        s.energy *= (-1.25 * dt).exp();
        let target = s.energy.min(1.0);
        let k = if target > s.shown { 16.0 } else { 3.2 };
        s.shown += (target - s.shown) * (1.0 - (-k * dt).exp());
        if s.shown < 0.002 && s.energy < 0.002 {
            s.shown = 0.0;
        }
        if let Some(mut m) = materials.get_mut(&spells.shields[s.index]) {
            let _ = m.set("dissolve", s.shown);
            let _ = m.set("hit", Vec4::new(s.hit.x, s.hit.y, s.hit.z, s.age));
        }
    }
    for p in &mut pulses.slots {
        p.z = (p.z + dt).min(99.0);
    }
    if let Some(mut f) = floors.get_mut(&spells.floor) {
        f.pulse0 = pulses.slots[0];
        f.pulse1 = pulses.slots[1];
        f.pulse2 = pulses.slots[2];
        f.pcol0 = pulses.colors[0];
        f.pcol1 = pulses.colors[1];
        f.pcol2 = pulses.colors[2];
        for c in &casters {
            let at = home(c.index);
            let v = Vec4::new(at.x, at.z, 0.25 + 0.75 * c.cast, 0.0);
            match c.index {
                0 => f.sigil0 = v,
                1 => f.sigil1 = v,
                _ => f.sigil2 = v,
            }
        }
    }
}

type HeadOnly = (Without<Halo>, Without<Orb>);
type HaloOnly = (Without<Head>, Without<Orb>);
type OrbOnly = (With<Orb>, Without<Head>, Without<Halo>);

/// The casters' idle animation: the head floats and turns, the halos spin, the orb swells at a cast.
fn tick_casters(
    time: Res<Time>,
    mut casters: Query<&mut Caster>,
    mut heads: Query<(&Head, &mut Transform), HeadOnly>,
    mut halos: Query<(&Halo, &mut Transform), HaloOnly>,
    mut orbs: Query<(&ChildOf, &mut Transform), OrbOnly>,
) {
    let (dt, t) = (time.delta_secs(), time.elapsed_secs());
    for mut c in &mut casters {
        c.cast = (c.cast - 2.2 * dt).max(0.0);
    }
    for (h, mut tf) in &mut heads {
        let bob = 0.07 * (t * 1.6 + h.index as f32 * 2.0).sin();
        tf.translation.y = [2.2 * 0.95, 2.2 * 1.18, 2.2 * 1.02][h.index] + bob;
        tf.rotation = Quat::from_rotation_y(t * 0.6 + h.index as f32);
    }
    for (h, mut tf) in &mut halos {
        tf.rotation = Quat::from_rotation_y(t * h.speed) * Quat::from_rotation_x(0.9);
    }
    for (parent, mut tf) in &mut orbs {
        let cast = casters.get(parent.parent()).map_or(0.0, |c| c.cast);
        tf.scale = Vec3::splat(1.0 + 2.6 * cast);
    }
}

/// The camera at the loop's time (the recording's own camera path does this under `PRISM_RECORD`).
fn camera_path(
    mode: Res<Mode>,
    time: Res<Time>,
    mut camera: Single<&mut Transform, With<ExampleCaptureCamera>>,
) {
    if *mode == Mode::Free {
        **camera = camera_pose(time.elapsed_secs() % LOOP, LOOP);
    }
}

// ---------------------------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Run {
    warm: Vec<Entity>,
    hot_entity: Option<Entity>,
    ready: Option<u32>,
    hot: [Option<u32>; 4],
    hot_time: [Option<f32>; 2],
    result: Option<(bool, String)>,
}

const HOT_FILE: &str = "vfx/spells/hot_copy.vfx.ron";
const FAR: Vec3 = Vec3::new(70.0, 0.0, 70.0);

/// The text of the hot-reload copy: a looping `spell_hot` effect spawning `rate` discs a second, with a light.
fn hot_copy(rate: f32, light: &str) -> String {
    format!(
        r#"// spell_arena: a copy that the check rewrites while the example runs.
(
    duration: 100.0,
    params: {{ "color": Color(Rgba(1.0, 0.4, 0.1, 1.0)) }},
    emitters: {{
        "motes": (
            module: (
                type: "spell_hot",
                params: (
                    life: 1.0, size: 0.07, speed: 0.9, rise: 0.4,
                    fade: Keys([(0.0, Rgba(3.0, 3.0, 3.0, 1.0)), (1.0, Rgba(0.1, 0.1, 0.1, 0.0))]),
                ),
            ),
            capacity: 512, max_lifetime: 1.6, stats: true, bounds: None,
            spawn: [Rate(per_second: {rate})],
            render: Billboard(material: (type: "std_particle_material", blend: Additive, params: ( emissive_scale: 1.0 ))),
        ),
    }},
    tracks: {{ "glow": Light(intensity: Constant(60000.0), duration: 100.0, color: {light}, range: 6.0) }},
)"#
    )
}

fn assets_dir() -> std::path::PathBuf {
    let base = std::env::var_os("BEVY_ASSET_ROOT")
        .or_else(|| std::env::var_os("CARGO_MANIFEST_DIR"))
        .map_or_else(|| std::path::PathBuf::from("."), std::path::PathBuf::from);
    base.join("assets")
}

/// Removes the hot-reload copy when the example ends.
struct RemoveCopy;
impl Drop for RemoveCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(assets_dir().join(HOT_FILE));
    }
}

fn born(types: &ParticleTypes) -> Option<u32> {
    let ty = *types.types_of_module("spell_hot").first()?;
    types.counters(&ty).map(|c| c.born)
}

/// Records what the check reads every frame (the strongest light, each shield's dissolve) and runs the
/// check's script.
#[allow(clippy::too_many_arguments)]
fn record(
    mode: Res<Mode>,
    mut commands: Commands,
    server: Res<AssetServer>,
    spells: Res<Spells>,
    types: Res<ParticleTypes>,
    diag: Res<ParticleDiagnostics>,
    lights: Query<(&PointLight, &Visibility)>,
    shields: Query<&Shield>,
    players: Query<&VfxPlayer>,
    mut log: ResMut<Log>,
    mut check: ResMut<ExampleCheck>,
    mut casters: Query<&mut Caster>,
    mut run: Local<Run>,
    mut keep: Local<Option<RemoveCopy>>,
) {
    if *mode != Mode::Check {
        return;
    }
    let strongest = lights
        .iter()
        .filter(|(_, v)| **v != Visibility::Hidden)
        .map(|(l, _)| l.intensity)
        .fold(0.0, f32::max);
    log.light.push(strongest);
    let mut by_index = [0.0f32; 3];
    for s in &shields {
        by_index[s.index] = s.shown;
    }
    for (i, v) in by_index.into_iter().enumerate() {
        log.shown[i].push(v);
    }
    let f = log.frame;
    if let Some((ok, detail)) = &run.result {
        check.set(*ok, detail.clone());
        return;
    }
    // Frame 1: the hot copy is written before anything loads it, then it and a far-off cast of every spell
    // warm the pipelines up.
    if f == 1 {
        let _ =
            std::fs::write(assets_dir().join(HOT_FILE), hot_copy(20.0, "Rgba(1.0, 0.1, 0.1, 1.0)"));
        *keep = Some(RemoveCopy);
        let h: Handle<Vfx> = server.load(HOT_FILE);
        run.hot_entity = Some(
            commands.spawn((VfxPlayer::new(h), Transform::from_translation(FAR + Vec3::Y))).id(),
        );
        for k in 0..3 {
            let at = FAR + Vec3::new(8.0 * k as f32, 1.0, 10.0);
            run.warm.push(
                commands
                    .spawn((
                        VfxPlayer::new(spells.bolts[k].clone())
                            .with_param("dir", Vec4::new(1.0, 0.0, 0.0, 1.0)),
                        Transform::from_translation(at),
                    ))
                    .id(),
            );
            run.warm.push(
                commands
                    .spawn((
                        VfxPlayer::new(spells.impacts[k].clone()),
                        Transform::from_translation(at + Vec3::Z * 6.0),
                    ))
                    .id(),
            );
        }
    }
    let all_running = [
        "spell_bolt",
        "spell_core",
        "spell_trail",
        "spell_mote",
        "spell_hot",
        "spell_sparks",
        "spell_embers",
        "spell_flare",
    ]
    .iter()
    .all(|m| diag.types.iter().any(|t| t.name.contains(m) && t.dispatches > 0));
    if run.ready.is_none() && all_running && f > 3 {
        // A moment later, when the far-off effects have run and their lights have gone out.
        run.ready = Some(f + 150);
    }
    let Some(ready) = run.ready else { return };
    if f + 60 == ready {
        for e in run.warm.drain(..) {
            commands.entity(e).despawn();
        }
    }
    if f < ready {
        return;
    }
    let d = f - ready;
    // The casts of the check.
    for &(at, from, to) in &CHECK_CASTS {
        if d == at {
            launch(&mut commands, &spells, &mut log, &mut casters, from, to);
        }
    }
    // The hot-reload copy: 30-frame windows of its `born` counter before and after the rewrite.
    let time = run.hot_entity.and_then(|e| players.get(e).ok().map(|p| p.time()));
    match d {
        10 => {
            run.hot[0] = born(&types);
            run.hot_time[0] = time;
        }
        40 => run.hot[1] = born(&types),
        45 => {
            let _ = std::fs::write(
                assets_dir().join(HOT_FILE),
                hot_copy(100.0, "Rgba(0.1, 1.0, 0.1, 1.0)"),
            );
            server.reload(HOT_FILE);
        }
        60 => run.hot[2] = born(&types),
        90 => {
            run.hot[3] = born(&types);
            run.hot_time[1] = time;
        }
        _ => {}
    }
    if d < 860 {
        return;
    }
    let (ok, detail) = verdict(&log, &types, &run, ready);
    check.set(ok, detail.clone());
    run.result = Some((ok, detail));
}

fn peak(series: &[f32], from: usize, to: usize) -> (usize, f32) {
    let to = to.min(series.len());
    series[from.min(to)..to]
        .iter()
        .enumerate()
        .fold((from, 0.0), |(bi, bv), (i, &v)| if v > bv { (i + from, v) } else { (bi, bv) })
}

/// Reads the check's log and the counters, and builds the verdict and the timing report.
fn verdict(log: &Log, types: &ParticleTypes, run: &Run, ready: u32) -> (bool, String) {
    // 1. Projectiles hit: every one launched has a first event, on the shield it was aimed at.
    let launched = log.launched.len();
    let hit = log.first_event.len();
    let hits_ok = launched == CHECK_CASTS.len() && hit == launched && log.missed == 0;
    let targets_ok = log.launched.iter().all(|&(id, _, _, to)| {
        log.first_event.iter().any(|&(i, _, _, shield)| i == id && shield == to)
    });
    // 2. The rings' counters and the messages that arrived.
    let (mut written, mut delivered, mut lost) = (0u64, 0u64, 0u64);
    for ty in types.types_of_module("spell_bolt") {
        if let Some(s) = types.event_stats(&ty) {
            written += s.written;
            delivered += s.delivered;
            lost += s.lost;
        }
    }
    let events_ok =
        written > 0 && lost == 0 && delivered == written && u64::from(log.messages) == delivered;
    // The log has one entry per frame, the first frame being frame 1.
    let offset = |frame: u32| frame as usize - 1;
    // 3. The light, around each of the three isolated impacts.
    let mut flash = vec![];
    let mut light_ok = true;
    for &(id, _, _, _) in log.launched.iter().take(3) {
        let Some(&(_, ev, _, _)) = log.first_event.iter().find(|e| e.0 == id) else {
            light_ok = false;
            continue;
        };
        let at = offset(ev);
        let before = log.light[at.saturating_sub(20)..at.saturating_sub(2)]
            .iter()
            .copied()
            .fold(0.0, f32::max);
        let (pf, pv) = peak(&log.light, at, at + 24);
        let late = log.light[(at + 90).min(log.light.len() - 1)..(at + 100).min(log.light.len())]
            .iter()
            .copied()
            .fold(0.0, f32::max);
        // Frames from the peak to a quarter of it.
        let quarter = log.light[pf..].iter().position(|&v| v < 0.25 * pv).unwrap_or(999);
        light_ok &= pv >= 3.0 * before.max(10_000.0)
            && pv >= 300_000.0
            && pf - at <= 10
            && late <= 0.2 * pv;
        flash.push((before as u32, pv as u32, pf - at, quarter, late as u32));
    }
    // 4. The shield: at rest before, risen within a few frames, back at rest later.
    let mut shield_rows = vec![];
    let mut shield_ok = true;
    for &(id, _, _, _) in log.launched.iter().take(3) {
        let Some(&(_, ev, _, s)) = log.first_event.iter().find(|e| e.0 == id) else { continue };
        let at = offset(ev);
        let series = &log.shown[s];
        let before = series[at.saturating_sub(2)];
        let (pf, pv) = peak(series, at, at + 40);
        let rise = series[at..].iter().position(|&v| v >= 0.45).unwrap_or(999);
        let back = series[pf..].iter().position(|&v| v < 0.08).unwrap_or(999);
        shield_ok &= before < 0.03 && (0.45..=1.0).contains(&pv) && rise <= 16 && back < 240;
        shield_rows.push((s, before, pv, rise, pf - at, back));
    }
    // Every shield ended at rest, and the Param rose as often as it was hit.
    let hits_per_shield: Vec<usize> =
        (0..3).map(|s| log.first_event.iter().filter(|e| e.3 == s).count()).collect();
    let rises: Vec<usize> = (0..3)
        .map(|s| log.shown[s].windows(2).filter(|w| w[0] < 0.3 && w[1] >= 0.3).count())
        .collect();
    shield_ok &= log.shown.iter().all(|s| s.last().is_some_and(|&v| v < 0.05));
    // Two hits close together can merge into one rise, never the other way round.
    shield_ok &= rises.iter().zip(&hits_per_shield).all(|(r, h)| *r <= *h && (*h == 0 || *r >= 1));
    // 5. The hot reload: the spawn rate before and after, and the player's clock.
    let h = run.hot;
    let rates = h[1].zip(h[0]).zip(h[3].zip(h[2])).map(|((a1, a0), (b1, b0))| (a1 - a0, b1 - b0));
    let clock = run.hot_time[0].zip(run.hot_time[1]);
    let hot_ok =
        rates.is_some_and(|(a, b)| a >= 8 && b >= 3 * a) && clock.is_some_and(|(a, b)| b > a + 1.0);
    // Timing: flight (launch to event), and the event's arrival against the CPU's own count.
    let mut timing = vec![];
    for &(id, launch, from, to) in &log.launched {
        let ev = log.first_event.iter().find(|e| e.0 == id);
        let reached = log.reached.iter().find(|r| r.0 == id).map(|r| r.1);
        timing.push(format!(
            "{} {from}->{to}: event {:?} frames after the launch, {:?} frames after the projectile reached the shield",
            SPELLS[from].name,
            ev.map(|e| e.1 - launch),
            ev.zip(reached).map(|(e, r)| e.1 as i64 - r as i64)
        ));
    }
    let ok = hits_ok && targets_ok && events_ok && light_ok && shield_ok && hot_ok;
    (
        ok,
        format!(
            "projectiles launched/hit/missed: {launched}/{hit}/{} (right shield: {targets_ok}); events: {written} written, {delivered} \
             delivered, {lost} lost, {} messages; light (before, peak, frames to the peak, frames from it to a quarter, late) per isolated \
             impact: {flash:?}; shield dissolve (shield, before, peak, frames to .45, frames to the peak, frames from it to rest): {shield_rows:?}, \
             rises {rises:?} for hits {hits_per_shield:?}; hot reload: motes per 30 frames before and after the rewrite {rates:?}, the \
             player's clock {clock:?}; timing: [{}] (ready at frame {ready})",
            log.missed,
            log.messages,
            timing.join("; ")
        ),
    )
}
