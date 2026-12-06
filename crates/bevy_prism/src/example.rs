//! Support for examples and smoke tests: [`PrismExamplePlugin`] and [`ExampleCheck`].
//!
//! It lives outside the [`prelude`](crate::prelude) and is not needed to use Prism. The
//! repository's examples use it to exit on their own, check something and print `PASS`/`FAIL`,
//! without spending lines of the example itself on that.
//!
//! Environment variables (`--frames N` on the command line is also accepted):
//!
//! | Variable | Effect |
//! |---|---|
//! | `PRISM_EXIT_AFTER=N` | exits after `N` frames, prints the frame time and `PASS`/`FAIL`/`SKIP` (exit code 0, 1 or [`SKIP_EXIT_CODE`], if `main` returns the [`AppExit`]) |
//! | `PRISM_SCREENSHOT=file.png` | at frame `N`, saves a screenshot of the primary window (or of the offscreen image, see below) before exiting |
//! | `PRISM_CAPTURE=window` | with `PRISM_EXIT_AFTER`, captures the window instead of the offscreen image (see below) |
//! | `PRISM_NO_VSYNC=1` | `PresentMode::AutoNoVsync` (for performance measurements) |
//! | `PRISM_SCALE_FACTOR=f` | fixes the window's scale factor (e.g. `1` = 1 physical pixel per logical pixel on a Retina display; to measure performance independently of the display) |
//! | `PRISM_RECORD=<secs>` | recording mode: fixed 1/60 s step, every frame of the capture camera saved as a PNG, for a seamless website loop (see [`record`], `scripts/record.sh`) |
//! | `PRISM_EXIT_AFTER` (time) | the examples with a time-based check call [`fixed_step_under_check`]: `Time` advances a fixed step per frame, so the result does not depend on the fps |
//! | `F11` (key) | toggles borderless fullscreen (the example windows are resizable) |
//! | `PRISM_GPU_TIMINGS_NODES=1` | with `PRISM_GPU_TIMINGS=1`, also prints the mean GPU time of each node (the dispatches of a frame, by name) |
//! | `PRISM_GPU_TIMINGS=1` | enables the [`PrismTimings`](prism_compute::PrismTimings) and prints the mean GPU time per frame in the output (sum of Prism's nodes; with timings enabled, one compute pass per dispatch) |
//!
//! ```no_run
//! use bevy::prelude::*;
//! use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
//! use bevy_prism::prelude::*;
//!
//! fn verify(mirror: Single<&CpuMirror<u32>>, mut check: ResMut<ExampleCheck>) {
//!     if let Some(&[n]) = mirror.latest() {
//!         check.set(n > 0, format!("counter = {n}"));
//!     }
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
//!     .add_systems(Update, verify)
//!     .run();
//! ```
//!
//! For per-pixel checks, [`ExampleCaptures`] stores captures requested with
//! [`ExampleCaptures::request`], and [`mean_color`] averages a region.
//!
//! ## Offscreen captures
//!
//! With the Mac's screen locked (or without a compositor), window capture comes back black. So,
//! under `PRISM_EXIT_AFTER`, the camera marked with [`ExampleCaptureCamera`] renders into an image
//! (`RenderTarget::Image`, with scale factor 1: use [`world_to_capture`] to convert positions),
//! and a presentation camera shows that image in the window. The image has the size
//! **requested** by the example (`WindowPlugin::primary_window.resolution` × the display's scale
//! factor), not the actual window size: the window manager may open the window at another size
//! (on a small screen, 864×957 instead of 1200×640) and scripts must not depend on that
//! (prism-0cz.45). In the window, the whole image is shown, with black bars if the aspect ratio
//! differs. Captures and `PRISM_SCREENSHOT` read the image, which depends on neither the window
//! nor the display. Consequence: there are **two** cameras; the example's queries must filter by
//! the marker (`Single<&Camera, With<ExampleCaptureCamera>>`).
//!
//! **Cost.** The offscreen mode is for checks, not for performance numbers: in `grass` (release,
//! `PRISM_NO_VSYNC=1`) the frame goes from 8.4 ms in window mode to 12.0 ms offscreen. It is not
//! the main world's CPU (the presentation camera's cascades cost ~0.2 us per frame; the harness'
//! CPU time changes by ~0.05 ms) but the GPU and the presentation: the scene renders into an
//! image and a second camera presents it. Measure performance with `PRISM_CAPTURE=window` (note
//! that macOS paces a window at the display's refresh even without vsync) or read Prism's own GPU
//! time with `PRISM_GPU_TIMINGS=1` (prism-0cz.27, `docs/phase-5-design.md`).
//!
//! If a capture still comes back all black, or never arrives, a failed check becomes
//! `SKIP (capture unavailable: <reason>)`, with exit code [`SKIP_EXIT_CODE`], never a false
//! `PASS`. An example can also skip explicitly with [`ExampleCheck::skip`].
//!
//! ## Assets
//!
//! When added, the plugin checks that the assets folder exists (Bevy looks in
//! `BEVY_ASSET_ROOT`, otherwise in `CARGO_MANIFEST_DIR`, otherwise next to the executable). If it
//! does not exist, it prints the path searched and how to fix it, and the check fails with that
//! message.

