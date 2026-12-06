//! Systems (VFX session V4): an explosion authored as data, `assets/vfx/explosion.vfx.ron`, played by
//! `VfxPlayer` from a `Handle<Vfx>`. Original art, all of it procedural.
//!
//! - **Emitters**: a fireball (HDR puffs cooling from white to the effect's color), smoke (lit, sorted
//!   back to front), sparks (stretched streaks) and mesh debris. Each names a particle module with
//!   `type:` and a material (a `.mat.ron`, or an inline body); only the modules are Rust.
//! - **Tracks**: a flash of light, a shockwave shell (a mesh flash), a camera shake, a pulse of the
//!   camera's post effect, a scorch decal and an event for the game's audio.
//! - **Parameters**: `color`, `scale` and `intensity`, typed and named. A player sets its own
//!   (`with_param`); they reach the shaders through the instance's `vec4`s, the light and the
//!   shockwave through their tracks, and the sparks' module through a set-level binding.
//! - **Quality and LOD**: `VfxQuality` scales the spawners and switches what needs more than particles
//!   off at Low; the explosion has a distance LOD. `explosion_small.vfx.ron` inherits the big one.
//!
//! Look (prism-cdw.16): a sunset sky dome and dark wet basalt paving (`support/look.rs`), a low warm sun, fog.
//!
//! Check (`PRISM_EXIT_AFTER=200`, fixed 1/60 s step), by pixels and counters:
//! 1. **the light flash raises the scene's brightness, then it decays**: a patch of ground, before,
//!    at the peak and a second later;
//! 2. **the shake moves the camera, then settles**: the camera's rendered pose against its own
//!    `Transform`, at the peak and after the trauma is gone;
//! 3. **parameters change the color**: two explosions of one `Vfx`, one with the default (orange)
//!    and one with `color` set to blue, each fireball's red-blue balance;
//! 4. **a quality change alters the particle counts**: the fireball's spawns at Low against High
//!    (read from the GPU counters);
//! 5. **a hot reload of the `.vfx.ron` applies**: a copy of a looping effect is rewritten at run time
//!    (the spawn rate and the light), reloaded, and the live player spawns at the new rate without
//!    having restarted;
//! 6. the post pulse peaked and went back to zero, the event fired once per explosion, and every
//!    track left its mark (decals, shells).
//!
//!   cargo run -p bevy_prism --example vfx_explosion --release
//!   PRISM_EXIT_AFTER=200 cargo run -p bevy_prism --example vfx_explosion   # exits and prints PASS
//!   Space plays an explosion where the cursor is; Q cycles the quality level.
use std::time::Duration;

use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::pbr::decal::ForwardDecal;
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, RecordPreset,
    fixed_step_under_check, world_to_capture,
};
use bevy_prism::prelude::*;

#[path = "support/look.rs"]
mod look;

