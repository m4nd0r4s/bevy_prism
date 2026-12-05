//! `ApplyGraph` under the live-compile policy (session G6, proposal §9.1 answer 15), against the
//! pixels and the pipelines: a structural edit waits for its debounce, "pause compile" holds it
//! back, a value edit is live, a layout change reaches the dynamic material as a new definition
//! (keeping what the user set on it), an own Save is not an event, and editing a subgraph
//! recompiles the graph that uses it. Time is a manual 50 ms per frame, so the debounce counts
//! frames and never the wall clock.
//!
//!   cargo test -p prism_inspector_core --test graph_apply

use std::sync::Arc;
use std::time::Duration;

use bevy::asset::{AssetPath, LoadState};
use bevy::material::descriptor::PipelineDescriptor;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::render_resource::{CachedPipelineState, Pipeline, PipelineCache};
use bevy::time::TimeUpdateStrategy;
use prism_asset::prelude::*;
use prism_asset::save::SavedHashes;
use prism_asset::{MatSaveStore, MatStore, MatValue};
use prism_inspector_core::InspectorCorePlugin;
use prism_inspector_core::graph::{GraphClipboard, GraphEditor, NodesPanelCommand as C};
use prism_nodes::{Lit, Property, Ty, edit::new_property};
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSession, PreviewSettings,
    Rgba8Image,
};

const PATH: &str = "materials/apply.pgraph";
const PREFIX: &str = "prism_material_apply_";

const GRAPH: &str = r#"Graph(
    version: 1, kind: Surface, name: "apply",
    settings: (model: Unlit),
    properties: [Param(name: "tint", ty: Color, default: Rgba(0.5, 0.5, 0.5, 1.0))],
    nodes: [
        (id: "t", op: Property("tint"), at: (0, 0)),
        (id: "k", op: Const((1.0, 1.0, 1.0)), at: (0, 100)),
        (id: "m", op: Mul, in: (a: From("t", "rgb"), b: From("k")), at: (200, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("m")), at: (400, 0)),
    ],
)"#;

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

struct Rig {
    gpu: GpuTestContext,
    fs: HotAssets,
    h: Handle<DynamicSurfaceMaterial>,
    session: PreviewSession,
}

fn rig(name: &str, files: &[(&str, &str)]) -> Option<Rig> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    fs.write(PATH, GRAPH);
    for (p, t) in files {
        fs.write(p, t);
    }
    gpu.app()
        .add_plugins((DynamicSurfaceMaterialPlugin, InspectorCorePlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            50,
        )))
        .insert_resource(GraphClipboard { system: false })
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    let h: Handle<DynamicSurfaceMaterial> =
        gpu.world().resource::<AssetServer>().load(PATH.to_string());
    let id = h.id().untyped();
    gpu.update_until("loading the graph", 900, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    let hh = h.clone();
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                DynamicMaterial3d(hh),
                a.transforms[0],
            ));
        },
    );
    gpu.update_n(5);
    Some(Rig {
        gpu,
        fs,
        h,
        session,
    })
}

impl Rig {
    fn send(&mut self, c: C) {
        self.gpu.world_mut().write_message(c);
        self.gpu.update_n(1);
    }

    fn open(&mut self) {
        self.send(C::OpenGraph {
            path: PATH.into(),
            graph: Box::new(prism_nodes::parse(GRAPH).unwrap()),
        });
        self.gpu.update_n(2);
    }

    fn session(&self) -> &prism_inspector_core::graph::Session {
        self.gpu
            .world()
            .resource::<GraphEditor>()
            .session(PATH)
            .unwrap()
    }

    fn pixel(&mut self) -> [u8; 3] {
        self.gpu.update_n(8);
        let img: Rgba8Image = self.gpu.preview_capture(&self.session);
        let (w, h) = (img.width as usize, img.height as usize);
        let i = ((h / 2) * w + w / 2) * 4;
        [img.data[i], img.data[i + 1], img.data[i + 2]]
    }

    fn material(&self) -> &DynamicSurfaceMaterial {
        self.gpu
            .world()
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(&self.h)
            .unwrap()
    }

    fn gens(&mut self) -> Vec<(usize, String, String)> {
        let render = self.gpu.app().get_sub_app(RenderApp).expect("render world");
        let cache = render.world().resource::<PipelineCache>();
        cache
            .pipelines()
            .enumerate()
            .filter_map(|(i, p)| {
                let label = match &p.descriptor {
                    PipelineDescriptor::RenderPipelineDescriptor(d) => d.label.as_deref(),
                    PipelineDescriptor::ComputePipelineDescriptor(d) => d.label.as_deref(),
                    PipelineDescriptor::MeshPipelineDescriptor(d) => d.label.as_deref(),
                }
                .unwrap_or_default();
                if !label.starts_with(PREFIX) {
                    return None;
                }
                let g = match &p.state {
                    CachedPipelineState::Ok(
                        Pipeline::RenderPipeline(r) | Pipeline::MeshPipeline(r),
                    ) => format!("{:?}", r.id()),
                    CachedPipelineState::Ok(_) => "compute".into(),
                    CachedPipelineState::Err(e) => format!("ERR {e}"),
                    _ => "pending".into(),
                };
                Some((i, label.to_string(), g))
            })
            .collect()
    }
}