use std::collections::HashSet;
use std::num::NonZeroU8;
use std::path::PathBuf;

use bevy::asset::io::file::FileAssetReader;
#[cfg(not(feature = "inspector"))]
use bevy::camera::ScalingMode;
#[cfg(not(feature = "inspector"))]
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::image::TextureFormatPixelInfo;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::render::view::{DebandDither, Tonemapping};
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode, WindowRef};
use prism_gpu::TextureFormat;

pub mod record;
pub use record::{CameraPath, DEFAULT_SIZE, RECORD_FPS, RecordClock, RecordPreset, orbit_pose};

/// Exit code of a `SKIP` (the same as automake/ctest use for "test skipped").
pub const SKIP_EXIT_CODE: u8 = 77;

/// Render layer of the offscreen image's presentation camera.
#[cfg(not(feature = "inspector"))]
const PRESENT_LAYER: usize = 31;

/// Result of an example's check, updated by the example itself with
/// [`ExampleCheck::set`]. The value at the last frame decides `PASS`/`FAIL`.
#[derive(Resource, Debug, Default, Clone)]
pub struct ExampleCheck {
    verdict: Option<(bool, String)>,
    skipped: Option<String>,
}

impl ExampleCheck {
    /// Records the current state of the check (`ok`) and a short description.
    pub fn set(&mut self, ok: bool, detail: impl Into<String>) {
        self.verdict = Some((ok, detail.into()));
    }

    /// Marks the check as impossible in this environment (`SKIP (<reason>)` in the output, code
    /// [`SKIP_EXIT_CODE`]). Takes precedence over [`set`](Self::set).
    pub fn skip(&mut self, reason: impl Into<String>) {
        self.skipped = Some(reason.into());
    }

    /// The reason given to [`skip`](Self::skip), if any.
    pub fn skipped(&self) -> Option<&str> {
        self.skipped.as_deref()
    }

    /// The current state: `None` if the example has not checked anything yet.
    pub fn verdict(&self) -> Option<(bool, &str)> {
        self.verdict.as_ref().map(|(ok, d)| (*ok, d.as_str()))
    }
}

/// Named captures, for per-pixel checks in the examples: of the
/// [`ExampleCaptureCamera`]'s offscreen image under `PRISM_EXIT_AFTER` (see the
/// [module](self)), otherwise of the primary window.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use bevy_prism::example::{ExampleCaptures, mean_color};
/// fn probe(mut commands: Commands, mut caps: ResMut<ExampleCaptures>, mut frame: Local<u32>) {
///     *frame += 1;
///     if *frame == 60 {
///         caps.request(&mut commands, "before");
///     }
///     if let Some(img) = caps.get("before") {
///         let c = mean_color(img, Vec2::new(100.0, 80.0), 6.0);
///         # let _ = c;
///     }
/// }
/// ```
#[derive(Resource, Debug, Default)]
pub struct ExampleCaptures {
    images: std::collections::HashMap<String, Image>,
    /// Offscreen image of the [`ExampleCaptureCamera`], when active.
    offscreen: Option<Handle<Image>>,
    /// Presentation image (scene + UI), with the `inspector` feature.
    present: Option<Handle<Image>>,
    /// Requested and not yet received.
    pending: HashSet<String>,
    /// Received, but all black (RGB = 0 in every pixel).
    blank: Vec<String>,
}

impl ExampleCaptures {
    /// Requests a capture this frame (of the offscreen image, if active, otherwise of the primary
    /// window); it becomes available in [`get`](Self::get) a few frames later. Requesting the
    /// same name again replaces the previous one.
    pub fn request(&mut self, commands: &mut Commands, name: impl Into<String>) {
        let name = name.into();
        self.images.remove(&name);
        self.blank.retain(|n| *n != name);
        self.pending.insert(name.clone());
        let shot = match &self.offscreen {
            Some(h) => Screenshot::image(h.clone()),
            None => Screenshot::primary_window(),
        };
        commands.spawn(shot).observe(
            move |ev: On<ScreenshotCaptured>, mut caps: ResMut<ExampleCaptures>| {
                caps.pending.remove(&name);
                if is_blank(&ev.image) {
                    caps.blank.push(name.clone());
                }
                caps.images.insert(name.clone(), ev.image.clone());
            },
        );
    }

    /// The image with the scene **and the UI** of the offscreen presentation (`inspector`
    /// feature), for screenshots of the panels with the screen locked.
    pub fn presentation(&self) -> Option<&Handle<Image>> {
        self.present.as_ref()
    }

    /// The scene's offscreen image (the [`ExampleCaptureCamera`]'s), if active.
    pub fn offscreen_image(&self) -> Option<&Handle<Image>> {
        self.offscreen.as_ref()
    }

    /// The capture `name`, if it has arrived.
    pub fn get(&self, name: &str) -> Option<&Image> {
        self.images.get(name)
    }

    /// `true` if captures read the offscreen image (not the window).
    pub fn is_offscreen(&self) -> bool {
        self.offscreen.is_some()
    }

