//! `bevy_pbr`/`bevy_render` types used by surface materials (Phase 3) and the WESL sources that
//! know the internals of Bevy 0.20.1's PBR (`docs/phase-3-design.md` §1, §3).
//!
//! - Reexports: [`Material`], [`MaterialPipeline`], [`MaterialPipelineKey`], [`MeshPipelineKey`],
//!   [`StandardMaterialFlags`], [`MaterialPlugin`], [`OpaqueRendererMethod`],
//!   `GpuComponentArray*`, [`ShaderBuffer`], [`AsBindGroup`] and friends. Only this crate may
//!   name them from Bevy (`tests/boundary.rs`).
//! - [`COMPAT_WESL`]: the `bevy_prism::compat` module (`surface_input`, `pbr_input_from_surface`,
//!   `surface_world_normal`, `time()`), the only WESL that imports `bevy_pbr`.
//! - [`templates`]: the vertex/fragment/prepass templates, with `{{…}}` markers that
//!   `prism_material::codegen` fills in.

pub use bevy::material::{AlphaMode, OpaqueRendererMethod};
pub use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::mesh::{Mesh, MeshAttributeCompressionFlags};
pub use bevy::pbr::{
    DefaultOpaqueRendererMethod, Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin,
    MeshPipelineKey, StandardMaterialFlags,
};
pub use bevy::render::gpu_component_array_buffer::{
    GpuComponentArray, GpuComponentArrayBuffer, GpuComponentArrayBufferPlugin,
};
pub use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupLayout, BindGroupLayoutEntry,
    BindlessDescriptor, BindlessSlabResourceLimit, BlendComponent, BlendFactor, BlendOperation,
    BlendState, CompareFunction, DepthBiasState, DepthStencilState, Face, RenderPipelineDescriptor,
    ShaderType, SpecializedMeshPipelineError, StencilState, TextureFormat,
};
pub use bevy::render::renderer::RenderDevice;
pub use bevy::render::storage::ShaderBuffer;
pub use bevy::shader::{ShaderDefVal, ShaderRef};

/// WESL path of the compatibility module.
pub const COMPAT_MODULE: &str = "bevy_prism::compat";

/// WESL source of `bevy_prism::compat` (`Surface` → `PbrInput` mapping).
pub const COMPAT_WESL: &str = include_str!("wesl/compat.wesl");

/// WESL path of the `bevy_prism::scene` module (minimal part: scene depth).
pub const SCENE_MODULE: &str = "bevy_prism::scene";

/// WESL source of `bevy_prism::scene` (`scene_depth_linear`, `fragment_depth_linear`,
/// `has_scene_depth`; uses the depth from Bevy's prepass).
pub const SCENE_WESL: &str = include_str!("wesl/scene.wesl");

/// The `.nodes.ron` sidecar of `bevy_prism::scene` (the helpers that are not nodes of the shader
/// graph).
pub const SCENE_NODES: &str = include_str!("wesl/scene.nodes.ron");

/// The `.nodes.ron` sidecar of `bevy_prism::light_std`.
pub const LIGHT_STD_NODES: &str = include_str!("wesl/light_std.nodes.ron");

/// WESL path of the lighting helpers (`bevy_prism::light_std`, Phase 5 §2.2).
pub const LIGHT_STD_MODULE: &str = "bevy_prism::light_std";

/// WESL source of `bevy_prism::light_std`: `standard`, `standard_diffuse`, `standard_ambient`,
/// `lambert`, `half_lambert`, `specular_ggx`, `fresnel_schlick` over the types of the
/// `bevy_prism::light@1` contract (Bevy 0.20.1's PBR underneath).
pub const LIGHT_STD_WESL: &str = include_str!("wesl/light_std.wesl");

