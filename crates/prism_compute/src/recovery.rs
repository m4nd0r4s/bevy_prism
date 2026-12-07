//! Compute robustness hooks (Phase 2, wave 1 — see `prism_gpu::recovery` and
//! `prism_gpu::capabilities`):
//!
//! - [`RerunOnRecovery`]: an already-executed `RunOnce` job (which became `Paused`) runs again
//!   after a device recover (`GpuStateLost`), because the GPU-only buffers it filled come back
//!   zeroed.
//! - `ComputeDisabled` (policy `ComputeFallback::Disable`): pauses all jobs.
//! - [`init_kernel_render_resources`]: initializes the render resources of a kernel registered
//!   **after** `RenderStartup` (used by `prism_test`, which registers kernels on demand).

use bevy::prelude::*;
use prism_bevy_compat::schedule::RenderApp;
use prism_gpu::{ComputeDisabled, GpuErrorLog, GpuStateLost};
use prism_graph::GpuAccesses;

use crate::job::{JobStatus, Paused, RunOnce};
use crate::kernel::Kernel;
use crate::plugin::PrismComputeSystems;
use crate::render::KernelPipelines;

/// Marks a `RunOnce` job to run again after a device recover (`docs/proposal.md`
/// §6.4: `rerun_on_recovery`).
///
/// When a `GpuStateLost` arrives, every job with this component that has already run (it is
/// `Paused` without `RunOnce`) is re-armed: `Paused` is removed and `RunOnce` is inserted. Use it
/// on jobs that initialize GPU-only buffers (`keep_cpu_copy = false`), which the recover returns
/// zeroed.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_compute::RerunOnRecovery;
/// # #[derive(prism_compute::Kernel, Clone)]
/// # #[kernel(shader = "seed.wesl")]
/// # struct Seed { #[storage(write)] data: prism_gpu::GpuBuffer<u32> }
/// fn spawn_seed(mut commands: Commands, seed: Seed) {
///     commands.spawn((seed, Dispatch::threads(1024), RunOnce, RerunOnRecovery));
/// }
/// ```
#[derive(Component, Clone, Copy, Debug, Default, Reflect)]
#[reflect(Component, Default)]
pub struct RerunOnRecovery;

/// `RerunOnRecovery` jobs that have already run (`RunOnce` consumed → `Paused`).
type RanRerunnable = (With<RerunOnRecovery>, With<Paused>, Without<RunOnce>);

/// Re-arms the already-executed `RerunOnRecovery` jobs.
fn rerun_after_recovery(
    mut lost: MessageReader<GpuStateLost>,
    jobs: Query<Entity, RanRerunnable>,
    mut commands: Commands,
) {
    if lost.read().count() == 0 {
        return;
    }
    for e in &jobs {
        commands.entity(e).remove::<Paused>().insert(RunOnce);
    }
}

/// Marks jobs paused by the fallback policy (so the user's own paused jobs are not unpaused).
#[derive(Component)]
struct PausedByFallback;

/// `ComputeDisabled` present → pauses all jobs; absent → unpauses the ones it paused.
fn apply_compute_disabled(
    disabled: Option<Res<ComputeDisabled>>,
    active: Query<Entity, (With<JobStatus>, Without<Paused>)>,
    paused: Query<Entity, With<PausedByFallback>>,
    mut commands: Commands,
) {
    match disabled {
        Some(d) => {
            for e in &active {
                commands.entity(e).insert((
                    Paused,
                    PausedByFallback,
                    JobStatus::Error(format!("compute disabled: {}", d.reason)),
                ));
            }
        }
        None => {
            for e in &paused {
                commands
                    .entity(e)
                    .remove::<(Paused, PausedByFallback)>()
                    .insert(JobStatus::Pending);
            }
        }
    }
}

/// Job in **quarantine** (`docs/phase-4-design.md` §4.6): a GPU validation error was attributed
/// to its pipeline (`prism_kernel_<name>`) with [`GpuErrorQuarantine`] enabled. The job stays
/// `Paused` with `JobStatus::Error("quarantine: ..")` until someone removes this component and the
/// `Paused` (the inspector does that on "Resume").
///
/// [`GpuErrorQuarantine`]: prism_gpu::GpuErrorQuarantine
#[derive(Component, Clone, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
pub struct Quarantined(pub String);

/// Quarantines the jobs of new [`GpuErrorLog`] errors marked as `quarantined`.
fn quarantine_jobs(
    log: Option<Res<GpuErrorLog>>,
    jobs: Query<(Entity, &GpuAccesses, Option<&crate::graph::JobSchedule>), Without<Quarantined>>,
    mut seen: Local<u64>,
    mut commands: Commands,
) {
    let Some(log) = log else { return };
    if log.total == *seen {
        return;
    }
    let new = (log.total - *seen).min(log.entries.len() as u64) as usize;
    *seen = log.total;
    for rec in &log.entries[log.entries.len() - new..] {
        let Some(owner) = rec.owner.as_deref().filter(|_| rec.quarantined) else {
            continue;
        };
        // `prism_kernel_<type>`: all jobs of the kernel; `prism_job_<name>`: the node's job.
        let (kind, job) = match (
            owner.strip_prefix("prism_kernel_"),
            owner.strip_prefix("prism_job_"),
        ) {
            (Some(k), _) => (Some(k), None),
            (_, Some(j)) => (None, Some(j)),
            _ => continue,
        };
        for (e, acc, schedule) in &jobs {
            let hit = kind.is_some_and(|k| acc.kind_name == k)
                || job.is_some_and(|j| schedule.is_some_and(|s| s.name == j));
            if hit {
                let name = owner;
                let why = format!("quarantine: {:?} on the GPU: {}", rec.ty, rec.description);
                warn!("prism: job {e} (`{name}`) quarantined");
                commands.entity(e).insert((
                    Paused,
                    Quarantined(why.clone()),
                    JobStatus::Error(why),
                ));
            }
        }
    }
}

/// Initializes in the render world the resources of kernel `K` that are normally created in
/// `RenderStartup` (pipelines and bind group cache). Only needed when `add_kernel::<K>()` is
/// called after the app has started running (`RenderStartup` has already passed); idempotent.
#[doc(hidden)]
pub fn init_kernel_render_resources<K: Kernel>(app: &mut App) {
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        let world = render_app.world_mut();
        if !world.contains_resource::<KernelPipelines<K>>() {
            let res = KernelPipelines::<K>::from_world(world);
            world.insert_resource(res);
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (rerun_after_recovery, apply_compute_disabled)
            .after(PrismComputeSystems::ApplyFeedback)
            .run_if(crate::activity::compute_active),
    )
    .add_systems(
        PreUpdate,
        quarantine_jobs.after(PrismComputeSystems::ApplyFeedback),
    );
}
