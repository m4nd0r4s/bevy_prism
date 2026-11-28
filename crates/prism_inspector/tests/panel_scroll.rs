//! prism-0cz.53: every inspector panel scrolls vertically (wheel/trackpad = `PointerScroll`) and
//! stays bounded to the window height, also after a resize. A material with 24 params has the
//! last one off the panel; scrolling brings it inside.
//!
//!   cargo test -p prism_inspector --test panel_scroll

use bevy::camera::{ImageRenderTarget, NormalizedRenderTarget, RenderTarget};
use bevy::input::mouse::MouseScrollUnit;
use bevy::input::touch::TouchPhase;
use bevy::picking::backend::HitData;
use bevy::picking::events::{Pointer, PointerScroll};
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::ui::UiGlobalTransform;
use prism_asset::prelude::*;
use prism_gpu::TextureFormat;
use prism_inspector::panels::materials::ParamWidget;
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/wide.wesl")]
struct Wide {
    #[param]
    p00: f32,
    #[param]
    p01: f32,
    #[param]
    p02: f32,
    #[param]
    p03: f32,
    #[param]
    p04: f32,
    #[param]
    p05: f32,
    #[param]
    p06: f32,
    #[param]
    p07: f32,
    #[param]
    p08: f32,
    #[param]
    p09: f32,
    #[param]
    p10: f32,
    #[param]
    p11: f32,
    #[param]
    p12: f32,
    #[param]
    p13: f32,
    #[param]
    p14: f32,
    #[param]
    p15: f32,
    #[param]
    p16: f32,
    #[param]
    p17: f32,
    #[param]
    p18: f32,
    #[param]
    p19: f32,
    #[param]
    p20: f32,
    #[param]
    p21: f32,
    #[param]
    p22: f32,
    #[param]
    p23: f32,
}

const WIDE_SHADER: &str = "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
fn surface(in: SurfaceInput) -> Surface { return default_surface(); }\n";

/// Logical rectangle (top-left, size) of a UI node.
fn rect(w: &World, e: Entity) -> Rect {
    let node = w.get::<ComputedNode>(e).expect("ComputedNode");
    let t = w.get::<UiGlobalTransform>(e).expect("UiGlobalTransform");
    let size = node.size() * node.inverse_scale_factor;
    let center = t.translation * node.inverse_scale_factor;
    Rect::from_center_size(center, size)
}

fn scroll(gpu: &mut GpuTestContext, over: Entity, cam: Entity, lines: f32) {
    let ev = PointerScroll {
        entity: over,
        pointer: Pointer::new(
            PointerId::Mouse,
            bevy::picking::pointer::Location {
                target: NormalizedRenderTarget::None {
                    width: 1,
                    height: 1,
                },
                position: Vec2::ZERO,
            },
        ),
        unit: MouseScrollUnit::Line,
        x: 0.0,
        y: -lines,
        hit: HitData::new(cam, 0.0, None, None),
        phase: TouchPhase::Moved,
    };
    gpu.world_mut().trigger(ev);
    gpu.update_n(2);
}

#[test]
fn materials_panel_params_scroll_into_view() {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.hot_assets()
        .expect("hot_reload")
        .write("materials/wide.wesl", WIDE_SHADER);
    gpu.app()
        .add_surface_material_asset::<Wide>()
        .add_plugins(InspectorPlugin);
    let handle = gpu
        .world_mut()
        .resource_mut::<Assets<Wide>>()
        .add(Wide::default());
    let id = handle.id();
    // The "window": a 800x400 image the UI renders to.
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            800,
            400,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let cam = gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Open(true));
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(id.untyped()));
    gpu.update_until("the 24 params", 120, |w| {
        w.query::<&ParamWidget>()
            .iter(w)
            .filter(|p| p.name.starts_with('p'))
            .count()
            >= 24
    });
    gpu.update_n(3);
    let (root, area) = {
        let ui = gpu.world().resource::<InspectorUi>();
        (
            ui.root().unwrap(),
            ui.scroll_area(Panel::Materials).unwrap(),
        )
    };
    let last = {
        let w = gpu.world_mut();
        w.query::<(Entity, &ParamWidget)>()
            .iter(w)
            .find(|(_, p)| p.name == "p23")
            .map(|(e, _)| e)
            .expect("widget of the last param")
    };
    let first = {
        let w = gpu.world_mut();
        w.query::<(Entity, &ParamWidget)>()
            .iter(w)
            .find(|(_, p)| p.name == "p00")
            .map(|(e, _)| e)
            .unwrap()
    };

    // Bounded to the window (400 px), and the last param is off the panel.
    let panel = rect(gpu.world(), area);
    let root_rect = rect(gpu.world(), root);
    assert!(root_rect.height() <= 400.5, "root {root_rect:?}");
    assert!(panel.max.y <= 400.5, "scroll area {panel:?}");
    let before = rect(gpu.world(), last);
    assert!(
        before.min.y >= panel.max.y,
        "last {before:?} inside {panel:?}"
    );

    // Wheel over the first widget (a deep child): it propagates up to the scroll area.
    for _ in 0..40 {
        scroll(&mut gpu, first, cam, 5.0);
    }
    let panel = rect(gpu.world(), area);
    let after = rect(gpu.world(), last);
    assert!(
        after.min.y >= panel.min.y - 0.5 && after.max.y <= panel.max.y + 0.5,
        "last {after:?} not inside {panel:?} after scrolling"
    );
    assert!(
        gpu.world().get::<ScrollPosition>(area).unwrap().y > 0.0,
        "ScrollPosition did not change"
    );

    // And back up with the wheel in the other direction.
    for _ in 0..80 {
        scroll(&mut gpu, last, cam, -5.0);
    }
    assert_eq!(gpu.world().get::<ScrollPosition>(area).unwrap().y, 0.0);

    // Window resize (400 -> 250): the panel follows and still scrolls to the last param.
    gpu.world_mut()
        .resource_mut::<Assets<Image>>()
        .get_mut(&target)
        .unwrap()
        .resize(bevy::render::render_resource::Extent3d {
            width: 800,
            height: 250,
            depth_or_array_layers: 1,
        });
    gpu.update_n(4);
    let panel = rect(gpu.world(), area);
    assert!(panel.max.y <= 250.5, "after the resize {panel:?}");
    for _ in 0..80 {
        scroll(&mut gpu, first, cam, 5.0);
    }
    let panel = rect(gpu.world(), area);
    let after = rect(gpu.world(), last);
    assert!(
        after.min.y >= panel.min.y - 0.5 && after.max.y <= panel.max.y + 0.5,
        "last {after:?} not inside {panel:?} after the resize"
    );

    // Every panel has a scroll area bounded to the (resized) window.
    for p in Panel::ALL {
        gpu.world_mut().write_message(InspectorUiCommand::Show(p));
        gpu.update_n(3);
        let area = gpu
            .world()
            .resource::<InspectorUi>()
            .scroll_area(p)
            .unwrap();
        assert!(
            gpu.world()
                .get::<bevy::ui_widgets::ScrollArea>(area)
                .is_some(),
            "{p:?}: no ScrollArea"
        );
        let r = rect(gpu.world(), area);
        assert!(r.height() > 0.0 && r.max.y <= 250.5, "{p:?}: {r:?}");
    }
}
