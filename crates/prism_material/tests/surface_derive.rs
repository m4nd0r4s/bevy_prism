//! `#[derive(SurfaceMaterial)]` (prism-aov.8/.9/.10/.12/.14) against `StandardMaterial` and
//! against the goldens of the **hand-written** material (`tests/surface_reference.rs`).
//!
//! - `DerivedRef` is the derived equivalent of the reference's `RefMat` (same params, same
//!   `surface()`): the image must be the SAME as the reference goldens (`Tolerance::Exact`) and
//!   match `StandardMaterial`'s (§6.3).
//! - `DerivedTex`: `#[texture]`, `Option<Handle<Image>>` (`HAS_*`), `#[variant]` and the
//!   `vertex()` hook detected in the user module.
//! - `DerivedUnlit` (`model = Unlit`), `DerivedFront` (`cull = Front`), `DerivedGlobals`
//!   (`globals(Tint)` + `#[storage(read)]`).
//!
//!   cargo test -p prism_material --test surface_derive

use bevy::prelude::*;
use prism_bevy_compat::material::{AsBindGroup, Face};
use prism_gpu::GpuBuffer;
use prism_material::material::{MaterialBindingKind, SurfaceFeatures};
use prism_material::plugin::SurfaceHooks;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
    row_materials,
};

// ---------------------------------------------------------------------------
// Materials
// ---------------------------------------------------------------------------

/// The reference's `RefMat`, now derived: no hand-written `@binding`.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/derived_ref.wesl")]
struct DerivedRef {
    #[param]
    base_color: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    reflectance: f32,
    #[param]
    mode: u32,
    #[blend]
    blend: Blend,
}

