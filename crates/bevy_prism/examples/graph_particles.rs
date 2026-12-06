//! The shader graph's **particle** target (`kind: Particle`, Phase 6 session G8): a typed
//! `ParticleModule` whose `spawn()` and `update()` are a graph. Two columns of embers rise side by
//! side, one written in WESL (`assets/vfx/graph_embers_ref.wesl`), the other as nodes
//! (`assets/vfx/graph_embers.pgraph`): a disc shape and two hashed random numbers into `p.pos`,
//! `p.vel` and `p.life`; a curl-noise gust and drag into `q.vel`; a `Curve` for the size and a
//! `Gradient` for the color of the particle's life. The graph's `SpawnOutput` and `UpdateOutput`
//! have one port per attribute of the layout and an unconnected port keeps the particle's value;
//! the rise speed is a `PlayerParam`, so a `Vfx` can bind it per player.
//!
//! The check (`PRISM_EXIT_AFTER`) runs both players from the same seed and compares them:
//!
//! 1. the same **particle counts**: born, alive;
//! 2. the same **attribute ranges** of the live particles, read back from the GPU buffers: the
//!    position (the disc's radius, the rise), the velocity, the age and life, the size (from the
//!    curve) and the color (from the gradient);
//! 3. the ranges are the ones the graph's constants say (a life of `2.4 s x [0.8, 1.2)`, a rise of
//!    `1.6 m/s x [0.7, 1.3)`), and no graph diagnostic is an error (the host check passed).
//!
//!   cargo run -p bevy_prism --example graph_particles
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example graph_particles   # exits and prints PASS
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_prism::asset::GraphDiagnostics;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::Spawn;
use bevy_prism::particles::types::{Particle, ParticleCore, ParticleLook};
use bevy_prism::prelude::*;

#[path = "support/graph_targets.rs"]
mod graph_targets;
use graph_targets::{EmbersRef, GraphEmbers};

static HAND: EmitterType = EmitterType::new("embers_hand");
static GRAPH: EmitterType = EmitterType::new("embers_graph");

/// Spawns per second, and the frame the particles are read back.
const RATE: f32 = 220.0;
const READ: u32 = 170;
/// The seed both players share.
const SEED: u32 = 0x5eed;

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — graph_particles".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
        // `.pgraph` as a shader: before the module that names one.
        PgraphPlugin::default(),
    ))
    .add_vfx_module::<EmbersRef>()
    .add_vfx_module::<GraphEmbers>()
    .insert_resource(ClearColor(Color::srgb(0.012, 0.013, 0.025)))
    .init_resource::<Script>()
    .add_systems(Startup, setup)
    .add_systems(Update, (read_back, verify).chain());
    app.run()
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut hand: ResMut<Assets<EmbersRef>>,
    mut graph: ResMut<Assets<GraphEmbers>>,
    mut materials: ResMut<Assets<StdParticleMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let texture = images.add(ember_texture());
    let mut ember = || {
        materials.add(
            StdParticleMaterial::default()
                .with_texture(texture.clone())
                .with_blend(Blend::Additive),
        )
    };
    types
        .define(
            &HAND,
            Emitter::new(hand.add(EmbersRef::new()))
                .spawn(Spawn::rate(RATE))
                .sort(ParticleSort::None)
                .render(ParticleRender::billboard(ember()))
                .with_stats(),
        )
        .expect("the hand-written module is registered");
    types
        .define(
            &GRAPH,
            Emitter::new(graph.add(GraphEmbers::new()))
                .spawn(Spawn::rate(RATE))
                .sort(ParticleSort::None)
                .render(ParticleRender::billboard(ember()))
                .with_stats(),
        )
        .expect("the graph's module is registered");
    for (ty, x) in [(&HAND, -2.4), (&GRAPH, 2.4)] {
        commands.spawn((
            VfxPlayer::new(sets.add(EmitterSet::single_of(*ty))).with_seed(SEED),
            Transform::from_xyz(x, 0.0, 0.0),
        ));
        // A brazier under each column: a dark bowl with a faint glow.
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(0.55, 0.18))),
            MeshMaterial3d(standard.add(StandardMaterial {
                base_color: Color::srgb(0.07, 0.06, 0.06),
                emissive: LinearRgba::new(0.35, 0.09, 0.02, 1.0),
                perceptual_roughness: 0.8,
                ..default()
            })),
            Transform::from_xyz(x, -0.1, 0.0),
        ));
    }
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(0.0, 2.1, 8.2).looking_at(Vec3::new(0.0, 1.9, 0.0), Vec3::Y),
    ));
}

