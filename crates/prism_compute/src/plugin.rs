//! Main world: [`PrismComputePlugin`], [`KernelAppExt::add_kernel`], per-variant Rust↔shader
//! validation, each job's plan and applying the render world's feedback (`JobStatus`, `RunOnce`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::AssetEventSystems;
use bevy::ecs::system::BoxedSystem;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use prism_bevy_compat::schedule::RenderApp;
use prism_gpu::PrismGpuPlugin;
use prism_shader::{
    GeneratedModulesAppExt, MISSING_IMPORT, PrismShaderPlugin, ShaderDefVal, ShaderDiagnostic,
    ShaderError, ShaderWatch, WatchStatus, check_watched_shaders,
};

use prism_graph::{Access, GpuAccesses, GpuResource, GpuStage, GraphSettings, PrismGraph, Scope};

use crate::activity::{ComputeActivity, compute_active};
use crate::commands::plan_commands;
use crate::dynamic::{ComputeJob, KernelAsset, KernelAssetPaths};
use crate::graph::{JobSchedule, RenderSystemSchedule, build_graph};
use crate::job::{Dispatch, JobSeq, JobStatus, Paused, RunOnce};
use crate::kernel::{
    Kernel, KernelBinding, KernelBindingKind, ValidatedVariant, ViewResource, check_stage_limits,
    kernel_accesses, validate_kernel,
};
use crate::registry::{self, KernelSystems, LiveJobs, PlanPhase};
use crate::render;
use crate::render_system::RenderSystemRegistry;
use crate::runs::{JobRuns, collect_changed_assets, decide_runs};
use crate::sequence::ComputeSequence;
use crate::step::{mark_changed, plan_erased_entities};
use crate::timing::{PrismTimings, TimingShared, apply_timings};

/// Compute system sets in the main world.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrismComputeSystems {
    /// `PreUpdate`: applies the render world's feedback (`JobStatus`, consumed `RunOnce`).
    ApplyFeedback,
    /// `PostUpdate` (after `check_watched_shaders`): validates variants and plans the jobs.
    Plan,
    /// `PostUpdate`, after [`Self::Plan`]: plans the type-erased nodes (`ComputeJob`,
    /// `ComputeSequence`) and the commands recorded by `GpuCommands` this frame.
    PlanDynamic,
    /// `PostUpdate`, after [`Self::PlanDynamic`]: decides how many times each job runs this
    /// frame (`RunEvery`, `RunOnChange`, `RunManual`, triggers).
    Runs,
    /// `PostUpdate`, after [`Self::Runs`]: builds the frame's `PrismGraph` (stage, order and
    /// batch of each node).
    Graph,
}

/// Prism's compute plugin: per-stage executors (table in phase-0 §3.2) with strong edges,
/// submission order within the stage and [`JobStatus`] syncing.
///
/// Adds `PrismShaderPlugin` and `PrismGpuPlugin` if they are not present yet
/// (`bevy_prism::PrismPlugins` already adds all three). Add it after `DefaultPlugins` and
/// register the kernels with [`KernelAppExt::add_kernel`].
pub struct PrismComputePlugin;

