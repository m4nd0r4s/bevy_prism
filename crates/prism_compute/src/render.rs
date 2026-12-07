//! Render world: job extraction, pipelines specialized per variant, cached bind groups and the
//! per-stage executors, which run the GPU graph nodes in topological order
//! (phase-0 §3.2; proposal §8.5).
//!
//! - Each stage has **one** executor (exclusive system) registered in the right schedule with hard
//!   edges (`RenderGraph` before/after `camera_driver`; `Core3d`/`Core2d` between Bevy's sets).
//!   The executor walks the stage's nodes in [`PrismGraph`](prism_graph::PrismGraph) order: each
//!   batch of dispatches becomes a compute pass (one-shot system with `RenderContext`) and each
//!   user render system runs as a one-shot between them. The one-shots' `Deferred` buffers are
//!   applied right after each run, so the order of the command buffers is the graph order,
//!   independent of Bevy's scheduler.
//! - Debug groups/labels: the pass is named after the stage and the batch (or the node); each
//!   dispatch sits in a `push_debug_group(node name)` (RenderDoc/Xcode).
//! - Two preparation paths share the same core ([`PipelineCore`]): typed jobs
//!   (`prepare_jobs::<K>`, one system per kernel) and the "type-erased" nodes (`ComputeJob`,
//!   `ComputeSequence` and `GpuCommands`), prepared by an exclusive system that calls, for each
//!   step, the function of its kernel type.
//! - Ping-pong: the bind groups of a dispatch with double resources are prepared for every parity
//!   combination; the right combination is chosen when the dispatch is **recorded**, and the
//!   parities are flipped right after (auto-swap and `.swap()`).
//!
//! Recovery rules (phase-0 §3.4): each kernel's pipeline/bind group cache and the timing meter
//! are `init_gpu_resource` resources (recreated at `RenderStartup` after a recover) and the bind
//! groups are revalidated every frame against the ids of the current GPU resources.

use std::borrow::Cow;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{
    BindGroup, BindGroupEntry, BufferInitDescriptor, BufferUsages, IntoBinding,
};
use prism_bevy_compat::render::submit::{CapturedCommands, DeferredCommands, capture_commands};
use prism_bevy_compat::render::wgpu_extra::ComputePassTimestampWrites;
use prism_bevy_compat::render::{
    BindGroupLayoutDescriptor, Buffer, CachedComputePipelineId, CachedPipelineState,
    ComputePassDescriptor, ComputePipelineDescriptor, CurrentView, Extract, GpuImage,
    GpuResourceAppExt, GpuShaderBuffer, PipelineCache, RenderAssets, RenderContext, RenderDevice,
    RenderEntity, RenderQueue, RootNonCameraView, ShaderBuffer, ViewPrepassTextures,
    ViewUniformOffset, ViewUniforms,
};
use prism_bevy_compat::schedule::{
    Core2d, Core2dSystems, Core3d, Core3dSystems, ExtractSchedule, Render, RenderGraph,
    RenderGraphSystems, RenderSystems, before_shadow_passes, camera_driver, tonemapping,
};
use prism_bevy_compat::shader::ShaderCacheError;
use prism_shader::ShaderDefVal;

use crate::activity::render_compute_active;
use crate::double::{SwapState, apply_main_world_swaps};
use crate::graph::{JobSchedule, RenderSystemSchedule};
use crate::job::{
    Dispatch, GpuStage, JobStatus, Paused, PipelinePolicy, RunOnce, fold_workgroups,
    workgroup_count,
};
use crate::kernel::{
    KERNEL_BIND_GROUP, Kernel, KernelBinding, KernelBindingKind, KernelResource, ViewResource,
    bind_group_layout, swap_states, view_bind_group_layout,
};
use crate::plugin::{JobFeedback, JobPlan, KernelShader, RunOnceGen};
use crate::registry::{self, ExtractPhase, KernelSystems, LiveJobs, PreparePhase};
use crate::render_system::RenderSystemIds;
use crate::runs::{Completion, ExtractedRuns, JobRuns, extract_runs};
use crate::step::{ErasedNode, ExtractedErased};
use crate::timing::{self, GpuTimer, TimingShared};

/// Compute system sets in the render world (inside `RenderSystems::PrepareBindGroups`, in this
/// order).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrismRenderSystems {
    /// Clears the frame's node list.
    Begin,
    /// One system per kernel: pipelines, bind groups and dispatches; also the render systems
    /// and the `ComputeJob`/`ComputeSequence`/`GpuCommands` nodes.
    Prepare,
    /// Sorts each stage's nodes by their position in the graph.
    Sort,
}

/// Maximum wait time of [`PipelinePolicy::BlockOnFirstUse`].
const BLOCK_TIMEOUT: Duration = Duration::from_secs(30);

/// Maximum number of distinct double resources in a dispatch (2^N bind groups per dispatch).
const MAX_SWAP_STATES: usize = 4;

/// Render-world frame counter (cache garbage collection).
#[derive(Resource, Default)]
pub(crate) struct PrismRenderFrame(pub u64);

/// Warnings already emitted by preparation (one per message).
#[derive(Resource, Default)]
pub(crate) struct PrepWarnings(pub HashSet<String>);

pub(crate) fn build_render_app(
    render_app: &mut SubApp,
    feedback: JobFeedback,
    shared: TimingShared,
) {
    render_app
        .insert_resource(feedback)
        .insert_resource(shared)
        .init_resource::<PreparedJobs>()
        .init_resource::<RenderSystemIds>()
        .init_resource::<ExtractedSystemSchedule>()
        .init_resource::<PrismRenderFrame>()
        .init_resource::<PrepWarnings>()
        .init_resource::<crate::views::PrismViewSlots>()
        .init_resource::<ExtractedErased>()
        .init_gpu_resource::<GpuTimer>()
        .init_gpu_resource::<crate::dynamic::DynamicPipelines>()
        .configure_sets(
            Render,
            (
                PrismRenderSystems::Begin,
                PrismRenderSystems::Prepare,
                PrismRenderSystems::Sort,
            )
                .chain()
                .in_set(RenderSystems::PrepareBindGroups)
                // prism-3xc.9: with no recent work in the main world, nothing runs.
                .run_if(render_compute_active),
        )
        .add_systems(
            ExtractSchedule,
            (extract_no_view_jobs, crate::dynamic::sync_dynamic_cores),
        )
        // v0.3.2: the frame's view slots (after Bevy creates the shadow views).
        .add_systems(
            Render,
            crate::views::prepare_view_slots.in_set(RenderSystems::PrepareViews),
        )
        .add_systems(
            ExtractSchedule,
            (
                extract_system_schedule,
                timing::extract_timing_settings,
                apply_main_world_swaps,
                crate::step::extract_erased,
                // `extract_jobs::<K>` of each typed kernel with jobs (see `registry`).
                registry::run_phase::<ExtractPhase>,
            )
                .run_if(render_compute_active),
        )
        .add_systems(
            Render,
            (
                (begin_frame, timing::begin_timing).in_set(PrismRenderSystems::Begin),
                // `prepare_erased` also runs `prepare_jobs::<K>` of each typed kernel with
                // extracted jobs (see `registry`).
                (prepare_render_systems, crate::step::prepare_erased)
                    .in_set(PrismRenderSystems::Prepare),
                sort_jobs.in_set(PrismRenderSystems::Sort),
                timing::map_timing
                    .in_set(RenderSystems::Cleanup)
                    .run_if(render_compute_active),
            ),
        )
        // Global executors (RenderGraph).
        .add_systems(
            RenderGraph,
            (
                exec_stage::<0>.before(camera_driver),
                (exec_stage::<5>, timing::resolve_timing)
                    .chain()
                    .after(camera_driver)
                    .in_set(RenderGraphSystems::Render),
            )
                .run_if(render_compute_active),
        )
        // Per-view executors (once per camera).
        .add_systems(
            Core3d,
            (
                // A9: also before the shadow passes (which Bevy does not order against the
                // prepass).
                before_shadow_passes(
                    (exec_stage::<1>, flush_stage::<1>)
                        .chain()
                        .before(Core3dSystems::Prepass),
                ),
                (exec_stage::<2>, flush_stage::<2>)
                    .chain()
                    .after(Core3dSystems::Prepass)
                    .before(Core3dSystems::MainPass),
                (exec_stage::<3>, flush_stage::<3>)
                    .chain()
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::EarlyPostProcess),
                (exec_stage::<4>, flush_stage::<4>)
                    .chain()
                    .in_set(Core3dSystems::PostProcess)
                    .before(tonemapping),
            )
                .run_if(render_compute_active),
        )
        .add_systems(
            Core2d,
            (
                (exec_stage::<1>, flush_stage::<1>)
                    .chain()
                    .before(Core2dSystems::Prepass),
                (exec_stage::<2>, flush_stage::<2>)
                    .chain()
                    .after(Core2dSystems::Prepass)
                    .before(Core2dSystems::MainPass),
                (exec_stage::<3>, flush_stage::<3>)
                    .chain()
                    .after(Core2dSystems::MainPass)
                    .before(Core2dSystems::EarlyPostProcess),
                (exec_stage::<4>, flush_stage::<4>)
                    .chain()
                    .in_set(Core2dSystems::PostProcess)
                    .before(tonemapping),
            )
                .run_if(render_compute_active),
        );
}

