//! Pixel inspector on the instanced path (prism-sjr.10, `docs/phase-4-design.md` §4.3): a
//! `GpuInstances` of 5 spheres with `InstancedMaterial`; the pixel at the center of instance 1
//! yields a record with `SurfaceInput.instance_index = 1` and its color. Requires the `debug`
//! feature:
//!
//!   cargo test -p prism_instances --features debug --test debug_instanced

use bevy::prelude::*;
use prism_debug::{DebugReports, DebugSelection, RecordPass};
use prism_gpu::GpuBuffer;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/instanced.wesl")]
struct InstancedMat {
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

#[prism_test]
fn pixel_inspector_instanced(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedMat>();
    let placements = gpu.buffer(PLACEMENTS.to_vec());
    let colors = gpu.buffer(COLORS.to_vec());
    let session = gpu.preview_begin(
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
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                InstancedMaterial::new(mat),
                Transform::IDENTITY,
            ));
        },
    );
    gpu.update_n(3);
    let world = gpu.world_mut();
    let (cam, pos) = {
        let mut q = world.query_filtered::<(Entity, &Camera, &GlobalTransform), With<Camera3d>>();
        let (e, camera, gt) = q.iter(world).next().unwrap();
        // Point of sphere 1 closest to the camera (center + radius towards it).
        let c = PLACEMENTS[1].truncate();
        let p = c + (gt.translation() - c).normalize() * 0.6;
        (e, camera.world_to_viewport(gt, p).unwrap().as_uvec2())
    };
    world.insert_resource(DebugSelection::Pixel { camera: cam, pos });
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the instanced pixel report", 120, |w| {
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
        "pixel {pos}: {} fragment(s), instance_index {}, base_color {}",
        report.fragments, rec.input.instance_index, rec.surface.base_color
    );
    assert_eq!(rec.pass, RecordPass::Forward);
    assert_eq!(rec.input.instance_index, 1, "the instance of the draw");
    assert!(
        (rec.surface.base_color - COLORS[1].truncate())
            .abs()
            .max_element()
            <= 1e-5
    );
    assert_eq!(rec.material_name.as_deref(), Some("instanced_mat"));
    gpu.preview_end(session);
}