fn rebuilt(a: &[(usize, String, String)], b: &[(usize, String, String)]) -> usize {
    b.iter()
        .filter(|(i, _, g)| a.iter().any(|(j, _, h)| i == j && g != h))
        .count()
}

fn set_k(v: [f32; 3]) -> C {
    C::SetConst {
        node: "k".into(),
        port: None,
        value: Lit::Vec(v.to_vec()),
        is_final: true,
    }
}

#[test]
fn a_structural_edit_waits_for_its_debounce_and_pause_holds_it_back() {
    let Some(mut r) = rig("graph_apply_debounce", &[]) else {
        return;
    };
    r.open();
    let grey = r.pixel();
    assert!(
        (grey[0] as i32 - 188).abs() < 8 || grey[0] == grey[1],
        "grey {grey:?}"
    );
    let applies = r.session().applies;
    // A `Const` is structural: nothing reaches the shader for 175 ms.
    r.send(set_k([2.0, 0.0, 0.0]));
    r.gpu.update_n(2); // 100 ms of the 175
    assert_eq!(
        r.session().applies,
        applies,
        "still waiting for the debounce"
    );
    assert!(r.session().has_pending());
    r.gpu.update_n(3); // 250 ms
    assert_eq!(
        r.session().applies,
        applies + 1,
        "applied after the debounce"
    );
    assert!(!r.session().has_pending());
    let red = r.pixel();
    assert!(red[0] > grey[0] && red[1] < grey[1], "red now: {red:?}");
    // Several edits in a burst apply once.
    let applies = r.session().applies;
    for v in [0.5, 1.0, 1.5, 2.0] {
        r.send(set_k([v, 1.0, 1.0]));
    }
    r.gpu.update_n(8);
    assert_eq!(r.session().applies, applies + 1, "a burst is one apply");
    // Pause compile: the graph compiles, nothing reaches the material.
    r.send(C::SetPaused { paused: true });
    let before = r.pixel();
    let applies = r.session().applies;
    r.send(set_k([0.0, 2.0, 0.0]));
    r.gpu.update_n(12);
    assert_eq!(r.session().applies, applies, "paused: nothing was applied");
    assert_eq!(r.pixel(), before, "paused: the sphere keeps its look");
    assert!(
        r.session().ok,
        "but the graph compiled: {:?}",
        r.session().diagnostics
    );
    assert!(r.session().has_pending());
    // Resuming does not apply by itself; a flush does (and so does the next unpaused frame).
    r.send(C::FlushCompile);
    r.gpu.update_n(2);
    let green = r.pixel();
    assert!(green[1] > green[0], "flushed while paused: {green:?}");
    r.send(C::SetPaused { paused: false });
}

#[test]
fn a_value_edit_is_live_with_no_new_pipeline_and_a_layout_change_is_a_new_definition() {
    let Some(mut r) = rig("graph_apply_layout", &[]) else {
        return;
    };
    r.open();
    let grey = r.pixel();
    let def0 = r.material().def().id();
    let g0 = r.gens();
    let layout0 = r.session().layout_applies;
    // The default of the param changes: a value edit, applied at once (no debounce, no pipeline).
    let mut tint = new_property("Param", "tint", Ty::Color).unwrap();
    if let Property::Param { default, .. } = &mut tint {
        *default = Lit::Rgba([0.9, 0.2, 0.1, 1.0]);
    }
    r.send(C::SetProperty {
        name: "tint".into(),
        property: Box::new(tint),
        is_final: true,
    });
    r.gpu.update_n(1);
    assert_eq!(
        r.session().layout_applies,
        layout0 + 1,
        "reached the material in one frame"
    );
    assert_eq!(r.material().def().id(), def0, "the same definition");
    assert_eq!(
        r.material().get("tint"),
        Some(MatValue::Color(LinearRgba::new(0.9, 0.2, 0.1, 1.0)))
    );
    let red = r.pixel();
    assert!(red[0] > grey[0] && red[2] < grey[2], "{red:?}");
    let g1 = r.gens();
    assert_eq!(rebuilt(&g0, &g1), 0, "a default is a uniform write");
    assert_eq!(g0.len(), g1.len(), "and creates no pipeline");
    // What the user set on the material stays when another default changes.
    r.gpu
        .world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .get_mut(&r.h)
        .unwrap()
        .set("tint", LinearRgba::new(0.1, 0.8, 0.1, 1.0))
        .unwrap();
    // A new property: a new layout (after the debounce).
    let gain = new_property("Param", "gain", Ty::F32).unwrap();
    r.send(C::AddProperty {
        property: Box::new(gain),
    });
    assert_eq!(
        r.material().def().id(),
        def0,
        "the debounce is still counting"
    );
    r.gpu.update_n(8);
    assert_ne!(
        r.material().def().id(),
        def0,
        "a new definition once it applied"
    );
    assert!(r.material().get("gain").is_some());
    assert_eq!(
        r.material().get("tint"),
        Some(MatValue::Color(LinearRgba::new(0.1, 0.8, 0.1, 1.0))),
        "the tweak survived the layout change"
    );
    let green = r.pixel();
    assert!(
        green[1] > green[0],
        "the last good definition draws: {green:?}"
    );
    // Remove it again: the definition goes back to the first one.
    r.send(C::RemoveProperty {
        name: "gain".into(),
    });
    r.gpu.update_n(8);
    assert_eq!(r.material().def().id(), def0);
    // Promote a const: the pixels do not change (the default is the const's value).
    let before = r.pixel();
    r.send(C::Promote {
        node: "k".into(),
        port: None,
    });
    r.gpu.update_n(8);
    assert!(r.material().get("k").is_some(), "k is now a param");
    assert_eq!(
        r.pixel(),
        before,
        "promoting changes the layout, not the look"
    );
}

