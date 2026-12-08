//! Wake diagnostics (session U8t, prism-az1.118, the Studio's nq1.51): what kept the loop drawing.
//!
//! An application with reactive winit (`WinitSettings::desktop_app()`) draws a frame only when
//! something asks for one: a window event, a device event, a user event (a thread's `WakeUp`),
//! a `RequestRedraw`, or the timeout. When an idle application runs at 80 frames a second,
//! *something* asks every frame, and nothing says what. With `PRISM_WAKE_LOG=1` in the
//! environment (or [`WakeLogPlugin`] added by the host), once a second the log says, for the frames
//! drawn in that second:
//!
//! - how many frames, and the window events they had (`CursorMoved`, `Focused`, `Resized`...),
//!   `MouseMotion` (a **device** event: it wakes a reactive loop with the pointer outside the
//!   window), `RequestRedraw` (and how many the shell's own spinners wrote);
//! - which **resources changed** in how many of the frames (the generic "who is writing every
//!   frame" list), and how many UI nodes, texts, fills and transforms changed;
//! - the shell's own state: whether it is open, whether a toast or a tooltip is on screen, how
//!   many spinners turn, and whether the window has the focus.
//!
//! A second where more than 20 frames came with **no input at all** is a `warn!` that names the
//! likely cause: resources that changed in nearly every frame, a `RequestRedraw` every frame, or
//! the lack of both (then the waker is a thread or the OS: device events, a user event).
//! `PRISM_WAKE_LOG=frames` also prints one line per frame.
//!
//! The shell itself asks for redraws in one place only: a busy status item's spinner
//! ([`HostStatus`](crate::shell::HostStatus)), and only while it is on screen and motion is not
//! reduced.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use bevy::input::mouse::MouseMotion;
use bevy::prelude::*;
use bevy::window::{RequestRedraw, WindowEvent};

use crate::shell::host_status::HostSpinner;
use crate::widgets::kit::Toasts;

/// A second where this many frames came with no input is reported as a warning.
const IDLE_BURST_FRAMES: u32 = 20;

/// What the diagnostic has counted (a resource while it is on).
#[derive(Resource, Debug, Default)]
pub struct WakeLog {
    /// Print a line for every frame too.
    pub frames: bool,
    start: Option<f32>,
    frames_in_window: u32,
    total_frames: u64,
    windows: BTreeMap<String, u32>,
    mouse_motion: u32,
    redraws: u32,
    shell_redraws: u32,
    resources: BTreeMap<String, u32>,
    other_resources: u32,
    churn: [u32; 5],
    /// This frame's tally, folded into the window at the end of the frame.
    frame: FrameTally,
    /// The summaries printed so far (the last 16), for tests.
    pub summaries: Vec<String>,
}

#[derive(Debug, Default, Clone)]
struct FrameTally {
    window_events: Vec<String>,
    mouse_motion: u32,
    redraws: u32,
    resources: Vec<String>,
    other_resources: u32,
    churn: [u32; 5],
}

impl WakeLog {
    /// Called by the shell when it writes a `RequestRedraw` of its own.
    pub fn count_shell_redraw(&mut self) {
        self.shell_redraws += 1;
    }

    fn input_in_window(&self) -> u32 {
        self.windows
            .iter()
            .filter(|(k, _)| !matches!(k.as_str(), "RedrawRequested" | "Occluded"))
            .map(|(_, v)| *v)
            .sum::<u32>()
            + self.mouse_motion
    }
}

/// Turns the diagnostic on (`PRISM_WAKE_LOG=1` does the same from the environment).
pub struct WakeLogPlugin {
    /// Also a line per frame.
    pub frames: bool,
}

impl Plugin for WakeLogPlugin {
    fn build(&self, app: &mut App) {
        enable(app, self.frames);
    }
}

/// Reads `PRISM_WAKE_LOG` (`1` or anything but `0` or empty: a summary a second; `frames`: and a
/// line a frame).
pub(crate) fn build(app: &mut App) {
    match std::env::var("PRISM_WAKE_LOG").as_deref() {
        Ok("") | Ok("0") | Err(_) => {}
        Ok(v) => enable(app, v == "frames"),
    }
}

