//! Features do PBR (`#[material(features(..))]`, prism-aov.16 parte 2, matriz §6.4): cada uma
//! contra o `StandardMaterial` equivalente (`PRISM_VS_STANDARD`), com um controle que tem de
//! diferir (a feature desligada, valor 0).
//!
//! - `clearcoat` (forward e depth + normal prepass + SSAO);
//! - `anisotropy` (esferas com tangentes geradas). Só igualdade: o Bevy deste workspace não liga a
//!   feature de cargo `pbr_anisotropy_texture`, sem a qual a anisotropia é compilada fora nos
//!   dois materiais (o controle não pode diferir);
//! - `transmission` (transmissão especular: fase `Transmissive3d`, textura da view);
//! - `subsurface` (transmissão difusa).
//!
//!   cargo test -p prism_material --test surface_features

use bevy::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/feat_clearcoat.wesl", features(clearcoat))]
struct ClearcoatMat {
    #[param]
    base_color: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    clearcoat: f32,
    #[param]
    clearcoat_roughness: f32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/feat_anisotropy.wesl", features(anisotropy))]
struct AnisoMat {
    #[param]
    base_color: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    anisotropy: f32,
    #[param]
    anisotropy_dir: Vec2,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/feat_transmission.wesl", features(transmission))]
struct TransmissionMat {
    #[param]
    base_color: Vec4,
    #[param]
    roughness: f32,
    #[param]
    transmission: f32,
    #[param]
    thickness: f32,
    #[param]
    ior: f32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/feat_subsurface.wesl", features(subsurface))]
struct SubsurfaceMat {
    #[param]
    base_color: Vec4,
    #[param]
    roughness: f32,
    #[param]
    subsurface: f32,
    #[param]
    thickness: f32,
}

const COLORS: [Vec4; 3] = [
    Vec4::new(0.8, 0.15, 0.1, 1.0),
    Vec4::new(0.9, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.4, 0.85, 1.0),
];

fn linear(c: Vec4) -> Color {
    Color::LinearRgba(LinearRgba::from_vec4(c))
}

/// Uma esfera por âncora da `SpheresRow`; `make(i)` dá o material da esfera `i`.
fn render_row<M: Material>(
    gpu: &mut GpuTestContext,
    settings: &PreviewSettings,
    tangents: bool,
    make: impl Fn(usize) -> M,
) -> Rgba8Image {
    gpu.render_preview_with(PreviewScene::SpheresRow, settings, |world, anchors| {
        let mesh = if tangents {
            let m = Sphere::new(0.6)
                .mesh()
                .uv(64, 40)
                .with_generated_tangents()
                .expect("tangentes da esfera");
            world.resource_mut::<Assets<Mesh>>().add(m)
        } else {
            anchors.sphere.clone()
        };
        for (i, t) in anchors.transforms.iter().enumerate() {
            let h = world.resource_mut::<Assets<M>>().add(make(i));
            world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(h), *t));
        }
    })
}

/// Prism vs Standard (tem de bater) e Prism com a feature vs sem (tem de diferir em pelo menos
/// 1 % dos pixels acima de `threshold`/255).
fn check(
    gpu: &mut GpuTestContext,
    name: &str,
    standard: &Rgba8Image,
    prism: &Rgba8Image,
    prism_off: &Rgba8Image,
    threshold: u8,
) {
    let d = gpu.assert_images_match(name, standard, prism, Tolerance::PRISM_VS_STANDARD);
    let c = ImageDiff::compute(prism, prism_off);
    println!(
        "{name}: vs Standard max {} / 255; controle (feature = 0) {:.2} % > {threshold}",
        d.max,
        100.0 * c.fraction_over(threshold)
    );
    assert!(
        c.fraction_over(threshold) >= 0.01,
        "{name}: o controle (feature = 0) deveria diferir: {c:?}"
    );
    gpu.assert_golden(name, prism, Tolerance::GOLDEN_FILE);
}

#[prism_test]
fn clearcoat_matches_standard(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<ClearcoatMat>();
    let cases = [
        ("feature_clearcoat", PreviewSettings::default()),
        (
            "feature_clearcoat_prepass_ssao",
            PreviewSettings {
                prepass: PrepassSet::DEPTH_NORMAL_SSAO,
                ..default()
            },
        ),
    ];
    for (name, settings) in &cases {
        let params = |i: usize| (COLORS[i], [0.0, 1.0, 0.0][i], [0.7, 0.4, 0.9][i]);
        let std = render_row(gpu, settings, false, |i| {
            let (c, m, r) = params(i);
            StandardMaterial {
                base_color: linear(c),
                metallic: m,
                perceptual_roughness: r,
                clearcoat: 1.0,
                clearcoat_perceptual_roughness: 0.1,
                ..default()
            }
        });
        let prism_with = |cc: f32| {
            move |i: usize| {
                let (c, m, r) = params(i);
                ClearcoatMat {
                    base_color: c,
                    metallic: m,
                    roughness: r,
                    clearcoat: cc,
                    clearcoat_roughness: 0.1,
                }
            }
        };
        let prism = render_row(gpu, settings, false, prism_with(1.0));
        let off = render_row(gpu, settings, false, prism_with(0.0));
        // O clearcoat só muda os realces (com rugosidade 0,1): poucos pixels passam de 8/255.
        check(gpu, name, &std, &prism, &off, 2);
    }
}

#[prism_test]
fn anisotropy_matches_standard(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<AnisoMat>();
    let settings = PreviewSettings::default();
    let angle = 0.6f32;
    let std = render_row(gpu, &settings, true, |i| StandardMaterial {
        base_color: linear(COLORS[i]),
        metallic: 1.0,
        perceptual_roughness: 0.35,
        anisotropy_strength: 0.8,
        anisotropy_rotation: angle,
        ..default()
    });
    let prism_with = |strength: f32| {
        move |i: usize| AnisoMat {
            base_color: COLORS[i],
            metallic: 1.0,
            roughness: 0.35,
            anisotropy: strength,
            anisotropy_dir: Vec2::from_angle(angle),
        }
    };
    let prism = render_row(gpu, &settings, true, prism_with(0.8));
    let off = render_row(gpu, &settings, true, prism_with(0.0));
    // O Bevy 0.20.1 só compila a anisotropia com a feature de cargo `pbr_anisotropy_texture`
    // (def `PBR_ANISOTROPY_TEXTURE_SUPPORTED`), desligada neste workspace: nos dois materiais
    // ela some. O teste garante a igualdade e registra que o controle não difere.
    let d = gpu.assert_images_match(
        "feature_anisotropy",
        &std,
        &prism,
        Tolerance::PRISM_VS_STANDARD,
    );
    let c = ImageDiff::compute(&prism, &off);
    println!(
        "feature_anisotropy: vs Standard max {} / 255; controle {:.2} % > 2 (sem a feature \
         pbr_anisotropy_texture do Bevy, esperado 0)",
        d.max,
        100.0 * c.fraction_over(2)
    );
    gpu.assert_golden("feature_anisotropy", &prism, Tolerance::GOLDEN_FILE);
}

#[prism_test]
fn transmission_matches_standard(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<TransmissionMat>();
    let settings = PreviewSettings::default();
    let std = render_row(gpu, &settings, false, |i| StandardMaterial {
        base_color: linear(COLORS[i]),
        perceptual_roughness: 0.2,
        specular_transmission: 0.9,
        thickness: 0.6,
        ior: 1.4,
        ..default()
    });
    let prism_with = |t: f32| {
        move |i: usize| TransmissionMat {
            base_color: COLORS[i],
            roughness: 0.2,
            transmission: t,
            thickness: 0.6,
            ior: 1.4,
        }
    };
    let prism = render_row(gpu, &settings, false, prism_with(0.9));
    let off = render_row(gpu, &settings, false, prism_with(0.0));
    check(gpu, "feature_transmission", &std, &prism, &off, 8);
}

#[prism_test]
fn subsurface_matches_standard(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<SubsurfaceMat>();
    let settings = PreviewSettings::default();
    let std = render_row(gpu, &settings, false, |i| StandardMaterial {
        base_color: linear(COLORS[i]),
        perceptual_roughness: 0.6,
        diffuse_transmission: 0.7,
        thickness: 0.4,
        ..default()
    });
    let prism_with = |t: f32| {
        move |i: usize| SubsurfaceMat {
            base_color: COLORS[i],
            roughness: 0.6,
            subsurface: t,
            thickness: 0.4,
        }
    };
    let prism = render_row(gpu, &settings, false, prism_with(0.7));
    let off = render_row(gpu, &settings, false, prism_with(0.0));
    check(gpu, "feature_subsurface", &std, &prism, &off, 8);
}
