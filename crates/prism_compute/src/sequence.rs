//! [`ComputeSequence`]: several dispatches in order, with double-resource swaps between them, as
//! a single node of the GPU graph (proposal §7.5, bead E2_SEQ).

use std::borrow::Cow;
use std::sync::Arc;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use prism_graph::{GpuAccesses, GpuLabel};

use crate::double::{SwapState, Swappable};
use crate::graph::JobSchedule;
use crate::job::{Dispatch, JobSeq, JobStatus};
use crate::plugin::JobPlan;
use crate::runs::JobRuns;
use crate::step::{ComputeStep, ErasedItem, ErasedPlan, IntoComputeStep};

/// A sequence of dispatches (of typed kernels and/or [`ComputeJob`](crate::ComputeJob)s)
/// executed in order, in a single stage, as **one node** of the GPU graph.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/jacobi.wesl")]
/// struct Jacobi {
///     #[storage(ping_pong)] x: DoubleBuffer<f32>,
///     #[storage(read)] b: GpuBuffer<f32>,
/// }
///
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let x = gpu.double_buffer(vec![0.0f32; 1024]);
///     let b = gpu.buffer(vec![1.0f32; 1024]);
///     let seq = ComputeSequence::new("solver")
///         .repeat(40, |s, _| {
///             s.step(Jacobi { x: x.clone(), b: b.clone() }, Dispatch::per_element(&b)).swap(&x)
///         });
///     commands.spawn((seq, RunEvery::Frame));
/// }
/// ```
///
/// - **One node**: the accesses of all steps are merged; the graph puts the whole sequence in one
///   stage (the entity's `GpuStage`, or inferred) and the steps run back to back, in the same
///   compute pass, in the given order. `RunEvery`/`RunOnce`/`RunOnChange`/`RunManual`,
///   [`Paused`](crate::Paused), `JobOrder`, `GpuOrder`, `GpuLabel` and `PipelinePolicy` apply to
///   the whole sequence.
/// - **Swaps**: `.swap(&x)` swaps the sides of `x` at that point (when the commands are
///   recorded). Inside a sequence **there is no auto-swap**: the swaps are the ones you wrote.
/// - **All or nothing**: the sequence only runs in a frame where all steps are ready
///   (pipelines compiled and resources on the GPU); the [`JobStatus`] is the worst among the steps.
/// - **Timings**: each step is measured under the name `"<sequence>/<kernel>"` (repetitions add up
///   in [`PrismTimings`](crate::PrismTimings), with `runs` = number of executions).
/// - Kernels with `#[view]` are not accepted (error in `JobStatus`). Every typed kernel used must
///   be registered with `add_kernel`.
#[derive(Component, Clone)]
#[component(on_add = add_label)]
#[require(
    JobStatus,
    JobPlan,
    JobSeq,
    JobSchedule,
    GpuAccesses,
    JobRuns,
    ErasedPlan
)]
pub struct ComputeSequence {
    name: Cow<'static, str>,
    items: Arc<Vec<SeqItem>>,
}

#[derive(Clone)]
pub(crate) enum SeqItem {
    Step {
        kernel: ComputeStep,
        dispatch: Dispatch,
        label: Option<String>,
    },
    Swap(SwapState),
}

impl std::fmt::Debug for ComputeSequence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComputeSequence")
            .field("name", &self.name)
            .field("steps", &self.len())
            .finish()
    }
}

fn add_label(mut world: DeferredWorld, ctx: HookContext) {
    let Some(name) = world
        .get::<ComputeSequence>(ctx.entity)
        .map(|s| s.name.clone())
    else {
        return;
    };
    if world.get::<GpuLabel>(ctx.entity).is_none() {
        world
            .commands()
            .entity(ctx.entity)
            .insert_if_new(GpuLabel(name));
    }
}

impl ComputeSequence {
    /// Empty sequence named `name` (becomes the node's `GpuLabel` if the entity has none).
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            name: name.into(),
            items: Arc::new(Vec::new()),
        }
    }

    /// The sequence name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Number of steps (not counting swaps).
    pub fn len(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, SeqItem::Step { .. }))
            .count()
    }

    /// `true` with no steps.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn push(mut self, item: SeqItem) -> Self {
        Arc::make_mut(&mut self.items).push(item);
        self
    }

    /// Appends a dispatch of `kernel` (typed or `ComputeJob`).
    pub fn step(self, kernel: impl IntoComputeStep, dispatch: Dispatch) -> Self {
        self.push(SeqItem::Step {
            kernel: kernel.into_compute_step(),
            dispatch,
            label: None,
        })
    }

    /// Like [`Self::step`], with a custom name for the step (debug groups and timings).
    pub fn step_labeled(
        self,
        label: impl Into<String>,
        kernel: impl IntoComputeStep,
        dispatch: Dispatch,
    ) -> Self {
        self.push(SeqItem::Step {
            kernel: kernel.into_compute_step(),
            dispatch,
            label: Some(label.into()),
        })
    }

    /// Swaps the sides of a [`DoubleBuffer`](crate::DoubleBuffer)/[`DoubleTexture`](crate::DoubleTexture)
    /// at this point of the sequence.
    pub fn swap(self, double: &impl Swappable) -> Self {
        self.push(SeqItem::Swap(double.swap_state().clone()))
    }

    /// Repeats `n` times: `f(sequence, i)` appends the items of iteration `i`.
    pub fn repeat(mut self, n: u32, mut f: impl FnMut(Self, u32) -> Self) -> Self {
        for i in 0..n {
            self = f(self, i);
        }
        self
    }

    pub(crate) fn items(&self) -> Vec<ErasedItem> {
        self.items
            .iter()
            .map(|i| match i {
                SeqItem::Step {
                    kernel,
                    dispatch,
                    label,
                } => ErasedItem::Step {
                    kernel: kernel.clone(),
                    dispatch: Some(dispatch.clone()),
                    label: label.clone(),
                },
                SeqItem::Swap(s) => ErasedItem::Swap(s.clone()),
            })
            .collect()
    }
}
