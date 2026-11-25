//! `bevy_prism::uv` num surface material (prism-aov.2): golden do triplanar.
//!
//! - O triplanar projeta pela posição do mundo: a imagem com a esfera **sem UV útil** (UV
//!   zerado) tem de ser bit a bit igual à da esfera original (`Tolerance::Exact`); o controle
//!   (`UV_MAPPED`, o mesmo albedo pelo UV) tem de diferir.
//! - `EXTRAS` exercita `triplanar_normal`, `parallax_occlusion` e `flipbook_blend` no fragment
//!   (compilam, rodam e são determinísticos).
//! - Golden de arquivo das duas variantes.
//!
//!   cargo test -p prism_material --test surface_library

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/triplanar.wesl")]
struct TriMat {
    #[param]
    scale: f32,
    #[texture(srgb)]
    albedo: Handle<Image>,
    #[variant]
    uv_mapped: bool,
    #[variant]
    extras: bool,
}

/// 64×64: xadrez 8×8 em duas cores por quadrante (repetível).
fn albedo() -> Image {
    let n = 64u32;
    let mut data = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let check = ((x / 8) + (y / 8)) % 2 == 0;
            let quad = (x / 32) + 2 * (y / 32);
            let c: [u8; 3] = match (quad, check) {
                (0, true) => [230, 60, 40],
                (1, true) => [40, 180, 90],
                (2, true) => [50, 90, 220],
                (3, true) => [235, 200, 60],
                _ => [245, 245, 240],
            };
            data.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    img
}

fn render(gpu: &mut GpuTestContext, uv_mapped: bool, extras: bool, zero_uv: bool) -> Rgba8Image {
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            let tex = world.resource_mut::<Assets<Image>>().add(albedo());
            let mat = world.resource_mut::<Assets<TriMat>>().add(TriMat {
                scale: 1.3,
                albedo: tex,
                uv_mapped,
                extras,
            });
            let mesh = if zero_uv {
                let mut m = world
                    .resource::<Assets<Mesh>>()
                    .get(&anchors.sphere)
                    .cloned()
                    .unwrap();
                let Some(VertexAttributeValues::Float32x2(uvs)) =
                    m.attribute_mut(Mesh::ATTRIBUTE_UV_0)
                else {
                    panic!("esfera sem UV");
                };
                uvs.iter_mut().for_each(|uv| *uv = [0.0, 0.0]);
                world.resource_mut::<Assets<Mesh>>().add(m)
            } else {
                anchors.sphere.clone()
            };
            for t in &anchors.transforms {
                world.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(mat.clone()), *t));
            }
        },
    )
}

#[prism_test]
fn triplanar_golden(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<TriMat>();
    let tri = render(gpu, false, false, false);
    // Projeção pelo mundo: o UV da mesh não importa.
    let tri_no_uv = render(gpu, false, false, true);
    gpu.assert_images_match("triplanar_ignores_uv", &tri, &tri_no_uv, Tolerance::Exact);
    let uv = render(gpu, true, false, false);
    gpu.assert_images_differ("triplanar_vs_uv_mapped", &tri, &uv);
    gpu.assert_golden("triplanar", &tri, Tolerance::GOLDEN_FILE);

    let extras = render(gpu, false, true, false);
    gpu.assert_images_differ("uv_extras_vs_triplanar", &extras, &tri);
    let again = render(gpu, false, true, false);
    gpu.assert_images_match("uv_extras_deterministic", &extras, &again, Tolerance::Exact);
    gpu.assert_golden("uv_extras", &extras, Tolerance::GOLDEN_FILE);
}
