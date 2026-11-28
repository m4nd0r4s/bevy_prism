//! Level 4 (proposal §7.6): regular Bevy render systems integrated into the GPU graph.
//!
//! The user writes a system with `RenderContext` (and, in per-camera stages, `ViewQuery`),
//! declares what it accesses on the GPU and registers it with
//! [`PrismRenderSystemAppExt::add_prism_render_system`]. Prism puts it in the graph as a node and
//! **runs it at its topological position**, from inside the stage executor, between the job
//! dispatches: the order of the GPU commands comes from the graph, not from Bevy's scheduler.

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

/// Description of a Prism render system (accesses, stage, order). Can be changed at runtime
/// through the [`RenderSystemRegistry`] (e.g. swapping the accessed buffers).
#[derive(Clone, Debug)]
pub struct RenderSystemDesc {
    /// Name (diagnostics, DOT, timings, debug groups); also accepted by `GpuOrder`.
    pub name: String,
    /// Explicit stage; `None` = inferred by the graph (`Global` scope → `FrameStart`/`FrameEnd`).
    pub stage: Option<GpuStage>,
    /// Scope for the inference (default `Global`; an explicit per-camera stage runs the system
    /// once per camera regardless).
    pub scope: Scope,
    /// Accessed resources.
    pub accesses: Vec<(GpuResource, Access)>,
    /// Explicit order (like `JobOrder`).
    pub order: i32,
    /// Label constraints.
    pub gpu_order: GpuOrder,
    /// Extra labels.
    pub labels: Vec<String>,
    /// Registration order (tie-breaker).
    pub seq: u64,
    /// `false` removes the system from the graph (it does not run).
    pub enabled: bool,
    /// Also runs in the auxiliary shadow views (point/spot) of `BeforePrepass`, like a job with
    /// `RunInShadowViews` (v0.3.2). Default: cameras only.
    pub shadow_views: bool,
}

/// A render system with its GPU accesses declared (see [`IntoPrismRenderSystem`]).
pub struct PrismRenderSystem {
    system: BoxedSystem,
    desc: RenderSystemDesc,
}

impl PrismRenderSystem {
    /// Declares a read of a resource (`&GpuBuffer<T>`, `&GpuTexture`, `&Handle<Image>`, ..).
    pub fn gpu_reads(mut self, r: impl Into<GpuResource>) -> Self {
        self.desc.accesses.push((r.into(), Access::Read));
        self
    }

    /// Declares a write (overwrite) of a resource.
    pub fn gpu_writes(mut self, r: impl Into<GpuResource>) -> Self {
        self.desc.accesses.push((r.into(), Access::Write));
        self
    }

    /// Declares a read and write of a resource.
    pub fn gpu_read_writes(mut self, r: impl Into<GpuResource>) -> Self {
        self.desc.accesses.push((r.into(), Access::ReadWrite));
        self
    }

    /// Explicit stage.
    pub fn gpu_stage(mut self, stage: GpuStage) -> Self {
        self.desc.stage = Some(stage);
        self
    }

    /// Per-camera scope for stage inference.
    pub fn per_view(mut self) -> Self {
        self.desc.scope = Scope::PerView;
        self
    }

    /// Name/label of the node (default: the function name).
    pub fn gpu_label(mut self, name: impl Into<String>) -> Self {
        self.desc.name = name.into();
        self
    }

    /// Runs after the nodes labeled `label`.
    pub fn gpu_after(mut self, label: impl Into<String>) -> Self {
        self.desc.gpu_order.after.push(label.into());
        self
    }

    /// Runs before the nodes labeled `label`.
    pub fn gpu_before(mut self, label: impl Into<String>) -> Self {
        self.desc.gpu_order.before.push(label.into());
        self
    }

    /// Explicit order (like `JobOrder`).
    pub fn gpu_order(mut self, order: i32) -> Self {
        self.desc.order = order;
        self
    }

    /// Also runs in the `BeforePrepass` executions of the auxiliary shadow views (point/spot
    /// lights, which run before the cameras), in addition to the cameras (v0.3.2). For systems
    /// that prepare shadow draw data (e.g. the `prism_instances` count copy).
    pub fn in_shadow_views(mut self) -> Self {
        self.desc.shadow_views = true;
        self
    }

    /// The description.
    pub fn desc(&self) -> &RenderSystemDesc {
        &self.desc
    }
}

