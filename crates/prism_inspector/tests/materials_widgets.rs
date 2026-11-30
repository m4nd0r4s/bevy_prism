//! prism-0cz.25: the Materials panel has a drop-down (`FeathersSelect`) for enum variants and for
//! the `blend` (with a cutoff slider while `Masked`), and "Save as…" opens a path dialog with an
//! editable path instead of writing to a fixed one.
//!
//!   cargo test -p prism_inspector --test materials_widgets

use std::sync::Arc;

use bevy::asset::AssetPath;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::feathers::controls::OptionIndex;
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

/// The row entity with `OptionIndex(i)` under the drop-down `select`.
fn option_row(w: &mut World, select: Entity, i: usize) -> Entity {
    let kids: Vec<Entity> = w
        .query::<&Children>()
        .get(w, select)
        .map(|c| c.iter().collect())
        .unwrap_or_default();
    let mut stack = kids;
    while let Some(e) = stack.pop() {
        if w.get::<OptionIndex>(e).is_some_and(|o| o.0 == i) {
            return e;
        }
        if let Some(c) = w.get::<Children>(e) {
            stack.extend(c.iter());
        }
    }
    panic!("drop-down {select} has no option {i}");
}

fn pick(gpu: &mut GpuTestContext, select: Entity, i: usize) {
    let row = option_row(gpu.world_mut(), select, i);
    gpu.world_mut().trigger(ValueChange {
        source: select,
        value: row,
        is_final: true,
    });
    gpu.update_n(3);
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

    // Masked: the blend gets a cutoff slider (the panel is rebuilt with it).
    let blend = widget(&mut gpu, "blend", Part::BlendKind).expect("blend drop-down");
    assert!(widget(&mut gpu, "blend", Part::BlendCutoff).is_none());
    pick(&mut gpu, blend, 1);
    assert_eq!(
        value(&gpu, id, "blend"),
        MatValue::Blend(Blend::Masked(0.5))
    );
    gpu.update_n(3);
    let cutoff = widget(&mut gpu, "blend", Part::BlendCutoff).expect("cutoff slider");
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
    // Another kind: the cutoff slider goes away.
    let blend = widget(&mut gpu, "blend", Part::BlendKind).expect("blend drop-down");
    pick(&mut gpu, blend, 2);
    assert_eq!(value(&gpu, id, "blend"), MatValue::Blend(Blend::AlphaBlend));
    gpu.update_n(3);
    assert!(widget(&mut gpu, "blend", Part::BlendCutoff).is_none());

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
