//! Passos "apagados": um dispatch de qualquer kernel (tipado `K: Kernel` ou dinâmico
//! [`ComputeJob`]) guardado sem o tipo, usado por [`ComputeSequence`](crate::ComputeSequence),
//! [`GpuCommands`](crate::GpuCommands) e pelos `ComputeJob` spawnados como entidade.
//!
//! - **Main world**: cada passo valida a própria variante (a mesma validação dos jobs tipados, ou
//!   a resolução por nome do `ComputeJob`) e devolve um modelo do que vai para o render world.
//! - **Render world**: cada passo leva a função que o prepara com o núcleo de pipelines do seu
//!   kernel; o sistema exclusivo [`prepare_erased`] chama-a e acrescenta os dispatches na posição
//!   do nó no grafo.

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use bevy::ecs::world::Mut;
use bevy::prelude::*;
use prism_bevy_compat::render::{Extract, PipelineCache};
use prism_graph::{Access, GpuAccesses, GpuResource, GpuStage, Scope};
use prism_shader::{ShaderError, ShaderWatch};

use crate::double::SwapState;
use crate::dynamic::ComputeJob;
use crate::graph::JobSchedule;
use crate::job::{Dispatch, JobStatus, Paused, PipelinePolicy, RunOnce};
use crate::kernel::{Kernel, KernelBinding, kernel_accesses};
use crate::plugin::{
    JobFeedback, JobPlan, KernelShader, KernelState, PlanFrame, RunOnceGen, plan_variant,
};
use crate::render::{
    ExtractedStep, PrepCtx, PrepWarnings, PreparedJobs, PrismRenderFrame, prepare_typed_step,
    push_erased, worst_status,
};
use crate::runs::{ExtractedRuns, JobRuns, extract_runs};
use crate::sequence::ComputeSequence;

/// Resultado do plano de um passo no main world.
pub(crate) enum StepPlan {
    /// Shader carregando.
    Pending,
    /// Erro (já reportado como `ShaderError`/log).
    Error(String),
    /// Erro ainda não reportado (ex.: kernel não registrado): o contêiner loga uma vez.
    Unreported(String),
    /// Pronto: o modelo do passo (sem dispatch/política/trocas) e os acessos.
    Ready(Box<ReadyStep>),
}

pub(crate) struct ReadyStep {
    pub accesses: Vec<(GpuResource, Access)>,
    pub has_view: bool,
    /// Lê o depth/normal do prepass (`#[view(depth|normal)]`): estágio mínimo `AfterPrepass`.
    pub needs_prepass: bool,
    pub template: ExtractedStep,
}

/// Um kernel sem o tipo.
pub(crate) trait StepKernel: Send + Sync + 'static {
    /// Nome do tipo de kernel (`K::NAME`, ou o nome do `ComputeJob`).
    fn kind_name(&self) -> Cow<'static, str>;
    /// Cópia.
    fn clone_box(&self) -> Box<dyn StepKernel>;
    /// Valida e planeja no main world (sistema exclusivo).
    fn plan(&self, world: &mut World) -> StepPlan;
}

/// Um dispatch de qualquer kernel, sem o tipo: o que [`GpuCommands::dispatch`] e
/// [`ComputeSequence::step`] aceitam (via [`IntoComputeStep`]).
///
/// [`GpuCommands::dispatch`]: crate::GpuCommands::dispatch
pub struct ComputeStep(pub(crate) Box<dyn StepKernel>);

impl Clone for ComputeStep {
    fn clone(&self) -> Self {
        Self(self.0.clone_box())
    }
}

impl std::fmt::Debug for ComputeStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("ComputeStep")
            .field(&self.0.kind_name())
            .finish()
    }
}

impl ComputeStep {
    /// Nome do tipo de kernel.
    pub fn kind_name(&self) -> Cow<'static, str> {
        self.0.kind_name()
    }
}

/// Converte um kernel (qualquer `#[derive(Kernel)]` ou um [`ComputeJob`]) num [`ComputeStep`].
pub trait IntoComputeStep {
    /// A conversão.
    fn into_compute_step(self) -> ComputeStep;
}

