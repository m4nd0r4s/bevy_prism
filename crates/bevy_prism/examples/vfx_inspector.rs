//! The VFX panel (VFX session V6): an effect to scrub, solo, mute, edit and save back, the particle
//! picker, the NaN check and the overdraw view, on a scene made of code and two `.vfx.ron` files.
//!
//! - `assets/vfx/inspector_demo.vfx.ron`: two emitters of one module (a warm and a cool spiral of
//!   glints) and a light whose color is the `tint` parameter. Two players play it side by side;
//!   `inspector_demo_warm.vfx.ron` inherits it and only says what differs.
//! - A particle emitter on an entity (a module built in code, for "Save as") and a few colliders and
//!   a force field (to draw as gizmos).
//!
//! ```sh
//! BEVY_ASSET_ROOT=crates/bevy_prism PRISM_INSPECTOR=VFX \
//!   cargo run -p bevy_prism --example vfx_inspector --features inspector
//! ```
//!
//! Open the inspector (`F12`), go to **VFX**: drag the timeline (every player of the effect follows),
//! tick *solo* or *mute* on an emitter or a track, change the `tint` parameter, press **Pick
//! particle** and click a glint in the scene: its attributes by name appear, and it is followed
//! until you press **Release**. In **Particles**, edit a module and press **Save** (a module of a
//! `.vfx.ron`: only the lines that differ are written) or **Save as...** (the module built in
//! code). The `debug` bar's *Mode* cycles the views (*overdraw* counts the particle fragments).
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step): the demo effect has live particles. With
//! `--features inspector` and `PRISM_INSPECTOR_CHECK=1` (`PRISM_EXIT_AFTER=1500`) the script
//! (`support/vfx_inspector_script.rs`) drives the panel through the controls' own messages and
//! checks, by pixels and counters: the scrub, solo and mute, a parameter edit, the module edit with
//! its unsaved marker, the save-back to a temporary copy (minimal diff, parent untouched) and its
//! reload, the picker, the per-type diagnostics, the NaN check with its highlight, and the overdraw
//! view.
use std::time::Duration;

use bevy::light::GlobalAmbientLight;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCheck, PrismExamplePlugin, fixed_step_under_check,
};
use bevy_prism::material::Blend;
use bevy_prism::particles::{
    ForceField, ParticleCollider, ParticleCurve, ParticleGradient, ParticleShape, ParticleTypes,
    Spawn, Stretch,
};
use bevy_prism::prelude::*;

#[cfg(feature = "inspector")]
#[path = "support/vfx_inspector_script.rs"]
mod script;

/// A spiral of glints. Named by `curve_sparks` in the `.vfx.ron` files.
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/curve_sparks.wesl", capacity = 1024)]
pub struct CurveSparks {
    /// Climb speed, m/s.
    #[param(range = 0.5..=6.0)]
    pub rise: f32,
    /// Strength of the swirl around the axis.
    #[param(range = -10.0..=10.0)]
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
    /// The entity emitter's module: green glints (built in code, so it has no file).
    fn green() -> Self {
        Self {
            rise: 2.0,
            swirl: 3.0,
            radius: 0.4,
            life: 1.4,
            base_size: 0.22,
            tint: LinearRgba::WHITE,
            size_over_life: ParticleCurve::keys([(0.0, 0.1), (0.3, 1.0), (1.0, 0.1)]),
            color_over_life: ParticleGradient::keys([
                (0.0, LinearRgba::new(0.4, 1.0, 0.5, 0.0)),
                (0.2, LinearRgba::new(0.2, 0.9, 0.35, 1.0)),
                (1.0, LinearRgba::new(0.02, 0.3, 0.1, 0.0)),
            ]),
        }
    }
}

/// A row of particles with NaN and Inf injected on purpose (`assets/vfx/inspector_glitch.wesl`).
#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/inspector_glitch.wesl", capacity = 256)]
pub struct Glitch {
    #[param]
    pub life: f32,
    /// Always 0: keeps the shader from constant-folding the NaN.
    #[param]
    pub zero: u32,
}

/// The emitter type of the entity emitter.
static GREEN: EmitterType = EmitterType::new("inspector_green");

/// Where the two players of the demo effect stand.
pub const LEFT: Vec3 = Vec3::new(-3.2, 0.0, 0.0);
/// See [`LEFT`].
pub const RIGHT: Vec3 = Vec3::new(3.2, 0.0, 0.0);
/// The camera.
pub const CAMERA: Vec3 = Vec3::new(0.0, 2.6, 11.0);

// The UI baselines of the UX overhaul (`PRISM_UI_BENCH=1`, in `--release`).
#[cfg(feature = "inspector")]
#[path = "support/ui_bench.rs"]
mod ui_bench;

