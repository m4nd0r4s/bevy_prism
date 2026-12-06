//! Recording mode of the examples (`PRISM_RECORD`, prism-cdw.2): a fixed 1/60 s step, every frame of
//! the capture camera saved as a PNG, and (through `scripts/record.sh`) encoded into a seamless
//! video loop for the website.
//!
//! | Variable | Effect |
//! |---|---|
//! | `PRISM_RECORD=<secs>` | turns recording on; `<secs>` is the length of the loop (`0` or empty: the example's preset, 8 s by default) |
//! | `PRISM_RECORD_SIZE=WxH` | size of the frames (default: the preset's, otherwise 1920x1080) |
//! | `PRISM_RECORD_DIR=<dir>` | where the frames go (`frame_00000.png`, ...) and `record.env`; default `target/record/<example>` |
//! | `PRISM_RECORD_WARMUP=<secs>` | simulated time before the first saved frame (default: the preset's) |
//! | `PRISM_RECORD_XFADE=<secs>` | length of the cross-fade that closes the loop (default: the preset's; `0` = the content loops by itself) |
//!
//! The camera that is recorded is the one marked [`ExampleCaptureCamera`];
//! if the example has none, the first camera that renders into the window is marked. Its pose
//! follows the preset's camera path, if there is one. The example provides all of that with a
//! [`RecordPreset`] resource (it costs nothing outside recording).
//!
//! **Seamless loops.** Two ways, both supported by the preset:
//!
//! - *a deterministic period*: the camera path is periodic in the loop length (every helper of
//!   [`RecordPreset`] is) and, if the simulation is periodic too (a wave field driven by `time`),
//!   `xfade = 0` is enough;
//! - *a cross-fade*: the recorder saves `xfade` extra seconds past the loop; `scripts/record.sh`
//!   blends that tail into the head (frame `N + i` fades into frame `i`), so the last frame of the
//!   loop is followed, without a visible cut, by the first. It works for any simulation.
//!
//! The recorder waits until every Prism job has a ready pipeline (and at least two seconds of
//! real time have passed) before it saves the first frame, so the first frames are not blank.
//! `record.env` in the frames' folder tells the encoder what it needs: the loop length, the
//! cross-fade, the frame rate and the size.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk};
use bevy::time::TimeUpdateStrategy;
use bevy::transform::TransformSystems;
use bevy::window::{PrimaryWindow, WindowRef};
use prism_compute::JobStatus;

use super::{ExampleCaptureCamera, ExampleCaptures};

/// The recording's frame rate (the fixed step is `1 / FPS`).
pub const RECORD_FPS: u32 = 60;
/// Frame size when neither the preset nor `PRISM_RECORD_SIZE` say otherwise.
pub const DEFAULT_SIZE: UVec2 = UVec2::new(1920, 1080);

/// Where a recording is, for scenes that schedule things inside the loop (a lightning strike, a
/// beam that turns once per loop): `t` is the seconds since the first saved frame (`None` while the
/// recorder warms up, and always when not recording), `loop_secs` the length of the loop. Events
/// should stay out of the cross-fade zone (the first `xfade` seconds and the seconds past
/// `loop_secs`), where the encoder blends the tail into the head.
///
/// The value is the one of the end of the previous frame, so a system that schedules something
/// `t` seconds into the loop is at most one frame late, the same for every run.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct RecordClock {
    /// Seconds since the first saved frame.
    pub t: Option<f32>,
    /// The loop's length in seconds (`0` when not recording).
    pub loop_secs: f32,
}

/// A camera path: `(t, period, transform, projection)`, with `t` the seconds since the first saved
/// frame (it keeps growing past `period` during the cross-fade tail, and is `0` while the
/// recorder is warming up). Periodic in `period` to close the loop.
pub type CameraPath = Arc<dyn Fn(f32, f32, &mut Transform, &mut Projection) + Send + Sync>;

