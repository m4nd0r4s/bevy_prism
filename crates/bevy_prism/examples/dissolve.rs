//! **Dissolve** (prism-cdw.8): three objects that burn away and come back, in a loop. The dissolve is a **graph
//! material** (`assets/materials/dissolve/dissolve.pgraph`): a `Dissolve Field` node (a library node written in
//! WESL with `/// @node`, `assets/shaders/nodes/dissolve.wesl`: noise biased by height) against a `threshold`
//! **`Param` that the example drives over time**; the field below the threshold is cut away (`blend: Masked`, so
//! the shadow dissolves with it), a band along the edge glows as **HDR emissive** and the rim is charred.
//!
//! The embers come off the **object's own surface**. One particle module (`vfx/dissolve_embers.wesl`) has three
//! `#[mesh_sampler]`s, one per object, and each object has a `VfxPlayer` at its transform whose instance
//! parameters carry the object, the threshold and the noise seed. `spawn()` takes candidate points of the surface
//! and keeps the one the **same `dissolve_field` function** puts closest to the glowing edge, so the embers are
//! born exactly where the material glows. Each ember writes a **typed GPU event** when it dies (the instance's
//! `user` says which object), and a **sub-emitter** (`Spawn::on_death_of`) flicks three sparks from the spot.
//!
//! The loop is 10 s; each object starts 1.15 s after the one before: it holds, burns away (3.4 s), stays gone,
//! and reassembles (3.4 s).
//!
//! The check (`PRISM_EXIT_AFTER=900`, fixed 1/60 s step):
//!
//! * **the visible fraction follows the threshold**: at thresholds 0, .4, .55, .7 and 1 the share of each
//!   object's disc that is not the empty background falls at every step and is almost nothing at 1;
//! * **the embers are born on the surface, at the edge**: the particles read back from the GPU that are a few
//!   frames old lie within a few millimeters of their object's mesh (distance to the nearest triangle) and the
//!   dissolve field was within the glowing band at their birth (it is written in the particle), for every object;
//! * **event counts**: every ember that died wrote one event, none was lost, each object's instance reported
//!   its own, and the sub-emitter spawned three sparks per death;
//! * **timing**: the threshold of each object follows the schedule (a held, a rising, a held and a falling
//!   stretch) and is periodic in the loop.
//!
//!   cargo run --release -p bevy_prism --example dissolve
//!   PRISM_EXIT_AFTER=900 cargo run -p bevy_prism --example dissolve   # exits and prints PASS
//!   scripts/record.sh dissolve
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::camera::Hdr;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::VertexAttributeValues;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordClock,
    RecordPreset, fixed_step_under_check, world_to_capture,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::types::{Particle, ParticleCore, ParticleLook};
use bevy_prism::particles::{ParticleEvent, Spawn};
use bevy_prism::prelude::*;

#[path = "support/graph_probe.rs"]
mod graph_probe;
use graph_probe::luma;
#[path = "support/look.rs"]
mod look;
#[path = "support/shapes.rs"]
mod shapes;

const LOOP: f32 = 10.0;
const STAGGER: f32 = 1.15;
const FRAME: f32 = 1.0 / 60.0;
/// How far from the edge band (in field units) an ember may be born.
const TOLERANCE: f32 = 0.05;
/// The noise seed of each object (the material's `seed` and the embers' parameter agree).
const SEEDS: [f32; 3] = [1.0, 4.0, 7.0];

static EMBERS: EmitterType = EmitterType::new("dissolve_embers");
static SPARKS: EmitterType = EmitterType::new("dissolve_sparks");

/// What an ember writes when it dies: which object it came from (the instance's `user` says it too).
#[gpu_type(auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ChunkSpark {
    chunk: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(
    name = "dissolve_embers",
    shader = "vfx/dissolve_embers.wesl",
    capacity = 8192,
    on_death,
    events(ChunkSpark, capacity = 4096)
)]
struct Embers {
    #[param]
    speed: f32,
    #[param]
    size: f32,
    #[mesh_sampler]
    surf_a: Handle<Mesh>,
    #[mesh_sampler]
    surf_b: Handle<Mesh>,
    #[mesh_sampler]
    surf_c: Handle<Mesh>,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(name = "dissolve_sparks", shader = "vfx/dissolve_sparks.wesl", capacity = 32_768)]
