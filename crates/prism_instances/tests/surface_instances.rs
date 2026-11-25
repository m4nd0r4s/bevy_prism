//! `GpuInstances` + surface material (prism-aov.21, prism-aov.22): o caminho instanciado
//! próprio do Prism no main pass, no prepass, no G-buffer e nas sombras.
//!
//! - **Diferencial:** N instâncias de um `GpuInstances` com `InstancedMaterial` = as mesmas N
//!   esferas como N entidades comuns com o **mesmo** asset de material (cada uma com
//!   `MeshTag(i)`; o módulo do usuário indexa por `instance_index + tag`), **projetando
//!   sombra** (luz direcional com cascatas e luz pontual) no chão e na parede. Controle:
//!   `NotShadowCaster` na entidade instanciada tira as sombras e a imagem difere.
//! - **Prepass/SSAO e deferred:** o mesmo diferencial com depth + normal prepass + SSAO e com
//!   `DeferredPrepass` (G-buffer).
//! - **Contagem na GPU:** um kernel escreve `instance_count = 3` num buffer de 5; a imagem é a
//!   das 3 primeiras entidades (com sombras: a cópia da contagem roda antes das sombras), e
//!   difere da das 5.
//! - **Por view (prism-aov.26/.41):** `GpuInstances::per_view` + um kernel `#[view(info)]` que
//!   escreve a lista do slot de cada view. Com `RunInShadowViews` = 5 entidades com sombras;
//!   sem ele, as sombras somem (só a câmera tem lista).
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
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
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

/// Copia as instâncias para a lista do slot de cada view (`GpuInstances::per_view`).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fill_slots.wesl")]
struct FillSlots {
    #[storage(read)]
    src_p: GpuBuffer<Vec4>,
    #[storage(read)]
    src_c: GpuBuffer<Vec4>,
    #[storage(read_write)]
    dst_p: GpuBuffer<Vec4>,
    #[storage(read_write)]
    dst_c: GpuBuffer<Vec4>,
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[view(info)]
    info: ViewBinding,
}

/// Instâncias por slot (`fill_slots.wesl`).
const CAP: usize = 8;
/// Slots reservados (1 câmera + 4 cascatas + 6 faces da luz pontual e folga).
const SLOTS: usize = 16;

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
    /// Como `Fixed`, com `NotShadowCaster` na entidade instanciada.
    FixedNoShadow,
    /// `GpuInstances::per_view` + `FillSlots` (com ou sem `RunInShadowViews`).
    PerView { shadow_views: bool },
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedMat>();
    gpu.add_kernel::<SetCount>();
    gpu.add_kernel::<FillSlots>();
}

fn render(gpu: &mut GpuTestContext, draw: Draw) -> Rgba8Image {
    render_with(gpu, draw, &PreviewSettings::default())
}