pub(crate) fn add_kernel_render<K: Kernel>(render_app: &mut SubApp, live: LiveJobs) {
    render_app.init_gpu_resource::<KernelPipelines<K>>();
    let world = render_app.world_mut();
    registry::register::<ExtractPhase>(
        world,
        KernelSystems::new(
            live.clone(),
            extract_gate::<K>,
            vec![Box::new(IntoSystem::into_system(extract_jobs::<K>))],
        ),
    );
    registry::register::<PreparePhase>(
        world,
        KernelSystems::new(
            live,
            prepare_gate::<K>,
            vec![Box::new(IntoSystem::into_system(prepare_jobs::<K>))],
        ),
    );
}

fn has_extracted<K: Kernel>(world: &World) -> bool {
    world
        .get_resource::<ExtractedJobs<K>>()
        .is_some_and(|e| !e.jobs.is_empty())
}

/// Extracts if there are `K` jobs in the main world or if the previous frame's list must be
/// emptied.
fn extract_gate<K: Kernel>(world: &World, live: &LiveJobs) -> bool {
    live.any() || has_extracted::<K>(world)
}

/// Prepares only if extraction left jobs.
fn prepare_gate<K: Kernel>(world: &World, _: &LiveJobs) -> bool {
    has_extracted::<K>(world)
}

// ---------------------------------------------------------------------------
// Extraction
// ---------------------------------------------------------------------------

/// Prepares a type-erased step (`ComputeJob`, sequence step, command) in the render world.
pub(crate) type PrepareFn =
    fn(&mut World, &ExtractedStep, &mut PrepCtx<'_>) -> (JobStatus, Option<PreparedDispatch>);

/// Context shared by the preparation of type-erased steps.
pub(crate) struct PrepCtx<'a> {
    pub cache: &'a mut PipelineCache,
    pub frame: u64,
    pub warned: &'a mut HashSet<String>,
}

/// Layout of a kernel discovered through reflection (`ComputeJob`).
#[derive(Debug)]
pub(crate) struct DynLayout {
    /// Key of the pipeline core (shader, entry point and layout).
    pub key: u64,
    /// Pipeline label.
    pub label: &'static str,
    /// `@group(0)` bindings followed by the per-view `@group(1)` ones (prism-aov.44).
    pub bindings: Vec<KernelBinding>,
}

/// An extracted dispatch (from a typed job or a type-erased step).
#[derive(Clone)]
pub(crate) struct ExtractedStep {
    /// Display name (debug groups, timings).
    pub name: String,
    /// Bind group cache key inside the kernel's core.
    pub cache_key: u64,
    pub shader: Handle<Shader>,
    pub entry: Cow<'static, str>,
    pub resources: Vec<KernelResource>,
    pub dispatch: Dispatch,
    pub policy: PipelinePolicy,
    pub variant_key: u64,
    pub shader_defs: Vec<ShaderDefVal>,
    pub constants: Vec<(String, f64)>,
    pub workgroup_size: [u32; 3],
    /// Flips the dispatch's double resources after each run.
    pub auto_swap: bool,
    /// `.swap()` before/after this dispatch (sequences and commands).
    pub swaps_before: Vec<SwapState>,
    pub swaps_after: Vec<SwapState>,
    /// Dynamic layout (`ComputeJob`); `None` for typed kernels.
    pub layout: Option<Arc<DynLayout>>,
    /// Job selected in the thread inspector (`debug` feature): pipeline with the debug
    /// `@group(3)` and the `PRISM_DEBUG*` defs (`docs/phase-4-design.md` §4.1).
    pub debug: bool,
    /// The kernel's bindings, when known without a [`DynLayout`] (typed kernels): what the thread
    /// inspector reads (`debug.rs`).
    pub bindings_fn: Option<fn() -> Vec<KernelBinding>>,
    /// Thread inspector: the band copied right before and right after this dispatch
    /// ([`BandSpec`]), only on the selected dispatch.
    pub band: Option<Arc<BandSpec>>,
    /// Thread inspector: a `#[view]` dispatch only runs in this view slot.
    pub view_slot: Option<u32>,
    /// Preparation in the render world (type-erased steps).
    pub prepare: PrepareFn,
}

/// The element of each readable `var<storage>` of the selected dispatch, copied right before and
/// right after it into the band buffer (prism-0cz.21, `docs/phase-4-design.md` §4.4).
#[derive(Debug, PartialEq)]
pub(crate) struct BandSpec {
    /// The band buffer (`COPY_DST | COPY_SRC`, read back every frame by a `CpuMirror`). Its first
    /// word is the stamp: the debug buffer's `FRAME` word, copied when the dispatch ran (0 =
    /// the dispatch has not run yet, the elements are not valid).
    pub dst: AssetId<ShaderBuffer>,
    pub entries: Vec<BandEntry>,
}

/// Byte offset of the stamp in the band, and of the first element.
pub(crate) const BAND_STAMP_BYTES: u64 = 4;

/// One binding's element: `size` bytes at `src_offset` of `src`, to `before`/`after` in the band.
#[derive(Debug, PartialEq)]
pub(crate) struct BandEntry {
    pub src: AssetId<ShaderBuffer>,
    pub src_offset: u64,
    pub size: u64,
    pub before: u64,
    pub after: u64,
}

/// A [`BandSpec`] resolved to GPU buffers.
pub(crate) struct PreparedBand {
    dst: Buffer,
    /// The debug buffer, for the stamp.
    stamp: Option<Buffer>,
    copies: Vec<(Buffer, BandEntry)>,
}

impl PreparedBand {
    /// Copies the element of every binding to its `before` (or `after`) slot of the band.
    fn copy(
        &self,
        encoder: &mut prism_bevy_compat::render::render_resource::CommandEncoder,
        after: bool,
    ) {
        for (src, e) in &self.copies {
            let at = if after { e.after } else { e.before };
            encoder.copy_buffer_to_buffer(src, e.src_offset, &self.dst, at, e.size);
        }
        if after && let Some(stamp) = &self.stamp {
            let frame = prism_debug::layout::header::FRAME as u64 * 4;
            encoder.copy_buffer_to_buffer(stamp, frame, &self.dst, 0, BAND_STAMP_BYTES);
        }
    }
}

/// Resolves `spec` (skips an entry whose buffer is not on the GPU, lacks `COPY_SRC` or is shorter
/// than the element; `None` while the band buffer itself is not on the GPU yet).
fn prepare_band(
    spec: &BandSpec,
    buffers: &RenderAssets<GpuShaderBuffer>,
) -> Option<Arc<PreparedBand>> {
    let dst = buffers.get(spec.dst)?;
    if !dst.buffer.usage().contains(BufferUsages::COPY_DST) {
        return None;
    }
    let mut copies = Vec::new();
    for e in &spec.entries {
        let Some(src) = buffers.get(e.src) else {
            continue;
        };
        if !src.buffer.usage().contains(BufferUsages::COPY_SRC)
            || e.src_offset + e.size > src.buffer.size()
        {
            continue;
        }
        copies.push((
            src.buffer.clone(),
            BandEntry {
                src: e.src,
                src_offset: e.src_offset,
                size: e.size,
                before: e.before,
                after: e.after,
            },
        ));
    }
    let stamp = buffers
        .get(prism_debug::debug_buffer_handle().id())
        .map(|b| b.buffer.clone())
        .filter(|b| b.usage().contains(BufferUsages::COPY_SRC));
    Some(Arc::new(PreparedBand {
        dst: dst.buffer.clone(),
        stamp,
        copies,
    }))
}

/// `PrepareFn` of typed jobs (unused: they have their own system).
pub(crate) fn prepare_unused(
    _: &mut World,
    _: &ExtractedStep,
    _: &mut PrepCtx<'_>,
) -> (JobStatus, Option<PreparedDispatch>) {
    (JobStatus::Pending, None)
}

struct ExtractedJob {
    entity: Entity,
    /// `RunInShadowViews` (v0.3.2).
    shadow_views: bool,
    stage: GpuStage,
    rank: u32,
    batch: u32,
    runs: ExtractedRuns,
    step: ExtractedStep,
}

#[derive(Resource)]
struct ExtractedJobs<K> {
    jobs: Vec<ExtractedJob>,
    _m: PhantomData<fn() -> K>,
}

