//! The `bevy_dev_tools` overlay in the mode cycle (prism-sjr.31, `docs/phase-4-design.md` §4.5):
//! after Prism's last mode (`NanInf`), `F5` goes through the overlay modes the camera
//! supports and back to `Lit`; golden of `Depth`.
//!
//!   cargo test -p prism_inspector --test debug_overlay

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::core_pipeline::prepass::DepthPrepass;
use bevy::prelude::*;
use prism_bevy_compat::debug_overlay::{CurrentOverlay, OverlayMode};
use prism_debug::DebugView;
use prism_gpu::TextureFormat;
use prism_inspector::{CurrentView, InspectorPlugin, ViewCommand, ViewSelection};
use prism_test::{GpuTestContext, Tolerance};

#[test]
fn debug_overlay_in_view_cycle() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app().add_plugins(InspectorPlugin);
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            128,
            96,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let sphere = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Sphere::new(0.6).mesh().uv(48, 32));
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::from_color(Color::from(
            bevy::color::palettes::css::TOMATO,
        )));
    gpu.spawn((Mesh3d(sphere), MeshMaterial3d(mat)));
    gpu.spawn((
        DirectionalLight::default(),
        Transform::from_xyz(1.0, 2.0, 1.5).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    gpu.spawn((
        Camera3d::default(),
        DepthPrepass,
        Msaa::Off,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
        Transform::from_xyz(0.0, 0.0, 2.2).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let lit = gpu.capture_target(&target);

    let cycle = |gpu: &mut GpuTestContext| {
        gpu.world_mut().write_message(ViewCommand::Cycle);
        gpu.update();
        gpu.world().resource::<CurrentView>().0
    };
    // Prism's 11 modes after Lit.
    for v in DebugView::ALL.into_iter().skip(1) {
        assert_eq!(cycle(&mut gpu), ViewSelection::Prism(v));
    }
    // Depth only: the camera has no normal or motion vector prepass.
    assert_eq!(cycle(&mut gpu), ViewSelection::Overlay(OverlayMode::Depth));
    assert_eq!(
        gpu.world().resource::<CurrentOverlay>().0,
        Some(OverlayMode::Depth)
    );
    let depth = gpu.capture_target(&target);
    gpu.assert_images_differ("overlay_depth_vs_lit", &lit, &depth);
    gpu.assert_golden("debug_overlay_depth", &depth, Tolerance::Exact);
    // And back to Lit (the overlay turns off).
    assert_eq!(cycle(&mut gpu), ViewSelection::Prism(DebugView::Lit));
    assert_eq!(gpu.world().resource::<CurrentOverlay>().0, None);
    let back = gpu.capture_target(&target);
    gpu.assert_images_match("overlay_off", &lit, &back, Tolerance::Exact);
}
