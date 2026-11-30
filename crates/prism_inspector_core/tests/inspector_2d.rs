//! The inspector model for the 2D materials (prism-0cz.43; `2d` feature), without UI and without
//! a window: a `SurfaceMaterial2d` and a dynamic 2D material from files show up in the model
//! (kind, no lighting model, fields with their sources), `SetParam` changes the pixels of a
//! `Mesh2d`, "Save" rewrites only the changed line (typed and dynamic), `PreviewMaterial` says a
//! 2D material has no (3D) preview, and `AssignMaterial` swaps a 2D entity's material.
//!
//!   cargo test -p prism_inspector_core --features 2d,prism_test/2d --test inspector_2d

use std::sync::Arc;

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore, MatValue};
use prism_inspector_core::*;
use prism_material::MaterialKind;
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets, PreviewScene2d, Rgba8Image};

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/paint2d.wesl")]
struct Paint2d {
    #[param(range = 0.0..=1.0, ui = "color")]
    tint: LinearRgba,
    #[texture]
    pattern: Option<Handle<Image>>,
    #[variant]
    stripes: bool,
}

impl Default for Paint2d {
    fn default() -> Self {
        Self {
            tint: LinearRgba::WHITE,
            pattern: None,
            stripes: false,
        }
    }
}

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

fn setup(name: &str) -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_surface_material_2d_asset::<Paint2d>()
        .add_plugins(DynamicSurfaceMaterial2dPlugin)
        .add_plugins(InspectorCorePlugin);
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    Some((gpu, fs))
}

fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(&format!("load {path}"), 600, |w| {
        let s = w.resource::<AssetServer>();
        if let LoadState::Failed(e) = s.load_state(id) {
            panic!("{path}: {e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    h
}

fn model(gpu: &mut GpuTestContext) -> InspectorModel {
    refresh_now(gpu.world_mut());
    gpu.world().resource::<InspectorModel>().clone()
}

fn send(gpu: &mut GpuTestContext, c: InspectorCommand) {
    gpu.world_mut().write_message(c);
    gpu.update();
}

fn quad(gpu: &mut GpuTestContext, typed: &Handle<Paint2d>) -> Rgba8Image {
    let h = typed.clone();
    gpu.render_preview_2d(PreviewScene2d::Quad, move |world, a| {
        world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
    })
}

#[test]
fn inspector_2d_model_set_param_and_preview() {
    let Some((mut gpu, _fs)) = setup("inspector_2d_model_set_param_and_preview") else {
        return;
    };
    gpu.world_mut().insert_resource(InspectorEnabled(true));
    let typed = load::<Paint2d>(&mut gpu, "materials/paint2d.mat.ron");
    let dynamic = load::<DynamicSurfaceMaterial2d>(&mut gpu, "materials/grad2d_dyn.mat.ron");
    let before = quad(&mut gpu, &typed);

    let m = model(&mut gpu);
    let t = m
        .materials
        .iter()
        .find(|e| e.id == typed.id().untyped())
        .expect("the 2D material is in the model");
    assert_eq!(t.kind, MaterialKind::Mesh2d);
    assert_eq!(t.model, None, "no lighting model in 2D");
    assert!(!t.dynamic);
    assert_eq!(t.name, "paint2d");
    assert_eq!(t.shader, "materials/paint2d.wesl");
    assert_eq!(
        t.path.as_ref().map(|p| p.to_string()).as_deref(),
        Some("materials/paint2d.mat.ron")
    );
    assert!(t.field("tint").is_some() && t.field("stripes").is_some());
    assert_eq!(t.field("tint").unwrap().source, ValueSource::File);
    assert!(
        t.pipelines
            .iter()
            .any(|p| p.label == "prism_material_paint2d_2d"),
        "the 2D pipeline is listed: {:?}",
        t.pipelines
    );
    let d = m
        .materials
        .iter()
        .find(|e| e.id == dynamic.id().untyped())
        .expect("the dynamic 2D material is in the model");
    assert_eq!(d.kind, MaterialKind::Mesh2d);
    assert!(d.dynamic && d.model.is_none());
    assert_eq!(d.type_name, "DynamicSurfaceMaterial2d");
    assert_eq!(
        d.field("blend").unwrap().value,
        MatValue::Blend(Blend::AlphaBlend)
    );

    // SetParam on the typed one changes the pixels (and marks it unsaved).
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: typed.id().untyped(),
            name: "tint".into(),
            value: LinearRgba::new(0.1, 0.9, 0.2, 1.0).into(),
        },
    );
    let after = quad(&mut gpu, &typed);
    gpu.assert_images_differ("inspector_2d_set_param", &before, &after);
    let m = model(&mut gpu);
    assert!(
        m.materials
            .iter()
            .find(|e| e.id == typed.id().untyped())
            .unwrap()
            .unsaved
    );

    // SetParam on the dynamic one (a field and the blend).
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: dynamic.id().untyped(),
            name: "blend".into(),
            value: MatValue::Blend(Blend::Masked(0.3)),
        },
    );
    assert_eq!(
        gpu.world()
            .resource::<Assets<DynamicSurfaceMaterial2d>>()
            .get(&dynamic)
            .unwrap()
            .blend(),
        Blend::Masked(0.3)
    );
    // Reset goes back to the file's/default value.
    send(
        &mut gpu,
        InspectorCommand::ResetParam {
            material: typed.id().untyped(),
            name: "tint".into(),
        },
    );
    let out = gpu
        .world()
        .resource::<InspectorState>()
        .last_outcome()
        .cloned();
    assert!(out.as_ref().is_none_or(|o| o.ok), "{out:?}");

    // The preview scene is 3D: a 2D material says so instead of drawing nothing.
    send(
        &mut gpu,
        InspectorCommand::PreviewMaterial(Some(typed.id().untyped())),
    );
    assert!(
        matches!(
            gpu.world().resource::<MaterialPreview>().status,
            PreviewStatus::Unsupported(ref why) if why.contains("2D")
        ),
        "{:?}",
        gpu.world().resource::<MaterialPreview>().status
    );
    send(
        &mut gpu,
        InspectorCommand::PreviewMaterial(Some(dynamic.id().untyped())),
    );
    assert!(matches!(
        gpu.world().resource::<MaterialPreview>().status,
        PreviewStatus::Unsupported(_)
    ));
    send(&mut gpu, InspectorCommand::PreviewMaterial(None));
}