type JobQuery<'a, K> = (
    Entity,
    &'a K,
    &'a Dispatch,
    &'a JobPlan,
    &'a JobSchedule,
    &'a JobRuns,
    Option<&'a PipelinePolicy>,
    Option<&'a RunOnceGen>,
    Has<RunOnce>,
    Has<crate::views::RunInShadowViews>,
);

#[allow(clippy::too_many_arguments)]
fn extract_jobs<K: Kernel>(
    mut commands: Commands,
    shader: Extract<Option<Res<KernelShader<K>>>>,
    debug: Extract<Option<Res<prism_debug::DebugSelection>>>,
    scope: Extract<Option<Res<prism_debug::DebugThreadScope>>>,
    target: Extract<Option<Res<crate::debug::ThreadTarget>>>,
    jobs: Extract<Query<JobQuery<K>, Without<Paused>>>,
    feedback: Res<JobFeedback>,
    existing: Option<ResMut<ExtractedJobs<K>>>,
) {
    // Fixed cost per registered kernel (`prism_std` registers ~20): with no jobs, no lock and no
    // commands; the previous frame's resource is reused (Vec cleared in place).
    let mut existing = existing;
    let mut out = match existing.as_deref_mut() {
        Some(ex) => {
            if jobs.is_empty() && ex.jobs.is_empty() {
                return;
            }
            let mut v = std::mem::take(&mut ex.jobs);
            v.clear();
            v
        }
        None => Vec::new(),
    };
    let shader = shader.as_ref().and_then(|s| s.handle.clone());
    let debug_job = debug_job(debug.as_deref());
    let band = debug_job.and_then(|j| target.as_deref().and_then(|t| t.band_for_job(j, 0)));
    if let Some(shader) = shader.filter(|_| !jobs.is_empty()) {
        // The ledger keeps the `RunOnce` generations already executed (global, unique u64s; it
        // grows by one entry per run, which is negligible).
        let fb = feedback.lock();
        for (entity, k, dispatch, plan, sched, runs, policy, gen_, run_once, shadow_views) in &jobs
        {
            if !plan.valid || !sched.scheduled {
                continue;
            }
            let Some(runs) = extract_runs(entity, runs, run_once, gen_, &fb) else {
                continue;
            };
            out.push(ExtractedJob {
                entity,
                shadow_views,
                stage: sched.stage,
                rank: sched.rank,
                batch: sched.batch,
                runs,
                step: ExtractedStep {
                    name: sched.name.clone(),
                    cache_key: entity.to_bits(),
                    shader: shader.clone(),
                    entry: Cow::Borrowed(K::entry_point()),
                    resources: k.resources(),
                    dispatch: dispatch.clone(),
                    policy: policy.copied().unwrap_or_default(),
                    variant_key: plan.variant_key,
                    shader_defs: plan.shader_defs.clone(),
                    constants: plan.constants.clone(),
                    workgroup_size: plan.workgroup_size,
                    auto_swap: true,
                    swaps_before: Vec::new(),
                    swaps_after: Vec::new(),
                    layout: None,
                    debug: debug_job == Some(entity),
                    bindings_fn: Some(K::bindings),
                    band: if debug_job == Some(entity) {
                        band.clone()
                    } else {
                        None
                    },
                    view_slot: if debug_job == Some(entity) {
                        scope.as_deref().and_then(|s| s.view)
                    } else {
                        None
                    },
                    prepare: prepare_unused,
                },
            });
        }
    }
    match existing {
        Some(mut ex) => ex.jobs = out,
        None => commands.insert_resource(ExtractedJobs::<K> {
            jobs: out,
            _m: PhantomData,
        }),
    }
}

#[derive(Resource, Default)]
struct ExtractedSystemSchedule(Vec<Option<crate::graph::PlannedSystem>>);

fn extract_system_schedule(
    schedule: Extract<Option<Res<RenderSystemSchedule>>>,
    mut out: ResMut<ExtractedSystemSchedule>,
) {
    out.0 = schedule.as_ref().map(|s| s.0.clone()).unwrap_or_default();
}

// ---------------------------------------------------------------------------
// Preparation
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Eq, Hash)]
enum ResourceKey {
    Buffer(prism_bevy_compat::render::render_resource::BufferId),
    View(prism_bevy_compat::render::render_resource::TextureViewId),
    Sampler(prism_bevy_compat::render::render_resource::SamplerId),
    Uniform(usize),
}

struct CachedBindGroup {
    key: Vec<ResourceKey>,
    bind_group: BindGroup,
    uniforms: Vec<(Buffer, Vec<u8>)>,
    used: u64,
}

#[derive(Clone, PartialEq)]
struct PipelineKey {
    variant: u64,
    entry: Cow<'static, str>,
    constants: Vec<(String, u64)>,
    debug: bool,
}

impl Eq for PipelineKey {}

impl std::hash::Hash for PipelineKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.variant.hash(state);
        self.entry.hash(state);
        self.constants.hash(state);
        self.debug.hash(state);
    }
}

/// Cache core of a kernel (typed or dynamic): layouts, specialized pipelines (per variant +
/// entry point + constants), bind groups per (key, parity combination) and view bind groups
/// (`#[view]`) per camera.
pub(crate) struct PipelineCore {
    label: Cow<'static, str>,
    layout: BindGroupLayoutDescriptor,
    view_layout: Option<BindGroupLayoutDescriptor>,
    /// `@group(0)` bindings (aligned with the resources).
    bindings: Vec<KernelBinding>,
    /// `@group(1)` bindings (`#[view]`).
    view_bindings: Vec<KernelBinding>,
    pipelines: HashMap<PipelineKey, CachedComputePipelineId>,
    bind_groups: HashMap<(u64, u32), CachedBindGroup>,
    view_groups: HashMap<Entity, (Vec<ResourceKey>, BindGroup)>,
    frame: u64,
}

impl PipelineCore {
    pub(crate) fn new(label: &'static str, all: &[KernelBinding]) -> Self {
        let (bindings, view_bindings): (Vec<_>, Vec<_>) = all
            .iter()
            .cloned()
            .partition(|b| b.group == KERNEL_BIND_GROUP);
        Self {
            label: Cow::Borrowed(label),
            layout: bind_group_layout(label, all),
            view_layout: view_bind_group_layout(label, all),
            bindings,
            view_bindings,
            pipelines: HashMap::default(),
            bind_groups: HashMap::default(),
            view_groups: HashMap::default(),
            frame: 0,
        }
    }

    /// On the first use in each frame, drops the bind groups not used in the previous frame.
    fn touch(&mut self, frame: u64) {
        if self.frame != frame {
            self.bind_groups
                .retain(|_, c| c.used.saturating_add(1) >= frame);
            self.frame = frame;
        }
    }
}

/// Per typed kernel cache. Recreated at `RenderStartup` (recovery).
#[derive(Resource)]
pub(crate) struct KernelPipelines<K> {
    pub(crate) core: PipelineCore,
    _m: PhantomData<fn() -> K>,
}

impl<K: Kernel> FromWorld for KernelPipelines<K> {
    fn from_world(_world: &mut World) -> Self {
        Self {
            core: PipelineCore::new(K::NAME, &K::bindings()),
            _m: PhantomData,
        }
    }
}

/// View bind groups per camera: `(camera, bind group, dynamic offset of the view uniform)`.
type ViewGroups = Arc<Vec<(Entity, BindGroup, Option<u32>)>>;

/// Resolved dispatch size.
#[derive(Clone)]
pub(crate) enum DispatchSize {
    Direct(UVec3),
    Indirect(Buffer, u64),
}

/// A dispatch ready to record.
#[derive(Clone)]
pub(crate) struct PreparedDispatch {
    pipeline: CachedComputePipelineId,
    /// `@group(0)` bind groups per parity combination (index = mask of `states`).
    bind_groups: Arc<[BindGroup]>,
    /// Double resources of the dispatch (bit `i` of the mask = parity of `states[i]`).
    states: Arc<[SwapState]>,
    view_groups: Option<ViewGroups>,
    /// Thread inspector: the bind groups of groups 1 (empty, if the kernel has no `#[view]`),
    /// 2 (empty) and 3 (debug buffer).
    debug_groups: Option<Arc<DebugGroups>>,
    /// Thread inspector: the band around this dispatch.
    band: Option<Arc<PreparedBand>>,
    /// Thread inspector: only this view slot (`#[view]` jobs).
    view_slot: Option<u32>,
    /// Also in the shadow views (`RunInShadowViews`, v0.3.2).
    pub(crate) shadow_views: bool,
    /// A global command that runs in every camera's execution, not only the first
    /// (`DispatchBuilder::per_camera`).
    pub(crate) per_camera: bool,
    size: DispatchSize,
    auto_swap: bool,
    swaps_before: Arc<[SwapState]>,
    swaps_after: Arc<[SwapState]>,
    completion: Option<Completion>,
}

impl PreparedDispatch {
    fn mask(&self) -> usize {
        self.states
            .iter()
            .enumerate()
            .map(|(i, s)| usize::from(s.render_parity()) << i)
            .sum()
    }
}