/// Per-pass templates (text with markers; see `prism_material::codegen`).
///
/// Markers: `{{MATERIAL_NAME}}`, `{{USER_MODULE}}` (WESL path of the user's module, for
/// example `package::materials::rock`), `{{GEN_MODULE}}` (`prism_generated::rock`, which must
/// export `params.flags: u32` and `params.alpha_cutoff: f32`), `{{HAS_VERTEX_HOOK}}` and the
/// `{{#VERTEX_HOOK}}…{{/VERTEX_HOOK}}` / `{{^VERTEX_HOOK}}…{{/VERTEX_HOOK}}` sections.
///
/// Custom lighting (light@1): `{{#CUSTOM_LIGHT}}`/`{{^CUSTOM_LIGHT}}` sections in the fragment,
/// the `{{CUSTOM_LIGHTING}}` marker (the text of [`LIGHT`](templates::LIGHT)) and, inside it,
/// `{{LIGHT_FN}}`/`{{AMBIENT_FN}}` (full WESL paths of the functions).
///
/// User varyings (`struct Varyings`): `{{PRISM_IO}}` (the filled-in [`IO`](templates::IO), or
/// empty), `{{VERTEX_OUTPUT}}` (`PrismVertexOutput` or `VertexOutput`), `{{FRAGMENT_INPUT}}`
/// (`pin: PrismVertexOutput` or `in: VertexOutput`), `{{VARYINGS_DECL}}`/`{{VARYINGS_PTR}}`
/// (and the motion-vector `_PREV_` ones), `{{VARYINGS_PACK}}`, `{{VARYINGS_UNPACK}}` (defines
/// `in` and `vary`), `{{VARYINGS_ARG}}` and, in `IO`, `{{VARYINGS_FIELDS}}`.
pub mod templates {
    /// Single vertex shader (main pass, prepass, deferred and shadows).
    pub const VERTEX: &str = include_str!("wesl/templates/vertex.wesl.in");
    /// Fragment shader of the main pass (forward/OIT) and the G-buffer (deferred).
    pub const FRAGMENT: &str = include_str!("wesl/templates/fragment.wesl.in");
    /// Fragment shader of the prepass and shadows.
    pub const PREPASS: &str = include_str!("wesl/templates/prepass.wesl.in");
    /// `PrismVertexOutput` (Bevy's fields at the same locations + varyings from location 10 on)
    /// and `prism_to_vertex_output`, inserted into all three templates when there are
    /// `Varyings`.
    pub const IO: &str = include_str!("wesl/templates/io.wesl.in");
    /// `fn custom_lighting(p: PbrInput, s: Surface) -> vec4<f32>` (light@1, Phase 5 §2.3):
    /// inserted into [`FRAGMENT`] (`{{CUSTOM_LIGHTING}}` marker, `{{#CUSTOM_LIGHT}}` section) of
    /// `Custom`/`Toon`/`Foliage`/`Cloth` materials; calls `{{LIGHT_FN}}` per light and
    /// `{{AMBIENT_FN}}` once.
    pub const LIGHT: &str = include_str!("wesl/templates/light.wesl.in");
}

/// In the depth-only prepass and in shadows (`PREPASS_PIPELINE` without
/// `NORMAL_PREPASS_OR_DEFERRED_PREPASS`) Bevy's `Vertex` doesn't carry the normal. Adds
/// `Mesh::ATTRIBUTE_NORMAL` at location 3 of the vertex buffer (if the mesh has normals) and the
/// `PRISM_PREPASS_NORMALS` (+ `PRISM_PREPASS_NORMALS_COMPRESSED`) defs, so the `vertex()` hook
/// gets the real normal in those passes (`docs/phase-3-design.md` §3.3). Returns `true` if it
/// added them.
pub fn add_prepass_normal_attribute(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    let defs = &descriptor.vertex.shader_defs;
    if !has_def(defs, "PREPASS_PIPELINE")
        || has_def(defs, "NORMAL_PREPASS_OR_DEFERRED_PREPASS")
        || !layout.0.contains(Mesh::ATTRIBUTE_NORMAL)
    {
        return Ok(false);
    }
    let Some(buffer) = descriptor.vertex.buffers.first_mut() else {
        return Ok(false);
    };
    if buffer.attributes.iter().any(|a| a.shader_location == 3) {
        return Ok(false);
    }
    // Same interleaved buffer: the layout of a single attribute carries the right offset.
    let single = layout
        .0
        .get_layout(&[Mesh::ATTRIBUTE_NORMAL.at_shader_location(3)])?;
    buffer.attributes.extend(single.attributes);
    let compressed = layout
        .0
        .get_attribute_compression()
        .contains(MeshAttributeCompressionFlags::COMPRESS_NORMAL);
    let defs = &mut descriptor.vertex.shader_defs;
    defs.push("PRISM_PREPASS_NORMALS".into());
    if compressed {
        defs.push("PRISM_PREPASS_NORMALS_COMPRESSED".into());
    }
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.push("PRISM_PREPASS_NORMALS".into());
    }
    Ok(true)
}

/// A per-stage counted resource in a render pipeline's layout (R5, prism-aov.28 and
/// prism-aov.38).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutStorageBuffer {
    /// `@group`.
    pub group: u32,
    /// `@binding`.
    pub binding: u32,
    /// Label of the bind group layout (`mesh_view_layout`, `<name>_material`, ...).
    pub layout: String,
    /// How many it counts (binding arrays count each element).
    pub count: u32,
}

