//! Main world: [`PrismComputePlugin`], [`KernelAppExt::add_kernel`], validação Rust↔shader por
//! variante, plano de cada job e aplicação do retorno do render world (`JobStatus`, `RunOnce`).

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

/// Conjuntos de sistemas do compute no main world.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrismComputeSystems {
    /// `PreUpdate`: aplica o retorno do render world (`JobStatus`, `RunOnce` consumido).
    ApplyFeedback,
    /// `PostUpdate` (depois do `check_watched_shaders`): valida variantes e planeja os jobs.
    Plan,
    /// `PostUpdate`, depois do [`Self::Plan`]: planeja os nós "apagados" (`ComputeJob`,
    /// `ComputeSequence`) e os comandos gravados por `GpuCommands` neste frame.
    PlanDynamic,
    /// `PostUpdate`, depois do [`Self::PlanDynamic`]: decide quantas vezes cada job roda neste
    /// frame (`RunEvery`, `RunOnChange`, `RunManual`, disparos).
    Runs,
    /// `PostUpdate`, depois do [`Self::Runs`]: monta o `PrismGraph` do frame (estágio, ordem e
    /// lote de cada nó).
    Graph,
}

/// Plugin do compute do Prism: executores por estágio (tabela da phase-0 §3.2) com arestas
/// fortes, ordem de submissão dentro do estágio e sincronização do [`JobStatus`].
///
/// Adiciona o `PrismShaderPlugin` e o `PrismGpuPlugin` se ainda não estiverem presentes (o
/// `bevy_prism::PrismPlugins` já adiciona os três). Adicione depois dos `DefaultPlugins` e
/// registre os kernels com [`KernelAppExt::add_kernel`].
pub struct PrismComputePlugin;

impl Plugin for PrismComputePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<PrismShaderPlugin>() {
            app.add_plugins(PrismShaderPlugin);
        }
        if !app.is_plugin_added::<PrismGpuPlugin>() {
            app.add_plugins(PrismGpuPlugin);
        }
        // Fase 4 §4: `bevy_prism::debug` importável pelos kernels; inspetor de thread.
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
                    // prism-3xc.9: sem trabalho, os conjuntos-base não rodam.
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
                    // Fora dos conjuntos (que só rodam com trabalho): solta as cópias de shader
                    // dos `ComputeJob` também depois que o último job sumiu (prism-3xc.12).
                    crate::dynamic::sweep_kernel_shader_copies
                        .after(PrismComputeSystems::PlanDynamic),
                    // Um sistema para todos os kernels tipados (`mark_changed`/`plan_jobs` de cada
                    // um, só dos que têm jobs); ver `registry`.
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
                "PrismComputePlugin: sem AssetServer (adicione os DefaultPlugins antes); \
                 ComputeJob/KernelAssets indisponíveis"
            );
        }
        // `mark_changed` dos jobs apagados pelo registro da fase (só com jobs vivos).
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