#[test]
fn save_writes_through_the_store_and_the_echo_rebuilds_nothing() {
    let Some(mut r) = rig("graph_apply_save", &[]) else {
        return;
    };
    r.open();
    r.send(set_k([1.0, 0.5, 0.5]));
    r.gpu.update_n(8);
    let tuned = r.pixel();
    let g0 = r.gens();
    let hashes0 = r.gpu.world().resource::<SavedHashes>().0.len();
    r.send(C::Save);
    r.gpu.update_n(30);
    let text = r.fs.read(PATH).expect("the file was written");
    assert!(text.contains("Const((1.0, 0.5, 0.5))"), "{text}");
    assert_eq!(r.session().dirty(), false);
    assert!(
        r.session()
            .notice
            .as_deref()
            .unwrap_or_default()
            .starts_with("Saved")
    );
    assert!(r.gpu.world().resource::<SavedHashes>().0.len() >= hashes0);
    // The file came back through the watcher: the sphere and the pipelines did not move.
    assert_eq!(r.pixel(), tuned);
    let g1 = r.gens();
    assert_eq!(
        rebuilt(&g0, &g1),
        0,
        "the echo of an own save rebuilds 0 pipelines"
    );
    assert_eq!(g0.len(), g1.len());
    // Moving a node: the file changes (a position), the text does not: 0 pipelines.
    r.send(C::Move {
        nodes: vec![("m".into(), (240.0, 40.0))],
        is_final: true,
    });
    r.send(C::Save);
    r.gpu.update_n(30);
    assert!(r.fs.read(PATH).unwrap().contains("(240, 40)"));
    let g2 = r.gens();
    assert_eq!(rebuilt(&g0, &g2), 0, "moving a node rebuilds 0 pipelines");
    assert_eq!(g0.len(), g2.len());
    // Reloading the saved file as a fresh material gives the same pixels.
    let again = r.pixel();
    assert_eq!(again, tuned);
}

const SUB: &str = r#"Graph(
    version: 1, kind: Subgraph(inputs: [(name: "x", ty: F32)], outputs: [(name: "y", ty: F32)]),
    contract: "subgraph@1", name: "double",
    nodes: [
        (id: "i", op: SubInput("x"), at: (0, 0)),
        (id: "two", op: Const(2.0), at: (0, 100)),
        (id: "m", op: Mul, in: (a: From("i"), b: From("two")), at: (200, 0)),
        (id: "o", op: SubOutput("y"), in: (v: From("m")), at: (400, 0)),
    ],
)"#;

const USER: &str = r#"Graph(
    version: 1, kind: Surface, name: "apply",
    settings: (model: Unlit),
    nodes: [
        (id: "half", op: Const(0.25), at: (0, 0)),
        (id: "d", op: Subgraph("materials/lib/double.pgraph"), in: (x: From("half")), at: (200, 0)),
        (id: "c", op: Combine, in: (x: From("d"), y: Const(0.0), z: Const(0.0)), at: (400, 0)),
        (id: "out", op: SurfaceOutput, in: (base_color: From("c")), at: (600, 0)),
    ],
)"#;

#[test]
fn editing_a_subgraph_recompiles_the_graph_that_uses_it() {
    let Some(mut r) = rig(
        "graph_apply_subgraph",
        // The graph under test (it replaces the default one) uses the subgraph.
        &[("materials/lib/double.pgraph", SUB), (PATH, USER)],
    ) else {
        return;
    };
    let before = r.pixel();
    r.gpu.world_mut().write_message(C::OpenGraph {
        path: "materials/lib/double.pgraph".into(),
        graph: Box::new(prism_nodes::parse(SUB).unwrap()),
    });
    r.gpu.update_n(3);
    // Edit the constant inside the subgraph: 2 -> 4. The user graph is not open in the editor.
    r.send(C::SetConst {
        node: "two".into(),
        port: None,
        value: Lit::F32(4.0),
        is_final: true,
    });
    r.gpu.update_n(12);
    let after = r.pixel();
    assert!(
        after[0] > before[0],
        "the graph that calls the subgraph followed the edit: {before:?} -> {after:?}"
    );
}
