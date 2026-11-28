//! Executor de pós-processamento do Prism (`docs/phase-5-design.md` §3.3, prism-0cz.4).
//!
//! O `FullscreenMaterial` do Bevy 0.20.1 tem layout fixo (tela + sampler + o componente; achado
//! C3) e não lê o prepass. Este módulo tem um executor próprio, no padrão do motion blur do Bevy
//! (C4): sistemas nos schedules de câmera (`Core3d`/`Core2d`), um por estágio ([`PostStage`]),
//! que percorrem os efeitos da câmera em ordem e desenham um triângulo de tela cheia cada, com o
//! ping-pong do `ViewTarget` (`post_process_write`).
//!
//! - **`@group(0)`** (do Prism, montada por frame): imagem de origem, sampler linear, `View`
//!   (uniform dinâmico), `Globals` e as texturas do prepass pedidas em [`PostReads`] (depth como
//!   `texture_depth_2d`, normal/motion como `texture_2d` não filtrável). WESL: `bevy_prism::post`
//!   ([`POST_WESL`]).
//! - **`@group(1)`**: o material ([`PostEffect::Bindings`], um `AsBindGroup` gerado pelo derive do
//!   `prism_material`), recriado só quando o componente muda (ou a cada frame com texturas).
//! - **Pipeline:** um `SpecializedRenderPipelines` por tipo; chave = (formato do alvo, a chave do
//!   efeito com as variantes). Label `prism_post_<nome>` ([`post_label`]).
//! - **Peso e ordem:** [`PostEffect::weight`] × [`PostWeight`] (da câmera); peso 0 = o efeito nem
//!   desenha. Entre efeitos do mesmo estágio na mesma câmera: [`PostEffect::order`], empate pelo
//!   nome.
//! - **Câmera sem o prepass pedido, ou com MSAA e `reads(..)`** (decisão P4 da Fase 5): o efeito é
//!   pulado, com **um** aviso por câmera, tipo e motivo; o frame segue normal.
//!
//! Só esta crate fala com os internals do render do Bevy (`tests/boundary.rs`); o derive e o
//! registro ficam no `prism_material::post`.

use std::hash::Hash;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::asset::Handle;
use bevy::camera::Camera;
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::schedule::{Core2d, Core2dSystems, Core3d, Core3dSystems};
use bevy::core_pipeline::tonemapping::tonemapping;
use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::system::StaticSystemParam;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::post_process::bloom::bloom;
use bevy::prelude::*;
use bevy::render::globals::{GlobalsBuffer, GlobalsUniform};
use bevy::render::material_bind_groups::FallbackBuffer;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::binding_types::{
    sampler, texture_2d, texture_depth_2d, uniform_buffer,
};
use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroup, BindGroupEntry, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, CachedRenderPipelineId, ColorTargetState, ColorWrites, FilterMode,
    FragmentState, IntoBinding, Operations, PipelineCache, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderStages, SpecializedRenderPipeline, SpecializedRenderPipelines, TextureFormat,
    TextureSampleType, VertexState,
};
use bevy::render::renderer::{RenderContext, RenderDevice, ViewQuery};
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::sync_world::{MainEntity, RenderEntity};
use bevy::render::view::{
    ExtractedView, Msaa, ViewTarget, ViewUniform, ViewUniformOffset, ViewUniforms,
};
use bevy::render::{
    Extract, ExtractSchedule, GpuResourceAppExt, Render, RenderApp, RenderStartup, RenderSystems,
};
use bevy::shader::{Shader, ShaderDefVal};

/// Caminho WESL do módulo de entrada do pós (`PostInput` e os bindings do `@group(0)`).
pub const POST_MODULE: &str = "bevy_prism::post";

/// Fonte WESL de `bevy_prism::post` (importa `bevy_render`; só a compat pode).
pub const POST_WESL: &str = include_str!("wesl/post.wesl");

