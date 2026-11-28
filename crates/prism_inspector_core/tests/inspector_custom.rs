//! Inspector and `model = Custom` (prism-0cz.1, `docs/phase-5-design.md` §7, wave 2): the material
//! shows up in the inspector model with its shading model, and the pixel inspector records the `lit`
//! of the custom lighting loop (zero direct light + constant ambient: `lit` = ambient × exposure).
//!
//!   cargo test -p prism_inspector_core --features debug --test inspector_custom

use bevy::camera::Exposure;
use bevy::prelude::*;
use prism_debug::{DebugReports, DebugSelection, RecordPass};
use prism_inspector_core::*;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/toon_probe.wesl", model = Custom)]
struct ToonProbe {
    #[param]
    ambient: Vec4,
}

/// Target `lit` (linear, after exposure).
const TARGET: Vec3 = Vec3::new(0.4, 0.2, 0.1);
const CENTER: UVec2 = UVec2::new(128, 128);

#[prism_test]
fn inspector_shows_custom_model_and_lit(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_surface_material::<ToonProbe>()
        .add_plugins(InspectorCorePlugin);
    gpu.world_mut().insert_resource(InspectorEnabled(true));
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            let e = world
                .query_filtered::<Option<&Exposure>, With<Camera3d>>()
                .iter(world)
                .next()
                .map(|e| e.copied().unwrap_or_default().exposure())
                .expect("preview camera");
            let h = world.resource_mut::<Assets<ToonProbe>>().add(ToonProbe {
                ambient: (TARGET / e).extend(0.0),
            });
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                MeshMaterial3d(h),
                anchors.transforms[0],
            ));
        },
    );
    let cam = {
        let world = gpu.world_mut();
        world
            .query_filtered::<Entity, With<Camera3d>>()
            .iter(world)
            .next()
            .expect("camera")
    };
    gpu.world_mut().insert_resource(DebugSelection::Pixel {
        camera: cam,
        pos: CENTER,
    });
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the pixel inspector report", 300, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2
            && r.pixel
                .as_ref()
                .is_some_and(|p| p.visible_record().is_some_and(|v| v.complete))
    });
    let report = gpu
        .world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .unwrap();
    let rec = report.visible_record().unwrap();
    assert_eq!(rec.material_name.as_deref(), Some("toon_probe"));
    assert_eq!(rec.pass, RecordPass::Forward);
    let lit = rec.lit.expect("lit in forward");
    println!("lit of pixel {CENTER}: {lit:?} (expected {TARGET:?})");
    assert!(
        (lit.truncate() - TARGET).abs().max_element() <= 1e-4,
        "lit {lit:?} ≠ ambient × exposure {TARGET:?}"
    );
    // The inspector model shows the material with its shading model.
    let m = gpu.world().resource::<InspectorModel>().clone();
    let entry = m
        .materials
        .iter()
        .find(|e| e.name == "toon_probe")
        .unwrap_or_else(|| panic!("toon_probe missing from the model: {:#?}", m.materials));
    assert_eq!(entry.model, Some(ShadingModel::Custom));
    assert!(
        m.materials
            .iter()
            .filter(|e| e.type_name == "StandardMaterial")
            .all(|e| e.model.is_none())
    );
    gpu.preview_end(session);
}