fn main() -> AppExit {
    let mut app = App::new();
    fixed_step_under_check(&mut app, Duration::from_secs_f64(1.0 / 60.0));
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism: the VFX panel".into(),
                resolution: (1280, 800).into(),
                #[cfg(feature = "inspector")]
                present_mode: ui_bench::present_mode(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_vfx_module_data::<CurveSparks>()
    .add_vfx_module_data::<Glitch>()
    .insert_resource(ClearColor(Color::srgb(0.012, 0.014, 0.03)))
    .insert_resource(GlobalAmbientLight { brightness: 40.0, ..default() })
    .add_systems(Startup, setup)
    .add_systems(Update, verify);
    #[cfg(feature = "inspector")]
    app.insert_resource(script::InspectorScript::from_env())
        .add_systems(Update, inspector_script.after(verify));
    #[cfg(feature = "inspector")]
    if ui_bench::enabled() {
        use bevy_prism::inspector::Panel;
        ui_bench::install(&mut app, &[Panel::Particles, Panel::Vfx]);
    }
    app.run()
}

#[cfg(feature = "inspector")]
fn inspector_script(world: &mut World) {
    script::run(world);
    let s = world.resource::<script::InspectorScript>();
    if s.enabled {
        let (ok, text) = s.verdict();
        let mut check = world.resource_mut::<ExampleCheck>();
        check.set(ok, text);
    }
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    mut types: ResMut<ParticleTypes>,
    mut modules: ResMut<Assets<CurveSparks>>,
    mut materials: ResMut<Assets<StdParticleMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let demo: Handle<Vfx> = server.load("vfx/inspector_demo.vfx.ron");
    commands.spawn((
        VfxPlayer::new(demo.clone()),
        Name::new("demo-left"),
        Transform::from_translation(LEFT),
    ));
    commands.spawn((
        VfxPlayer::new(demo),
        Name::new("demo-right"),
        Transform::from_translation(RIGHT),
    ));
    // An emitter on an entity, with a module built in code.
    let material = materials.add(StdParticleMaterial::default().with_blend(Blend::Additive));
    types
        .define(
            &GREEN,
            Emitter::new(modules.add(CurveSparks::green()))
                .capacity(1024)
                .spawn(Spawn::rate(90.0))
                .render(ParticleRender::billboard(material))
                .with_stats(),
        )
        .expect("the module is registered");
    commands.spawn((
        ParticleEmitter::of(&GREEN),
        Name::new("green-entity"),
        Transform::from_xyz(0.0, 0.0, -4.0),
    ));

    // The scene: a ground the lights show on, colliders and a force field for the gizmos.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(30.0, 16.0))),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.32, 0.33, 0.35),
            perceptual_roughness: 1.0,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.0, -2.0),
    ));
    commands.spawn((ParticleCollider::sphere(0.9), Transform::from_xyz(5.0, 0.9, -1.5)));
    commands.spawn((ParticleCollider::plane(), Transform::IDENTITY));
    commands.spawn((
        ForceField { radius: Some(3.0), ..ForceField::wind(Vec3::X, 1.5) },
        Transform::from_xyz(-5.5, 1.5, -2.0),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        // Looks a little to the left, so the scene sits in the part of the window the inspector (on
        // the right) leaves free.
        Transform::from_translation(CAMERA).looking_at(Vec3::new(1.2, 1.7, 0.0), Vec3::Y),
    ));
}

/// Plays the glitch row (the NaN demo) once, at `at`.
pub fn spawn_glitch(world: &mut World, at: Vec3) -> Entity {
    let module = world.resource_mut::<Assets<Glitch>>().add(Glitch { life: 6.0, zero: 0 });
    let set = world.resource_mut::<Assets<EmitterSet>>().add(EmitterSet::single(
        Emitter::new(module)
            .capacity(256)
            .spawn(Spawn::burst(160))
            .max_lifetime(6.0)
            .render(ParticleRender::from_value(
                ParticleShape::Billboard,
                StdParticleMaterial::default(),
                Stretch::default(),
                None,
            ))
            .with_stats(),
    ));
    world.spawn((VfxPlayer::new(set), Name::new("glitch"), Transform::from_translation(at))).id()
}

/// Check: the demo effect is alive (the particles of its two emitters, and the entity emitter's).
fn verify(
    types: Res<ParticleTypes>,
    diag: Res<ParticleDiagnostics>,
    mut check: ResMut<ExampleCheck>,
) {
    let counters = types.counters(&GREEN);
    let Some(stats) = counters else { return };
    if stats.updates < 120 {
        return;
    }
    let live: Vec<u32> = diag.types.iter().map(|t| t.alive).collect();
    check.set(
        live.len() >= 3 && live.iter().all(|a| *a > 20),
        format!("{} emitter types alive: {live:?}", live.len()),
    );
}
