//! Material de referência **escrito à mão** (sem derive; o derive é a leva 2) sobre os templates
//! do `prism_bevy_compat`, comparado com o `StandardMaterial` equivalente na mesma cena
//! (`docs/phase-3-design.md` §6.2: teste diferencial + controle que tem de falhar + golden de
//! arquivo). Um binário só para os beads prism-aov.4 (forward), .5 (prepass/sombra/masked),
//! .6 (deferred) e .7 (OIT).
//!
//! O que o derive vai gerar está aqui à mão: o uniform `RefParams` (+ `flags`/`alpha_cutoff`
//! ocultos), o módulo `prism_generated::ref_mat`, o `impl Material` (shaders gerados,
//! `alpha_mode`, `opaque_render_method`, `specialize`).

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use prism_bevy_compat::material::{
    AsBindGroup, Face, Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin,
    MeshVertexBufferLayoutRef, OpaqueRendererMethod, RenderPipelineDescriptor, ShaderRef,
    ShaderType, SpecializedMeshPipelineError, StandardMaterialFlags,
};
use prism_material::PrismMaterialPlugin;
use prism_material::codegen::{SurfaceShaders, SurfaceTemplateSpec, SurfaceTemplatesAppExt};
use prism_material::specialize::{SurfaceRenderState, specialize_surface};
use prism_shader::GeneratedModulesAppExt;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
    row_materials,
};

// ---------------------------------------------------------------------------
// O que o derive geraria
// ---------------------------------------------------------------------------

/// `prism_generated::ref_mat` (o derive geraria a partir dos `#[param]`).
const GEN_MODULE: &str = "// GERADO (à mão no teste) — prism_generated::ref_mat
struct RefParams {
    base_color: vec4<f32>,
    emissive: vec4<f32>,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    mode: u32,
    alpha_cutoff: f32,
    flags: u32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: RefParams;
";

const USER_ASSET: &str = "materials/ref_surface.wesl";

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct RefParams {
    base_color: Vec4,
    emissive: Vec4,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    mode: u32,
    alpha_cutoff: f32,
    flags: u32,
}

impl RefParams {
    /// Os parâmetros de um `StandardMaterial` (+ `mode` do módulo do usuário).
    fn from_standard(m: &StandardMaterial, mode: u32) -> Self {
        let mut flags = StandardMaterialFlags::empty();
        if m.fog_enabled {
            flags |= StandardMaterialFlags::FOG_ENABLED;
        }
        if m.double_sided {
            flags |= StandardMaterialFlags::DOUBLE_SIDED;
        }
        if m.unlit {
            flags |= StandardMaterialFlags::UNLIT;
        }
        let mut alpha_cutoff = 0.5;
        flags |= match m.alpha_mode {
            AlphaMode::Opaque => StandardMaterialFlags::ALPHA_MODE_OPAQUE,
            AlphaMode::Mask(c) => {
                alpha_cutoff = c;
                StandardMaterialFlags::ALPHA_MODE_MASK
            }
            AlphaMode::Blend => StandardMaterialFlags::ALPHA_MODE_BLEND,
            AlphaMode::Premultiplied => StandardMaterialFlags::ALPHA_MODE_PREMULTIPLIED,
            AlphaMode::Add => StandardMaterialFlags::ALPHA_MODE_ADD,
            AlphaMode::Multiply => StandardMaterialFlags::ALPHA_MODE_MULTIPLY,
            AlphaMode::AlphaToCoverage => StandardMaterialFlags::ALPHA_MODE_ALPHA_TO_COVERAGE,
        };
        Self {
            base_color: LinearRgba::from(m.base_color).to_vec4(),
            emissive: m.emissive.to_vec4(),
            metallic: m.metallic,
            roughness: m.perceptual_roughness,
            reflectance: m.reflectance,
            mode,
            alpha_cutoff,
            flags: flags.bits(),
        }
    }
}

/// Chave de pipeline (o derive põe aqui cull, depth bias e `#[variant]`s).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RefKey {
    state: SurfaceRenderState,
}

/// Material de referência (sem hook de vértice).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(RefKey)]
struct RefMat {
    #[uniform(0)]
    params: RefParams,
    alpha_mode: AlphaMode,
    render_method: OpaqueRendererMethod,
    cull: Option<Face>,
}

impl From<&RefMat> for RefKey {
    fn from(m: &RefMat) -> Self {
        RefKey {
            state: SurfaceRenderState {
                cull: m.cull,
                depth_bias: 0,
                ..Default::default()
            },
        }
    }
}

impl RefMat {
    fn from_standard(m: &StandardMaterial, mode: u32) -> Self {
        Self {
            params: RefParams::from_standard(m, mode),
            alpha_mode: m.alpha_mode,
            render_method: OpaqueRendererMethod::Auto,
            cull: m.cull_mode,
        }
    }
}