/// A prepared executable node.
pub(crate) enum PreparedKind {
    Dispatch(PreparedDispatch),
    /// Index into `RenderSystemIds`.
    System(usize),
}

pub(crate) struct PreparedNode {
    rank: u32,
    batch: u32,
    name: String,
    kind: PreparedKind,
    /// Render system that also runs in the auxiliary shadow views (v0.3.2).
    shadow_views: bool,
}

/// The frame's nodes, per stage, in graph order.
#[derive(Resource, Default)]
pub(crate) struct PreparedJobs {
    stages: [Vec<PreparedNode>; 6],
    /// In the per-view stages: the global nodes (without `#[view]`) already ran this frame
    /// (prism-aov.37). Reset in [`begin_frame`].
    global_done: [bool; 6],
}

/// Stretch of a stage executed in one go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment {
    /// Dispatches `a..b` (one batch = one compute pass).
    Batch(usize, usize),
    /// User render system (node index, system index).
    System(usize, usize),
}

impl PreparedJobs {
    fn segments(&self, stage: usize) -> Vec<Segment> {
        let list = &self.stages[stage];
        let mut out = Vec::new();
        let mut i = 0;
        while i < list.len() {
            match list[i].kind {
                PreparedKind::System(s) => {
                    out.push(Segment::System(i, s));
                    i += 1;
                }
                PreparedKind::Dispatch(_) => {
                    let start = i;
                    let b = list[i].batch;
                    i += 1;
                    while i < list.len()
                        && list[i].batch == b
                        && matches!(list[i].kind, PreparedKind::Dispatch(_))
                    {
                        i += 1;
                    }
                    out.push(Segment::Batch(start, i));
                }
            }
        }
        out
    }

    /// Adds `count` runs of a dispatch (the first one carries the completion record).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push_runs(
        &mut self,
        stage: GpuStage,
        rank: u32,
        batch: u32,
        name: &str,
        d: &PreparedDispatch,
        count: u32,
        completion: Option<Completion>,
    ) {
        for i in 0..count {
            let mut d = d.clone();
            d.completion = if i == 0 { completion } else { None };
            self.stages[stage.index()].push(PreparedNode {
                rank,
                batch,
                name: name.to_string(),
                kind: PreparedKind::Dispatch(d),
                shadow_views: false,
            });
        }
    }
}

fn begin_frame(mut prepared: ResMut<PreparedJobs>, mut frame: ResMut<PrismRenderFrame>) {
    frame.0 += 1;
    for s in &mut prepared.stages {
        s.clear();
    }
    prepared.global_done = [false; 6];
}

fn sort_jobs(mut prepared: ResMut<PreparedJobs>) {
    for s in &mut prepared.stages {
        // Stable: repeated runs and the steps of a sequence (same `rank`) keep the order in
        // which they were added.
        s.sort_by_key(|d| d.rank);
    }
}

fn prepare_render_systems(
    schedule: Res<ExtractedSystemSchedule>,
    ids: Res<RenderSystemIds>,
    mut prepared: ResMut<PreparedJobs>,
) {
    for (i, s) in schedule.0.iter().enumerate() {
        let Some((stage, rank, batch, name, shadow_views)) = s else {
            continue;
        };
        if i >= ids.0.len() {
            continue;
        }
        prepared.stages[stage.index()].push(PreparedNode {
            rank: *rank,
            batch: *batch,
            name: name.clone(),
            kind: PreparedKind::System(i),
            shadow_views: *shadow_views,
        });
    }
}

fn pipeline_status(state: &CachedPipelineState) -> JobStatus {
    match state {
        CachedPipelineState::Ok(_) => JobStatus::Ready,
        CachedPipelineState::Err(
            ShaderCacheError::ShaderNotLoaded(_) | ShaderCacheError::ShaderImportNotYetAvailable,
        ) => JobStatus::Pending,
        CachedPipelineState::Err(e) => JobStatus::Error(e.to_string()),
        _ => JobStatus::Pending,
    }
}

/// `PipelinePolicy::BlockOnFirstUse`: processes the `PipelineCache` queue until the pipeline
/// leaves `Queued`/`Creating` (or until [`BLOCK_TIMEOUT`]).
fn block_on_pipeline(cache: &mut PipelineCache, id: CachedComputePipelineId) {
    let start = Instant::now();
    loop {
        match cache.get_compute_pipeline_state(id) {
            CachedPipelineState::Ok(_) | CachedPipelineState::Err(_) => return,
            _ => {}
        }
        if start.elapsed() > BLOCK_TIMEOUT {
            warn!("BlockOnFirstUse: pipeline {id:?} was not ready within {BLOCK_TIMEOUT:?}");
            return;
        }
        cache.process_queue();
        if !matches!(
            cache.get_compute_pipeline_state(id),
            CachedPipelineState::Ok(_) | CachedPipelineState::Err(_)
        ) {
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

/// The worse of two states (`Error` > `Pending` > `Ready`).
pub(crate) fn worst_status(a: JobStatus, b: JobStatus) -> JobStatus {
    match (&a, &b) {
        (JobStatus::Error(_), _) => a,
        (_, JobStatus::Error(_)) => b,
        (JobStatus::Pending, _) => a,
        _ => b,
    }
}

/// Render-world resources used by preparation.
pub(crate) struct PrepEnv<'a> {
    pub cache: &'a mut PipelineCache,
    pub device: &'a RenderDevice,
    pub queue: &'a RenderQueue,
    pub buffers: &'a RenderAssets<GpuShaderBuffer>,
    pub images: &'a RenderAssets<GpuImage>,
    pub frame: u64,
    pub warned: &'a mut HashSet<String>,
}

/// Prepares a dispatch: pipeline (queued/cached), state, size and bind groups.
/// Returns the job state and, if everything is ready, the dispatch.
pub(crate) fn prepare_dispatch(
    core: &mut PipelineCore,
    step: &ExtractedStep,
    env: &mut PrepEnv<'_>,
    view_groups: Option<ViewGroups>,
) -> (JobStatus, Option<PreparedDispatch>) {
    core.touch(env.frame);
    let key = PipelineKey {
        variant: step.variant_key,
        entry: step.entry.clone(),
        constants: step
            .constants
            .iter()
            .map(|(n, v)| (n.clone(), v.to_bits()))
            .collect(),
        debug: step.debug,
    };
    let id = match core.pipelines.get(&key) {
        Some(id) => *id,
        None => {
            let mut layouts = vec![core.layout.clone()];
            if let Some(v) = &core.view_layout {
                layouts.push(v.clone());
            }
            let mut shader_defs = step.shader_defs.clone();
            if step.debug {
                // Thread inspector: empty groups 1 and 2 (if missing) and the buffer in 3.
                while layouts.len() < prism_debug::KERNEL_DEBUG_GROUP as usize {
                    layouts.push(empty_layout());
                }
                layouts.push(debug_layout());
                shader_defs.extend(prism_debug::kernel_defs());
            }
            let id = env.cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(format!("prism_kernel_{}", core.label).into()),
                layout: layouts,
                shader: step.shader.clone(),
                shader_defs,
                entry_point: Some(step.entry.clone()),
                constants: step
                    .constants
                    .iter()
                    .map(|(n, v)| (n.clone().into(), *v))
                    .collect(),
                zero_initialize_workgroup_memory: true,
                ..default()
            });
            core.pipelines.insert(key, id);
            id
        }
    };
    if step.policy == PipelinePolicy::BlockOnFirstUse {
        block_on_pipeline(env.cache, id);
    }
    let status = pipeline_status(env.cache.get_compute_pipeline_state(id));
    if !status.is_ready() {
        return (status, None);
    }
    let max_wg = env.device.limits().max_compute_workgroups_per_dimension;
    let size = match resolve_size(step, env.buffers, env.images, max_wg) {
        Ok(Some(s)) => s,
        Ok(None) => return (status, None),
        Err(msg) => {
            if env.warned.insert(format!("{}:{msg}", step.name)) {
                error!("job `{}`: {msg}", step.name);
            }
            return (JobStatus::Error(msg), None);
        }
    };
    let states = swap_states(&step.resources);
    if states.len() > MAX_SWAP_STATES {
        let msg = format!(
            "{} distinct double (ping_pong) resources in a dispatch; the maximum is {MAX_SWAP_STATES}",
            states.len()
        );
        if env.warned.insert(format!("{}:{msg}", step.name)) {
            error!("job `{}`: {msg}", step.name);
        }
        return (JobStatus::Error(msg), None);
    }
    let debug_groups = if step.debug {
        match debug_groups(core, env) {
            Some(g) => Some(g),
            None => return (status, None),
        }
    } else {
        None
    };
    let mut bind_groups = Vec::with_capacity(1 << states.len());
    for mask in 0..(1u32 << states.len()) {
        let Some(bg) = prepare_bind_group(core, step, mask, &states, env) else {
            return (status, None);
        };
        bind_groups.push(bg);
    }
    let d = PreparedDispatch {
        pipeline: id,
        bind_groups: bind_groups.into(),
        states: states.into(),
        view_groups,
        debug_groups,
        band: step
            .band
            .as_deref()
            .and_then(|b| prepare_band(b, env.buffers)),
        view_slot: step.view_slot,
        shadow_views: false,
        per_camera: false,
        size,
        auto_swap: step.auto_swap,
        swaps_before: step.swaps_before.clone().into(),
        swaps_after: step.swaps_after.clone().into(),
        completion: None,
    };
    (status, Some(d))
}