impl DerivedRef {
    fn from_standard(m: &StandardMaterial, mode: u32) -> Self {
        Self {
            base_color: LinearRgba::from(m.base_color).to_vec4(),
            emissive: m.emissive.to_vec4(),
            metallic: m.metallic,
            roughness: m.perceptual_roughness,
            reflectance: m.reflectance,
            mode,
            blend: m.alpha_mode.into(),
        }
    }
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/derived_tex.wesl")]
struct DerivedTex {
    #[param]
    base_color: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    reflectance: f32,
    #[texture(srgb)]
    albedo: Handle<Image>,
    #[texture]
    detail: Option<Handle<Image>>,
    #[variant]
    textured: bool,
    #[blend]
    blend: Blend,
    /// No attribute: CPU only.
    #[allow(dead_code)]
    note: &'static str,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/derived_unlit.wesl", model = Unlit)]
struct DerivedUnlit {
    #[param]
    base_color: Vec4,
    #[param]
    emissive: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/derived_front.wesl", cull = Front)]
struct DerivedFront {
    #[param]
    base_color: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    reflectance: f32,
}

#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Tint {
    color: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/derived_globals.wesl", globals(Tint))]
struct DerivedGlobals {
    #[param]
    emissive: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    reflectance: f32,
    #[param]
    index: u32,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
}

/// Only compiles and checks how the attributes are read (no real shader).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(
    shader = "materials/none.wesl",
    name = "all_attrs",
    model = Unlit,
    blend = Masked(0.25),
    cull = None,
    double_sided,
    fog = false,
    depth_write = false,
    depth_test = false,
    depth_bias = 3.0,
    sort_bias = -1.5,
    prepass = false,
    shadows = false,
    oit = false,
    render_method = Forward,
    features(clearcoat, subsurface),
    contract = 1,
    specialize = all_attrs_hook
)]
struct AllAttrs {
    #[param(range = 0.0..=1.0, ui = "slider")]
    amount: f32,
    #[texture(dim = "cube")]
    sky: Handle<Image>,
}

fn all_attrs_hook(
    _p: &prism_bevy_compat::material::MaterialPipeline,
    d: &mut prism_bevy_compat::material::RenderPipelineDescriptor,
    _l: &prism_bevy_compat::material::MeshVertexBufferLayoutRef,
    _k: prism_bevy_compat::material::MaterialPipelineKey<AllAttrs>,
) -> Result<(), prism_bevy_compat::material::SpecializedMeshPipelineError> {
    d.label = Some("all_attrs_hook".into());
    Ok(())
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_surface_material::<DerivedRef>()
        .add_surface_material::<DerivedTex>()
        .add_surface_material::<DerivedUnlit>()
        .add_surface_material::<DerivedFront>()
        .add_surface_material::<DerivedGlobals>();
}

// ---------------------------------------------------------------------------
// What the derive generates (no GPU)
// ---------------------------------------------------------------------------

#[test]
fn generated_module_has_no_manual_bindings() {
    let (module, src) = DerivedTex::generated_module();
    assert_eq!(module, "prism_generated::derived_tex");
    for line in [
        "struct DerivedTexParams {",
        "@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: DerivedTexParams;",
        "@binding(1) var albedo: texture_2d<f32>;",
        "@binding(2) var albedo_sampler: sampler;",
        "@binding(3) var detail: texture_2d<f32>;",
        "@binding(4) var detail_sampler: sampler;",
        "alpha_cutoff: f32,",
        "flags: u32,",
    ] {
        assert!(src.contains(line), "missing `{line}` in:\n{src}");
    }
    let b = DerivedGlobals::bindings();
    assert_eq!(b.last().unwrap().kind, MaterialBindingKind::StorageRead);
    assert_eq!(b.last().unwrap().binding, 1);
    let (_, src) = AllAttrs::generated_module();
    assert!(src.contains("var sky: texture_cube<f32>;"), "{src}");
}

#[test]
fn attributes_become_info() {
    let i = AllAttrs::info();
    assert_eq!(i.name, "all_attrs");
    assert_eq!(i.model, ShadingModel::Unlit);
    assert_eq!(i.blend, Blend::Masked(0.25));
    assert_eq!(i.cull, Cull::None);
    assert!(i.double_sided && !i.fog && !i.depth_write && !i.depth_test);
    assert_eq!((i.depth_bias, i.sort_bias), (3.0, -1.5));
    assert!(!i.prepass && !i.shadows && !i.oit);
    assert_eq!(i.render_method, RenderMethod::Forward);
    assert_eq!(
        i.features,
        SurfaceFeatures {
            clearcoat: true,
            subsurface: true,
            ..default()
        }
    );
    let s = i.render_state();
    assert_eq!(s.cull, None);
    assert_eq!(s.depth_bias, 3);
    assert!(!s.depth_write);
    assert!(s.depth_compare.is_some());
    let d = DerivedRef::info();
    assert_eq!(
        (d.model, d.blend, d.cull),
        (ShadingModel::Lit, Blend::Opaque, Cull::Back)
    );
    assert_eq!(DerivedFront::info().render_state().cull, Some(Face::Front));
}

#[test]
fn variants_and_options_change_the_key() {
    let m = |textured, detail: Option<Handle<Image>>| DerivedTex {
        base_color: Vec4::ONE,
        emissive: Vec4::ZERO,
        metallic: 0.0,
        roughness: 0.5,
        reflectance: 0.5,
        albedo: Handle::default(),
        detail,
        textured,
        blend: Blend::Opaque,
        note: "",
    };
    let a = m(true, None).bind_group_data();
    assert!(
        a == m(true, None).bind_group_data(),
        "same variant → same key (cache)"
    );
    assert!(
        a != m(false, None).bind_group_data(),
        "new variant → new pipeline"
    );
    assert!(
        a != m(true, Some(Handle::default())).bind_group_data(),
        "HAS_DETAIL in the key"
    );
    // The per-instance blend is not part of the key (Bevy already puts it in the mesh key).
    let mut b = m(true, None);
    b.blend = Blend::AlphaBlend;
    assert!(a == b.bind_group_data());
    assert_eq!(SurfaceMaterial::blend(&b), Blend::AlphaBlend);
}

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variant {
    Std,
    Derived,
}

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
                Variant::Derived => {
                    let mat = DerivedRef::from_standard(&m, u32::from(masked));
                    let h = world.resource_mut::<Assets<DerivedRef>>().add(mat);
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

/// Equal to `StandardMaterial` and **bit for bit** equal to the hand-written material's golden.
fn check_against_reference(
    gpu: &mut GpuTestContext,
    label: &str,
    std: &Rgba8Image,
    derived: &Rgba8Image,
    reference_golden: Option<&str>,
) {
    let d = gpu.assert_images_match(label, std, derived, Tolerance::PRISM_VS_STANDARD);
    println!(
        "{label}: derived vs Standard: max {} / 255, mean {:.4}",
        d.max, d.mean
    );
    if let Some(name) = reference_golden
        && let Some(g) = gpu.assert_golden(name, derived, Tolerance::Exact)
    {
        println!(
            "{label}: derived vs reference golden `{name}`: max {} / 255",
            g.max
        );
    }
}

// ---------------------------------------------------------------------------
// prism-aov.8 — derived = hand-written reference = Standard
// ---------------------------------------------------------------------------

#[prism_test]
fn derived_forward_matches_reference(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings::default();
    let std = opaque(gpu, &s, Variant::Std);
    let derived = opaque(gpu, &s, Variant::Derived);
    check_against_reference(
        gpu,
        "derived_forward",
        &std,
        &derived,
        Some("prism_forward"),
    );
    let msaa = PreviewSettings {
        msaa: Msaa::Sample4,
        ..default()
    };
    let std = opaque(gpu, &msaa, Variant::Std);
    let derived = opaque(gpu, &msaa, Variant::Derived);
    check_against_reference(gpu, "derived_msaa4", &std, &derived, None);
}

#[prism_test]
fn derived_prepass_ssao_matches_reference(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        prepass: PrepassSet {
            motion_vector: true,
            ..PrepassSet::DEPTH_NORMAL_SSAO
        },
        ..default()
    };
    let std = opaque(gpu, &s, Variant::Std);
    let derived = opaque(gpu, &s, Variant::Derived);
    check_against_reference(
        gpu,
        "derived_prepass_ssao",
        &std,
        &derived,
        Some("prism_prepass_ssao"),
    );
}

#[prism_test]
fn derived_masked_shadows_match_reference(gpu: &mut GpuTestContext) {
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
    let derived = render(
        gpu,
        PreviewScene::MaskedChecker,
        &s,
        Variant::Derived,
        mask,
        1.0,
        true,
    );
    check_against_reference(
        gpu,
        "derived_masked_shadows",
        &std,
        &derived,
        Some("prism_masked_shadows"),
    );
}

#[prism_test]
fn derived_deferred_matches_reference(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        deferred: true,
        ..default()
    };
    let std = opaque(gpu, &s, Variant::Std);
    let derived = opaque(gpu, &s, Variant::Derived);
    gpu.assert_images_match(
        "derived_deferred",
        &std,
        &derived,
        Tolerance::PRISM_VS_STANDARD_DEFERRED,
    );
    check_against_reference(
        gpu,
        "derived_deferred",
        &std,
        &derived,
        Some("prism_deferred"),
    );
}

