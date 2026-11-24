//! Render world: extração dos jobs, pipelines especializados por variante, bind groups em cache
//! e os executores por estágio (um sistema por [`GpuStage`], arestas fortes; fase-0 §3.2).
//!
//! Regras de recovery (fase-0 §3.4): o cache de pipelines/bind groups de cada kernel é um
//! recurso `init_gpu_resource` (recriado no `RenderStartup` depois de um recover) e os bind groups
//! são revalidados por frame contra os ids dos recursos de GPU atuais.

use std::marker::PhantomData;
use std::time::{Duration, Instant};

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{
    BindGroup, BindGroupEntry, BufferInitDescriptor, BufferUsages, IntoBinding,
};
use prism_bevy_compat::render::{
    BindGroupLayoutDescriptor, Buffer, CachedComputePipelineId, CachedPipelineState,
    ComputePassDescriptor, ComputePipelineDescriptor, Extract, GpuImage, GpuResourceAppExt,
    GpuShaderBuffer, PipelineCache, RenderAssets, RenderContext, RenderDevice, RenderQueue,
    ViewQuery,
};
use prism_bevy_compat::schedule::{
    Core2d, Core2dSystems, Core3d, Core3dSystems, ExtractSchedule, Render, RenderGraph,
    RenderGraphSystems, RenderSystems, camera_driver, tonemapping,
};
use prism_bevy_compat::shader::ShaderCacheError;
use prism_shader::ShaderDefVal;

use crate::job::{
    Dispatch, GpuStage, JobOrder, JobSeq, JobStatus, Paused, PipelinePolicy, RunOnce,
    workgroup_count,
};
use crate::kernel::{Kernel, KernelBinding, KernelResource, bind_group_layout};
use crate::plugin::{JobFeedback, JobPlan, KernelShader, RunOnceGen};

/// Conjuntos de sistemas do compute no render world (dentro de
/// `RenderSystems::PrepareBindGroups`, nesta ordem).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrismRenderSystems {
    /// Limpa a lista de dispatches do frame.
    Begin,
    /// Um sistema por kernel: pipelines, bind groups e dispatches.
    Prepare,
    /// Ordena os dispatches de cada estágio (ordem de submissão).
    Sort,
}

