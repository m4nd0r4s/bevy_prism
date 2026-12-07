//! Compute-fed instanced drawing (Phase 2, bead E2_INST; proposal §7.7).
//!
//! [`GpuInstances`] draws the entity's [`Mesh3d`] **N times**; each instance's data comes from
//! a [`GpuBuffer<T>`](prism_gpu::GpuBuffer) written by kernels, with no round trip through the
//! CPU. The instance count is fixed ([`GpuInstances::count`]) or decided on the GPU
//! ([`GpuInstances::indirect`]: a kernel writes the `instance_count` of a
//! [`DrawIndirectArgs`]/[`DrawIndexedIndirectArgs`], e.g. after culling).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_compute::prelude::*;
//! use prism_gpu::prelude::*;
//! use prism_instances::prelude::*;
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets, mut meshes: ResMut<Assets<Mesh>>) {
//!     let cubes = gpu.buffer_uninit::<InstanceTransform>(100_000);
//!     // .. a kernel writes `cubes` (position + scale, color) every frame ..
//!     commands.spawn((
//!         Mesh3d(meshes.add(Cuboid::from_length(1.0))),
//!         GpuInstances::count(&cubes, 100_000),
//!         GpuInstanceMaterial::default(), // optional: Lambert with a fixed directional light
//!     ));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismComputePlugin, PrismInstancesPlugin))
//!     .add_systems(Startup, setup)
//!     .run();
//! ```
//!
//! # How it works
//!
//! - **GPU graph:** each entity gets a [`GpuConsumer`] (stage [`GpuStage::AfterPrepass`]) that
//!   reads the instance buffer and the args buffer. The kernels that write those buffers go,
//!   through stage inference, before the main pass (a global job with no `GpuStage` goes to
//!   `FrameStart`).
//! - **Indirect count:** Prism copies only the `instance_count` (4 bytes at the `byte_offset` of
//!   the user's buffer) into an internal args buffer, whose geometry fields (`index_count`,
//!   `first_index`, `base_vertex`) are correct for the mesh's position in Bevy's mesh allocator.
//!   The copy is a Prism render system (`prism_instances::count`, in `AfterPrepass`), ordered by
//!   the graph after whoever writes the args. So the kernel only needs to write
//!   `instance_count`; the other fields are ignored.
//! - **Render:** a dedicated pipeline (`SpecializedMeshPipeline`, vertex positions only) and one
//!   item in the `Transparent3d` phase per camera; the vertex shader reads
//!   `instances[instance_index]`. Simple lighting: Lambert with a fixed directional light and
//!   flat normals (derived from the position in the fragment shader), or unlit
//!   ([`InstanceLighting::Unlit`]). Scene lights are not used.
//! - **Culling:** instances do **not** go through Bevy's frustum culling (the entity requires
//!   `NoFrustumCulling`; the mesh AABB says nothing about where the instances are). Culling
//!   happens on the GPU: a user kernel compacts the visible instances and writes the
//!   `instance_count` (see `tests/gpu_instances.rs`). The entity's visibility (`Visibility`) and
//!   its `RenderLayers` are respected: a camera (or a light's shadow view) draws only the
//!   entities on a layer it renders (prism-3xc.27).
//!
//! # Surface materials (Phase 3)
//!
//! With an [`InstancedMaterial`] on the entity, the instances are drawn by a `SurfaceMaterial`
//! (`#[derive(SurfaceMaterial)]`), with the same `surface()`/`vertex()` as a regular mesh and
//! full PBR in the main pass, the prepass, the G-buffer and shadows (v0.3.2): see the
//! [`surface`] module. One instance list per view (several cameras, per-shadow-cascade
//! culling): [`GpuInstances::per_view`]. Without it, the built-in material below
//! ([`GpuInstanceMaterial`]) applies.
//!
//! GPU-generated geometry (vertices and indices written by kernels, drawn as a regular `Mesh3d`
//! with any material, prepass and shadows): [`GpuMesh`] ([`mesh`] module).
//!
//! Bindings contract of the built-in material:
//!
//! | Binding | Contents |
//! |---|---|
//! | `@group(0) @binding(0)` | `var<uniform> view: View` (Bevy's `ViewUniform`, dynamic offset) |
//! | `@group(1) @binding(0)` | `var<storage, read> instances: array<T>` (the [`GpuInstances`] buffer) |
//! | `@group(1) @binding(1)` | `var<uniform> params: InstanceParams` (`world_from_local`, `light`, `flags`) |
//! | `@location(0)` | vertex position (`vec3<f32>`) |
//!
//! Entry points `vertex` and `fragment`. The built-in shader is in [`INSTANCES_SHADER_SOURCE`].
//!
//! # Limitations (Phase 2)
//!
//! - `Transparent3d` phase (not `Opaque3d`): items are sorted per camera, write and test depth,
//!   but are drawn after the opaque ones and do not enter the prepass or shadows (the
//!   [`InstancedMaterial`] path enters them since v0.3.2).

#![warn(missing_docs)]

pub mod mesh;
mod render;
pub mod surface;

use bevy::asset::uuid_handle;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use prism_bevy_compat::mesh_render::{NoAutomaticBatching, SyncToRenderWorld};
use prism_bevy_compat::render::ShaderBuffer;
use prism_bevy_compat::schedule::RenderApp;
use prism_compute::{
    DrawIndexedIndirectArgs, DrawIndirectArgs, GpuConsumer, GpuStage, IntoPrismRenderSystem,
    PrismComputeSystems, PrismRenderSystemAppExt, RenderSystemRegistry,
};
use prism_gpu::{GpuBuffer, GpuType};
use prism_graph::{Access, GpuResource};

pub use mesh::{GpuMesh, GpuMeshVertex};
pub use render::INSTANCES_SHADER_SOURCE;
pub use surface::{InstancedMaterial, InstancedQuarantined};

/// Handle of the built-in shader (`vertex`/`fragment`) of [`GpuInstanceMaterial`].
pub const INSTANCES_SHADER: Handle<Shader> = uuid_handle!("6a0c2f8e-5b7d-4e41-9d0a-3c8b1f27e9a4");

/// Name (and graph label) of the render system that copies the indirect `instance_count`.
pub const COUNT_COPY_LABEL: &str = "prism_instances::count";

/// Like [`COUNT_COPY_LABEL`], in `BeforePrepass`, for draws with an [`InstancedMaterial`]
/// that enter the prepass or shadows (v0.3.2).
pub const COUNT_COPY_DEPTH_LABEL: &str = "prism_instances::count_depth";

/// Per-instance data convention of the built-in shader (WESL module `bevy_prism::instances`):
/// position in the entity's local space in `xyz`, uniform scale in `w`, and the color (linear,
/// RGBA).
///
/// ```wesl
/// import bevy_prism::instances::InstanceTransform;
/// @group(0) @binding(0) var<storage, read_write> cubes: array<InstanceTransform>;
/// // cubes[i] = InstanceTransform(vec4(pos, 0.5), vec4(1.0, 0.2, 0.1, 1.0));
/// ```
#[derive(GpuType, Clone, Copy, Debug, Default, PartialEq)]
#[gpu(module = "bevy_prism::instances")]
#[repr(C)]
pub struct InstanceTransform {
    /// `xyz` = position (entity local space), `w` = uniform scale.
    pub position_scale: Vec4,
    /// Linear RGBA color (alpha only matters with [`InstanceBlend::Alpha`]/[`InstanceBlend::Additive`]).
    pub color: Vec4,
}

impl InstanceTransform {
    /// Instance at `position` with scale `scale` and color `color`.
    pub fn new(position: Vec3, scale: f32, color: impl Into<LinearRgba>) -> Self {
        let c: LinearRgba = color.into();
        Self {
            position_scale: position.extend(scale),
            color: Vec4::new(c.red, c.green, c.blue, c.alpha),
        }
    }
}

/// Indirect draw argument types accepted by [`GpuInstances::indirect`]: they say where the
/// `instance_count` is (always the second `u32`, byte 4).
///
/// `u32` is for an args buffer written with atomics
/// (`#[storage(read_write, atomic)] args: GpuBuffer<u32>`, with the layout of
/// [`DrawIndirectArgs`] or [`DrawIndexedIndirectArgs`]).
pub trait DrawArgs: GpuType {
    /// Byte of the `instance_count` in the **first** element of the buffer.
    const INSTANCE_COUNT_OFFSET: u64 = 4;
}

impl DrawArgs for DrawIndirectArgs {}
impl DrawArgs for DrawIndexedIndirectArgs {}
impl DrawArgs for u32 {}

/// Where the instance count comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceCount {
    /// Fixed number (decided on the CPU).
    Fixed(u32),
    /// Read on the GPU: the `u32` at `byte_offset` of the `args` buffer, written by a kernel in
    /// the same frame (the graph puts the kernel before the draw).
    Indirect {
        /// The buffer holding the count.
        args: Handle<ShaderBuffer>,
        /// Byte of the `instance_count` (multiple of 4).
        byte_offset: u64,
    },
    /// One list and one count **per view** (v0.3.2): the view in slot `s`
    /// ([`PrismViewSlots`](prism_compute::PrismViewSlots)) draws `counts[s]` instances starting
    /// at `instances[s * capacity]`. See [`GpuInstances::per_view`].
    PerView {
        /// `counts[s]` = instance count of the view in slot `s` (`u32`, atomic in the kernel).
        counts: Handle<ShaderBuffer>,
        /// Instances reserved per slot in the instance buffer.
        capacity: u32,
        /// Which list the shadow views draw.
        shadows: ShadowSlots,
    },
}