impl Plugin for PrismComputePlugin {
    fn build(&self, app: &mut App) {
        // The components a scene or an editor holds (`registry.schema`, prism-az1.100).
        app.register_type::<crate::Dispatch>()
            .register_type::<crate::RunEvery>()
            .register_type::<crate::RunOnChange>()
            .register_type::<crate::RunManual>()
            .register_type::<crate::RunOnce>()
            .register_type::<crate::Paused>()
            .register_type::<crate::PipelinePolicy>()
            .register_type::<crate::JobOrder>()
            .register_type::<crate::JobStatus>()
            .register_type::<crate::JobSeq>()
            .register_type::<crate::JobSchedule>()
            .register_type::<crate::RerunOnRecovery>()
            .register_type::<crate::Quarantined>()
            .register_type::<crate::NoPrismViewJobs>()
            .register_type::<crate::RunInShadowViews>()
            .register_type::<prism_graph::GpuStage>()
            .register_type::<prism_graph::GpuLabel>()
            .register_type::<prism_graph::GpuOrder>();
        if !app.is_plugin_added::<PrismShaderPlugin>() {
            app.add_plugins(PrismShaderPlugin);
        }
        if !app.is_plugin_added::<PrismGpuPlugin>() {
            app.add_plugins(PrismGpuPlugin);
        }
        // Phase 4 §4: `bevy_prism::debug` importable by kernels; thread inspector.
        crate::debug::install(app);
        let feedback = JobFeedback::default();
        let timing = TimingShared::default();
        let activity = app
            .world_mut()
            .get_resource_or_init::<ComputeActivity>()
            .clone();
        app.insert_resource(feedback.clone())
            .insert_resource(timing.clone())
            .init_resource::<GraphSettings>()
            .init_resource::<PrismGraph>()
            .init_resource::<PrismTimings>()
            .init_resource::<RenderSystemRegistry>()
            .init_resource::<RenderSystemSchedule>()
            .init_resource::<PlanFrame>()
            .configure_sets(
                PostUpdate,
                (
                    PrismComputeSystems::Plan
                        .after(check_watched_shaders)
                        .after(AssetEventSystems),
                    PrismComputeSystems::PlanDynamic.after(PrismComputeSystems::Plan),
                    PrismComputeSystems::Runs.after(PrismComputeSystems::PlanDynamic),
                    PrismComputeSystems::Graph.after(PrismComputeSystems::Runs),
                )
                    // prism-3xc.9: with no work, the base sets do not run.
                    .run_if(compute_active),
            )
            .configure_sets(
                PreUpdate,
                PrismComputeSystems::ApplyFeedback.run_if(compute_active),
            )
            .add_systems(
                PreUpdate,
                (apply_feedback, apply_timings).in_set(PrismComputeSystems::ApplyFeedback),
            )
            .add_systems(
                PostUpdate,
                (
                    collect_changed_assets.in_set(PrismComputeSystems::Plan),
                    (plan_erased_entities, plan_commands)
                        .chain()
                        .in_set(PrismComputeSystems::PlanDynamic),
                    // Outside the sets (which only run with work): releases the `ComputeJob` shader
                    // copies also after the last job is gone (prism-3xc.12).
                    crate::dynamic::sweep_kernel_shader_copies
                        .after(PrismComputeSystems::PlanDynamic),
                    // One system for all typed kernels (each one's `mark_changed`/`plan_jobs`, only
                    // for those with jobs); see `registry`.
                    plan_kernels.in_set(PrismComputeSystems::Plan),
                    decide_runs.in_set(PrismComputeSystems::Runs),
                    build_graph.in_set(PrismComputeSystems::Graph),
                ),
            )
            .add_observer(on_run_once_insert)
            .add_plugins((
                crate::recovery::plugin,
                crate::runs::plugin,
                crate::commands::plugin,
            ));
        if app.world().contains_resource::<AssetServer>() {
            app.init_asset::<KernelAsset>()
                .init_resource::<KernelAssetPaths>()
                .init_resource::<crate::names::GpuResourceNames>();
        } else {
            warn!(
                "PrismComputePlugin: no AssetServer (add DefaultPlugins first); \
                 ComputeJob/KernelAssets unavailable"
            );
        }
        // `mark_changed` of the type-erased jobs through the phase registry (only with live jobs).
        for (live, system) in [
            (
                LiveJobs::observe::<ComputeJob>(app),
                Box::new(IntoSystem::into_system(mark_changed::<ComputeJob>)) as BoxedSystem,
            ),
            (
                LiveJobs::observe::<ComputeSequence>(app),
                Box::new(IntoSystem::into_system(mark_changed::<ComputeSequence>)),
            ),
        ] {
            registry::register::<PlanPhase>(
                app.world_mut(),
                KernelSystems::new(live, registry::has_live_jobs, vec![system]),
            );
        }
        crate::indirect::register(app);
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.insert_resource(activity);
            render::build_render_app(render_app, feedback, timing);
        }
    }
}

/// [`App`] extension to register kernels.
pub trait KernelAppExt {
    /// Registers kernel `K`: publishes the `prism_generated::<name>` module and the modules of the
    /// `GpuType`s used, loads and watches the shader, validates Rust↔shader per variant and adds
    /// the extraction/preparation systems to the render world.
    ///
    /// Call it after `DefaultPlugins` (it needs `Assets<Shader>`/`AssetServer`). Adds
    /// [`PrismComputePlugin`] if missing. Idempotent.
    fn add_kernel<K: Kernel>(&mut self) -> &mut Self;
}