/// A chunk of debris: the mesh renderer turns it to `axis` and spins it by `rotation`.
#[derive(ParticleLayout, Clone, Copy)]
struct Chunk {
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
    #[particle(rotation)]
    rotation: f32,
    #[particle(axis)]
    axis: Vec3,
    /// Spin rate (rad/s): a custom attribute.
    spin: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/explosion_fire.wesl", capacity = 512)]
struct ExplosionFire {
    #[param]
    speed: f32,
    #[param]
    life: f32,
    #[param]
    lift: f32,
    #[param]
    drag: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    heat: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/explosion_smoke.wesl", capacity = 512)]
struct ExplosionSmoke {
    #[param]
    speed: f32,
    #[param]
    rise: f32,
    #[param]
    life: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    tone: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/explosion_sparks.wesl", capacity = 512)]
struct ExplosionSparks {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[param]
    drag: f32,
    /// Bound to the Vfx's `intensity` (set-level).
    #[param]
    glow: f32,
    #[gradient]
    heat: ParticleGradient,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(layout = Chunk, shader = "vfx/explosion_debris.wesl", capacity = 64)]
struct ExplosionDebris {
    #[param]
    speed: f32,
    #[param]
    gravity: f32,
    #[gradient]
    tone: ParticleGradient,
}

/// The post pulse's effect (`assets/post/blast_flash.wesl`): a radial zoom blur and a flash of the
/// blast's color. It returns the whole effect; its own `strength` fades it, and the Vfx's
/// `PostPulse(effect: "blast_flash", ..)` track drives that weight by name (the camera's other post
/// effects, if it had any, would not be touched).
#[derive(PostProcessMaterial, Component, Clone)]
#[post(shader = "post/blast_flash.wesl", stage = BeforeTonemap)]
struct BlastFlash {
    /// Screen position of the blast (`xy`, 0..1).
    #[param]
    center: Vec4,
    #[param]
    color: LinearRgba,
    #[param]
    zoom: f32,
    #[param]
    glow: f32,
    /// The effect's own weight: 0 at rest, pulsed by the explosion.
    #[weight]
    strength: f32,
}

/// The shockwave shell's material (`assets/materials/vfx_shell.wesl`): an ordinary unlit additive
/// `SurfaceMaterial`. The Vfx's `MeshFlash` track draws with a copy of it and drives its `tint` and
/// `strength` by name (`material_params` in `explosion.vfx.ron`).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
#[material(
    shader = "materials/vfx_shell.wesl",
    name = "shock_shell",
    model = Unlit,
    blend = Additive,
    prepass = false,
    shadows = false,
    depth_write = false,
    cull = None
)]
struct ShockShell {
    #[param]
    tint: LinearRgba,
    #[param]
    strength: f32,
    #[param]
    rim: f32,
}

#[derive(Resource)]
struct Effects {
    explosion: Handle<Vfx>,
    small: Handle<Vfx>,
}

/// Collects the game's events (the audio would play on these).
#[derive(Resource, Default)]
struct Heard(Vec<VfxEvent>);

const FRAME: f32 = 1.0 / 60.0;
const LEFT: Vec3 = Vec3::new(-3.6, 0.0, 0.0);
const RIGHT: Vec3 = Vec3::new(3.6, 0.0, 0.0);
const BACK: Vec3 = Vec3::new(0.0, 0.0, -7.0);
const HOT_AT: Vec3 = Vec3::new(7.5, 0.0, -9.0);
const HOT_FILE: &str = "vfx/explosion_hot_copy.vfx.ron";
const CAMERA: Vec3 = Vec3::new(0.0, 3.4, 15.0);
/// The seed of the two colored explosions (`PRISM_EXPLOSION_SEED` overrides it).
const SEED: u32 = 7;

fn main() -> AppExit {
    let mut app = App::new();
    // Under the check, time advances 1/60 s per frame: the script runs the same at any fps.
    fixed_step_under_check(&mut app, Duration::from_secs_f64(f64::from(FRAME)));
    // The check starts at Low quality (and warms the pipelines up with a cheap explosion); a game
    // would insert whatever its settings menu says.
    let start_quality = if std::env::var_os("PRISM_EXIT_AFTER").is_some() {
        QualityLevel::Low
    } else {
        QualityLevel::High
    };
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — vfx_explosion (Vfx assets, tracks, parameters, quality)".into(),
                resolution: (1200, 640).into(),
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .insert_resource(VfxQuality::from_level(start_quality))
    .insert_resource(ClearColor(Color::srgb(0.02, 0.025, 0.04)))
    .init_resource::<Heard>()
    .init_resource::<Script>()
    .add_vfx_module_data::<ExplosionFire>()
    .add_vfx_module_data::<ExplosionSmoke>()
    .add_vfx_module_data::<ExplosionSparks>()
    .add_vfx_module_data::<ExplosionDebris>()
    .add_post_process_material::<BlastFlash>()
    .add_surface_material_asset::<ShockShell>()
    .add_surface_material::<look::SkyDome>()
    .add_surface_material::<look::Ground>()
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.45, 0.5, 0.8),
        brightness: 170.0,
        ..default()
    })
    .add_systems(Startup, (setup, scene))
    .add_systems(Update, (listen, play_by_hand, look::sky_follow));
    if std::env::var_os("PRISM_EXIT_AFTER").is_some() {
        app.add_systems(Update, (drive, verify).chain());
    } else {
        // Interactive: explosions play on their own until the first key press, and a hint says
        // what the keys do (nothing happens in this scene until something explodes).
        app.init_resource::<AutoPlay>().add_systems(Update, (auto_play, update_hint).chain());
    }
    app.insert_resource(record_preset());
    app.run()
}