type ViewQueryItem<'a> = (
    Entity,
    &'a ViewUniformOffset,
    Option<&'a ViewPrepassTextures>,
);

#[allow(clippy::too_many_arguments)]
fn prepare_jobs<K: Kernel>(
    extracted: Option<Res<ExtractedJobs<K>>>,
    mut kp: ResMut<KernelPipelines<K>>,
    mut cache: ResMut<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    images: Res<RenderAssets<GpuImage>>,
    views: Query<ViewQueryItem>,
    view_uniforms: Res<ViewUniforms>,
    slots: Res<crate::views::PrismViewSlots>,
    mut prepared: ResMut<PreparedJobs>,
    feedback: Res<JobFeedback>,
    frame: Res<PrismRenderFrame>,
    mut warned: ResMut<PrepWarnings>,
) {
    let Some(ex) = extracted else { return };
    if ex.jobs.is_empty() {
        return;
    }
    let core = &mut kp.core;
    let mut statuses = Vec::with_capacity(ex.jobs.len());
    let view_groups: Option<ViewGroups> = core.view_layout.is_some().then(|| {
        Arc::new(prepare_view_groups(
            core,
            &cache,
            &device,
            views.iter(),
            &view_uniforms,
            &slots,
            &mut warned.0,
        ))
    });
    let mut env = PrepEnv {
        cache: &mut cache,
        device: &device,
        queue: &queue,
        buffers: &buffers,
        images: &images,
        frame: frame.0,
        warned: &mut warned.0,
    };
    for job in &ex.jobs {
        let count = job.runs.count(&feedback.lock());
        let (status, d) = prepare_dispatch(core, &job.step, &mut env, view_groups.clone());
        statuses.push((job.entity, status));
        let Some(mut d) = d else { continue };
        d.shadow_views = job.shadow_views;
        if count == 0 {
            continue;
        }
        prepared.push_runs(
            job.stage,
            job.rank,
            job.batch,
            &job.step.name,
            &d,
            count,
            job.runs.completion(count),
        );
    }
    feedback.lock().statuses.extend(statuses);
}

/// Dispatch size: `Ok(None)` = resource not on the GPU yet (retried next frame).
fn resolve_size(
    step: &ExtractedStep,
    buffers: &RenderAssets<GpuShaderBuffer>,
    images: &RenderAssets<GpuImage>,
    max_wg: u32,
) -> Result<Option<DispatchSize>, String> {
    let threads = match &step.dispatch {
        Dispatch::Indirect { buffer, offset } => {
            let Some(b) = buffers.get(buffer.id()) else {
                return Ok(None);
            };
            if !b.buffer.usage().contains(BufferUsages::INDIRECT) {
                return Err(
                    "the Dispatch::indirect buffer does not have BufferUsages::INDIRECT (create \
                     it with IndirectAssetsExt::indirect_buffer/indirect_counter)"
                        .into(),
                );
            }
            if offset % 4 != 0 || offset + 12 > b.buffer.size() {
                return Err(format!(
                    "Dispatch::indirect: invalid offset {offset} (must be a multiple of 4 with \
                     12 bytes fitting in a buffer of {} bytes)",
                    b.buffer.size()
                ));
            }
            return Ok(Some(DispatchSize::Indirect(b.buffer.clone(), *offset)));
        }
        Dispatch::Threads(t) | Dispatch::Workgroups(t) => *t,
        Dispatch::PerElement { buffer, elem_size } => {
            let Some(b) = buffers.get(buffer.id()) else {
                return Ok(None);
            };
            let n = b.buffer.size() / (*elem_size).max(1);
            UVec3::new(u32::try_from(n).unwrap_or(u32::MAX), 1, 1)
        }
        Dispatch::PerPixel(img) => {
            let Some(i) = images.get(img.id()) else {
                return Ok(None);
            };
            let s = i.texture_descriptor.size;
            UVec3::new(s.width, s.height, s.depth_or_array_layers)
        }
    };
    // `Dispatch::Workgroups` is passed through as is (the user asked for exact counts; above the
    // limit, wgpu reports the validation error). Thread-based dispatches are folded.
    if let Dispatch::Workgroups(w) = &step.dispatch {
        return Ok((w.min_element() > 0).then_some(DispatchSize::Direct(*w)));
    }
    let wg = workgroup_count(threads, step.workgroup_size);
    if wg.min_element() == 0 {
        return Ok(None);
    }
    fold_workgroups(wg, max_wg).map(|w| Some(DispatchSize::Direct(w)))
}

/// `@group(1)` (`#[view]`) bind groups for each camera with the requested resources.
fn prepare_view_groups<'v>(
    core: &mut PipelineCore,
    cache: &PipelineCache,
    device: &RenderDevice,
    views: impl IntoIterator<Item = ViewQueryItem<'v>>,
    view_uniforms: &ViewUniforms,
    slots: &crate::views::PrismViewSlots,
    warned: &mut HashSet<String>,
) -> Vec<(Entity, BindGroup, Option<u32>)> {
    let Some(layout_desc) = core.view_layout.clone() else {
        return Vec::new();
    };
    let uniform = view_uniforms.uniforms.binding();
    let uniform_id = view_uniforms.uniforms.buffer().map(|b| b.id());
    let mut out = Vec::new();
    let mut alive = HashSet::new();
    'views: for (entity, offset, prepass) in views {
        let mut key = Vec::new();
        let mut entries = Vec::new();
        let mut dyn_offset = None;
        for b in &core.view_bindings {
            let KernelBindingKind::View(r) = b.kind else {
                continue;
            };
            let resource = match r {
                ViewResource::Uniform => {
                    let (Some(u), Some(id)) = (uniform.clone(), uniform_id) else {
                        continue 'views;
                    };
                    key.push(ResourceKey::Buffer(id));
                    dyn_offset = Some(offset.offset);
                    u
                }
                ViewResource::Depth | ViewResource::Normal => {
                    let Some(p) = prepass else { continue 'views };
                    let (view, samples) = if r == ViewResource::Depth {
                        (
                            p.depth_only_view(),
                            p.depth.as_ref().map(|d| d.texture.texture.sample_count()),
                        )
                    } else {
                        (
                            p.normal_view(),
                            p.normal.as_ref().map(|n| n.texture.texture.sample_count()),
                        )
                    };
                    let Some(view) = view else { continue 'views };
                    if samples.unwrap_or(1) != 1 {
                        if warned.insert(format!("msaa:{entity}")) {
                            warn!(
                                "kernel with #[view(depth/normal)]: camera {entity} uses MSAA; \
                                 the job does not run on it (use Msaa::Off)"
                            );
                        }
                        continue 'views;
                    }
                    key.push(ResourceKey::View(view.id()));
                    view.into_binding()
                }
                ViewResource::Info => {
                    // Only views with a slot (cameras without `NoPrismViewJobs`, and the shadows).
                    let Some(slot) = slots.slot(entity) else {
                        continue 'views;
                    };
                    let Some((binding, buffer)) = slots.info_binding(slot) else {
                        continue 'views;
                    };
                    key.push(ResourceKey::Buffer(buffer.id()));
                    key.push(ResourceKey::Uniform(slot as usize));
                    binding
                }
            };
            entries.push(BindGroupEntry {
                binding: b.binding,
                resource,
            });
        }
        alive.insert(entity);
        if let Some((k, bg)) = core.view_groups.get(&entity)
            && *k == key
        {
            out.push((entity, bg.clone(), dyn_offset));
            continue;
        }
        let layout = cache.get_bind_group_layout(&layout_desc);
        let bg = device.create_bind_group(Some("prism_kernel_view_bind_group"), &layout, &entries);
        drop(entries);
        core.view_groups.insert(entity, (key, bg.clone()));
        out.push((entity, bg, dyn_offset));
    }
    core.view_groups.retain(|e, _| alive.contains(e));
    out
}

/// Concrete resource of a binding with the parity combination `mask`.
enum Concrete<'r> {
    Buffer(AssetId<ShaderBuffer>),
    Image(AssetId<Image>),
    Sampler(AssetId<Image>),
    Uniform(&'r [u8]),
}

fn concrete<'r>(r: &'r KernelResource, states: &[SwapState], mask: u32) -> Concrete<'r> {
    let parity = |s: &SwapState| {
        let i = states.iter().position(|x| x == s).unwrap_or(0);
        (mask >> i) & 1 == 1
    };
    match r {
        KernelResource::Buffer(id) => Concrete::Buffer(*id),
        KernelResource::Image(id) => Concrete::Image(*id),
        KernelResource::Sampler(id) => Concrete::Sampler(*id),
        KernelResource::Uniform(b) => Concrete::Uniform(b),
        KernelResource::DoubleBuffer { ids, swap, side } => {
            Concrete::Buffer(ids[side.index(parity(swap))])
        }
        KernelResource::DoubleImage { ids, swap, side } => {
            Concrete::Image(ids[side.index(parity(swap))])
        }
    }
}

