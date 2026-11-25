//! Features do PBR (`#[material(features(..))]`, prism-aov.16 parte 2, matriz §6.4): cada uma
//! contra o `StandardMaterial` equivalente (`PRISM_VS_STANDARD`), com um controle que tem de
//! diferir (a feature desligada, valor 0).
//!
//! - `clearcoat` (forward, depth + normal prepass + SSAO e deferred, prism-aov.30);
//! - `anisotropy` (esferas com tangentes geradas). Só igualdade: o Bevy deste workspace não liga a
//!   feature de cargo `pbr_anisotropy_texture`, sem a qual a anisotropia é compilada fora nos
//!   dois materiais (o controle não pode diferir);
//! - `transmission` (transmissão especular: fase `Transmissive3d`, textura da view), sem e com
//!   `ScreenSpaceTransmission` na câmera (refração da cena, prism-aov.25);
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
        // prism-aov.30: o G-buffer guarda clearcoat e a rugosidade dele (fora do WebGL2).
        (
            "feature_clearcoat_deferred",
            PreviewSettings {
                deferred: true,
                ..default()
            },
        ),
    ];
    let mut forward: Option<Rgba8Image> = None;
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
        if settings.deferred {
            // O deferred foi mesmo usado: o G-buffer quantiza (≠ forward, mas perto).
            let fwd = forward.as_ref().expect("o caso forward vem primeiro");
            let fd = ImageDiff::compute(fwd, &prism);
            println!("{name}: forward vs deferred max {} / 255", fd.max);
            assert!(
                fd.max > 0,
                "a câmera deferred deveria quantizar pelo G-buffer"
            );
            assert!(fd.passes(Tolerance::FORWARD_VS_DEFERRED), "{fd:?}");
            // Deferred: critério do prism-aov.30 (≤ 1/255 contra o Standard deferred).
            gpu.assert_images_match(
                &format!("{name}_strict"),
                &std,
                &prism,
                Tolerance::PRISM_VS_STANDARD_DEFERRED,
            );
        }
        check(gpu, name, &std, &prism, &off, 2);
        if forward.is_none() {
            forward = Some(prism);
        }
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

/// Fundo opaco atrás das esferas (para a refração da cena ter o que mostrar): três barras
/// coloridas verticais.
fn spawn_backdrop(world: &mut World) {
    let mesh = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(0.35, 2.4, 0.2).mesh());
    for (i, c) in [
        Color::srgb(0.9, 0.1, 0.1),
        Color::srgb(0.1, 0.8, 0.2),
        Color::srgb(0.1, 0.2, 0.9),
        Color::srgb(0.95, 0.9, 0.1),
        Color::srgb(0.8, 0.2, 0.9),
    ]
    .into_iter()
    .enumerate()
    {
        let m = world.resource_mut::<Assets<StandardMaterial>>().add(c);
        world.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(m),
            Transform::from_xyz(-1.6 + 0.8 * i as f32, 1.0, -0.9),
        ));
    }
}

/// prism-aov.25: com `ScreenSpaceTransmission` na câmera, a transmissão especular refrata a
/// cena (aqui, barras coloridas atrás das esferas). Prism = Standard (≤ 1/255); controles: o
/// mesmo Prism sem `ScreenSpaceTransmission` (só o environment map) e sem transmissão.
#[prism_test]
fn transmission_with_screen_space_matches_standard(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<TransmissionMat>();
    let with_sst = PreviewSettings {
        transmission: true,
        ..default()
    };
    let row = |gpu: &mut GpuTestContext, settings: &PreviewSettings, t: Option<f32>| {
        gpu.render_preview_with(PreviewScene::SpheresRow, settings, |world, anchors| {
            spawn_backdrop(world);
            for (i, tr) in anchors.transforms.iter().enumerate() {
                let mesh = Mesh3d(anchors.sphere.clone());
                match t {
                    None => {
                        let h = world.resource_mut::<Assets<StandardMaterial>>().add(
                            StandardMaterial {
                                base_color: linear(COLORS[i]),
                                perceptual_roughness: 0.2,
                                specular_transmission: 0.9,
                                thickness: 0.6,
                                ior: 1.4,
                                ..default()
                            },
                        );
                        world.spawn((mesh, MeshMaterial3d(h), *tr));
                    }
                    Some(t) => {
                        let h =
                            world
                                .resource_mut::<Assets<TransmissionMat>>()
                                .add(TransmissionMat {
                                    base_color: COLORS[i],
                                    roughness: 0.2,
                                    transmission: t,
                                    thickness: 0.6,
                                    ior: 1.4,
                                });
                        world.spawn((mesh, MeshMaterial3d(h), *tr));
                    }
                }
            }
        })
    };
    let std = row(gpu, &with_sst, None);
    let prism = row(gpu, &with_sst, Some(0.9));
    let prism_env_only = row(gpu, &PreviewSettings::default(), Some(0.9));
    let d = gpu.assert_images_match(
        "feature_transmission_screen_space",
        &std,
        &prism,
        Tolerance::MaxDiff { max: 1, mean: 0.01 },
    );
    let c = ImageDiff::compute(&prism, &prism_env_only);
    println!(
        "feature_transmission_screen_space: vs Standard max {} / 255; controle (sem \
         ScreenSpaceTransmission) {:.2} % > 8",
        d.max,
        100.0 * c.fraction_over(8)
    );
    assert!(
        c.fraction_over(8) >= 0.01,
        "sem ScreenSpaceTransmission a imagem deveria diferir (a cena não é refratada): {c:?}"
    );
    let off = row(gpu, &with_sst, Some(0.0));
    let c2 = ImageDiff::compute(&prism, &off);
    println!(
        "feature_transmission_screen_space: controle (transmission = 0) {:.2} % > 8",
        100.0 * c2.fraction_over(8)
    );
    assert!(
        c2.fraction_over(8) >= 0.01,
        "transmission = 0 deveria diferir: {c2:?}"
    );
    gpu.assert_golden(
        "feature_transmission_screen_space",
        &prism,
        Tolerance::GOLDEN_FILE,
    );
}