/// O `impl Material` que o derive geraria, para um material de nome `$name`.
macro_rules! surface_material_impl {
    ($ty:ty, $name:literal) => {
        impl Material for $ty {
            fn vertex_shader() -> ShaderRef {
                SurfaceShaders::of($name).vertex.into()
            }
            fn fragment_shader() -> ShaderRef {
                SurfaceShaders::of($name).fragment.into()
            }
            fn prepass_vertex_shader() -> ShaderRef {
                SurfaceShaders::of($name).vertex.into()
            }
            fn prepass_fragment_shader() -> ShaderRef {
                SurfaceShaders::of($name).prepass.into()
            }
            fn deferred_vertex_shader() -> ShaderRef {
                SurfaceShaders::of($name).vertex.into()
            }
            fn deferred_fragment_shader() -> ShaderRef {
                SurfaceShaders::of($name).fragment.into()
            }
            fn alpha_mode(&self) -> AlphaMode {
                self.alpha_mode
            }
            fn opaque_render_method(&self) -> OpaqueRendererMethod {
                self.render_method
            }
            fn specialize(
                _pipeline: &MaterialPipeline,
                descriptor: &mut RenderPipelineDescriptor,
                _layout: &MeshVertexBufferLayoutRef,
                key: MaterialPipelineKey<Self>,
            ) -> Result<(), SpecializedMeshPipelineError> {
                specialize_surface(descriptor, key.mesh_key, key.bind_group_data.state);
                Ok(())
            }
        }
    };
}

surface_material_impl!(RefMat, "ref_mat");

/// O mesmo material, mas com o hook `vertex()` do usuário ligado (identidade via
/// `default_vertex`): prova o caminho do `VertexInput` do template.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(RefKey)]
struct RefMatHook {
    #[uniform(0)]
    params: RefParams,
    alpha_mode: AlphaMode,
    render_method: OpaqueRendererMethod,
    cull: Option<Face>,
}

impl From<&RefMatHook> for RefKey {
    fn from(m: &RefMatHook) -> Self {
        RefKey {
            state: SurfaceRenderState {
                cull: m.cull,
                depth_bias: 0,
                ..Default::default()
            },
        }
    }
}

surface_material_impl!(RefMatHook, "ref_mat_hook");

/// Registra os plugins, o módulo gerado e os templates (o que `add_surface_material` fará).
fn setup(gpu: &mut GpuTestContext) {
    let app = gpu.app();
    app.add_plugins((
        PrismMaterialPlugin,
        MaterialPlugin::<RefMat>::default(),
        MaterialPlugin::<RefMatHook>::default(),
    ))
    .register_wesl_module("prism_generated::ref_mat", GEN_MODULE)
    .add_surface_templates(&SurfaceTemplateSpec::new("ref_mat", USER_ASSET));
    let mut hook = SurfaceTemplateSpec::new("ref_mat_hook", USER_ASSET).with_vertex_hook(true);
    hook.gen_module = "prism_generated::ref_mat".into();
    app.add_surface_templates(&hook);
}

// ---------------------------------------------------------------------------
// Cenas
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    /// `StandardMaterial` (referência).
    Std,
    /// Surface material de referência.
    Prism,
    /// Surface material com hook `vertex()`.
    PrismHook,
    /// Prism sem projetar sombra: TEM de diferir da referência.
    Control,
    /// Prism forçado a forward (para comparar com o deferred).
    PrismForward,
}

/// Três esferas (`row_materials`) com `variant`. `masked` usa o xadrez (textura no Std, `mode 1`
/// no Prism).
fn render(
    gpu: &mut GpuTestContext,
    scene: PreviewScene,
    settings: &PreviewSettings,
    variant: Variant,
    alpha_mode: AlphaMode,
    alpha: f32,
    masked: bool,
) -> Rgba8Image {
    gpu.render_preview_with(scene, settings, |world, anchors| {
        let tex = masked.then(|| anchors.checker.clone());
        let mode = u32::from(masked);
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(alpha_mode, alpha, tex))
        {
            let mesh = Mesh3d(anchors.sphere.clone());
            match variant {
                Variant::Std => {
                    let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                    world.spawn((mesh, MeshMaterial3d(h), *t));
                }
                Variant::Prism | Variant::Control | Variant::PrismForward => {
                    let mut mat = RefMat::from_standard(&m, mode);
                    if variant == Variant::PrismForward {
                        mat.render_method = OpaqueRendererMethod::Forward;
                    }
                    let h = world.resource_mut::<Assets<RefMat>>().add(mat);
                    let mut e = world.spawn((mesh, MeshMaterial3d(h), *t));
                    if variant == Variant::Control {
                        e.insert(NotShadowCaster);
                    }
                }
                Variant::PrismHook => {
                    let r = RefMat::from_standard(&m, mode);
                    let h = world.resource_mut::<Assets<RefMatHook>>().add(RefMatHook {
                        params: r.params,
                        alpha_mode: r.alpha_mode,
                        render_method: r.render_method,
                        cull: r.cull,
                    });
                    world.spawn((mesh, MeshMaterial3d(h), *t));
                }
            }
        }
    })
}

