//! How many times each job runs in the frame (bead E2_RUN): [`RunEvery`], [`RunOnChange`],
//! [`RunManual`] and [`RunOnce`]. The decision is made in the main world (`PostUpdate`,
//! [`PrismComputeSystems::Runs`](crate::PrismComputeSystems::Runs)) and stored in the internal
//! component [`JobRuns`]; the render world only executes it.
//!
//! - **Per frame** (`Frame`, `FixedHz`, `Fixed`): a number of runs for this frame. If the
//!   pipeline is not ready, they are lost (they are time-based).
//! - **Per request** (`RunOnChange`, `RunManual`): a monotonic request counter. The render world
//!   records, per entity, up to which request it has executed (the same channel as `RunOnce`), so
//!   a request never runs twice nor gets lost with the pipelined rendering delay.

use bevy::asset::AssetEvent;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_graph::{GpuAccesses, GpuResource};

use crate::commands::GpuCommandQueue;
use crate::job::{Paused, RunEvery, RunManual, RunOnChange, RunOnce};
use crate::plugin::{FeedbackInner, JobFeedback, RunOnceGen};

/// Maximum runs per frame for `RunEvery::FixedHz`/`Fixed` and of requests served per frame.
pub(crate) const MAX_RUNS_PER_FRAME: u32 = 16;

/// A job's run decision (internal component, required on jobs).
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct JobRuns {
    /// This frame's decision.
    pub mode: RunMode,
    /// Requests (`RunManual`/`RunOnChange`) made so far.
    pub requested: u64,
    /// `FixedHz` time accumulator (seconds).
    pub acc: f64,
    /// The job component changed since the last plan (set by each job type's plan).
    pub changed: bool,
}

impl Default for JobRuns {
    fn default() -> Self {
        Self {
            mode: RunMode::PerFrame(1),
            requested: 0,
            acc: 0.0,
            changed: false,
        }
    }
}

/// Run mode decided in the main world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunMode {
    /// `n` runs this frame.
    PerFrame(u32),
    /// Execute up to request `n` (inclusive).
    Requested(u64),
    /// `RunOnce` (generation in `RunOnceGen`).
    Once,
}

/// Requested runs, as sent to the render world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtractedRuns {
    /// `n` runs this frame.
    PerFrame(u32),
    /// Up to the entity's request `n`.
    Requested(Entity, u64),
    /// `RunOnce` with the given generation.
    Once(Entity, u64),
}

impl ExtractedRuns {
    /// How many runs to do now.
    pub fn count(self, fb: &FeedbackInner) -> u32 {
        match self {
            ExtractedRuns::PerFrame(n) => n,
            ExtractedRuns::Once(..) => 1,
            ExtractedRuns::Requested(e, n) => {
                let done = fb.executed.get(&e).copied().unwrap_or(0);
                u32::try_from(n.saturating_sub(done))
                    .unwrap_or(u32::MAX)
                    .min(MAX_RUNS_PER_FRAME)
            }
        }
    }

    /// What to record in the channel when the run is recorded.
    pub fn completion(self, count: u32) -> Option<Completion> {
        match self {
            ExtractedRuns::PerFrame(_) => None,
            ExtractedRuns::Once(e, g) => Some(Completion::Once(e, g)),
            ExtractedRuns::Requested(e, n) => (n > 0).then_some(Completion::Requested(e, count)),
        }
    }
}

/// Run record (render world → shared channel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Completion {
    /// `RunOnce` executed (entity, generation).
    Once(Entity, u64),
    /// `n` requests served.
    Requested(Entity, u32),
}

impl Completion {
    pub fn apply(self, fb: &mut FeedbackInner) {
        match self {
            Completion::Once(e, g) => {
                fb.ledger.insert(g);
                fb.ran_once.insert(e);
            }
            Completion::Requested(e, n) => {
                *fb.executed.entry(e).or_insert(0) += u64::from(n);
            }
        }
    }
}

/// Runs to extract for a job (`None` = do not extract this frame).
pub(crate) fn extract_runs(
    entity: Entity,
    runs: &JobRuns,
    run_once: bool,
    generation: Option<&RunOnceGen>,
    fb: &FeedbackInner,
) -> Option<ExtractedRuns> {
    if run_once || runs.mode == RunMode::Once {
        // No generation yet (observer not applied): wait for the next frame.
        let g = generation?;
        if fb.ledger.contains(&g.0) {
            return None;
        }
        return Some(ExtractedRuns::Once(entity, g.0));
    }
    Some(match runs.mode {
        RunMode::PerFrame(n) => ExtractedRuns::PerFrame(n),
        RunMode::Requested(n) => ExtractedRuns::Requested(entity, n),
        RunMode::Once => unreachable!(),
    })
}

/// How many times `FixedMain` ran this frame.
#[derive(Resource, Default, Debug)]
pub(crate) struct FixedRunsThisFrame(pub u32);

/// Resources modified on the CPU this frame (`AssetEvent::Modified`).
#[derive(Resource, Default, Debug)]
pub(crate) struct ChangedAssets(pub HashSet<GpuResource>);

fn reset_fixed_runs(mut f: ResMut<FixedRunsThisFrame>) {
    f.0 = 0;
}

fn count_fixed_run(mut f: ResMut<FixedRunsThisFrame>) {
    f.0 += 1;
}

