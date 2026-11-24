//! Render world: extração dos jobs, pipelines especializados por variante, bind groups em cache
//! e os executores por estágio, que rodam os nós do grafo da GPU na ordem topológica
//! (fase-0 §3.2; proposta §8.5).
//!
//! - Cada estágio tem **um** executor (sistema exclusivo) registrado no schedule certo com arestas
//!   fortes (`RenderGraph` antes/depois do `camera_driver`; `Core3d`/`Core2d` entre os sets do
//!   Bevy). O executor percorre os nós do estágio na ordem do [`PrismGraph`](prism_graph::PrismGraph):
//!   cada lote de dispatches vira um compute pass (sistema one-shot com `RenderContext`) e cada
//!   sistema de render do usuário roda como one-shot entre eles. Os buffers `Deferred` dos
//!   one-shots são aplicados logo após cada execução, então a ordem dos command buffers é a ordem
//!   do grafo, independente do scheduler do Bevy.
//! - Debug groups/labels: o pass tem o nome do estágio e do lote (ou do nó), cada dispatch fica
//!   num `push_debug_group(nome do nó)` (RenderDoc/Xcode).
//!
//! Regras de recovery (fase-0 §3.4): o cache de pipelines/bind groups de cada kernel e o medidor
//! de timings são recursos `init_gpu_resource` (recriados no `RenderStartup` depois de um
//! recover) e os bind groups são revalidados por frame contra os ids dos recursos de GPU atuais.

use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{
    BindGroup, BindGroupEntry, BufferInitDescriptor, BufferUsages, IntoBinding,
};
use prism_bevy_compat::render::wgpu_extra::ComputePassTimestampWrites;
use prism_bevy_compat::render::{
    BindGroupLayoutDescriptor, Buffer, CachedComputePipelineId, CachedPipelineState,
    ComputePassDescriptor, ComputePipelineDescriptor, CurrentView, Extract, GpuImage,
    GpuResourceAppExt, GpuShaderBuffer, PipelineCache, RenderAssets, RenderContext, RenderDevice,
    RenderQueue, ViewPrepassTextures, ViewUniformOffset, ViewUniforms,
};
use prism_bevy_compat::schedule::{
    Core2d, Core2dSystems, Core3d, Core3dSystems, ExtractSchedule, Render, RenderGraph,
    RenderGraphSystems, RenderSystems, camera_driver, tonemapping,
};
use prism_bevy_compat::shader::ShaderCacheError;
use prism_shader::ShaderDefVal;

use crate::graph::{JobSchedule, RenderSystemSchedule};
use crate::job::{
    Dispatch, GpuStage, JobStatus, Paused, PipelinePolicy, RunOnce, fold_workgroups,
    workgroup_count,
};
use crate::kernel::{
    KERNEL_BIND_GROUP, Kernel, KernelBinding, KernelBindingKind, KernelResource, ViewResource,
    bind_group_layout, view_bind_group_layout,
};
use crate::plugin::{JobFeedback, JobPlan, KernelShader, RunOnceGen};
use crate::render_system::RenderSystemIds;
use crate::timing::{self, GpuTimer, TimingShared};

/// Conjuntos de sistemas do compute no render world (dentro de
/// `RenderSystems::PrepareBindGroups`, nesta ordem).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrismRenderSystems {
    /// Limpa a lista de nós do frame.
    Begin,
    /// Um sistema por kernel: pipelines, bind groups e dispatches; também os sistemas de render.
    Prepare,
    /// Ordena os nós de cada estágio pela posição no grafo.
    Sort,
}