    /// Why the captures are useless for checking anything: one came back all black (e.g. screen
    /// locked with window capture) or was requested and never arrived. `None` if they are fine
    /// (or if none was requested).
    pub fn unavailable(&self) -> Option<String> {
        let source = if self.is_offscreen() {
            "offscreen image"
        } else {
            "window; screen locked or no compositor?"
        };
        if !self.blank.is_empty() {
            return Some(format!(
                "all-black capture ({}): {}",
                source,
                self.blank.join(", ")
            ));
        }
        if !self.pending.is_empty() {
            let mut p: Vec<&str> = self.pending.iter().map(String::as_str).collect();
            p.sort_unstable();
            return Some(format!(
                "capture requested and not received ({source}): {}",
                p.join(", ")
            ));
        }
        None
    }
}

/// Every pixel has RGB = 0 (a window capture with the screen locked).
fn is_blank(image: &Image) -> bool {
    let Some(data) = image.data.as_deref() else {
        return true;
    };
    let px = image
        .texture_descriptor
        .format
        .pixel_size()
        .unwrap_or(4)
        .max(1);
    data.chunks_exact(px)
        .all(|p| p.iter().take(3.min(px)).all(|&b| b == 0))
}

/// Marks the main camera of an example with per-pixel checks: under `PRISM_EXIT_AFTER` (and
/// without `PRISM_CAPTURE=window`) it renders into an offscreen image, read by
/// [`ExampleCaptures`] (see the [module](self)).
#[derive(Component, Debug, Default, Clone, Copy)]
pub struct ExampleCaptureCamera;

/// Mean (linear) color of the pixels of `image` in a disc of radius `radius` around `center`
/// (coordinates in image pixels; anything outside the image is ignored). Black if the disc falls
/// outside.
pub fn mean_color(image: &Image, center: Vec2, radius: f32) -> LinearRgba {
    let (w, h) = (image.width() as i32, image.height() as i32);
    let r = radius.max(0.5);
    let (mut sum, mut n) = (Vec3::ZERO, 0u32);
    for y in (center.y - r).floor() as i32..=(center.y + r).ceil() as i32 {
        for x in (center.x - r).floor() as i32..=(center.x + r).ceil() as i32 {
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            if Vec2::new(x as f32, y as f32).distance(center) > r {
                continue;
            }
            if let Ok(c) = image.get_color_at(x as u32, y as u32) {
                let c = c.to_linear();
                sum += Vec3::new(c.red, c.green, c.blue);
                n += 1;
            }
        }
    }
    let m = if n == 0 { Vec3::ZERO } else { sum / n as f32 };
    LinearRgba::rgb(m.x, m.y, m.z)
}

/// Converts a world point to capture pixels (`None` if behind the camera). Works for window
/// capture and for the offscreen image: the scale comes from the camera's target (`window` is
/// only used if the target has no size yet).
pub fn world_to_capture(
    camera: (&Camera, &GlobalTransform),
    window: &Window,
    image: &Image,
    world: Vec3,
) -> Option<Vec2> {
    let p = camera.0.world_to_viewport(camera.1, world).ok()?;
    let logical = camera
        .0
        .logical_target_size()
        .map_or(window.width(), |s| s.x);
    Some(p * image.width() as f32 / logical.max(1.0))
}

/// Plugin for the examples: exit after N frames with `PASS`/`FAIL`, screenshot and frame time
/// statistics (see the [module](self)).
pub struct PrismExamplePlugin;

/// Configuration read from the environment.
#[derive(Resource, Debug, Clone, Default)]
struct Harness {
    exit_after: Option<u32>,
    /// The recording's frame size (it replaces the window-derived one).
    record_size: Option<Vec2>,
    /// Captures of the [`ExampleCaptureCamera`] into an offscreen image.
    offscreen: bool,
    /// Logical size requested for the primary window (the offscreen image's, times the scale
    /// factor), read from the `WindowPlugin` in `finish`.
    requested: Option<Vec2>,
    /// Setup error detected in `build` (e.g. missing assets folder).
    setup_error: Option<String>,
    screenshot: Option<PathBuf>,
    frame: u32,
    frame_ms: Vec<f32>,
    screenshot_state: ShotState,
    /// Sum of the `PrismTimings` nodes in each resolved frame (with `PRISM_GPU_TIMINGS=1`).
    gpu_ms: Vec<f64>,
    /// Per-node GPU time of each resolved frame (only with `PRISM_GPU_TIMINGS_NODES=1`).
    gpu_nodes: Vec<Vec<(String, f64)>>,
    /// Main world CPU time per frame (from `First` to the end of `Last`), ms.
    cpu_ms: Vec<f32>,
    cpu_start: Option<std::time::Instant>,
    /// Wall-clock instant of the previous frame's end (the frame time does not use `Time`, which
    /// [`fixed_step_under_check`] makes constant).
    last_frame: Option<std::time::Instant>,
    gpu_frame: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ShotState {
    #[default]
    None,
    Requested,
    Saved,
}

/// `--frames N` on the command line, otherwise `PRISM_EXIT_AFTER`.
fn exit_after_from_env() -> Option<u32> {
    let args: Vec<String> = std::env::args().collect();
    let arg = args
        .windows(2)
        .find(|w| w[0] == "--frames")
        .map(|w| w[1].clone());
    arg.or_else(|| std::env::var("PRISM_EXIT_AFTER").ok())
        .and_then(|v| v.trim().parse().ok())
}

/// Under `PRISM_EXIT_AFTER` (or `--frames N`), makes [`Time`] advance exactly `step` per frame
/// (`TimeUpdateStrategy::ManualDuration`), so a check that mixes frame counts with time-based
/// simulation (spawn rates, lifetimes, `in.time` animation) gives the same result at 60 or 240 fps
/// (prism-0cz.51). Without a check, nothing changes: real time. Call it before adding the
/// plugins (`app.insert_resource(TimeUpdateStrategy::..)` wins if inserted later).
pub fn fixed_step_under_check(app: &mut App, step: std::time::Duration) {
    if exit_after_from_env().is_some() {
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(step));
    }
}