#[prism_test]
fn derived_oit_matches_reference(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        oit: true,
        ..default()
    };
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
        let derived = render(
            gpu,
            PreviewScene::OitStack,
            &s,
            Variant::Derived,
            mode,
            0.55,
            false,
        );
        check_against_reference(
            gpu,
            &format!("derived_{label}"),
            &std,
            &derived,
            Some(&format!("prism_{label}")),
        );
    }
}

// ---------------------------------------------------------------------------
// prism-aov.10 — blend and render state
// ---------------------------------------------------------------------------

/// All `Blend` modes (sorted transparency, no OIT; `AlphaToCoverage` with MSAA 4x) = Standard.
#[prism_test]
fn all_blend_modes_match_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let sorted = PreviewSettings::default();
    let msaa = PreviewSettings {
        msaa: Msaa::Sample4,
        ..default()
    };
    let mut images = Vec::new();
    for (label, mode, s) in [
        ("blend_alpha", AlphaMode::Blend, &sorted),
        ("blend_premultiplied", AlphaMode::Premultiplied, &sorted),
        ("blend_add", AlphaMode::Add, &sorted),
        ("blend_multiply", AlphaMode::Multiply, &sorted),
        ("blend_alpha_to_coverage", AlphaMode::AlphaToCoverage, &msaa),
    ] {
        let std = render(
            gpu,
            PreviewScene::OitStack,
            s,
            Variant::Std,
            mode,
            0.55,
            false,
        );
        let derived = render(
            gpu,
            PreviewScene::OitStack,
            s,
            Variant::Derived,
            mode,
            0.55,
            false,
        );
        check_against_reference(gpu, label, &std, &derived, None);
        images.push(derived);
    }
    // Control: the modes produce images that differ from each other.
    gpu.assert_images_differ("blend_alpha_vs_add", &images[0], &images[2]);
    gpu.assert_images_differ("blend_alpha_vs_multiply", &images[0], &images[3]);
}