/// What an example says about its own recording: how long the loop is, how long to simulate
/// before it, how it closes and where the camera goes. Insert it as a resource; it is only read
/// when `PRISM_RECORD` is set.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use bevy_prism::example::RecordPreset;
/// # let mut app = App::new();
/// app.insert_resource(
///     RecordPreset::new(8.0)
///         .warmup(4.0)
///         .orbit(Vec3::ZERO, 12.0, 5.0, 20.0, 35.0), // swings ±35° around +Z, back to the start
/// );
/// ```
#[derive(Resource, Clone)]
pub struct RecordPreset {
    /// Length of the loop (s).
    pub seconds: f32,
    /// Simulated seconds before the first saved frame.
    pub warmup: f32,
    /// Seconds of cross-fade that close the loop (`0`: the content already loops).
    pub xfade: f32,
    /// Frame size; `None` is 1920x1080.
    pub size: Option<UVec2>,
    /// The camera's pose over time; `None` leaves the camera to the example.
    pub camera: Option<CameraPath>,
    /// Bloom intensity to give the capture camera while recording (it also makes the camera HDR);
    /// `None` leaves the camera as the example set it.
    pub bloom: Option<f32>,
    /// Where in the loop (0..1) the poster is taken from.
    pub poster: f32,
    /// Frame rate of the encoded loop; `None` keeps the recording's 60 fps. A noisy loop (grass, rain,
    /// water) is much cheaper to encode and fits the size budget at 30.
    pub out_fps: Option<u32>,
}

impl RecordPreset {
    /// A loop of `seconds`, 1 s of warm-up, a 1 s cross-fade, no camera path.
    pub fn new(seconds: f32) -> Self {
        Self {
            seconds,
            warmup: 1.0,
            xfade: 1.0,
            size: None,
            camera: None,
            bloom: None,
            poster: 0.45,
            out_fps: None,
        }
    }

    /// Encode the loop at `fps` (the recording is always 60 fps; the encoder drops frames).
    pub fn out_fps(mut self, fps: u32) -> Self {
        self.out_fps = Some(fps.clamp(1, RECORD_FPS));
        self
    }

    /// Bloom (and an HDR target) on the capture camera while recording, for the VFX examples whose
    /// own scene has none.
    pub fn bloom(mut self, intensity: f32) -> Self {
        self.bloom = Some(intensity);
        self
    }

    /// Where in the loop (0..1) the poster is taken from.
    pub fn poster(mut self, at: f32) -> Self {
        self.poster = at.clamp(0.0, 1.0);
        self
    }

    /// Simulated seconds before the loop starts.
    pub fn warmup(mut self, secs: f32) -> Self {
        self.warmup = secs;
        self
    }

    /// Seconds of cross-fade at the end of the loop (`0` if the content is periodic).
    pub fn xfade(mut self, secs: f32) -> Self {
        self.xfade = secs;
        self
    }

    /// Frame size.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.size = Some(UVec2::new(width, height));
        self
    }

    /// Any camera path.
    pub fn camera(
        mut self,
        path: impl Fn(f32, f32, &mut Transform, &mut Projection) + Send + Sync + 'static,
    ) -> Self {
        self.camera = Some(Arc::new(path));
        self
    }

    /// The camera swings around `target` at `radius` and `height`, from `start_deg` by up to
    /// `sweep_deg` either way (a sine of the loop's phase, so it is periodic and smooth). The angle
    /// is measured from +Z towards +X.
    pub fn orbit(
        self,
        target: Vec3,
        radius: f32,
        height: f32,
        start_deg: f32,
        sweep_deg: f32,
    ) -> Self {
        self.camera(move |t, period, tf, _| {
            let phase = std::f32::consts::TAU * t / period.max(1e-3);
            let a = (start_deg + sweep_deg * phase.sin()).to_radians();
            *tf = orbit_pose(target, radius, height, a);
        })
    }

    /// The camera turns `turns` times around `target` per loop, from `start_deg`.
    pub fn turntable(
        self,
        target: Vec3,
        radius: f32,
        height: f32,
        start_deg: f32,
        turns: f32,
    ) -> Self {
        self.camera(move |t, period, tf, _| {
            let a = start_deg.to_radians() + std::f32::consts::TAU * turns * t / period.max(1e-3);
            *tf = orbit_pose(target, radius, height, a);
        })
    }

    /// A 2D camera: orthographic scale and a small sinusoidal drift (in world units) around
    /// `center`, back to the start every loop.
    pub fn pan_2d(self, center: Vec2, scale: f32, drift: Vec2) -> Self {
        self.camera(move |t, period, tf, proj| {
            let phase = std::f32::consts::TAU * t / period.max(1e-3);
            let d = Vec2::new(phase.sin(), (phase * 2.0).sin() * 0.5) * drift;
            tf.translation = (center + d).extend(tf.translation.z);
            if let Projection::Orthographic(o) = proj {
                o.scale = scale;
            }
        })
    }
}

