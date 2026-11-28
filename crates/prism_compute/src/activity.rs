//! Compute activity (prism-3xc.9): the base systems of `PrismComputePlugin` only run when
//! there is work.
//!
//! With no jobs, the plugin's cost was almost entirely the Bevy executor's (≈ 2 µs per system,
//! ~25 systems per frame; `docs/perf/overhead.md`). Now the base sets and systems have a cheap
//! run condition, evaluated by the executor without waking threads:
//!
//! - **main world** ([`compute_active`]): there is a live job (any typed kernel, `ComputeJob`,
//!   `ComputeSequence`, counted by observers), a command recorded in `GpuCommands` not yet
//!   planned, or an enabled Prism render system (`add_prism_render_system`);
//! - **render world** ([`render_compute_active`]): the main world was active recently.
//!
//! After the last work, the systems keep running for [`GRACE_FRAMES`] frames: the graph is
//! rebuilt empty, the render world clears what it had prepared, and the feedback (`JobStatus`,
//! consumed `RunOnce`, timings) reaches the main world. Without Bevy's `FrameCount` (the
//! `FrameCountPlugin` is in `DefaultPlugins` and `MinimalPlugins`), everything always runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;

use crate::commands::GpuCommandQueue;
use crate::render_system::RenderSystemRegistry;

/// Frames during which the base systems keep running after the last work.
pub const GRACE_FRAMES: u32 = 8;

/// State shared between the main world and the render world.
#[derive(Default)]
struct Inner {
    /// Live entities with a job component (all kinds).
    live: AtomicUsize,
    /// `FrameCount` of the last frame with work in the main world.
    last_active: AtomicU32,
}

/// Compute activity (see the [module](self)). A resource in the main world and a clone in the
/// render world (same state).
#[derive(Resource, Clone, Default)]
pub struct ComputeActivity(Arc<Inner>);

impl ComputeActivity {
    pub(crate) fn job_added(&self) {
        self.0.live.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn job_removed(&self) {
        self.0.live.fetch_sub(1, Ordering::Relaxed);
    }

    /// Entities with live jobs right now.
    pub fn live_jobs(&self) -> usize {
        self.0.live.load(Ordering::Relaxed)
    }

    fn mark(&self, frame: u32) {
        self.0.last_active.store(frame, Ordering::Relaxed);
    }

    fn since_active(&self, frame: u32) -> u32 {
        frame.wrapping_sub(self.0.last_active.load(Ordering::Relaxed))
    }
}

/// Main-world run condition: there is compute work, or there was less than
/// [`GRACE_FRAMES`] frames ago.
pub fn compute_active(
    activity: Option<Res<ComputeActivity>>,
    frame: Option<Res<FrameCount>>,
    queue: Option<Res<GpuCommandQueue>>,
    registry: Option<Res<RenderSystemRegistry>>,
) -> bool {
    let (Some(activity), Some(frame)) = (activity, frame) else {
        return true;
    };
    let now = activity.live_jobs() > 0
        || queue.is_some_and(|q| q.has_work())
        || registry.is_some_and(|r| r.iter().any(|s| s.enabled));
    if now {
        activity.mark(frame.0);
        return true;
    }
    activity.since_active(frame.0) <= GRACE_FRAMES
}

/// Render-world run condition: the main world was active recently (with two frames of slack
/// for the render world, which may be one frame behind).
pub fn render_compute_active(
    activity: Option<Res<ComputeActivity>>,
    frame: Option<Res<FrameCount>>,
) -> bool {
    let (Some(activity), Some(frame)) = (activity, frame) else {
        return true;
    };
    activity.live_jobs() > 0 || activity.since_active(frame.0) <= GRACE_FRAMES + 2
}
