//! Level 3 (proposal §7.4): [`GpuCommands`], imperative dispatches recorded by any main-world
//! system, and [`GpuAlgorithm`], the basis of multi-pass algorithms (`prism_std`).

use bevy::ecs::system::SystemParam;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_gpu::{GpuBuffer, GpuType};
use prism_graph::{Access, GpuResource, GpuStage};

use crate::double::{SwapState, Swappable};
use crate::job::{AsImageHandle, Dispatch, JobSeq, PipelinePolicy};
use crate::render::ExtractedStep;
use crate::step::{ComputeStep, IntoComputeStep, StepOptions, hash_key, plan_step};

/// A recorded command.
pub(crate) struct RecordedCommand {
    kernel: ComputeStep,
    dispatch: Option<Dispatch>,
    stage: Option<GpuStage>,
    label: Option<String>,
    labels: Vec<String>,
    after: Vec<String>,
    before: Vec<String>,
    order: i32,
    policy: PipelinePolicy,
    seq: u64,
    /// Atomic group (`GpuCommands::run`); 0 = standalone command.
    group: u64,
    /// Frames the command has already been deferred (shader/variant still loading).
    deferred: u32,
    /// Runs in every camera's execution of its stage, not only the first (`per_camera`).
    per_camera: bool,
}

pub(crate) enum QueueItem {
    Dispatch(Box<RecordedCommand>),
    /// Swap of a double resource (and the atomic group it belongs to; 0 = standalone).
    Swap(SwapState, u64),
}

impl QueueItem {
    fn group(&self) -> u64 {
        match self {
            QueueItem::Dispatch(c) => c.group,
            QueueItem::Swap(_, g) => *g,
        }
    }

    fn set_group(&mut self, group: u64) {
        match self {
            QueueItem::Dispatch(c) => c.group = group,
            QueueItem::Swap(_, g) => *g = group,
        }
    }
}

/// Frames a command may stay deferred (shader still loading) before it is dropped.
pub const MAX_COMMAND_DEFER_FRAMES: u32 = 600;

/// Commands recorded this frame (main world), in recording order.
#[derive(Resource, Default)]
pub struct GpuCommandQueue {
    items: Vec<QueueItem>,
    pub(crate) triggers: Vec<Entity>,
    next_group: u64,
}

impl GpuCommandQueue {
    /// Number of recorded items not yet planned (dispatches and swaps), including those deferred
    /// from previous frames because a shader was still loading. After `PostUpdate`, `is_empty()`
    /// means everything recorded was planned and runs this frame.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` if there are no pending commands.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// There are items or triggers to plan (compute activity, [`crate::activity`]).
    pub(crate) fn has_work(&self) -> bool {
        !self.items.is_empty() || !self.triggers.is_empty()
    }
}

