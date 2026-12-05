//! `.mat.ron` save-back (prism-sjr.6, `docs/phase-4-design.md` §2.5 a–e), on the hot reload
//! harness's in-memory asset source (the test's `MatStore` writes to the same `Dir`).
//!
//! (a) saving without edits = identical bytes; (b) editing one value changes exactly one line;
//! (c) comments and order are preserved; (d) a new field adds one line; (e) the saved file,
//! reloaded = the edited material (`Exact` golden). Also: inheritance (only what differs from the
//! parent is written), "save as" for a material created in code (decision P2), the dynamic
//! material and `type:` as the Rust path (decision P1).
//!
//!   cargo test -p prism_asset --test mat_save

mod common;

use std::sync::Arc;

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use common::{Rock, changed_lines};
use prism_asset::{
    DynamicSurfaceMaterial, MatFields, MatSaveStore, MatStore, MatValue, SurfaceMaterialRegistry,
    save_material, save_material_as,
};
use prism_material::prelude::*;
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSettings, Tolerance,
};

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

fn hot() -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return None;
    };
    common::setup(gpu.app());
    let fs = gpu.hot_assets().unwrap().clone();
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    Some((gpu, fs))
}

fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(path, 600, |w| {
        let s = w.resource::<AssetServer>();
        if let LoadState::Failed(e) = s.load_state(id) {
            panic!("{path}: {e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    h
}

fn set(
    gpu: &mut GpuTestContext,
    id: impl Into<bevy::asset::UntypedAssetId>,
    name: &str,
    v: MatValue,
) {
    let id = id.into();
    let entry = gpu
        .world()
        .resource::<SurfaceMaterialRegistry>()
        .by_id(id)
        .cloned()
        .expect("registered");
    (entry.set)(gpu.world_mut(), id, name, &v).unwrap();
}

#[test]
fn ron_doc_save_round_trip_and_one_line() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/rock.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<Rock>(&mut gpu, path);

    // (a) no edits: nothing written, identical bytes.
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "{:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);

    // (b)(c) one value: one line; comments and order are kept.
    set(&mut gpu, h.id(), "moss_amount", MatValue::F32(0.85));
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let saved = fs.read(path).unwrap();
    assert_eq!(r.written, ["moss_amount"]);
    assert_eq!(changed_lines(&original, &saved), 1, "{saved}");
    assert!(saved.contains("moss_amount: 0.85,"), "{saved}");
    for c in [
        "// Base rock",
        "// the material name (or the Rust path of the type)",
        "// stone color",
    ] {
        assert!(saved.contains(c), "comment `{c}` lost:\n{saved}");
    }
    let order =
        |t: &str| ["tint", "moss_amount", "uv_scale"].map(|k| t.find(&format!("{k}:")).unwrap());
    let o = order(&saved);
    assert!(o[0] < o[1] && o[1] < o[2], "field order changed:\n{saved}");

    // (d) new field (the blend, absent from the file): one more line.
    set(
        &mut gpu,
        h.id(),
        "blend",
        MatValue::Blend(Blend::Masked(0.5)),
    );
    save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let with_blend = fs.read(path).unwrap();
    assert_eq!(
        with_blend.lines().count(),
        saved.lines().count() + 1,
        "{with_blend}"
    );
    assert!(
        with_blend.contains("    blend: Masked(0.5),\n"),
        "{with_blend}"
    );
    // Going back to the inherited value keeps the line (does not erase intent), with the new value.
    set(&mut gpu, h.id(), "blend", MatValue::Blend(Blend::Opaque));
    save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let back = fs.read(path).unwrap();
    assert!(back.contains("    blend: Opaque,\n"), "{back}");
    assert_eq!(changed_lines(&with_blend, &back), 1);
}

#[test]
fn ron_doc_saved_file_reloads_equal() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/rock.mat.ron";
    let h = load::<Rock>(&mut gpu, path);
    set(&mut gpu, h.id(), "moss_amount", MatValue::F32(0.95));
    set(
        &mut gpu,
        h.id(),
        "tint",
        MatValue::Color(LinearRgba::new(0.3, 0.33, 0.6, 1.0)),
    );
    let edited = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&h)
        .unwrap()
        .clone();
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["moss_amount", "tint"]);

    // (e) reloading the saved file (as the watcher would) = the edited material.
    fs.modify(path, &r.text);
    let reloaded: Handle<Rock> = gpu.world().resource::<AssetServer>().load(path);
    assert_eq!(reloaded.id(), h.id());
    // Clobber the in-memory value: only the reload brings it back.
    set(&mut gpu, h.id(), "moss_amount", MatValue::F32(0.0));
    gpu.update_until("the reload of the saved file", 300, |w| {
        w.resource::<Assets<Rock>>().get(&h).unwrap().moss_amount == 0.95
    });
    let from_file = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&h)
        .unwrap()
        .clone();
    assert_eq!(from_file.mat_read(), edited.mat_read());
    let s = PreviewSettings::default();
    let a = gpu.render_preview_with(PreviewScene::Sphere, &s, |w, an| {
        w.spawn((
            Mesh3d(an.sphere.clone()),
            MeshMaterial3d(h.clone()),
            an.transforms[0],
        ));
    });
    let b = gpu.render_material_preview(edited, PreviewScene::Sphere);
    gpu.assert_images_match("save_reload", &a, &b, Tolerance::Exact);
    gpu.assert_golden("save_reload", &a, Tolerance::Exact);
}

