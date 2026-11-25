//! Nível 4 (proposta §7.6): sistemas de render normais do Bevy integrados ao grafo da GPU.
//!
//! O usuário escreve um sistema com `RenderContext` (e, nos estágios por câmera, `ViewQuery`),
//! declara o que ele acessa na GPU e o registra com
//! [`PrismRenderSystemAppExt::add_prism_render_system`]. O Prism o põe no grafo como um nó e o
//! **executa na posição topológica**, de dentro do executor do estágio, entre os dispatches dos
//! jobs: a ordem dos comandos na GPU sai do grafo, não do scheduler do Bevy.

use std::any::type_name;

use bevy::asset::AssetId;
use bevy::ecs::system::{BoxedSystem, SystemId, SystemParam};
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{Texture, TextureView};
use prism_bevy_compat::render::{Buffer, GpuImage, GpuShaderBuffer, RenderAssets, ShaderBuffer};
use prism_bevy_compat::schedule::RenderApp;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};
use prism_graph::{Access, GpuOrder, GpuResource, GpuStage, Scope};

use crate::job::JobSeq;

/// Descrição de um sistema de render do Prism (acessos, estágio, ordem). Pode ser alterada em
/// tempo de execução pelo [`RenderSystemRegistry`] (ex.: trocar os buffers acessados).
#[derive(Clone, Debug)]
pub struct RenderSystemDesc {
    /// Nome (diagnósticos, DOT, timings, debug groups); também aceito por `GpuOrder`.
    pub name: String,
    /// Estágio explícito; `None` = inferido pelo grafo (escopo `Global` → `FrameStart`/`FrameEnd`).
    pub stage: Option<GpuStage>,
    /// Escopo para a inferência (padrão `Global`; um estágio por câmera explícito roda o sistema
    /// uma vez por câmera de qualquer forma).
    pub scope: Scope,
    /// Recursos acessados.
    pub accesses: Vec<(GpuResource, Access)>,
    /// Ordem explícita (como o `JobOrder`).
    pub order: i32,
    /// Restrições por rótulo.
    pub gpu_order: GpuOrder,
    /// Rótulos extras.
    pub labels: Vec<String>,
    /// Ordem de registro (desempate).
    pub seq: u64,
    /// `false` tira o sistema do grafo (não roda).
    pub enabled: bool,
    /// Roda também nas views auxiliares de sombra (pontual/spot) do `BeforePrepass`, como um
    /// job com `RunInShadowViews` (v0.3.2). Padrão: só nas câmeras.
    pub shadow_views: bool,
}

/// Um sistema de render com os acessos de GPU declarados (ver [`IntoPrismRenderSystem`]).
pub struct PrismRenderSystem {
    system: BoxedSystem,
    desc: RenderSystemDesc,
}

impl PrismRenderSystem {
    /// Declara leitura de um recurso (`&GpuBuffer<T>`, `&GpuTexture`, `&Handle<Image>`, ..).
    pub fn gpu_reads(mut self, r: impl Into<GpuResource>) -> Self {
        self.desc.accesses.push((r.into(), Access::Read));
        self
    }

    /// Declara escrita (sobrescrita) de um recurso.
    pub fn gpu_writes(mut self, r: impl Into<GpuResource>) -> Self {
        self.desc.accesses.push((r.into(), Access::Write));
        self
    }

    /// Declara leitura e escrita de um recurso.
    pub fn gpu_read_writes(mut self, r: impl Into<GpuResource>) -> Self {
        self.desc.accesses.push((r.into(), Access::ReadWrite));
        self
    }

    /// Estágio explícito.
    pub fn gpu_stage(mut self, stage: GpuStage) -> Self {
        self.desc.stage = Some(stage);
        self
    }

    /// Escopo por câmera para a inferência de estágio.
    pub fn per_view(mut self) -> Self {
        self.desc.scope = Scope::PerView;
        self
    }

    /// Nome/rótulo do nó (padrão: o nome da função).
    pub fn gpu_label(mut self, name: impl Into<String>) -> Self {
        self.desc.name = name.into();
        self
    }