/// Checks that the [`AssetPlugin`]'s assets folder exists; otherwise, the error message (with
/// the path searched and how to fix it).
pub fn asset_root_error(app: &App) -> Option<String> {
    let file_path = app
        .get_added_plugins::<AssetPlugin>()
        .first()
        .map_or_else(|| "assets".to_string(), |p| p.file_path.clone());
    let base = FileAssetReader::get_base_path();
    let dir = base.join(&file_path);
    if dir.is_dir() {
        return None;
    }
    let origin = if std::env::var_os("BEVY_ASSET_ROOT").is_some() {
        "BEVY_ASSET_ROOT"
    } else if std::env::var_os("CARGO_MANIFEST_DIR").is_some() {
        "CARGO_MANIFEST_DIR"
    } else {
        "executable folder"
    };
    Some(format!(
        "assets folder not found: {} (base = {origin}). Outside `cargo run`, point \
         BEVY_ASSET_ROOT (or CARGO_MANIFEST_DIR) to the folder that contains `{file_path}/`, for \
         example: BEVY_ASSET_ROOT=crates/bevy_prism target/release/examples/<example>",
        dir.display()
    ))
}

impl Plugin for PrismExamplePlugin {
    fn build(&self, app: &mut App) {
        let exit_after = exit_after_from_env();
        let setup_error = asset_root_error(app);
        if let Some(e) = &setup_error {
            // Before the `LogPlugin` filters anything: always visible.
            eprintln!("ERROR (prism): {e}");
            error!("{e}");
        }
        let recording = record::record_from_env().is_some();
        let offscreen = recording
            || (exit_after.is_some()
                && !std::env::var("PRISM_CAPTURE").is_ok_and(|v| v == "window"));
        app.init_resource::<ExampleCheck>()
            .init_resource::<ExampleCaptures>()
            .insert_resource(Harness {
                exit_after,
                offscreen,
                setup_error,
                screenshot: std::env::var_os("PRISM_SCREENSHOT").map(PathBuf::from),
                ..default()
            })
            .add_systems(Startup, (no_vsync, scale_factor))
            .add_systems(Update, toggle_fullscreen)
            .add_systems(
                PreUpdate,
                (redirect_capture_camera, sync_offscreen_size).chain(),
            )
            .add_systems(First, cpu_start)
            .add_systems(Last, (gpu_timings, count_frames, cpu_end).chain());
        // Always there (`t` is `None` outside a recording), so a scene can read it unconditionally.
        app.init_resource::<RecordClock>();
        if recording {
            record::add_systems(app);
        }
        if std::env::var("PRISM_GPU_TIMINGS").is_ok_and(|v| v == "1") {
            app.insert_resource(prism_compute::PrismTimingSettings {
                enabled: true,
                diagnostics: false,
            });
        }
    }

    fn finish(&self, app: &mut App) {
        let requested = app
            .get_added_plugins::<bevy::window::WindowPlugin>()
            .first()
            .and_then(|p| p.primary_window.as_ref())
            .map(|w| Vec2::new(w.resolution.width(), w.resolution.height()));
        app.world_mut().resource_mut::<Harness>().requested = requested;
        // Recording: the example's preset (if any), the environment on top, a fixed step that
        // wins over whatever the example chose (it is inserted last).
        if let Some(secs) = record::record_from_env() {
            let preset = app.world().get_resource::<RecordPreset>().cloned();
            let cfg = record::RecordConfig::resolve(secs, preset.as_ref());
            app.world_mut().resource_mut::<Harness>().record_size = Some(cfg.size.as_vec2());
            app.insert_resource(record::RecordConfig::step())
                .insert_resource(record::Recorder::new(cfg));
        }
    }
}

/// Size (px) of the offscreen image: the logical size requested by the example times the
/// window's scale factor; without a request, the window's physical size.
fn offscreen_size(harness: &Harness, window: &Window) -> (u32, u32) {
    if let Some(s) = harness.record_size {
        return ((s.x as u32).max(1), (s.y as u32).max(1));
    }
    match harness.requested {
        Some(r) => {
            let p = (r * window.resolution.scale_factor()).round();
            ((p.x as u32).max(1), (p.y as u32).max(1))
        }
        None => (
            window.resolution.physical_width().max(1),
            window.resolution.physical_height().max(1),
        ),
    }
}

