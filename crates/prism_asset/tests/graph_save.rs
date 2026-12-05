//! Save-back of a material that came from a shader graph (session G6, prism-c9z.35): a `.mat.ron`
//! with `graph:` writes only what differs from the graph's defaults (like against a `parent`), and
//! "Save as" of a `.pgraph` material writes such an instance; a `.pgraph` loaded as a material is
//! saved by editing the graph, so `save_material` says so.
//!
//!   cargo test -p prism_asset --features graph --test graph_save

mod graph_common;

use std::sync::Arc;

use bevy::asset::AssetPath;
use bevy::prelude::*;
use graph_common::*;
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore, MatValue, save_material, save_material_as};
use prism_test::HotAssets;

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

const GRAPH: &str = r#"Graph(
    version: 1, kind: Surface, name: "saver",
    settings: (model: Unlit),
    properties: [
        Param(name: "tint", ty: Color, default: Rgba(0.5, 0.5, 0.5, 1.0)),
        Param(name: "gain", ty: F32, default: 1.0),
        Variant(name: "fancy", ty: Bool, default: false),
    ],
    nodes: [
        (id: "t", op: Property("tint"), at: (0, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("t", "rgb")), at: (200, 0)),
    ],
)"#;

fn rig(name: &str) -> Option<(prism_test::GpuTestContext, HotAssets)> {
    let (mut gpu, fs) = hot(name, |fs| fs.write("materials/saver.pgraph", GRAPH), |_| {})?;
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    Some((gpu, fs))
}

#[test]
fn a_graph_instance_writes_only_what_differs_from_the_graphs_defaults() {
    let Some((mut gpu, fs)) = rig("graph_save_instance") else {
        return;
    };
    fs.write(
        "materials/stone.mat.ron",
        "(\n    graph: \"materials/saver.pgraph\",\n    params: ( gain: 2.0 ),\n)\n",
    );
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/stone.mat.ron");
    // Nothing edited: byte for byte the same file.
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "nothing differs: {:?}", r.written);
    assert_eq!(
        fs.read("materials/stone.mat.ron").unwrap(),
        "(\n    graph: \"materials/saver.pgraph\",\n    params: ( gain: 2.0 ),\n)\n"
    );
    // Edit the tint (the graph's default is grey) and the variant: those two are written, and
    // `gain` (in the file already) stays; nothing else (blend, the other params) is.
    {
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        let mut m = a.get_mut(&h).unwrap();
        m.set("tint", LinearRgba::new(0.9, 0.1, 0.1, 1.0)).unwrap();
        m.set("fancy", MatValue::Bool(true)).unwrap();
    }
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["tint", "fancy"], "{}", r.text);
    let text = fs.read("materials/stone.mat.ron").unwrap();
    assert!(text.contains("tint: Rgba(0.9, 0.1, 0.1, 1.0)"), "{text}");
    assert!(text.contains("fancy: true"), "{text}");
    assert!(!text.contains("blend"), "{text}");
    // Back to the default: the field stays in the file (it is not deleted) with the default value.
    {
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&h)
            .unwrap()
            .set("tint", LinearRgba::new(0.5, 0.5, 0.5, 1.0))
            .unwrap();
    }
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["tint"]);
}

#[test]
fn a_pgraph_material_is_saved_by_editing_the_graph_or_saved_as_an_instance() {
    let Some((mut gpu, fs)) = rig("graph_save_as") else {
        return;
    };
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/saver.pgraph");
    let e = save_material(gpu.world_mut(), h.id().untyped()).unwrap_err();
    assert!(e.to_string().contains("saved by editing the graph"), "{e}");
    {
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&h).unwrap().set("gain", 3.5f32).unwrap();
    }
    let r = save_material_as(gpu.world_mut(), h.id().untyped(), "materials/copy.mat.ron").unwrap();
    assert_eq!(
        r.written,
        ["gain"],
        "only what differs from the graph: {}",
        r.text
    );
    let text = fs.read("materials/copy.mat.ron").unwrap();
    assert_eq!(
        text,
        "(\n    graph: \"materials/saver.pgraph\",\n    params: (\n        gain: 3.5,\n    ),\n)\n"
    );
    // The saved instance loads back with the same value.
    let back = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/copy.mat.ron");
    let a = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
    assert_eq!(a.get(&back).unwrap().get("gain"), Some(MatValue::F32(3.5)));
}