/// Tempo máximo de espera do [`PipelinePolicy::BlockOnFirstUse`].
const BLOCK_TIMEOUT: Duration = Duration::from_secs(30);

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
        .init_gpu_resource::<GpuTimer>()
        .configure_sets(
            Render,
            (
                PrismRenderSystems::Begin,
                PrismRenderSystems::Prepare,
                PrismRenderSystems::Sort,
            )
                .chain()
                .in_set(RenderSystems::PrepareBindGroups),
        )
        .add_systems(
            ExtractSchedule,
            (extract_system_schedule, timing::extract_timing_settings),
        )
        .add_systems(
            Render,
            (
                (begin_frame, timing::begin_timing).in_set(PrismRenderSystems::Begin),
                prepare_render_systems.in_set(PrismRenderSystems::Prepare),
                sort_jobs.in_set(PrismRenderSystems::Sort),
                timing::map_timing.in_set(RenderSystems::Cleanup),
            ),
        )
        // Executores globais (RenderGraph).
        .add_systems(
            RenderGraph,
            (
                exec_stage::<0>.before(camera_driver),
                (exec_stage::<5>, timing::resolve_timing)
                    .chain()
                    .after(camera_driver)
                    .in_set(RenderGraphSystems::Render),
            ),
        )
        // Executores por view (uma vez por câmera).
        .add_systems(
            Core3d,
            (
                exec_stage::<1>.before(Core3dSystems::Prepass),
                exec_stage::<2>
                    .after(Core3dSystems::Prepass)
                    .before(Core3dSystems::MainPass),
                exec_stage::<3>
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::EarlyPostProcess),
                exec_stage::<4>
                    .in_set(Core3dSystems::PostProcess)
                    .before(tonemapping),
            ),
        )
        .add_systems(
            Core2d,
            (
                exec_stage::<1>.before(Core2dSystems::Prepass),
                exec_stage::<2>
                    .after(Core2dSystems::Prepass)
                    .before(Core2dSystems::MainPass),
                exec_stage::<3>
                    .after(Core2dSystems::MainPass)
                    .before(Core2dSystems::EarlyPostProcess),
                exec_stage::<4>
                    .in_set(Core2dSystems::PostProcess)
                    .before(tonemapping),
            ),
        );
}

pub(crate) fn add_kernel_render<K: Kernel>(render_app: &mut SubApp) {
    render_app
        .init_gpu_resource::<KernelPipelines<K>>()
        .add_systems(ExtractSchedule, extract_jobs::<K>)
        .add_systems(
            Render,
            prepare_jobs::<K>.in_set(PrismRenderSystems::Prepare),
        );
}

// ---------------------------------------------------------------------------
// Extração
// ---------------------------------------------------------------------------

struct ExtractedJob {
    entity: Entity,
    name: String,
    resources: Vec<KernelResource>,
    dispatch: Dispatch,
    stage: GpuStage,
    policy: PipelinePolicy,
    rank: u32,
    batch: u32,
    run_once: Option<u64>,
    variant_key: u64,
    shader_defs: Vec<ShaderDefVal>,
    constants: Vec<(String, f64)>,
    workgroup_size: [u32; 3],
}

#[derive(Resource)]
struct ExtractedJobs<K> {
    shader: Option<Handle<Shader>>,
    jobs: Vec<ExtractedJob>,
    _m: PhantomData<fn() -> K>,
}

type JobQuery<'a, K> = (
    Entity,
    &'a K,
    &'a Dispatch,
    &'a JobPlan,
    &'a JobSchedule,
    Option<&'a PipelinePolicy>,
    Option<&'a RunOnceGen>,
    Has<RunOnce>,
);

fn extract_jobs<K: Kernel>(
    mut commands: Commands,
    shader: Extract<Option<Res<KernelShader<K>>>>,
    jobs: Extract<Query<JobQuery<K>, Without<Paused>>>,
    feedback: Res<JobFeedback>,
) {
    let mut out = Vec::new();
    // O ledger guarda as gerações de `RunOnce` já executadas (u64 globais e únicos; cresce uma
    // entrada por execução, o que é desprezível).
    let fb = feedback.lock();
    for (entity, k, dispatch, plan, sched, policy, gen_, run_once) in &jobs {
        if !plan.valid || !sched.scheduled {
            continue;
        }
        let run_once = if run_once {
            // Sem geração ainda (observer não aplicado): espera o próximo frame.
            let Some(g) = gen_ else { continue };
            if fb.ledger.contains(&g.0) {
                continue;
            }
            Some(g.0)
        } else {
            None
        };
        out.push(ExtractedJob {
            entity,
            name: sched.name.clone(),
            resources: k.resources(),
            dispatch: dispatch.clone(),
            stage: sched.stage,
            policy: policy.copied().unwrap_or_default(),
            rank: sched.rank,
            batch: sched.batch,
            run_once,
            variant_key: plan.variant_key,
            shader_defs: plan.shader_defs.clone(),
            constants: plan.constants.clone(),
            workgroup_size: plan.workgroup_size,
        });
    }
    drop(fb);
    commands.insert_resource(ExtractedJobs::<K> {
        shader: shader.as_ref().and_then(|s| s.handle.clone()),
        jobs: out,
        _m: PhantomData,
    });
}