fn enable(app: &mut App, frames: bool) {
    if app.world().contains_resource::<WakeLog>() {
        return;
    }
    // (`RequestRedraw` is the window plugin's; registering it again is harmless.)
    app.add_message::<RequestRedraw>()
        .insert_resource(WakeLog {
            frames,
            ..default()
        })
        .add_systems(Last, (events, ui_churn, resources, report).chain());
}

fn name_of<T: std::fmt::Debug>(e: &T) -> String {
    let s = format!("{e:?}");
    s.split(['(', ' ', '{']).next().unwrap_or("?").to_string()
}

fn events(
    mut windows: MessageReader<WindowEvent>,
    mut motion: MessageReader<MouseMotion>,
    mut redraws: MessageReader<RequestRedraw>,
    mut log: ResMut<WakeLog>,
) {
    for e in windows.read() {
        log.frame.window_events.push(name_of(e));
    }
    log.frame.mouse_motion = motion.read().count() as u32;
    log.frame.redraws = redraws.read().count() as u32;
}

#[allow(clippy::type_complexity)]
fn ui_churn(
    nodes: Query<(), Changed<Node>>,
    texts: Query<(), Changed<Text>>,
    fills: Query<(), Changed<BackgroundColor>>,
    transforms: Query<(), Changed<UiTransform>>,
    visibility: Query<(), Changed<Visibility>>,
    mut log: ResMut<WakeLog>,
) {
    log.frame.churn = [
        nodes.iter().count() as u32,
        texts.iter().count() as u32,
        fills.iter().count() as u32,
        transforms.iter().count() as u32,
        visibility.iter().count() as u32,
    ];
}

/// Whether resource `R` changed since this system last ran.
fn changed<R: Resource>(w: &World) -> bool {
    w.get_resource_change_ticks::<R>()
        .is_some_and(|t| t.is_changed(w.last_change_tick(), w.read_change_tick()))
}

/// The resources that changed since this system last ran. The shell's and the model's are listed
/// by name; the rest (Bevy's input state, time, windows...) are counted, because Bevy only names
/// a resource when its `debug` feature is on.
fn resources(world: &mut World) {
    let mut named = Vec::new();
    macro_rules! watch {
        ($($t:ty),* $(,)?) => {$(
            if changed::<$t>(world) {
                named.push(stringify!($t).rsplit("::").next().unwrap_or("?").to_string());
            }
        )*};
    }
    watch!(
        crate::shell::ShellLayout,
        crate::shell::ShellMetrics,
        crate::shell::ShellState,
        crate::shell::UiCost,
        crate::shell::PageRegistry,
        crate::shell::PageStatus,
        crate::shell::HostStatus,
        crate::shell::history::HistoryState,
        crate::shell::popovers::NotificationLog,
        crate::shell::palette::PaletteState,
        crate::panels::InspectorUi,
        crate::theme::PrismTheme,
        crate::theme::UiPrefs,
        crate::widgets::kit::Toasts,
        crate::widgets::kit::KitGate,
        crate::widgets::kit::TooltipState,
        crate::view::CurrentView,
        prism_debug::DebugSettings,
        prism_inspector_core::InspectorModel,
        prism_inspector_core::InspectorState,
        prism_inspector_core::UndoStack,
        prism_inspector_core::GraphEditor,
        prism_inspector_core::ErrorLog,
        crate::panels::vfx::VfxSnapshot,
        crate::panels::particles::ParticleSnapshot,
        crate::panels::particles::ParticleDirty,
    );
    let others = world
        .iter_resources()
        .filter(|(id, info, _)| {
            let n = info.name().to_string();
            // (Without Bevy's `debug` feature a name is a placeholder: count those too.)
            !(n.contains("Messages<")
                || n.contains("Time<")
                || n.contains("FrameCount")
                || n.contains("WakeLog"))
                && world.is_resource_changed_by_id(*id)
        })
        .count();
    named.sort();
    let mut log = world.resource_mut::<WakeLog>();
    log.frame.resources = named;
    log.frame.other_resources = others as u32;
}

