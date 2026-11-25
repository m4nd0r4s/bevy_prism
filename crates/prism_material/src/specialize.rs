//! `Material::specialize` comum dos surface materials (`docs/fase-3-design.md` §3.6).
//!
//! O prepass e as sombras do Bevy usam `PrimitiveState::default()` (sem cull; A3) e chamam o
//! `specialize` do material; só o `StandardMaterial` põe o `cull_mode` em todos os passes. Um
//! surface material tem de fazer o mesmo, senão um material masked mostra as faces de trás pelos
//! buracos e as sombras mudam.
//!
//! Ordem de [`specialize_surface_material`] (§3.6): (1) defs `PRISM_*` do pass; (2) defs
//! `STANDARD_MATERIAL_*` das features; (3) defs dos `#[variant]`, `HAS_*` e globals (vindos da
//! chave); (4) `cull_mode`; (5) `depth_stencil` (escrita, comparação, bias); (6) layout de vértice:
//! `ATTRIBUTE_NORMAL` no prepass só-de-profundidade e nas sombras ([`prepass_normals`]). O hook do
//! usuário roda depois, no código gerado.

use prism_bevy_compat::material::{
    CompareFunction, Face, MeshPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor,
    ShaderDefVal, SpecializedMeshPipelineError, add_prepass_normal_attribute, has_def,
};

use crate::material::SurfaceMaterialInfo;

/// Estado de render por material que muda o pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SurfaceRenderState {
    /// Face descartada (`None` = sem cull).
    pub cull: Option<Face>,
    /// `DepthBiasState::constant` (o `depth_bias` do `StandardMaterial`).
    pub depth_bias: i32,
    /// `false` desliga a escrita de profundidade (o Bevy já a desliga nos transparentes).
    pub depth_write: bool,
    /// Substitui a comparação de profundidade (`Some(Always)` com `depth_test = false`).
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

/// Acrescenta `defs` ao vertex e ao fragment.
pub fn push_defs(descriptor: &mut RenderPipelineDescriptor, defs: &[ShaderDefVal]) {
    descriptor.vertex.shader_defs.extend(defs.iter().cloned());
    if let Some(f) = descriptor.fragment.as_mut() {
        f.shader_defs.extend(defs.iter().cloned());
    }
}

/// Aplica a `descriptor`, em qualquer pass: os defs `PRISM_*` (vertex e fragment), o
/// `cull_mode` (invertido com `MeshPipelineKey::INVERT_CULLING`, como o `StandardMaterial`) e o
/// `depth_stencil` de `state`.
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

/// Defs `STANDARD_MATERIAL_*` das features de `info` (só no fragment, como o
/// `StandardMaterial`). A transmissão especular só vale com `VIEW_TRANSMISSION_TEXTURE`; com ela,
/// o `LOAD_PREPASS_NORMALS` sai (`pbr_material.rs`).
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
    // Como o `StandardMaterial`: este def não depende da textura de transmissão da view.
    if f.subsurface || f.transmission {
        defs.push("STANDARD_MATERIAL_DIFFUSE_OR_SPECULAR_TRANSMISSION".into());
    }
}

/// Passo (6): no prepass só-de-profundidade e nas sombras, acrescenta a normal da mesh ao layout
/// de vértice (def `PRISM_PREPASS_NORMALS`), para o hook `vertex()` receber a normal real em
/// todos os passes (§3.3). Feito **sempre**, com ou sem hook: o hook é detectado quando o módulo
/// do usuário carrega, e o Bevy recompila um pipeline que já existe com o descriptor antigo
/// quando o shader muda (sem chamar o `specialize` de novo). Custo: um atributo a mais lido nas
/// sombras.
pub fn prepass_normals(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<(), SpecializedMeshPipelineError> {
    add_prepass_normal_attribute(descriptor, layout).map(|_| ())
}

/// O `specialize` gerado por `#[derive(SurfaceMaterial)]`: [`specialize_surface`] +
/// [`feature_defs`] + `extra` (defs dos `#[variant]`, `HAS_*` e globals) no vertex e no
/// fragment + [`prepass_normals`].
pub fn specialize_surface_material(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    mesh_key: MeshPipelineKey,
    state: SurfaceRenderState,
    info: &SurfaceMaterialInfo,
    extra: &[ShaderDefVal],
) -> Result<(), SpecializedMeshPipelineError> {
    specialize_surface(descriptor, mesh_key, state);
    feature_defs(descriptor, mesh_key, info);
    push_defs(descriptor, extra);
    prepass_normals(descriptor, layout)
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
        // INVERT_CULLING troca a face; o padrão não mexe na escrita/comparação.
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