/// Dispatch bind group for combination `mask`: reused while the GPU resources stay the same
/// (wgpu ids); uniforms are rewritten only when the bytes change.
fn prepare_bind_group(
    core: &mut PipelineCore,
    step: &ExtractedStep,
    mask: u32,
    states: &[SwapState],
    env: &mut PrepEnv<'_>,
) -> Option<BindGroup> {
    if step.resources.len() != core.bindings.len() {
        error!(
            "kernel `{}`: {} resources for {} bindings (bug in the derive)",
            core.label,
            step.resources.len(),
            core.bindings.len()
        );
        return None;
    }
    let resolved: Vec<Concrete> = step
        .resources
        .iter()
        .map(|r| concrete(r, states, mask))
        .collect();
    let (buffers, images) = (env.buffers, env.images);
    let mut key = Vec::with_capacity(resolved.len());
    let mut uniform_idx = 0usize;
    for r in &resolved {
        key.push(match r {
            Concrete::Buffer(id) => ResourceKey::Buffer(buffers.get(*id)?.buffer.id()),
            Concrete::Image(id) => ResourceKey::View(images.get(*id)?.texture_view.id()),
            Concrete::Sampler(id) => ResourceKey::Sampler(images.get(*id)?.sampler.id()),
            Concrete::Uniform(_) => {
                uniform_idx += 1;
                ResourceKey::Uniform(uniform_idx - 1)
            }
        });
    }
    let uniform_bytes: Vec<&[u8]> = resolved
        .iter()
        .filter_map(|r| match r {
            Concrete::Uniform(b) => Some(*b),
            _ => None,
        })
        .collect();

    let cache_key = (step.cache_key, mask);
    if let Some(cached) = core.bind_groups.get_mut(&cache_key)
        && cached.key == key
    {
        cached.used = env.frame;
        for ((buf, old), new) in cached.uniforms.iter_mut().zip(&uniform_bytes) {
            if old.as_slice() != *new {
                env.queue.write_buffer(buf, 0, new);
                *old = new.to_vec();
            }
        }
        return Some(cached.bind_group.clone());
    }

    let uniforms: Vec<(Buffer, Vec<u8>)> = uniform_bytes
        .iter()
        .map(|b| {
            let buf = env.device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some("prism_kernel_uniform"),
                contents: b,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            });
            (buf, b.to_vec())
        })
        .collect();
    let mut entries = Vec::with_capacity(resolved.len());
    let mut u = 0usize;
    for (b, r) in core.bindings.iter().zip(&resolved) {
        let resource = match r {
            Concrete::Buffer(id) => buffers.get(*id)?.buffer.as_entire_binding(),
            Concrete::Image(id) => (&images.get(*id)?.texture_view).into_binding(),
            Concrete::Sampler(id) => (&images.get(*id)?.sampler).into_binding(),
            Concrete::Uniform(_) => {
                u += 1;
                uniforms[u - 1].0.as_entire_binding()
            }
        };
        entries.push(BindGroupEntry {
            binding: b.binding,
            resource,
        });
    }
    let layout = env.cache.get_bind_group_layout(&core.layout);
    let bind_group = env
        .device
        .create_bind_group(Some(K_LABEL), &layout, &entries);
    drop(entries);
    core.bind_groups.insert(
        cache_key,
        CachedBindGroup {
            key,
            bind_group: bind_group.clone(),
            uniforms,
            used: env.frame,
        },
    );
    Some(bind_group)
}

const K_LABEL: &str = "prism_kernel_bind_group";

/// Prepares a step of typed kernel `K` (commands and sequences) with the kernel's core.
pub(crate) fn prepare_typed_step<K: Kernel>(
    world: &mut World,
    step: &ExtractedStep,
    ctx: &mut PrepCtx<'_>,
) -> (JobStatus, Option<PreparedDispatch>) {
    let Some(mut kp) = world.remove_resource::<KernelPipelines<K>>() else {
        return (
            JobStatus::Error(format!(
                "kernel `{}` was not registered in the render world (app.add_kernel::<..>())",
                K::NAME
            )),
            None,
        );
    };
    let r = prepare_with_core(world, &mut kp.core, step, ctx);
    world.insert_resource(kp);
    r
}

/// Prepares a step with a core already taken out of the world.
pub(crate) fn prepare_with_core(
    world: &World,
    core: &mut PipelineCore,
    step: &ExtractedStep,
    ctx: &mut PrepCtx<'_>,
) -> (JobStatus, Option<PreparedDispatch>) {
    let (Some(device), Some(queue), Some(buffers), Some(images)) = (
        world.get_resource::<RenderDevice>(),
        world.get_resource::<RenderQueue>(),
        world.get_resource::<RenderAssets<GpuShaderBuffer>>(),
        world.get_resource::<RenderAssets<GpuImage>>(),
    ) else {
        return (JobStatus::Pending, None);
    };
    let mut env = PrepEnv {
        cache: ctx.cache,
        device,
        queue,
        buffers,
        images,
        frame: ctx.frame,
        warned: ctx.warned,
    };
    // `ComputeJob` with per-view bindings (prism-aov.44): the `@group(1)` bind groups of each
    // view, as in typed jobs (`prepare_jobs`).
    // (The view query is only created for these jobs.)
    let view_groups = if core.view_layout.is_none() {
        None
    } else {
        let (Some(uniforms), Some(slots), Some(mut views)) = (
            world.get_resource::<ViewUniforms>(),
            world.get_resource::<crate::views::PrismViewSlots>(),
            world.try_query::<ViewQueryItem>(),
        ) else {
            return (JobStatus::Pending, None);
        };
        Some(Arc::new(prepare_view_groups(
            core,
            env.cache,
            device,
            views.iter(world),
            uniforms,
            slots,
            env.warned,
        )))
    };
    prepare_dispatch(core, step, &mut env, view_groups)
}

/// Adds a prepared type-erased node (all steps, `count` times).
pub(crate) fn push_erased(
    prepared: &mut PreparedJobs,
    node: &ErasedNode,
    steps: &[PreparedDispatch],
    count: u32,
) {
    let completion = node.runs.completion(count);
    for rep in 0..count {
        for (i, (step, d)) in node.steps.iter().zip(steps).enumerate() {
            let c = if rep == 0 && i == 0 { completion } else { None };
            prepared.push_runs(node.stage, node.rank, node.batch, &step.name, d, 1, c);
        }
    }
}

/// The job selected in the thread inspector (only with the `debug` feature).
pub(crate) fn debug_job(sel: Option<&prism_debug::DebugSelection>) -> Option<Entity> {
    match sel {
        Some(prism_debug::DebugSelection::Thread { job, .. }) if prism_debug::ENABLED => Some(*job),
        _ => None,
    }
}

/// Extra bind groups of a dispatch in debug.
pub(crate) struct DebugGroups {
    empty: BindGroup,
    debug: BindGroup,
}

fn empty_layout() -> BindGroupLayoutDescriptor {
    BindGroupLayoutDescriptor::new("prism_kernel_empty", &[])
}

fn debug_layout() -> BindGroupLayoutDescriptor {
    use prism_bevy_compat::render::ShaderStages;
    use prism_bevy_compat::render::binding_types::storage_buffer_sized;
    BindGroupLayoutDescriptor::new(
        "prism_kernel_debug",
        &[storage_buffer_sized(false, None)
            .build(prism_debug::KERNEL_DEBUG_BINDING, ShaderStages::COMPUTE)],
    )
}

/// The debug bind groups (the debug buffer must be on the GPU).
fn debug_groups(core: &PipelineCore, env: &mut PrepEnv<'_>) -> Option<Arc<DebugGroups>> {
    let buf = env.buffers.get(prism_debug::debug_buffer_handle().id())?;
    let empty = env.device.create_bind_group(
        Some("prism_kernel_empty"),
        &env.cache.get_bind_group_layout(&empty_layout()),
        &[],
    );
    let debug = env.device.create_bind_group(
        Some(&*format!("prism_kernel_debug_{}", core.label)),
        &env.cache.get_bind_group_layout(&debug_layout()),
        &[BindGroupEntry {
            binding: prism_debug::KERNEL_DEBUG_BINDING,
            resource: buf.buffer.as_entire_binding(),
        }],
    );
    Some(Arc::new(DebugGroups { empty, debug }))
}