    /// Roda depois dos nós com o rótulo `label`.
    pub fn gpu_after(mut self, label: impl Into<String>) -> Self {
        self.desc.gpu_order.after.push(label.into());
        self
    }

    /// Roda antes dos nós com o rótulo `label`.
    pub fn gpu_before(mut self, label: impl Into<String>) -> Self {
        self.desc.gpu_order.before.push(label.into());
        self
    }

    /// Ordem explícita (como o `JobOrder`).
    pub fn gpu_order(mut self, order: i32) -> Self {
        self.desc.order = order;
        self
    }

    /// Roda também nas execuções do `BeforePrepass` das views auxiliares de sombra (luzes
    /// pontuais/spot, que rodam antes das câmeras), além das câmeras (v0.3.2). Para sistemas que
    /// preparam dados de desenho das sombras (ex.: a cópia das contagens do `prism_instances`).
    pub fn in_shadow_views(mut self) -> Self {
        self.desc.shadow_views = true;
        self
    }

    /// A descrição.
    pub fn desc(&self) -> &RenderSystemDesc {
        &self.desc
    }
}

/// Converte um sistema `fn(..)` (sem entrada nem saída) num [`PrismRenderSystem`]; os métodos
/// declaram os acessos de GPU:
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_compute::PrismResources;
/// use prism_bevy_compat::render::RenderContext;
/// use prism_gpu::prelude::*;
///
/// #[derive(Resource, Clone)]
/// struct Bufs { input: GpuBuffer<u32>, output: GpuBuffer<u32> }
///
/// fn copy_pass(mut ctx: RenderContext, res: PrismResources, bufs: Res<Bufs>) {
///     let (Some(src), Some(dst)) = (res.buffer(&bufs.input), res.buffer(&bufs.output)) else { return };
///     ctx.command_encoder().copy_buffer_to_buffer(src, 0, dst, 0, None);
/// }
///
/// fn build(app: &mut App, bufs: Bufs) {
///     app.add_prism_render_system(copy_pass.gpu_reads(&bufs.input).gpu_writes(&bufs.output));
/// }
/// ```
pub trait IntoPrismRenderSystem<M>: Sized {
    /// A conversão.
    fn into_prism_render_system(self) -> PrismRenderSystem;

    /// Ver [`PrismRenderSystem::gpu_reads`].
    fn gpu_reads(self, r: impl Into<GpuResource>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_reads(r)
    }
    /// Ver [`PrismRenderSystem::gpu_writes`].
    fn gpu_writes(self, r: impl Into<GpuResource>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_writes(r)
    }
    /// Ver [`PrismRenderSystem::gpu_read_writes`].
    fn gpu_read_writes(self, r: impl Into<GpuResource>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_read_writes(r)
    }
    /// Ver [`PrismRenderSystem::gpu_stage`].
    fn gpu_stage(self, stage: GpuStage) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_stage(stage)
    }
    /// Ver [`PrismRenderSystem::gpu_label`].
    fn gpu_label(self, name: impl Into<String>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_label(name)
    }
    /// Ver [`PrismRenderSystem::gpu_after`].
    fn gpu_after(self, label: impl Into<String>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_after(label)
    }
    /// Ver [`PrismRenderSystem::gpu_before`].
    fn gpu_before(self, label: impl Into<String>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_before(label)
    }
}

impl<M, S: IntoSystem<(), (), M>> IntoPrismRenderSystem<M> for S {
    fn into_prism_render_system(self) -> PrismRenderSystem {
        let full = type_name::<S>();
        let short = full
            .rsplit("::")
            .find(|p| !p.starts_with('{'))
            .unwrap_or(full);
        PrismRenderSystem {
            system: Box::new(IntoSystem::into_system(self)),
            desc: RenderSystemDesc {
                name: short.to_string(),
                stage: None,
                scope: Scope::Global,
                accesses: Vec::new(),
                order: 0,
                gpu_order: GpuOrder::default(),
                labels: Vec::new(),
                seq: JobSeq::default().0,
                enabled: true,
                shadow_views: false,
            },
        }
    }
}

/// Marcador de [`IntoPrismRenderSystem`] para o próprio [`PrismRenderSystem`].
#[doc(hidden)]
pub struct PrismRenderSystemMarker;