/// A pose `radius` away from `target` horizontally, `height` above it, looking at it; `angle` is
/// measured from +Z towards +X.
pub fn orbit_pose(target: Vec3, radius: f32, height: f32, angle: f32) -> Transform {
    let eye = target + Vec3::new(angle.sin() * radius, height, angle.cos() * radius);
    Transform::from_translation(eye).looking_at(target, Vec3::Y)
}

/// `PRISM_RECORD`: `Some(secs)` (`0.0` = use the preset's length) when recording.
pub(super) fn record_from_env() -> Option<f32> {
    let v = std::env::var("PRISM_RECORD").ok()?;
    Some(v.trim().parse().unwrap_or(0.0))
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok()?.trim().parse().ok()
}

fn env_size() -> Option<UVec2> {
    let v = std::env::var("PRISM_RECORD_SIZE").ok()?;
    let (w, h) = v.trim().split_once(['x', 'X'])?;
    Some(UVec2::new(w.parse().ok()?, h.parse().ok()?))
}

/// The resolved configuration of a recording.
#[derive(Clone)]
pub(super) struct RecordConfig {
    pub size: UVec2,
    dir: PathBuf,
    loop_frames: u32,
    xfade_frames: u32,
    warmup_frames: u32,
    camera: Option<CameraPath>,
    period: f32,
    bloom: Option<f32>,
    poster: f32,
    out_fps: u32,
}

impl RecordConfig {
    /// `secs_env` from `PRISM_RECORD` (`0.0` = the preset's).
    pub(super) fn resolve(secs_env: f32, preset: Option<&RecordPreset>) -> Self {
        let fps = RECORD_FPS as f32;
        let seconds = if secs_env > 0.0 {
            secs_env
        } else {
            preset.map_or(8.0, |p| p.seconds)
        };
        let warmup = env_f32("PRISM_RECORD_WARMUP").unwrap_or(preset.map_or(1.0, |p| p.warmup));
        let xfade = env_f32("PRISM_RECORD_XFADE").unwrap_or(preset.map_or(1.0, |p| p.xfade));
        let size = env_size()
            .or(preset.and_then(|p| p.size))
            .unwrap_or(DEFAULT_SIZE);
        let loop_frames = (seconds * fps).round().max(2.0) as u32;
        // The cross-fade needs a body: at most half the loop.
        let xfade_frames = ((xfade * fps).round().max(0.0) as u32).min(loop_frames / 2);
        let name = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "example".into());
        let dir = std::env::var_os("PRISM_RECORD_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("target/record").join(name));
        Self {
            size,
            dir,
            loop_frames,
            xfade_frames,
            warmup_frames: (warmup * fps).round().max(0.0) as u32,
            camera: preset.and_then(|p| p.camera.clone()),
            period: seconds,
            bloom: preset.and_then(|p| p.bloom),
            poster: preset.map_or(0.45, |p| p.poster),
            out_fps: preset.and_then(|p| p.out_fps).unwrap_or(RECORD_FPS),
        }
    }

    fn total(&self) -> u32 {
        self.loop_frames + self.xfade_frames
    }

    /// The `TimeUpdateStrategy` of a recording: exactly one frame of the recording's rate.
    pub(super) fn step() -> TimeUpdateStrategy {
        TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f64(
            1.0 / f64::from(RECORD_FPS),
        ))
    }
}

/// The recorder's state.
#[derive(Resource)]
pub(super) struct Recorder {
    cfg: RecordConfig,
    /// Frames the app has run.
    frame: u32,
    /// The frame (of `frame`) of the first saved image, once recording has started.
    start: Option<u32>,
    requested: u32,
    saved: u32,
    /// Indices whose screenshot has arrived (a callback can be lost: see `fill_missing`).
    got: HashSet<u32>,
    /// The frame of the last screenshot request.
    last_request: u32,
    began: Option<std::time::Instant>,
    finished: bool,
}