fn setup(mut commands: Commands, server: Res<AssetServer>) {
    commands.insert_resource(Effects {
        explosion: server.load("vfx/explosion.vfx.ron"),
        small: server.load("vfx/explosion_small.vfx.ron"),
    });
}

/// Ground, a few blocks to light and a dim sun; the camera has everything an explosion's tracks
/// can act on: a `CameraShake`, a `PostPulseTarget` with its post effect, and the depth prepass
/// the scorch decal and the soft smoke need.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut grounds: ResMut<Assets<look::Ground>>,
    mut skies: ResMut<Assets<look::SkyDome>>,
) {
    let matte =
        |c: Color| StandardMaterial { base_color: c, perceptual_roughness: 0.85, ..default() };
    // The look: a sunset behind the blast, dark basalt paving that the fire shimmers in.
    look::spawn_sky(
        &mut commands,
        &mut meshes,
        &mut skies,
        look::SkyDome::backdrop(
            LinearRgba::rgb(0.5, 0.2, 0.09),
            LinearRgba::rgb(0.006, 0.01, 0.03),
            LinearRgba::rgb(1.0, 0.42, 0.16),
            Vec3::new(-0.55, 0.06, -0.83),
            0.6,
            0.55,
        ),
    );
    look::spawn_ground(
        &mut commands,
        &mut meshes,
        &mut grounds,
        look::Ground::paving(
            LinearRgba::rgb(0.035, 0.034, 0.036),
            LinearRgba::rgb(0.07, 0.06, 0.055),
            0.28,
            0.35,
        ),
        200.0,
    );
    let block = meshes.add(Cuboid::new(1.4, 2.6, 1.4));
    for (x, z) in [(-7.4, -2.5), (7.2, -3.0), (0.2, -4.5)] {
        commands.spawn((
            Mesh3d(block.clone()),
            MeshMaterial3d(mats.add(matte(Color::srgb(0.38, 0.4, 0.46)))),
            Transform::from_xyz(x, 1.3, z),
        ));
    }
    commands.spawn((
        // A low, warm sun from the left (the sky's glow side) and a little behind.
        DirectionalLight { illuminance: 2600.0, color: Color::srgb(1.0, 0.62, 0.4), ..default() },
        Transform::from_xyz(-9.0, 4.5, -3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_translation(CAMERA).looking_at(Vec3::new(0.0, 1.3, 0.0), Vec3::Y),
        Msaa::Off,
        DistanceFog {
            color: Color::srgb(0.2, 0.1, 0.085),
            directional_light_color: Color::srgb(1.0, 0.5, 0.25),
            directional_light_exponent: 14.0,
            falloff: FogFalloff::Exponential { density: 0.014 },
        },
        DepthPrepass,
        CameraShake::default(),
        PostPulseTarget::default(),
        BlastFlash {
            center: Vec4::new(0.5, 0.58, 0.0, 0.0),
            color: LinearRgba::new(1.0, 0.7, 0.4, 1.0),
            zoom: 0.07,
            glow: 0.5,
            strength: 0.0,
        },
    ));
}

fn listen(mut events: MessageReader<VfxEvent>, mut heard: ResMut<Heard>) {
    heard.0.extend(events.read().cloned());
}

/// The explosions that play on their own in interactive mode, until the first key press or click.
#[derive(Resource)]
struct AutoPlay {
    timer: Timer,
    count: usize,
    running: bool,
}

impl Default for AutoPlay {
    fn default() -> Self {
        // The first one comes after a moment, then one every 2.5 seconds.
        let mut timer = Timer::from_seconds(2.5, TimerMode::Repeating);
        timer.set_elapsed(Duration::from_secs_f32(2.1));
        Self { timer, count: 0, running: true }
    }
}

/// Where the automatic explosions go (on the ground, in view of the camera).
const AUTO_SPOTS: [Vec3; 6] = [
    Vec3::new(-3.6, 0.0, 0.0),
    Vec3::new(3.6, 0.0, 0.0),
    Vec3::new(0.0, 0.0, -7.0),
    Vec3::new(-8.0, 0.0, -4.0),
    Vec3::new(7.5, 0.0, 2.0),
    Vec3::new(0.0, 0.0, 3.0),
];

/// Plays an explosion every few seconds, cycling through the spots and the kinds (the default
/// colors, blue, the small variant), until a key or a mouse button is pressed.
fn auto_play(
    mut commands: Commands,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    effects: Res<Effects>,
    mut auto: ResMut<AutoPlay>,
) {
    if !auto.running {
        return;
    }
    if keys.get_just_pressed().next().is_some() || mouse.get_just_pressed().next().is_some() {
        auto.running = false;
        return;
    }
    if !auto.timer.tick(time.delta()).just_finished() {
        return;
    }
    let at = Transform::from_translation(AUTO_SPOTS[auto.count % AUTO_SPOTS.len()]);
    match auto.count % 3 {
        0 => {
            commands.play_vfx(effects.explosion.clone(), at);
        }
        1 => {
            commands.spawn((
                VfxPlayer::new(effects.explosion.clone())
                    .despawn_when_finished()
                    .with_param("color", LinearRgba::new(0.1, 0.35, 1.0, 1.0)),
                at,
            ));
        }
        _ => {
            commands.play_vfx(effects.small.clone(), at);
        }
    }
    info!("vfx_explosion: automatic explosion {} at {:?}", auto.count + 1, at.translation);
    auto.count += 1;
}

/// The controls, in the window's title (the examples do not enable `bevy_ui`: a HUD would cost the
/// whole workspace a feature).
fn update_hint(
    auto: Res<AutoPlay>,
    quality: Res<VfxQuality>,
    mut window: Single<&mut Window, With<bevy::window::PrimaryWindow>>,
) {
    let mode = if auto.running {
        "explosions play on their own, press any key or click to take over"
    } else {
        "your turn"
    };
    let title = format!(
        "vfx_explosion: {mode} | Space: explosion under the pointer, Shift+Space: a small one, \
         Q: next quality level (now {})",
        quality.level.name()
    );
    if window.title != title {
        window.title = title;
    }
}

/// Space: an explosion where the pointer is; Q: the next quality level (a settings menu).
fn play_by_hand(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    effects: Res<Effects>,
    mut quality: ResMut<VfxQuality>,
) {
    if keys.just_pressed(KeyCode::KeyQ) {
        let next = QualityLevel::ALL[(quality.level as usize + 1) % 4];
        quality.set_level(next);
        info!("VfxQuality: {}", next.name());
    }
    if keys.just_pressed(KeyCode::Space)
        && let Some(cursor) = window.cursor_position()
        && let Ok(ray) = camera.0.viewport_to_world(camera.1, cursor)
        && let Some(d) = ray.intersect_plane(Vec3::ZERO, InfinitePlane3d::new(Vec3::Y))
    {
        let at = ray.get_point(d);
        let handle = if keys.pressed(KeyCode::ShiftLeft) {
            effects.small.clone()
        } else {
            effects.explosion.clone()
        };
        commands.play_vfx(handle, Transform::from_translation(at));
    }
}

// ------------------------------------------------------------------------------------------------
// The script
// ------------------------------------------------------------------------------------------------

#[derive(Resource, Default)]
struct Script {
    frame: u32,
    /// The frame all four fireball/smoke/spark/debris types had run (the pipelines are compiled).
    ready: Option<u32>,
    /// `born` of the fireball type before and after each quality sample: `(low_before, low_after,
    /// high_before, high_after)`.
    born: [Option<u32>; 4],
    /// Frame the High explosions were played at.
    started: Option<u32>,
    /// Hot reload: the copy's type's `born` at the window edges, and the player's clock.
    hot: [Option<u32>; 4],
    hot_time: [Option<f32>; 2],
    hot_player: Option<Entity>,
    /// Peak camera displacement, the weight peak, the displacement after settling, the last pulse.
    shake_peak: f32,
    shake_after: Option<f32>,
    pulse_peak: f32,
    pulse_after: Option<f32>,
    /// The shell: the strongest `strength` seen, the tint it had and how many were still visible
    /// after the effect.
    shell_peak: f32,
    shell_tint: Option<LinearRgba>,
    shell_after: Option<usize>,
    /// Measured numbers, for the verdict.
    light: Option<(f32, f32, f32)>,
    colors: Option<(f32, f32)>,
    leftovers: Option<(usize, usize)>,
    asked: Vec<(&'static str, u32)>,
}

/// The text of the hot-reload copy: a looping, track-less fireball of the explosion's modules and
/// materials, spawning `rate` per second.
fn hot_copy(rate: f32, light: &str) -> String {
    format!(
        r#"// vfx_explosion: a copy that the check rewrites while the example runs.
(
    duration: 100.0,
    params: {{ "color": Color(Rgba(1.0, 0.42, 0.08, 1.0)), "scale": Float(1.0), "intensity": Float(1.0) }},
    emitters: {{
        "fire": (
            module: (
                type: "explosion_fire",
                params: (
                    speed: 2.0, life: 1.2, lift: 1.5, drag: 1.6,
                    size_over_life: Smooth([(0.0, 0.5), (0.3, 1.5), (1.0, 2.0)]),
                    heat: Keys([(0.0, Rgba(3.0, 2.4, 1.6, 1.0)), (0.4, Rgba(1.0, 0.7, 0.5, 0.8)), (1.0, Rgba(0.1, 0.07, 0.06, 0.0))]),
                ),
            ),
            capacity: 512, max_lifetime: 2.0, stats: true,
            spawn: [Rate(per_second: {rate})],
            render: Billboard(material: "materials/vfx_fire.mat.ron"),
        ),
    }},
    tracks: {{ "glow": Light(intensity: Constant(60000.0), duration: 100.0, color: {light}, range: 6.0, offset: (0.0, 1.5, 0.0)) }},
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

/// The fireball's `born` counter and where it is, by `types_of_module` order: the first type of the
/// module is the explosion's, the second is the hot copy's.
fn born(types: &ParticleTypes, nth: usize) -> Option<u32> {
    let ty = *types.types_of_module("explosion_fire").get(nth)?;
    types.counters(&ty).map(|c| c.born)
}

/// Mean of red minus blue over the clearly colored, bright pixels within `r` pixels of `at`.
fn chroma(img: &Image, at: Vec2, r: i32) -> f32 {
    let (mut sum, mut n) = (0.0f32, 0u32);
    for y in -r..=r {
        for x in -r..=r {
            let (px, py) = ((at.x as i32 + x), (at.y as i32 + y));
            if px < 0 || py < 0 || px >= img.width() as i32 || py >= img.height() as i32 {
                continue;
            }
            let c =
                img.get_color_at(px as u32, py as u32).map(|c| c.to_linear()).unwrap_or_default();
            let d = c.red - c.blue;
            if c.red.max(c.blue) > 0.25 && d.abs() > 0.08 {
                sum += d;
                n += 1;
            }
        }
    }
    if n < 50 { 0.0 } else { sum / n as f32 }
}

fn probe_luma(img: &Image, at: Vec2, r: f32) -> f32 {
    let c = bevy_prism::example::mean_color(img, at, r);
    0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue
}

/// Plays `h` once at `at`.
fn play(commands: &mut Commands, h: &Handle<Vfx>, at: Vec3) -> Entity {
    commands.play_vfx(h.clone(), Transform::from_translation(at)).id()
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    server: Res<AssetServer>,
    effects: Res<Effects>,
    types: Res<ParticleTypes>,
    diag: Res<ParticleDiagnostics>,
    mut script: ResMut<Script>,
    mut quality: ResMut<VfxQuality>,
    mut caps: ResMut<ExampleCaptures>,
    camera: Single<(&Transform, &GlobalTransform, &BlastFlash), With<ExampleCaptureCamera>>,
    mut keep: Local<Option<RemoveCopy>>,
    players: Query<&VfxPlayer>,
    shells: Query<(&MeshMaterial3d<ShockShell>, &Visibility)>,
    shell_materials: Res<Assets<ShockShell>>,
) {
    script.frame += 1;
    let f = script.frame;
    // The copy the hot-reload check rewrites: written before anything loads it.
    if f == 1 {
        let _ =
            std::fs::write(assets_dir().join(HOT_FILE), hot_copy(20.0, "Rgba(1.0, 0.1, 0.1, 1.0)"));
        *keep = Some(RemoveCopy);
    }
    // 1. Low quality: a cheap explosion warms the pipelines up (nothing but particles plays at Low).
    if f == 1 {
        play(&mut commands, &effects.explosion, BACK);
    }
    let all_running = ["explosion_fire", "explosion_smoke", "explosion_sparks", "explosion_debris"]
        .iter()
        .all(|m| diag.types.iter().any(|t| t.name.contains(m) && t.dispatches > 0));
    if script.ready.is_none() && all_running && f > 2 {
        script.ready = Some(f);
    }
    let Some(r) = script.ready else { return };
    let d = f - r;
    // Hot copy: loaded and played as soon as the pipelines are ready.
    if d == 1 {
        let h: Handle<Vfx> = server.load(HOT_FILE);
        script.hot_player = Some(play(&mut commands, &h, HOT_AT));
        caps.request(&mut commands, "base");
        script.born[0] = born(&types, 0);
    }
    // Quality sample: one explosion at Low, then High.
    if d == 2 {
        play(&mut commands, &effects.explosion, Vec3::new(0.0, 0.0, -3.0));
    }
    if d == 18 {
        script.born[1] = born(&types, 0);
        script.born[2] = script.born[1];
        quality.set_level(QualityLevel::High);
    }
    if d == 20 {
        // The same file at High: the left one with its own defaults, the right one blue. Both have
        // the **same seed**, so they are the same explosion in two colors: the particles are in
        // the same places, and what the pair measures is the `color` parameter and nothing else.
        let seed =
            std::env::var("PRISM_EXPLOSION_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(SEED);
        commands.spawn((
            VfxPlayer::new(effects.explosion.clone()).despawn_when_finished().with_seed(seed),
            Transform::from_translation(LEFT),
        ));
        commands.spawn((
            VfxPlayer::new(effects.explosion.clone())
                .despawn_when_finished()
                .with_seed(seed)
                .with_param("color", LinearRgba::new(0.1, 0.35, 1.0, 1.0)),
            Transform::from_translation(RIGHT),
        ));
        script.started = Some(f);
    }
    if d == 32 {
        script.born[3] = born(&types, 0);
    }
    let Some(s) = script.started.map(|s| f - s) else {
        // Before the explosions: the hot copy's first window.
        return hot_windows(&mut script, &types, &server, &players, d);
    };
    // Captures: the light at its peak (a few consecutive frames), the colors, a second later.
    for (name, at) in [("peak0", 1), ("peak1", 2), ("peak2", 3), ("color", 30), ("late", 75)] {
        if s == at {
            caps.request(&mut commands, name);
            script.asked.push((name, f));
        }
    }
    // The shake: the camera as rendered against its own transform.
    let shown = camera.1.translation().distance(camera.0.translation);
    // The shockwave shell, a `SurfaceMaterial` driven by the track: its strength follows the curve
    // (1.4 at the start) and its tint is the explosion's `color` parameter, not the file's default.
    if s <= 40 {
        for (m, v) in &shells {
            if *v != Visibility::Hidden
                && let Some(m) = shell_materials.get(&m.0)
            {
                script.shell_peak = script.shell_peak.max(m.strength);
                script.shell_tint = Some(m.tint);
            }
        }
    }
    if s == 70 {
        script.shell_after = Some(shells.iter().filter(|(_, v)| **v != Visibility::Hidden).count());
    }
    if s <= 40 {
        script.shake_peak = script.shake_peak.max(shown);
        script.pulse_peak = script.pulse_peak.max(camera.2.strength);
    }
    if s == 70 {
        script.shake_after = Some(shown);
        script.pulse_after = Some(camera.2.strength);
    }
    hot_windows(&mut script, &types, &server, &players, d);
}

/// The hot-reload check: the copy spawns 20 a second; at `d = 50` its file is rewritten (100 a
/// second and a green light) and reloaded; the same 30-frame windows before and after.
fn hot_windows(
    script: &mut Script,
    types: &ParticleTypes,
    server: &AssetServer,
    players: &Query<&VfxPlayer>,
    d: u32,
) {
    let time = script.hot_player.and_then(|e| players.get(e).ok().map(|p| p.time()));
    match d {
        16 => {
            script.hot[0] = born(types, 1);
            script.hot_time[0] = time;
        }
        46 => script.hot[1] = born(types, 1),
        50 => {
            let _ = std::fs::write(
                assets_dir().join(HOT_FILE),
                hot_copy(100.0, "Rgba(0.1, 1.0, 0.1, 1.0)"),
            );
            server.reload(HOT_FILE);
        }
        64 => script.hot[2] = born(types, 1),
        94 => {
            script.hot[3] = born(types, 1);
            script.hot_time[1] = time;
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn verify(
    caps: Res<ExampleCaptures>,
    heard: Res<Heard>,
    mut script: ResMut<Script>,
    cam: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    decals: Query<(), With<ForwardDecal>>,
    mut check: ResMut<ExampleCheck>,
    lights: Query<(&PointLight, &Visibility)>,
) {
    let project = |image: &Image, p: Vec3| world_to_capture((cam.0, cam.1), &window, image, p);
    // PRISM_SAVE_CAPTURES=dir saves the check's captures (for the guide's screenshots).
    if script.frame == 150
        && let Some(dir) = std::env::var_os("PRISM_SAVE_CAPTURES")
    {
        for name in ["base", "peak1", "peak2", "color", "late"] {
            if let Some(img) = caps.get(name)
                && let Ok(d) = img.clone().try_into_dynamic()
            {
                let _ = d
                    .to_rgb8()
                    .save(std::path::Path::new(&dir).join(format!("vfx_explosion_{name}.png")));
            }
        }
    }
    // 1. Light: a patch of ground in front of the explosions, before, at the peak and later.
    if script.light.is_none()
        && let (Some(base), Some(p0), Some(p1), Some(p2), Some(late)) = (
            caps.get("base"),
            caps.get("peak0"),
            caps.get("peak1"),
            caps.get("peak2"),
            caps.get("late"),
        )
        && let Some(at) = project(base, Vec3::new(0.0, 0.0, 6.0))
    {
        let l = |i: &Image| probe_luma(i, at, 28.0);
        let peak = l(p0).max(l(p1)).max(l(p2));
        script.light = Some((l(base), peak, l(late)));
    }
    // 3. Parameters: the red-blue balance of the colored pixels (the bright, clearly red or blue
    // ones: the white core and the grey smoke say nothing) around each fireball.
    if script.colors.is_none()
        && let Some(img) = caps.get("color")
        && let (Some(a), Some(b)) = (
            project(img, LEFT + Vec3::new(0.0, 1.0, 0.0)),
            project(img, RIGHT + Vec3::new(0.0, 1.0, 0.0)),
        )
    {
        script.colors = Some((chroma(img, a, 130), chroma(img, b, 130)));
    }
    // 6. What the tracks left: scorch decals, the light shells go back to the pool hidden.
    if script.frame.is_multiple_of(10) {
        let hidden = lights.iter().filter(|(_, v)| **v == Visibility::Hidden).count();
        script.leftovers = Some((decals.iter().count(), hidden));
    }
    // The verdict, from 95 frames after the explosions.
    let done = script.started.is_some_and(|s| script.frame >= s + 95 + 6);
    if !done {
        return;
    }
    let (b0, b1, b2, b3) = (script.born[0], script.born[1], script.born[2], script.born[3]);
    let low = b1.zip(b0).map(|(a, b)| a.saturating_sub(b));
    let high = b3.zip(b2).map(|(a, b)| a.saturating_sub(b));
    let h = script.hot;
    let hot_rates =
        h[1].zip(h[0]).zip(h[3].zip(h[2])).map(|((a1, a0), (b1, b0))| (a1 - a0, b1 - b0));
    let hot_clock = script.hot_time[0].zip(script.hot_time[1]);
    let light_ok = script.light.is_some_and(|(base, peak, late)| {
        peak > 1.6 * base && peak > base + 0.08 && late < base + 0.5 * (peak - base)
    });
    let shake_ok = script.shake_peak > 0.03 && script.shake_after.is_some_and(|v| v < 1e-3);
    // The pair matters, not each value alone: the debris and the smoke take no color parameter, and
    // the scorch decal and the neighbour's light are warm, so they push the blue fireball's balance
    // by an amount that depends on the seed (-0.05 to +0.03 over seeds 1 to 4; `PRISM_EXPLOSION_SEED`).
    // The two explosions share a seed, so their difference is the parameter alone: 0.33 to 0.38 over
    // the same seeds, which the 0.25 leaves room under.
    let color_ok = script.colors.is_some_and(|(left, right)| left > 0.1 && left - right > 0.25);
    let quality_ok = low.zip(high).is_some_and(|(l, h)| l > 0 && h >= 2 * 140 && h >= 3 * 2 * l);
    let hot_ok = hot_rates.is_some_and(|(a, b)| a >= 8 && b >= 3 * a)
        && hot_clock.is_some_and(|(a, b)| b > a + 1.0);
    let post_ok = script.pulse_peak > 0.9 && script.pulse_after.is_some_and(|v| v < 0.01);
    // The explosion's `color` parameter is (1.0, 0.42, 0.08): the file's own default tint has 0.7 in
    // green, so a lower green means the parameter reached the material.
    let shell_ok = script.shell_peak > 1.2
        && script.shell_tint.is_some_and(|t| t.green < 0.6)
        && script.shell_after == Some(0);
    let heard_ok = heard.0.iter().filter(|e| e.name == "ExplosionStarted").count() == 4;
    let tracks_ok = script.leftovers.is_some_and(|(decals, hidden)| decals >= 2 && hidden >= 1);
    check.set(
        light_ok && shake_ok && color_ok && quality_ok && hot_ok && post_ok && shell_ok && heard_ok && tracks_ok,
        format!(
            "ground brightness before / at the flash / a second later: {:?}; camera shake (m shown at the peak, after): ({:.3}, {:?}); \
             fireball red-blue, default vs color=blue: {:?}; fireball spawns per explosion at Low vs High: {:?} vs {:?}/2; hot reload: spawns per 30 \
             frames before and after the rewrite: {:?}, the player's clock {:?}; post pulse peak/after: ({:.2}, {:?}); shell strength peak, tint, visible after: ({:.2}, {:?}, {:?}); \
             `ExplosionStarted` heard {}; decals and hidden lights: {:?}",
            script.light, script.shake_peak, script.shake_after, script.colors, low, high, hot_rates, hot_clock,
            script.pulse_peak, script.pulse_after, script.shell_peak, script.shell_tint, script.shell_after, heard.0.iter().filter(|e| e.name == "ExplosionStarted").count(),
            script.leftovers
        ),
    );
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(10.0).warmup(1.0).xfade(1.5).bloom(0.2).poster(0.14).orbit(
        Vec3::new(0.0, 1.5, 0.0),
        14.0,
        1.9,
        0.0,
        16.0,
    )
}