// ---------------------------------------------------------------------------
// Executors
// ---------------------------------------------------------------------------

const STAGE_LABELS: [&str; 6] = [
    "prism_frame_start",
    "prism_before_prepass",
    "prism_after_prepass",
    "prism_after_main_pass",
    "prism_post_process",
    "prism_frame_end",
];

/// Executor of a stage (exclusive): walks the segments in graph order. In the per-view stages,
/// runs once per camera (`CurrentView`).
/// Commands recorded by the executor of a per-view stage, waiting for [`flush_stage`] (which
/// returns them to the frame queue at the topological position; see
/// `prism_bevy_compat::render::submit`).
#[derive(Resource, Default)]
struct StageCommands<const S: usize>(CapturedCommands);

/// Executor of a stage. In the per-view stages (inside `Core3d`/`Core2d`), the recorded commands
/// are captured and only go back to the queue at the following [`flush_stage`]: otherwise they
/// would enter the queue **before** all of the camera's Bevy passes (which only enter at the end
/// of the schedule).
fn exec_stage<const S: usize>(world: &mut World) {
    if GpuStage::ALL[S].is_per_view() {
        let ((), mut cmds) = capture_commands(world, exec_stage_inner::<S>);
        if !cmds.is_empty() {
            world
                .get_resource_or_init::<StageCommands<S>>()
                .0
                .append(&mut cmds);
        }
    } else {
        exec_stage_inner::<S>(world);
    }
}

/// Returns to the frame queue, at this system's position in the schedule, the commands that the
/// [`exec_stage`] of the same stage recorded.
fn flush_stage<const S: usize>(
    pending: Option<ResMut<StageCommands<S>>>,
    mut out: Deferred<DeferredCommands>,
) {
    if let Some(mut p) = pending {
        out.0.append(&mut p.0);
    }
}

/// Camera on which Prism runs nothing from the per-view stages: neither jobs (with or without
/// `#[view]`) nor render systems. For auxiliary cameras (presentation, debugging, UI) that must not
/// repeat the main camera's compute work: a `#[view]` culling job, for example, would run again
/// with that camera's frustum.
#[derive(Component, Clone, Copy, Debug, Default, Reflect)]
#[reflect(Component, Default)]
pub struct NoPrismViewJobs;

type CameraSkip = (RenderEntity, Has<NoPrismViewJobs>);

/// Copies the cameras' [`NoPrismViewJobs`] to the render world.
fn extract_no_view_jobs(
    mut commands: Commands,
    cameras: Extract<Query<CameraSkip, With<Camera>>>,
    marked: Query<Entity, With<NoPrismViewJobs>>,
) {
    for (e, skip) in &cameras {
        if skip {
            commands.entity(e).try_insert(NoPrismViewJobs);
        } else if marked.contains(e) {
            commands.entity(e).try_remove::<NoPrismViewJobs>();
        }
    }
}

/// What runs in one execution of a per-view stage (prism-aov.37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ViewRun {
    /// The global nodes (without `#[view]`) run in this execution.
    globals: bool,
    /// The `#[view]` nodes and the user render systems run in this execution (cameras
    /// only).
    per_camera: bool,
}

/// Decides what runs in one execution of a per-view stage. The global nodes run **once per
/// frame**, whatever the number of cameras and auxiliary views: on the first camera or, in
/// `BeforePrepass`, on the first root view (which may be the auxiliary view of a point/spot
/// shadow, which runs before the cameras: this way the job also feeds those shadows in the same
/// frame). In the other stages an auxiliary view does not have the camera passes (there is no
/// "after the main pass"), so nothing runs on it. Nodes with `#[view]` and render systems run per
/// camera, never in the auxiliary views.
fn view_run(stage: GpuStage, auxiliary: bool, globals_done: bool) -> ViewRun {
    let globals_here = !auxiliary || stage == GpuStage::BeforePrepass;
    ViewRun {
        globals: globals_here && !globals_done,
        per_camera: !auxiliary,
    }
}

fn exec_stage_inner<const S: usize>(world: &mut World) {
    let segments = match world.get_resource::<PreparedJobs>() {
        Some(p) if !p.stages[S].is_empty() => p.segments(S),
        _ => return,
    };
    let before_prepass = GpuStage::ALL[S] == GpuStage::BeforePrepass;
    let (view, run) = if GpuStage::ALL[S].is_per_view() {
        let view = world.get_resource::<CurrentView>().map(|v| v.0);
        if view.is_some_and(|v| world.get::<NoPrismViewJobs>(v).is_some()) {
            return;
        }
        let auxiliary = view.is_some_and(|v| world.get::<RootNonCameraView>(v).is_some());
        let mut prepared = world.resource_mut::<PreparedJobs>();
        let run = view_run(GpuStage::ALL[S], auxiliary, prepared.global_done[S]);
        if run.globals {
            prepared.global_done[S] = true;
        }
        (view, run)
    } else {
        (
            None,
            ViewRun {
                globals: true,
                per_camera: true,
            },
        )
    };
    // Views of the `#[view]` nodes in this execution (v0.3.2): on a camera, the camera itself;
    // with `RunInShadowViews`, also its directional cascades (only in `BeforePrepass`). On an
    // auxiliary shadow view (point/spot), only the nodes with `RunInShadowViews`, with that view.
    let views = if !run.per_camera {
        BatchViews {
            camera: None,
            shadows: view
                .filter(|_| before_prepass)
                .into_iter()
                .collect::<Vec<_>>()
                .into(),
        }
    } else {
        let shadows: Arc<[Entity]> = match (view, before_prepass) {
            (Some(v), true) => world
                .get_resource::<crate::views::PrismViewSlots>()
                .map(|s| s.cascades_of(v).into())
                .unwrap_or_else(|| Arc::from([])),
            _ => Arc::from([]),
        };
        BatchViews {
            camera: view,
            shadows,
        }
    };
    let aux_systems = !run.per_camera && before_prepass;
    for seg in segments {
        match seg {
            Segment::Batch(a, b) => {
                if let Err(e) = world
                    .run_system_cached_with(record_batch, (S, a, b, views.clone(), run.globals))
                {
                    warn!("prism: executor of stage {}: {e}", STAGE_LABELS[S]);
                }
            }
            Segment::System(node, _)
                if !run.per_camera
                    && !(aux_systems
                        && world
                            .get_resource::<PreparedJobs>()
                            .is_some_and(|p| p.stages[S][node].shadow_views)) => {}
            Segment::System(node, sys) => {
                let Some(id) = world
                    .get_resource::<RenderSystemIds>()
                    .and_then(|ids| ids.0.get(sys).copied())
                else {
                    continue;
                };
                let timed = world
                    .get_resource::<GpuTimer>()
                    .is_some_and(GpuTimer::inside_encoders);
                if timed {
                    let _ = world.run_system_cached_with(stamp, (S, node, true));
                }
                // `Skipped` (e.g. a `ViewQuery` that does not match the camera) is not an error.
                if let Err(e) = world.run_system(id) {
                    debug!("prism: render system skipped: {e}");
                }
                if timed {
                    let _ = world.run_system_cached_with(stamp, (S, node, false));
                }
            }
        }
    }
}

/// Timestamp in the encoder before/after a user render system.
fn stamp(
    In((stage, node, begin)): In<(usize, usize, bool)>,
    mut ctx: RenderContext,
    jobs: Res<PreparedJobs>,
    mut timer: ResMut<GpuTimer>,
    mut pending: Local<Option<u32>>,
) {
    if begin {
        let name = &jobs.stages[stage][node].name;
        *pending = timer.span(name, GpuStage::ALL[stage]).map(|(_, i)| i);
        if let (Some(i), Some(qs)) = (*pending, timer.query_set()) {
            ctx.command_encoder().write_timestamp(qs, i);
        }
    } else if let (Some(i), Some(qs)) = (pending.take(), timer.query_set()) {
        ctx.command_encoder().write_timestamp(qs, i + 1);
    }
}

/// Views of the `#[view]` nodes of an execution (see `exec_stage_inner`).
#[derive(Clone)]
struct BatchViews {
    /// The camera (all `#[view]` nodes).
    camera: Option<Entity>,
    /// Shadow views (only the nodes with `RunInShadowViews`).
    shadows: Arc<[Entity]>,
}

/// `(stage, start, end, views, global nodes run)`.
type BatchInput = (usize, usize, usize, BatchViews, bool);