impl<K: Kernel> IntoComputeStep for K {
    fn into_compute_step(self) -> ComputeStep {
        ComputeStep(Box::new(self))
    }
}

impl IntoComputeStep for ComputeStep {
    fn into_compute_step(self) -> ComputeStep {
        self
    }
}

impl IntoComputeStep for ComputeJob {
    fn into_compute_step(self) -> ComputeStep {
        ComputeStep(Box::new(self))
    }
}

impl<K: Kernel> StepKernel for K {
    fn kind_name(&self) -> Cow<'static, str> {
        Cow::Borrowed(K::NAME)
    }

    fn clone_box(&self) -> Box<dyn StepKernel> {
        Box::new(self.clone())
    }

    fn plan(&self, world: &mut World) -> StepPlan {
        let Some(handle) = world
            .get_resource::<KernelShader<K>>()
            .and_then(|s| s.handle.clone())
        else {
            return StepPlan::Unreported(format!(
                "o kernel `{}` não foi registrado: chame app.add_kernel::<..>() (necessário \
                 também para GpuCommands e ComputeSequence)",
                K::NAME
            ));
        };
        let (Some(frame), true, true) = (
            world.get_resource::<PlanFrame>().map(|f| f.0),
            world.contains_resource::<KernelState<K>>(),
            world.contains_resource::<ShaderWatch>(),
        ) else {
            return StepPlan::Pending;
        };
        let mut errors = Vec::new();
        let r = world.resource_scope(|world, mut state: Mut<KernelState<K>>| {
            world.resource_scope(|_, mut watch: Mut<ShaderWatch>| {
                let has_view = state.bindings.iter().any(KernelBinding::is_view);
                let needs_prepass = state.bindings.iter().any(|b| {
                    matches!(
                        b.kind,
                        crate::kernel::KernelBindingKind::View(
                            crate::kernel::ViewResource::Depth
                                | crate::kernel::ViewResource::Normal
                        )
                    )
                });
                let plan =
                    plan_variant::<K>(&mut state, &handle, &mut watch, &mut errors, self, frame);
                let accesses = kernel_accesses(&state.bindings, &self.resources());
                (plan, accesses, has_view, needs_prepass)
            })
        });
        for d in errors {
            world.write_message(ShaderError(d));
        }
        let (plan, accesses, has_view, needs_prepass) = r;
        match plan {
            Err(None) => StepPlan::Pending,
            Err(Some(m)) => StepPlan::Error(m),
            Ok(p) => StepPlan::Ready(Box::new(ReadyStep {
                accesses,
                has_view,
                needs_prepass,
                template: ExtractedStep {
                    name: K::NAME.to_string(),
                    cache_key: 0,
                    shader: handle,
                    entry: Cow::Borrowed(K::entry_point()),
                    resources: self.resources(),
                    dispatch: Dispatch::threads(0),
                    policy: PipelinePolicy::default(),
                    variant_key: p.variant_key,
                    shader_defs: p.shader_defs,
                    constants: p.constants,
                    workgroup_size: p.workgroup_size,
                    auto_swap: true,
                    swaps_before: Vec::new(),
                    swaps_after: Vec::new(),
                    layout: None,
                    debug: false,
                    prepare: prepare_typed_step::<K>,
                },
            })),
        }
    }
}

/// Um passo planejado, completo para a extração.
pub(crate) struct PlannedStep {
    pub step: ExtractedStep,
    pub accesses: Vec<(GpuResource, Access)>,
    /// Tem bindings por view (`@group(1)`); só um `ComputeJob` spawnado como entidade aceita.
    pub has_view: bool,
    /// Lê o depth/normal do prepass.
    pub needs_prepass: bool,
}

/// Erro do plano de um passo: `None` = pendente; `Some((mensagem, nova))`, onde `nova` diz se a
/// mensagem ainda não foi reportada (os erros de shader/validação já saem como `ShaderError`).
pub(crate) type StepError = Option<(String, bool)>;