/// Converts a `fn(..)` system (no input or output) into a [`PrismRenderSystem`]; the methods
/// declare the GPU accesses:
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
    /// The conversion.
    fn into_prism_render_system(self) -> PrismRenderSystem;

    /// See [`PrismRenderSystem::gpu_reads`].
    fn gpu_reads(self, r: impl Into<GpuResource>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_reads(r)
    }
    /// See [`PrismRenderSystem::gpu_writes`].
    fn gpu_writes(self, r: impl Into<GpuResource>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_writes(r)
    }
    /// See [`PrismRenderSystem::gpu_read_writes`].
    fn gpu_read_writes(self, r: impl Into<GpuResource>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_read_writes(r)
    }
    /// See [`PrismRenderSystem::gpu_stage`].
    fn gpu_stage(self, stage: GpuStage) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_stage(stage)
    }
    /// See [`PrismRenderSystem::gpu_label`].
    fn gpu_label(self, name: impl Into<String>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_label(name)
    }
    /// See [`PrismRenderSystem::gpu_after`].
    fn gpu_after(self, label: impl Into<String>) -> PrismRenderSystem {
        self.into_prism_render_system().gpu_after(label)
    }
    /// See [`PrismRenderSystem::gpu_before`].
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

/// [`IntoPrismRenderSystem`] marker for [`PrismRenderSystem`] itself.
#[doc(hidden)]
pub struct PrismRenderSystemMarker;

impl IntoPrismRenderSystem<PrismRenderSystemMarker> for PrismRenderSystem {
    fn into_prism_render_system(self) -> PrismRenderSystem {
        self
    }
}

/// Registry (main world) of the Prism render systems, in registration order.
#[derive(Resource, Default)]
pub struct RenderSystemRegistry {
    pub(crate) systems: Vec<RenderSystemDesc>,
}

impl RenderSystemRegistry {
    /// The registered systems.
    pub fn iter(&self) -> impl Iterator<Item = &RenderSystemDesc> {
        self.systems.iter()
    }

    /// The system named `name`, to change accesses/stage/order at runtime.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut RenderSystemDesc> {
        self.systems.iter_mut().find(|s| s.name == name)
    }
}

/// Ids (render world) of the registered systems, in the same order as [`RenderSystemRegistry`].
#[derive(Resource, Default)]
pub(crate) struct RenderSystemIds(pub Vec<SystemId>);

/// Registration of render systems in the GPU graph.
pub trait PrismRenderSystemAppExt {
    /// Registers a render system (with `RenderContext`, `PrismResources`, `ViewQuery`, ..) as a
    /// node of the GPU graph. Prism runs it in the stage (explicit or inferred) and at the
    /// topological position given by the declared accesses; in a per-camera stage, it runs once
    /// per camera (with that camera's `CurrentView`/`ViewQuery`).
    ///
    /// Adds the `PrismComputePlugin` if missing.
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
                "add_prism_render_system(`{}`): no RenderApp; the system will not run",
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

/// Render-world `SystemParam` that resolves Prism resources to wgpu objects.
#[derive(SystemParam)]
pub struct PrismResources<'w> {
    buffers: Res<'w, RenderAssets<GpuShaderBuffer>>,
    images: Res<'w, RenderAssets<GpuImage>>,
}

impl PrismResources<'_> {
    /// The current `wgpu::Buffer` of the `GpuBuffer<T>` (`None` until uploaded to the GPU).
    pub fn buffer<T: GpuType>(&self, b: &GpuBuffer<T>) -> Option<&Buffer> {
        self.buffer_by_id(b.id())
    }

    /// The buffer by asset id.
    pub fn buffer_by_id(&self, id: AssetId<ShaderBuffer>) -> Option<&Buffer> {
        self.buffers.get(id).map(|b| &b.buffer)
    }

    /// The `GpuImage` (texture, view, sampler, size) of a `GpuTexture`/`Handle<Image>`.
    pub fn image(&self, t: impl Into<AssetId<Image>>) -> Option<&GpuImage> {
        self.images.get(t.into())
    }

    /// The texture's default `TextureView`.
    pub fn texture_view(&self, t: &GpuTexture) -> Option<&TextureView> {
        self.image(t.0.id()).map(|i| &i.texture_view)
    }

    /// The wgpu `Texture`.
    pub fn texture(&self, t: &GpuTexture) -> Option<&Texture> {
        self.image(t.0.id()).map(|i| &i.texture)
    }
}