impl Recorder {
    pub(super) fn new(cfg: RecordConfig) -> Self {
        Self {
            cfg,
            frame: 0,
            start: None,
            requested: 0,
            saved: 0,
            got: HashSet::new(),
            last_request: 0,
            began: None,
            finished: false,
        }
    }
}

pub(super) fn add_systems(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            mark_camera.before(super::redirect_capture_camera),
            apply_look.run_if(resource_exists::<Recorder>),
        ),
    )
    .add_systems(
        PostUpdate,
        drive_camera
            .before(TransformSystems::Propagate)
            .run_if(resource_exists::<Recorder>),
    )
    .add_systems(
        Last,
        capture
            .before(super::count_frames)
            .run_if(resource_exists::<Recorder>),
    );
}

/// If the example marked no camera, marks the first one that renders into the primary window.
fn mark_camera(
    mut commands: Commands,
    marked: Query<(), With<ExampleCaptureCamera>>,
    cameras: Query<(Entity, &Camera, &RenderTarget)>,
) {
    if !marked.is_empty() {
        return;
    }
    let first = cameras
        .iter()
        .filter(|(_, c, t)| c.is_active && matches!(t, RenderTarget::Window(WindowRef::Primary)))
        .min_by_key(|(_, c, _)| c.order);
    if let Some((e, _, _)) = first {
        commands.entity(e).insert(ExampleCaptureCamera);
    }
}

/// Gives the capture camera the preset's bloom (and the HDR target it needs).
fn apply_look(
    mut commands: Commands,
    rec: Res<Recorder>,
    cameras: Query<Entity, Added<ExampleCaptureCamera>>,
) {
    let Some(intensity) = rec.cfg.bloom else {
        return;
    };
    for e in &cameras {
        commands.entity(e).insert((
            bevy::camera::Hdr,
            bevy::post_process::bloom::Bloom {
                intensity,
                ..bevy::post_process::bloom::Bloom::NATURAL
            },
        ));
    }
}

/// Puts the capture camera on the preset's path.
fn drive_camera(
    rec: Res<Recorder>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<ExampleCaptureCamera>>,
) {
    let Some(path) = &rec.cfg.camera else { return };
    let t = rec
        .start
        .map_or(0.0, |s| (rec.frame - s) as f32 / RECORD_FPS as f32);
    for (mut tf, mut proj) in &mut cameras {
        path(t, rec.cfg.period, &mut tf, &mut proj);
    }
}