struct Sparks {
    #[param]
    speed: f32,
    #[param]
    size: f32,
}

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Free,
    Record,
    Check,
}

/// Where each object floats, and its radius (m).
const CENTERS: [Vec3; 3] =
    [Vec3::new(-3.5, 1.35, 0.0), Vec3::new(0.0, 1.25, 0.0), Vec3::new(3.5, 1.3, 0.0)];
const RADII: [f32; 3] = [1.25, 1.1, 1.05];

#[derive(Component)]
struct Chunk(usize);

#[derive(Component)]
struct ChunkPlayer(usize);

#[derive(Resource)]
struct Looks {
    materials: [Handle<DynamicSurfaceMaterial>; 3],
    meshes: [Handle<Mesh>; 3],
}

/// What the check holds.
#[derive(Resource, Default)]
struct Hold {
    thr: Option<f32>,
    activity: Option<f32>,
    hide: bool,
    still: bool,
    /// The check turns the glowing edge off to measure what is left of an object, not its glare.
    flat: bool,
}

/// The events that reached Bevy, by object.
#[derive(Resource, Default)]
struct Tally {
    by_chunk: [u32; 3],
    total: u32,
}

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    let mode = if std::env::var_os("PRISM_RECORD").is_some() {
        Mode::Record
    } else if std::env::var_os("PRISM_EXIT_AFTER").is_some()
        && std::env::var_os("PRISM_DISSOLVE_FREE").is_none()
    {
        Mode::Check
    } else {
        Mode::Free
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — dissolve".into(),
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
    .add_vfx_module::<Embers>()
    .add_vfx_module::<Sparks>()
    .insert_resource(mode)
    .insert_resource(Hold::default())
    .insert_resource(Tally::default())
    .insert_resource(ClearColor(Color::srgb(0.012, 0.014, 0.02)))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.55, 0.65, 1.0),
        brightness: 110.0,
        ..default()
    })
    .insert_resource(record_preset())
    .add_systems(Startup, setup)
    .add_systems(Update, (schedule, look::sky_follow, tally, verify).chain());
    app.run()
}

// ---------------------------------------------------------------------------------------------
// The schedule
// ---------------------------------------------------------------------------------------------

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// `(threshold, activity)` of object `i` at loop time `t`: holds solid, burns away, stays gone,
/// reassembles. Periodic in `LOOP`.
fn phase(i: usize, t: f32) -> (f32, f32) {
    let u = ((t - i as f32 * STAGGER) / LOOP).rem_euclid(1.0);
    if u < 0.12 {
        (0.0, 0.0)
    } else if u < 0.46 {
        (smooth((u - 0.12) / 0.34), 1.0)
    } else if u < 0.58 {
        (1.0, 0.0)
    } else if u < 0.92 {
        (1.0 - smooth((u - 0.58) / 0.34), 0.5)
    } else {
        (0.0, 0.0)
    }
}

/// The camera at time `t` of a loop of `period`: a slow swing in front of the three objects.
fn camera_pose(t: f32, period: f32) -> Transform {
    let a = TAU * t / period.max(1e-3);
    let eye = Vec3::new(2.0 * a.sin(), 2.2 + 0.25 * a.cos(), 9.0 - 0.4 * a.cos());
    Transform::from_translation(eye).looking_at(Vec3::new(0.0, 1.45, 0.0), Vec3::Y)
}

fn record_preset() -> RecordPreset {
    RecordPreset::new(LOOP)
        .warmup(2.0)
        .xfade(0.0)
        .poster(0.5)
        .camera(|t, period, tf, _| *tf = camera_pose(t, period))
}