#[allow(clippy::too_many_arguments)]
fn report(
    time: Res<Time<Real>>,
    windows: Query<&Window>,
    spinners: Query<(), With<HostSpinner>>,
    toasts: Option<Res<Toasts>>,
    ui: Option<Res<crate::InspectorUi>>,
    mut log: ResMut<WakeLog>,
) {
    let now = time.elapsed_secs();
    let frame = std::mem::take(&mut log.frame);
    log.total_frames += 1;
    if log.frames {
        info!(
            "wake #{}: window {:?}, motion {}, redraw {}, resources {:?}, changed nodes/texts/fills/transforms/visibility {:?}",
            log.total_frames,
            frame.window_events,
            frame.mouse_motion,
            frame.redraws,
            frame.resources,
            frame.churn
        );
    }
    // Fold the frame into the window.
    let start = *log.start.get_or_insert(now);
    log.frames_in_window += 1;
    for w in &frame.window_events {
        *log.windows.entry(w.clone()).or_default() += 1;
    }
    log.mouse_motion += frame.mouse_motion;
    log.redraws += frame.redraws;
    for r in &frame.resources {
        *log.resources.entry(r.clone()).or_default() += 1;
    }
    log.other_resources += frame.other_resources;
    for (a, b) in log.churn.iter_mut().zip(frame.churn) {
        *a += b;
    }
    let elapsed = now - start;
    if elapsed < 1.0 {
        return;
    }

    // The window is over: say what it had.
    let frames = log.frames_in_window;
    let mut s = format!("wake: {frames} frame(s) in {elapsed:.1} s");
    let listing = |m: &BTreeMap<String, u32>| {
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        v.iter()
            .take(8)
            .map(|(k, n)| format!("{k} x{n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let _ = write!(
        s,
        "; window events [{}], MouseMotion x{} (device), RequestRedraw x{} (shell spinners x{})",
        listing(&log.windows),
        log.mouse_motion,
        log.redraws,
        log.shell_redraws
    );
    let _ = write!(
        s,
        "; resources changed [{}] and {} unnamed ones a frame on average",
        listing(&log.resources),
        log.other_resources / frames.max(1)
    );
    let _ = write!(
        s,
        "; ui changed (nodes {}, texts {}, fills {}, transforms {}, visibility {})",
        log.churn[0], log.churn[1], log.churn[2], log.churn[3], log.churn[4]
    );
    let focused = windows.iter().any(|w| w.focused);
    let _ = write!(
        s,
        "; shell open {}, toasts {}, spinners {}, window focused {focused}",
        ui.as_ref().is_some_and(|u| u.open),
        toasts.as_ref().is_some_and(|t| !t.is_idle()),
        spinners.iter().count()
    );
    let idle_burst = frames >= IDLE_BURST_FRAMES && log.input_in_window() < frames / 4;
    if idle_burst {
        // Resources that changed in at least 80% of the frames are the writers to look at.
        let steady: Vec<&String> = log
            .resources
            .iter()
            .filter(|(_, n)| **n * 5 >= frames * 4)
            .map(|(k, _)| k)
            .collect();
        let cause = if log.redraws * 5 >= frames * 4 {
            "a RequestRedraw almost every frame (something writes one: a spinner, an animation)"
        } else if log.mouse_motion > 0 && log.windows.is_empty() {
            "device events (MouseMotion) with no window event: set react_to_device_events: false"
        } else if log.windows.get("RedrawRequested").copied().unwrap_or(0) * 5 >= frames * 4 {
            "RedrawRequested every frame: a redraw is requested after each update"
        } else {
            "a thread or the OS (a user event WakeUp, a watcher): nothing in the world asked"
        };
        warn!(
            "{s}\nwake: IDLE BURST, {frames} frames with little input. Likely: {cause}. Resources that changed in nearly every frame: {steady:?}"
        );
    } else {
        info!("{s}");
    }
    log.summaries.push(s);
    if log.summaries.len() > 16 {
        log.summaries.remove(0);
    }
    let (summaries, frames_on, total) = (
        std::mem::take(&mut log.summaries),
        log.frames,
        log.total_frames,
    );
    *log = WakeLog {
        frames: frames_on,
        start: Some(now),
        total_frames: total,
        summaries,
        ..default()
    };
}