impl KernelAppExt for App {
    fn add_kernel<K: Kernel>(&mut self) -> &mut Self {
        if self.world().contains_resource::<KernelShader<K>>() {
            return self;
        }
        if !self.is_plugin_added::<PrismComputePlugin>() {
            self.add_plugins(PrismComputePlugin);
        }
        self.register_required_components::<K, JobStatus>()
            .register_required_components::<K, JobPlan>()
            .register_required_components::<K, JobSeq>()
            .register_required_components::<K, JobSchedule>()
            .register_required_components::<K, GpuAccesses>()
            .register_required_components::<K, JobRuns>()
            .register_required_components::<K, PlanMemo>();

        crate::debug::install_kernel::<K>(self);
        let has_shaders = self.world().contains_resource::<Assets<Shader>>();
        if has_shaders {
            K::register_types(self);
            let (module, source) = K::generated_module();
            self.register_wesl_module(module, source);
        } else {
            warn!(
                "add_kernel::<{}>: no Assets<Shader> (add DefaultPlugins first); \
                 module `{}` was not registered",
                K::NAME,
                K::MODULE
            );
        }
        let handle = match K::shader() {
            ShaderRef::Handle(h) => Some(h),
            ShaderRef::Path(p) => self
                .world()
                .get_resource::<AssetServer>()
                .map(|s| s.load::<Shader>(p)),
            ShaderRef::Default => {
                error!("add_kernel::<{}>: the kernel has no shader", K::NAME);
                None
            }
        };
        if handle.is_none() {
            warn!(
                "add_kernel::<{}>: shader not loaded (no AssetServer?)",
                K::NAME
            );
        }
        self.insert_resource(KernelShader::<K> {
            handle,
            _m: PhantomData,
        })
        .insert_resource(KernelState::<K> {
            bindings: K::bindings(),
            variants: HashMap::default(),
            generation: 0,
            _m: PhantomData,
        });
        // The kernel's systems run through the phase registry (one system per phase, not per
        // kernel), only in frames with `K` jobs.
        let live = LiveJobs::observe::<K>(self);
        registry::register::<PlanPhase>(
            self.world_mut(),
            KernelSystems::new(
                live.clone(),
                registry::has_live_jobs,
                vec![
                    Box::new(IntoSystem::into_system(mark_changed::<K>)),
                    Box::new(IntoSystem::into_system(plan_jobs::<K>)),
                ],
            ),
        );
        if let Some(render_app) = self.get_sub_app_mut(RenderApp) {
            render::add_kernel_render::<K>(render_app, live);
        }
        self
    }
}

// ---------------------------------------------------------------------------
// State shared main ↔ render
// ---------------------------------------------------------------------------

#[derive(Default)]
pub(crate) struct FeedbackInner {
    /// Last state of each job as seen by the render world.
    pub statuses: HashMap<Entity, JobStatus>,
    /// Executed `RunOnce` jobs (to be removed in the main world).
    pub ran_once: HashSet<Entity>,
    /// `RunOnce` generations already executed (render world; prevents a 2nd run).
    pub ledger: HashSet<u64>,
    /// Requests (`RunManual`/`RunOnChange`) already executed, per entity.
    pub executed: HashMap<Entity, u64>,
}

/// Render world → main world channel (the same `Arc` in both worlds).
#[derive(Resource, Clone, Default)]
pub(crate) struct JobFeedback(pub Arc<Mutex<FeedbackInner>>);

impl JobFeedback {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, FeedbackInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Generation of the current `RunOnce` (incremented on each insert).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunOnceGen(pub u64);

fn on_run_once_insert(ev: On<Insert<RunOnce>>, mut commands: Commands, mut next: Local<u64>) {
    *next += 1;
    if let Ok(mut e) = commands.get_entity(ev.entity) {
        e.insert(RunOnceGen(*next));
    }
}

/// The job's plan, computed in the main world and read by extraction.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct JobPlan {
    /// Variant validated and `@workgroup_size` resolved.
    pub valid: bool,
    /// The current `JobStatus::Error` came from main-world validation.
    pub main_error: bool,
    pub variant_key: u64,
    pub shader_defs: Vec<ShaderDefVal>,
    pub constants: Vec<(String, f64)>,
    pub workgroup_size: [u32; 3],
}

