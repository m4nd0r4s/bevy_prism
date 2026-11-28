//! Tipos de baixo nível do render do Bevy usados pelo Prism (ver `docs/phase-1-design.md` §1).
//!
//! As outras crates importam daqui em vez de `bevy::render::{render_resource, renderer, ..}`.
//! A regra é verificada por `tests/boundary.rs`.

/// Reexport completo de `bevy::render::render_resource` (pipelines, bind groups, buffers,
/// texturas e os tipos do wgpu).
pub mod render_resource {
    pub use bevy::render::render_resource::*;
}

pub use bevy::render::Extract;
pub use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
pub use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
pub use bevy::render::render_asset::RenderAssets;
pub use bevy::render::render_resource::binding_types;
pub use bevy::render::render_resource::{
    BindGroup, BindGroupEntries, BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutEntries,
    BindGroupLayoutEntry, BindingResource, Buffer, BufferUsages, CachedComputePipelineId,
    CachedPipelineState, ComputePassDescriptor, ComputePipelineDescriptor, Extent3d, PipelineCache,
    ShaderStages, StorageTextureAccess, TextureDimension, TextureFormat, TextureUsages,
};
pub use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
pub use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer, ShaderBufferData};
pub use bevy::render::texture::GpuImage;
pub use bevy::render::view::ViewUniformOffset;
pub use bevy::render::{GpuResourceAppExt, init_gpu_resource};

// Fase 2 (grafo, bindings por view, timings).
pub use bevy::core_pipeline::prepass::ViewPrepassTextures;
/// Marca as views raiz que não são câmeras (as views auxiliares das sombras de luzes pontuais e
/// spot, no Bevy 0.20.1): o `camera_driver` roda o `Core3d` delas **antes** das câmeras, com o
/// [`CurrentView`] apontando para a view auxiliar.
pub use bevy::core_pipeline::schedule::RootNonCameraView;
pub use bevy::render::renderer::CurrentView;
/// A entidade do render world de uma entidade do main world (câmeras, por exemplo).
pub use bevy::render::sync_world::RenderEntity;
pub use bevy::render::view::{ViewUniform, ViewUniforms};
/// Tipos do wgpu sem reexport no Bevy (timestamp queries).
pub mod wgpu_extra {
    pub use wgpu::{ComputePassTimestampWrites, QuerySet, QuerySetDescriptor, QueryType};
}

/// Ordem de submissão dos command buffers dentro de um schedule de câmera (`Core3d`/`Core2d`).
///
/// Os sistemas de render do Bevy 0.20.1 gravam num `RenderContext`, cujo buffer (`SystemBuffer`)
/// só entra na fila do frame (`PendingCommandBuffers`) quando o schedule aplica os buffers, e o
/// `Core3d`/`Core2d` desligam os sync points automáticos (`auto_insert_apply_deferred: false`): os
/// buffers de **todos** os passes de uma câmera entram no fim do schedule, na ordem topológica.
/// Um sistema exclusivo (o executor do Prism) que roda sistemas com `RenderContext` por dentro
/// empurra os comandos **na hora** — antes de todos os passes do Bevy daquela câmera, qualquer
/// que seja a ordem no schedule. [`capture_commands`](submit::capture_commands) tira da fila o
/// que o executor gravou, e [`DeferredCommands`](submit::DeferredCommands) (num sistema
/// `Deferred` logo depois dele) devolve na posição topológica.
pub mod submit {
    use bevy::ecs::system::{SystemBuffer, SystemMeta};
    use bevy::ecs::world::DeferredWorld;
    use bevy::prelude::World;
    use bevy::render::renderer::PendingCommandBuffers;
    use wgpu::CommandBuffer;

    /// Command buffers já finalizados, fora da fila do frame.
    #[derive(Default)]
    pub struct CapturedCommands(Vec<CommandBuffer>);

    impl CapturedCommands {
        /// Sem comandos?
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        /// Move os comandos de `other` para o fim destes.
        pub fn append(&mut self, other: &mut CapturedCommands) {
            self.0.append(&mut other.0);
        }
    }

    /// Roda `f` e devolve (fora da fila do frame) os command buffers que ele empurrou para a
    /// `PendingCommandBuffers`. A fila anterior fica intacta.
    pub fn capture_commands<R>(
        world: &mut World,
        f: impl FnOnce(&mut World) -> R,
    ) -> (R, CapturedCommands) {
        let Some(mut queue) = world.get_resource_mut::<PendingCommandBuffers>() else {
            return (f(world), CapturedCommands::default());
        };
        let before = std::mem::take(&mut *queue);
        let r = f(world);
        let mut mine =
            std::mem::replace(&mut *world.resource_mut::<PendingCommandBuffers>(), before);
        let cmds = if mine.is_empty() {
            Vec::new()
        } else {
            mine.finish().collect()
        };
        (r, CapturedCommands(cmds))
    }

    /// `SystemBuffer` (use como `Deferred<DeferredCommands>`) que põe os comandos na fila do
    /// frame quando o schedule aplica os buffers: na posição topológica do sistema dono.
    #[derive(Default)]
    pub struct DeferredCommands(pub CapturedCommands);

    impl SystemBuffer for DeferredCommands {
        fn queue(&mut self, _system_meta: &SystemMeta, mut world: DeferredWorld) {
            if self.0.is_empty() {
                return;
            }
            let cmds = std::mem::take(&mut self.0.0);
            world.resource_mut::<PendingCommandBuffers>().push(cmds);
        }
    }
}

// v0.3.2 (prism-aov.41/.26): views de sombra e slots por view.
/// Views das cascatas de sombra direcional de uma câmera (render world; `lights` são as views).
pub use bevy::pbr::{LightEntity, ViewLightEntities};
/// A câmera extraída (ordem, alvo).
pub use bevy::render::camera::ExtractedCamera;
/// View extraída (matrizes, `retained_view_entity`).
pub use bevy::render::view::ExtractedView;