/// Extensão do [`App`] para registrar kernels.
pub trait KernelAppExt {
    /// Registra o kernel `K`: publica o módulo `prism_generated::<nome>` e os módulos dos
    /// `GpuType` usados, carrega e observa o shader, valida Rust↔shader por variante e adiciona
    /// os sistemas de extração/preparação no render world.
    ///
    /// Chame depois dos `DefaultPlugins` (precisa de `Assets<Shader>`/`AssetServer`). Adiciona o
    /// [`PrismComputePlugin`] se faltar. Idempotente.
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
                "add_kernel::<{}>: sem Assets<Shader> (adicione os DefaultPlugins antes); \
                 o módulo `{}` não foi registrado",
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
                error!("add_kernel::<{}>: o kernel não tem shader", K::NAME);
                None
            }
        };
        if handle.is_none() {
            warn!(
                "add_kernel::<{}>: shader não carregado (sem AssetServer?)",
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
        // Os sistemas do kernel rodam pelo registro da fase (um sistema por fase, não por
        // kernel), só nos frames em que há jobs `K`.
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
// Estado partilhado main ↔ render
// ---------------------------------------------------------------------------

#[derive(Default)]
pub(crate) struct FeedbackInner {
    /// Último estado de cada job visto pelo render world.
    pub statuses: HashMap<Entity, JobStatus>,
    /// Jobs `RunOnce` executados (a remover no main world).
    pub ran_once: HashSet<Entity>,
    /// Gerações de `RunOnce` já executadas (render world; impede a 2ª execução).
    pub ledger: HashSet<u64>,
    /// Pedidos (`RunManual`/`RunOnChange`) já executados, por entidade.
    pub executed: HashMap<Entity, u64>,
}

/// Canal render world → main world (o mesmo `Arc` nos dois mundos).
#[derive(Resource, Clone, Default)]
pub(crate) struct JobFeedback(pub Arc<Mutex<FeedbackInner>>);

impl JobFeedback {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, FeedbackInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Geração do `RunOnce` atual (incrementada a cada inserção).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunOnceGen(pub u64);

fn on_run_once_insert(ev: On<Insert<RunOnce>>, mut commands: Commands, mut next: Local<u64>) {
    *next += 1;
    if let Ok(mut e) = commands.get_entity(ev.entity) {
        e.insert(RunOnceGen(*next));
    }
}

/// Plano do job calculado no main world e lido pela extração.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub(crate) struct JobPlan {
    /// Variante validada e `@workgroup_size` resolvido.
    pub valid: bool,
    /// O `JobStatus::Error` atual veio da validação no main world.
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
    /// Muda quando o resultado de alguma variante muda (os jobs com o mesmo `PlanMemo::generation`
    /// e sem mudanças no `K`/`Dispatch`/estágio não precisam ser replanejados).
    generation: u64,
    _m: PhantomData<fn() -> K>,
}

struct VariantState {
    defs: Vec<ShaderDefVal>,
    checked_frame: u64,
    /// `ShaderWatch::generation` da última verificação.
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

/// Verifica a variante (uma vez por frame). Só consulta o [`ShaderWatch`] se ele mudou desde a
/// última verificação ou se a variante ainda está pendente (carga, carência de import). Devolve
/// se o resultado mudou.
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
        // Mesma WGSL já validada: o resultado anterior continua valendo.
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

/// Atualiza `v.result`. `Err(before)` = a WGSL é a mesma já validada (o chamador restaura o
/// resultado anterior); `Ok(before)` = `v.result` foi recalculado.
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
            // Quando voltar a compor, valida de novo (mesmo que a WGSL seja igual).
            v.wgsl_hash = None;
            v.result = VariantResult::Pending;
        }
        Some(WatchStatus::Err(d)) => {
            v.wgsl_hash = None;
            if d.code.as_deref() == Some(MISSING_IMPORT) {
                let since = *v.missing_since.get_or_insert(frame);
                // O `ShaderWatch` emite o `ShaderError` depois do mesmo período de carência.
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
                    // R5: limites por estágio (prism-aov.28, prism-aov.38).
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

/// Entradas do último plano de um job tipado (além do `K` e do `Dispatch`, vistos pela detecção
/// de mudanças): sem mudanças, o `plan_jobs` não refaz o plano (`variant_key`, recursos,
/// constantes e acessos custavam alocações por job por frame).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct PlanMemo {
    /// `KernelState::generation` do plano (`None` = nunca planejado).
    generation: Option<u64>,
    stage: Option<GpuStage>,
}

/// Valida (uma vez por frame) a variante de `k` e calcula o [`JobPlan`]: `Err(None)` = pendente,
/// `Err(Some(msg))` = erro. Os diagnósticos novos vão para `errors`.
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
            // Só passa ao pipeline as constantes que o shader declara (o wgpu rejeita as
            // outras; o strip remove overrides não usados).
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

/// Contador de frames da validação das variantes (avança uma vez por frame, mesmo sem jobs
/// tipados: os passos de sequências e comandos também validam por ele).
#[derive(Resource, Default)]
pub(crate) struct PlanFrame(pub u64);

/// Avança o [`PlanFrame`] e roda `mark_changed::<K>` + `plan_jobs::<K>` de cada kernel com jobs.
fn plan_kernels(world: &mut World) {
    world.resource_mut::<PlanFrame>().0 += 1;
    registry::run_phase::<PlanPhase>(world);
}

/// Valida cada variante usada (uma vez por frame) e calcula o [`JobPlan`] de cada job.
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
    // Uma verificação por variante conhecida por frame (barata se o `ShaderWatch` não mudou).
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
            // Alguém trocou o `JobStatus` de um job com erro do main world (ex.: o compute
            // voltou depois do fallback): reafirma o erro.
            && !(plan.main_error && !matches!(*status, JobStatus::Error(_)))
        {
            continue;
        }
        let k = &*k;
        let dispatch = &*dispatch;
        // Acessos para o grafo.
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
                "o kernel `{}` usa #[view], mas o job está num estágio global ({:?}); use um \
                 estágio por câmera",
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

/// Aplica o retorno do render world: `JobStatus` e `RunOnce` consumidos (→ `Paused`).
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
