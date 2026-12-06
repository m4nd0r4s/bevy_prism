//! prism-0cz.25: the Materials panel has a drop-down for enum variants and for the `blend` (and a
//! cutoff field that is only enabled while `Masked`), and "Save as…" opens a path dialog with an
//! editable path instead of writing to a fixed one. The controls are the kit's (`EnumField`,
//! `NumberField`): a pick is a `ValueChange<usize>`.
//!
//!   cargo test -p prism_inspector --test materials_widgets

use std::sync::Arc;

use bevy::asset::AssetPath;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui::IsDefaultUiCamera;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore};
use prism_gpu::{GpuType, TextureFormat};
use prism_inspector::panels::materials::{ParamSelect, ParamWidget, Part, SaveButton};
use prism_inspector::panels::save_as::{SaveAsCancel, SaveAsConfirm, SaveAsDialog, SavePathInput};
use prism_inspector::{InspectorPlugin, InspectorUiCommand, Panel};
use prism_inspector_core::{InspectorModel, InspectorState};
use prism_material::fields::MatValue;
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets};

#[derive(GpuType, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[gpu(module = "materials_widgets::modes")]
#[repr(u32)]
enum Mode {
    #[default]
    Plain,
    Mossy,
    Frozen,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/look.wesl")]
struct Look {
    #[param(range = 0.0..=1.0)]
    amount: f32,
    #[variant]
    mode: Mode,
    #[blend]
    blend: Blend,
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

/// Picks option `i` of a drop-down, as a click on its menu entry would: a `ValueChange<usize>`.
fn pick(gpu: &mut GpuTestContext, select: Entity, i: usize) {
    gpu.world_mut().trigger(ValueChange {
        source: select,
        value: i,
        is_final: true,
    });
    gpu.update_n(3);
}

/// Whether the row `key` is disabled (its edit condition is false).
fn row_disabled(gpu: &mut GpuTestContext, key: &str) -> bool {
    let w = gpu.world_mut();
    w.query::<(
        &prism_inspector::widgets::kit::RowKey,
        &prism_inspector::widgets::kit::row::PropertyRow,
    )>()
    .iter(w)
    .find(|(k, _)| k.0 == key)
    .map(|(_, r)| r.disabled.is_some())
    .unwrap_or_else(|| panic!("no row {key}"))
}

fn widget(gpu: &mut GpuTestContext, name: &str, part: Part) -> Option<Entity> {
    let w = gpu.world_mut();
    w.query::<(Entity, &ParamWidget)>()
        .iter(w)
        .find(|(_, p)| p.name == name && p.part == part)
        .map(|(e, _)| e)
}

fn value(gpu: &GpuTestContext, id: bevy::asset::UntypedAssetId, name: &str) -> MatValue {
    gpu.world()
        .resource::<InspectorModel>()
        .materials
        .iter()
        .find(|m| m.id == id)
        .and_then(|m| m.field(name))
        .map(|p| p.value.clone())
        .unwrap_or_else(|| panic!("field {name}"))
}

#[test]
fn enum_and_blend_drop_downs_and_the_save_as_dialog() {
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
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(id));
    // One category (Surface) holds every field, and the first category opens by itself.
    gpu.update_until("the drop-downs", 120, |w| {
        w.query::<&ParamSelect>().iter(w).count() >= 2
    });
    gpu.update_n(3);

    // The enum is a drop-down with the variant names; the blend one has the seven kinds.
    let mode = widget(&mut gpu, "mode", Part::Whole).expect("mode drop-down");
    let blend = widget(&mut gpu, "blend", Part::BlendKind).expect("blend drop-down");
    let opts = |gpu: &GpuTestContext, e| gpu.world().get::<ParamSelect>(e).unwrap().options.clone();
    assert_eq!(opts(&gpu, mode), ["Plain", "Mossy", "Frozen"]);
    assert_eq!(opts(&gpu, blend).len(), 7);
    assert_eq!(value(&gpu, id, "mode"), MatValue::Enum("Plain".into()));

    // Picking an option sets the variant.
    pick(&mut gpu, mode, 2);
    assert_eq!(value(&gpu, id, "mode"), MatValue::Enum("Frozen".into()));
    assert_eq!(handle_mode(&gpu, &handle), Mode::Frozen);