/// Which list a shadow view draws in an [`InstanceCount::PerView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShadowSlots {
    /// The shadow's own slot (per-cascade/face culling: a `#[view]` job with
    /// `RunInShadowViews` writes it). Default.
    #[default]
    Own,
    /// The one of the camera that owns the cascade (no culling of its own: only what the camera
    /// sees casts shadows; point/spot shadows, with no owner camera, draw nothing).
    Camera,
}

/// Draws the entity's [`Mesh3d`] once per instance of a [`GpuBuffer<T>`], with a fixed or
/// indirect count (see the [module](crate)).
///
/// Requires `NoFrustumCulling` and `NoAutomaticBatching` (inserted automatically). The material
/// is the entity's [`GpuInstanceMaterial`] (or the default one, if missing).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(NoFrustumCulling, NoAutomaticBatching)]
pub struct GpuInstances {
    instances: Handle<ShaderBuffer>,
    count: InstanceCount,
    instance_type: &'static str,
    /// Bytes per instance (to bound the slots of [`InstanceCount::PerView`]).
    instance_size: u64,
}

impl GpuInstances {
    /// `n` instances read from `buffer` (`instances[0..n]`).
    pub fn count<T: GpuType>(buffer: &GpuBuffer<T>, n: u32) -> Self {
        Self {
            instances: buffer.handle().clone(),
            count: InstanceCount::Fixed(n),
            instance_type: std::any::type_name::<T>(),
            instance_size: size_of::<T>() as u64,
        }
    }

