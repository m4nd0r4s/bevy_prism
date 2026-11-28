//! Pixel inspector on a `DynamicSurfaceMaterial` (Phase 4 §4.1/§4.3, basis of the Wave 5 `lava`
//! demo): with the `debug` feature, the type-erased path also has binding 127 and the debug
//! variant. Requires the feature:
//!
//!   cargo test -p prism_asset --features debug --test debug_dynamic

mod common;

use bevy::prelude::*;
use common::pebble_def;
use prism_asset::prelude::*;
use prism_debug::{DebugReports, DebugSelection};
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

#[prism_test]
fn pixel_inspector_dynamic(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let tint = LinearRgba::new(0.2, 0.3, 0.8, 1.0);
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            let mut p = DynamicSurfaceMaterial::new(pebble_def()).unwrap();
            p.set("tint", tint).unwrap();
            let h = world
                .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                .add(p);
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                DynamicMaterial3d(h),
                anchors.transforms[0],
            ));
        },
    );
    gpu.update_n(3);
    let cam = {
        let world = gpu.world_mut();
        world
            .query_filtered::<Entity, With<Camera3d>>()
            .iter(world)
            .next()
            .unwrap()
    };
    gpu.world_mut().insert_resource(DebugSelection::Pixel {
        camera: cam,
        pos: UVec2::new(128, 128),
    });
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the dynamic material's pixel report", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2 && r.pixel.as_ref().is_some_and(|p| p.visible.is_some())
    });
    let report = gpu
        .world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .unwrap();
    let rec = report.visible_record().unwrap();
    println!(
        "dynamic: material {:?}, base_color {}, roughness {}",
        rec.material_name, rec.surface.base_color, rec.surface.roughness
    );
    assert_eq!(rec.material_name.as_deref(), Some("pebble"));
    assert!(
        (rec.surface.base_color - tint.to_vec3())
            .abs()
            .max_element()
            <= 1e-5
    );
    assert!((rec.surface.roughness - 0.35).abs() <= 1e-6);
    gpu.preview_end(session);
}