/// Requests a screenshot of the offscreen image for every frame of the recording, and exits once
/// they are all on disk.
fn capture(
    mut commands: Commands,
    mut rec: ResMut<Recorder>,
    mut clock: ResMut<RecordClock>,
    caps: Res<ExampleCaptures>,
    jobs: Query<&JobStatus>,
    windows: Query<(), With<PrimaryWindow>>,
    mut exit: MessageWriter<AppExit>,
) {
    rec.frame += 1;
    clock.loop_secs = rec.cfg.period;
    clock.t = rec
        .start
        .map(|s| (rec.frame - s) as f32 / RECORD_FPS as f32);
    let began = *rec.began.get_or_insert_with(std::time::Instant::now);
    if rec.finished {
        return;
    }
    if let Some(JobStatus::Error(e)) = jobs.iter().find(|j| matches!(j, JobStatus::Error(_))) {
        println!("FAIL: a Prism job failed to build: {e}");
        rec.finished = true;
        exit.write(AppExit::error());
        return;
    }
    if rec.start.is_none() {
        let ready = !jobs.iter().any(|j| matches!(j, JobStatus::Pending));
        let warm = rec.frame >= rec.cfg.warmup_frames
            && began.elapsed().as_secs_f32() >= 2.0
            && ready
            && caps.offscreen_image().is_some()
            && !windows.is_empty();
        if !warm {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&rec.cfg.dir) {
            println!("FAIL: cannot create {}: {e}", rec.cfg.dir.display());
            rec.finished = true;
            exit.write(AppExit::error());
            return;
        }
        // Frames of an earlier run would end up in the encode.
        if let Ok(old) = std::fs::read_dir(&rec.cfg.dir) {
            for f in old.flatten() {
                if f.file_name().to_string_lossy().starts_with("frame_") {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        rec.start = Some(rec.frame);
        println!(
            "record: {}x{} at {} fps, {} frames (+{} of cross-fade) into {}",
            rec.cfg.size.x,
            rec.cfg.size.y,
            RECORD_FPS,
            rec.cfg.loop_frames,
            rec.cfg.xfade_frames,
            rec.cfg.dir.display()
        );
    }
    if rec.requested < rec.cfg.total() {
        let Some(image) = caps.offscreen_image() else {
            return;
        };
        let index = rec.requested;
        let path = rec.cfg.dir.join(format!("frame_{index:05}.png"));
        rec.requested += 1;
        rec.last_request = rec.frame;
        commands
            .spawn(Screenshot::image(image.clone()))
            .observe(save_to_disk(path))
            .observe(
                move |_: On<ScreenshotCaptured>, mut rec: ResMut<Recorder>| {
                    rec.got.insert(index);
                    rec.saved += 1;
                },
            );
        return;
    }
    // Every frame was requested; a callback that never arrives (seen on `water`: two of 570) would
    // hold the exit forever. Three seconds after the last request, a missing frame is replaced by
    // its neighbor (a duplicate of one frame in a loop of hundreds) and said so.
    if rec.saved < rec.cfg.total() && rec.frame > rec.last_request + 3 * RECORD_FPS {
        fill_missing(&mut rec);
    }
    if rec.saved >= rec.cfg.total() {
        let c = &rec.cfg;
        let env = format!(
            "LOOP_FRAMES={}\nXFADE_FRAMES={}\nFPS={}\nWIDTH={}\nHEIGHT={}\nPOSTER={}\nOUT_FPS={}\n",
            c.loop_frames, c.xfade_frames, RECORD_FPS, c.size.x, c.size.y, c.poster, c.out_fps
        );
        let ok = std::fs::write(c.dir.join("record.env"), env).is_ok();
        println!("record: {} frames saved in {}", rec.saved, c.dir.display());
        rec.finished = true;
        exit.write(if ok {
            AppExit::Success
        } else {
            AppExit::error()
        });
    }
}

/// Copies the neighbor's file over every frame whose screenshot never arrived.
fn fill_missing(rec: &mut Recorder) {
    let total = rec.cfg.total();
    let file = |i: u32| rec.cfg.dir.join(format!("frame_{i:05}.png"));
    let present = |i: u32| rec.got.contains(&i) && file(i).exists();
    let missing: Vec<u32> = (0..total).filter(|i| !present(*i)).collect();
    for &i in &missing {
        let near = (1..total)
            .flat_map(|d| [i.checked_sub(d), i.checked_add(d).filter(|j| *j < total)])
            .flatten()
            .find(|j| present(*j));
        match near {
            Some(j) if std::fs::copy(file(j), file(i)).is_ok() => {
                println!("record: frame {i} never arrived, replaced by frame {j}");
            }
            _ => println!("record: frame {i} never arrived and could not be replaced"),
        }
    }
    rec.got.extend(missing);
    rec.saved = total;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_is_periodic_and_looks_at_the_target() {
        let target = Vec3::new(1.0, 2.0, 3.0);
        let preset = RecordPreset::new(8.0).orbit(target, 10.0, 4.0, 30.0, 20.0);
        let path = preset.camera.clone().expect("path");
        let pose = |t: f32| {
            let mut tf = Transform::IDENTITY;
            let mut proj = Projection::default();
            path(t, 8.0, &mut tf, &mut proj);
            tf
        };
        let (a, b) = (pose(1.3), pose(1.3 + 8.0));
        assert!(a.translation.distance(b.translation) < 1e-3);
        let tf = pose(2.0);
        let to_target = (target - tf.translation).normalize();
        assert!(tf.forward().dot(to_target) > 0.9999);
        assert!(((tf.translation - target).xz().length() - 10.0).abs() < 1e-3);
    }

    #[test]
    fn the_crossfade_keeps_a_body() {
        let cfg = RecordConfig::resolve(2.0, Some(&RecordPreset::new(2.0).xfade(5.0)));
        assert_eq!(cfg.loop_frames, 120);
        assert_eq!(cfg.xfade_frames, 60);
        assert_eq!(cfg.total(), 180);
    }
}