/// Template do fragment gerado por efeito (`prism_gen/<nome>_post.wesl`). Marcadores:
/// `{{MATERIAL_NAME}}`, `{{USER_MODULE}}` (o módulo com `fn post(in: PostInput) -> vec4<f32>`) e
/// `{{GEN_MODULE}}` (`prism_generated::<nome>`, que exporta `params.post_weight: f32`).
pub const POST_TEMPLATE: &str = include_str!("wesl/templates/post.wesl.in");

/// `@group` do material de um efeito (o `constants::MATERIAL_BIND_GROUP` dos pipelines de pós).
pub const POST_MATERIAL_GROUP: u32 = 1;

/// Label do pipeline do efeito `name` (atribuição de erros e contador de pipelines).
pub fn post_label(name: &str) -> String {
    format!("prism_post_{name}")
}

/// Onde o efeito roda no schedule da câmera (achado C5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PostStage {
    /// `EarlyPostProcess` (antes do bloom, do motion blur e da pilha de efeitos do Bevy).
    Early,
    /// `PostProcess`, depois do bloom e antes do `tonemapping` (a cor ainda é a da cena, linear
    /// em HDR). Padrão.
    #[default]
    BeforeTonemap,
    /// Depois do `tonemapping` e antes do `upscaling` (a cor já está no espaço de saída).
    AfterTonemap,
}

impl PostStage {
    /// Os três estágios.
    pub const ALL: [Self; 3] = [Self::Early, Self::BeforeTonemap, Self::AfterTonemap];
}

/// Em que schedules de câmera o efeito roda.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PostCore {
    /// `Core3d` (câmeras 3D). Padrão.
    #[default]
    D3,
    /// `Core2d` (câmeras 2D).
    D2,
    /// Os dois.
    Both,
}

