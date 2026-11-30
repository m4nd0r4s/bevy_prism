//! Shared `Material::specialize` of the surface materials (`docs/phase-3-design.md` §3.6).
//!
//! Bevy's prepass and shadows use `PrimitiveState::default()` (no culling; A3) and call the
//! material's `specialize`; only `StandardMaterial` sets `cull_mode` in every pass. A surface
//! material has to do the same, otherwise a masked material shows its back faces through the
//! holes and the shadows change.
//!
//! Order of [`specialize_surface_material`] (§3.6): (1) the pass's `PRISM_*` defs; (2) the
//! features' `STANDARD_MATERIAL_*` defs; (3) the `#[variant]`, `HAS_*` and globals defs (from the
//! key); (4) `cull_mode`; (5) `depth_stencil` (write, compare, bias); (6) vertex layout:
//! `ATTRIBUTE_NORMAL` in the depth-only prepass and in shadows ([`prepass_normals`]). The user
//! hook runs afterwards, in the generated code.

use prism_bevy_compat::material::{
    BlendComponent, BlendFactor, BlendOperation, BlendState, CompareFunction, Face,
    MeshPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor, ShaderDefVal,
    SpecializedMeshPipelineError, add_prepass_normal_attribute, has_def,
};

use crate::material::SurfaceMaterialInfo;

/// Per-material render state that changes the pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceRenderState {
    /// Culled face (`None` = no culling).
    pub cull: Option<Face>,
    /// `DepthBiasState::constant` (the `StandardMaterial`'s `depth_bias`).
    pub depth_bias: i32,
    /// `false` turns off depth writes (Bevy already turns them off for transparent objects).
    pub depth_write: bool,
    /// Overrides the depth comparison (`Some(Always)` with `depth_test = false`).
    pub depth_compare: Option<CompareFunction>,
}

impl Default for SurfaceRenderState {
    fn default() -> Self {
        Self {
            cull: Some(Face::Back),
            depth_bias: 0,
            depth_write: true,
            depth_compare: None,
        }
    }
}

/// The pass's `PRISM_*` defs (contract §2.3) present in the vertex defs of `descriptor`.
pub fn pass_defs(descriptor: &RenderPipelineDescriptor) -> Vec<ShaderDefVal> {
    let vdefs = &descriptor.vertex.shader_defs;
    let mut out = Vec::new();
    if has_def(vdefs, "DEFERRED_PREPASS") {
        out.push(ShaderDefVal::from("PRISM_DEFERRED"));
    } else if has_def(vdefs, "PREPASS_PIPELINE") {
        out.push(ShaderDefVal::from("PRISM_PREPASS"));
    } else {
        out.push(ShaderDefVal::from("PRISM_FORWARD"));
    }
    if descriptor
        .fragment
        .as_ref()
        .is_some_and(|f| has_def(&f.shader_defs, "MATERIAL_OIT_ENABLED"))
    {
        out.push(ShaderDefVal::from("PRISM_OIT"));
    }
    out
}

/// Appends `defs` to the vertex and fragment.
pub fn push_defs(descriptor: &mut RenderPipelineDescriptor, defs: &[ShaderDefVal]) {
    descriptor.vertex.shader_defs.extend(defs.iter().cloned());
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.extend(defs.iter().cloned());
    }
}

/// Applies to `descriptor`, in any pass: the `PRISM_*` defs (vertex and fragment), the
/// `cull_mode` (inverted with `MeshPipelineKey::INVERT_CULLING`, like `StandardMaterial`) and the
/// `depth_stencil` of `state`.
pub fn specialize_surface(
    descriptor: &mut RenderPipelineDescriptor,
    mesh_key: MeshPipelineKey,
    state: SurfaceRenderState,
) {
    let defs = pass_defs(descriptor);
    push_defs(descriptor, &defs);
    let invert = mesh_key.contains(MeshPipelineKey::INVERT_CULLING);
    descriptor.primitive.cull_mode = match (state.cull, invert) {
        (None, _) => None,
        (Some(face), false) => Some(face),
        (Some(Face::Back), true) => Some(Face::Front),
        (Some(Face::Front), true) => Some(Face::Back),
    };
    if let Some(ds) = descriptor.depth_stencil.as_mut() {
        ds.bias.constant = state.depth_bias;
        if !state.depth_write {
            ds.depth_write_enabled = Some(false);
        }
        if let Some(c) = state.depth_compare {
            ds.depth_compare = Some(c);
        }
    }
}