#[derive(Resource, Default)]
struct ExtractedSystemSchedule(Vec<Option<(GpuStage, u32, u32, String)>>);

fn extract_system_schedule(
    schedule: Extract<Option<Res<RenderSystemSchedule>>>,
    mut out: ResMut<ExtractedSystemSchedule>,
) {
    out.0 = schedule.as_ref().map(|s| s.0.clone()).unwrap_or_default();
}

// ---------------------------------------------------------------------------
// Preparação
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
}

#[derive(Clone, PartialEq)]
struct PipelineKey {
    variant: u64,
    constants: Vec<(String, u64)>,
}

impl Eq for PipelineKey {}

impl std::hash::Hash for PipelineKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.variant.hash(state);
        self.constants.hash(state);
    }
}

/// Cache por kernel: layouts, pipelines especializados (por variante + constantes), bind groups
/// por job e bind groups de view (`#[view]`) por câmera. Recriado no `RenderStartup` (recovery).
#[derive(Resource)]
pub(crate) struct KernelPipelines<K> {
    layout: BindGroupLayoutDescriptor,
    view_layout: Option<BindGroupLayoutDescriptor>,
    /// Bindings do `@group(0)` (alinhados com `Kernel::resources`).
    bindings: Vec<KernelBinding>,
    /// Bindings do `@group(1)` (`#[view]`).
    view_bindings: Vec<KernelBinding>,
    pipelines: HashMap<PipelineKey, CachedComputePipelineId>,
    bind_groups: HashMap<Entity, CachedBindGroup>,
    view_groups: HashMap<Entity, (Vec<ResourceKey>, BindGroup)>,
    _m: PhantomData<fn() -> K>,
}

impl<K: Kernel> FromWorld for KernelPipelines<K> {
    fn from_world(_world: &mut World) -> Self {
        let all = K::bindings();
        let (bindings, view_bindings): (Vec<_>, Vec<_>) = all
            .iter()
            .cloned()
            .partition(|b| b.group == KERNEL_BIND_GROUP);
        Self {
            layout: bind_group_layout(K::NAME, &all),
            view_layout: view_bind_group_layout(K::NAME, &all),
            bindings,
            view_bindings,
            pipelines: HashMap::default(),
            bind_groups: HashMap::default(),
            view_groups: HashMap::default(),
            _m: PhantomData,
        }
    }
}

/// Bind groups de view por câmera: `(câmera, bind group, offset dinâmico da view uniform)`.
type ViewGroups = Arc<Vec<(Entity, BindGroup, Option<u32>)>>;

/// Tamanho do dispatch resolvido.
pub(crate) enum DispatchSize {
    Direct(UVec3),
    Indirect(Buffer, u64),
}

pub(crate) struct PreparedDispatch {
    entity: Entity,
    pipeline: CachedComputePipelineId,
    bind_group: BindGroup,
    view_groups: Option<ViewGroups>,
    size: DispatchSize,
    run_once: Option<u64>,
}

/// Um nó executável preparado. Extensível (leva 2: comandos, sequências).
pub(crate) enum PreparedKind {
    Dispatch(PreparedDispatch),
    /// Índice no `RenderSystemIds`.
    System(usize),
}

pub(crate) struct PreparedNode {
    rank: u32,
    batch: u32,
    name: String,
    kind: PreparedKind,
}