/// `SystemParam` to record compute dispatches from any main-world system.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/burst.wesl")]
/// struct SpawnBurst {
///     #[storage(read_write)] particles: GpuBuffer<Vec4>,
///     #[uniform] origin: Vec4,
/// }
///
/// #[derive(Component)]
/// struct Emitter { buffer: GpuBuffer<Vec4>, pos: Vec3 }
///
/// fn explode(mut gpu: GpuCommands, q: Query<&Emitter>, keys: Res<ButtonInput<KeyCode>>) {
///     if keys.just_pressed(KeyCode::Space) {
///         for e in &q {
///             gpu.dispatch(SpawnBurst { particles: e.buffer.clone(), origin: e.pos.extend(1.0) })
///                 .threads(500)
///                 .stage(GpuStage::FrameStart)
///                 .label("burst");
///         }
///     }
/// }
/// ```
///
/// - A frame's commands are planned in `PostUpdate` ([`PrismComputeSystems::PlanDynamic`]),
///   become GPU graph nodes (accesses taken from the kernel) and run **once**, in that frame.
///   Record in `Update` (or before `PrismComputeSystems::PlanDynamic`); anything recorded later
///   runs in the next frame.
/// - **Order**: within the same stage (explicit or inferred), commands run in recording order
///   (a hard constraint, even across different systems: the order in which the systems ran
///   applies). Data still orders the commands relative to jobs.
/// - **Pipeline**: `PipelinePolicy::BlockOnFirstUse` by default (a command is an event: on first
///   use the frame waits for the pipeline to compile). A command whose shader (or variant) has
///   not loaded yet is **deferred** to the next frame, together with everything recorded after
///   it (the queue is FIFO: recording order is preserved); after [`MAX_COMMAND_DEFER_FRAMES`]
///   frames it is dropped with a warning. A command with an error is dropped (with a log). The
///   commands of a [`GpuAlgorithm`] are atomic ([`Self::run`]).
/// - Double resources (`ping_pong`) swap after each command (auto-swap); [`Self::swap`] swaps
///   explicitly between two commands.
/// - Typed kernels must be registered (`add_kernel`); `#[view]` is not accepted.
///
/// [`PrismComputeSystems::PlanDynamic`]: crate::PrismComputeSystems::PlanDynamic
#[derive(SystemParam)]
pub struct GpuCommands<'w> {
    queue: ResMut<'w, GpuCommandQueue>,
}

impl GpuCommands<'_> {
    /// Records a dispatch of `kernel` (a `#[derive(Kernel)]` or a `ComputeJob`). Give the size
    /// with `.threads(n)`, `.workgroups(..)`, `.per_element(..)`, `.per_pixel(..)`,
    /// `.indirect(..)` or `.with(Dispatch)`.
    pub fn dispatch(&mut self, kernel: impl IntoComputeStep) -> DispatchBuilder<'_> {
        self.queue
            .items
            .push(QueueItem::Dispatch(Box::new(RecordedCommand {
                kernel: kernel.into_compute_step(),
                dispatch: None,
                stage: None,
                label: None,
                labels: Vec::new(),
                after: Vec::new(),
                before: Vec::new(),
                order: 0,
                policy: PipelinePolicy::BlockOnFirstUse,
                seq: JobSeq::default().0,
                group: 0,
                deferred: 0,
                per_camera: false,
            })));
        let Some(QueueItem::Dispatch(cmd)) = self.queue.items.last_mut() else {
            unreachable!()
        };
        DispatchBuilder { cmd }
    }

    /// Swaps the sides of a double resource between the previous command and the next.
    pub fn swap(&mut self, double: &impl Swappable) {
        self.queue
            .items
            .push(QueueItem::Swap(double.swap_state().clone(), 0));
    }

    /// Records an algorithm (one or more dispatches). The returned [`RecordedRange`] applies stage,
    /// label and order to all the commands the algorithm recorded.
    ///
    /// An algorithm's commands are **atomic**: either all run in the same frame or none do. If
    /// one of them is still waiting for its shader (or a new variant) to load, the whole algorithm
    /// is deferred to the next frame (see [`GpuCommands`]); if one of them has an error, none runs.
    pub fn run(&mut self, algorithm: impl GpuAlgorithm) -> RecordedRange<'_> {
        let start = self.queue.items.len();
        algorithm.record(self);
        self.queue.next_group += 1;
        let group = self.queue.next_group;
        for item in &mut self.queue.items[start..] {
            item.set_group(group);
        }
        RecordedRange {
            items: &mut self.queue.items[start..],
        }
    }

    /// Commands still in the queue: those deferred from previous frames (shader or variant still
    /// loading) plus those recorded this frame. A system that records the same work every frame
    /// can wait for `pending() == 0` before recording, so it does not pile up copies while the
    /// shaders load (they would all run together on the first ready frame).
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_compute::prelude::*;
    /// fn every_frame(mut gpu: GpuCommands) {
    ///     if gpu.pending() > 0 {
    ///         return; // the previous frame's work has not run yet
    ///     }
    ///     // gpu.run(..);
    /// }
    /// ```
    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Triggers a job with [`RunManual`](crate::RunManual) (or a `ComputeSequence` with it):
    /// one run per trigger, in the next frame in which the pipeline is ready.
    pub fn trigger(&mut self, entity: Entity) {
        self.queue.triggers.push(entity);
    }
}

