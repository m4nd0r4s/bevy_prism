//! `#[curve]` and `#[gradient]` fields edited live: a spiral of glints whose size comes from a
//! curve of its life and whose color comes from a gradient, with the inspector's Particles panel
//! to edit them (VFX session V1+: the curve and gradient editors, `docs/guide/inspector.md`).
//!
//! One emitter (an `Emitter` with `Spawn::rate`, played by a `VfxPlayer`), one module (`assets/vfx/curve_sparks.wesl`), one `StdParticleMaterial` with a
//! texture drawn here in code (a four-pointed glint), so the example ships no art. Open the
//! inspector with `F12`, go to the **Particles** tab, click the sparkline of `size_over_life` or
//! the strip of `color_over_life`, and drag a key, double-click the plot, pick a preset, recolor a
//! stop: the glints change on the next frame.
//!
//!   BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=Particles \
//!     cargo run -p bevy_prism --example particle_curves --features inspector
//!
//! Check (`PRISM_EXIT_AFTER`): the live count of particles is the spawn rate times the mean life.
//! With `--features inspector` and `PRISM_INSPECTOR_CHECK=1` the script
//! (`support/curves_inspector.rs`) opens the Particles panel and edits the curve and the gradient
//! through the widgets' real events, checking by pixels that the rendered size and color change
//! and that no pipeline is rebuilt.
use std::time::Duration;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::{ParticleCurve, ParticleGradient, Spawn};
use bevy_prism::prelude::*;

/// The emitter type of the glints (one arena; `ParticleTypes::counters` reads its stats).
static SPARKS: EmitterType = EmitterType::new("curve_sparks");

#[cfg(feature = "inspector")]
#[path = "support/curves_inspector.rs"]
mod curves_inspector;

/// Spawns per second.
const RATE: f32 = 240.0;
/// Mean life of a glint (the module's `life` times a factor of mean 1).
const LIFE: f32 = 1.5;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/curve_sparks.wesl", capacity = 4096)]
pub struct CurveSparks {
    /// Climb speed, m/s.
    #[param(range = 0.5..=6.0)]
    pub rise: f32,
    /// Strength of the swirl around the axis.
    #[param(range = 0.0..=10.0)]
    pub swirl: f32,
    /// Radius of the spawn disc, m.
    #[param(range = 0.0..=1.5)]
    pub radius: f32,
    /// Mean life, s.
    #[param(range = 0.5..=3.0)]
    pub life: f32,
    /// Size of a glint at a size curve of 1, m.
    #[param(range = 0.05..=0.6)]
    pub base_size: f32,
    /// Multiplies the gradient.
    #[param]
    pub tint: LinearRgba,
    /// Size multiplier over the life.
    #[curve]
    pub size_over_life: ParticleCurve<f32>,
    /// Color over the life (linear; alpha is the glint's opacity).
    #[gradient]
    pub color_over_life: ParticleGradient,
}

impl CurveSparks {
    fn new() -> Self {
        let warm = |r, g, b, a| {
            let l: LinearRgba = Srgba::new(r, g, b, 1.0).into();
            LinearRgba::new(l.red, l.green, l.blue, a)
        };
        Self {
            rise: 2.4,
            swirl: 4.0,
            radius: 0.5,
            life: LIFE,
            base_size: 0.3,
            tint: LinearRgba::WHITE,
            size_over_life: ParticleCurve::keys([(0.0, 0.1), (0.25, 1.0), (1.0, 0.15)]),
            color_over_life: ParticleGradient::keys([
                (0.0, warm(1.0, 0.85, 0.4, 0.0)),
                (0.15, warm(1.0, 0.6, 0.15, 1.0)),
                (1.0, warm(0.55, 0.08, 0.02, 0.0)),
            ]),
        }
    }
}

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check `Time` advances 1/60 s per frame: the column fills (and the script waits for
    // it) at the same frame at 60 or 240 fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism: particle curves".into(),
                resolution: (1280, 800).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_vfx_module::<CurveSparks>()
    .insert_resource(ClearColor(Color::srgb(0.012, 0.014, 0.03)))
    .add_systems(Startup, setup)
    .add_systems(Update, verify);
    #[cfg(feature = "inspector")]
    app.insert_resource(curves_inspector::InspectorScript::from_env())
        .add_systems(Update, inspector_script.after(verify));
    app.run()
}

#[cfg(feature = "inspector")]
fn inspector_script(world: &mut World) {
    curves_inspector::run(world);
    let script = world.resource::<curves_inspector::InspectorScript>();
    if script.enabled {
        let (sok, text) = script.verdict();
        let mut check = world.resource_mut::<ExampleCheck>();
        let base = check.verdict().map(|(o, d)| (o, d.to_string()));
        check.set(
            base.as_ref().is_none_or(|(o, _)| *o) && sok,
            match base {
                Some((_, d)) => format!("{d} | {text}"),
                None => text,
            },
        );
    }
}

fn setup(
    mut commands: Commands,
    mut types: ResMut<ParticleTypes>,
    mut sets: ResMut<Assets<EmitterSet>>,
    mut modules: ResMut<Assets<CurveSparks>>,
    mut materials: ResMut<Assets<StdParticleMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let glint = materials.add(
        StdParticleMaterial::default()
            .with_texture(images.add(glint_texture()))
            .with_blend(Blend::Additive),
    );
    types
        .define(
            &SPARKS,
            Emitter::new(modules.add(CurveSparks::new()))
                .spawn(Spawn::rate(RATE))
                .sort(ParticleSort::None)
                .render(ParticleRender::billboard(glint))
                .with_stats(),
        )
        .expect("the module is registered");
    commands.spawn((
        VfxPlayer::new(sets.add(EmitterSet::single_of(SPARKS))),
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        // Looks a little to the right of the column, so it sits in the part of the window the
        // inspector (on the right) leaves free.
        Transform::from_xyz(1.7, 2.3, 8.5).looking_at(Vec3::new(1.7, 2.1, 0.0), Vec3::Y),
    ));
}

/// A four-pointed glint (a soft core and four thin streaks), drawn here in code.
fn glint_texture() -> Image {
    const N: u32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let uv = (Vec2::new(x as f32, y as f32) + 0.5) / N as f32 * 2.0 - 1.0;
            let r = uv.length();
            let core = (-r * r * 16.0).exp();
            let streak = (-(uv.x.abs() * 26.0 + uv.y.abs() * 2.6))
                .exp()
                .max((-(uv.y.abs() * 26.0 + uv.x.abs() * 2.6)).exp());
            let edge = 1.0 - ((r - 0.8) / 0.2).clamp(0.0, 1.0);
            let a = (core + 0.6 * streak).clamp(0.0, 1.0) * edge;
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

/// Check: the live count settles near rate x mean life (spawns are requested by the CPU at
/// `RATE` per second of the fixed step; each glint lives `LIFE` seconds on average).
fn verify(types: Res<ParticleTypes>, mut check: ResMut<ExampleCheck>) {
    let Some(stats) = types.counters(&SPARKS) else {
        return;
    };
    let want = RATE * LIFE;
    let alive = stats.alive as f32;
    // Only judge once the column has had time to fill (the readback lags a couple of frames).
    if stats.updates < 150 {
        return;
    }
    check.set(
        (alive - want).abs() < want * 0.35,
        format!("{alive} glints alive, expected about {want} ({RATE}/s x {LIFE} s)"),
    );
}
