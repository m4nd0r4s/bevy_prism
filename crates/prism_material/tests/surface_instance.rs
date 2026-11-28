//! `#[instance]` (prism-aov.13): per-entity parameters without breaking batching.
//!
//! - Three spheres with the **same** `InstMat` and different colors in the generated
//!   `InstMatInstance` component = three `StandardMaterial`s with those colors
//!   (`PRISM_VS_STANDARD`); file golden; changing one entity's component changes only that
//!   entity (`Changed` filter).
//! - Batching: 1000 entities with the same material, the same mesh and 1000 instance values add
//!   **one** draw call to the `Opaque3d` phase (counted in the render world by
//!   `prism_bevy_compat::material::opaque_3d_batches`). Control: 3 different material assets
//!   add 3.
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
    /// On the GPU each entity's `InstMatInstance` component applies; this is the default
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
    // The material's `#[instance]` fields are the default component.
    let d = material().default_instance();
    assert_eq!((d.color, d.rough_scale), (Vec4::ONE, 1.0));
    let (_, src) = InstMat::generated_module();
    for line in [
        "struct InstMatInstance {",
        "@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<InstMatInstance>;",
        "fn instance_at(tag: u32) -> InstMatInstance {",
    ] {
        assert!(src.contains(line), "missing `{line}` in:\n{src}");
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
    // One entity with another value: the image changes (and only because of it).
    let changed = render_row(gpu, true, Some(Vec4::new(0.9, 0.9, 0.1, 1.0)));
    gpu.assert_images_differ("instance_value_changes_entity", &prism, &changed);
}

/// `Opaque3d` phase batches with `spawn` in the `Floor` scene (only floor and wall).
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
    // 40×25 small spheres at the center of the frame (all inside the frustum).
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
    println!("Opaque3d: set {base:?}");
    println!("Opaque3d: 1000 entities, 1 material: {shared:?}");
    println!("Opaque3d: 3 entities, 3 materials: {separate:?}");
    assert_eq!(base.views, 1);
    assert_eq!(
        shared.draw_calls(),
        base.draw_calls() + 1,
        "1000 entities with the same material and different #[instance] values must come out in one batch"
    );
    assert_eq!(
        shared.unbatchable_entities, base.unbatchable_entities,
        "no entity outside a batch"
    );
    assert_eq!(
        separate.draw_calls(),
        base.draw_calls() + 3,
        "control: different materials (no bindless) are different batches"
    );
}