/// `cull = Front` in every pass = `StandardMaterial { cull_mode: Some(Front) }`.
#[prism_test]
fn cull_front_matches_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..default()
    };
    let mut imgs = Vec::new();
    for derived in [false, true] {
        imgs.push(
            gpu.render_preview_with(PreviewScene::SpheresRow, &s, |world, anchors| {
                for (t, mut m) in
                    anchors
                        .transforms
                        .iter()
                        .zip(row_materials(AlphaMode::Opaque, 1.0, None))
                {
                    let mesh = Mesh3d(anchors.sphere.clone());
                    if derived {
                        let r = DerivedRef::from_standard(&m, 0);
                        let h = world
                            .resource_mut::<Assets<DerivedFront>>()
                            .add(DerivedFront {
                                base_color: r.base_color,
                                emissive: r.emissive,
                                metallic: r.metallic,
                                roughness: r.roughness,
                                reflectance: r.reflectance,
                            });
                        world.spawn((mesh, MeshMaterial3d(h), *t));
                    } else {
                        m.cull_mode = Some(Face::Front);
                        let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                        world.spawn((mesh, MeshMaterial3d(h), *t));
                    }
                }
            }),
        );
    }
    check_against_reference(gpu, "cull_front", &imgs[0], &imgs[1], None);
    let back = opaque(gpu, &s, Variant::Derived);
    gpu.assert_images_differ("cull_front_vs_back", &imgs[1], &back);
}

// ---------------------------------------------------------------------------
// prism-aov.8/.9 — #[texture], Option, #[variant], hook vertex()
// ---------------------------------------------------------------------------

fn render_tex(
    gpu: &mut GpuTestContext,
    derived: bool,
    textured: bool,
    alpha_mode: AlphaMode,
) -> Rgba8Image {
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..default()
    };
    gpu.render_preview_with(PreviewScene::MaskedChecker, &s, |world, anchors| {
        let tex = textured.then(|| anchors.checker.clone());
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(alpha_mode, 1.0, tex))
        {
            let mesh = Mesh3d(anchors.sphere.clone());
            if derived {
                let r = DerivedRef::from_standard(&m, 0);
                let mat = DerivedTex {
                    base_color: r.base_color,
                    emissive: r.emissive,
                    metallic: r.metallic,
                    roughness: r.roughness,
                    reflectance: r.reflectance,
                    albedo: anchors.checker.clone(),
                    detail: None,
                    textured,
                    blend: r.blend,
                    note: "CPU only",
                };
                let h = world.resource_mut::<Assets<DerivedTex>>().add(mat);
                world.spawn((mesh, MeshMaterial3d(h), *t));
            } else {
                let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                world.spawn((mesh, MeshMaterial3d(h), *t));
            }
        }
    })
}

/// The texture (masked by the checkerboard alpha, in shadows and in the prepass) and both
/// variants: each one = its Standard reference, and the two differ.
#[prism_test]
fn texture_and_variants_match_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mask = AlphaMode::Mask(0.5);
    let std_tex = render_tex(gpu, false, true, mask);
    let tex = render_tex(gpu, true, true, mask);
    check_against_reference(gpu, "texture_masked", &std_tex, &tex, None);
    gpu.assert_golden("derived_texture_masked", &tex, Tolerance::GOLDEN_FILE);
    let std_plain = render_tex(gpu, false, false, mask);
    let plain = render_tex(gpu, true, false, mask);
    check_against_reference(gpu, "variant_untextured", &std_plain, &plain, None);
    gpu.assert_images_differ("variant_textured_vs_untextured", &tex, &plain);
    // Back to the first variant (cached pipeline): same image.
    let again = render_tex(gpu, true, true, mask);
    gpu.assert_images_match("variant_cached", &tex, &again, Tolerance::Exact);
    // The `vertex()` hook of derived_tex.wesl was detected (templates regenerated with the hook);
    // derived_ref.wesl has no `vertex()`.
    let hooks = &gpu.world().resource::<SurfaceHooks>().0;
    let hook = |n: &str| {
        hooks
            .iter()
            .find(|(s, _)| s.name == n)
            .map(|(s, _)| s.vertex_hook)
    };
    assert_eq!(hook("derived_tex"), Some(true));
    assert_eq!(hook("derived_ref"), Some(false));
}