/// Tempo máximo de espera do [`PipelinePolicy::BlockOnFirstUse`].
const BLOCK_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) fn build_render_app(render_app: &mut SubApp, feedback: JobFeedback) {
    render_app
        .insert_resource(feedback)
        .init_resource::<PreparedJobs>()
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
            Render,
            (
                begin_frame.in_set(PrismRenderSystems::Begin),
                sort_jobs.in_set(PrismRenderSystems::Sort),
            ),
        )
        // Executores globais (RenderGraph).
        .add_systems(
            RenderGraph,
            (
                exec_global::<0>.before(camera_driver),
                exec_global::<5>
                    .after(camera_driver)
                    .in_set(RenderGraphSystems::Render),
            ),
        )
        // Executores por view (uma vez por câmera).
        .add_systems(
            Core3d,
            (
                exec_view::<1>.before(Core3dSystems::Prepass),
                exec_view::<2>
                    .after(Core3dSystems::Prepass)
                    .before(Core3dSystems::MainPass),
                exec_view::<3>
                    .after(Core3dSystems::MainPass)
                    .before(Core3dSystems::EarlyPostProcess),
                exec_view::<4>
                    .in_set(Core3dSystems::PostProcess)
                    .before(tonemapping),
            ),
        )
        .add_systems(
            Core2d,
            (
                exec_view::<1>.before(Core2dSystems::Prepass),
                exec_view::<2>
                    .after(Core2dSystems::Prepass)
                    .before(Core2dSystems::MainPass),
                exec_view::<3>
                    .after(Core2dSystems::MainPass)
                    .before(Core2dSystems::EarlyPostProcess),
                exec_view::<4>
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
    resources: Vec<KernelResource>,
    dispatch: Dispatch,
    stage: GpuStage,
    policy: PipelinePolicy,
    order: i32,
    seq: u64,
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
    &'a JobSeq,
    Option<&'a GpuStage>,
    Option<&'a PipelinePolicy>,
    Option<&'a JobOrder>,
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
    for (entity, k, dispatch, plan, seq, stage, policy, order, gen_, run_once) in &jobs {
        if !plan.valid {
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
            resources: k.resources(),
            dispatch: dispatch.clone(),
            stage: stage.copied().unwrap_or_default(),
            policy: policy.copied().unwrap_or_default(),
            order: order.map_or(0, |o| o.0),
            seq: seq.0,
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

/// Cache por kernel: layout, pipelines especializados (por variante + constantes) e bind groups
/// por job. Recriado no `RenderStartup` (recovery).
#[derive(Resource)]
pub(crate) struct KernelPipelines<K> {
    layout: BindGroupLayoutDescriptor,
    bindings: Vec<KernelBinding>,
    pipelines: HashMap<PipelineKey, CachedComputePipelineId>,
    bind_groups: HashMap<Entity, CachedBindGroup>,
    _m: PhantomData<fn() -> K>,
}

impl<K: Kernel> FromWorld for KernelPipelines<K> {
    fn from_world(_world: &mut World) -> Self {
        let bindings = K::bindings();
        Self {
            layout: bind_group_layout(K::NAME, &bindings),
            bindings,
            pipelines: HashMap::default(),
            bind_groups: HashMap::default(),
            _m: PhantomData,
        }
    }
}

pub(crate) struct PreparedDispatch {
    entity: Entity,
    order: i32,
    seq: u64,
    pipeline: CachedComputePipelineId,
    bind_group: BindGroup,
    workgroups: UVec3,
    run_once: Option<u64>,
}

/// Dispatches do frame, por estágio, na ordem de execução.
#[derive(Resource, Default)]
pub(crate) struct PreparedJobs {
    stages: [Vec<PreparedDispatch>; 6],
}

fn begin_frame(mut prepared: ResMut<PreparedJobs>) {
    for s in &mut prepared.stages {
        s.clear();
    }
}

fn sort_jobs(mut prepared: ResMut<PreparedJobs>) {
    for s in &mut prepared.stages {
        s.sort_by_key(|d| (d.order, d.seq));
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

#[allow(clippy::too_many_arguments)]
fn prepare_jobs<K: Kernel>(
    extracted: Option<Res<ExtractedJobs<K>>>,
    mut kp: ResMut<KernelPipelines<K>>,
    mut cache: ResMut<PipelineCache>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    images: Res<RenderAssets<GpuImage>>,
    mut prepared: ResMut<PreparedJobs>,
    feedback: Res<JobFeedback>,
) {
    let Some(ex) = extracted else { return };
    let Some(shader) = &ex.shader else { return };
    let kp = &mut *kp;
    let mut statuses = Vec::with_capacity(ex.jobs.len());
    let mut alive = HashSet::new();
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
                layout: vec![kp.layout.clone()],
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
        let ready = status.is_ready();
        statuses.push((job.entity, status));
        if !ready {
            continue;
        }
        let Some(threads) = resolve_threads(&job.dispatch, &buffers, &images) else {
            continue;
        };
        let workgroups = match &job.dispatch {
            Dispatch::Workgroups(w) => *w,
            _ => workgroup_count(threads, job.workgroup_size),
        };
        if workgroups.min_element() == 0 {
            continue;
        }
        let Some(bind_group) =
            prepare_bind_group(kp, job, &cache, &device, &queue, &buffers, &images)
        else {
            continue;
        };
        prepared.stages[job.stage.index()].push(PreparedDispatch {
            entity: job.entity,
            order: job.order,
            seq: job.seq,
            pipeline: id,
            bind_group,
            workgroups,
            run_once: job.run_once,
        });
    }
    kp.bind_groups.retain(|e, _| alive.contains(e));
    feedback.lock().statuses.extend(statuses);
}

/// Threads do dispatch (para `Workgroups`, o próprio valor).
fn resolve_threads(
    dispatch: &Dispatch,
    buffers: &RenderAssets<GpuShaderBuffer>,
    images: &RenderAssets<GpuImage>,
) -> Option<UVec3> {
    Some(match dispatch {
        Dispatch::Threads(t) | Dispatch::Workgroups(t) => *t,
        Dispatch::PerElement { buffer, elem_size } => {
            let b = buffers.get(buffer.id())?;
            let n = b.buffer.size() / (*elem_size).max(1);
            UVec3::new(u32::try_from(n).unwrap_or(u32::MAX), 1, 1)
        }
        Dispatch::PerPixel(img) => {
            let s = images.get(img.id())?.texture_descriptor.size;
            UVec3::new(s.width, s.height, s.depth_or_array_layers)
        }
    })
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

/// Executa os dispatches de um estágio num único compute pass, na ordem de submissão.
fn run_stage(
    stage: usize,
    ctx: &mut RenderContext,
    jobs: &PreparedJobs,
    cache: &PipelineCache,
    feedback: &JobFeedback,
) {
    let list = &jobs.stages[stage];
    if list.is_empty() {
        return;
    }
    let mut ran = Vec::new();
    {
        let mut pass = ctx
            .command_encoder()
            .begin_compute_pass(&ComputePassDescriptor {
                label: Some(STAGE_LABELS[stage]),
                ..default()
            });
        for d in list {
            // Um hot reload pode ter devolvido o pipeline para a fila: pula este frame.
            let Some(pipeline) = cache.get_compute_pipeline(d.pipeline) else {
                continue;
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &d.bind_group, &[]);
            pass.dispatch_workgroups(d.workgroups.x, d.workgroups.y, d.workgroups.z);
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

/// Executor de um estágio global (`FrameStart`/`FrameEnd`).
fn exec_global<const S: usize>(
    mut ctx: RenderContext,
    jobs: Res<PreparedJobs>,
    cache: Res<PipelineCache>,
    feedback: Res<JobFeedback>,
) {
    run_stage(S, &mut ctx, &jobs, &cache, &feedback);
}

/// Executor de um estágio por view (roda uma vez por câmera).
fn exec_view<const S: usize>(
    _view: ViewQuery<Entity>,
    mut ctx: RenderContext,
    jobs: Res<PreparedJobs>,
    cache: Res<PipelineCache>,
    feedback: Res<JobFeedback>,
) {
    run_stage(S, &mut ctx, &jobs, &cache, &feedback);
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
}
