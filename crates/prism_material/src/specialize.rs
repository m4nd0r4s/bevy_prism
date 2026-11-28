//! `Material::specialize` comum dos surface materials (`docs/phase-3-design.md` §3.6).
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
    BlendComponent, BlendFactor, BlendOperation, BlendState, CompareFunction, Face,
    MeshPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor, ShaderDefVal,
    SpecializedMeshPipelineError, add_prepass_normal_attribute, has_def,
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

/// O `specialize` gerado por `#[derive(SurfaceMaterial)]`: o label [`pipeline_label`] +
/// [`specialize_surface`] +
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
    descriptor.label = Some(pipeline_label(info.name, descriptor).into());
    specialize_surface(descriptor, mesh_key, state);
    feature_defs(descriptor, mesh_key, info);
    push_defs(descriptor, extra);
    prepass_normals(descriptor, layout)
}

/// Variante de debug (`docs/phase-4-design.md` §4.1, só com a feature `debug` e a variante
/// ligada): no fragment do main pass e do G-buffer do deferred, os defs `PRISM_DEBUG*` de
/// [`prism_debug::material_defs`]. O vertex, o prepass e as sombras não mudam (o binding 127 é
/// só fragment e lá `bevy_prism::debug` é no-op). No modo `Overdraw`, o main pass soma (blend
/// aditivo) e não testa profundidade.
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
    let Some(frag) = descriptor.fragment.as_mut() else {
        return;
    };
    // Modo `Complexity` (prism-sjr.30): o tamanho medido do WGSL desta variante, pela chave dos
    // defs antes dos `PRISM_DEBUG*` (os mesmos que o main world vê no descritor).
    let complexity = (main && debug.view() == prism_debug::DebugView::Complexity).then(|| {
        let key = prism_debug::complexity::key(prism_debug::name_id(material), &frag.shader_defs);
        prism_debug::complexity::kb(prism_debug::complexity::bytes(key))
    });
    frag.shader_defs
        .extend(prism_debug::material_defs(debug, material, variant));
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

/// Id da variante (modo `VariantId` e registros do inspetor): hash de 32 bits da chave.
pub fn variant_id<K: std::hash::Hash>(key: &K) -> u32 {
    use std::hash::BuildHasher;
    let v = bevy::platform::hash::FixedHasher.hash_one(key);
    ((v >> 32) as u32 ^ v as u32).max(1)
}

/// Label dos pipelines de surface material: `prism_material_<nome>_<pass>` (`main`, `prepass`
/// (inclui as sombras) ou `deferred`), para o contador de pipelines por prefixo
/// (`docs/phase-4-design.md` §6.2) e a atribuição de erros de GPU (§4.6).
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

/// Shader que não compila, posto no lugar dos shaders de um pipeline que passa do limite de
/// storage buffers (R5): o `PipelineCache` do Bevy marca o pipeline como erro (sem chegar ao
/// wgpu, que derrubaria o app) e a mensagem completa sai no log.
pub const STORAGE_LIMIT_SHADER_SOURCE: &str = "\
// Prism: este pipeline passa do limite de storage buffers por estágio (R5).
// A lista dos bindings está no log (`error[prism::binding]`) e em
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

/// Handle estável do [`STORAGE_LIMIT_SHADER_SOURCE`] (registrado pelo `PrismMaterialPlugin`).
pub fn storage_limit_shader() -> bevy::prelude::Handle<bevy::prelude::Shader> {
    bevy::prelude::Handle::Uuid(
        bevy::asset::uuid::Uuid::from_u128(0x5052_4953_4d5f_5235_0000_0000_0000_0001),
        std::marker::PhantomData,
    )
}

static STORAGE_LIMIT_REPORTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Mensagens dos pipelines de surface material recusados por passar do limite de storage
/// buffers por estágio (uma por material/estágio/conjunto de bindings), na ordem em que
/// apareceram. Também saem no log.
pub fn storage_limit_reports() -> Vec<String> {
    STORAGE_LIMIT_REPORTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// R5 (prism-aov.28, prism-aov.38): conta, por estágio (vertex/fragment), os storage buffers,
/// as storage textures e os uniform buffers do `descriptor` completo (grupos do Bevy + o do
/// material: `#[storage]`, `#[storage_texture]`, `#[uniform]`/params, instâncias e globals) e
/// compara com [`prism_gpu::capabilities::stage_limit`]. Acima de um limite, registra a lista
/// (log + [`storage_limit_reports`]) e troca os shaders pelo [`storage_limit_shader`], para o
/// pipeline falhar no `PipelineCache` em vez de no wgpu. Chamado pelo `specialize` gerado,
/// depois de [`specialize_surface_material`].
pub fn check_stage_limits<M: crate::material::SurfaceMaterial>(
    descriptor: &mut RenderPipelineDescriptor,
) {
    use crate::material::MaterialBindingKind;
    use prism_bevy_compat::material::LayoutResourceKind;
    use prism_gpu::capabilities::StageResource;
    let pass = if has_def(&descriptor.vertex.shader_defs, "PREPASS_PIPELINE") {
        "prepass/sombra/deferred"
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
                // R5 com o binding de debug (`docs/phase-4-design.md` §4.1).
                let msg = if lines.iter().any(|l| l.contains("feature `debug`")) {
                    format!(
                        "{msg}\n  = help: desligue a feature `debug` ou reduza os `#[storage]` \
                         (o buffer de debug ocupa um storage buffer do fragment)"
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
        // `vertex.buffers` fica: o `SpecializedMeshPipelines` do Bevy indexa `buffers[0]`.
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader = shader;
            f.entry_point = Some("fragment".into());
        }
        // Os bind group layouts são criados antes da compilação: sem eles, nada chega ao wgpu.
        descriptor.layout.clear();
    }
}

/// Nome antigo de [`check_stage_limits`] (que agora também conta storage textures e uniform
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