#[derive(Resource)]
pub(crate) struct KernelShader<K> {
    pub handle: Option<Handle<Shader>>,
    _m: PhantomData<fn() -> K>,
}

#[derive(Resource)]
pub(crate) struct KernelState<K> {
    pub(crate) bindings: Vec<KernelBinding>,
    variants: HashMap<u64, VariantState>,
    /// Changes when the result of any variant changes (jobs with the same `PlanMemo::generation`
    /// and no changes to `K`/`Dispatch`/stage do not need to be replanned).
    generation: u64,
    _m: PhantomData<fn() -> K>,
}

struct VariantState {
    defs: Vec<ShaderDefVal>,
    checked_frame: u64,
    /// `ShaderWatch::generation` of the last check.
    watch_gen: Option<u64>,
    wgsl_hash: Option<u64>,
    missing_since: Option<u64>,
    reported: Option<String>,
    result: VariantResult,
}

enum VariantResult {
    Pending,
    Ok(Box<ValidatedVariant>),
    Err(String),
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Checks the variant (once per frame). Only queries the [`ShaderWatch`] if it changed since the
/// last check or if the variant is still pending (loading, import grace period). Returns whether
/// the result changed.
fn check_variant<K: Kernel>(
    v: &mut VariantState,
    shader: &Handle<Shader>,
    watch: &ShaderWatch,
    bindings: &[KernelBinding],
    errors: &mut Vec<ShaderDiagnostic>,
    frame: u64,
) -> bool {
    if v.checked_frame == frame {
        return false;
    }
    v.checked_frame = frame;
    let watch_gen = watch.generation();
    if v.watch_gen == Some(watch_gen) && !matches!(v.result, VariantResult::Pending) {
        return false;
    }
    v.watch_gen = Some(watch_gen);
    let before = std::mem::replace(&mut v.result, VariantResult::Pending);
    let rechecked = update_variant::<K>(v, shader, watch, bindings, errors, frame, before);
    match rechecked {
        // Same WGSL already validated: the previous result still holds.
        Err(before) => {
            v.result = before;
            false
        }
        Ok(before) => !v.result.same_as(&before),
    }
}

impl VariantResult {
    fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pending, Self::Pending) => true,
            (Self::Err(a), Self::Err(b)) => a == b,
            _ => false,
        }
    }
}

/// Updates `v.result`. `Err(before)` = the WGSL is the same one already validated (the caller
/// restores the previous result); `Ok(before)` = `v.result` was recomputed.
#[allow(clippy::too_many_arguments)]
fn update_variant<K: Kernel>(
    v: &mut VariantState,
    shader: &Handle<Shader>,
    watch: &ShaderWatch,
    bindings: &[KernelBinding],
    errors: &mut Vec<ShaderDiagnostic>,
    frame: u64,
    before: VariantResult,
) -> Result<VariantResult, VariantResult> {
    match watch.status(shader.id(), &v.defs) {
        None | Some(WatchStatus::Pending) => {
            // When it composes again, validate again (even if the WGSL is the same).
            v.wgsl_hash = None;
            v.result = VariantResult::Pending;
        }
        Some(WatchStatus::Err(d)) => {
            v.wgsl_hash = None;
            if d.code.as_deref() == Some(MISSING_IMPORT) {
                let since = *v.missing_since.get_or_insert(frame);
                // `ShaderWatch` emits the `ShaderError` after the same grace period.
                v.result = if frame - since >= u64::from(watch.missing_import_grace_frames) {
                    VariantResult::Err(d.message.clone())
                } else {
                    VariantResult::Pending
                };
            } else {
                v.missing_since = None;
                v.result = VariantResult::Err(d.message.clone());
            }
        }
        Some(WatchStatus::Ok(refl)) => {
            v.missing_since = None;
            let h = hash_str(&refl.wgsl);
            if v.wgsl_hash == Some(h) {
                return Err(before);
            }
            v.wgsl_hash = Some(h);
            let checked = validate_kernel(K::NAME, K::MODULE, K::entry_point(), bindings, refl)
                .and_then(|vv| {
                    // R5: per-stage limits (prism-aov.28, prism-aov.38).
                    check_stage_limits(K::NAME, bindings)?;
                    Ok(vv)
                });
            match checked {
                Ok(vv) => {
                    for w in &vv.warnings {
                        debug!("{w}");
                    }
                    v.reported = None;
                    v.result = VariantResult::Ok(Box::new(vv));
                }
                Err(d) => {
                    if v.reported.as_deref() != Some(d.message.as_str()) {
                        error!("{d}");
                        errors.push(d.clone());
                        v.reported = Some(d.message.clone());
                    }
                    v.result = VariantResult::Err(d.message);
                }
            }
        }
    }
    Ok(before)
}