    /// Instances read from `buffer`, with the count decided on the GPU: the `instance_count` of
    /// `args` (the first element), written by a kernel in the same frame.
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_compute::prelude::*;
    /// # use prism_gpu::prelude::*;
    /// # use prism_instances::prelude::*;
    /// # fn f(mut gpu: GpuAssets, visible: GpuBuffer<InstanceTransform>) {
    /// let args = gpu.indirect_buffer(vec![0u32; 5]); // DrawIndexedIndirectArgs as u32 (atomics)
    /// let draw = GpuInstances::indirect(&visible, &args);
    /// # }
    /// ```
    pub fn indirect<T: GpuType, A: DrawArgs>(buffer: &GpuBuffer<T>, args: &GpuBuffer<A>) -> Self {
        Self::indirect_at(buffer, args, A::INSTANCE_COUNT_OFFSET)
    }

    /// Like [`indirect`](Self::indirect), with the count in any `u32` of `count_buffer`
    /// (`byte_offset` a multiple of 4), e.g. an atomic counter (`byte_offset = 0`).
    ///
    /// # Panics
    ///
    /// If `byte_offset` is not a multiple of 4.
    pub fn indirect_at<T: GpuType, A: GpuType>(
        buffer: &GpuBuffer<T>,
        count_buffer: &GpuBuffer<A>,
        byte_offset: u64,
    ) -> Self {
        assert!(
            byte_offset.is_multiple_of(4),
            "GpuInstances::indirect_at: byte_offset ({byte_offset}) must be a multiple of 4"
        );
        Self {
            instances: buffer.handle().clone(),
            count: InstanceCount::Indirect {
                args: count_buffer.handle().clone(),
                byte_offset,
            },
            instance_type: std::any::type_name::<T>(),
            instance_size: size_of::<T>() as u64,
        }
    }