#[test]
fn save_writes_only_what_differs_from_parent() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/rock_mossy.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<Rock>(&mut gpu, path);
    // Equal to the inherited value: nothing to write.
    let parent_tint = gpu.world().resource::<Assets<Rock>>().get(&h).unwrap().tint;
    set(&mut gpu, h.id(), "tint", MatValue::Color(parent_tint));
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty());
    assert_eq!(fs.read(path).unwrap(), original);
    // Different from the parent: goes into the file's section.
    set(
        &mut gpu,
        h.id(),
        "uv_scale",
        MatValue::Vec2(Vec2::splat(5.0)),
    );
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["uv_scale"]);
    let saved = fs.read(path).unwrap();
    assert!(
        saved.contains("params: ( moss_amount: 0.9, uv_scale: (5.0, 5.0) )"),
        "{saved}"
    );
    assert!(saved.starts_with("// Inherits from rock.mat.ron"));
}

#[test]
fn save_as_new_file_for_code_material() {
    let Some((mut gpu, fs)) = hot() else { return };
    let server = gpu.world().resource::<AssetServer>().clone();
    let code = Rock {
        moss_amount: 0.33,
        tint: LinearRgba::new(0.1, 0.2, 0.3, 1.0),
        uv_scale: Vec2::new(2.0, 4.0),
        moss: Some(server.load("textures/moss.png")),
        triplanar: true,
        blend: Blend::Masked(0.4),
    };
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Rock>>()
        .add(code.clone());
    // Without a file, `save_material` refuses and points to "save as".
    let e = save_material(gpu.world_mut(), h.id().untyped()).unwrap_err();
    assert!(e.to_string().contains("save_material_as"), "{e}");
    let r = save_material_as(
        gpu.world_mut(),
        h.id().untyped(),
        "materials/new_rock.mat.ron",
    )
    .unwrap();
    println!("{}", r.text);
    assert!(r.text.contains(&format!("type: {:?}", Rock::type_path())));
    assert!(fs.read("materials/new_rock.mat.ron").is_some());
    // The new file loads as the same material (`type:` is the Rust path, decision P1).
    let loaded = load::<Rock>(&mut gpu, "materials/new_rock.mat.ron");
    let m = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&loaded)
        .unwrap()
        .clone();
    assert_eq!(m.mat_read(), code.mat_read());
}

