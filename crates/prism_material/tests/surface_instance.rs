//! `#[instance]` (prism-aov.13): parâmetros por entidade sem quebrar o batching.
//!
//! - Três esferas com o **mesmo** `InstMat` e cores diferentes no componente gerado
//!   `InstMatInstance` = três `StandardMaterial` com essas cores (`PRISM_VS_STANDARD`); golden de
//!   arquivo; mudar o componente de uma entidade muda só ela (filtro `Changed`).
//! - Batching: 1000 entidades com o mesmo material, o mesmo mesh e 1000 valores de instância
//!   acrescentam **uma** chamada de desenho à fase `Opaque3d` (contada no render world por
//!   `prism_bevy_compat::material::opaque_3d_batches`). Controle: 3 assets de material diferentes
//!   acrescentam 3.
//!
//!   cargo test -p prism_material --test surface_instance

use bevy::prelude::*;
use bevy::render::RenderApp;
use prism_bevy_compat::material::{PhaseBatches, opaque_3d_batches};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/inst.wesl")]
struct InstMat {
    #[param]
    roughness: f32,
    /// Na GPU vale o componente `InstMatInstance` de cada entidade; este é o padrão
    /// (`default_instance()`).
    #[instance]
    color: Vec4,
    #[instance]
    rough_scale: f32,
}

const COLORS: [Vec4; 3] = [
    Vec4::new(0.85, 0.2, 0.15, 1.0),
    Vec4::new(0.15, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.35, 0.9, 1.0),
];

fn material() -> InstMat {
    InstMat {
        roughness: 0.5,
        color: Vec4::ONE,
        rough_scale: 1.0,
    }
}

#[test]
fn instance_component_and_module() {
    let i = InstMatInstance {
        color: Vec4::X,
        rough_scale: 2.0,
    };
    assert_eq!(i.rough_scale, 2.0);
    // Os campos `#[instance]` do material são o componente padrão.
    let d = material().default_instance();
    assert_eq!((d.color, d.rough_scale), (Vec4::ONE, 1.0));
    let (_, src) = InstMat::generated_module();
    for line in [
        "struct InstMatInstance {",
        "@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<InstMatInstance>;",
        "fn instance_at(tag: u32) -> InstMatInstance {",
    ] {
        assert!(src.contains(line), "falta `{line}` em:\n{src}");
    }
}

fn render_row(gpu: &mut GpuTestContext, prism: bool, override_middle: Option<Vec4>) -> Rgba8Image {
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            let shared = world.resource_mut::<Assets<InstMat>>().add(material());
            for (i, t) in anchors.transforms.iter().enumerate() {
                let mesh = Mesh3d(anchors.sphere.clone());
                if prism {
                    let color = match (i, override_middle) {
                        (1, Some(c)) => c,
                        _ => COLORS[i],
                    };
                    world.spawn((
                        mesh,
                        MeshMaterial3d(shared.clone()),
                        InstMatInstance {
                            color,
                            rough_scale: 1.0,
                        },
                        *t,
                    ));
                } else {
                    let h =
                        world
                            .resource_mut::<Assets<StandardMaterial>>()
                            .add(StandardMaterial {
                                base_color: Color::LinearRgba(LinearRgba::from_vec4(COLORS[i])),
                                ..default()
                            });
                    world.spawn((mesh, MeshMaterial3d(h), *t));
                }
            }
        },
    )
}

#[prism_test]
fn per_entity_values_match_standard(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<InstMat>();
    let std = render_row(gpu, false, None);
    let prism = render_row(gpu, true, None);
    let d = gpu.assert_images_match(
        "instance_vs_standard",
        &std,
        &prism,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!("#[instance] vs 3 StandardMaterial: max {} / 255", d.max);
    gpu.assert_golden("instance_row", &prism, Tolerance::GOLDEN_FILE);
    // Uma entidade com outro valor: a imagem muda (e só por causa dela).
    let changed = render_row(gpu, true, Some(Vec4::new(0.9, 0.9, 0.1, 1.0)));
    gpu.assert_images_differ("instance_value_changes_entity", &prism, &changed);
}

/// Batches da fase `Opaque3d` com `spawn` na cena `Floor` (só chão e parede).
fn batches(gpu: &mut GpuTestContext, spawn: impl FnOnce(&mut World, Handle<Mesh>)) -> PhaseBatches {
    let (_, b) = gpu.render_preview_probe(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        |world, anchors| spawn(world, anchors.sphere.clone()),
        |gpu| opaque_3d_batches(gpu.app().get_sub_app(RenderApp).unwrap().world()),
    );
    b
}

#[prism_test]
fn thousand_instances_share_one_draw(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<InstMat>();
    // 40×25 esferas pequenas no centro do quadro (todas dentro do frustum).
    let at = |i: usize| {
        let (x, z) = ((i % 40) as f32, (i / 40) as f32);
        Transform::from_xyz(-1.95 + x * 0.1, 0.05, -0.6 + z * 0.1).with_scale(Vec3::splat(0.08))
    };
    let base = batches(gpu, |_, _| {});
    let shared = batches(gpu, |world, sphere| {
        let m = world.resource_mut::<Assets<InstMat>>().add(material());
        for i in 0..1000 {
            let wet = i as f32 / 999.0;
            world.spawn((
                Mesh3d(sphere.clone()),
                MeshMaterial3d(m.clone()),
                InstMatInstance {
                    color: Vec4::new(wet, 0.3, 1.0 - wet, 1.0),
                    rough_scale: 0.2 + 0.8 * wet,
                },
                at(i),
            ));
        }
    });
    let separate = batches(gpu, |world, sphere| {
        for (i, c) in COLORS.iter().enumerate() {
            let m = world.resource_mut::<Assets<InstMat>>().add(material());
            world.spawn((
                Mesh3d(sphere.clone()),
                MeshMaterial3d(m),
                InstMatInstance {
                    color: *c,
                    rough_scale: 1.0,
                },
                Transform::from_xyz(-0.8 + 0.8 * i as f32, 0.4, 0.5).with_scale(Vec3::splat(0.4)),
            ));
        }
    });
    println!("Opaque3d: cenário {base:?}");
    println!("Opaque3d: 1000 entidades, 1 material: {shared:?}");
    println!("Opaque3d: 3 entidades, 3 materiais: {separate:?}");
    assert_eq!(base.views, 1);
    assert_eq!(
        shared.draw_calls(),
        base.draw_calls() + 1,
        "1000 entidades com o mesmo material e #[instance] diferentes devem sair num lote"
    );
    assert_eq!(
        shared.unbatchable_entities, base.unbatchable_entities,
        "nenhuma entidade fora de lote"
    );
    assert_eq!(
        separate.draw_calls(),
        base.draw_calls() + 3,
        "controle: materiais diferentes (sem bindless) são lotes diferentes"
    );
}