type JobPlanQuery<'a, K> = (
    Ref<'a, K>,
    Ref<'a, Dispatch>,
    Option<&'a GpuStage>,
    &'a mut PlanMemo,
    &'a mut GpuAccesses,
    &'a mut JobPlan,
    &'a mut JobStatus,
);

/// Inputs of a typed job's last plan (besides `K` and `Dispatch`, seen by change detection):
/// with no changes, `plan_jobs` does not redo the plan (`variant_key`, resources, constants and
/// accesses cost allocations per job per frame).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PlanMemo {
    /// `KernelState::generation` of the plan (`None` = never planned).
    generation: Option<u64>,
    stage: Option<GpuStage>,
}

/// Validates (once per frame) the variant of `k` and computes the [`JobPlan`]: `Err(None)` =
/// pending, `Err(Some(msg))` = error. New diagnostics go to `errors`.
pub(crate) fn plan_variant<K: Kernel>(
    state: &mut KernelState<K>,
    handle: &Handle<Shader>,
    watch: &mut ShaderWatch,
    errors: &mut Vec<ShaderDiagnostic>,
    k: &K,
    frame: u64,
) -> Result<JobPlan, Option<String>> {
    let key = k.variant_key();
    let v = state.variants.entry(key).or_insert_with(|| {
        let defs = k.shader_defs();
        watch.watch(handle, defs.clone());
        VariantState {
            defs,
            checked_frame: 0,
            watch_gen: None,
            wgsl_hash: None,
            missing_since: None,
            reported: None,
            result: VariantResult::Pending,
        }
    });
    if check_variant::<K>(v, handle, watch, &state.bindings, errors, frame) {
        state.generation += 1;
    }
    match &v.result {
        VariantResult::Pending => Err(None),
        VariantResult::Err(msg) => Err(Some(msg.clone())),
        VariantResult::Ok(vv) => {
            // Only pass to the pipeline the constants the shader declares (wgpu rejects the
            // others; stripping removes unused overrides).
            let constants: Vec<(String, f64)> = k
                .constants()
                .into_iter()
                .filter(|(n, _)| vv.overrides.iter().any(|o| &o.name == n))
                .collect();
            match vv.entry.resolve_workgroup_size(&constants, &vv.overrides) {
                Ok(wg) => Ok(JobPlan {
                    valid: true,
                    main_error: false,
                    variant_key: key,
                    shader_defs: v.defs.clone(),
                    constants,
                    workgroup_size: wg,
                }),
                Err(m) => Err(Some(m)),
            }
        }
    }
}

/// Frame counter for variant validation (advances once per frame, even without typed jobs:
/// sequence and command steps also validate against it).
#[derive(Resource, Default)]
pub(crate) struct PlanFrame(pub u64);

/// Advances [`PlanFrame`] and runs `mark_changed::<K>` + `plan_jobs::<K>` of each kernel with jobs.
fn plan_kernels(world: &mut World) {
    world.resource_mut::<PlanFrame>().0 += 1;
    registry::run_phase::<PlanPhase>(world);
}