#[test]
fn mat_type_wrong_type_is_an_error() {
    let Some((mut gpu, fs)) = hot() else { return };
    fs.write("materials/wrong.mat.ron", "(\n    type: \"pebble\",\n)\n");
    let h: Handle<Rock> = gpu
        .world()
        .resource::<AssetServer>()
        .load("materials/wrong.mat.ron");
    let mut msg = String::new();
    gpu.update_until("the failure", 300, |w| {
        if let LoadState::Failed(e) = w.resource::<AssetServer>().load_state(&h) {
            msg = e.to_string();
            true
        } else {
            false
        }
    });
    assert!(msg.contains("wrong.mat.ron:2:11"), "{msg}");
    assert!(msg.contains("\"rock\""), "{msg}");
}

#[test]
fn dynamic_save_round_trip() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/lava.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, path);
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "{:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .get_mut(&h)
        .unwrap()
        .set("moss_amount", 0.1)
        .unwrap();
    save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let saved = fs.read(path).unwrap();
    assert_eq!(changed_lines(&original, &saved), 1, "{saved}");
    assert!(saved.contains("moss_amount: 0.1,"));
}

/// The data a dynamic material declares (prism-c9z.10) survives save-back: values are edited in
/// place around their declarations, and "Save as" writes the whole layout and the root keys.
#[test]
fn dynamic_data_save_round_trip() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/dd_all.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, path);
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "no edits, no writes: {:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);
    {
        let mut assets = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        let mut m = assets.get_mut(&h).unwrap();
        m.set("wet", 0.75).unwrap();
        m.set("quality", "High").unwrap();
        m.set("m", Mat4::from_scale(Vec3::splat(2.0))).unwrap();
    }
    let image: Handle<Image> = gpu
        .world()
        .resource::<AssetServer>()
        .load("textures/moss.png");
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .get_mut(&h)
        .unwrap()
        .set("env", Some(image))
        .unwrap();
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let saved = fs.read(path).unwrap();
    println!("saved: {:?}\n{saved}", r.written);
    assert_eq!(changed_lines(&original, &saved), 4, "{saved}");
    assert!(saved.contains("wet: 0.75"), "{saved}");
    assert!(
        saved.contains("quality: Enum(High, (Low, Medium, High))"),
        "the declaration stays around the value: {saved}"
    );
    assert!(
        saved.contains("env: Cube(\"textures/moss.png\")"),
        "{saved}"
    );
    assert!(saved.contains("m: Mat4((2.0, 0.0, 0.0, 0.0)"), "{saved}");
    assert!(
        saved.contains("field: Storage(\"rgba8unorm\")"),
        "a storage texture has no value: it is only declared: {saved}"
    );
    // "Save as": the whole layout, the root keys and the declarations.
    let copy = "materials/dd_all_copy.mat.ron";
    save_material_as(gpu.world_mut(), h.id().untyped(), copy).unwrap();
    let text = fs.read(copy).unwrap();
    for line in [
        "shader: \"materials/dd_all.wesl\",",
        "double_sided: true,",
        "fog: false,",
        "features: (clearcoat),",
        "globals: (\"dd_wind\"),",
        "instances: (",
        "quality: Enum(High, (Low, Medium, High)),",
        "env: Cube(\"textures/moss.png\"),",
        "vol: D3(None),",
        "layers: D2Array(None),",
        "field: Storage(\"rgba8unorm\"),",
    ] {
        assert!(text.contains(line), "missing `{line}` in\n{text}");
    }
    let again = load::<DynamicSurfaceMaterial>(&mut gpu, copy);
    let (a, b) = {
        let assets = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        (
            assets.get(&h).unwrap().def().clone(),
            assets.get(&again).unwrap().def().clone(),
        )
    };
    assert_eq!(
        a.generated_module().1,
        b.generated_module().1,
        "the same layout"
    );
    assert_eq!(a.info, b.info, "and the same configuration");
    assert_eq!(a.globals, b.globals);
}
