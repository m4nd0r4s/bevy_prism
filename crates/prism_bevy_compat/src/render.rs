//! Low-level Bevy render types used by Prism (see `docs/phase-1-design.md` §1).
//!
//! The other crates import from here instead of `bevy::render::{render_resource, renderer, ..}`.
//! The rule is checked by `tests/boundary.rs`.

/// Full reexport of `bevy::render::render_resource` (pipelines, bind groups, buffers,
/// textures and the wgpu types).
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

// Phase 2 (graph, per-view bindings, timings).
pub use bevy::core_pipeline::prepass::ViewPrepassTextures;
/// Marks the root views that are not cameras (the auxiliary views for point and spot light
/// shadows, in Bevy 0.20.1): `camera_driver` runs their `Core3d` **before** the cameras, with
/// [`CurrentView`] pointing at the auxiliary view.
pub use bevy::core_pipeline::schedule::RootNonCameraView;
pub use bevy::render::renderer::CurrentView;
/// The render-world entity of a main-world entity (cameras, for example).
pub use bevy::render::sync_world::RenderEntity;
pub use bevy::render::view::{ViewUniform, ViewUniforms};
/// wgpu types that Bevy doesn't reexport (timestamp queries).
pub mod wgpu_extra {
    pub use wgpu::{ComputePassTimestampWrites, QuerySet, QuerySetDescriptor, QueryType};
}

/// Submission order of command buffers inside a camera schedule (`Core3d`/`Core2d`).
///
/// Bevy 0.20.1 render systems record into a `RenderContext`, whose buffer (`SystemBuffer`) only
/// enters the frame queue (`PendingCommandBuffers`) when the schedule applies buffers, and
/// `Core3d`/`Core2d` disable automatic sync points (`auto_insert_apply_deferred: false`): the
/// buffers of **all** of a camera's passes enter at the end of the schedule, in topological
/// order. An exclusive system (Prism's executor) that runs `RenderContext` systems internally
/// pushes its commands **immediately** — before all of Bevy's passes for that camera, whatever
/// the schedule order. [`capture_commands`](submit::capture_commands) pulls what the executor
/// recorded out of the queue, and [`DeferredCommands`](submit::DeferredCommands) (in a
/// `Deferred` system right after it) puts it back at the topological position.
pub mod submit {
    use bevy::ecs::system::{SystemBuffer, SystemMeta};
    use bevy::ecs::world::DeferredWorld;
    use bevy::prelude::World;
    use bevy::render::renderer::PendingCommandBuffers;
    use wgpu::CommandBuffer;

    /// Already-finished command buffers, outside the frame queue.
    #[derive(Default)]
    pub struct CapturedCommands(Vec<CommandBuffer>);

    impl CapturedCommands {
        /// No commands?
        pub fn is_empty(&self) -> bool {
            self.0.is_empty()
        }

        /// Moves the commands of `other` to the end of these.
        pub fn append(&mut self, other: &mut CapturedCommands) {
            self.0.append(&mut other.0);
        }
    }

    /// Runs `f` and returns (outside the frame queue) the command buffers it pushed to
    /// `PendingCommandBuffers`. The previous queue is left intact.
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

    /// `SystemBuffer` (use as `Deferred<DeferredCommands>`) that puts the commands in the frame
    /// queue when the schedule applies buffers: at the owner system's topological position.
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

// v0.3.2 (prism-aov.41/.26): shadow views and per-view slots.
/// Views of a camera's directional shadow cascades (render world; `lights` are the views).
pub use bevy::pbr::{LightEntity, ViewLightEntities};
/// The extracted camera (order, target).
pub use bevy::render::camera::ExtractedCamera;
/// Extracted view (matrices, `retained_view_entity`).
pub use bevy::render::view::ExtractedView;