#[test]
fn inspector_2d_save_and_assign() {
    let Some((mut gpu, fs)) = setup("inspector_2d_save_and_assign") else {
        return;
    };
    let typed = load::<Paint2d>(&mut gpu, "materials/paint2d.mat.ron");
    let dynamic = load::<DynamicSurfaceMaterial2d>(&mut gpu, "materials/grad2d_dyn.mat.ron");
    let changed_lines = |a: &str, b: &str| a.lines().zip(b.lines()).filter(|(x, y)| x != y).count();

    // Save: one changed line each, comments kept (typed and dynamic).
    for (path, id, name, value) in [
        (
            "materials/paint2d.mat.ron",
            typed.id().untyped(),
            "tint",
            MatValue::from(LinearRgba::new(0.2, 0.3, 0.9, 1.0)),
        ),
        (
            "materials/grad2d_dyn.mat.ron",
            dynamic.id().untyped(),
            "tint",
            MatValue::from(LinearRgba::new(0.2, 0.3, 0.9, 1.0)),
        ),
    ] {
        let original = fs.read(path).unwrap();
        send(
            &mut gpu,
            InspectorCommand::SetParam {
                material: id,
                name: name.into(),
                value,
            },
        );
        send(&mut gpu, InspectorCommand::Save { material: id });
        let out = gpu
            .world()
            .resource::<InspectorState>()
            .last_outcome()
            .cloned()
            .expect("outcome");
        assert!(out.ok, "{path}: {out:?}");
        let saved = fs.read(path).unwrap();
        assert_eq!(changed_lines(&original, &saved), 1, "{path}:\n{saved}");
        assert!(
            saved.starts_with("//"),
            "the leading comment is kept:\n{saved}"
        );
    }
    let m = model(&mut gpu);
    assert!(
        m.materials
            .iter()
            .all(|e| !e.unsaved || e.id != typed.id().untyped())
    );

    // AssignMaterial: a 2D entity takes the other 2D material (typed → dynamic → typed).
    let e = gpu
        .world_mut()
        .spawn((Mesh2d::default(), MeshMaterial2d(typed.clone())))
        .id();
    send(
        &mut gpu,
        InspectorCommand::AssignMaterial {
            entity: e,
            material: dynamic.clone().untyped(),
        },
    );
    gpu.update_n(2);
    let w = gpu.world();
    assert!(w.get::<DynamicMaterial2d>(e).is_some());
    assert!(w.get::<MeshMaterial2d<Paint2d>>(e).is_none());
    send(
        &mut gpu,
        InspectorCommand::AssignMaterial {
            entity: e,
            material: typed.clone().untyped(),
        },
    );
    gpu.update_n(2);
    let w = gpu.world();
    assert!(w.get::<DynamicMaterial2d>(e).is_none());
    assert!(w.get::<MeshMaterial2d<Paint2d>>(e).is_some());
}