// ---------------------------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut embers: ResMut<Assets<Embers>>,
    mut sparks: ResMut<Assets<Sparks>>,
    mut particle_materials: ResMut<Assets<StdParticleMaterial>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    look::spawn_sky(&mut commands, &mut meshes, &mut skies, look::SkyDome::night());
    let chunk_meshes = [
        meshes.add(shapes::torus_knot(2.0, 3.0, 0.78, 0.25, 300, 18)),
        meshes.add(shapes::boulder(RADII[1], 3.2)),
        meshes.add(shapes::crystal(RADII[2], 6.4)),
    ];
    let materials =
        ["a", "b", "c"].map(|n| server.load(format!("materials/dissolve/dissolve_{n}.mat.ron")));
    // The floor: dark and glossy.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(60.0, 40.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.03, 0.035, 0.045),
            perceptual_roughness: 0.55,
            reflectance: 0.4,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.0, 5.0),
    ));
    for (i, c) in CENTERS.iter().enumerate() {
        commands.spawn((
            Chunk(i),
            Mesh3d(chunk_meshes[i].clone()),
            DynamicMaterial3d(materials[i].clone()),
            Transform::from_translation(*c),
        ));
        commands.spawn((
            SpotLight {
                intensity: 1_800_000.0,
                range: 14.0,
                color: Color::srgb(0.85, 0.9, 1.0),
                shadow_maps_enabled: true,
                outer_angle: 0.55,
                inner_angle: 0.3,
                ..default()
            },
            Transform::from_xyz(c.x + 1.2, 6.5, 2.8).looking_at(*c - Vec3::Y * 0.2, Vec3::Y),
        ));
    }
    // A warm back light, without shadows: the embers do the rest.
    commands.spawn((
        DirectionalLight {
            illuminance: 200.0,
            color: Color::srgb(1.0, 0.6, 0.4),
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::from_xyz(-4.0, 3.0, -6.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
        CascadeShadowConfigBuilder::default().build(),
    ));
    // The particle types: embers (with the objects' meshes) and the sparks of their sub-emitter.
    let ember_material = particle_materials
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(1.0));
    let spark_material = particle_materials
        .add(StdParticleMaterial::default().with_blend(Blend::Additive).with_emissive_scale(1.2));
    types
        .define(
            &EMBERS,
            Emitter::new(embers.add(Embers {
                speed: 1.0,
                size: 0.045,
                surf_a: chunk_meshes[0].clone(),
                surf_b: chunk_meshes[1].clone(),
                surf_c: chunk_meshes[2].clone(),
            }))
            .capacity(8192)
            .budget(8192 * 3)
            .spawn(Spawn::rate(1500.0))
            .max_lifetime(2.0)
            .render(ParticleRender::billboard(ember_material))
            .with_stats(),
        )
        .expect("the embers module is registered");
    types
        .define(
            &SPARKS,
            Emitter::new(sparks.add(Sparks { speed: 1.6, size: 0.022 }))
                .capacity(32_768)
                .budget(32_768 * 3)
                .spawn(Spawn::on_death_of("embers", 3))
                .max_lifetime(0.7)
                .render(ParticleRender::billboard(spark_material))
                .with_stats(),
        )
        .expect("the sparks module is registered");
    let set = sets.add(EmitterSet::new().emitter_of("embers", EMBERS).emitter_of("sparks", SPARKS));
    for (i, c) in CENTERS.iter().enumerate() {
        commands.spawn((
            ChunkPlayer(i),
            VfxPlayer::new(set.clone()).looping().with_user(i as u32).with_params([
                Vec4::new(i as f32, 0.0, SEEDS[i], 1.6),
                Vec4::new(1.2, 0.0, TOLERANCE, 0.0),
                Vec4::ZERO,
                Vec4::ZERO,
            ]),
            Transform::from_translation(*c),
        ));
    }
    commands.insert_resource(Looks { materials, meshes: chunk_meshes });
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 40f32.to_radians(), ..default() }),
        camera_pose(0.0, LOOP),
        Hdr,
        Bloom { intensity: 0.32, ..Bloom::NATURAL },
        DistanceFog {
            color: Color::srgb(0.02, 0.03, 0.055),
            falloff: FogFalloff::Exponential { density: 0.03 },
            ..default()
        },
    ));
}

// ---------------------------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------------------------

/// The scene's camera, apart from the objects and their players.
type CameraOnly = (With<ExampleCaptureCamera>, Without<Chunk>, Without<ChunkPlayer>);

