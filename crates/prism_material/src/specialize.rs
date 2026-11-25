//! `Material::specialize` comum dos surface materials (`docs/fase-3-design.md` §3.6).
//!
//! O prepass e as sombras do Bevy usam `PrimitiveState::default()` (sem cull; A3) e chamam o
//! `specialize` do material; só o `StandardMaterial` põe o `cull_mode` em todos os passes. Um
//! surface material tem de fazer o mesmo, senão um material masked mostra as faces de trás pelos
//! buracos e as sombras mudam.

use prism_bevy_compat::material::{
    Face, MeshPipelineKey, RenderPipelineDescriptor, ShaderDefVal, has_def,
};

/// Estado de render por material que muda o pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceRenderState {
    /// Face descartada (`None` = sem cull).
    pub cull: Option<Face>,
    /// `DepthBiasState::constant` (o `depth_bias` do `StandardMaterial`).
    pub depth_bias: i32,
}

impl Default for SurfaceRenderState {
    fn default() -> Self {
        Self {
            cull: Some(Face::Back),
            depth_bias: 0,
        }
    }
}

/// Defs `PRISM_*` do pass (contrato §2.3) presentes nos defs do vertex de `descriptor`.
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

/// Aplica a `descriptor`, em qualquer pass: os defs `PRISM_*` (vertex e fragment), o
/// `cull_mode` (invertido com `MeshPipelineKey::INVERT_CULLING`, como o `StandardMaterial`) e o
/// `depth_bias`.
pub fn specialize_surface(
    descriptor: &mut RenderPipelineDescriptor,
    mesh_key: MeshPipelineKey,
    state: SurfaceRenderState,
) {
    let defs = pass_defs(descriptor);
    descriptor.vertex.shader_defs.extend(defs.iter().cloned());
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.extend(defs);
    }
    let invert = mesh_key.contains(MeshPipelineKey::INVERT_CULLING);
    descriptor.primitive.cull_mode = match (state.cull, invert) {
        (None, _) => None,
        (Some(face), false) => Some(face),
        (Some(Face::Back), true) => Some(Face::Front),
        (Some(Face::Front), true) => Some(Face::Back),
    };
    if let Some(ds) = descriptor.depth_stencil.as_mut() {
        ds.bias.constant = state.depth_bias;
    }
}
