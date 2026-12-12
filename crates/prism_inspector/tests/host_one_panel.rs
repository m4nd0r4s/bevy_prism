//! Spike P0 of the Studio (`docs/spikes/studio-p0.md`): the Materials panel mounted into a node the
//! host made, with no shell (the inspector is never opened). Its systems fill the page, an edit
//! reaches the material and is undoable, and a toast shows without the shell.
//!
//!   cargo test -p prism_inspector --test host_one_panel

use std::sync::Arc;

use bevy::asset::AssetPath;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::ui_widgets::ValueChange;
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore};
use prism_gpu::TextureFormat;
use prism_inspector::mount::{mount_panel, unmount_panel};
use prism_inspector::panels::materials::{ParamWidget, Part};
use prism_inspector::widgets::kit::{ShowToast, Toasts};
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::{InspectorCommand, InspectorModel, UndoScope, UndoStack};
use prism_material::fields::MatValue;
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/look.wesl")]
struct Look {
    #[param(range = 0.0..=1.0)]
    amount: f32,
}

const SHADER: &str = "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
fn surface(in: SurfaceInput) -> Surface { return default_surface(); }\n";

struct MemStore(HotAssets);

impl MatStore for MemStore {
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String> {
        self.0
            .read(&path.path().to_string_lossy())
            .ok_or_else(|| format!("{path}: does not exist"))
    }
    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String> {
        self.0.write(&path.path().to_string_lossy(), text);
        Ok(())
    }
}

fn amount(gpu: &GpuTestContext, id: bevy::asset::UntypedAssetId) -> f32 {
    let model = gpu.world().resource::<InspectorModel>();
    let m = model
        .materials
        .iter()
        .find(|m| m.id == id)
        .expect("material");
    match m.field("amount").map(|p| p.value.clone()) {
        Some(MatValue::F32(v)) => v,
        other => panic!("amount: {other:?}"),
    }
}

#[test]
fn materials_mounts_in_a_host_node_without_the_shell() {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    fs.write("materials/look.wesl", SHADER);
    gpu.app()
        .add_surface_material_asset::<Look>()
        .add_plugins(InspectorPlugin);
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    // The handle keeps the asset alive: the model lists only what is held.
    let handle = gpu
        .world_mut()
        .resource_mut::<Assets<Look>>()
        .add(Look::default());
    let id = handle.id().untyped();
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
            handle: target,
            scale_factor: 1.0,
        }),
    ));
    // The host's own node: this is the only thing the panel is given.
    let slot = gpu
        .world_mut()
        .spawn(Node {
            width: px(480),
            height: px(600),
            flex_direction: FlexDirection::Column,
            ..default()
        })
        .id();
    gpu.update_n(2);
    let body = mount_panel(gpu.world_mut(), Panel::Materials, slot).expect("registered");
    assert_eq!(
        gpu.world().get::<ChildOf>(body).map(|c| c.parent()),
        Some(slot)
    );
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(id));
    gpu.update_until("the fields", 120, |w| {
        w.query::<&ParamWidget>()
            .iter(w)
            .any(|p| p.name == "amount")
    });
    gpu.update_n(3);
    // No shell: the zone, the tabs and the status bar were never built.
    assert!(gpu.world().resource::<InspectorUi>().shell().is_none());

    // An edit goes through the panel's observers and the core's commands, and is undoable.
    let w = {
        let world = gpu.world_mut();
        world
            .query::<(Entity, &ParamWidget)>()
            .iter(world)
            .find(|(_, p)| p.name == "amount" && p.part == Part::Whole)
            .map(|(e, _)| e)
            .expect("amount field")
    };
    gpu.world_mut().trigger(ValueChange {
        source: w,
        value: 0.75f32,
        is_final: true,
    });
    gpu.update_n(3);
    assert_eq!(amount(&gpu, id), 0.75);
    assert!(gpu.world().resource::<UndoStack>().recorded > 0);
    gpu.world_mut()
        .write_message(InspectorCommand::Undo(UndoScope::Material(id)));
    gpu.update_n(3);
    assert_eq!(amount(&gpu, id), 0.0);

    // A toast shows without the shell (the kit owns the card, the host would own the place).
    gpu.world_mut()
        .trigger(ShowToast::info("Hosted", "no shell"));
    gpu.update_n(2);
    assert!(!gpu.world().resource::<Toasts>().is_idle());

    // Unmounting despawns the page and stops the panel's systems.
    unmount_panel(gpu.world_mut(), Panel::Materials);
    gpu.update_n(2);
    assert!(gpu.world().get_entity(body).is_err());
    assert!(!gpu.world().resource::<InspectorUi>().open);
    drop(handle);
}