/// `STANDARD_MATERIAL_*` defs for the features of `info` (fragment only, like
/// `StandardMaterial`). Specular transmission only applies with `VIEW_TRANSMISSION_TEXTURE`; with
/// it, `LOAD_PREPASS_NORMALS` is removed (`pbr_material.rs`).
pub fn feature_defs(
    descriptor: &mut RenderPipelineDescriptor,
    mesh_key: MeshPipelineKey,
    info: &SurfaceMaterialInfo,
) {
    let f = info.features;
    let Some(frag) = descriptor.fragment.as_mut() else {
        return;
    };
    let specular = f.transmission && mesh_key.contains(MeshPipelineKey::VIEW_TRANSMISSION_TEXTURE);
    let defs = &mut frag.shader_defs;
    if f.clearcoat {
        defs.push("STANDARD_MATERIAL_CLEARCOAT".into());
    }
    if f.anisotropy {
        defs.push("STANDARD_MATERIAL_ANISOTROPY".into());
    }
    if f.subsurface {
        defs.push("STANDARD_MATERIAL_DIFFUSE_TRANSMISSION".into());
    }
    if specular {
        defs.push("STANDARD_MATERIAL_SPECULAR_TRANSMISSION".into());
        defs.retain(|d| d != &ShaderDefVal::from("LOAD_PREPASS_NORMALS"));
    }
    // Like `StandardMaterial`: this def does not depend on the view's transmission texture.
    if f.subsurface || f.transmission {
        defs.push("STANDARD_MATERIAL_DIFFUSE_OR_SPECULAR_TRANSMISSION".into());
    }
}