impl PostCore {
    fn runs_in(self, core: CoreKind) -> bool {
        matches!(
            (self, core),
            (Self::Both, _) | (Self::D3, CoreKind::D3) | (Self::D2, CoreKind::D2)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoreKind {
    D3,
    D2,
}

/// O que o efeito lê do prepass (`reads(depth, normal, motion)` no derive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PostReads {
    /// Depth (`DepthPrepass`).
    pub depth: bool,
    /// Normais (`NormalPrepass`).
    pub normal: bool,
    /// Motion vectors (`MotionVectorPrepass`).
    pub motion: bool,
}

impl PostReads {
    /// Nada.
    pub const NONE: Self = Self {
        depth: false,
        normal: false,
        motion: false,
    };

    /// Lê alguma textura do prepass?
    pub fn any(self) -> bool {
        self.depth || self.normal || self.motion
    }

    /// Os defs do pipeline: `PRISM_POST` e `PRISM_POST_DEPTH`/`_NORMAL`/`_MOTION`.
    pub fn shader_defs(self) -> Vec<ShaderDefVal> {
        let mut defs = vec![
            ShaderDefVal::Bool("PRISM_POST".into(), true),
            ShaderDefVal::UInt("MATERIAL_BIND_GROUP".into(), POST_MATERIAL_GROUP),
        ];
        for (on, name) in [
            (self.depth, "PRISM_POST_DEPTH"),
            (self.normal, "PRISM_POST_NORMAL"),
            (self.motion, "PRISM_POST_MOTION"),
        ] {
            if on {
                defs.push(ShaderDefVal::Bool(name.into(), true));
            }
        }
        defs
    }

    /// `reads(..)` como texto (`depth, normal`).
    pub fn describe(self) -> String {
        let mut v = Vec::new();
        if self.depth {
            v.push("depth");
        }
        if self.normal {
            v.push("normal");
        }
        if self.motion {
            v.push("motion");
        }
        v.join(", ")
    }
}

/// Configuração de um tipo de efeito (do derive).
#[derive(Clone, Debug)]
pub struct PostDescriptor {
    /// Nome (`prism_generated::<nome>`, label `prism_post_<nome>`).
    pub name: &'static str,
    /// Estágio.
    pub stage: PostStage,
    /// Schedules de câmera.
    pub core: PostCore,
    /// Texturas do prepass lidas.
    pub reads: PostReads,
    /// O fragment gerado (`prism_gen/<nome>_post.wesl`).
    pub fragment: Handle<Shader>,
}

/// Um efeito de pós-processamento: o lado de baixo nível do `PostProcessMaterial` (implementado
/// pelo `#[derive(PostProcessMaterial)]` do `prism_material`; um teste pode implementar à mão).
pub trait PostEffect: Component + Clone {
    /// O struct `AsBindGroup` do `@group(1)` (uniform `params` com `post_weight`, texturas...).
    type Bindings: AsBindGroup + Send + Sync + 'static;
    /// A parte do efeito na chave do pipeline (bits `HAS_*`, variantes).
    type Key: Clone + Eq + Hash + Send + Sync + 'static;
    /// Configuração do tipo.
    fn descriptor() -> PostDescriptor;
    /// A chave do pipeline desta instância.
    fn key(&self) -> Self::Key;
    /// Defs do fragment para `key` (variantes, `HAS_*`); os de `reads` e `PRISM_POST` o executor
    /// põe.
    fn shader_defs(key: &Self::Key) -> Vec<ShaderDefVal>;
    /// O `@group(1)` desta instância com o peso final `weight` (o template devolve
    /// `mix(in.color, post(in), weight)`).
    fn as_bindings(&self, weight: f32) -> Self::Bindings;
    /// Peso próprio (o campo `#[weight]` do derive; padrão 1). Multiplica o [`PostWeight`] da
    /// câmera.
    fn weight(&self) -> f32 {
        1.0
    }
    /// Ordem entre os efeitos do mesmo estágio na mesma câmera (o campo `#[order]` ou
    /// `#[post(order = N)]`; padrão 0). Empate: o nome.
    fn order(&self) -> i32 {
        0
    }
    /// O `@group(1)` tem texturas (o executor o recria a cada frame: a imagem pode ter mudado).
    fn has_textures() -> bool {
        false
    }
}

/// Peso de todos os efeitos Prism de uma câmera (padrão 1; multiplica o
/// [`PostEffect::weight`] de cada um). 0 = nenhum efeito Prism desenha.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct PostWeight(pub f32);

impl Default for PostWeight {
    fn default() -> Self {
        Self(1.0)
    }
}

/// Contador dos pipelines `prism_post_*` no `PipelineCache` (atualizado pelo render world a cada
/// frame): o roteiro do `post_effects` exige `+0` ao mudar só parâmetros.
#[derive(Resource, Clone, Default, Debug)]
pub struct PostPipelineCount(Arc<AtomicUsize>);

impl PostPipelineCount {
    /// Pipelines `prism_post_*` no cache no último frame de render.
    pub fn get(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

// ---------------------------------------------------------------------------
// Plugin comum (um por app) e por tipo
// ---------------------------------------------------------------------------

/// O executor (um por app): os sistemas por estágio no `Core3d`/`Core2d`, o sampler e o
/// contador de pipelines. [`PostEffectPlugin`] o adiciona.
pub struct PrismPostPlugin;

impl Plugin for PrismPostPlugin {
    fn build(&self, app: &mut App) {
        let count = PostPipelineCount::default();
        app.insert_resource(count.clone());
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .insert_resource(count)
            .init_resource::<PostStacks>()
            .init_resource::<PostWarnings>()
            .add_systems(RenderStartup, init_post_common)
            .add_systems(
                Render,
                (
                    clear_post_stacks.in_set(RenderSystems::PrepareResources),
                    count_post_pipelines.in_set(RenderSystems::Cleanup),
                ),
            )
            .add_systems(
                Core3d,
                (
                    post_executor::<0, 0>.in_set(Core3dSystems::EarlyPostProcess),
                    post_executor::<0, 1>
                        .in_set(Core3dSystems::PostProcess)
                        .after(bloom)
                        .before(tonemapping),
                    post_executor::<0, 2>
                        .in_set(Core3dSystems::PostProcess)
                        .after(tonemapping),
                ),
            )
            .add_systems(
                Core2d,
                (
                    post_executor::<1, 0>.in_set(Core2dSystems::EarlyPostProcess),
                    post_executor::<1, 1>
                        .in_set(Core2dSystems::PostProcess)
                        .after(bloom)
                        .before(tonemapping),
                    post_executor::<1, 2>
                        .in_set(Core2dSystems::PostProcess)
                        .after(tonemapping),
                ),
            );
    }
}

/// Registra o efeito `T` no render: extração da câmera, pipeline, bind group do material e a
/// entrada na pilha da câmera. Os shaders (módulo gerado, template) são do `prism_material`.
pub struct PostEffectPlugin<T: PostEffect>(PhantomData<T>);

impl<T: PostEffect> Default for PostEffectPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: PostEffect> Plugin for PostEffectPlugin<T> {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<PrismPostPlugin>() {
            app.add_plugins(PrismPostPlugin);
        }
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_gpu_resource::<SpecializedRenderPipelines<PostPipeline<T>>>()
            .add_systems(
                RenderStartup,
                init_post_pipeline::<T>.after(init_post_common),
            )
            .add_systems(ExtractSchedule, extract_post::<T>)
            .add_systems(
                Render,
                prepare_post::<T>.in_set(RenderSystems::PrepareBindGroups),
            );
    }

    // Os plugins genéricos podem repetir com tipos diferentes.
    fn is_unique(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------------------
// Render world
// ---------------------------------------------------------------------------

/// Sampler linear e o vertex de tela cheia (comuns a todos os efeitos).
#[derive(Resource)]
struct PostCommon {
    sampler: Sampler,
    vertex: VertexState,
}

fn init_post_common(
    mut commands: Commands,
    device: Res<RenderDevice>,
    fullscreen: Res<FullscreenShader>,
) {
    commands.insert_resource(PostCommon {
        sampler: device.create_sampler(&SamplerDescriptor {
            label: Some("prism_post_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..default()
        }),
        vertex: fullscreen.to_vertex_state(),
    });
}

/// O `@group(0)` de um efeito que lê `reads`.
fn view_layout(name: &str, reads: PostReads) -> BindGroupLayoutDescriptor {
    let mut entries: Vec<BindGroupLayoutEntry> = vec![
        texture_2d(TextureSampleType::Float { filterable: true }).build(0, ShaderStages::FRAGMENT),
        sampler(SamplerBindingType::Filtering).build(1, ShaderStages::FRAGMENT),
        uniform_buffer::<ViewUniform>(true).build(2, ShaderStages::FRAGMENT),
        uniform_buffer::<GlobalsUniform>(false).build(3, ShaderStages::FRAGMENT),
    ];
    if reads.depth {
        entries.push(texture_depth_2d().build(4, ShaderStages::FRAGMENT));
    }
    if reads.normal {
        entries.push(
            texture_2d(TextureSampleType::Float { filterable: false })
                .build(5, ShaderStages::FRAGMENT),
        );
    }
    if reads.motion {
        entries.push(
            texture_2d(TextureSampleType::Float { filterable: false })
                .build(6, ShaderStages::FRAGMENT),
        );
    }
    BindGroupLayoutDescriptor::new(format!("prism_post_{name}_view_layout"), &entries)
}

/// Pipeline (especializável) do efeito `T`.
#[derive(Resource)]
pub struct PostPipeline<T: PostEffect> {
    descriptor: PostDescriptor,
    view_layout: BindGroupLayoutDescriptor,
    material_layout: BindGroupLayoutDescriptor,
    vertex: VertexState,
    _marker: PhantomData<T>,
}

/// Chave do pipeline de um efeito.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct PostPipelineKey<K> {
    format: TextureFormat,
    effect: K,
}

impl<T: PostEffect> SpecializedRenderPipeline for PostPipeline<T> {
    type Key = PostPipelineKey<T::Key>;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let mut shader_defs = self.descriptor.reads.shader_defs();
        shader_defs.extend(T::shader_defs(&key.effect));
        RenderPipelineDescriptor {
            label: Some(post_label(self.descriptor.name).into()),
            layout: vec![self.view_layout.clone(), self.material_layout.clone()],
            vertex: self.vertex.clone(),
            fragment: Some(FragmentState {
                shader: self.descriptor.fragment.clone(),
                shader_defs,
                entry_point: Some("fragment".into()),
                targets: vec![Some(ColorTargetState {
                    format: key.format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

fn init_post_pipeline<T: PostEffect>(
    mut commands: Commands,
    device: Res<RenderDevice>,
    common: Res<PostCommon>,
) {
    let descriptor = T::descriptor();
    commands.insert_resource(PostPipeline::<T> {
        view_layout: view_layout(descriptor.name, descriptor.reads),
        material_layout: T::Bindings::bind_group_layout_descriptor(&device),
        vertex: common.vertex.clone(),
        descriptor,
        _marker: PhantomData,
    });
}

/// O efeito `T` extraído da câmera (render world).
#[derive(Component)]
struct ExtractedPost<T: PostEffect> {
    effect: T,
    weight: f32,
    dirty: bool,
}

/// O `@group(1)` pronto do efeito `T` numa câmera.
#[derive(Component)]
struct PreparedPost<T: PostEffect> {
    bind_group: BindGroup,
    _marker: PhantomData<T>,
}

type CameraPostItem<'a, T> = (&'a RenderEntity, Ref<'a, T>, Option<Ref<'a, PostWeight>>);

fn extract_post<T: PostEffect>(
    mut commands: Commands,
    cameras: Extract<Query<CameraPostItem<'_, T>, With<Camera>>>,
    mut existing: Query<&mut ExtractedPost<T>>,
    mut had: Local<EntityHashSet>,
) {
    let mut now = EntityHashSet::default();
    for (render, effect, camera_weight) in &cameras {
        let re = render.id();
        now.insert(re);
        let weight = effect.weight() * camera_weight.as_ref().map_or(1.0, |w| w.0);
        let changed = effect.is_changed() || camera_weight.as_ref().is_some_and(|w| w.is_changed());
        match existing.get_mut(re) {
            Ok(mut e) => {
                if changed || e.weight != weight {
                    e.effect = T::clone(&effect);
                    e.weight = weight;
                    e.dirty = true;
                }
            }
            Err(_) => {
                if let Ok(mut ec) = commands.get_entity(re) {
                    ec.insert(ExtractedPost {
                        effect: T::clone(&effect),
                        weight,
                        dirty: true,
                    });
                }
            }
        }
    }
    for gone in had.difference(&now) {
        if let Ok(mut ec) = commands.get_entity(*gone) {
            ec.try_remove::<(ExtractedPost<T>, PreparedPost<T>)>();
        }
    }
    *had = now;
}

/// Um efeito pronto para rodar numa câmera neste frame.
#[derive(Clone)]
struct PostRun {
    stage: PostStage,
    core: PostCore,
    order: i32,
    name: &'static str,
    reads: PostReads,
    pipeline: CachedRenderPipelineId,
    view_layout: BindGroupLayoutDescriptor,
    material: BindGroup,
}

/// Os efeitos de cada view neste frame (montado no `Prepare`, lido pelo executor).
#[derive(Resource, Default)]
struct PostStacks(HashMap<Entity, Vec<PostRun>>);

/// Avisos já dados: (câmera, efeito, motivo).
#[derive(Resource, Default)]
struct PostWarnings(HashSet<(Entity, &'static str, &'static str)>);

fn clear_post_stacks(mut stacks: ResMut<PostStacks>) {
    stacks.0.clear();
}

type PostViewItem<'a, T> = (
    Entity,
    &'a ExtractedView,
    &'a Msaa,
    Option<&'a ViewPrepassTextures>,
    Option<&'a MainEntity>,
    &'a mut ExtractedPost<T>,
    Option<&'a PreparedPost<T>>,
);

#[allow(clippy::too_many_arguments)]
fn prepare_post<T: PostEffect>(
    mut commands: Commands,
    mut views: Query<PostViewItem<'_, T>>,
    pipeline: Option<Res<PostPipeline<T>>>,
    mut pipelines: ResMut<SpecializedRenderPipelines<PostPipeline<T>>>,
    cache: Res<PipelineCache>,
    device: Res<RenderDevice>,
    fallback: Res<FallbackBuffer>,
    shader_buffers: Res<RenderAssets<GpuShaderBuffer>>,
    mut param: StaticSystemParam<<T::Bindings as AsBindGroup>::Param>,
    mut stacks: ResMut<PostStacks>,
    mut warned: ResMut<PostWarnings>,
) {
    let Some(pipeline) = pipeline else {
        return;
    };
    let d = &pipeline.descriptor;
    for (entity, view, msaa, prepass, main, mut extracted, prepared) in &mut views {
        if extracted.weight <= 0.0 {
            continue;
        }
        let who = main.map_or(entity, |m| m.id());
        // P4: com MSAA o prepass é multisampled; a variante fica para depois.
        let skip = if d.reads.any() && msaa.samples() > 1 {
            Some((
                "msaa",
                format!("reads({}) com Msaa ≠ Off", d.reads.describe()),
            ))
        } else {
            let p = prepass;
            let missing = [
                (
                    d.reads.depth,
                    p.is_some_and(|p| p.depth_only_view().is_some()),
                    "DepthPrepass",
                ),
                (
                    d.reads.normal,
                    p.is_some_and(|p| p.normal_view().is_some()),
                    "NormalPrepass",
                ),
                (
                    d.reads.motion,
                    p.is_some_and(|p| p.motion_vectors_view().is_some()),
                    "MotionVectorPrepass",
                ),
            ]
            .into_iter()
            .filter(|(wanted, has, _)| *wanted && !*has)
            .map(|(_, _, c)| c)
            .collect::<Vec<_>>();
            (!missing.is_empty()).then(|| {
                (
                    "prepass",
                    format!(
                        "reads({}) sem {} na câmera",
                        d.reads.describe(),
                        missing.join(" + ")
                    ),
                )
            })
        };
        if let Some((reason, text)) = skip {
            if warned.0.insert((who, d.name, reason)) {
                warn!(
                    "pós-processamento `{}` pulado na câmera {who}: {text} (docs/phase-5-design.md \
                     §3.2; o frame segue sem o efeito)",
                    d.name
                );
            }
            continue;
        }
        let key = extracted.effect.key();
        let id = pipelines.specialize(
            &cache,
            &pipeline,
            PostPipelineKey {
                format: view.target_format,
                effect: key,
            },
        );
        let reuse = prepared.filter(|_| !extracted.dirty && !T::has_textures());
        let bind_group = if let Some(prepared) = reuse {
            prepared.bind_group.clone()
        } else {
            let bindings = extracted.effect.as_bindings(extracted.weight);
            match bindings.as_bind_group(
                &pipeline.material_layout,
                &device,
                &cache,
                &fallback,
                &shader_buffers,
                &mut param,
            ) {
                Ok(p) => {
                    extracted.dirty = false;
                    commands.entity(entity).insert(PreparedPost::<T> {
                        bind_group: p.bind_group.clone(),
                        _marker: PhantomData,
                    });
                    p.bind_group
                }
                // Imagem ainda não pronta: tenta no próximo frame (sem efeito neste).
                Err(AsBindGroupError::RetryNextUpdate) => continue,
                Err(e) => {
                    if warned.0.insert((who, d.name, "bind_group")) {
                        error!(
                            "pós-processamento `{}`: bind group do material: {e}",
                            d.name
                        );
                    }
                    continue;
                }
            }
        };
        stacks.0.entry(entity).or_default().push(PostRun {
            stage: d.stage,
            core: d.core,
            order: extracted.effect.order(),
            name: d.name,
            reads: d.reads,
            pipeline: id,
            view_layout: pipeline.view_layout.clone(),
            material: bind_group,
        });
    }
}

const STAGES: [PostStage; 3] = PostStage::ALL;

/// Executor de um estágio (`STAGE`: índice em [`PostStage::ALL`]) num schedule de câmera
/// (`CORE`: 0 = `Core3d`, 1 = `Core2d`).
#[allow(clippy::too_many_arguments)]
fn post_executor<const CORE: u8, const STAGE: usize>(
    view: ViewQuery<(
        &ViewTarget,
        Option<&ViewPrepassTextures>,
        &ViewUniformOffset,
    )>,
    stacks: Res<PostStacks>,
    common: Option<Res<PostCommon>>,
    cache: Res<PipelineCache>,
    view_uniforms: Res<ViewUniforms>,
    globals: Res<GlobalsBuffer>,
    mut ctx: RenderContext,
) {
    let entity = view.entity();
    let Some(stack) = stacks.0.get(&entity) else {
        return;
    };
    let core = if CORE == 0 {
        CoreKind::D3
    } else {
        CoreKind::D2
    };
    let stage = STAGES[STAGE];
    let mut runs: Vec<&PostRun> = stack
        .iter()
        .filter(|r| r.stage == stage && r.core.runs_in(core))
        .collect();
    if runs.is_empty() {
        return;
    }
    runs.sort_by(|a, b| a.order.cmp(&b.order).then(a.name.cmp(b.name)));
    let Some(common) = common else {
        return;
    };
    let (Some(view_binding), Some(globals_binding)) =
        (view_uniforms.uniforms.binding(), globals.buffer.binding())
    else {
        return;
    };
    let (target, prepass, view_offset) = view.into_inner();
    for run in runs {
        let Some(pipeline) = cache.get_render_pipeline(run.pipeline) else {
            continue;
        };
        let depth = run
            .reads
            .depth
            .then(|| prepass.and_then(|p| p.depth_only_view()));
        let normal = run
            .reads
            .normal
            .then(|| prepass.and_then(|p| p.normal_view()));
        let motion = run
            .reads
            .motion
            .then(|| prepass.and_then(|p| p.motion_vectors_view()));
        if [depth, normal, motion]
            .iter()
            .any(|t| matches!(t, Some(None)))
        {
            continue;
        }
        let post = target.post_process_write();
        let mut entries = vec![
            BindGroupEntry {
                binding: 0,
                resource: post.source.into_binding(),
            },
            BindGroupEntry {
                binding: 1,
                resource: common.sampler.into_binding(),
            },
            BindGroupEntry {
                binding: 2,
                resource: view_binding.clone(),
            },
            BindGroupEntry {
                binding: 3,
                resource: globals_binding.clone(),
            },
        ];
        for (binding, tex) in [(4, depth), (5, normal), (6, motion)] {
            if let Some(Some(t)) = tex {
                entries.push(BindGroupEntry {
                    binding,
                    resource: t.into_binding(),
                });
            }
        }
        let group0 = ctx.render_device().create_bind_group(
            Some("prism_post_view_bind_group"),
            &cache.get_bind_group_layout(&run.view_layout),
            &entries,
        );
        let label = post_label(run.name);
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some(&label),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: post.destination,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, &group0, &[view_offset.offset]);
        pass.set_bind_group(1, &run.material, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn count_post_pipelines(cache: Res<PipelineCache>, count: Res<PostPipelineCount>) {
    let n = cache
        .pipelines()
        .filter(|p| match &p.descriptor {
            bevy::material::descriptor::PipelineDescriptor::RenderPipelineDescriptor(d) => d
                .label
                .as_deref()
                .is_some_and(|l| l.starts_with("prism_post_")),
            _ => false,
        })
        .count();
    count.0.store(n, Ordering::Relaxed);
}
