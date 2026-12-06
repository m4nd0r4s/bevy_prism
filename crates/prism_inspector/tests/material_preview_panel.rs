//! prism-0cz.22: the Materials panel shows the selected material on a sphere (a `ViewportNode`
//! fed by the preview camera on its own render layer); `SetParam` changes the preview's pixels in
//! the panel; the preview camera is inactive when the panel is not visible.
//!
//!   cargo test -p prism_inspector --test material_preview_panel

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::ui::{IsDefaultUiCamera, UiGlobalTransform};
use prism_asset::prelude::*;
use prism_gpu::TextureFormat;
use prism_inspector::panels::materials::PreviewNode;
use prism_inspector::{InspectorPlugin, InspectorUiCommand, Panel};
use prism_inspector_core::{InspectorCommand, MaterialPreview, PreviewStatus};
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/tinted.wesl")]
struct Tinted {
    #[param]
    tint: LinearRgba,
}

impl Default for Tinted {
    fn default() -> Self {
        Self {
            tint: LinearRgba::new(0.1, 0.1, 0.9, 1.0),
        }
    }
}

const SHADER: &str = "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
import prism_generated::tinted;\n\
fn surface(in: SurfaceInput) -> Surface {\n\
    var s = default_surface();\n\
    s.base_color = tinted::params.tint.rgb;\n\
    s.roughness = 0.6;\n\
    return s;\n\
}\n";

/// Logical rectangle of a UI node.
fn rect(w: &World, e: Entity) -> Rect {
    let node = w.get::<ComputedNode>(e).expect("ComputedNode");
    let t = w.get::<UiGlobalTransform>(e).expect("UiGlobalTransform");
    Rect::from_center_size(
        t.translation * node.inverse_scale_factor,
        node.size() * node.inverse_scale_factor,
    )
}

#[test]
fn materials_panel_previews_the_material_and_follows_set_param() {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.hot_assets()
        .expect("hot_reload")
        .write("materials/tinted.wesl", SHADER);
    gpu.app()
        .add_surface_material_asset::<Tinted>()
        .add_plugins(InspectorPlugin);
    let handle = gpu
        .world_mut()
        .resource_mut::<Assets<Tinted>>()
        .add(Tinted::default());
    let id = handle.id().untyped();
    // The "window" the UI renders to.
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            800,
            600,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    gpu.update_n(2);
    // Closed inspector: no preview scene exists.
    assert!(gpu.world().resource::<MaterialPreview>().camera().is_none());
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    gpu.update_until("the model lists the material", 120, |w| {
        w.resource::<prism_inspector_core::InspectorModel>()
            .materials
            .iter()
            .any(|m| m.id == id)
    });
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(id));
    gpu.update_until("the preview node", 240, |w| {
        w.query::<&PreviewNode>().iter(w).count() == 1
    });
    let camera = gpu.world().resource::<MaterialPreview>().camera().unwrap();
    assert!(gpu.world().get::<Camera>(camera).unwrap().is_active);

    // Let the preview render (pipelines compile) and the panel lay out, then look at the UI image.
    let node = {
        let w = gpu.world_mut();
        w.query_filtered::<Entity, With<PreviewNode>>()
            .single(w)
            .unwrap()
    };
    // The preview image follows the node's physical size.
    gpu.update_n(5);
    let area = rect(gpu.world(), node);
    // The card's preview: 96 px, the box minus its 1 px border.
    assert!(
        (area.width() - 94.0).abs() < 1.5 && (area.height() - 94.0).abs() < 1.5,
        "{area:?}"
    );
    let preview_target = gpu
        .world()
        .resource::<MaterialPreview>()
        .target()
        .unwrap()
        .clone();
    let size = gpu
        .world()
        .resource::<Assets<Image>>()
        .get(&preview_target)
        .unwrap()
        .size();
    assert_eq!(
        size,
        UVec2::new(area.width().round() as u32, area.height().round() as u32),
        "the preview image follows its node"
    );

    let center = area.center();
    let sphere_px = |gpu: &mut GpuTestContext| {
        let img = gpu.capture_target(&target);
        // Center of the sphere and a point inside the node but off the sphere (the middle of its
        // left edge: the corners carry the chips).
        (
            img.pixel(center.x as u32, center.y as u32),
            img.pixel(area.min.x as u32 + 2, center.y as u32),
        )
    };
    let mut seen = None;
    for _ in 0..60 {
        gpu.update_n(3);
        let (c, bg) = sphere_px(&mut gpu);
        let d: i32 = (0..3).map(|k| (c[k] as i32 - bg[k] as i32).abs()).sum();
        if d > 40 {
            seen = Some(c);
            break;
        }
    }
    let blue = seen.expect("the sphere never showed in the panel");
    assert!(blue[2] > blue[0] + 40, "default tint is blue: {blue:?}");

    // SetParam: the preview in the panel turns red.
    gpu.world_mut().write_message(InspectorCommand::SetParam {
        material: id,
        name: "tint".into(),
        value: LinearRgba::new(0.9, 0.1, 0.1, 1.0).into(),
    });
    let mut red = blue;
    for _ in 0..60 {
        gpu.update_n(3);
        red = sphere_px(&mut gpu).0;
        if red[0] > red[2] + 40 {
            break;
        }
    }
    assert!(
        red[0] > red[2] + 40,
        "SetParam did not reach the panel's preview: {red:?}"
    );

    // Another panel: the preview camera goes inactive (no cost); back: active again.
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Compute));
    gpu.update_n(4);
    assert!(!gpu.world().get::<Camera>(camera).unwrap().is_active);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    gpu.update_n(4);
    assert!(gpu.world().get::<Camera>(camera).unwrap().is_active);
    assert_eq!(
        gpu.world().resource::<MaterialPreview>().status,
        PreviewStatus::Showing
    );
    // Closing the inspector also hides it.
    gpu.world_mut()
        .write_message(InspectorUiCommand::Open(false));
    gpu.update_n(4);
    assert!(!gpu.world().get::<Camera>(camera).unwrap().is_active);
}