/// Kind of resource that wgpu limits per stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutResourceKind {
    /// Storage buffer.
    StorageBuffer,
    /// Storage texture.
    StorageTexture,
    /// Uniform buffer.
    UniformBuffer,
}

/// The `kind` resources of `descriptor`'s layout visible in the vertex and fragment stages
/// (`(vertex, fragment)`). This is what wgpu sums against `max_*_per_shader_stage` when creating
/// the pipeline layout.
pub fn layout_resources_per_stage(
    descriptor: &RenderPipelineDescriptor,
    kind: LayoutResourceKind,
) -> (Vec<LayoutStorageBuffer>, Vec<LayoutStorageBuffer>) {
    use bevy::render::render_resource::{BindingType, BufferBindingType, ShaderStages};
    let (mut vertex, mut fragment) = (Vec::new(), Vec::new());
    for (group, layout) in descriptor.layout.iter().enumerate() {
        for e in &layout.entries {
            let this = match e.ty {
                BindingType::Buffer {
                    ty: BufferBindingType::Storage { .. },
                    ..
                } => LayoutResourceKind::StorageBuffer,
                BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    ..
                } => LayoutResourceKind::UniformBuffer,
                BindingType::StorageTexture { .. } => LayoutResourceKind::StorageTexture,
                _ => continue,
            };
            if this != kind {
                continue;
            }
            let b = LayoutStorageBuffer {
                group: group as u32,
                binding: e.binding,
                layout: layout.label.to_string(),
                count: e.count.map_or(1, |c| c.get()),
            };
            if e.visibility.contains(ShaderStages::VERTEX) {
                vertex.push(b.clone());
            }
            if e.visibility.contains(ShaderStages::FRAGMENT) {
                fragment.push(b);
            }
        }
    }
    (vertex, fragment)
}

/// Storage buffers of `descriptor`'s layout visible in the vertex and fragment stages
/// (`(vertex, fragment)`); see [`layout_resources_per_stage`].
pub fn storage_buffers_per_stage(
    descriptor: &RenderPipelineDescriptor,
) -> (Vec<LayoutStorageBuffer>, Vec<LayoutStorageBuffer>) {
    layout_resources_per_stage(descriptor, LayoutResourceKind::StorageBuffer)
}

/// Is the boolean shader def present in `defs`?
pub fn has_def(defs: &[ShaderDefVal], name: &str) -> bool {
    defs.iter()
        .any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == name))
}

/// Batch counts of the `Opaque3d` phase in the render world, summed over views (to check that
/// entities with the same material and the same mesh end up in a single batch; prism-aov.13).
///
/// In Bevy 0.20.1 the phase is "binned": each multidraw *batch set* is **one** draw call
/// (indirect multi-draw, one entry per mesh), each "batchable" bin is one instanced draw and
/// each "unbatchable" entity is its own draw. The internals of each batch set are `pub(crate)`;
/// what can be counted from outside is here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhaseBatches {
    /// Views with the phase.
    pub views: usize,
    /// Multidraw batch sets (one multi-draw each).
    pub multidraw_batch_sets: usize,
    /// Batchable bins without multidraw (one instanced draw each).
    pub batchable_bins: usize,
    /// Entities in those bins.
    pub batchable_entities: usize,
    /// Entities that don't batch (one draw each).
    pub unbatchable_entities: usize,
}

impl PhaseBatches {
    /// Number of draw calls (a multi-draw counts as one).
    pub fn draw_calls(&self) -> usize {
        self.multidraw_batch_sets + self.batchable_bins + self.unbatchable_entities
    }
}

/// [`PhaseBatches`] of the `Opaque3d` phase (opaque main pass) in `render_world`.
pub fn opaque_3d_batches(render_world: &bevy::prelude::World) -> PhaseBatches {
    use bevy::core_pipeline::core_3d::Opaque3d;
    use bevy::render::render_phase::ViewBinnedRenderPhases;
    let mut out = PhaseBatches::default();
    let Some(phases) = render_world.get_resource::<ViewBinnedRenderPhases<Opaque3d>>() else {
        return out;
    };
    for phase in phases.0.values() {
        out.views += 1;
        out.multidraw_batch_sets += phase.multidrawable_meshes.len();
        out.batchable_bins += phase.batchable_meshes.len();
        out.batchable_entities += phase
            .batchable_meshes
            .values()
            .map(|b| b.entities().len())
            .sum::<usize>();
        out.unbatchable_entities += phase
            .unbatchable_meshes
            .values()
            .map(|u| u.entities.len())
            .sum::<usize>();
    }
    out
}