/// Accumulates the GPU time of each frame resolved by Prism's timings (if enabled).
fn gpu_timings(timings: Option<Res<prism_compute::PrismTimings>>, mut harness: ResMut<Harness>) {
    let Some(t) = timings else { return };
    if t.frames != harness.gpu_frame && !t.nodes.is_empty() {
        harness.gpu_frame = t.frames;
        harness.gpu_ms.push(t.total_ms());
        if std::env::var("PRISM_GPU_TIMINGS_NODES").is_ok_and(|v| v == "1") {
            harness
                .gpu_nodes
                .push(t.nodes.iter().map(|n| (n.name.clone(), n.gpu_ms)).collect());
        }
    }
}

fn cpu_start(mut harness: ResMut<Harness>) {
    harness.cpu_start = Some(std::time::Instant::now());
}

fn cpu_end(mut harness: ResMut<Harness>) {
    if harness.exit_after.is_some()
        && let Some(t) = harness.cpu_start.take()
    {
        harness.cpu_ms.push(t.elapsed().as_secs_f32() * 1000.0);
    }
}

fn scale_factor(mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    let Some(f) = std::env::var("PRISM_SCALE_FACTOR")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|f| *f > 0.0)
    else {
        return;
    };
    for mut w in &mut windows {
        // Keeps the logical size requested by the example: the physical size becomes logical × `f`.
        let (lw, lh) = (w.resolution.width(), w.resolution.height());
        w.resolution.set_scale_factor_override(Some(f));
        w.resolution.set(lw, lh);
    }
}

/// What the offscreen presentation created.
#[derive(Resource)]
struct Offscreen {
    /// The quad's material (3D presentation, without the `inspector` feature).
    quad_material: Option<Handle<StandardMaterial>>,
    /// The image with the scene **and the UI** (2D presentation with the `inspector` feature):
    /// `PRISM_SCREENSHOT` reads this one.
    present: Option<Handle<Image>>,
}

/// Marks the offscreen image's presentation camera (see [`spawn_presentation_camera`]).
#[derive(Component, Debug, Clone, Copy)]
pub struct PresentationCamera;

/// Spawns the camera that shows `image` (the scene's offscreen image) on the target `target`,
/// with `order`, and returns it (prism-aov.47).
///
/// - With the `inspector` feature: a `Camera2d` with a full-screen `ImageNode` (UI). A 2D camera
///   gets no shadow views in the render world (Bevy's `prepare_lights` only looks at
///   `Camera3d`), and it is the default UI camera (`IsDefaultUiCamera`): the inspector draws on it.
/// - Without it (no `bevy_ui`): an orthographic `Camera3d` looking at an unlit quad on its own
///   layer ([`PRESENT_LAYER`](self)); the directional light is on layer 0, so Bevy creates no
///   cascades for this view either.
pub fn spawn_presentation_camera(
    world: &mut World,
    image: Handle<Image>,
    order: isize,
    target: RenderTarget,
) -> Entity {
    present_impl(world, image, order, target).0
}

/// The camera and the quad's material (3D presentation only).
type Presented = (Entity, Option<Handle<StandardMaterial>>);

#[cfg(feature = "inspector")]
fn present_impl(
    world: &mut World,
    image: Handle<Image>,
    order: isize,
    target: RenderTarget,
) -> Presented {
    let cam = world
        .spawn((
            Camera2d,
            Camera {
                order,
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            target,
            Msaa::Off,
            Tonemapping::None,
            DebandDither::Disabled,
            prism_compute::NoPrismViewJobs,
            bevy::ui::IsDefaultUiCamera,
            PresentationCamera,
            Name::new("prism: offscreen capture presentation (2D + UI)"),
        ))
        .id();
    world.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        },
        ImageNode::new(image),
        bevy::ui::UiTargetCamera(cam),
        GlobalZIndex(i32::MIN + 1),
        Pickable::IGNORE,
        Name::new("prism: offscreen image"),
    ));
    (cam, None)
}

#[cfg(not(feature = "inspector"))]
fn present_impl(
    world: &mut World,
    image: Handle<Image>,
    order: isize,
    target: RenderTarget,
) -> Presented {
    let layer = RenderLayers::layer(PRESENT_LAYER);
    // The whole image in the window, at its own aspect ratio (black bars if the window differs).
    let aspect = world
        .resource::<Assets<Image>>()
        .get(&image)
        .map_or(1.0, |i| i.width() as f32 / i.height().max(1) as f32);
    let quad_material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color_texture: Some(image),
            unlit: true,
            ..default()
        });
    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(aspect, 1.0));
    world.spawn((
        Mesh3d(quad),
        MeshMaterial3d(quad_material.clone()),
        layer.clone(),
    ));
    let cam = world
        .spawn((
            Camera3d::default(),
            Camera {
                order,
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            target,
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::AutoMin {
                    min_width: aspect,
                    min_height: 1.0,
                },
                ..OrthographicProjection::default_3d()
            }),
            // Does not repeat the main camera's per-view compute (e.g. `#[view]` culling).
            prism_compute::NoPrismViewJobs,
            Tonemapping::None,
            DebandDither::Disabled,
            Msaa::Off,
            Transform::from_xyz(0.0, 0.0, 1.0),
            layer,
            PresentationCamera,
            Name::new("prism: offscreen capture presentation"),
        ))
        .id();
    (cam, Some(quad_material))
}

