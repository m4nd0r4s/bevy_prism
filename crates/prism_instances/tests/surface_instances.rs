//! `GpuInstances` + surface material (prism-aov.21): o caminho instanciado próprio do Prism no
//! main pass.
//!
//! - **Diferencial:** N instâncias de um `GpuInstances` com `InstancedMaterial` = as mesmas N
//!   esferas como N entidades comuns com o **mesmo** asset de material (cada uma com
//!   `MeshTag(i)`; o módulo do usuário indexa por `instance_index + tag`). As entidades de
//!   referência têm `NotShadowCaster` (o caminho instanciado não projeta sombra na v0.3).
//!   Controle: sem `NotShadowCaster` na referência, a imagem difere (as sombras existem e o
//!   caminho instanciado não as tem: é a limitação documentada).
//! - **Contagem na GPU:** um kernel escreve `instance_count = 3` num buffer de 5; a imagem é a
//!   das 3 primeiras entidades, e difere da das 5.
//!
//!   cargo test -p prism_instances --test surface_instances

use bevy::light::NotShadowCaster;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/instanced.wesl")]
struct InstancedMat {
    #[param]
    roughness: f32,
    /// Deslocamento de cada instância (`xyz`); é também o buffer do `GpuInstances`.
    #[storage(read)]
    placements: GpuBuffer<Vec4>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/set_count.wesl")]
struct SetCount {
    #[storage(write)]
    args: GpuBuffer<u32>,
    #[uniform]
    count: UVec4,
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

/// Como desenhar as esferas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Draw {
    /// `n` entidades comuns (`MeshMaterial3d` + `MeshTag(i)`), com ou sem `NotShadowCaster`.
    Entities { n: usize, casters: bool },
    /// Um `GpuInstances::count(&placements, 5)`.
    Fixed,
    /// `GpuInstances::indirect`, com o `instance_count` escrito por um kernel.
    Indirect(u32),
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedMat>();
    gpu.add_kernel::<SetCount>();
}

fn render(gpu: &mut GpuTestContext, draw: Draw) -> Rgba8Image {
    let placements = gpu.buffer(PLACEMENTS.to_vec());
    let colors = gpu.buffer(COLORS.to_vec());
    let args = gpu.buffer(vec![0u32; 5]);
    gpu.render_preview_with(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        |world, anchors| {
            let mat = world
                .resource_mut::<Assets<InstancedMat>>()
                .add(InstancedMat {
                    roughness: 0.45,
                    placements: placements.clone(),
                    colors,
                });
            let sphere = Mesh3d(anchors.sphere.clone());
            match draw {
                Draw::Entities { n, casters } => {
                    for i in 0..n {
                        let mut e = world.spawn((
                            sphere.clone(),
                            MeshMaterial3d(mat.clone()),
                            MeshTag::new(i as u32),
                            Transform::IDENTITY,
                        ));
                        if !casters {
                            e.insert(NotShadowCaster);
                        }
                    }
                }
                Draw::Fixed => {
                    world.spawn((
                        sphere,
                        GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                        InstancedMaterial::new(mat),
                        Transform::IDENTITY,
                    ));
                }
                Draw::Indirect(count) => {
                    world.spawn((
                        SetCount {
                            args: args.clone(),
                            count: UVec4::new(count, 0, 0, 0),
                        },
                        Dispatch::per_element(&args),
                    ));
                    world.spawn((
                        sphere,
                        GpuInstances::indirect(&placements, &args),
                        InstancedMaterial::new(mat),
                        Transform::IDENTITY,
                    ));
                }
            }
        },
    )
}

#[prism_test]
fn instanced_matches_separate_entities(gpu: &mut GpuTestContext) {
    setup(gpu);
    let reference = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: false,
        },
    );
    let instanced = render(gpu, Draw::Fixed);
    let d = gpu.assert_images_match(
        "instanced_vs_entities",
        &reference,
        &instanced,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "GpuInstances + material vs 5 entidades: max {} / 255, mean {:.4}",
        d.max, d.mean
    );
    gpu.assert_golden("instanced_surface", &instanced, Tolerance::GOLDEN_FILE);
    // Controle: com sombras na referência a imagem muda (o caminho instanciado não as projeta).
    let with_shadows = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
        },
    );
    let c = gpu.assert_images_differ("instanced_no_shadow_control", &with_shadows, &instanced);
    println!(
        "controle (referência com sombras): {:.2} % > 8",
        100.0 * c.fraction_over(8)
    );
}

#[prism_test]
fn gpu_written_count_is_respected(gpu: &mut GpuTestContext) {
    setup(gpu);
    let three = render(
        gpu,
        Draw::Entities {
            n: 3,
            casters: false,
        },
    );
    let five = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: false,
        },
    );
    let indirect = render(gpu, Draw::Indirect(3));
    let d = gpu.assert_images_match(
        "instanced_indirect_3",
        &three,
        &indirect,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "instance_count = 3 escrito na GPU vs 3 entidades: max {} / 255",
        d.max
    );
    gpu.assert_images_differ("instanced_indirect_not_5", &five, &indirect);
    let all = render(gpu, Draw::Indirect(5));
    gpu.assert_images_match(
        "instanced_indirect_5",
        &five,
        &all,
        Tolerance::PRISM_VS_STANDARD,
    );
}