/// Nós do frame, por estágio, na ordem do grafo.
#[derive(Resource, Default)]
pub(crate) struct PreparedJobs {
    stages: [Vec<PreparedNode>; 6],
}

/// Trecho do estágio executado de uma vez.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment {
    /// Dispatches `a..b` (um lote = um compute pass).
    Batch(usize, usize),
    /// Sistema de render do usuário (índice do nó, índice do sistema).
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
}

fn begin_frame(mut prepared: ResMut<PreparedJobs>) {
    for s in &mut prepared.stages {
        s.clear();
    }
}

fn sort_jobs(mut prepared: ResMut<PreparedJobs>) {
    for s in &mut prepared.stages {
        s.sort_by_key(|d| d.rank);
    }
}

fn prepare_render_systems(
    schedule: Res<ExtractedSystemSchedule>,
    ids: Res<RenderSystemIds>,
    mut prepared: ResMut<PreparedJobs>,
) {
    for (i, s) in schedule.0.iter().enumerate() {
        let Some((stage, rank, batch, name)) = s else {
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

/// `PipelinePolicy::BlockOnFirstUse`: processa a fila do `PipelineCache` até o pipeline sair de
/// `Queued`/`Creating` (ou até [`BLOCK_TIMEOUT`]).
fn block_on_pipeline(cache: &mut PipelineCache, id: CachedComputePipelineId) {
    let start = Instant::now();
    loop {
        match cache.get_compute_pipeline_state(id) {
            CachedPipelineState::Ok(_) | CachedPipelineState::Err(_) => return,
            _ => {}
        }
        if start.elapsed() > BLOCK_TIMEOUT {
            warn!("BlockOnFirstUse: pipeline {id:?} não ficou pronto em {BLOCK_TIMEOUT:?}");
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
    mut prepared: ResMut<PreparedJobs>,
    feedback: Res<JobFeedback>,
    mut warned: Local<HashSet<String>>,
) {
    let Some(ex) = extracted else { return };
    let Some(shader) = &ex.shader else { return };
    let kp = &mut *kp;
    let mut statuses = Vec::with_capacity(ex.jobs.len());
    let mut alive = HashSet::new();
    let max_wg = device.limits().max_compute_workgroups_per_dimension;
    let view_groups: Option<ViewGroups> = kp.view_layout.is_some().then(|| {
        Arc::new(prepare_view_groups(
            kp,
            &cache,
            &device,
            &views,
            &view_uniforms,
            &mut warned,
        ))
    });
    let mut layouts = vec![kp.layout.clone()];
    if let Some(v) = &kp.view_layout {
        layouts.push(v.clone());
    }
    for job in &ex.jobs {
        alive.insert(job.entity);
        let key = PipelineKey {
            variant: job.variant_key,
            constants: job
                .constants
                .iter()
                .map(|(n, v)| (n.clone(), v.to_bits()))
                .collect(),
        };
        let id = *kp.pipelines.entry(key).or_insert_with(|| {
            cache.queue_compute_pipeline(ComputePipelineDescriptor {
                label: Some(format!("prism_kernel_{}", K::NAME).into()),
                layout: layouts.clone(),
                shader: shader.clone(),
                shader_defs: job.shader_defs.clone(),
                entry_point: Some(K::entry_point().into()),
                constants: job
                    .constants
                    .iter()
                    .map(|(n, v)| (n.clone().into(), *v))
                    .collect(),
                zero_initialize_workgroup_memory: true,
                ..default()
            })
        });
        if job.policy == PipelinePolicy::BlockOnFirstUse {
            block_on_pipeline(&mut cache, id);
        }
        let status = pipeline_status(cache.get_compute_pipeline_state(id));
        if !status.is_ready() {
            statuses.push((job.entity, status));
            continue;
        }
        let size = match resolve_size(job, &buffers, &images, max_wg) {
            Ok(Some(s)) => s,
            Ok(None) => {
                statuses.push((job.entity, status));
                continue;
            }
            Err(msg) => {
                if warned.insert(format!("{}:{msg}", job.name)) {
                    error!("job `{}`: {msg}", job.name);
                }
                statuses.push((job.entity, JobStatus::Error(msg)));
                continue;
            }
        };
        statuses.push((job.entity, status));
        let Some(bind_group) =
            prepare_bind_group(kp, job, &cache, &device, &queue, &buffers, &images)
        else {
            continue;
        };
        prepared.stages[job.stage.index()].push(PreparedNode {
            rank: job.rank,
            batch: job.batch,
            name: job.name.clone(),
            kind: PreparedKind::Dispatch(PreparedDispatch {
                entity: job.entity,
                pipeline: id,
                bind_group,
                view_groups: view_groups.clone(),
                size,
                run_once: job.run_once,
            }),
        });
    }
    kp.bind_groups.retain(|e, _| alive.contains(e));
    feedback.lock().statuses.extend(statuses);
}

/// Tamanho do dispatch: `Ok(None)` = recurso ainda não está na GPU (tenta no próximo frame).
fn resolve_size(
    job: &ExtractedJob,
    buffers: &RenderAssets<GpuShaderBuffer>,
    images: &RenderAssets<GpuImage>,
    max_wg: u32,
) -> Result<Option<DispatchSize>, String> {
    let threads = match &job.dispatch {
        Dispatch::Indirect { buffer, offset } => {
            let Some(b) = buffers.get(buffer.id()) else {
                return Ok(None);
            };
            if !b.buffer.usage().contains(BufferUsages::INDIRECT) {
                return Err(
                    "o buffer de Dispatch::indirect não tem BufferUsages::INDIRECT (crie com \
                     IndirectAssetsExt::indirect_buffer/indirect_counter)"
                        .into(),
                );
            }
            if offset % 4 != 0 || offset + 12 > b.buffer.size() {
                return Err(format!(
                    "Dispatch::indirect: offset {offset} inválido (múltiplo de 4 e cabendo 12 \
                     bytes num buffer de {} bytes)",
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
    // `Dispatch::Workgroups` é passado como está (o usuário pediu contagens exatas; acima do
    // limite, o wgpu acusa o erro de validação). Os dispatches por threads são dobrados.
    if let Dispatch::Workgroups(w) = &job.dispatch {
        return Ok((w.min_element() > 0).then_some(DispatchSize::Direct(*w)));
    }
    let wg = workgroup_count(threads, job.workgroup_size);
    if wg.min_element() == 0 {
        return Ok(None);
    }
    fold_workgroups(wg, max_wg).map(|w| Some(DispatchSize::Direct(w)))
}

/// Bind groups do `@group(1)` (`#[view]`) para cada câmera com os recursos pedidos.
fn prepare_view_groups<K>(
    kp: &mut KernelPipelines<K>,
    cache: &PipelineCache,
    device: &RenderDevice,
    views: &Query<ViewQueryItem>,
    view_uniforms: &ViewUniforms,
    warned: &mut HashSet<String>,
) -> Vec<(Entity, BindGroup, Option<u32>)> {
    let Some(layout_desc) = kp.view_layout.clone() else {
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
        for b in &kp.view_bindings {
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
                                "kernel com #[view(depth/normal)]: a câmera {entity} usa MSAA; o \
                                 job não roda nela (use Msaa::Off)"
                            );
                        }
                        continue 'views;
                    }
                    key.push(ResourceKey::View(view.id()));
                    view.into_binding()
                }
            };
            entries.push(BindGroupEntry {
                binding: b.binding,
                resource,
            });
        }
        alive.insert(entity);
        if let Some((k, bg)) = kp.view_groups.get(&entity)
            && *k == key
        {
            out.push((entity, bg.clone(), dyn_offset));
            continue;
        }
        let layout = cache.get_bind_group_layout(&layout_desc);
        let bg = device.create_bind_group(Some("prism_kernel_view_bind_group"), &layout, &entries);
        drop(entries);
        kp.view_groups.insert(entity, (key, bg.clone()));
        out.push((entity, bg, dyn_offset));
    }
    kp.view_groups.retain(|e, _| alive.contains(e));
    out
}

/// Bind group do job: reaproveitado enquanto os recursos de GPU forem os mesmos (ids do wgpu);
/// uniforms são reescritos só quando os bytes mudam.
#[allow(clippy::too_many_arguments)]
fn prepare_bind_group<K>(
    kp: &mut KernelPipelines<K>,
    job: &ExtractedJob,
    cache: &PipelineCache,
    device: &RenderDevice,
    queue: &RenderQueue,
    buffers: &RenderAssets<GpuShaderBuffer>,
    images: &RenderAssets<GpuImage>,
) -> Option<BindGroup> {
    if job.resources.len() != kp.bindings.len() {
        error!(
            "kernel: {} recursos para {} bindings (bug no derive)",
            job.resources.len(),
            kp.bindings.len()
        );
        return None;
    }
    let mut key = Vec::with_capacity(job.resources.len());
    let mut uniform_idx = 0usize;
    for r in &job.resources {
        key.push(match r {
            KernelResource::Buffer(id) => ResourceKey::Buffer(buffers.get(*id)?.buffer.id()),
            KernelResource::Image(id) => ResourceKey::View(images.get(*id)?.texture_view.id()),
            KernelResource::Sampler(id) => ResourceKey::Sampler(images.get(*id)?.sampler.id()),
            KernelResource::Uniform(_) => {
                uniform_idx += 1;
                ResourceKey::Uniform(uniform_idx - 1)
            }
        });
    }
    let uniform_bytes: Vec<&Vec<u8>> = job
        .resources
        .iter()
        .filter_map(|r| match r {
            KernelResource::Uniform(b) => Some(b),
            _ => None,
        })
        .collect();

    if let Some(cached) = kp.bind_groups.get_mut(&job.entity)
        && cached.key == key
    {
        for ((buf, old), new) in cached.uniforms.iter_mut().zip(&uniform_bytes) {
            if old != *new {
                queue.write_buffer(buf, 0, new);
                old.clone_from(new);
            }
        }
        return Some(cached.bind_group.clone());
    }

    let uniforms: Vec<(Buffer, Vec<u8>)> = uniform_bytes
        .iter()
        .map(|b| {
            let buf = device.create_buffer_with_data(&BufferInitDescriptor {
                label: Some("prism_kernel_uniform"),
                contents: b,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            });
            (buf, (*b).clone())
        })
        .collect();
    let mut entries = Vec::with_capacity(job.resources.len());
    let mut u = 0usize;
    for (b, r) in kp.bindings.iter().zip(&job.resources) {
        let resource = match r {
            KernelResource::Buffer(id) => buffers.get(*id)?.buffer.as_entire_binding(),
            KernelResource::Image(id) => (&images.get(*id)?.texture_view).into_binding(),
            KernelResource::Sampler(id) => (&images.get(*id)?.sampler).into_binding(),
            KernelResource::Uniform(_) => {
                u += 1;
                uniforms[u - 1].0.as_entire_binding()
            }
        };
        entries.push(BindGroupEntry {
            binding: b.binding,
            resource,
        });
    }
    let layout = cache.get_bind_group_layout(&kp.layout);
    let bind_group = device.create_bind_group(Some(K_LABEL), &layout, &entries);
    drop(entries);
    kp.bind_groups.insert(
        job.entity,
        CachedBindGroup {
            key,
            bind_group: bind_group.clone(),
            uniforms,
        },
    );
    Some(bind_group)
}

const K_LABEL: &str = "prism_kernel_bind_group";

// ---------------------------------------------------------------------------
// Executores
// ---------------------------------------------------------------------------

const STAGE_LABELS: [&str; 6] = [
    "prism_frame_start",
    "prism_before_prepass",
    "prism_after_prepass",
    "prism_after_main_pass",
    "prism_post_process",
    "prism_frame_end",
];

/// Executor de um estágio (exclusivo): percorre os segmentos na ordem do grafo. Nos estágios
/// por view, roda uma vez por câmera (`CurrentView`).
fn exec_stage<const S: usize>(world: &mut World) {
    let segments = match world.get_resource::<PreparedJobs>() {
        Some(p) if !p.stages[S].is_empty() => p.segments(S),
        _ => return,
    };
    let view = if GpuStage::ALL[S].is_per_view() {
        world.get_resource::<CurrentView>().map(|v| v.0)
    } else {
        None
    };
    for seg in segments {
        match seg {
            Segment::Batch(a, b) => {
                if let Err(e) = world.run_system_cached_with(record_batch, (S, a, b, view)) {
                    warn!("prism: executor do estágio {}: {e}", STAGE_LABELS[S]);
                }
            }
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
                // `Skipped` (ex.: `ViewQuery` que não casa com a câmera) não é erro.
                if let Err(e) = world.run_system(id) {
                    debug!("prism: sistema de render pulado: {e}");
                }
                if timed {
                    let _ = world.run_system_cached_with(stamp, (S, node, false));
                }
            }
        }
    }
}

/// Timestamp no encoder antes/depois de um sistema de render do usuário.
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

type BatchInput = (usize, usize, usize, Option<Entity>);

/// Grava os dispatches `a..b` do estágio num compute pass (ou um pass por dispatch, com os
/// timings ligados).
fn record_batch(
    In((stage, a, b, view)): In<BatchInput>,
    mut ctx: RenderContext,
    jobs: Res<PreparedJobs>,
    cache: Res<PipelineCache>,
    feedback: Res<JobFeedback>,
    mut timer: Option<ResMut<GpuTimer>>,
) {
    let nodes = &jobs.stages[stage][a..b];
    let mut runnable = Vec::with_capacity(nodes.len());
    for node in nodes {
        let PreparedKind::Dispatch(d) = &node.kind else {
            continue;
        };
        // Um hot reload pode ter devolvido o pipeline para a fila: pula este frame.
        let Some(pipeline) = cache.get_compute_pipeline(d.pipeline) else {
            continue;
        };
        let vg = match &d.view_groups {
            None => None,
            Some(groups) => {
                let Some(v) = view else { continue };
                match groups.iter().find(|(e, ..)| *e == v) {
                    Some((_, bg, off)) => Some((bg, *off)),
                    None => continue,
                }
            }
        };
        runnable.push((node, d, pipeline, vg));
    }
    if runnable.is_empty() {
        return;
    }
    let per_node = timer.as_ref().is_some_and(|t| t.active());
    let groups: Vec<&[_]> = if per_node {
        runnable.chunks(1).collect()
    } else {
        vec![&runnable[..]]
    };
    let mut ran = Vec::new();
    for group in groups {
        let label = if group.len() == 1 {
            format!("{}/{}", STAGE_LABELS[stage], group[0].0.name)
        } else {
            format!("{}/lote{}", STAGE_LABELS[stage], group[0].0.batch)
        };
        let span = match timer.as_deref_mut() {
            Some(t) if per_node => t
                .span(&group[0].0.name, GpuStage::ALL[stage])
                .map(|(qs, i)| (qs.clone(), i)),
            _ => None,
        };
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
            pass.push_debug_group(&node.name);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &d.bind_group, &[]);
            if let Some((bg, off)) = vg {
                match off {
                    Some(o) => pass.set_bind_group(1, *bg, &[*o]),
                    None => pass.set_bind_group(1, *bg, &[]),
                }
            }
            match &d.size {
                DispatchSize::Direct(w) => pass.dispatch_workgroups(w.x, w.y, w.z),
                DispatchSize::Indirect(buf, off) => pass.dispatch_workgroups_indirect(buf, *off),
            }
            pass.pop_debug_group();
            if let Some(g) = d.run_once {
                ran.push((d.entity, g));
            }
        }
    }
    if !ran.is_empty() {
        let mut fb = feedback.lock();
        for (e, g) in ran {
            fb.ledger.insert(g);
            fb.ran_once.insert(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::AssetId;

    #[test]
    fn labels_match_stages() {
        assert_eq!(STAGE_LABELS.len(), GpuStage::ALL.len());
        assert_eq!(GpuStage::PostProcess.index(), 4);
    }

    #[test]
    fn asset_id_key() {
        // `KernelResource` é hashable (usado nas chaves de cache).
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
}