/// Writes each object's threshold into its material and its player's instance, and moves them.
#[allow(clippy::too_many_arguments)]
fn schedule(
    mode: Res<Mode>,
    time: Res<Time>,
    rec: Res<RecordClock>,
    hold: Res<Hold>,
    looks: Res<Looks>,
    mut materials: ResMut<Assets<DynamicSurfaceMaterial>>,
    mut chunks: Query<(&Chunk, &mut Transform, &mut Visibility), Without<ChunkPlayer>>,
    mut players: Query<(&ChunkPlayer, &mut Transform, &mut VfxPlayer), Without<Chunk>>,
    mut camera: Single<&mut Transform, CameraOnly>,
) {
    let t = match *mode {
        Mode::Record => rec.t.unwrap_or(0.0),
        _ => time.elapsed_secs(),
    };
    let pose = |i: usize| {
        let bob =
            if hold.still { 0.0 } else { 0.07 * (TAU * t / LOOP * 2.0 + i as f32 * 2.1).sin() };
        let turn = if hold.still { 0.0 } else { TAU * t / LOOP * if i == 1 { -1.0 } else { 1.0 } };
        Transform::from_translation(CENTERS[i] + Vec3::Y * bob)
            .with_rotation(Quat::from_rotation_y(turn))
    };
    for (c, mut tf, mut vis) in &mut chunks {
        *tf = pose(c.0);
        *vis = if hold.hide { Visibility::Hidden } else { Visibility::Inherited };
        let (thr, _) = phase(c.0, t);
        let thr = hold.thr.unwrap_or(thr);
        if let Some(mut m) = materials.get_mut(&looks.materials[c.0]) {
            let _ = m.set("threshold", thr);
            let _ = m.set("glow", if hold.flat { 0.0 } else { 9.0 });
        }
    }
    for (p, mut tf, mut player) in &mut players {
        *tf = pose(p.0);
        let (thr, act) = phase(p.0, t);
        let (thr, act) = (hold.thr.unwrap_or(thr), hold.activity.unwrap_or(act));
        player.set_param(0, Vec4::new(p.0 as f32, thr, SEEDS[p.0], 1.6));
        player.set_param(1, Vec4::new(1.2, act, TOLERANCE, 0.0));
    }
    if hold.still {
        **camera = camera_pose(0.0, LOOP);
    } else if *mode == Mode::Free {
        **camera = camera_pose(t, LOOP);
    }
}

fn tally(mut events: MessageReader<ParticleEvent<ChunkSpark>>, mut tally: ResMut<Tally>) {
    for e in events.read() {
        let c = (e.user as usize).min(2);
        tally.by_chunk[c] += 1;
        tally.total += 1;
    }
}

// ---------------------------------------------------------------------------------------------
// The check
// ---------------------------------------------------------------------------------------------

const WARMUP: u32 = 150;
const SETTLE: u32 = 8;
/// Frames the embers run before they are read back (and counted).
const BURN_FRAMES: u32 = 240;

/// The thresholds of the static captures.
const THRESHOLDS: [f32; 5] = [0.0, 0.4, 0.55, 0.7, 1.0];

type Read = Arc<Mutex<(Option<Vec<ParticleCore>>, Option<Vec<ParticleLook>>)>>;

#[derive(Default)]
struct Verify {
    frame: u32,
    /// 0 is the empty capture, then one per threshold.
    shot: usize,
    since: u32,
    requested: bool,
    burn_from: Option<u32>,
    asked: bool,
    read: Option<Read>,
    result: Option<(bool, String)>,
}

fn px(cam: (&Camera, &GlobalTransform), window: &Window, img: &Image, p: Vec3) -> Vec2 {
    world_to_capture(cam, window, img, p).unwrap_or(Vec2::NAN)
}

/// The share of a disc whose luma differs from the empty capture by more than `thr`.
fn covered(img: &Image, empty: &Image, c: Vec2, r: f32, thr: f32) -> f32 {
    let (mut bad, mut n) = (0u32, 0u32);
    let ri = r as i32;
    for dy in -ri..=ri {
        for dx in -ri..=ri {
            if (dx * dx + dy * dy) as f32 > r * r {
                continue;
            }
            let (x, y) = (c.x as i32 + dx, c.y as i32 + dy);
            if x < 0 || y < 0 {
                continue;
            }
            let (Ok(a), Ok(b)) =
                (img.get_color_at(x as u32, y as u32), empty.get_color_at(x as u32, y as u32))
            else {
                continue;
            };
            n += 1;
            if (luma(a.to_linear()) - luma(b.to_linear())).abs() > thr {
                bad += 1;
            }
        }
    }
    bad as f32 / n.max(1) as f32
}