/// A soft round ember: a hot core and a falling halo, drawn here in code.
fn ember_texture() -> Image {
    const N: u32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let uv = (Vec2::new(x as f32, y as f32) + 0.5) / N as f32 * 2.0 - 1.0;
            let r = uv.length();
            let core = (-r * r * 10.0).exp();
            let halo = (-r * 3.0).exp() * 0.35;
            let edge = 1.0 - ((r - 0.8) / 0.2).clamp(0.0, 1.0);
            let a = (core + halo).clamp(0.0, 1.0) * edge;
            data.extend_from_slice(&[255, 255, 255, (a * 255.0) as u8]);
        }
    }
    Image::new(
        Extent3d { width: N, height: N, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

/// The live particles of one type: counts and the range of each attribute.
#[derive(Clone, Debug, Default)]
struct Ranges {
    alive: u32,
    /// `(min, max)` of each: `pos.y`, the horizontal distance from the player, `vel.y`, `age`,
    /// `life`, `size`, the color's red and alpha.
    y: (f32, f32),
    radius: (f32, f32),
    vel_y: (f32, f32),
    age: (f32, f32),
    life: (f32, f32),
    size: (f32, f32),
    red: (f32, f32),
    alpha: (f32, f32),
}

fn widen(r: &mut (f32, f32), v: f32) {
    r.0 = r.0.min(v);
    r.1 = r.1.max(v);
}

impl Ranges {
    fn empty() -> Self {
        let none = (f32::INFINITY, f32::NEG_INFINITY);
        Self {
            alive: 0,
            y: none,
            radius: none,
            vel_y: none,
            age: none,
            life: none,
            size: none,
            red: none,
            alpha: none,
        }
    }

    /// The hot half and the cold half of the same slots (`life > 0` is alive).
    fn of(hot: &[ParticleCore], cold: &[ParticleLook], x: f32) -> Self {
        let mut r = Self::empty();
        for (h, c) in hot.iter().zip(cold) {
            if h.life <= 0.0 {
                continue;
            }
            r.alive += 1;
            widen(&mut r.y, h.pos.y);
            widen(&mut r.radius, Vec2::new(h.pos.x - x, h.pos.z).length());
            widen(&mut r.vel_y, h.vel.y);
            widen(&mut r.age, h.age);
            widen(&mut r.life, h.life);
            widen(&mut r.size, c.size);
            widen(&mut r.red, c.color.x);
            widen(&mut r.alpha, c.color.w);
        }
        r
    }

    fn pairs(&self) -> [(&'static str, (f32, f32)); 8] {
        [
            ("pos.y", self.y),
            ("radius", self.radius),
            ("vel.y", self.vel_y),
            ("age", self.age),
            ("life", self.life),
            ("size", self.size),
            ("red", self.red),
            ("alpha", self.alpha),
        ]
    }
}

#[derive(Resource, Default)]
struct Script {
    frame: u32,
    hot: [Option<Vec<ParticleCore>>; 2],
    cold: [Option<Vec<ParticleLook>>; 2],
}

/// Reads both columns back (the hot and the cold buffer of each type) once.
fn read_back(mut commands: Commands, mut script: ResMut<Script>, types: Res<ParticleTypes>) {
    script.frame += 1;
    if script.frame != READ {
        return;
    }
    for (i, ty) in [&HAND, &GRAPH].into_iter().enumerate() {
        let Some(buffers) = types.buffers(ty) else { continue };
        commands.readback(buffers.particles()).once().observe(
            move |ev: On<GpuRead<ParticleCore>>, mut script: ResMut<Script>| {
                script.hot[i] = Some(ev.data().to_vec());
            },
        );
        let looks = buffers.looks_as::<Particle>();
        commands.readback(&looks).once().observe(
            move |ev: On<GpuRead<ParticleLook>>, mut script: ResMut<Script>| {
                script.cold[i] = Some(ev.data().to_vec());
            },
        );
    }
}

/// `a` and `b` agree within `tol` of the range of the first (and an absolute `1e-4`).
fn close(a: (f32, f32), b: (f32, f32), tol: f32) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() <= 1e-4 + tol * x.abs().max(y.abs());
    near(a.0, b.0) && near(a.1, b.1)
}

fn within(r: (f32, f32), lo: f32, hi: f32) -> bool {
    r.0 >= lo && r.1 <= hi
}

fn verify(
    script: Res<Script>,
    types: Res<ParticleTypes>,
    diagnostics: Res<GraphDiagnostics>,
    mut check: ResMut<ExampleCheck>,
) {
    let (Some(hc), Some(gc)) = (types.counters(&HAND), types.counters(&GRAPH)) else {
        return;
    };
    // Judge once the columns have filled and the read back has arrived.
    let (Some(hh), Some(hl), Some(gh), Some(gl)) =
        (&script.hot[0], &script.cold[0], &script.hot[1], &script.cold[1])
    else {
        return;
    };
    let (hand, graph) = (Ranges::of(hh, hl, -2.4), Ranges::of(gh, gl, 2.4));
    let counts = hc.born == gc.born
        && hc.dropped == 0
        && gc.dropped == 0
        && hand.alive.abs_diff(graph.alive) <= 2;
    let ranges = hand.pairs().iter().zip(graph.pairs()).all(|((_, a), (_, b))| close(*a, b, 0.02));
    // The constants of the graph: a life of 2.4 s x [0.8, 1.2), a rise of 1.6 m/s x [0.7, 1.3)
    // (the gust and the drag move it a little), a spawn disc of 0.45 m, a size under the curve's 1.
    let analytic = graph.alive > 200
        && within(graph.life, 2.4 * 0.8 - 1e-3, 2.4 * 1.2 + 1e-3)
        && graph.radius.1 <= 0.45 + 1.0
        && graph.vel_y.1 <= 1.6 * 1.3 + 0.8
        && graph.size.1 <= 0.12 * 1.02
        && graph.alpha.1 <= 1.0 + 1e-3;
    let errors = !diagnostics.is_clean();
    check.set(
        counts && ranges && analytic && !errors,
        format!(
            "born {} / {} (hand / graph), alive {} / {}; ranges of the live particles (hand | graph): {}; graph errors: {errors}",
            hc.born,
            gc.born,
            hand.alive,
            graph.alive,
            hand
                .pairs()
                .iter()
                .zip(graph.pairs())
                .map(|((n, a), (_, b))| format!("{n} [{:.3}, {:.3}] | [{:.3}, {:.3}]", a.0, a.1, b.0, b.1))
                .collect::<Vec<_>>()
                .join("; ")
        ),
    );
}
