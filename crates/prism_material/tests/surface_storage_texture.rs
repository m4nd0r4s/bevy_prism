//! `#[storage_texture(read, format = ..)]` em surface materials (prism-aov.29): o material lê,
//! com `textureLoad`, uma storage texture escrita por um kernel **no mesmo frame**.
//!
//! Como em `surface_graph.rs`: um job `FrameEnd` "estraga" a textura no fim de cada frame (`BAD`)
//! e o job que escreve `GOOD` (estágio inferido pelo grafo) tem de rodar antes da leitura do
//! frame seguinte. A imagem tem de ser igual (0/255) à do `StandardMaterial` com a cor `GOOD`
//! (cores exatas em 8 bits). Controle: o escritor em `AfterMainPass` é visto tarde (a esfera sai
//! com `BAD`).
//!
//!   cargo test -p prism_material --test surface_storage_texture

use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::prelude::*;
use prism_gpu::GpuTexture;
use prism_material::consumer::MaterialGraphReport;
use prism_material::material::MaterialBindingKind;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fill_color.wesl")]
struct FillColor {
    #[storage_texture(write, format = "rgba8unorm")]
    out: GpuTexture,
    #[uniform]
    value: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/storage_tex.wesl")]
struct StorageTexMat {
    #[storage_texture(read, format = "rgba8unorm")]
    field: GpuTexture,
}

/// Valores exatos em 8 bits (204, 51, 102)/255.
const GOOD: Vec4 = Vec4::new(0.8, 0.2, 0.4, 1.0);
const BAD: Vec4 = Vec4::new(0.0, 1.0, 0.0, 1.0);

#[test]
fn generated_binding() {
    let b = StorageTexMat::bindings();
    let st = b.iter().find(|b| b.name == "field").expect("binding");
    assert_eq!(
        st.kind,
        MaterialBindingKind::StorageTexture {
            format: "rgba8unorm",
            dim: "2d"
        }
    );
    assert!(
        st.declaration()
            .ends_with("@binding(1) var field: texture_storage_2d<rgba8unorm, read>;"),
        "{}",
        st.declaration()
    );
}

fn render(gpu: &mut GpuTestContext, writer: Option<GpuStage>) -> Rgba8Image {
    let tex = gpu.assets(|a| a.storage_texture_2d(UVec2::new(16, 16), TextureFormat::Rgba8Unorm));
    let img = gpu.render_preview_with(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            // Sem sombra da luz pontual: as views auxiliares dela rodam antes da câmera e
            // executariam o escritor `AfterMainPass` antes do main pass (ver surface_graph.rs).
            let mut q = world.query::<&mut PointLight>();
            for mut l in q.iter_mut(world) {
                l.shadow_maps_enabled = false;
            }
            let mut good = world.spawn((
                FillColor {
                    out: tex.clone(),
                    value: GOOD,
                },
                Dispatch::per_pixel(&tex),
                GpuLabel::new("write_good"),
            ));
            if let Some(s) = writer {
                good.insert(s);
            }
            world.spawn((
                FillColor {
                    out: tex.clone(),
                    value: BAD,
                },
                Dispatch::per_pixel(&tex),
                GpuStage::FrameEnd,
                GpuLabel::new("reset_bad"),
            ));
            let m = world
                .resource_mut::<Assets<StorageTexMat>>()
                .add(StorageTexMat { field: tex.clone() });
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(m.clone()),
                    *t,
                ));
            }
        },
    );
    let world = gpu.world_mut();
    let jobs: Vec<Entity> = world
        .query_filtered::<Entity, With<FillColor>>()
        .iter(world)
        .collect();
    for e in jobs {
        world.despawn(e);
    }
    gpu.update();
    img
}

#[prism_test]
fn storage_texture_written_by_kernel_same_frame(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<FillColor>();
    gpu.app().add_surface_material::<StorageTexMat>();
    let reference = gpu.render_preview_with(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            let mut q = world.query::<&mut PointLight>();
            for mut l in q.iter_mut(world) {
                l.shadow_maps_enabled = false;
            }
            let m = world
                .resource_mut::<Assets<StandardMaterial>>()
                .add(Color::LinearRgba(LinearRgba::from_vec4(GOOD)));
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(m.clone()),
                    *t,
                ));
            }
        },
    );
    let same_frame = render(gpu, None);
    gpu.assert_images_match(
        "storage_texture_same_frame",
        &reference,
        &same_frame,
        Tolerance::MaxDiff { max: 1, mean: 0.01 },
    );
    assert!(
        gpu.world()
            .resource::<MaterialGraphReport>()
            .lagging
            .is_empty(),
        "o escritor inferido não pode ficar atrasado: {:?}",
        gpu.world().resource::<MaterialGraphReport>().lagging
    );
    gpu.assert_golden(
        "storage_texture_same_frame",
        &same_frame,
        Tolerance::GOLDEN_FILE,
    );
    // Controle: escrito depois do main pass, o material vê o `BAD` do frame anterior.
    let late = render(gpu, Some(GpuStage::AfterMainPass));
    let c = ImageDiff::compute(&same_frame, &late);
    println!(
        "storage_texture: controle (escritor AfterMainPass) {:.2} % > 8",
        100.0 * c.fraction_over(8)
    );
    assert!(c.fraction_over(8) >= 0.01, "{c:?}");
}
