//! Swapping an entity's material type (prism-sjr.24): requested from any schedule through the
//! `MaterialSwaps` queue, applied in `Update` (before `PostUpdate`'s
//! `check_entities_needing_specialization`), `Rock` ↔ `StandardMaterial` round trip without
//! crashing the app.
//!
//!   cargo test -p prism_asset --test material_swap

mod common;

use bevy::asset::UntypedHandle;
use bevy::prelude::*;
use common::Rock;
use prism_asset::{MaterialSwaps, swap_mesh_material};
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, Tolerance};

/// The test entity (the preview sphere).
#[derive(Component)]
struct Target;

/// Request made from a `PostUpdate` system (where swapping directly crashes the app).
#[derive(Resource, Default)]
struct Pending(Option<UntypedHandle>);

fn queue_from_post_update(
    mut pending: ResMut<Pending>,
    mut swaps: ResMut<MaterialSwaps>,
    target: Single<Entity, With<Target>>,
) {
    if let Some(h) = pending.0.take() {
        swaps.queue(*target, h);
    }
}

#[test]
fn material_swap_rock_standard_round_trip() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    common::setup(gpu.app());
    gpu.app()
        .init_resource::<Pending>()
        .add_systems(PostUpdate, queue_from_post_update);
    let rock = gpu.world_mut().resource_mut::<Assets<Rock>>().add(Rock {
        tint: LinearRgba::new(0.8, 0.2, 0.1, 1.0),
        ..default()
    });
    let standard = gpu
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: Color::srgb(0.1, 0.3, 0.9),
            ..default()
        });
    let s = PreviewSettings::default();
    let std0 = standard.clone();
    let session = gpu.preview_begin(PreviewScene::Sphere, &s, move |w, an| {
        w.spawn((
            Mesh3d(an.sphere.clone()),
            MeshMaterial3d(std0),
            an.transforms[0],
            Target,
        ));
    });
    let a = gpu.preview_capture(&session);

    // PostUpdate → queue → next Update.
    gpu.world_mut().resource_mut::<Pending>().0 = Some(rock.clone().untyped());
    gpu.update_n(2);
    let target = {
        let w = gpu.world_mut();
        let mut q = w.query_filtered::<Entity, With<Target>>();
        q.single(w).unwrap()
    };
    assert!(gpu.world().get::<MeshMaterial3d<Rock>>(target).is_some());
    assert!(
        gpu.world()
            .get::<MeshMaterial3d<StandardMaterial>>(target)
            .is_none()
    );
    let b = gpu.preview_capture(&session);
    gpu.assert_images_differ("swap_rock", &a, &b);

    // And back again, several times in a row (one swap per frame).
    for i in 0..4 {
        let h = if i % 2 == 0 {
            standard.clone().untyped()
        } else {
            rock.clone().untyped()
        };
        gpu.world_mut().resource_mut::<Pending>().0 = Some(h);
        gpu.update();
    }
    let c = gpu.preview_capture(&session);
    gpu.assert_images_match("swap_back_rock", &b, &c, Tolerance::Exact);

    // Directly (from a point before PostUpdate): back to StandardMaterial.
    swap_mesh_material(gpu.world_mut(), target, standard.untyped()).unwrap();
    let d = gpu.preview_capture(&session);
    gpu.preview_end(session);
    gpu.assert_images_match("swap_back_standard", &a, &d, Tolerance::Exact);
}