/// Records the stage's dispatches `a..b` in one compute pass (or one pass per dispatch, with
/// timings on). Each dispatch's parity combination is read here, at record time, and the flips
/// (`.swap()`, auto-swap) are applied in recording order.
#[allow(clippy::too_many_arguments)]
fn record_batch(
    In((stage, a, b, views, globals)): In<BatchInput>,
    mut ctx: RenderContext,
    jobs: Res<PreparedJobs>,
    cache: Res<PipelineCache>,
    feedback: Res<JobFeedback>,
    mut timer: Option<ResMut<GpuTimer>>,
    recent: Option<Res<prism_gpu::RecentDispatches>>,
    slots: Option<Res<crate::views::PrismViewSlots>>,
) {
    let nodes = &jobs.stages[stage][a..b];
    let mut runnable = Vec::with_capacity(nodes.len());
    for node in nodes {
        let PreparedKind::Dispatch(d) = &node.kind else {
            continue;
        };
        // A hot reload may have sent the pipeline back to the queue: skip this frame.
        let Some(pipeline) = cache.get_compute_pipeline(d.pipeline) else {
            continue;
        };
        let vg: Vec<(&BindGroup, Option<u32>)> = match &d.view_groups {
            // Global nodes run once per frame; `per_camera` ones also in every other camera.
            None if !globals && !(d.per_camera && views.camera.is_some()) => continue,
            None => Vec::new(),
            Some(groups) => {
                let shadows: &[Entity] = if d.shadow_views { &views.shadows } else { &[] };
                let list: Vec<_> = views
                    .camera
                    .iter()
                    .chain(shadows)
                    .filter_map(|v| {
                        groups
                            .iter()
                            .find(|(e, ..)| e == v)
                            .map(|(_, bg, off)| (bg, *off, *v))
                    })
                    // Thread inspector: only the selected view slot.
                    .filter(|(_, _, v)| match (d.view_slot, &slots) {
                        (Some(s), Some(slots)) => slots.slot(*v) == Some(s),
                        _ => true,
                    })
                    .map(|(bg, off, _)| (bg, off))
                    .collect();
                if list.is_empty() {
                    continue;
                }
                list
            }
        };
        runnable.push((node, d, pipeline, vg));
    }
    if runnable.is_empty() {
        return;
    }
    let per_node = timer.as_ref().is_some_and(|t| t.active());
    // The selected thread-inspector dispatch (with a band) is recorded alone, between two copies
    // of its elements (copies cannot happen inside a compute pass).
    let groups: Vec<&[_]> = if per_node {
        runnable.chunks(1).collect()
    } else {
        let mut groups = Vec::new();
        let mut start = 0;
        for (i, r) in runnable.iter().enumerate() {
            if r.1.band.is_some() {
                if i > start {
                    groups.push(&runnable[start..i]);
                }
                groups.push(&runnable[i..=i]);
                start = i + 1;
            }
        }
        if start < runnable.len() {
            groups.push(&runnable[start..]);
        }
        groups
    };
    let mut done = Vec::new();
    for group in groups {
        let label = if group.len() == 1 {
            format!("{}/{}", STAGE_LABELS[stage], group[0].0.name)
        } else {
            format!("{}/batch{}", STAGE_LABELS[stage], group[0].0.batch)
        };
        let span = match timer.as_deref_mut() {
            Some(t) if per_node => t
                .span(&group[0].0.name, GpuStage::ALL[stage])
                .map(|(qs, i)| (qs.clone(), i)),
            _ => None,
        };
        // A band dispatch: the flips before it happen here (the copies and the dispatch see the
        // same state), and the copy of the "before" elements goes in before the pass.
        let band = (group.len() == 1)
            .then(|| group[0].1.band.clone())
            .flatten();
        if let Some(b) = &band {
            for s in group[0].1.swaps_before.iter() {
                s.render_flip();
            }
            b.copy(ctx.command_encoder(), false);
        }
        let mut pass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some(&label),
                timestamp_writes: span.as_ref().map(|(qs, i)| ComputePassTimestampWrites {
                    query_set: qs,
                    beginning_of_pass_write_index: Some(*i),
                    end_of_pass_write_index: Some(i + 1),
                }),
            });
        for (node, d, pipeline, vg) in group {
            if band.is_none() {
                for s in d.swaps_before.iter() {
                    s.render_flip();
                }
            }
            pass.push_debug_group(&node.name);
            // Dispatch error attribution by workgroups (§4.6).
            if let (Some(r), DispatchSize::Direct(w)) = (&recent, &d.size) {
                r.record(&node.name, w.to_array());
            }
            pass.set_pipeline(pipeline);
            let bg = &d.bind_groups[d.mask().min(d.bind_groups.len() - 1)];
            pass.set_bind_group(0, bg, &[]);
            if let Some(g) = &d.debug_groups {
                if vg.is_empty() {
                    pass.set_bind_group(1, &g.empty, &[]);
                }
                pass.set_bind_group(2, &g.empty, &[]);
                pass.set_bind_group(prism_debug::KERNEL_DEBUG_GROUP, &g.debug, &[]);
            }
            let dispatch = |pass: &mut prism_bevy_compat::render::render_resource::ComputePass<
                '_,
            >| match &d.size {
                DispatchSize::Direct(w) => pass.dispatch_workgroups(w.x, w.y, w.z),
                DispatchSize::Indirect(buf, off) => pass.dispatch_workgroups_indirect(buf, *off),
            };
            if vg.is_empty() {
                dispatch(&mut pass);
            }
            // Once per view (the camera and, with `RunInShadowViews`, the shadows).
            for (bg, off) in vg {
                match off {
                    Some(o) => pass.set_bind_group(1, *bg, &[*o]),
                    None => pass.set_bind_group(1, *bg, &[]),
                }
                dispatch(&mut pass);
            }
            pass.pop_debug_group();
            if d.auto_swap {
                for s in d.states.iter() {
                    s.render_flip();
                }
            }
            for s in d.swaps_after.iter() {
                s.render_flip();
            }
            if let Some(c) = d.completion {
                done.push(c);
            }
        }
        if let Some(b) = &band {
            drop(pass);
            b.copy(ctx.command_encoder(), true);
        }
    }
    if !done.is_empty() {
        let mut fb = feedback.lock();
        for c in done {
            c.apply(&mut fb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::AssetId;

    #[test]
    fn globals_run_once_per_frame_never_after_main_pass_in_auxiliary_views() {
        use GpuStage::*;
        for stage in [BeforePrepass, AfterPrepass, AfterMainPass, PostProcess] {
            // Already ran this frame: never again.
            assert!(!view_run(stage, false, true).globals);
            assert!(!view_run(stage, true, true).globals);
            // Camera: runs the globals (if they have not run yet) and the systems.
            assert_eq!(
                view_run(stage, false, false),
                ViewRun {
                    globals: true,
                    per_camera: true
                }
            );
            // Auxiliary view: only `BeforePrepass` runs the globals; `#[view]` and systems never.
            let aux = view_run(stage, true, false);
            assert_eq!(aux.globals, stage == BeforePrepass, "{stage:?}");
            assert!(!aux.per_camera);
        }
    }

    #[test]
    fn labels_match_stages() {
        assert_eq!(STAGE_LABELS.len(), GpuStage::ALL.len());
        assert_eq!(GpuStage::PostProcess.index(), 4);
    }

    #[test]
    fn asset_id_key() {
        // `KernelResource` is hashable (used in cache keys).
        let mut s = HashSet::new();
        s.insert(KernelResource::Image(AssetId::<Image>::default()));
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn segments_split_batches_and_systems() {
        let mut p = PreparedJobs::default();
        let mk = |rank, batch, kind| PreparedNode {
            rank,
            batch,
            name: String::new(),
            kind,
            shadow_views: false,
        };
        p.stages[0] = vec![
            mk(0, 0, PreparedKind::System(7)),
            mk(1, 1, PreparedKind::System(8)),
            mk(2, 2, PreparedKind::System(9)),
        ];
        assert_eq!(
            p.segments(0),
            [
                Segment::System(0, 7),
                Segment::System(1, 8),
                Segment::System(2, 9)
            ]
        );
    }

    #[test]
    fn concrete_follows_parity() {
        let s = SwapState::new();
        let a = AssetId::<ShaderBuffer>::Uuid {
            uuid: bevy::asset::uuid::Uuid::from_u128(4),
        };
        let b = AssetId::<ShaderBuffer>::Uuid {
            uuid: bevy::asset::uuid::Uuid::from_u128(5),
        };
        let r_in = KernelResource::DoubleBuffer {
            ids: [a, b],
            swap: s.clone(),
            side: crate::PingPongSide::In,
        };
        let states = [s];
        assert!(matches!(concrete(&r_in, &states, 0), Concrete::Buffer(x) if x == a));
        assert!(matches!(concrete(&r_in, &states, 1), Concrete::Buffer(x) if x == b));
        assert_eq!(
            worst_status(JobStatus::Ready, JobStatus::Pending),
            JobStatus::Pending
        );
        assert!(worst_status(JobStatus::Error("x".into()), JobStatus::Pending).is_error());
    }
}