/// Step (6): in the depth-only prepass and in shadows, adds the mesh normal to the vertex layout
/// (def `PRISM_PREPASS_NORMALS`), so the `vertex()` hook receives the real normal in every pass
/// (§3.3). Done **always**, with or without a hook: the hook is detected when the user module
/// loads, and Bevy recompiles an existing pipeline with the old descriptor when the shader
/// changes (without calling `specialize` again). Cost: one extra attribute read in shadows.
pub fn prepass_normals(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<(), SpecializedMeshPipelineError> {
    add_prepass_normal_attribute(descriptor, layout).map(|_| ())
}

/// The `specialize` generated by `#[derive(SurfaceMaterial)]`: the [`pipeline_label`] label +
/// [`specialize_surface`] +
/// [`feature_defs`] + `extra` (the `#[variant]`, `HAS_*` and globals defs) in the vertex and
/// fragment + [`prepass_normals`].
pub fn specialize_surface_material(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    mesh_key: MeshPipelineKey,
    state: SurfaceRenderState,
    info: &SurfaceMaterialInfo,
    extra: &[ShaderDefVal],
) -> Result<(), SpecializedMeshPipelineError> {
    descriptor.label = Some(pipeline_label(info.name, descriptor).into());
    specialize_surface(descriptor, mesh_key, state);
    feature_defs(descriptor, mesh_key, info);
    push_defs(descriptor, extra);
    prepass_normals(descriptor, layout)
}

/// Debug variant (`docs/phase-4-design.md` §4.1, only with the `debug` feature and the variant
/// on): in the fragment of the main pass and of the deferred G-buffer, the `PRISM_DEBUG*` defs
/// from [`prism_debug::material_defs`]. The vertex, prepass and shadows do not change (binding
/// 127 is fragment-only and `bevy_prism::debug` is a no-op there). In `Overdraw` mode, the main
/// pass accumulates (additive blend) and does not test depth.
pub fn specialize_debug(
    descriptor: &mut RenderPipelineDescriptor,
    debug: &prism_debug::DebugKey,
    material: &str,
    variant: u32,
) {
    if !debug.is_on() {
        return;
    }
    let vdefs = &descriptor.vertex.shader_defs;
    let main = !has_def(vdefs, "PREPASS_PIPELINE");
    let deferred = has_def(vdefs, "DEFERRED_PREPASS");
    if !main && !deferred {
        return;
    }
    apply_debug(
        descriptor,
        prism_debug::MATERIAL_DEBUG_GROUP,
        debug,
        material,
        variant,
        main,
    );
}

/// The debug variant of a 2D material or sprite (`2d` feature, prism-0cz.42): the same fragment
/// defs as [`specialize_debug`], with the debug buffer in the 2D material group
/// ([`prism_debug::MATERIAL_2D_DEBUG_GROUP`]). Every 2D pipeline is a main pass, so there is no
/// prepass/deferred filter. Call it **after** the user's `specialize` hook (the `Complexity`
/// table is keyed by the fragment defs).
pub fn specialize_debug_2d(
    descriptor: &mut RenderPipelineDescriptor,
    debug: &prism_debug::DebugKey,
    material: &str,
    variant: u32,
) {
    if !debug.is_on() {
        return;
    }
    apply_debug(
        descriptor,
        prism_debug::MATERIAL_2D_DEBUG_GROUP,
        debug,
        material,
        variant,
        true,
    );
}

/// Shared by [`specialize_debug`] and [`specialize_debug_2d`]: adds the `PRISM_DEBUG*` defs to
/// the fragment (`main`: the main pass, which also gets the `Complexity` size and the `Overdraw`
/// blend and depth state).
fn apply_debug(
    descriptor: &mut RenderPipelineDescriptor,
    group: u32,
    debug: &prism_debug::DebugKey,
    material: &str,
    variant: u32,
    main: bool,
) {
    let Some(frag) = descriptor.fragment.as_mut() else {
        return;
    };
    // `Complexity` mode (prism-sjr.30): the measured WGSL size of this variant, keyed by the
    // defs before the `PRISM_DEBUG*` ones (the same ones the main world sees in the descriptor).
    let complexity = (main && debug.view() == prism_debug::DebugView::Complexity).then(|| {
        let key = prism_debug::complexity::key(prism_debug::name_id(material), &frag.shader_defs);
        prism_debug::complexity::kb(prism_debug::complexity::bytes(key))
    });
    frag.shader_defs.extend(prism_debug::material_defs_in(
        group, debug, material, variant,
    ));
    if let Some(kb) = complexity {
        for d in frag.shader_defs.iter_mut() {
            if let ShaderDefVal::UInt(n, v) = d
                && n == prism_debug::complexity::DEF
            {
                *v = kb;
            }
        }
    }
    if main && debug.view() == prism_debug::DebugView::Overdraw {
        let add = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        for t in frag.targets.iter_mut().flatten() {
            t.blend = Some(BlendState {
                color: add,
                alpha: add,
            });
        }
        if let Some(ds) = descriptor.depth_stencil.as_mut() {
            ds.depth_compare = Some(CompareFunction::Always);
            ds.depth_write_enabled = Some(false);
        }
    }
}

/// Variant id (`VariantId` mode and inspector records): 32-bit hash of the key.
pub fn variant_id<K: std::hash::Hash>(key: &K) -> u32 {
    use std::hash::BuildHasher;
    let v = bevy::platform::hash::FixedHasher.hash_one(key);
    ((v >> 32) as u32 ^ v as u32).max(1)
}

/// Label of surface material pipelines: `prism_material_<name>_<pass>` (`main`, `prepass`
/// (includes shadows) or `deferred`), for the per-prefix pipeline counter
/// (`docs/phase-4-design.md` §6.2) and GPU error attribution (§4.6).
pub fn pipeline_label(name: &str, descriptor: &RenderPipelineDescriptor) -> String {
    let vdefs = &descriptor.vertex.shader_defs;
    let pass = if has_def(vdefs, "DEFERRED_PREPASS") {
        "deferred"
    } else if has_def(vdefs, "PREPASS_PIPELINE") {
        "prepass"
    } else {
        "main"
    };
    format!("prism_material_{name}_{pass}")
}

/// Shader that does not compile, put in place of the shaders of a pipeline that exceeds the
/// storage buffer limit (R5): Bevy's `PipelineCache` marks the pipeline as an error (without
/// reaching wgpu, which would crash the app) and the full message goes to the log.
pub const STORAGE_LIMIT_SHADER_SOURCE: &str = "\
// Prism: this pipeline exceeds the per-stage storage buffer limit (R5).
// The list of bindings is in the log (`error[prism::binding]`) and in
// `prism_material::specialize::storage_limit_reports()`.
@vertex
fn vertex() -> @builtin(position) vec4<f32> {
    return prism_storage_buffer_limit_exceeded_see_log;
}
@fragment
fn fragment() -> @location(0) vec4<f32> {
    return prism_storage_buffer_limit_exceeded_see_log;
}
";

/// Stable handle of [`STORAGE_LIMIT_SHADER_SOURCE`] (registered by `PrismMaterialPlugin`).
pub fn storage_limit_shader() -> bevy::prelude::Handle<bevy::prelude::Shader> {
    bevy::prelude::Handle::Uuid(
        bevy::asset::uuid::Uuid::from_u128(0x5052_4953_4d5f_5235_0000_0000_0000_0001),
        std::marker::PhantomData,
    )
}

static STORAGE_LIMIT_REPORTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Messages of the surface material pipelines rejected for exceeding the per-stage storage
/// buffer limit (one per material/stage/set of bindings), in the order they appeared. They also
/// go to the log.
pub fn storage_limit_reports() -> Vec<String> {
    STORAGE_LIMIT_REPORTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// R5 (prism-aov.28, prism-aov.38): counts, per stage (vertex/fragment), the storage buffers,
/// storage textures and uniform buffers of the full `descriptor` (Bevy's groups + the
/// material's: `#[storage]`, `#[storage_texture]`, `#[uniform]`/params, instances and globals)
/// and compares them with [`prism_gpu::capabilities::stage_limit`]. Above a limit, it records
/// the list (log + [`storage_limit_reports`]) and swaps the shaders for
/// [`storage_limit_shader`], so the pipeline fails in the `PipelineCache` instead of in wgpu.
/// Called by the generated `specialize`, after [`specialize_surface_material`].
pub fn check_stage_limits<M: crate::material::SurfaceMaterial>(
    descriptor: &mut RenderPipelineDescriptor,
) {
    use crate::material::MaterialBindingKind;
    use prism_bevy_compat::material::LayoutResourceKind;
    use prism_gpu::capabilities::StageResource;
    let pass = if has_def(&descriptor.vertex.shader_defs, "PREPASS_PIPELINE") {
        "prepass/shadow/deferred"
    } else {
        "main pass"
    };
    let mut exceeded = false;
    for kind in StageResource::ALL {
        let Some(limit) = prism_gpu::capabilities::stage_limit(kind) else {
            continue;
        };
        let layout_kind = match kind {
            StageResource::StorageBuffers => LayoutResourceKind::StorageBuffer,
            StageResource::StorageTextures => LayoutResourceKind::StorageTexture,
            StageResource::UniformBuffers => LayoutResourceKind::UniformBuffer,
        };
        let (vertex, fragment) =
            prism_bevy_compat::material::layout_resources_per_stage(descriptor, layout_kind);
        let mut names: Vec<(u32, String)> = M::bindings()
            .into_iter()
            .filter(|b| match kind {
                StageResource::StorageBuffers => b.kind == MaterialBindingKind::StorageRead,
                StageResource::StorageTextures => {
                    matches!(b.kind, MaterialBindingKind::StorageTexture { .. })
                }
                StageResource::UniformBuffers => b.kind == MaterialBindingKind::Uniform,
            })
            .map(|b| (b.binding, b.name))
            .collect();
        if kind == StageResource::StorageBuffers {
            names.push((
                prism_debug::MATERIAL_DEBUG_BINDING,
                "debug (feature `debug`)".to_string(),
            ));
            names.extend(M::globals().into_iter().enumerate().map(|(i, g)| {
                (
                    crate::GLOBALS_FIRST_BINDING + i as u32,
                    format!("globals {g}"),
                )
            }));
        }
        let describe = |list: &[prism_bevy_compat::material::LayoutStorageBuffer]| {
            let mut out = Vec::new();
            for b in list {
                let what = if b.group == crate::MATERIAL_BIND_GROUP {
                    match names.iter().find(|(n, _)| *n == b.binding) {
                        Some((_, name)) => format!("`{name}` (material `{}`)", M::NAME),
                        None => format!("material `{}`", M::NAME),
                    }
                } else {
                    format!("Bevy (`{}`)", b.layout)
                };
                for _ in 0..b.count {
                    out.push(format!(
                        "@group({}) @binding({}): {what}",
                        b.group, b.binding
                    ));
                }
            }
            out
        };
        for (stage, list) in [("vertex", &vertex), ("fragment", &fragment)] {
            let lines = describe(list);
            if let Some(msg) = prism_gpu::capabilities::stage_limit_message(
                &format!("surface material `{}` ({pass})", M::NAME),
                stage,
                kind,
                &lines,
                limit,
            ) {
                // R5 with the debug binding (`docs/phase-4-design.md` §4.1).
                let msg = if lines.iter().any(|l| l.contains("feature `debug`")) {
                    format!(
                        "{msg}\n  = help: turn off the `debug` feature or reduce the `#[storage]` \
                         fields (the debug buffer takes one fragment storage buffer)"
                    )
                } else {
                    msg
                };
                exceeded = true;
                let mut reports = STORAGE_LIMIT_REPORTS
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if !reports.contains(&msg) {
                    bevy::log::error!("error[prism::binding]: {msg}");
                    reports.push(msg);
                }
            }
        }
    }
    if exceeded {
        let shader = storage_limit_shader();
        descriptor.vertex.shader = shader.clone();
        descriptor.vertex.entry_point = Some("vertex".into());
        // `vertex.buffers` stays: Bevy's `SpecializedMeshPipelines` indexes `buffers[0]`.
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader = shader;
            f.entry_point = Some("fragment".into());
        }
        // Bind group layouts are created before compilation: without them, nothing reaches wgpu.
        descriptor.layout.clear();
    }
}

/// Old name of [`check_stage_limits`] (which now also counts storage textures and uniform
/// buffers).
pub fn check_storage_buffer_limit<M: crate::material::SurfaceMaterial>(
    descriptor: &mut RenderPipelineDescriptor,
) {
    check_stage_limits::<M>(descriptor);
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_bevy_compat::material::{
        DepthBiasState, DepthStencilState, StencilState, TextureFormat,
    };

    fn descriptor() -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::GreaterEqual),
                stencil: StencilState::default(),
                bias: DepthBiasState::default(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn render_state_reaches_the_descriptor() {
        let mut d = descriptor();
        let state = SurfaceRenderState {
            cull: Some(Face::Front),
            depth_bias: 7,
            depth_write: false,
            depth_compare: Some(CompareFunction::Always),
        };
        specialize_surface(&mut d, MeshPipelineKey::empty(), state);
        let ds = d.depth_stencil.as_ref().unwrap();
        assert_eq!(ds.bias.constant, 7);
        assert_eq!(ds.depth_write_enabled, Some(false));
        assert_eq!(ds.depth_compare, Some(CompareFunction::Always));
        assert_eq!(d.primitive.cull_mode, Some(Face::Front));
        assert!(has_def(&d.vertex.shader_defs, "PRISM_FORWARD"));
        // INVERT_CULLING flips the face; the default leaves write/compare untouched.
        let mut d = descriptor();
        specialize_surface(
            &mut d,
            MeshPipelineKey::INVERT_CULLING,
            SurfaceRenderState::default(),
        );
        let ds = d.depth_stencil.as_ref().unwrap();
        assert_eq!(d.primitive.cull_mode, Some(Face::Front));
        assert_eq!(ds.depth_write_enabled, Some(true));
        assert_eq!(ds.depth_compare, Some(CompareFunction::GreaterEqual));
    }
}