/// Configures the last dispatch recorded by [`GpuCommands::dispatch`].
pub struct DispatchBuilder<'a> {
    cmd: &'a mut RecordedCommand,
}

impl DispatchBuilder<'_> {
    /// Dispatch size.
    pub fn with(self, dispatch: Dispatch) -> Self {
        self.cmd.dispatch = Some(dispatch);
        self
    }

    /// `n` threads in X.
    pub fn threads(self, n: u32) -> Self {
        self.with(Dispatch::threads(n))
    }

    /// Threads in 3D.
    pub fn threads_3d(self, v: UVec3) -> Self {
        self.with(Dispatch::threads_3d(v))
    }

    /// Fixed workgroups.
    pub fn workgroups(self, v: UVec3) -> Self {
        self.with(Dispatch::workgroups(v))
    }

    /// One thread per element of `buffer`.
    pub fn per_element<T: GpuType>(self, buffer: &GpuBuffer<T>) -> Self {
        self.with(Dispatch::per_element(buffer))
    }

    /// One thread per pixel of `image`.
    pub fn per_pixel(self, image: impl AsImageHandle) -> Self {
        self.with(Dispatch::per_pixel(image))
    }

    /// Workgroups read by the GPU from `args` at byte `offset`.
    pub fn indirect<T: GpuType>(self, args: &GpuBuffer<T>, offset: u64) -> Self {
        self.with(Dispatch::indirect(args, offset))
    }

    /// Explicit stage (without it, inferred by the graph).
    pub fn stage(self, stage: GpuStage) -> Self {
        self.cmd.stage = Some(stage);
        self
    }

    /// Node name (diagnostics, timings, `GpuOrder`).
    pub fn label(self, label: impl Into<String>) -> Self {
        self.cmd.label = Some(label.into());
        self
    }

    /// Runs after the nodes labeled `label`.
    pub fn after(self, label: impl Into<String>) -> Self {
        self.cmd.after.push(label.into());
        self
    }

    /// Runs before the nodes labeled `label`.
    pub fn before(self, label: impl Into<String>) -> Self {
        self.cmd.before.push(label.into());
        self
    }

    /// Explicit order (like `JobOrder`).
    pub fn order(self, order: i32) -> Self {
        self.cmd.order = order;
        self
    }

    /// Pipeline policy (default: `BlockOnFirstUse`).
    pub fn policy(self, policy: PipelinePolicy) -> Self {
        self.cmd.policy = policy;
        self
    }

    /// Runs in **every camera's** execution of its per-view stage (`BeforePrepass`,
    /// `AfterPrepass`, ...), in the same position of the stage's order, instead of once per frame
    /// in the first camera. For a chain that depends on the view's results (a per-camera sort
    /// that ends in the camera's own draw): the chain's buffers are rewritten by each camera in
    /// turn, and each camera's main pass reads what its own execution wrote. Ignored in the
    /// stages that run once per frame, and in the auxiliary shadow views (point and spot faces).
    pub fn per_camera(self) -> Self {
        self.cmd.per_camera = true;
        self
    }
}

/// The commands recorded by a [`GpuAlgorithm`] (see [`GpuCommands::run`]).
pub struct RecordedRange<'a> {
    items: &'a mut [QueueItem],
}