/// In offscreen mode, sends the [`ExampleCaptureCamera`] to an image of the size requested by the
/// example ([`offscreen_size`]) and shows that image in the window with a presentation camera
/// ([`spawn_presentation_camera`]).
#[allow(clippy::too_many_arguments)]
fn redirect_capture_camera(
    mut commands: Commands,
    harness: Res<Harness>,
    mut caps: ResMut<ExampleCaptures>,
    mut cameras: Query<(&mut RenderTarget, &Camera), Added<ExampleCaptureCamera>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    has_pbr: Option<Res<Assets<StandardMaterial>>>,
    existing: Option<Res<Offscreen>>,
) {
    if !harness.offscreen || existing.is_some() {
        return;
    }
    // Without the `PbrPlugin` there is no way to present the image: window capture stays.
    if has_pbr.is_none() {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let Some((mut target, camera)) = cameras.iter_mut().next() else {
        return;
    };
    if !matches!(*target, RenderTarget::Window(WindowRef::Primary)) {
        return;
    }
    let (w, h) = offscreen_size(&harness, window);
    let new_target = |images: &mut Assets<Image>| {
        images.add(Image::new_target_texture(
            w,
            h,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ))
    };
    let image = new_target(&mut images);
    // Scale factor 1: with any other value Bevy 0.20.1 delivers an all-black image (verified
    // with a minimal camera). `world_to_viewport` coordinates are in image pixels;
    // `world_to_capture` reads the scale from the target.
    *target = RenderTarget::Image(ImageRenderTarget {
        handle: image.clone(),
        scale_factor: 1.0,
    });
    caps.offscreen = Some(image.clone());
    let order = camera.order + 1000;
    // With the UI (`inspector` feature): the presentation (scene + UI) goes to a second image,
    // which `PRISM_SCREENSHOT` reads (with the screen locked the window comes back black), and a
    // minimal 2D camera shows it in the window.
    #[cfg(feature = "inspector")]
    let present = Some(new_target(&mut images));
    #[cfg(not(feature = "inspector"))]
    let present: Option<Handle<Image>> = None;
    caps.present.clone_from(&present);
    let present2 = present.clone();
    commands.queue(move |world: &mut World| {
        let target = match &present2 {
            Some(p) => RenderTarget::Image(ImageRenderTarget {
                handle: p.clone(),
                scale_factor: 1.0,
            }),
            None => RenderTarget::Window(WindowRef::Primary),
        };
        let (_, quad_material) = present_impl(world, image, order, target);
        #[cfg(feature = "inspector")]
        if let Some(p) = present2.clone() {
            let cam = world
                .spawn((
                    Camera2d,
                    Camera {
                        order: order + 1,
                        ..default()
                    },
                    Msaa::Off,
                    Tonemapping::None,
                    DebandDither::Disabled,
                    prism_compute::NoPrismViewJobs,
                    Name::new("prism: window (shows the presentation)"),
                ))
                .id();
            world.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                ImageNode::new(p),
                bevy::ui::UiTargetCamera(cam),
                Pickable::IGNORE,
            ));
        }
        world.insert_resource(Offscreen {
            quad_material,
            present: present2,
        });
    });
    let _ = present;
}

/// Keeps the offscreen images at the size of [`offscreen_size`] (the window's scale factor is only
/// known after it opens).
fn sync_offscreen_size(
    harness: Res<Harness>,
    offscreen: Option<Res<Offscreen>>,
    caps: Res<ExampleCaptures>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
    materials: Option<ResMut<Assets<StandardMaterial>>>,
) {
    let (Some(offscreen), Some(handle)) = (offscreen, &caps.offscreen) else {
        return;
    };
    let Ok(window) = windows.single() else { return };
    let (w, h) = offscreen_size(&harness, window);
    let mut any = false;
    for h_img in std::iter::once(handle).chain(offscreen.present.as_ref()) {
        let resized = images
            .get(h_img)
            .is_some_and(|img| img.width() != w || img.height() != h);
        if resized && let Some(mut img) = images.get_mut(h_img) {
            let mut size = img.texture_descriptor.size;
            size.width = w;
            size.height = h;
            img.resize(size);
            any = true;
        }
    }
    // Notifies the quad's material (the texture's bind group changes).
    if any && let (Some(q), Some(mut materials)) = (&offscreen.quad_material, materials) {
        let _ = materials.get_mut(q);
    }
}

/// `F11` toggles borderless fullscreen on the primary window (the windows are resizable, so the
/// platform's own button also works; the offscreen capture does not depend on the window size).
fn toggle_fullscreen(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    if !keys.is_some_and(|k| k.just_pressed(KeyCode::F11)) {
        return;
    }
    for mut w in &mut windows {
        w.mode = match w.mode {
            WindowMode::Windowed => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            _ => WindowMode::Windowed,
        };
    }
}