    // Masked: the cutoff row is enabled (it is dimmed, with the reason, for every other kind).
    let blend = widget(&mut gpu, "blend", Part::BlendKind).expect("blend drop-down");
    assert!(widget(&mut gpu, "blend", Part::BlendCutoff).is_some());
    assert!(row_disabled(&mut gpu, "blend.cutoff"));
    pick(&mut gpu, blend, 1);
    assert_eq!(
        value(&gpu, id, "blend"),
        MatValue::Blend(Blend::Masked(0.5))
    );
    gpu.update_n(3);
    assert!(!row_disabled(&mut gpu, "blend.cutoff"));
    let cutoff = widget(&mut gpu, "blend", Part::BlendCutoff).expect("cutoff field");
    gpu.world_mut().trigger(ValueChange {
        source: cutoff,
        value: 0.25f32,
        is_final: true,
    });
    gpu.update_n(2);
    assert_eq!(
        value(&gpu, id, "blend"),
        MatValue::Blend(Blend::Masked(0.25))
    );
    // Another kind: the cutoff row is disabled again.
    let blend = widget(&mut gpu, "blend", Part::BlendKind).expect("blend drop-down");
    pick(&mut gpu, blend, 2);
    assert_eq!(value(&gpu, id, "blend"), MatValue::Blend(Blend::AlphaBlend));
    gpu.update_n(3);
    assert!(row_disabled(&mut gpu, "blend.cutoff"));

    // "Save as…" (the material has no file): opens the path dialog, with the default path.
    let save = {
        let w = gpu.world_mut();
        w.query::<(Entity, &SaveButton)>()
            .iter(w)
            .map(|(e, b)| (e, b.save_as.clone()))
            .next()
            .expect("Save button")
    };
    let default_path = save.1.expect("a material created in code opens the dialog");
    assert!(
        default_path.ends_with("_inspector.mat.ron"),
        "{default_path}"
    );
    gpu.world_mut().trigger(Activate { entity: save.0 });
    gpu.update_n(3);
    let (_dialog, input) = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &SaveAsDialog, &SavePathInput)>();
        let v: Vec<_> = q.iter(w).map(|(e, _, i)| (e, i.0)).collect();
        assert_eq!(v.len(), 1, "the dialog is open");
        v[0]
    };
    assert_eq!(
        gpu.world()
            .get::<EditableText>(input)
            .unwrap()
            .value()
            .to_string(),
        default_path
    );

    // Cancel: no file is written and the dialog goes away.
    let cancel = {
        let w = gpu.world_mut();
        w.query_filtered::<Entity, With<SaveAsCancel>>()
            .single(w)
            .unwrap()
    };
    gpu.world_mut().trigger(Activate { entity: cancel });
    gpu.update_n(2);
    assert_eq!(
        gpu.world_mut()
            .query::<&SaveAsDialog>()
            .iter(gpu.world())
            .count(),
        0
    );
    assert!(fs.read(&default_path).is_none());

    // Open again, type another path (without the extension), confirm.
    gpu.world_mut().trigger(Activate { entity: save.0 });
    gpu.update_n(3);
    let input = {
        let w = gpu.world_mut();
        w.query::<&SavePathInput>().single(w).unwrap().0
    };
    {
        let mut t = gpu.world_mut().get_mut::<EditableText>(input).unwrap();
        t.queue_edit(TextEdit::SelectAll);
        t.queue_edit(TextEdit::Insert("materials/my_look".into()));
    }
    gpu.update_n(3);
    assert_eq!(
        gpu.world()
            .get::<EditableText>(input)
            .unwrap()
            .value()
            .to_string(),
        "materials/my_look"
    );
    let confirm = {
        let w = gpu.world_mut();
        w.query_filtered::<Entity, With<SaveAsConfirm>>()
            .single(w)
            .unwrap()
    };
    gpu.world_mut().trigger(Activate { entity: confirm });
    gpu.update_n(3);
    let written = fs
        .read("materials/my_look.mat.ron")
        .expect("the typed path was written");
    assert!(
        written.contains("Frozen") && written.contains("AlphaBlend"),
        "{written}"
    );
    assert!(
        fs.read(&default_path).is_none(),
        "the default path stays unused"
    );
    assert_eq!(
        gpu.world_mut()
            .query::<&SaveAsDialog>()
            .iter(gpu.world())
            .count(),
        0,
        "the dialog closes after saving"
    );
    let out = gpu
        .world()
        .resource::<InspectorState>()
        .last_outcome()
        .cloned()
        .expect("outcome");
    assert!(out.ok && out.message.contains("my_look.mat.ron"), "{out:?}");
}

fn handle_mode(gpu: &GpuTestContext, h: &Handle<Look>) -> Mode {
    gpu.world().resource::<Assets<Look>>().get(h).unwrap().mode
}
