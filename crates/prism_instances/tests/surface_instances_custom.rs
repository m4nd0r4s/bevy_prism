//! `GpuInstances` + surface material com luz própria (`model = Custom`, prism-0cz.1,
//! `docs/phase-5-design.md` §2.3): o caminho instanciado usa o mesmo `fragment.wesl.in`, então N
//! instâncias = as mesmas N esferas como N entidades comuns (0/255), com sombras de direcional e
//! pontual. Controle: o mesmo desenho com `model = Lit` difere (o loop próprio está ativo).
//!
//!   cargo test -p prism_instances --test surface_instances_custom

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/instanced_custom.wesl", model = Custom)]
struct InstancedCustom {
    #[param]
    roughness: f32,
    #[storage(read)]
    placements: GpuBuffer<Vec4>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
}

/// O mesmo material com o PBR do Bevy (controle).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/instanced.wesl", name = "instanced_mat")]
struct InstancedLit {
    #[param]
    roughness: f32,
    #[storage(read)]
    placements: GpuBuffer<Vec4>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
}

const PLACEMENTS: [Vec4; 5] = [
    Vec4::new(-1.5, 0.6, 0.0, 0.0),
    Vec4::new(0.0, 0.6, 0.6, 0.0),
    Vec4::new(1.5, 0.6, 0.0, 0.0),
    Vec4::new(-0.8, 1.7, -0.7, 0.0),
    Vec4::new(0.8, 1.7, -0.7, 0.0),
];

const COLORS: [Vec4; 5] = [
    Vec4::new(0.85, 0.2, 0.15, 1.0),
    Vec4::new(0.15, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.35, 0.9, 1.0),
    Vec4::new(0.9, 0.8, 0.2, 1.0),
    Vec4::new(0.7, 0.3, 0.8, 1.0),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Draw {
    Entities,
    Instanced,
    InstancedLit,
}

fn render(gpu: &mut GpuTestContext, draw: Draw) -> Rgba8Image {
    let placements = gpu.buffer(PLACEMENTS.to_vec());
    let colors = gpu.buffer(COLORS.to_vec());
    gpu.render_preview_with(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        |world, anchors| {
            let sphere = Mesh3d(anchors.sphere.clone());
            if draw == Draw::InstancedLit {
                let mat = world
                    .resource_mut::<Assets<InstancedLit>>()
                    .add(InstancedLit {
                        roughness: 0.45,
                        placements: placements.clone(),
                        colors,
                    });
                world.spawn((
                    sphere,
                    GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                ));
                return;
            }
            let mat = world
                .resource_mut::<Assets<InstancedCustom>>()
                .add(InstancedCustom {
                    roughness: 0.45,
                    placements: placements.clone(),
                    colors,
                });
            if draw == Draw::Entities {
                for i in 0..PLACEMENTS.len() {
                    world.spawn((
                        sphere.clone(),
                        MeshMaterial3d(mat.clone()),
                        MeshTag::new(i as u32),
                        Transform::IDENTITY,
                    ));
                }
            } else {
                world.spawn((
                    sphere,
                    GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                ));
            }
        },
    )
}

#[prism_test]
fn custom_light_instanced_matches_entities(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedCustom>()
        .add_surface_material::<InstancedLit>();
    let entities = render(gpu, Draw::Entities);
    let instanced = render(gpu, Draw::Instanced);
    let d = gpu.assert_images_match(
        "custom_instanced_vs_entities",
        &entities,
        &instanced,
        Tolerance::Exact,
    );
    println!("Custom: GpuInstances vs 5 entidades: {d}");
    // Controle: com o PBR do Bevy a imagem é outra (o loop próprio está mesmo ligado).
    let lit = render(gpu, Draw::InstancedLit);
    gpu.assert_images_differ("custom_instanced_vs_lit", &instanced, &lit);
}