    /// One instance list **per view** (v0.3.2, prism-aov.26): the view in slot `s` (cameras,
    /// shadow cascades and point/spot light faces; see
    /// [`PrismViewSlots`](prism_compute::PrismViewSlots)) draws `counts[s]` instances starting at
    /// `buffer[s * capacity]`. A `#[view]` culling job with `#[view(info)]` writes the list of
    /// slot `info.slot` (and, with `RunInShadowViews`, the shadows' lists too). In `vertex()`,
    /// `VertexInput.instance_index` is the index **into the buffer** (`s * capacity + i`).
    ///
    /// Slots beyond `buffer.len() / capacity` do not draw (warning in the log). Requires wgpu's
    /// `INDIRECT_FIRST_INSTANCE` feature (Metal, Vulkan and DX12 have it).
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_compute::prelude::*;
    /// # use prism_gpu::prelude::*;
    /// # use prism_instances::prelude::*;
    /// # fn f(mut gpu: GpuAssets, all: GpuBuffer<InstanceTransform>) {
    /// const SLOTS: u32 = 5; // 1 camera + 4 cascades
    /// const CAP: u32 = 100_000;
    /// let visible = gpu.buffer_uninit::<InstanceTransform>(u64::from(SLOTS * CAP));
    /// let counts = gpu.buffer(vec![0u32; SLOTS as usize]);
    /// let draw = GpuInstances::per_view(&visible, &counts, CAP);
    /// # }
    /// ```
    pub fn per_view<T: GpuType>(
        buffer: &GpuBuffer<T>,
        counts: &GpuBuffer<u32>,
        capacity: u32,
    ) -> Self {
        Self {
            instances: buffer.handle().clone(),
            count: InstanceCount::PerView {
                counts: counts.handle().clone(),
                capacity: capacity.max(1),
                shadows: ShadowSlots::Own,
            },
            instance_type: std::any::type_name::<T>(),
            instance_size: size_of::<T>() as u64,
        }
    }

    /// With [`InstanceCount::PerView`], picks the list of the shadow views (default
    /// [`ShadowSlots::Own`]). No effect in the other modes.
    pub fn with_shadow_slots(mut self, shadows: ShadowSlots) -> Self {
        if let InstanceCount::PerView { shadows: s, .. } = &mut self.count {
            *s = shadows;
        }
        self
    }

    /// Changes the fixed count (or switches to a fixed one).
    pub fn set_count(&mut self, n: u32) {
        self.count = InstanceCount::Fixed(n);
    }

    /// The instance buffer.
    pub fn instances(&self) -> AssetId<ShaderBuffer> {
        self.instances.id()
    }

    /// Where the count comes from.
    pub fn instance_count(&self) -> &InstanceCount {
        &self.count
    }

    /// Name of the instances' type `T`.
    pub fn instance_type(&self) -> &'static str {
        self.instance_type
    }

    /// The equivalent [`GpuConsumer`] (inserted automatically by the plugin).
    pub fn consumer(&self) -> GpuConsumer {
        self.consumer_at(GpuStage::AfterPrepass)
    }

    /// The [`GpuConsumer`] at stage `stage` (`BeforePrepass` when the instances enter the
    /// prepass or shadows).
    pub fn consumer_at(&self, stage: GpuStage) -> GpuConsumer {
        let mut c = GpuConsumer::new(stage).reads(GpuResource::Buffer(self.instances.id()));
        if let Some(id) = self.count_buffer() {
            c = c.reads(GpuResource::Buffer(id));
        }
        c
    }

    /// The buffer of the indirect count (or of the per-view counts).
    pub fn count_buffer(&self) -> Option<AssetId<ShaderBuffer>> {
        match &self.count {
            InstanceCount::Fixed(_) => None,
            InstanceCount::Indirect { args, .. } => Some(args.id()),
            InstanceCount::PerView { counts, .. } => Some(counts.id()),
        }
    }

    /// Bytes per instance.
    pub fn instance_size(&self) -> u64 {
        self.instance_size
    }
}