/// The triangles of a mesh, in its local space.
fn triangles(mesh: &Mesh) -> Vec<[Vec3; 3]> {
    let Some(VertexAttributeValues::Float32x3(p)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else {
        return vec![];
    };
    let idx: Vec<usize> = match mesh.indices() {
        Some(i) => i.iter().collect(),
        None => (0..p.len()).collect(),
    };
    idx.as_chunks::<3>()
        .0
        .iter()
        .map(|t| [Vec3::from(p[t[0]]), Vec3::from(p[t[1]]), Vec3::from(p[t[2]])])
        .collect()
}

/// The closest point of triangle `abc` to `p` (Ericson, Real-Time Collision Detection).
fn closest_on_triangle(p: Vec3, [a, b, c]: [Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

fn distance_to_mesh(p: Vec3, tris: &[[Vec3; 3]]) -> f32 {
    tris.iter().map(|t| closest_on_triangle(p, *t).distance(p)).fold(f32::MAX, f32::min)
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mode: Res<Mode>,
    mut hold: ResMut<Hold>,
    looks: Res<Looks>,
    meshes: Res<Assets<Mesh>>,
    types: Res<ParticleTypes>,
    tally: Res<Tally>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut s: Local<Verify>,
) {
    if *mode != Mode::Check {
        return;
    }
    s.frame += 1;
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, "check in progress");
    hold.still = true;
    hold.flat = s.burn_from.is_none();
    if s.burn_from.is_none() {
        hold.activity = Some(0.0);
    }
    if s.frame < WARMUP {
        return;
    }
    // 1. The static captures: the empty scene, then every object at each threshold.
    if s.shot <= THRESHOLDS.len() {
        let name = if s.shot == 0 { "empty".to_string() } else { format!("thr{}", s.shot - 1) };
        if s.since == 0 {
            hold.hide = s.shot == 0;
            hold.thr = Some(if s.shot == 0 { 0.0 } else { THRESHOLDS[s.shot - 1] });
        }
        s.since += 1;
        if s.since == SETTLE && !s.requested {
            caps.request(&mut commands, name.clone());
            s.requested = true;
        }
        if s.requested && caps.get(&name).is_some() {
            s.shot += 1;
            s.since = 0;
            s.requested = false;
        }
        return;
    }
    // 2. The embers burn from the middle of the dissolve for BURN_FRAMES; then they are read back.
    hold.hide = false;
    hold.thr = Some(0.5);
    hold.activity = Some(1.0);
    let frame = s.frame;
    let from = *s.burn_from.get_or_insert(frame);
    if s.frame - from >= BURN_FRAMES && !s.asked {
        s.asked = true;
        let shared: Read = Arc::new(Mutex::new((None, None)));
        s.read = Some(shared.clone());
        if let Some(b) = types.buffers(&EMBERS) {
            let hot = shared.clone();
            commands.readback(b.particles()).once().observe(
                move |ev: On<GpuRead<ParticleCore>>| {
                    hot.lock().unwrap().0 = Some(ev.data().to_vec());
                },
            );
            let cold = shared.clone();
            let looks_buf = b.looks_as::<Particle>();
            commands.readback(&looks_buf).once().observe(move |ev: On<GpuRead<ParticleLook>>| {
                cold.lock().unwrap().1 = Some(ev.data().to_vec());
            });
        }
        return;
    }
    let Some(shared) = s.read.clone() else { return };
    let (hot, cold) = {
        let g = shared.lock().unwrap();
        (g.0.clone(), g.1.clone())
    };
    let (Some(hot), Some(cold)) = (hot, cold) else { return };

    let cam = (camera.0, camera.1);
    let empty = caps.get("empty").expect("the empty capture");
    // (1) Visible fraction per object and threshold.
    let mut follows = true;
    let mut report = String::new();
    for i in 0..3 {
        let c = px(cam, &window, empty, CENTERS[i]);
        let r = (px(cam, &window, empty, CENTERS[i] + Vec3::X * RADII[i] * 1.1).x - c.x).abs();
        let fr: Vec<f32> = (0..THRESHOLDS.len())
            .map(|k| covered(caps.get(&format!("thr{k}")).unwrap(), empty, c, r, 0.006))
            .collect();
        let ok = fr[0] > 0.12
            && fr.windows(2).all(|w| w[1] < w[0] - 0.03 * fr[0])
            && fr[4] < 0.03 * fr[0];
        follows &= ok;
        report.push_str(&format!(
            "object {i}: {} of its disc at thresholds 0/.4/.55/.7/1{}; ",
            fr.iter().map(|f| format!("{:.0}%", f * 100.0)).collect::<Vec<_>>().join("/"),
            if ok { "" } else { " (does not fall)" }
        ));
    }
    // (2) The newborn embers lie on their object's surface and at the edge of the field.
    let tris: Vec<Vec<[Vec3; 3]>> =
        looks.meshes.iter().map(|h| triangles(meshes.get(h).expect("the mesh"))).collect();
    let mut dists: Vec<f32> = vec![];
    let mut per_chunk = [0u32; 3];
    let mut worst_edge = 0.0f32;
    for (h, c) in hot.iter().zip(&cold) {
        if h.life <= 0.3 || h.age > 0.02 || c.custom.z < 0.5 {
            continue;
        }
        let chunk = (c.custom.y.round() as usize).min(2);
        per_chunk[chunk] += 1;
        let local = h.pos - CENTERS[chunk];
        dists.push(distance_to_mesh(local, &tris[chunk]));
        worst_edge = worst_edge.max((c.custom.x - 0.02).abs());
    }
    dists.sort_by(f32::total_cmp);
    let (median, p95, max) = if dists.is_empty() {
        (f32::NAN, f32::NAN, f32::NAN)
    } else {
        (dists[dists.len() / 2], dists[dists.len() * 95 / 100], dists[dists.len() - 1])
    };
    let on_surface =
        dists.len() >= 30 && per_chunk.iter().all(|n| *n >= 10) && p95 < 0.03 && max < 0.045;
    let at_edge = worst_edge < TOLERANCE + 1e-4;
    // (3) Events and sub-emitters.
    let stats = types.event_stats(&EMBERS).unwrap_or_default();
    let deaths = types.counters(&EMBERS).map_or(0, |c| c.deaths);
    let sparks_born = types.counters(&SPARKS).map_or(0, |c| c.born);
    let events_ok = stats.lost == 0
        && stats.delivered > 200
        && tally.by_chunk.iter().all(|n| *n > 30)
        && u64::from(tally.total) == stats.delivered
        && stats.delivered <= u64::from(deaths)
        && sparks_born >= 3 * deaths.saturating_sub(40)
        && sparks_born <= 3 * deaths + 40;
    // (4) The schedule: held, rising, held, falling, and periodic in the loop.
    let mut timing = true;
    for i in 0..3 {
        let at = |t: f32| phase(i, t + i as f32 * STAGGER).0;
        timing &= at(0.2) == 0.0
            && at(2.0) > 0.0
            && at(2.0) < 1.0
            && at(4.8) == 1.0
            && at(7.0) > 0.0
            && at(7.0) < 1.0;
        timing &= (at(3.3) - at(3.3 + LOOP)).abs() < 1e-4 && at(9.9) == 0.0;
    }
    let ok = follows && on_surface && at_edge && events_ok && timing;
    s.result = Some((
        ok,
        format!(
            "the visible fraction follows the threshold: {report}= {follows}; {} newborn embers read back (by object {:?}) lie \
             {median:.4} m (median), {p95:.4} (95%), {max:.4} (max) from their object's mesh, and the field was within \
             {worst_edge:.3} of the edge band at birth (tolerance {TOLERANCE}) = {}; events: {} written, {} delivered, {} lost, \
             by object {:?}, {} embers died and the sub-emitter spawned {} sparks (x{:.2}) = {events_ok}; the schedule holds, rises, \
             holds, falls and repeats = {timing}",
            dists.len(),
            per_chunk,
            on_surface && at_edge,
            stats.written,
            stats.delivered,
            stats.lost,
            tally.by_chunk,
            deaths,
            sparks_born,
            sparks_born as f32 / deaths.max(1) as f32,
        ),
    ));
}
