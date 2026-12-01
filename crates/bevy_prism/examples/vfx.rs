//! Particles with `prism_particles` and `prism_vfx` (Phase 5, ported in VFX session V1): fireworks
//! with a sub-emitter, sparks that bounce off the scene through the prepass depth, and a smoke
//! plume.
//!
//! - `Rocket` (`assets/vfx/rocket.wesl`): rockets that leave in a narrow `shape::cone`, wobble in a
//!   `forces::curl_noise` field and die;
//! - `Burst` (`assets/vfx/burst.wesl`): `on_death_of(rockets, 160)` — 160 colored sparks
//!   spawn where each rocket dies, in the same frame, on a `shape::sphere`, with `forces::drag`,
//!   fall and bounce (`collide = Depth`); a `#[gradient]` takes them from white-hot to an ember and
//!   a `#[curve]` shrinks them;
//! - `Sparks` (`assets/vfx/sparks.wesl`): a grinder throwing sparks against the blocks (the
//!   emitter's rotation aims a `shape::cone`);
//! - `Smoke` (`assets/vfx/smoke.wesl`): a plume from the chimney, moved by curl noise and drawn by
//!   the built-in `StdParticleMaterial` (a flipbook generated in code, soft-faded against the
//!   depth).
//!
//! The rockets, bursts and sparks are drawn by the `Spark` `SurfaceMaterial` (billboards,
//! `assets/materials/vfx_spark.wesl`); all are sorted back to front on the GPU.
//!
//! Check (`PRISM_EXIT_AFTER`), via each effect's counters (`with_stats`), the §5.3 checks
//! of Phase 5 in a windowed scene (plus a plume that fills up): spawns of the rate emitters = rate × time (the ones requested
//! by the CPU up to the frame read, `VfxRuntime`), live rockets = spawned − dead (each one dies
//! at the end of its life), no inversions in draw order, no spark tunneling through the floor the
//! camera sees, a plausible live spark count and an exact sub-emitter (explosion spawns = 160 ×
//! rocket deaths).
//!
//!   cargo run -p bevy_prism --example vfx --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx   # exits and prints PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::particles::{Curve, Gradient};
use bevy_prism::prelude::*;
use bevy_prism::vfx::VfxRuntime;

/// Sparks per rocket.
const PER_ROCKET: u32 = 160;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/rocket.wesl", capacity = 256)]
struct Rocket {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/burst.wesl", capacity = 65_536, collide = Depth)]
struct Burst {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[param]
    drag: f32,
    /// Size multiplier over the life.
    #[curve]
    size_over_life: Curve<f32>,
    /// Multiplies the explosion's color (rgb, above 1 it burns white); a = alpha.
    #[gradient]
    glow: Gradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
struct Sparks {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[curve]
    size_over_life: Curve<f32>,
    /// Hot to cold: the spark's color and alpha.
    #[gradient]
    heat: Gradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/smoke.wesl", capacity = 2_048)]
struct Smoke {
    #[param]
    rise: f32,
    #[param]
    swirl: f32,
    /// Size over the life: puffs swell as they thin out.
    #[curve]
    size_over_life: Curve<f32>,
    /// Tint and alpha over the life.
    #[gradient]
    tone: Gradient,
}

/// Particle billboards (the same material as the `particles` example).
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/vfx_spark.wesl",
    model = Unlit,
    blend = AlphaBlend,
    prepass = false,
    shadows = false,
    depth_write = false
)]
struct Spark {
    #[param]
    intensity: f32,
    #[storage(read)]
    instances: GpuBuffer<InstanceTransform>,
}

impl ParticleMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }
}

#[derive(Component)]
enum Role {
    Rockets,
    Explosions,
    Grinder,
    Smoke,
}

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: rockets die (rate × time, lifetimes) at the
    // same frame at 60 or 240 fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — vfx (fireworks and sparks)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(ClearColor(Color::srgb(0.02, 0.025, 0.05)))
    .add_vfx_module::<Rocket>()
    .add_vfx_module::<Burst>()
    .add_vfx_module::<Sparks>()
    .add_vfx_module::<Smoke>()
    .add_surface_material::<Spark>()
    .add_systems(Startup, (setup, scene))
    .add_systems(Update, verify)
    .run()
}