/// Opções de um passo dentro do contêiner (sequência, comando, entidade).
pub(crate) struct StepOptions<'a> {
    pub name: String,
    pub dispatch: &'a Dispatch,
    pub policy: PipelinePolicy,
    pub cache_key: u64,
    pub auto_swap: bool,
    pub swaps_before: Vec<SwapState>,
    pub swaps_after: Vec<SwapState>,
    /// Aceita bindings por view (`@group(1)`): só num `ComputeJob` spawnado como entidade
    /// (prism-aov.44), que roda por view como um job tipado `#[view]`.
    pub allow_view: bool,
}

/// Planeja um passo e completa o modelo com as opções do contêiner.
pub(crate) fn plan_step(
    world: &mut World,
    kernel: &ComputeStep,
    opts: StepOptions<'_>,
) -> Result<PlannedStep, StepError> {
    match kernel.0.plan(world) {
        StepPlan::Pending => Err(None),
        // Já reportado pelo kernel (`ShaderError`/log).
        StepPlan::Error(m) => Err(Some((m, false))),
        StepPlan::Unreported(m) => Err(Some((m, true))),
        StepPlan::Ready(r) => {
            if r.has_view && !opts.allow_view {
                return Err(Some((
                    format!(
                        "o kernel `{}` usa #[view]; kernels com bindings por câmera não são \
                     suportados em ComputeSequence/GpuCommands (spawne-o como job)",
                        kernel.kind_name()
                    ),
                    true,
                )));
            }
            let ReadyStep {
                mut accesses,
                template,
                has_view,
                needs_prepass,
            } = *r;
            if let Dispatch::Indirect { buffer, .. } = opts.dispatch {
                accesses.push((GpuResource::Buffer(buffer.id()), Access::Read));
            }
            Ok(PlannedStep {
                accesses,
                has_view,
                needs_prepass,
                step: ExtractedStep {
                    name: opts.name,
                    cache_key: opts.cache_key,
                    dispatch: opts.dispatch.clone(),
                    policy: opts.policy,
                    auto_swap: opts.auto_swap,
                    swaps_before: opts.swaps_before,
                    swaps_after: opts.swaps_after,
                    ..template
                },
            })
        }
    }
}

/// Junta acessos (união por recurso).
pub(crate) fn merge_accesses(
    into: &mut Vec<(GpuResource, Access)>,
    from: &[(GpuResource, Access)],
) {
    for &(r, a) in from {
        match into.iter_mut().find(|(x, _)| *x == r) {
            Some((_, acc)) => *acc = acc.union(a),
            None => into.push((r, a)),
        }
    }
}