fn opaque(gpu: &mut GpuTestContext, s: &PreviewSettings, v: Variant) -> Rgba8Image {
    render(
        gpu,
        PreviewScene::SpheresRow,
        s,
        v,
        AlphaMode::Opaque,
        1.0,
        false,
    )
}

// ---------------------------------------------------------------------------
// prism-aov.4 — forward
// ---------------------------------------------------------------------------

/// Forward sem prepass: Prism = Standard; o controle sem sombra difere; golden de arquivo.
#[prism_test]
fn forward_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings::default();
    let std = opaque(gpu, &s, Variant::Std);
    let prism = opaque(gpu, &s, Variant::Prism);
    gpu.assert_images_match("forward", &std, &prism, Tolerance::PRISM_VS_STANDARD);
    let control = opaque(gpu, &s, Variant::Control);
    gpu.assert_images_differ("forward_control", &std, &control);
    gpu.assert_golden("prism_forward", &prism, Tolerance::GOLDEN_FILE);
}

/// Forward com MSAA 4x.
#[prism_test]
fn forward_msaa_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        msaa: Msaa::Sample4,
        ..default()
    };
    let std = opaque(gpu, &s, Variant::Std);
    let prism = opaque(gpu, &s, Variant::Prism);
    gpu.assert_images_match("forward_msaa4", &std, &prism, Tolerance::PRISM_VS_STANDARD);
}

/// O caminho do hook `vertex()` (VertexInput → default_vertex) = sem hook = Standard.
#[prism_test]
fn vertex_hook_identity_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..default()
    };
    let std = opaque(gpu, &s, Variant::Std);
    let hook = opaque(gpu, &s, Variant::PrismHook);
    gpu.assert_images_match(
        "vertex_hook_identity",
        &std,
        &hook,
        Tolerance::PRISM_VS_STANDARD,
    );
}

// ---------------------------------------------------------------------------
// prism-aov.5 — prepass e sombras
// ---------------------------------------------------------------------------

/// Opaco com depth + normal prepass + SSAO (o main pass lê a normal escrita pelo prepass do
/// Prism) e com motion vectors.
#[prism_test]
fn prepass_ssao_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        prepass: PrepassSet {
            motion_vector: true,
            ..PrepassSet::DEPTH_NORMAL_SSAO
        },
        ..default()
    };
    let std = opaque(gpu, &s, Variant::Std);
    let prism = opaque(gpu, &s, Variant::Prism);
    gpu.assert_images_match("prepass_ssao", &std, &prism, Tolerance::PRISM_VS_STANDARD);
    let control = opaque(gpu, &s, Variant::Control);
    gpu.assert_images_differ("prepass_ssao_control", &std, &control);
    gpu.assert_golden("prism_prepass_ssao", &prism, Tolerance::GOLDEN_FILE);
}

/// Masked (xadrez): o discard roda no main pass, no prepass e nas sombras (o chão recebe a
/// sombra furada); sem prepass na câmera, só as sombras usam o template de prepass.
#[prism_test]
fn masked_shadows_match_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mask = AlphaMode::Mask(0.5);
    let s = PreviewSettings::default();
    let std = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Std,
        mask,
        1.0,
        true,
    );
    let prism = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Prism,
        mask,
        1.0,
        true,
    );
    gpu.assert_images_match("masked_shadows", &std, &prism, Tolerance::PRISM_VS_STANDARD);
    // Controle: o mesmo material opaco (sem máscara) tem de diferir.
    let solid = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Prism,
        mask,
        1.0,
        false,
    );
    gpu.assert_images_differ("masked_control", &std, &solid);
    gpu.assert_golden("prism_masked_shadows", &prism, Tolerance::GOLDEN_FILE);
}

/// Masked com depth + normal prepass + SSAO.
#[prism_test]
fn masked_prepass_ssao_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mask = AlphaMode::Mask(0.5);
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..default()
    };
    let std = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Std,
        mask,
        1.0,
        true,
    );
    let prism = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Prism,
        mask,
        1.0,
        true,
    );
    gpu.assert_images_match(
        "masked_prepass_ssao",
        &std,
        &prism,
        Tolerance::PRISM_VS_STANDARD,
    );
    gpu.assert_golden("prism_masked_prepass_ssao", &prism, Tolerance::GOLDEN_FILE);
}

// ---------------------------------------------------------------------------
// prism-aov.6 — deferred
// ---------------------------------------------------------------------------