/// A 4×4 flipbook of one smoke puff swelling and thinning out, made of value noise: the texture
/// of the plume is generated here, so the example ships no art.
fn smoke_flipbook() -> Image {
    const CELL: u32 = 32;
    const GRID: u32 = 4;
    let hash = |x: i32, y: i32| {
        let h = (x as u32).wrapping_mul(0x27d4_eb2f) ^ (y as u32).wrapping_mul(0x1656_67b1);
        let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        (h ^ (h >> 12)) as f32 / u32::MAX as f32
    };
    let noise = |p: Vec2| {
        let (i, f) = (p.floor(), p - p.floor());
        let f = f * f * (3.0 - 2.0 * f);
        let at = |dx: i32, dy: i32| hash(i.x as i32 + dx, i.y as i32 + dy);
        at(0, 0).lerp(at(1, 0), f.x).lerp(at(0, 1).lerp(at(1, 1), f.x), f.y)
    };
    let mut data = Vec::new();
    for y in 0..GRID * CELL {
        for x in 0..GRID * CELL {
            let (frame, cell) = ((y / CELL) * GRID + x / CELL, UVec2::new(x % CELL, y % CELL));
            let t = frame as f32 / (GRID * GRID - 1) as f32;
            let uv = (cell.as_vec2() + 0.5) / CELL as f32 * 2.0 - 1.0;
            // A ragged disc: noise (a different slice per frame) eats into the radius.
            let n = noise(uv * 3.0 + Vec2::splat(frame as f32 * 1.7)) * 0.6
                + noise(uv * 7.0 - Vec2::splat(frame as f32 * 0.9)) * 0.4;
            let edge = 1.0 - uv.length() - (n - 0.5) * (0.5 + 0.6 * t);
            let alpha = (edge * 2.5).clamp(0.0, 1.0) * (1.0 - t * t);
            let shade = 0.78 + 0.22 * n;
            data.extend_from_slice(&[(shade * 255.0) as u8; 3]);
            data.push((alpha * 255.0) as u8);
        }
    }
    Image::new(
        Extent3d { width: GRID * CELL, height: GRID * CELL, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut sparks: ResMut<Assets<Spark>>,
    mut rockets: ResMut<Assets<Rocket>>,
    mut bursts: ResMut<Assets<Burst>>,
    mut grinders: ResMut<Assets<Sparks>>,
    mut smokes: ResMut<Assets<Smoke>>,
    mut puffs: ResMut<Assets<StdParticleMaterial>>,
) {
    let mut material = |intensity: f32| {
        ParticleRender::billboard(sparks.add(Spark { intensity, instances: gpu.buffer_uninit(1) }))
    };
    let floor = ParticleCollision { bounce: 0.45, friction: 0.2, floor: Some(0.0), ..default() };
    let parent = commands
        .spawn((
            ParticleEffect::new(rockets.add(Rocket { speed: 8.5, gravity: 4.0 }))
                .spawn_rate(2.5)
                .render(material(1.2))
                .sort(ParticleSort::BackToFront)
                .with_stats(),
            Transform::from_xyz(0.0, 0.2, -3.0),
            Role::Rockets,
        ))
        .id();
    // White-hot, then the rocket's color, then an ember that fades; shrinking as it burns.
    let glow = Gradient::keys([
        (0.0, LinearRgba::new(2.0, 2.0, 2.0, 1.0)),
        (0.15, LinearRgba::new(1.2, 1.2, 1.2, 1.0)),
        (0.7, LinearRgba::new(0.8, 0.55, 0.45, 0.7)),
        (1.0, LinearRgba::new(0.25, 0.1, 0.08, 0.0)),
    ]);
    let burst = Burst {
        speed: 5.5,
        gravity: 6.0,
        drag: 0.6,
        size_over_life: Curve::keys([(0.0, 1.5), (0.12, 1.0), (0.7, 0.85), (1.0, 0.25)]),
        glow,
    };
    commands.spawn((
        ParticleEffect::new(bursts.add(burst))
            .on_death_of(parent, PER_ROCKET)
            .render(material(1.4))
            .sort(ParticleSort::BackToFront)
            .collision(floor)
            .with_stats(),
        Role::Explosions,
    ));
    let heat = Gradient::keys([
        (0.0, LinearRgba::new(2.2, 1.9, 1.2, 1.0)),
        (0.35, LinearRgba::new(1.6, 0.7, 0.2, 1.0)),
        (1.0, LinearRgba::new(0.5, 0.08, 0.02, 0.0)),
    ]);
    let grinder = Sparks {
        speed: 9.0,
        gravity: 9.8,
        size_over_life: Curve::keys([(0.0, 1.0), (1.0, 0.3)]),
        heat,
    };
    commands.spawn((
        ParticleEffect::new(grinders.add(grinder))
            .spawn_rate(6_000.0)
            .render(material(1.0))
            .sort(ParticleSort::BackToFront)
            .collision(floor)
            .with_stats(),
        // The cone points along its +Y: turn it to throw the sparks along +X.
        Transform::from_xyz(-6.0, 1.2, 1.5).with_rotation(Quat::from_rotation_z(-FRAC_PI_2)),
        Role::Grinder,
    ));
    // The plume: the built-in material with a generated flipbook; no WESL for the look.
    let puff = puffs.add(
        StdParticleMaterial::default()
            .with_texture(gpu.images().add(smoke_flipbook()))
            .with_flipbook(Flipbook { columns: 4, rows: 4, fps: 0.0, blend_frames: true })
            .with_soft_fade(0.8)
            .with_tint(LinearRgba::new(0.9, 0.92, 1.0, 1.0)),
    );
    let smoke = Smoke {
        rise: 1.3,
        swirl: 2.2,
        size_over_life: Curve::keys([(0.0, 0.5), (0.3, 1.0), (1.0, 1.9)]).smooth(),
        tone: Gradient::keys([
            (0.0, LinearRgba::new(0.9, 0.85, 0.8, 0.0)),
            (0.12, LinearRgba::new(0.55, 0.55, 0.58, 0.4)),
            (1.0, LinearRgba::new(0.35, 0.37, 0.42, 0.0)),
        ]),
    };
    commands.spawn((
        ParticleEffect::new(smokes.add(smoke))
            .spawn_rate(28.0)
            .render(ParticleRender::billboard(puff))
            .sort(ParticleSort::BackToFront)
            .with_stats(),
        Transform::from_xyz(4.6, 2.5, -0.6),
        Role::Smoke,
    ));
}

/// Floor, a few blocks and the camera with the prepass the collision reads.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = |c: Color, mats: &mut Assets<StandardMaterial>| {
        mats.add(StandardMaterial { base_color: c, perceptual_roughness: 0.7, ..default() })
    };
    let ground = mat(Color::srgb(0.12, 0.13, 0.16), &mut mats);
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 60.0))),
        MeshMaterial3d(ground),
    ));
    let block = meshes.add(Cuboid::new(1.2, 1.2, 1.2));
    for (i, x) in [-2.5f32, 0.0, 2.5].into_iter().enumerate() {
        let c = Color::hsl(200.0 + 40.0 * i as f32, 0.35, 0.35);
        commands.spawn((
            Mesh3d(block.clone()),
            MeshMaterial3d(mat(c, &mut mats)),
            Transform::from_xyz(x, 0.6, 2.0 - i as f32 * 0.5),
        ));
    }
    // The chimney the plume rises from.
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(0.35, 2.4))),
        MeshMaterial3d(mat(Color::srgb(0.22, 0.2, 0.2), &mut mats)),
        Transform::from_xyz(4.6, 1.2, -0.6),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 1500.0, ..default() },
        Transform::from_xyz(3.0, 8.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 3.5, 16.0).looking_at(Vec3::new(0.0, 4.2, 0.0), Vec3::Y),
        Msaa::Off, // the collision reads the prepass depth/normal without MSAA
        DepthPrepass,
        NormalPrepass,
    ));
}