impl IntoPrismRenderSystem<PrismRenderSystemMarker> for PrismRenderSystem {
    fn into_prism_render_system(self) -> PrismRenderSystem {
        self
    }
}

/// Registro (main world) dos sistemas de render do Prism, na ordem de registro.
#[derive(Resource, Default)]
pub struct RenderSystemRegistry {
    pub(crate) systems: Vec<RenderSystemDesc>,
}

impl RenderSystemRegistry {
    /// Os sistemas registrados.
    pub fn iter(&self) -> impl Iterator<Item = &RenderSystemDesc> {
        self.systems.iter()
    }

    /// O sistema com o nome `name`, para alterar acessos/estágio/ordem em tempo de execução.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut RenderSystemDesc> {
        self.systems.iter_mut().find(|s| s.name == name)
    }
}

/// Ids (render world) dos sistemas registrados, na mesma ordem do [`RenderSystemRegistry`].
#[derive(Resource, Default)]
pub(crate) struct RenderSystemIds(pub Vec<SystemId>);

/// Registro de sistemas de render no grafo da GPU.
pub trait PrismRenderSystemAppExt {
    /// Registra um sistema de render (com `RenderContext`, `PrismResources`, `ViewQuery`, ..)
    /// como um nó do grafo da GPU. O Prism o executa no estágio (explícito ou inferido) e na
    /// posição topológica dada pelos acessos declarados; num estágio por câmera, roda uma vez
    /// por câmera (com o `CurrentView`/`ViewQuery` daquela câmera).
    ///
    /// Adiciona o `PrismComputePlugin` se faltar.
    fn add_prism_render_system<M>(&mut self, system: impl IntoPrismRenderSystem<M>) -> &mut Self;
}

impl PrismRenderSystemAppExt for App {
    fn add_prism_render_system<M>(&mut self, system: impl IntoPrismRenderSystem<M>) -> &mut Self {
        if !self.is_plugin_added::<crate::PrismComputePlugin>() {
            self.add_plugins(crate::PrismComputePlugin);
        }
        let PrismRenderSystem { system, desc } = system.into_prism_render_system();
        let Some(render_app) = self.get_sub_app_mut(RenderApp) else {
            warn!(
                "add_prism_render_system(`{}`): sem RenderApp; o sistema não vai rodar",
                desc.name
            );
            return self;
        };
        let id = render_app.world_mut().register_boxed_system(system);
        render_app
            .world_mut()
            .get_resource_or_init::<RenderSystemIds>()
            .0
            .push(id);
        self.world_mut()
            .get_resource_or_init::<RenderSystemRegistry>()
            .systems
            .push(desc);
        self
    }
}

/// `SystemParam` do render world que resolve os recursos do Prism para os objetos do wgpu.
#[derive(SystemParam)]
pub struct PrismResources<'w> {
    buffers: Res<'w, RenderAssets<GpuShaderBuffer>>,
    images: Res<'w, RenderAssets<GpuImage>>,
}

impl PrismResources<'_> {
    /// O `wgpu::Buffer` atual do `GpuBuffer<T>` (`None` enquanto não foi enviado à GPU).
    pub fn buffer<T: GpuType>(&self, b: &GpuBuffer<T>) -> Option<&Buffer> {
        self.buffer_by_id(b.id())
    }

    /// O buffer pelo id do asset.
    pub fn buffer_by_id(&self, id: AssetId<ShaderBuffer>) -> Option<&Buffer> {
        self.buffers.get(id).map(|b| &b.buffer)
    }

    /// A `GpuImage` (textura, view, sampler, tamanho) de uma `GpuTexture`/`Handle<Image>`.
    pub fn image(&self, t: impl Into<AssetId<Image>>) -> Option<&GpuImage> {
        self.images.get(t.into())
    }

    /// A `TextureView` padrão da textura.
    pub fn texture_view(&self, t: &GpuTexture) -> Option<&TextureView> {
        self.image(t.0.id()).map(|i| &i.texture_view)
    }

    /// A `Texture` do wgpu.
    pub fn texture(&self, t: &GpuTexture) -> Option<&Texture> {
        self.image(t.0.id()).map(|i| &i.texture)
    }
}
