//! Debugging of a `DynamicSurfaceMaterial2d` (prism-0cz.42): the type-erased 2D path has the debug
//! binding (`@group(2) @binding(127)`) and the debug variant like the typed 2D materials, so the
//! pixel inspector names the definition, the view modes draw and `Complexity` measures it.
//! Requires both features:
//!
//!   cargo test -p prism_asset --features debug,2d,prism_test/2d --test debug_dynamic2d

use bevy::prelude::*;
use prism_asset::prelude::*;
use prism_debug::{DebugReports, DebugSelection, DebugSettings, DebugView, RecordPass};
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene2d, PreviewSettings2d, prism_test};

fn setup(app: &mut App) {
    app.add_plugins(PrismMaterialPlugin)
        .add_plugins(DynamicSurfaceMaterial2dPlugin);
}

fn grad_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("grad2d", "materials/grad2d.wesl")
        .with_param("tint", prism_asset::MatType::Color)
}

const TINT: LinearRgba = LinearRgba::new(0.2, 0.4, 0.6, 1.0);

#[prism_test]
fn pixel_inspector_and_modes_dynamic_2d(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let session = gpu.preview_begin_2d(
        PreviewScene2d::Quad,
        &PreviewSettings2d::default(),
        |world, a| {
            let mut m = DynamicSurfaceMaterial2d::new(grad_def()).unwrap();
            m.set("tint", TINT).unwrap();
            m.set_blend(Blend::Opaque);
            let h = world
                .resource_mut::<Assets<DynamicSurfaceMaterial2d>>()
                .add(m);
            world.spawn((
                Mesh2d(a.quad.clone()),
                DynamicMaterial2d(h),
                a.transforms[0],
            ));
        },
    );
    gpu.update_n(3);
    let cam = {
        let world = gpu.world_mut();
        world
            .query_filtered::<Entity, With<Camera2d>>()
            .iter(world)
            .next()
            .unwrap()
    };
    let pos = UVec2::new(64, 64);
    gpu.world_mut()
        .insert_resource(DebugSelection::Pixel { camera: cam, pos });
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the dynamic 2D pixel report", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2 && r.pixel.as_ref().is_some_and(|p| !p.records.is_empty())
    });
    let report = gpu
        .world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .unwrap();
    // `grad2d` has alpha = uv.x, so the center fragment is not "opaque" for `visible`.
    let rec = &report.records[0];
    println!(
        "dynamic 2D: {:?} {:?}, base_color {}, alpha {}",
        rec.pass, rec.material_name, rec.surface.base_color, rec.surface.alpha
    );
    assert_eq!(rec.pass, RecordPass::Mesh2d);
    assert_eq!(rec.material_name.as_deref(), Some("grad2d"));
    assert!(
        (rec.surface.base_color - TINT.to_vec3())
            .abs()
            .max_element()
            <= 1e-6
    );
    gpu.world_mut().insert_resource(DebugSelection::None);

    // A view mode and `Complexity` on the dynamic 2D path.
    let lit = gpu.preview_capture(&session);
    gpu.world_mut().resource_mut::<DebugSettings>().view = DebugView::BaseColor;
    gpu.update_n(3);
    let base = gpu.preview_capture(&session);
    // `grad2d` has no emissive, so `BaseColor` is the lit color here: the mode that must differ
    // is the material id.
    let c = base.pixel(64, 64);
    let want = Color::from(TINT).to_srgba();
    println!("BaseColor at the center: {c:?}");
    for (got, want) in c.iter().zip([want.red, want.green, want.blue]) {
        assert!((*got as f32 / 255.0 - want).abs() <= 1.5 / 255.0);
    }
    gpu.world_mut().resource_mut::<DebugSettings>().view = DebugView::MaterialId;
    gpu.update_n(3);
    let ids = gpu.preview_capture(&session);
    gpu.assert_images_differ("dynamic2d_material_id_vs_lit", &lit, &ids);
    gpu.world_mut().resource_mut::<DebugSettings>().view = DebugView::Complexity;
    let mut c = [80, 80, 80, 255];
    for _ in 0..60 {
        gpu.update_n(3);
        c = gpu.preview_capture(&session).pixel(64, 64);
        if c != [80, 80, 80, 255] {
            break;
        }
    }
    println!("Complexity at the center: {c:?}");
    assert_ne!(c, [80, 80, 80, 255], "the dynamic 2D material stays gray");
    gpu.world_mut().resource_mut::<DebugSettings>().view = DebugView::Lit;
    gpu.preview_end(session);
}