/// Lighting of the built-in material.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(Default)]
pub enum InstanceLighting {
    /// The instance color, unlit (useful for checking pixels).
    Unlit,
    /// Lambert with a fixed directional light (scene lights are not used in Phase 2).
    Lambert {
        /// Direction the light travels in (world space).
        direction: Vec3,
        /// Ambient light fraction (`0..=1`).
        ambient: f32,
    },
}

impl Default for InstanceLighting {
    fn default() -> Self {
        Self::Lambert {
            direction: Vec3::new(-0.4, -1.0, -0.3),
            ambient: 0.3,
        }
    }
}

/// Color blending of the built-in material.
///
/// With [`Alpha`](Self::Alpha) or [`Additive`](Self::Additive) the draw tests depth but does
/// **not** write it, and instances are drawn in buffer order (instance 0 first). For correct
/// transparency, sort the buffer back to front (e.g. with `prism_std`'s `RadixSort` on view
/// depth, as in the `particles` example).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Reflect)]
#[reflect(Default)]
pub enum InstanceBlend {
    /// Opaque (default): no blending, writes depth; the color's alpha is ignored.
    #[default]
    Opaque,
    /// Classic alpha blending (`src * a + dst * (1 - a)`), with the instance color's alpha.
    Alpha,
    /// Additive (`src * a + dst`): glow, order-independent.
    Additive,
}

/// Built-in material of the instanced draw (Phase 2). Optional: without it, the default.
#[derive(Component, Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(Component, Default)]
pub struct GpuInstanceMaterial {
    /// Lighting.
    pub lighting: InstanceLighting,
    /// Custom shader (entry points `vertex`/`fragment`, same bindings contract as the built-in
    /// shader, see the [module](crate)); `None` = [`INSTANCES_SHADER`]. With a custom shader,
    /// the instances' type `T` is free.
    pub shader: Option<Handle<Shader>>,
    /// Color blending (default: opaque).
    pub blend: InstanceBlend,
}

impl GpuInstanceMaterial {
    /// Unlit.
    pub fn unlit() -> Self {
        Self {
            lighting: InstanceLighting::Unlit,
            ..default()
        }
    }

    /// With a custom shader.
    pub fn with_shader(shader: Handle<Shader>) -> Self {
        Self {
            shader: Some(shader),
            ..default()
        }
    }

    /// Changes the color blending (see [`InstanceBlend`]).
    pub fn with_blend(mut self, blend: InstanceBlend) -> Self {
        self.blend = blend;
        self
    }
}

/// Instanced drawing plugin. Add it after `PrismComputePlugin` (`bevy_prism::PrismPlugins`
/// already includes it).
pub struct PrismInstancesPlugin;