impl RecordedRange<'_> {
    fn each(self, mut f: impl FnMut(&mut RecordedCommand)) -> Self {
        for i in self.items.iter_mut() {
            if let QueueItem::Dispatch(c) = i {
                f(c);
            }
        }
        self
    }

    /// Stage of all of the algorithm's commands.
    pub fn stage(self, stage: GpuStage) -> Self {
        self.each(|c| c.stage = Some(stage))
    }

    /// Extra label on all commands (for other nodes' `GpuOrder`/`.after(..)`).
    pub fn label(self, label: impl Into<String>) -> Self {
        let l = label.into();
        self.each(|c| c.labels.push(l.clone()))
    }

    /// All commands run after the nodes labeled `label`.
    pub fn after(self, label: impl Into<String>) -> Self {
        let l = label.into();
        self.each(|c| c.after.push(l.clone()))
    }

    /// All commands run before the nodes labeled `label`.
    pub fn before(self, label: impl Into<String>) -> Self {
        let l = label.into();
        self.each(|c| c.before.push(l.clone()))
    }

    /// Runs all of the algorithm's commands in every camera's execution (see
    /// [`DispatchBuilder::per_camera`]).
    pub fn per_camera(self) -> Self {
        self.each(|c| c.per_camera = true)
    }

    /// Number of recorded dispatches.
    pub fn len(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, QueueItem::Dispatch(_)))
            .count()
    }

    /// `true` if the algorithm recorded no dispatches.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A GPU algorithm that records one or more dispatches (e.g. `prism_std`'s scan, sort, reduce).
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/pass_step.wesl")]
/// struct PassStep { #[storage(ping_pong)] data: DoubleBuffer<u32>, #[uniform] step: UVec4 }
///
/// /// `n` passes over `data`, each reading the previous one's result.
/// struct Passes { data: DoubleBuffer<u32>, n: u32 }
///
/// impl GpuAlgorithm for Passes {
///     fn record(self, gpu: &mut GpuCommands) {
///         for i in 0..self.n {
///             // Each dispatch swaps `data` (auto-swap): the next one reads what this one wrote.
///             gpu.dispatch(PassStep { data: self.data.clone(), step: UVec4::splat(i) })
///                 .per_element(self.data.front());
///         }
///     }
///
///     fn register(app: &mut App) {
///         app.add_kernel::<PassStep>();
///     }
/// }
///
/// fn system(mut gpu: GpuCommands, data: Res<MyData>) {
///     gpu.run(Passes { data: data.0.clone(), n: 4 }).stage(GpuStage::FrameStart).label("passes");
/// }
/// # #[derive(Resource)] struct MyData(DoubleBuffer<u32>);
/// // App::new().add_gpu_algorithm::<Passes>()
/// ```
pub trait GpuAlgorithm {
    /// Records the algorithm's dispatches (and swaps).
    fn record(self, gpu: &mut GpuCommands);

    /// Registers what the algorithm needs (kernels, modules). Called by
    /// [`GpuAlgorithmAppExt::add_gpu_algorithm`].
    fn register(_app: &mut App)
    where
        Self: Sized,
    {
    }
}

/// Algorithm registration.
pub trait GpuAlgorithmAppExt {
    /// Calls `A::register(app)` (registers the algorithm's kernels).
    fn add_gpu_algorithm<A: GpuAlgorithm>(&mut self) -> &mut Self;
}

impl GpuAlgorithmAppExt for App {
    fn add_gpu_algorithm<A: GpuAlgorithm>(&mut self) -> &mut Self {
        A::register(self);
        self
    }
}

// ---------------------------------------------------------------------------
// Plan (main world)
// ---------------------------------------------------------------------------

/// A planned command: the graph node and the step to extract.
pub(crate) struct PlannedCommand {
    pub name: String,
    pub step: ExtractedStep,
    pub accesses: Vec<(GpuResource, Access)>,
    pub stage: Option<GpuStage>,
    pub order: i32,
    pub seq: u64,
    pub labels: Vec<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    /// `(stage, position, batch)` from this frame's graph.
    pub schedule: Option<(GpuStage, u32, u32)>,
    /// See [`DispatchBuilder::per_camera`].
    pub per_camera: bool,
}

