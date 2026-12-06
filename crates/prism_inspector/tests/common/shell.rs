//! The shell's rig: the inspector (all of it) over a small 3D scene, rendered into an image at a
//! window size and a display scale, driven by the synthetic pointer and keyboard of `UiDriver`.
#![allow(dead_code)]

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use prism_asset::prelude::*;
use prism_inspector::testing::{UiConfig, UiDriver};
use prism_inspector::theme::{default_color, token};
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_material::prelude::*;
use prism_test::GpuTestConfig;

/// A material with a few params, so the Materials panel has something to list.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/look.wesl")]
pub struct Look {
    #[param(range = 0.0..=1.0)]
    pub moss_amount: f32,
    #[param(range = 0.0..=1.0)]
    pub roughness: f32,
    #[param]
    pub tint: LinearRgba,
    #[param]
    pub scale: Vec3,
}

const SHADER: &str = "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
fn surface(in: SurfaceInput) -> Surface { return default_surface(); }\n";

/// A backdrop color: a token, darkened (the scene is only there to be drawn over).
fn scene_color(t: bevy::feathers::theme::ThemeToken, k: f32) -> Color {
    let c = default_color(t).to_linear();
    Color::linear_rgb(c.red * k, c.green * k, c.blue * k)
}

/// The inspector over a scene, in a window of `size` at display scale `dpr`.
pub fn shell_rig(name: &str, size: Vec2, dpr: f32) -> Option<UiDriver> {
    let mut ui = UiDriver::with_setup(
        name,
        UiConfig {
            size,
            dpr,
            ..default()
        },
        GpuTestConfig {
            hot_reload: true,
            ..default()
        },
        |gpu| {
            gpu.hot_assets()
                .expect("hot_reload")
                .write("materials/look.wesl", SHADER);
        },
        |app| {
            app.add_surface_material_asset::<Look>()
                .add_plugins(InspectorPlugin);
        },
    )?;
    // Three materials; the handles stay alive for the whole test.
    for (i, (moss, rough)) in [(0.35, 0.6), (0.1, 0.9), (0.8, 0.3)]
        .into_iter()
        .enumerate()
    {
        let h = ui.world_mut().resource_mut::<Assets<Look>>().add(Look {
            moss_amount: moss,
            roughness: rough,
            tint: LinearRgba::new(0.3 + 0.2 * i as f32, 0.7, 0.3, 1.0),
            scale: Vec3::ONE,
        });
        std::mem::forget(h);
    }
    // The scene under the UI: a ground, a sphere, a light, drawn into the same image first.
    let target = ui.target().clone();
    {
        let w = ui.world_mut();
        let ground = w
            .resource_mut::<Assets<Mesh>>()
            .add(Plane3d::default().mesh().size(40.0, 40.0));
        let ball = w.resource_mut::<Assets<Mesh>>().add(Sphere::new(1.0));
        let green = w
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: scene_color(token::ACCENT_TOOLS, 0.55),
                perceptual_roughness: 0.95,
                ..default()
            });
        let wood = w
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: scene_color(token::ACCENT_MATERIALS, 0.55),
                ..default()
            });
        w.spawn((Mesh3d(ground), MeshMaterial3d(green)));
        w.spawn((
            Mesh3d(ball),
            MeshMaterial3d(wood),
            Transform::from_xyz(-3.0, 1.0, -2.0),
        ));
        w.spawn((
            DirectionalLight {
                illuminance: 9000.0,
                ..default()
            },
            Transform::from_xyz(4.0, 8.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
        ));
        w.spawn((
            Camera3d::default(),
            Camera {
                order: -1,
                clear_color: ClearColorConfig::Custom(scene_color(token::STATUS_INFO, 0.7)),
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget {
                handle: target,
                scale_factor: 1.0,
            }),
            Transform::from_xyz(0.0, 2.2, 7.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
        ));
    }
    // The UI camera draws over the scene: it must not clear it.
    {
        let w = ui.world_mut();
        let mut q = w.query_filtered::<&mut Camera, With<Camera2d>>();
        for mut cam in q.iter_mut(w) {
            cam.clear_color = ClearColorConfig::None;
        }
    }
    // The stage has a background of its own; the scene shows through instead.
    let stage = ui.stage();
    ui.world_mut()
        .entity_mut(stage)
        .remove::<bevy::feathers::theme::ThemeBackgroundColor>()
        .insert(BackgroundColor(Color::NONE));
    ui.wait_frames(2);
    Some(ui)
}

/// Opens the inspector on `panel` and waits until the page is ready and has had a few frames.
pub fn open_on(ui: &mut UiDriver, panel: Panel) {
    ui.world_mut().write_message(InspectorUiCommand::Open(true));
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(panel));
    ui.wait_until("the page", 60, |w| {
        w.resource::<InspectorUi>().details(panel).is_some()
    });
    ui.wait_frames(6);
}

/// Shows `panel` and waits for its page.
pub fn show(ui: &mut UiDriver, panel: Panel) {
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(panel));
    ui.wait_until("the page", 60, |w| {
        w.resource::<InspectorUi>().details(panel).is_some()
    });
    ui.wait_frames(6);
}