/// Validates each variant in use (once per frame) and computes each job's [`JobPlan`].
fn plan_jobs<K: Kernel>(
    shader: Res<KernelShader<K>>,
    mut state: ResMut<KernelState<K>>,
    frame: Res<PlanFrame>,
    mut watch: ResMut<ShaderWatch>,
    mut errors: MessageWriter<ShaderError>,
    mut jobs: Query<JobPlanQuery<K>>,
) {
    let Some(handle) = &shader.handle else { return };
    let state = &mut *state;
    let frame = frame.0;
    let has_view = state.bindings.iter().any(KernelBinding::is_view);
    let needs_prepass = state.bindings.iter().any(|b| {
        matches!(
            b.kind,
            KernelBindingKind::View(ViewResource::Depth | ViewResource::Normal)
        )
    });
    // One check per known variant per frame (cheap if `ShaderWatch` has not changed).
    let mut diags = Vec::new();
    let mut changed = false;
    for v in state.variants.values_mut() {
        changed |= check_variant::<K>(v, handle, &watch, &state.bindings, &mut diags, frame);
    }
    if changed {
        state.generation += 1;
    }
    for d in diags.drain(..) {
        errors.write(ShaderError(d));
    }
    for (k, dispatch, stage, mut memo, mut accesses, mut plan, mut status) in &mut jobs {
        let stage = stage.copied();
        if !k.is_changed()
            && !dispatch.is_changed()
            && memo.generation == Some(state.generation)
            && memo.stage == stage
            // Someone changed the `JobStatus` of a job with a main-world error (e.g. compute
            // came back after the fallback): reassert the error.
            && !(plan.main_error && !matches!(*status, JobStatus::Error(_)))
        {
            continue;
        }
        let k = &*k;
        let dispatch = &*dispatch;
        // Accesses for the graph.
        let mut acc = kernel_accesses(&state.bindings, &k.resources());
        if let Dispatch::Indirect { buffer, .. } = dispatch {
            acc.push((GpuResource::Buffer(buffer.id()), Access::Read));
        }
        accesses.set_if_neq(GpuAccesses {
            accesses: acc,
            scope: if has_view {
                Scope::PerView
            } else {
                Scope::Global
            },
            min_stage: needs_prepass.then_some(GpuStage::AfterPrepass),
            kind_name: K::NAME,
        });
        if has_view && stage.is_some_and(|s| !s.is_per_view()) {
            *memo = PlanMemo {
                generation: Some(state.generation),
                stage,
            };
            let msg = format!(
                "kernel `{}` uses #[view], but the job is in a global stage ({:?}); use a \
                 per-camera stage",
                K::NAME,
                stage.unwrap_or_default()
            );
            if !matches!(&*status, JobStatus::Error(m) if *m == msg) {
                error!("{msg}");
            }
            status.set_if_neq(JobStatus::Error(msg));
            plan.set_if_neq(JobPlan {
                main_error: true,
                ..default()
            });
            continue;
        }
        let new_plan = plan_variant::<K>(state, handle, &mut watch, &mut diags, k, frame);
        for d in diags.drain(..) {
            errors.write(ShaderError(d));
        }
        *memo = PlanMemo {
            generation: Some(state.generation),
            stage,
        };
        match new_plan {
            Ok(p) => {
                if plan.main_error {
                    status.set_if_neq(JobStatus::Pending);
                }
                plan.set_if_neq(p);
            }
            Err(None) => {
                if plan.main_error {
                    status.set_if_neq(JobStatus::Pending);
                }
                plan.set_if_neq(JobPlan::default());
            }
            Err(Some(msg)) => {
                status.set_if_neq(JobStatus::Error(msg));
                plan.set_if_neq(JobPlan {
                    main_error: true,
                    ..default()
                });
            }
        }
    }
}

/// Applies the render world's feedback: `JobStatus` and consumed `RunOnce` (→ `Paused`).
fn apply_feedback(
    feedback: Res<JobFeedback>,
    mut jobs: Query<(&mut JobStatus, &JobPlan)>,
    mut commands: Commands,
) {
    let (statuses, ran) = {
        let mut f = feedback.lock();
        (
            std::mem::take(&mut f.statuses),
            std::mem::take(&mut f.ran_once),
        )
    };
    for (e, s) in statuses {
        if let Ok((mut status, plan)) = jobs.get_mut(e)
            && plan.valid
        {
            status.set_if_neq(s);
        }
    }
    for e in ran {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.remove::<RunOnce>().insert(Paused);
        }
    }
}