/// The frame's planned commands (main world; read by extraction).
#[derive(Resource, Default)]
pub(crate) struct PlannedCommands {
    pub cmds: Vec<PlannedCommand>,
}

/// Command errors already reported.
#[derive(Resource, Default)]
pub(crate) struct CommandErrors(HashSet<String>);

/// Result of planning a command before it is committed.
struct TentativeCommand {
    cmd: RecordedCommand,
    name: String,
    step: ExtractedStep,
    accesses: Vec<(GpuResource, Access)>,
}

/// Main world (exclusive): plans the recorded commands.
///
/// Items are processed in blocks: an atomic group (`GpuCommands::run`) or a standalone item.
/// If any command in the block is pending (shader/variant loading), the block and everything
/// after it go back to the queue (next frame). If any has an error, the whole block is dropped.
/// Otherwise, the block is committed.
pub(crate) fn plan_commands(world: &mut World) {
    let items = std::mem::take(&mut world.resource_mut::<GpuCommandQueue>().items);
    let mut planned: Vec<PlannedCommand> = Vec::new();
    if items.is_empty() {
        world.resource_mut::<PlannedCommands>().cmds = planned;
        return;
    }
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut pending_before: Vec<SwapState> = Vec::new();
    let mut nth: HashMap<String, u32> = HashMap::default();
    // Hidden label of the previous command with the same stage (recording order).
    let mut prev_by_stage: HashMap<Option<GpuStage>, String> = HashMap::default();
    let mut deferred: Vec<QueueItem> = Vec::new();
    let mut iter = items.into_iter().peekable();
    'blocks: while let Some(first) = iter.next() {
        // Build the block: a whole atomic group or a standalone item.
        let group = first.group();
        let mut block = vec![first];
        if group != 0 {
            while iter.peek().is_some_and(|i| i.group() == group) {
                block.extend(iter.next());
            }
        }
        // Plan the block without committing.
        let mut tentative: Vec<Option<TentativeCommand>> = Vec::with_capacity(block.len());
        let mut block_error = false;
        let mut block_pending = false;
        for item in &block {
            let QueueItem::Dispatch(cmd) = item else {
                tentative.push(None);
                continue;
            };
            let kind = cmd.kernel.kind_name();
            let name = cmd.label.clone().unwrap_or_else(|| kind.to_string());
            let Some(dispatch) = &cmd.dispatch else {
                errors.push(format!(
                    "GpuCommands::dispatch(`{name}`): missing the size (.threads(n), \
                     .workgroups(..), .per_element(..), .per_pixel(..), .indirect(..) or \
                     .with(Dispatch))"
                ));
                block_error = true;
                break;
            };
            let opts = StepOptions {
                name: name.clone(),
                dispatch,
                policy: cmd.policy,
                cache_key: 0,
                auto_swap: true,
                swaps_before: Vec::new(),
                swaps_after: Vec::new(),
                allow_view: false,
            };
            match plan_step(world, &cmd.kernel, opts) {
                Ok(p) => tentative.push(Some(TentativeCommand {
                    cmd: RecordedCommand {
                        kernel: cmd.kernel.clone(),
                        dispatch: None,
                        stage: cmd.stage,
                        label: cmd.label.clone(),
                        labels: cmd.labels.clone(),
                        after: cmd.after.clone(),
                        before: cmd.before.clone(),
                        order: cmd.order,
                        policy: cmd.policy,
                        seq: cmd.seq,
                        group: cmd.group,
                        deferred: cmd.deferred,
                        per_camera: cmd.per_camera,
                    },
                    name,
                    step: p.step,
                    accesses: p.accesses,
                })),
                Err(None) => {
                    if cmd.deferred >= MAX_COMMAND_DEFER_FRAMES {
                        warnings.push(format!(
                            "GpuCommands: `{name}` dropped (shader still loading after \
                             {MAX_COMMAND_DEFER_FRAMES} frames)"
                        ));
                        block_error = true;
                    } else {
                        block_pending = true;
                    }
                    break;
                }
                Err(Some((m, true))) => {
                    errors.push(format!("GpuCommands: `{name}`: {m}"));
                    block_error = true;
                    break;
                }
                Err(Some((m, false))) => {
                    debug!("GpuCommands: `{name}` dropped: {m}");
                    block_error = true;
                    break;
                }
            }
        }
        if block_pending {
            // The block and everything after it wait for the next frame (FIFO order).
            for mut item in block.into_iter().chain(iter) {
                if let QueueItem::Dispatch(c) = &mut item {
                    c.deferred += 1;
                }
                deferred.push(item);
            }
            break 'blocks;
        }
        if block_error {
            if group != 0 {
                debug!("GpuCommands: whole algorithm dropped (one command failed)");
            }
            continue;
        }
        // Commit the block.
        for (item, t) in block.into_iter().zip(tentative) {
            match (item, t) {
                (QueueItem::Swap(s, _), _) => match planned.last_mut() {
                    Some(p) => p.step.swaps_after.push(s),
                    None => pending_before.push(s),
                },
                (QueueItem::Dispatch(_), Some(t)) => {
                    let TentativeCommand {
                        cmd,
                        name,
                        mut step,
                        accesses,
                    } = t;
                    let n = nth.entry(name.clone()).or_insert(0);
                    step.cache_key = hash_key(("prism_gpu_command", &name, *n));
                    *n += 1;
                    step.swaps_before = std::mem::take(&mut pending_before);
                    let hidden = format!("__prism_cmd_{}", cmd.seq);
                    let mut after = cmd.after;
                    if let Some(prev) = prev_by_stage.insert(cmd.stage, hidden.clone()) {
                        after.push(prev);
                    }
                    let mut labels = cmd.labels;
                    labels.push(hidden);
                    if let Some(l) = &cmd.label {
                        labels.push(l.clone());
                    }
                    planned.push(PlannedCommand {
                        name,
                        step,
                        accesses,
                        stage: cmd.stage,
                        order: cmd.order,
                        seq: cmd.seq,
                        labels,
                        after,
                        before: cmd.before,
                        schedule: None,
                        per_camera: cmd.per_camera,
                    });
                }
                (QueueItem::Dispatch(_), None) => unreachable!("unplanned command in an ok block"),
            }
        }
    }
    for w in warnings {
        warn!("{w}");
    }
    if !errors.is_empty() {
        let mut reported = world.resource_mut::<CommandErrors>();
        for e in errors {
            if reported.0.insert(e.clone()) {
                error!("{e}");
            }
        }
    }
    if !deferred.is_empty() {
        let mut queue = world.resource_mut::<GpuCommandQueue>();
        // What was recorded after planning (e.g. in `Last`) goes behind the deferred ones.
        deferred.append(&mut queue.items);
        queue.items = deferred;
    }
    world.resource_mut::<PlannedCommands>().cmds = planned;
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<GpuCommandQueue>()
        .init_resource::<PlannedCommands>()
        .init_resource::<CommandErrors>();
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::SystemState;
    use prism_gpu::GpuBuffer;

    use super::*;
    use crate::DoubleBuffer;

    #[test]
    fn pending_counts_recorded_items() {
        let mut world = World::new();
        world.init_resource::<GpuCommandQueue>();
        let double = DoubleBuffer::<u32>::new(
            GpuBuffer::from_handle(Handle::default()),
            GpuBuffer::from_handle(Handle::default()),
        );
        let mut state = SystemState::<GpuCommands>::new(&mut world);
        let mut gpu = state.get_mut(&mut world).expect("GpuCommands");
        assert_eq!(gpu.pending(), 0);
        gpu.swap(&double);
        gpu.swap(&double);
        assert_eq!(gpu.pending(), 2);
        state.apply(&mut world);
        assert_eq!(world.resource::<GpuCommandQueue>().len(), 2);
    }
}