pub(crate) fn collect_changed_assets(
    mut buffers: MessageReader<AssetEvent<ShaderBuffer>>,
    mut images: MessageReader<AssetEvent<Image>>,
    mut out: ResMut<ChangedAssets>,
) {
    out.0.clear();
    for ev in buffers.read() {
        if let AssetEvent::Modified { id } = ev {
            out.0.insert(GpuResource::Buffer(*id));
        }
    }
    for ev in images.read() {
        if let AssetEvent::Modified { id } = ev {
            out.0.insert(GpuResource::Image(*id));
        }
    }
}

type RunQuery<'a> = (
    Entity,
    &'a mut JobRuns,
    Option<&'a GpuAccesses>,
    Option<&'a RunEvery>,
    Has<RunOnce>,
    Has<RunManual>,
    Has<RunOnChange>,
);

/// Decides each job's runs this frame.
pub(crate) fn decide_runs(
    time: Res<Time>,
    fixed: Res<FixedRunsThisFrame>,
    changed: Res<ChangedAssets>,
    feedback: Res<JobFeedback>,
    mut queue: ResMut<GpuCommandQueue>,
    mut jobs: Query<RunQuery, Without<Paused>>,
    mut warned: Local<HashSet<Entity>>,
) {
    for e in std::mem::take(&mut queue.triggers) {
        match jobs.get_mut(e) {
            Ok((_, mut runs, .., true, _)) => runs.requested += 1,
            Ok(_) => {
                if warned.insert(e) {
                    warn!(
                        "GpuCommands::trigger({e}): the job has no RunManual; the trigger was \
                         ignored"
                    );
                }
            }
            // Paused or not a job: the trigger is lost.
            Err(_) => debug!("GpuCommands::trigger({e}): entity is not an active job"),
        }
    }
    let executed = {
        let fb = feedback.lock();
        fb.executed.clone()
    };
    let dt = f64::from(time.delta_secs());
    for (e, mut runs, accesses, every, once, manual, on_change) in &mut jobs {
        let runs = &mut *runs;
        let changed_now = std::mem::take(&mut runs.changed);
        let mode = if once {
            RunMode::Once
        } else if manual {
            RunMode::Requested(runs.requested)
        } else if on_change {
            let assets =
                accesses.is_some_and(|a| a.accesses.iter().any(|(r, _)| changed.0.contains(r)));
            let done = executed.get(&e).copied().unwrap_or(0);
            // Coalesce: only one pending request at a time.
            if (changed_now || assets) && runs.requested <= done {
                runs.requested = done + 1;
            }
            RunMode::Requested(runs.requested)
        } else {
            match every.copied().unwrap_or_default() {
                RunEvery::Frame => RunMode::PerFrame(1),
                RunEvery::Fixed => RunMode::PerFrame(fixed.0.min(MAX_RUNS_PER_FRAME)),
                RunEvery::FixedHz(hz) => {
                    let hz = f64::from(hz.max(0.0));
                    if hz == 0.0 {
                        RunMode::PerFrame(0)
                    } else {
                        runs.acc += dt;
                        let n = (runs.acc * hz).floor();
                        let n = n.min(f64::from(MAX_RUNS_PER_FRAME));
                        runs.acc = (runs.acc - n / hz).clamp(0.0, 1.0 / hz);
                        RunMode::PerFrame(n as u32)
                    }
                }
            }
        };
        if runs.mode != mode {
            runs.mode = mode;
        }
    }
}

/// Forgets the run records of despawned jobs.
fn forget_job(ev: On<Remove<JobRuns>>, feedback: Res<JobFeedback>) {
    feedback.lock().executed.remove(&ev.entity);
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<FixedRunsThisFrame>()
        .init_resource::<ChangedAssets>()
        .add_systems(
            First,
            reset_fixed_runs.run_if(crate::activity::compute_active),
        )
        .add_systems(
            FixedFirst,
            count_fixed_run.run_if(crate::activity::compute_active),
        )
        .add_observer(forget_job);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_counts_and_completion() {
        let mut fb = FeedbackInner::default();
        let e = Entity::from_raw_u32(7).unwrap();
        let r = ExtractedRuns::Requested(e, 3);
        assert_eq!(r.count(&fb), 3);
        r.completion(3).unwrap().apply(&mut fb);
        assert_eq!(r.count(&fb), 0);
        assert_eq!(ExtractedRuns::Requested(e, 5).count(&fb), 2);
        assert_eq!(ExtractedRuns::Requested(e, 0).completion(0), None);
        let o = ExtractedRuns::Once(e, 9);
        o.completion(1).unwrap().apply(&mut fb);
        assert!(fb.ledger.contains(&9) && fb.ran_once.contains(&e));
    }

    #[test]
    fn extract_once_respects_ledger() {
        let mut fb = FeedbackInner::default();
        let e = Entity::from_raw_u32(1).unwrap();
        let runs = JobRuns::default();
        assert_eq!(extract_runs(e, &runs, true, None, &fb), None);
        let g = RunOnceGen(4);
        assert_eq!(
            extract_runs(e, &runs, true, Some(&g), &fb),
            Some(ExtractedRuns::Once(e, 4))
        );
        fb.ledger.insert(4);
        assert_eq!(extract_runs(e, &runs, true, Some(&g), &fb), None);
        assert_eq!(
            extract_runs(e, &runs, false, None, &fb),
            Some(ExtractedRuns::PerFrame(1))
        );
    }
}