impl Plugin for PrismInstancesPlugin {
    fn build(&self, app: &mut App) {
        // What a scene or an editor holds (`registry.schema`, prism-az1.100).
        app.register_type::<GpuInstanceMaterial>()
            .register_type::<InstanceLighting>()
            .register_type::<InstanceBlend>();
        if app.world().contains_resource::<Assets<Shader>>() {
            use prism_gpu::GpuTypeAppExt;
            app.register_gpu_type::<InstanceTransform>();
            app.register_gpu_type::<GpuMeshVertex>();
            let shader =
                Shader::from_wgsl(INSTANCES_SHADER_SOURCE, "prism_instances/instances.wgsl");
            let _ = app
                .world_mut()
                .resource_mut::<Assets<Shader>>()
                .insert(INSTANCES_SHADER.id(), shader);
        }
        app.add_message::<prism_material::RestoreQuarantined>()
            .add_message::<prism_material::MaterialFixed>()
            .add_systems(
                Update,
                (surface::quarantine_instanced, surface::restore_instanced).chain(),
            )
            .register_required_components::<GpuInstances, SyncToRenderWorld>()
            .add_observer(remove_consumer)
            .add_systems(
                PostUpdate,
                (sync_consumers, sync_count_copy, mesh::sync_mesh_copy)
                    .before(PrismComputeSystems::Graph),
            )
            .add_prism_render_system(
                render::copy_instance_counts
                    .gpu_label(COUNT_COPY_LABEL)
                    .gpu_stage(GpuStage::AfterPrepass),
            )
            .add_prism_render_system(
                render::copy_depth_instance_counts
                    .gpu_label(COUNT_COPY_DEPTH_LABEL)
                    .gpu_stage(GpuStage::BeforePrepass)
                    .in_shadow_views(),
            )
            .add_prism_render_system(mesh::mesh_copy_system());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<mesh::ExtractedGpuMeshes>()
                .add_systems(
                    prism_bevy_compat::schedule::ExtractSchedule,
                    mesh::extract_gpu_meshes,
                );
            render::build_render_app(render_app);
            if render_app
                .world()
                .contains_resource::<prism_bevy_compat::mesh_render::DrawFunctions<
                    prism_bevy_compat::mesh_render::Transparent3d,
                >>()
            {
                surface::build_render_app(render_app);
            }
        }
    }
}

type ConsumerItem<'a> = (
    Entity,
    &'a GpuInstances,
    Option<&'a InstancedMaterial>,
    Option<&'a GpuConsumer>,
);

type ConsumerChanged = Or<(Changed<GpuInstances>, Changed<InstancedMaterial>)>;

/// Keeps the [`GpuConsumer`] of each [`GpuInstances`] up to date.
fn sync_consumers(mut commands: Commands, q: Query<ConsumerItem, ConsumerChanged>) {
    for (e, inst, material, current) in &q {
        let stage = if material.is_some_and(InstancedMaterial::depth_passes) {
            GpuStage::BeforePrepass
        } else {
            GpuStage::AfterPrepass
        };
        let c = inst.consumer_at(stage);
        if current != Some(&c) {
            commands.entity(e).insert(c);
        }
    }
}

fn remove_consumer(remove: On<Remove<GpuInstances>>, mut commands: Commands) {
    if let Ok(mut e) = commands.get_entity(remove.entity) {
        e.try_remove::<GpuConsumer>();
    }
}

/// The count copy systems read the indirect count buffers of their draws (for the graph) and
/// only run if there is any: `count_depth` (`BeforePrepass`) for those with an
/// [`InstancedMaterial`] that enter the prepass/shadows, `count` (`AfterPrepass`) for the rest.
fn sync_count_copy(
    q: Query<(&GpuInstances, Option<&InstancedMaterial>)>,
    registry: Option<ResMut<RenderSystemRegistry>>,
) {
    let Some(mut registry) = registry else { return };
    let mut late: Vec<(GpuResource, Access)> = Vec::new();
    let mut early: Vec<(GpuResource, Access)> = Vec::new();
    for (inst, material) in &q {
        let Some(id) = inst.count_buffer() else {
            continue;
        };
        let list = if material.is_some_and(InstancedMaterial::depth_passes) {
            &mut early
        } else {
            &mut late
        };
        let r = (GpuResource::Buffer(id), Access::Read);
        if !list.contains(&r) {
            list.push(r);
        }
    }
    for (label, reads) in [(COUNT_COPY_LABEL, late), (COUNT_COPY_DEPTH_LABEL, early)] {
        let Some(desc) = registry.get_mut(label) else {
            continue;
        };
        let enabled = !reads.is_empty();
        if desc.accesses != reads || desc.enabled != enabled {
            desc.accesses = reads;
            desc.enabled = enabled;
        }
    }
}

/// Public API.
pub mod prelude {
    pub use crate::{
        DrawArgs, GpuInstanceMaterial, GpuInstances, GpuMesh, GpuMeshVertex, InstanceBlend,
        InstanceCount, InstanceLighting, InstanceTransform, InstancedMaterial,
        PrismInstancesPlugin, ShadowSlots,
    };
}