fn render_with(gpu: &mut GpuTestContext, draw: Draw, settings: &PreviewSettings) -> Rgba8Image {
    let placements = gpu.buffer(PLACEMENTS.to_vec());
    let colors = gpu.buffer(COLORS.to_vec());
    let args = gpu.buffer(vec![0u32; 5]);
    let per_view = matches!(draw, Draw::PerView { .. }).then(|| {
        (
            gpu.buffer(vec![Vec4::ZERO; SLOTS * CAP]),
            gpu.buffer(vec![Vec4::ZERO; SLOTS * CAP]),
            gpu.buffer(vec![0u32; SLOTS]),
        )
    });
    gpu.render_preview_with(PreviewScene::Floor, settings, |world, anchors| {
        let (mat_p, mat_c) = match &per_view {
            Some((p, c, _)) => (p.clone(), c.clone()),
            None => (placements.clone(), colors.clone()),
        };
        let mat = world
            .resource_mut::<Assets<InstancedMat>>()
            .add(InstancedMat {
                roughness: 0.45,
                placements: mat_p,
                colors: mat_c,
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
            Draw::Fixed | Draw::FixedNoShadow => {
                let mut e = world.spawn((
                    sphere,
                    GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                ));
                if draw == Draw::FixedNoShadow {
                    e.insert(NotShadowCaster);
                }
            }
            Draw::PerView { shadow_views } => {
                let (dst_p, dst_c, counts) = per_view.clone().unwrap();
                let mut job = world.spawn((
                    FillSlots {
                        src_p: placements.clone(),
                        src_c: colors.clone(),
                        dst_p: dst_p.clone(),
                        dst_c,
                        counts: counts.clone(),
                        info: ViewBinding,
                    },
                    Dispatch::per_element(&placements),
                ));
                if shadow_views {
                    job.insert(RunInShadowViews);
                }
                world.spawn((
                    sphere,
                    GpuInstances::per_view(&dst_p, &counts, CAP as u32),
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
    })
}

#[prism_test]
fn instanced_matches_separate_entities(gpu: &mut GpuTestContext) {
    setup(gpu);
    let reference = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
        },
    );
    let instanced = render(gpu, Draw::Fixed);
    let d = gpu.assert_images_match(
        "instanced_vs_entities_shadows",
        &reference,
        &instanced,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "GpuInstances + material vs 5 entidades (com sombras): max {} / 255, mean {:.4}",
        d.max, d.mean
    );
    gpu.assert_golden("instanced_surface", &instanced, Tolerance::GOLDEN_FILE);
    // Controle: sem sombra projetada pelas instâncias a imagem muda.
    let no_shadow = render(gpu, Draw::FixedNoShadow);
    let c = gpu.assert_images_differ("instanced_shadow_control", &reference, &no_shadow);
    println!(
        "controle (instâncias com NotShadowCaster): {:.2} % > 8",
        100.0 * c.fraction_over(8)
    );
    // Sem sombra dos dois lados, iguais (o main pass da v0.3 continua o mesmo).
    let reference_ns = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: false,
        },
    );
    gpu.assert_images_match(
        "instanced_vs_entities_no_shadows",
        &reference_ns,
        &no_shadow,
        Tolerance::PRISM_VS_STANDARD,
    );
}

#[prism_test]
fn instanced_prepass_ssao_and_deferred_match_entities(gpu: &mut GpuTestContext) {
    setup(gpu);
    let ssao = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..Default::default()
    };
    let deferred = PreviewSettings {
        deferred: true,
        ..Default::default()
    };
    for (name, settings) in [("ssao", &ssao), ("deferred", &deferred)] {
        let reference = render_with(
            gpu,
            Draw::Entities {
                n: 5,
                casters: true,
            },
            settings,
        );
        let instanced = render_with(gpu, Draw::Fixed, settings);
        let d = gpu.assert_images_match(
            &format!("instanced_vs_entities_{name}"),
            &reference,
            &instanced,
            Tolerance::PRISM_VS_STANDARD,
        );
        println!(
            "{name}: GpuInstances vs 5 entidades: max {} / 255, mean {:.4}",
            d.max, d.mean
        );
        gpu.assert_golden(
            &format!("instanced_surface_{name}"),
            &instanced,
            Tolerance::GOLDEN_FILE,
        );
    }
    // Controle: o SSAO tem efeito nesta cena (sutil: > 1 % dos pixels acima de 2/255). Se as
    // instâncias não estivessem no depth/normal prepass, o SSAO e o `LOAD_PREPASS_NORMALS` do
    // main pass leriam o chão atrás delas e o diferencial acima não daria 0.
    let plain = render_with(gpu, Draw::Fixed, &PreviewSettings::default());
    let with_ssao = render_with(gpu, Draw::Fixed, &ssao);
    let c = ImageDiff::compute(&plain, &with_ssao);
    println!(
        "controle (sem prepass/SSAO): {:.2} % > 2, max {} / 255",
        100.0 * c.fraction_over(2),
        c.max
    );
    assert!(c.fraction_over(2) > 0.01, "o SSAO não mudou a imagem");
}

#[prism_test]
fn per_view_lists_feed_cameras_and_shadow_views(gpu: &mut GpuTestContext) {
    setup(gpu);
    let reference = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
        },
    );
    let per_view = render(gpu, Draw::PerView { shadow_views: true });
    let d = gpu.assert_images_match(
        "per_view_vs_entities",
        &reference,
        &per_view,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "GpuInstances::per_view + RunInShadowViews vs 5 entidades: max {} / 255",
        d.max
    );
    // Sem `RunInShadowViews`, só a câmera tem lista: a imagem é a das instâncias sem sombra.
    let camera_only = render(
        gpu,
        Draw::PerView {
            shadow_views: false,
        },
    );
    let no_shadow = render(gpu, Draw::FixedNoShadow);
    gpu.assert_images_match(
        "per_view_camera_only",
        &no_shadow,
        &camera_only,
        Tolerance::PRISM_VS_STANDARD,
    );
    let c = gpu.assert_images_differ("per_view_shadow_control", &reference, &camera_only);
    println!(
        "controle (job só na câmera): {:.2} % > 8",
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
            casters: true,
        },
    );
    let five = render(
        gpu,
        Draw::Entities {
            n: 5,
            casters: true,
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