pub(crate) fn hash_key(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

// ---------------------------------------------------------------------------
// Entidades: ComputeJob e ComputeSequence
// ---------------------------------------------------------------------------

/// Passos planejados de uma entidade `ComputeJob`/`ComputeSequence` (componente interno).
#[derive(Component, Default)]
pub(crate) struct ErasedPlan {
    pub steps: Vec<ExtractedStep>,
}

/// Itens de um contêiner apagado: passos e trocas.
pub(crate) enum ErasedItem {
    Step {
        kernel: ComputeStep,
        dispatch: Option<Dispatch>,
        label: Option<String>,
    },
    Swap(SwapState),
}

/// Passos planejados de um contêiner, a união dos acessos e se algum passo é por view
/// (`(tem view, lê o prepass)`; só num `ComputeJob` entidade).
pub(crate) type PlannedItems = (Vec<ExtractedStep>, Vec<(GpuResource, Access)>, (bool, bool));

/// Trabalho de plano de uma entidade: (entidade, nome, itens, política, auto-swap, tipo).
type EntityWork = (
    Entity,
    String,
    Vec<ErasedItem>,
    PipelinePolicy,
    bool,
    &'static str,
);

/// Planeja uma lista de itens (passos e trocas), devolvendo os passos completos e os acessos.
pub(crate) fn plan_items(
    world: &mut World,
    owner: &str,
    items: &[ErasedItem],
    policy: PipelinePolicy,
    auto_swap: bool,
    key_base: u64,
    allow_view: bool,
) -> Result<PlannedItems, StepError> {
    let mut steps: Vec<ExtractedStep> = Vec::new();
    let mut accesses = Vec::new();
    let mut view = (false, false);
    let mut pending_before: Vec<SwapState> = Vec::new();
    let mut pending = false;
    let mut first_error = None;
    let single = items
        .iter()
        .filter(|i| matches!(i, ErasedItem::Step { .. }))
        .count()
        == 1;
    for (i, item) in items.iter().enumerate() {
        match item {
            ErasedItem::Swap(s) => match steps.last_mut() {
                Some(last) => last.swaps_after.push(s.clone()),
                None => pending_before.push(s.clone()),
            },
            ErasedItem::Step {
                kernel,
                dispatch,
                label,
            } => {
                let Some(dispatch) = dispatch else {
                    first_error.get_or_insert((
                        format!(
                            "`{owner}`: o passo `{}` não tem Dispatch",
                            kernel.kind_name()
                        ),
                        true,
                    ));
                    continue;
                };
                let kind = label
                    .clone()
                    .unwrap_or_else(|| kernel.kind_name().into_owned());
                let name = if single && label.is_none() {
                    owner.to_string()
                } else {
                    format!("{owner}/{kind}")
                };
                let opts = StepOptions {
                    name,
                    dispatch,
                    policy,
                    cache_key: hash_key((key_base, i)),
                    auto_swap,
                    swaps_before: std::mem::take(&mut pending_before),
                    swaps_after: Vec::new(),
                    allow_view,
                };
                match plan_step(world, kernel, opts) {
                    Ok(p) => {
                        view.0 |= p.has_view;
                        view.1 |= p.needs_prepass;
                        merge_accesses(&mut accesses, &p.accesses);
                        steps.push(p.step);
                    }
                    Err(None) => pending = true,
                    Err(Some(m)) => {
                        first_error.get_or_insert(m);
                    }
                }
            }
        }
    }
    if let Some(m) = first_error {
        return Err(Some(m));
    }
    if pending {
        return Err(None);
    }
    if steps.is_empty() {
        return Err(Some((format!("`{owner}`: nenhum passo de compute"), true)));
    }
    Ok((steps, accesses, view))
}

/// Aplica o resultado de um plano ao `JobPlan`/`JobStatus` (mesma lógica dos jobs tipados).
pub(crate) fn apply_plan_result(
    plan: &mut JobPlan,
    status: &mut JobStatus,
    result: Result<(), Option<String>>,
) {
    match result {
        Ok(()) => {
            if plan.main_error {
                *status = JobStatus::Pending;
            }
            let p = JobPlan {
                valid: true,
                ..default()
            };
            if *plan != p {
                *plan = p;
            }
        }
        Err(None) => {
            if plan.main_error {
                *status = JobStatus::Pending;
            }
            if *plan != JobPlan::default() {
                *plan = JobPlan::default();
            }
        }
        Err(Some(msg)) => {
            if !matches!(status, JobStatus::Error(m) if *m == msg) {
                *status = JobStatus::Error(msg);
            }
            *plan = JobPlan {
                main_error: true,
                ..default()
            };
        }
    }
}

type ErasedEntityQuery<'a> = (
    Entity,
    Option<&'a ComputeJob>,
    Option<&'a ComputeSequence>,
    Option<&'a Dispatch>,
    Option<&'a PipelinePolicy>,
);

/// Main world (exclusivo): planeja os `ComputeJob` e `ComputeSequence` spawnados.
type ErasedEntityState =
    QueryState<ErasedEntityQuery<'static>, Or<(With<ComputeJob>, With<ComputeSequence>)>>;