/// Deferred Prism = deferred Standard (≤ 1/255); Prism forward vs Prism deferred na mesma
/// câmera dentro de `Outliers(8, 0,5 %)` (quantização do G-buffer).
#[prism_test]
fn deferred_matches_standard_and_forward(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        deferred: true,
        ..default()
    };
    let std = opaque(gpu, &s, Variant::Std);
    let prism = opaque(gpu, &s, Variant::Prism);
    gpu.assert_images_match(
        "deferred",
        &std,
        &prism,
        Tolerance::PRISM_VS_STANDARD_DEFERRED,
    );
    let control = opaque(gpu, &s, Variant::Control);
    gpu.assert_images_differ("deferred_control", &std, &control);
    let forward = opaque(gpu, &s, Variant::PrismForward);
    gpu.assert_images_match(
        "deferred_vs_forward",
        &forward,
        &prism,
        Tolerance::FORWARD_VS_DEFERRED,
    );
    gpu.assert_golden("prism_deferred", &prism, Tolerance::GOLDEN_FILE);
}

/// Deferred com material masked (o fragment de G-buffer faz o discard).
#[prism_test]
fn deferred_masked_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mask = AlphaMode::Mask(0.5);
    let s = PreviewSettings {
        deferred: true,
        ..default()
    };
    let std = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Std,
        mask,
        1.0,
        true,
    );
    let prism = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Prism,
        mask,
        1.0,
        true,
    );
    gpu.assert_images_match(
        "deferred_masked",
        &std,
        &prism,
        Tolerance::PRISM_VS_STANDARD_DEFERRED,
    );
}

// ---------------------------------------------------------------------------
// prism-aov.7 — OIT
// ---------------------------------------------------------------------------

fn oit_settings() -> PreviewSettings {
    PreviewSettings {
        oit: true,
        ..default()
    }
}

/// Três esferas transparentes sobrepostas com OIT, em `Blend` e em `Premultiplied`.
#[prism_test]
fn oit_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = oit_settings();
    for (label, mode) in [
        ("oit_blend", AlphaMode::Blend),
        ("oit_premultiplied", AlphaMode::Premultiplied),
        ("oit_add", AlphaMode::Add),
    ] {
        let std = render(
            gpu,
            PreviewScene::OitStack,
            &s,
            Variant::Std,
            mode,
            0.55,
            false,
        );
        let prism = render(
            gpu,
            PreviewScene::OitStack,
            &s,
            Variant::Prism,
            mode,
            0.55,
            false,
        );
        gpu.assert_images_match(label, &std, &prism, Tolerance::PRISM_VS_STANDARD);
        gpu.assert_golden(&format!("prism_{label}"), &prism, Tolerance::GOLDEN_FILE);
    }
    // Controle: outra opacidade tem de diferir.
    let std = render(
        gpu,
        PreviewScene::OitStack,
        &s,
        Variant::Std,
        AlphaMode::Blend,
        0.55,
        false,
    );
    let thin = render(
        gpu,
        PreviewScene::OitStack,
        &s,
        Variant::Prism,
        AlphaMode::Blend,
        0.25,
        false,
    );
    gpu.assert_images_differ("oit_control", &std, &thin);
    // Controle do caminho OIT: o Prism SEM OIT (transparência ordenada) difere do Standard com
    // OIT; logo, a igualdade acima passou pelo `oit_draw` do template.
    let sorted = PreviewSettings::default();
    let prism_sorted = render(
        gpu,
        PreviewScene::OitStack,
        &sorted,
        Variant::Prism,
        AlphaMode::Blend,
        0.55,
        false,
    );
    gpu.assert_images_differ("oit_vs_sorted_control", &std, &prism_sorted);
}

/// Blend e Premultiplied misturados na mesma cena com OIT (as camadas se intercalam).
#[prism_test]
fn oit_mixed_modes_match_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = oit_settings();
    let modes = [AlphaMode::Blend, AlphaMode::Premultiplied, AlphaMode::Blend];
    let mut imgs = Vec::new();
    for prism in [false, true] {
        imgs.push(
            gpu.render_preview_with(PreviewScene::OitStack, &s, |world, anchors| {
                for (i, t) in anchors.transforms.iter().enumerate() {
                    let m = row_materials(modes[i], 0.55, None)[i].clone();
                    let mesh = Mesh3d(anchors.sphere.clone());
                    if prism {
                        let h = world
                            .resource_mut::<Assets<RefMat>>()
                            .add(RefMat::from_standard(&m, 0));
                        world.spawn((mesh, MeshMaterial3d(h), *t));
                    } else {
                        let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                        world.spawn((mesh, MeshMaterial3d(h), *t));
                    }
                }
            }),
        );
    }
    gpu.assert_images_match(
        "oit_mixed",
        &imgs[0],
        &imgs[1],
        Tolerance::PRISM_VS_STANDARD,
    );
}