fn no_vsync(mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if std::env::var("PRISM_NO_VSYNC").is_ok_and(|v| v == "1") {
        for mut w in &mut windows {
            w.present_mode = PresentMode::AutoNoVsync;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn count_frames(
    mut harness: ResMut<Harness>,
    check: Res<ExampleCheck>,
    captures: Res<ExampleCaptures>,
    offscreen: Option<Res<Offscreen>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
) {
    let h = &mut *harness;
    h.frame += 1;
    let now = std::time::Instant::now();
    let wall_ms = h
        .last_frame
        .replace(now)
        .map_or(0.0, |t| (now - t).as_secs_f32() * 1000.0);
    // Without PRISM_EXIT_AFTER there is nothing to measure (or store).
    let Some(n) = h.exit_after else { return };
    if h.frame <= n {
        h.frame_ms.push(wall_ms);
    }
    if h.frame < n {
        return;
    }
    if let Some(path) = h.screenshot.clone()
        && h.screenshot_state == ShotState::None
        && !windows.is_empty()
    {
        h.screenshot_state = ShotState::Requested;
        let shot = match (
            offscreen.as_ref().and_then(|o| o.present.clone()),
            &captures.offscreen,
        ) {
            (Some(present), _) => Screenshot::image(present),
            (None, Some(img)) => Screenshot::image(img.clone()),
            (None, None) => Screenshot::primary_window(),
        };
        commands.spawn(shot).observe(save_to_disk(path)).observe(
            |_: On<ScreenshotCaptured>, mut h: ResMut<Harness>| {
                h.screenshot_state = ShotState::Saved;
            },
        );
    }
    // Waits for the screenshot (at most 120 frames).
    if h.screenshot_state == ShotState::Requested && h.frame < n + 120 {
        return;
    }
    let stats = FrameStats::from_ms(&h.frame_ms);
    if let Ok(w) = windows.single() {
        println!(
            "window: {}x{} logical, {}x{} px (scale {})",
            w.resolution.width(),
            w.resolution.height(),
            w.resolution.physical_width(),
            w.resolution.physical_height(),
            w.resolution.scale_factor()
        );
    }
    println!(
        "frames: {} | frame time (excluding the first 25%): mean {:.2} ms ({:.1} fps), p50 {:.2} ms, p95 {:.2} ms",
        h.frame, stats.mean_ms, stats.fps, stats.p50_ms, stats.p95_ms
    );
    if h.cpu_ms.len() > 8 {
        let tail = &h.cpu_ms[h.cpu_ms.len() / 4..];
        let mut v = tail.to_vec();
        v.sort_by(f32::total_cmp);
        println!(
            "main world CPU (First→Last, excluding the first 25%): mean {:.2} ms, p50 {:.2} ms",
            tail.iter().sum::<f32>() / tail.len() as f32,
            v[v.len() / 2]
        );
    }
    if !h.gpu_ms.is_empty() {
        let tail = &h.gpu_ms[h.gpu_ms.len() / 4..];
        let mut v = tail.to_vec();
        v.sort_by(f64::total_cmp);
        println!(
            "GPU (PrismTimings, excluding the first 25%): mean {:.2} ms, p50 {:.2} ms per frame ({} frames)",
            tail.iter().sum::<f64>() / tail.len() as f64,
            v[v.len() / 2],
            tail.len()
        );
    }
    if !h.gpu_nodes.is_empty() {
        // Mean time per frame of each node (nodes with the same name, e.g. one per dispatch of a
        // type, are summed within a frame).
        let tail = &h.gpu_nodes[h.gpu_nodes.len() / 4..];
        let mut sum: Vec<(String, f64)> = Vec::new();
        for frame in tail {
            for (name, ms) in frame {
                match sum.iter_mut().find(|(n, _)| n == name) {
                    Some((_, t)) => *t += ms,
                    None => sum.push((name.clone(), *ms)),
                }
            }
        }
        if let Some(last) = tail.last() {
            let order: Vec<String> = last.iter().map(|(n, ms)| format!("{n} {ms:.3}")).collect();
            println!("GPU node order in the last frame: {}", order.join(" | "));
        }
        sum.sort_by(|a, b| b.1.total_cmp(&a.1));
        println!("GPU per node (mean ms per frame, excluding the first 25%):");
        for (name, t) in sum.iter().take(24) {
            println!("  {:>7.3}  {name}", t / tail.len() as f64);
        }
    }
    if h.screenshot_state == ShotState::Saved
        && let Some(p) = &h.screenshot
    {
        println!("screenshot: {}", p.display());
    }
    if let Ok(w) = windows.single()
        && captures.is_offscreen()
    {
        let (iw, ih) = offscreen_size(h, w);
        println!(
            "captures: offscreen image {iw}x{ih} px (independent of the window and the display)"
        );
    }
    let skip = |reason: &str| {
        println!("SKIP ({reason})");
        AppExit::Error(NonZeroU8::new(SKIP_EXIT_CODE).expect("≠ 0"))
    };
    let code = match (check.skipped(), check.verdict()) {
        (_, _) if h.setup_error.is_some() => {
            let e = h.setup_error.as_deref().unwrap_or_default();
            let detail = check.verdict().map_or("", |(_, d)| d);
            println!("FAIL: {e} (check: {detail})");
            AppExit::error()
        }
        (Some(reason), _) => skip(reason),
        (None, Some((true, detail))) => {
            println!("PASS: {detail}");
            AppExit::Success
        }
        (None, verdict) => match captures.unavailable() {
            // A useless capture proves nothing: neither PASS nor FAIL.
            Some(reason) => skip(&format!(
                "capture unavailable: {reason}; check: {}",
                verdict.map_or("none", |(_, d)| d)
            )),
            None => {
                match verdict {
                    Some((_, detail)) => println!("FAIL: {detail}"),
                    None => {
                        println!("FAIL: the example did not record any check (ExampleCheck)")
                    }
                }
                AppExit::error()
            }
        },
    };
    exit.write(code);
    h.exit_after = None;
}

/// Mean and p95 of the frame time, ignoring the first 25% (warm-up: pipeline compilation,
/// asset loading).
#[derive(Debug, Clone, Copy, PartialEq)]
struct FrameStats {
    mean_ms: f32,
    p50_ms: f32,
    p95_ms: f32,
    fps: f32,
}

impl FrameStats {
    fn from_ms(all: &[f32]) -> Self {
        let mut v: Vec<f32> = all[all.len() / 4..].to_vec();
        if v.is_empty() {
            return Self {
                mean_ms: 0.0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                fps: 0.0,
            };
        }
        let mean_ms = v.iter().sum::<f32>() / v.len() as f32;
        v.sort_by(f32::total_cmp);
        let pct = |p: f32| v[((v.len() as f32 * p) as usize).min(v.len() - 1)];
        Self {
            mean_ms,
            p50_ms: pct(0.5),
            p95_ms: pct(0.95),
            fps: if mean_ms > 0.0 { 1000.0 / mean_ms } else { 0.0 },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// prism-0cz.52: the example windows are resizable and the offscreen image keeps the size the
    /// example requested, whatever the window's size.
    #[test]
    fn offscreen_size_ignores_the_window_size() {
        let harness = Harness {
            requested: Some(Vec2::new(1280.0, 720.0)),
            ..default()
        };
        let mut window = Window::default();
        window.resolution.set_scale_factor_override(Some(2.0));
        window.resolution.set(1280.0, 720.0);
        assert_eq!(offscreen_size(&harness, &window), (2560, 1440));
        // The user resizes (or goes fullscreen): the capture size does not change.
        window.resolution.set(640.0, 360.0);
        assert_eq!(offscreen_size(&harness, &window), (2560, 1440));
        window.resolution.set(1920.0, 1080.0);
        assert_eq!(offscreen_size(&harness, &window), (2560, 1440));
    }

    #[test]
    fn f11_toggles_borderless_fullscreen() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .add_systems(Update, toggle_fullscreen);
        let w = app
            .world_mut()
            .spawn((Window::default(), PrimaryWindow))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<Window>(w).unwrap().mode,
            WindowMode::Windowed
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::F11);
        app.update();
        assert!(matches!(
            app.world().get::<Window>(w).unwrap().mode,
            WindowMode::BorderlessFullscreen(_)
        ));
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.clear();
            keys.release(KeyCode::F11);
            keys.clear();
            keys.press(KeyCode::F11);
        }
        app.update();
        assert_eq!(
            app.world().get::<Window>(w).unwrap().mode,
            WindowMode::Windowed
        );
    }

    #[test]
    fn frame_stats_skip_warmup() {
        let mut ms = vec![100.0; 25];
        ms.extend((1..=75).map(|i| i as f32 / 5.0));
        let s = FrameStats::from_ms(&ms);
        assert!((s.mean_ms - 7.6).abs() < 1e-3, "{s:?}");
        assert_eq!(s.p95_ms, 14.4);
        assert_eq!(s.p50_ms, 7.6);
        assert!(FrameStats::from_ms(&[]).fps == 0.0);
    }

    #[test]
    fn blank_detection() {
        let mut img = Image::new_target_texture(4, 2, TextureFormat::Rgba8UnormSrgb, None);
        assert!(is_blank(&img));
        // Alpha ≠ 0 does not count.
        if let Some(d) = img.data.as_mut() {
            d[3] = 255;
        }
        assert!(is_blank(&img));
        if let Some(d) = img.data.as_mut() {
            d[5] = 1;
        }
        assert!(!is_blank(&img));
    }

    #[test]
    fn unavailable_reports_blank_and_pending() {
        let mut caps = ExampleCaptures::default();
        assert!(caps.unavailable().is_none());
        caps.pending.insert("a".into());
        assert!(caps.unavailable().unwrap().contains("not received"));
        caps.blank.push("b".into());
        assert!(caps.unavailable().unwrap().contains("all-black"));
    }

    #[test]
    fn skip_wins() {
        let mut c = ExampleCheck::default();
        c.set(true, "ok");
        c.skip("no GPU");
        assert_eq!(c.skipped(), Some("no GPU"));
    }

    #[test]
    fn check_keeps_last_verdict() {
        let mut c = ExampleCheck::default();
        assert!(c.verdict().is_none());
        c.set(false, "a");
        c.set(true, "b");
        assert_eq!(c.verdict(), Some((true, "b")));
    }
}