pub(crate) fn plan_erased_entities(world: &mut World, q: &mut ErasedEntityState) {
    // `QueryState` em cache (criar um por frame custava mais que o resto do sistema sem jobs).
    if q.iter(world).next().is_none() {
        return;
    }
    let work: Vec<EntityWork> = q
        .iter(world)
        .map(|(e, job, seq, dispatch, policy)| {
            let policy = policy.copied().unwrap_or_default();
            if let Some(seq) = seq {
                (
                    e,
                    seq.name().to_string(),
                    seq.items(),
                    policy,
                    false,
                    "compute_sequence",
                )
            } else {
                let job = job.expect("filtro");
                (
                    e,
                    job.display_name(),
                    vec![ErasedItem::Step {
                        kernel: job.clone().into_compute_step(),
                        dispatch: dispatch.cloned(),
                        label: None,
                    }],
                    policy,
                    true,
                    "compute_job",
                )
            }
        })
        .collect();
    let mut reported: Vec<String> = Vec::new();
    for (e, name, items, policy, auto_swap, kind) in work {
        let allow_view = kind == "compute_job";
        let r = plan_items(
            world,
            &name,
            &items,
            policy,
            auto_swap,
            e.to_bits(),
            allow_view,
        );
        let Ok(mut ent) = world.get_entity_mut(e) else {
            continue;
        };
        let (mut result, mut steps, mut accesses, (has_view, needs_prepass)) = match r {
            Ok((s, a, v)) => (Ok(()), s, a, v),
            Err(m) => (Err(m), Vec::new(), Vec::new(), (false, false)),
        };
        // Um `ComputeJob` com bindings por view (prism-aov.44) roda por view, como um job tipado
        // `#[view]`: só nos estágios por câmera.
        if has_view && let Some(stage) = ent.get::<GpuStage>().filter(|s| !s.is_per_view()) {
            result = Err(Some((
                format!(
                    "o ComputeJob `{name}` tem bindings por view (@group(1)), mas o job está num \
                     estágio global ({stage:?}); use um estágio por câmera"
                ),
                true,
            )));
            steps.clear();
            accesses.clear();
        }
        if let Err(Some((m, true))) = &result {
            let already = ent
                .get::<JobStatus>()
                .is_some_and(|s| matches!(s, JobStatus::Error(x) if x == m));
            if !already {
                reported.push(m.clone());
            }
        }
        {
            let mut acc = ent
                .get_mut::<GpuAccesses>()
                .expect("componente obrigatório");
            let new = GpuAccesses {
                accesses,
                scope: if has_view {
                    Scope::PerView
                } else {
                    Scope::Global
                },
                min_stage: needs_prepass.then_some(GpuStage::AfterPrepass),
                kind_name: kind,
            };
            if *acc != new {
                *acc = new;
            }
        }
        ent.get_mut::<ErasedPlan>()
            .expect("componente obrigatório")
            .steps = steps;
        let mut plan = ent.get::<JobPlan>().cloned().unwrap_or_default();
        let mut status = ent.get::<JobStatus>().cloned().unwrap_or_default();
        let (p0, s0) = (plan.clone(), status.clone());
        apply_plan_result(
            &mut plan,
            &mut status,
            result.map_err(|e| e.map(|(m, _)| m)),
        );
        if plan != p0 {
            ent.insert(plan);
        }
        if status != s0 {
            ent.insert(status);
        }
    }
    for m in reported {
        error!("{m}");
    }
}

/// Marca `JobRuns::changed` quando o componente `C` do job muda (para `RunOnChange`).
pub(crate) fn mark_changed<C: Component>(mut q: Query<&mut JobRuns, Changed<C>>) {
    for mut r in &mut q {
        r.changed = true;
    }
}

// ---------------------------------------------------------------------------
// Render world
// ---------------------------------------------------------------------------

/// Um nó apagado extraído (entidade ou comando).
pub(crate) struct ErasedNode {
    pub owner: Option<Entity>,
    /// `RunInShadowViews` num `ComputeJob` com bindings por view (prism-aov.44).
    pub shadow_views: bool,
    pub stage: GpuStage,
    pub rank: u32,
    pub batch: u32,
    pub steps: Vec<ExtractedStep>,
    pub runs: ExtractedRuns,
}

/// Nós apagados do frame.
#[derive(Resource, Default)]
pub(crate) struct ExtractedErased {
    pub nodes: Vec<ErasedNode>,
}