// ---------------------------------------------------------------------------
// prism-aov.12 — Unlit
// ---------------------------------------------------------------------------

#[prism_test]
fn unlit_matches_standard_unlit(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings::default();
    let mut imgs = Vec::new();
    for derived in [false, true] {
        imgs.push(
            gpu.render_preview_with(PreviewScene::SpheresRow, &s, |world, anchors| {
                for (t, mut m) in
                    anchors
                        .transforms
                        .iter()
                        .zip(row_materials(AlphaMode::Opaque, 1.0, None))
                {
                    let mesh = Mesh3d(anchors.sphere.clone());
                    if derived {
                        let h = world
                            .resource_mut::<Assets<DerivedUnlit>>()
                            .add(DerivedUnlit {
                                base_color: LinearRgba::from(m.base_color).to_vec4(),
                                emissive: m.emissive.to_vec4(),
                            });
                        world.spawn((mesh, MeshMaterial3d(h), *t));
                    } else {
                        // Contract §2.2: Unlit = `base_color + emissive` (an unlit
                        // `StandardMaterial` ignores emissive in forward); the reference gets the sum.
                        let base = LinearRgba::from(m.base_color).to_vec4();
                        let sum = base.truncate() + m.emissive.to_vec3();
                        m.base_color = Color::LinearRgba(LinearRgba::from_vec4(sum.extend(base.w)));
                        m.emissive = LinearRgba::BLACK;
                        m.unlit = true;
                        let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                        world.spawn((mesh, MeshMaterial3d(h), *t));
                    }
                }
            }),
        );
    }
    check_against_reference(gpu, "unlit", &imgs[0], &imgs[1], None);
    gpu.assert_golden("derived_unlit", &imgs[1], Tolerance::GOLDEN_FILE);
    // Control: the same material with lighting differs.
    let lit = opaque(gpu, &s, Variant::Derived);
    gpu.assert_images_differ("unlit_vs_lit", &imgs[1], &lit);
}

// ---------------------------------------------------------------------------
// prism-aov.14 — MaterialGlobals in a material
// ---------------------------------------------------------------------------

#[prism_test]
fn globals_reach_material(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.app().insert_resource(Tint {
        color: Vec4::new(0.5, 0.5, 0.5, 1.0),
    });
    let rows = row_materials(AlphaMode::Opaque, 1.0, None);
    // The storage holds 2× the color; the global multiplies by 0.5 (exact in floating point).
    let colors: Vec<Vec4> = rows
        .iter()
        .map(|m| {
            let c = LinearRgba::from(m.base_color).to_vec4();
            (c.truncate() * 2.0).extend(c.w)
        })
        .collect();
    let colors = gpu.buffer(colors);
    let s = PreviewSettings::default();
    let std = opaque(gpu, &s, Variant::Std);
    let scene = |gpu: &mut GpuTestContext| {
        let colors = colors.clone();
        gpu.render_preview_with(PreviewScene::SpheresRow, &s, move |world, anchors| {
            for (i, (t, m)) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
                .enumerate()
            {
                let h = world
                    .resource_mut::<Assets<DerivedGlobals>>()
                    .add(DerivedGlobals {
                        emissive: m.emissive.to_vec4(),
                        metallic: m.metallic,
                        roughness: m.perceptual_roughness,
                        reflectance: m.reflectance,
                        index: i as u32,
                        colors: colors.clone(),
                    });
                world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
            }
        })
    };
    let derived = scene(gpu);
    check_against_reference(gpu, "globals_material", &std, &derived, None);
    // Changing the resource changes the render (upload in PostUpdate).
    gpu.world_mut().resource_mut::<Tint>().color = Vec4::ONE;
    let brighter = scene(gpu);
    gpu.assert_images_differ("globals_follow_resource", &derived, &brighter);
}