#[derive(Default)]
struct Seen {
    reads: u32,
    max_inversions: u32,
    max_tunnel: u32,
    max_grinder: u32,
    max_burst: u32,
    max_smoke: u32,
    deaths: u32,
    exact: Option<bool>,
    /// Largest |spawned − requested| of the rate emitters, and the number of reads checked.
    spawn_err: i64,
    spawn_checked: u32,
    /// Live rockets = spawned − dead in every read.
    conserved: Option<bool>,
}

/// Check via the counters of the three effects.
fn verify(
    effects: Query<(&ParticleEffectStats, &Role, &VfxRuntime)>,
    graph: Res<PrismGraph>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Seen>,
    mut last: Local<u64>,
) {
    let get = |r: fn(&Role) -> bool| effects.iter().find(|(_, role, _)| r(role)).map(|(s, ..)| *s);
    let (Some(rockets), Some(bursts), Some(grinder), Some(smoke)) = (
        get(|r| matches!(r, Role::Rockets)),
        get(|r| matches!(r, Role::Explosions)),
        get(|r| matches!(r, Role::Grinder)),
        get(|r| matches!(r, Role::Smoke)),
    ) else {
        return;
    };
    if grinder.updates == *last || grinder.updates == 0 {
        return;
    }
    *last = grinder.updates;
    s.reads += 1;
    for e in [&rockets, &bursts, &grinder, &smoke] {
        s.max_inversions = s.max_inversions.max(e.inversions);
    }
    s.max_tunnel = s.max_tunnel.max(bursts.tunnel).max(grinder.tunnel);
    s.max_grinder = s.max_grinder.max(grinder.alive);
    s.max_burst = s.max_burst.max(bursts.alive);
    s.max_smoke = s.max_smoke.max(smoke.alive);
    // Rate × time: spawned (GPU) = requested by the CPU up to the frame read, for both rate
    // emitters.
    for (stats, role, rt) in &effects {
        if matches!(role, Role::Explosions) {
            continue;
        }
        if let Some(want) = rt.spawned_until(stats.frame) {
            s.spawn_err = s.spawn_err.max((i64::from(stats.born) - want as i64).abs());
            s.spawn_checked += 1;
        }
    }
    let conserved = rockets.alive + rockets.deaths == rockets.born;
    s.conserved = Some(s.conserved.unwrap_or(true) && conserved);
    // Exact sub-emitter: both counters read from the same frame.
    if rockets.frame == bursts.frame && rockets.deaths > 0 {
        s.deaths = rockets.deaths;
        let ok = bursts.born == PER_ROCKET * rockets.deaths;
        s.exact = Some(s.exact.unwrap_or(true) && ok);
    }
    let ok = s.reads >= 30
        && s.spawn_checked >= 30
        && s.spawn_err == 0
        && s.conserved == Some(true)
        && s.max_inversions == 0
        && s.max_tunnel <= 10
        && s.max_grinder > 1000
        && s.max_burst > 0
        && s.max_smoke > 20
        && s.exact == Some(true)
        && !graph.has_errors();
    check.set(
        ok,
        format!(
            "{} reads: spawned − requested (rate × time) max {} over {} checks; live rockets \
             = spawned − dead: {:?}; inversions {}; crossed the floor: max {}; live sparks \
             up to {}; explosions: {} rockets dead, spawns = {PER_ROCKET} × deaths: \
             {:?} (up to {} alive); smoke up to {}",
            s.reads,
            s.spawn_err,
            s.spawn_checked,
            s.conserved,
            s.max_inversions,
            s.max_tunnel,
            s.max_grinder,
            s.deaths,
            s.exact,
            s.max_burst,
            s.max_smoke
        ),
    );
}