type ErasedExtractQuery<'a> = (
    Entity,
    &'a ErasedPlan,
    &'a JobPlan,
    &'a JobSchedule,
    &'a JobRuns,
    Option<&'a RunOnceGen>,
    Has<RunOnce>,
    Has<crate::views::RunInShadowViews>,
);

pub(crate) fn extract_erased(
    jobs: Extract<Query<ErasedExtractQuery, Without<Paused>>>,
    commands: Extract<Option<Res<crate::commands::PlannedCommands>>>,
    debug: Extract<Option<Res<prism_debug::DebugSelection>>>,
    feedback: Res<JobFeedback>,
    mut out: ResMut<ExtractedErased>,
) {
    out.nodes.clear();
    let fb = feedback.lock();
    let debug_job = crate::render::debug_job(debug.as_deref());
    for (e, ep, plan, sched, runs, gen_, once, shadow_views) in &jobs {
        if !plan.valid || !sched.scheduled || ep.steps.is_empty() {
            continue;
        }
        let Some(runs) = extract_runs(e, runs, once, gen_, &fb) else {
            continue;
        };
        out.nodes.push(ErasedNode {
            owner: Some(e),
            shadow_views,
            stage: sched.stage,
            rank: sched.rank,
            batch: sched.batch,
            steps: if debug_job == Some(e) {
                // Inspetor de thread: este job roda com o `@group(3)` de debug.
                ep.steps
                    .iter()
                    .map(|s| ExtractedStep {
                        debug: true,
                        ..s.clone()
                    })
                    .collect()
            } else {
                ep.steps.clone()
            },
            runs,
        });
    }
    if let Some(cmds) = commands.as_ref() {
        for c in &cmds.cmds {
            let Some((stage, rank, batch)) = c.schedule else {
                continue;
            };
            out.nodes.push(ErasedNode {
                owner: None,
                shadow_views: false,
                stage,
                rank,
                batch,
                steps: vec![c.step.clone()],
                runs: ExtractedRuns::PerFrame(1),
            });
        }
    }
}

/// Render world (exclusivo): prepara os nós apagados.
/// Prepara os nós apagados e depois os jobs tipados (`prepare_jobs::<K>` de cada kernel com
/// jobs extraídos, pelo registro): um sistema exclusivo só para os dois.
pub(crate) fn prepare_erased(world: &mut World) {
    prepare_erased_nodes(world);
    crate::registry::run_phase::<crate::registry::PreparePhase>(world);
}

fn prepare_erased_nodes(world: &mut World) {
    let nodes = std::mem::take(&mut world.resource_mut::<ExtractedErased>().nodes);
    if nodes.is_empty() {
        return;
    }
    let Some(mut cache) = world.remove_resource::<PipelineCache>() else {
        return;
    };
    let frame = world.resource::<PrismRenderFrame>().0;
    let feedback = world.resource::<JobFeedback>().clone();
    let mut warned = std::mem::take(&mut world.resource_mut::<PrepWarnings>().0);
    let mut statuses = Vec::new();
    let mut ready = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let count = node.runs.count(&feedback.lock());
        let mut status = JobStatus::Ready;
        let mut steps = Vec::with_capacity(node.steps.len());
        let mut ctx = PrepCtx {
            cache: &mut cache,
            frame,
            warned: &mut warned,
        };
        for step in &node.steps {
            let (s, d) = (step.prepare)(world, step, &mut ctx);
            status = worst_status(status, s);
            if let Some(mut d) = d {
                d.shadow_views = node.shadow_views;
                steps.push(d);
            }
        }
        let complete = steps.len() == node.steps.len();
        if let Some(e) = node.owner {
            statuses.push((e, status));
        }
        if complete && count > 0 {
            ready.push((i, steps, count));
        }
    }
    world.insert_resource(cache);
    world.resource_mut::<PrepWarnings>().0 = warned;
    let mut prepared = world.resource_mut::<PreparedJobs>();
    for (i, steps, count) in ready {
        push_erased(&mut prepared, &nodes[i], &steps, count);
    }
    feedback.lock().statuses.extend(statuses);
}
