//! The canvas's cost (`PRISM_GRAPH_BENCH=1`, run it in `--release`): proposal §4.6, "editor open,
//! 200 nodes, nothing changing: at most 1 ms of CPU per frame more than the inspector alone", and
//! the entity count, against the spike of G0 (`docs/spikes/shader-graph.md`).
//!
//! A synthetic graph of 200 `Mix` nodes and 228 wires (the shape of the spike's: every node feeds
//! its right neighbour, every fifth one the node under it) is opened through `OpenGraph`; the
//! scenarios are the inspector alone, the canvas idle with the whole graph in view and at zoom 1,
//! panning every frame and zooming every frame. Each row is 240 frames of `AutoNoVsync`; the
//! main-world CPU is the time from `First` to `Last`. `RESULT` lines go to the output.
//!
//!   BEVY_ASSET_ROOT=crates/bevy_prism PRISM_GRAPH_BENCH=1 PRISM_INSPECTOR=Nodes \
//!     cargo run --release -p bevy_prism --example graph_editor --features inspector

use std::collections::VecDeque;
use std::time::Instant;

use bevy::prelude::*;
use bevy::ui::ComputedNode;
use bevy::winit::{UpdateMode, WinitSettings};
use bevy_prism::inspector::panels::nodes::{NodesUi, NodesUiCommand};
use bevy_prism::inspector::widgets::NodeCanvas;
use bevy_prism::inspector::{InspectorUiCommand, Panel};
use bevy_prism::inspector_core::graph::{GraphEditor, NodesPanelCommand};
use prism_nodes::{Graph, Kind, Lit, Node, Op, Wire};

pub fn enabled() -> bool {
    std::env::var("PRISM_GRAPH_BENCH").is_ok_and(|v| v == "1") || ui_enabled() || preview_enabled()
}

/// `PRISM_UI_BENCH=1`: the UI baselines of the UX overhaul (`docs/ux-overhaul-proposal.md` §7.1).
/// In the graph editor it is the canvas program above (200 nodes idle, panning, zooming) plus the
/// node palette's entities and its first frame; the other panels are measured by `ui_bench.rs`
/// (`grass`, `vfx_inspector`) and the thumbnails by `PRISM_PREVIEW_BENCH=1`.
pub fn ui_enabled() -> bool {
    std::env::var("PRISM_UI_BENCH").is_ok_and(|v| v == "1")
}

/// The entities under `root` (itself included).
fn subtree(world: &World, root: Entity) -> usize {
    let mut n = 0;
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        n += 1;
        if let Some(ch) = world.get::<Children>(e) {
            stack.extend(ch.iter());
        }
    }
    n
}

/// `PRISM_PREVIEW_BENCH=1`: the thumbnails' cost (proposal §4.6, session G7) instead of the canvas's.
pub fn preview_enabled() -> bool {
    std::env::var("PRISM_PREVIEW_BENCH").is_ok_and(|v| v == "1")
}

/// 32 nodes in a 3 by 11 grid (it fits the canvas of this window at a zoom of 0.45): a world position, an `fbm3` of it, and 30 `Mix` nodes chained after
/// it, all in view at a readable zoom, and an output that reads the last (the shape of the
/// proposal's "32 visible nodes with an `fbm3` among them").
pub fn preview_graph() -> Graph {
    let at = |i: usize| (((i % 3) * 215) as f32, ((i / 3) * 185) as f32);
    let mut g = Graph::new("bench", Kind::Surface);
    let (x, y) = at(0);
    g.nodes.push(Node::new("pos", Op::Input("world_position".into())).at(x, y));
    let (x, y) = at(1);
    g.nodes.push(
        Node::new("fbm", Op::Call("bevy_prism::noise::fbm3".into()))
            .at(x, y)
            .with("p", Wire::from("pos"))
            .with("octaves", Wire::Const(Lit::I32(5)))
            .with("lacunarity", Wire::Const(Lit::F32(2.0)))
            .with("gain", Wire::Const(Lit::F32(0.5))),
    );
    for i in 0..30 {
        let (x, y) = at(i + 2);
        let prev = if i == 0 { "fbm".to_string() } else { format!("m{}", i - 1) };
        g.nodes.push(
            Node::new(&format!("m{i}"), Op::Mix)
                .at(x, y)
                .with("a", Wire::from(&prev))
                .with("b", Wire::Const(Lit::F32(0.2 + 0.02 * i as f32)))
                .with("t", Wire::Const(Lit::F32(0.5))),
        );
    }
    g.nodes.push(
        Node::new("out", Op::SurfaceOutput).at(0.0, 1400.0).with("base_color", Wire::from("m29")),
    );
    g
}

/// 200 `Mix` nodes in 10 columns and 20 rows, 218 wires, and an output that reads the last node of
/// every row (so most of the graph is live and compiles). The graph is as tall as it is wide, so
/// that it can be framed at a readable zoom.
pub fn synthetic(n: usize) -> Graph {
    let cols = 10;
    let mut g = Graph::new("bench", Kind::Surface);
    for i in 0..n {
        let mut node = Node::new(&format!("n{i}"), Op::Mix)
            .at(((i % cols) * 240) as f32, ((i / cols) * 120) as f32);
        let a = if i % cols > 0 {
            Wire::from(&format!("n{}", i - 1))
        } else {
            Wire::Const(Lit::F32(0.25))
        };
        let b = if i % 5 == 0 && i >= cols {
            Wire::from(&format!("n{}", i - cols))
        } else {
            Wire::Const(Lit::F32(0.75))
        };
        node = node.with("a", a).with("b", b);
        g.nodes.push(node);
    }
    let mut out = Node::new("out", Op::SurfaceOutput).at((cols * 240) as f32, 0.0);
    for (k, port) in
        ["base_color", "alpha", "metallic", "roughness", "reflectance", "occlusion", "emissive"]
            .iter()
            .enumerate()
    {
        let last = n - 1 - k * cols;
        out = out.with(port, Wire::from(&format!("n{last}")));
    }
    g.nodes.push(out);
    g
}

#[derive(Resource, Default)]
pub struct Bench {
    steps: VecDeque<Step>,
    wait: u32,
    rows: Option<Rows>,
    anim: Option<Anim>,
    frame: u32,
    dt_ms: f32,
    main_ms: f32,
    first: Option<Instant>,
}

/// A row being measured: the label, the frames left, the `(frame ms, main-world ms)` samples.
type Rows = (String, u32, Vec<(f32, f32, f32)>);
/// An animated row: the label, zoom (or pan), the frame it is at, its length, the samples.
type Anim = (String, bool, u32, u32, Vec<(f32, f32, f32)>);

enum Step {
    Wait(u32),
    Do(Box<dyn Fn(&mut World) + Send + Sync>),
    Measure(String, u32),
    Animate(String, bool, u32),
    Exit,
}

pub fn install(app: &mut App) {
    app.insert_resource(WinitSettings {
        focused_mode: UpdateMode::Continuous,
        unfocused_mode: UpdateMode::Continuous,
    })
    .init_resource::<Bench>()
    .add_systems(First, |mut b: ResMut<Bench>, t: Res<Time<Real>>| {
        b.first = Some(Instant::now());
        b.dt_ms = t.delta_secs() * 1000.0;
    })
    .add_systems(Update, run)
    .add_systems(Last, |mut b: ResMut<Bench>| {
        if let Some(f) = b.first {
            b.main_ms = f.elapsed().as_secs_f32() * 1000.0;
        }
    });
}

fn stats(label: &str, v: &[(f32, f32, f32)]) {
    let mut dt: Vec<f32> = v.iter().map(|x| x.0).collect();
    let mut main: Vec<f32> = v.iter().map(|x| x.1).collect();
    dt.sort_by(f32::total_cmp);
    main.sort_by(f32::total_cmp);
    let pick = |s: &[f32], q: f32| s[((s.len() as f32 - 1.0) * q) as usize];
    let avg = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
    println!(
        "RESULT {label}: {} frames | frame ms avg {:.2} p50 {:.2} p95 {:.2} p99 {:.2} | main-world ms avg {:.2} p95 {:.2}",
        v.len(),
        avg(&dt),
        pick(&dt, 0.5),
        pick(&dt, 0.95),
        pick(&dt, 0.99),
        avg(&main),
        pick(&main, 0.95),
    );
}

fn counts(world: &mut World, label: &str) {
    let total = world.query::<Entity>().iter(world).count();
    let nodes = world.query::<&ComputedNode>().iter(world).count();
    let boxes =
        world.query::<&bevy_prism::inspector::widgets::node_canvas::NodeView>().iter(world).count();
    let wires =
        world.query::<&bevy_prism::inspector::widgets::node_canvas::WireView>().iter(world).count();
    // Where the entities are: observers (Feathers puts several on every widget), text, editable
    // text (the number inputs), images (thumbnails, icons) and plain UI nodes.
    let observers = world.query::<&bevy::ecs::observer::Observer>().iter(world).count();
    let texts = world.query::<&Text>().iter(world).count();
    let editable = world.query::<&bevy::text::EditableText>().iter(world).count();
    let images = world.query::<&ImageNode>().iter(world).count();
    println!(
        "RESULT {label}: entities {total}, ui nodes {nodes}, node boxes {boxes}, wire nodes {wires} | observers {observers}, Text {texts}, EditableText {editable}, ImageNode {images}"
    );
}

fn view(world: &mut World, f: impl FnOnce(&mut NodeCanvas)) {
    let v = world.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport);
    if let Some(mut c) = v.and_then(|v| world.get_mut::<NodeCanvas>(v)) {
        f(&mut c);
    }
}

fn program() -> VecDeque<Step> {
    use Step::*;
    let mut s = VecDeque::new();
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Show(Panel::Nodes));
        w.resource_mut::<Bench>().frame = 0;
    })));
    s.push_back(Wait(90));
    s.push_back(Do(Box::new(|w| counts(w, "inspector alone"))));
    s.push_back(Measure("inspector alone (Nodes tab, canvas closed, nothing open)".into(), 240));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesPanelCommand::OpenGraph {
            path: "materials/bench.pgraph".into(),
            graph: Box::new(synthetic(200)),
        });
    })));
    s.push_back(Wait(30));
    s.push_back(Do(Box::new(|w| {
        let ed = w.resource::<GraphEditor>();
        let s = ed.current().expect("the synthetic graph is open");
        println!(
            "RESULT synthetic graph: {} nodes, open + type + compile {:.2} ms, ok {}",
            s.graph.nodes.len(),
            s.compile_ms,
            s.ok
        );
    })));
    s.push_back(Measure("graph open, canvas closed".into(), 240));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesUiCommand::ToggleMaximize);
        w.write_message(NodesUiCommand::OpenCanvas);
    })));
    s.push_back(Wait(20));
    s.push_back(Do(Box::new(|w| view(w, NodeCanvas::request_frame_all))));
    s.push_back(Wait(30));
    s.push_back(Do(Box::new(|w| counts(w, "canvas open, whole graph in view"))));
    s.push_back(Measure("canvas idle, whole graph in view (fit zoom)".into(), 240));
    for (zoom, name) in [(0.5, "zoom 0.5"), (1.0, "zoom 1.0")] {
        s.push_back(Do(Box::new(move |w| {
            view(w, |c| {
                let size = c.size;
                c.set_view(zoom, size * 0.5 - Vec2::new(1200.0, 1200.0) * zoom);
            })
        })));
        s.push_back(Wait(30));
        s.push_back(Do(Box::new(move |w| counts(w, &format!("canvas open, {name}")))));
        s.push_back(Measure(format!("canvas idle, {name}"), 240));
    }
    s.push_back(Do(Box::new(|w| view(w, NodeCanvas::request_frame_all))));
    s.push_back(Wait(30));
    s.push_back(Animate("panning every frame (fit zoom)".into(), false, 240));
    s.push_back(Animate("zooming every frame (0.3 to 2)".into(), true, 240));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesUiCommand::CloseCanvas);
    })));
    s.push_back(Wait(30));
    s.push_back(Measure("canvas closed again (graph still open)".into(), 240));
    if ui_enabled() {
        // The node palette (a `FeathersTextInput` over a virtual table of 10 rows): the baseline of
        // the command palette and quick-add rows of §7.1.
        s.push_back(Do(Box::new(|w| {
            w.write_message(NodesUiCommand::OpenCanvas);
        })));
        s.push_back(Wait(30));
        s.push_back(Do(Box::new(|w| {
            let palette =
                w.resource::<NodesUi>().overlay.map(|o| o.canvas.palette).expect("canvas");
            let n = subtree(w, palette);
            println!(
                "RESULT palette closed: {n} entities in its tree (spawned once with the canvas)"
            );
            if let Some(mut p) =
                w.get_mut::<bevy_prism::inspector::widgets::node_canvas::Palette>(palette)
            {
                p.open_at(bevy_prism::inspector::widgets::node_canvas::PaletteRequest {
                    at: Vec2::ZERO,
                    view: Vec2::new(60.0, 60.0),
                    from: None,
                    ty: None,
                });
            }
        })));
        s.push_back(Measure(
            "palette: the frame that opens it (main-world ms of that one frame)".into(),
            1,
        ));
        s.push_back(Wait(20));
        s.push_back(Do(Box::new(|w| {
            let palette =
                w.resource::<NodesUi>().overlay.map(|o| o.canvas.palette).expect("canvas");
            let n = subtree(w, palette);
            let hits = w
                .get::<bevy_prism::inspector::widgets::node_canvas::Palette>(palette)
                .map_or(0, |p| p.hits.len());
            println!("RESULT palette open: {n} entities in its tree, {hits} entries searched");
            // The matcher alone: `edit::search` over the palette's own entries.
            if let Some(p) = w.get::<bevy_prism::inspector::widgets::node_canvas::Palette>(palette) {
                for q in ["", "mul", "noise fbm", "texture sample"] {
                    let t = std::time::Instant::now();
                    let mut found = 0;
                    for _ in 0..200 {
                        found = prism_nodes::edit::search(&p.items, q, None).len();
                    }
                    let us = t.elapsed().as_secs_f64() * 1e6 / 200.0;
                    println!(
                        "RESULT fuzzy: `{q}` over {} entries: {us:.0} us per search ({found} hits), {:.2} ms scaled to 2,000 entries",
                        p.items.len(),
                        us / 1000.0 * 2000.0 / p.items.len() as f64
                    );
                }
            }
        })));
        s.push_back(Measure("palette open, idle".into(), 240));
    }
    s.push_back(Exit);
    s
}

/// The thumbnails' cost: the GPU time of 32 visible nodes with an `fbm3`, what a structural edit
/// compiles, what a closed canvas costs, and the editor's extra main-world CPU.
fn preview_program() -> VecDeque<Step> {
    use Step::*;
    use bevy_prism::inspector_core::graph::{GraphPreviews, PreviewCommand};
    let mut s = VecDeque::new();
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Show(Panel::Nodes));
        w.write_message(PreviewCommand::SetEnabled(false));
        w.resource_mut::<Bench>().frame = 0;
    })));
    s.push_back(Wait(90));
    s.push_back(Measure("inspector alone (Nodes tab, nothing open)".into(), 240));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesPanelCommand::OpenGraph {
            path: "materials/bench.pgraph".into(),
            graph: Box::new(preview_graph()),
        });
        w.write_message(NodesUiCommand::ToggleMaximize);
        w.write_message(NodesUiCommand::OpenCanvas);
    })));
    s.push_back(Wait(20));
    s.push_back(Do(Box::new(|w| {
        view(w, |c| c.set_view(0.45, Vec2::new(10.0, 10.0)));
    })));
    s.push_back(Wait(60));
    s.push_back(Measure("canvas open, 32 nodes in view, previews off (baseline)".into(), 240));
    s.push_back(Do(Box::new(|w| {
        w.write_message(PreviewCommand::SetEnabled(true));
    })));
    s.push_back(Wait(120));
    s.push_back(Do(Box::new(|w| {
        let c = {
            let v = w.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport);
            v.and_then(|v| w.get::<NodeCanvas>(v))
                .map(|c| (c.zoom, c.size, c.boxes.len(), c.collapsed(), c.active))
        };
        println!("DEBUG canvas {c:?}");
        let p = w.resource::<GraphPreviews>();
        println!(
            "RESULT previews: {} tiles, status {:?}, compiles {}, text changes {}, draws {}",
            p.tiles().len(),
            p.status(),
            p.stats.compiles,
            p.stats.text_changes,
            p.stats.draws
        );
    })));
    s.push_back(Measure("previews on, atlas settled (not drawing)".into(), 240));
    s.push_back(Do(Box::new(|w| {
        w.write_message(PreviewCommand::SetContinuous(true));
    })));
    s.push_back(Wait(30));
    s.push_back(Measure(
        "previews on, atlas drawn every frame (32 tiles, one an fbm3)".into(),
        240,
    ));
    s.push_back(Do(Box::new(|w| {
        w.write_message(PreviewCommand::SetContinuous(false));
    })));
    s.push_back(Wait(60));
    s.push_back(Do(Box::new(|w| {
        let p = w.resource::<GraphPreviews>();
        println!(
            "RESULT before the edit: text changes {}, compiles {}",
            p.stats.text_changes, p.stats.compiles
        );
        w.write_message(NodesPanelCommand::SetConst {
            node: "m5".into(),
            port: Some("b".into()),
            value: Lit::F32(0.9),
            is_final: true,
        });
    })));
    s.push_back(Wait(90));
    s.push_back(Do(Box::new(|w| {
        let p = w.resource::<GraphPreviews>();
        println!(
            "RESULT after one structural edit: text changes {}, compiles {} (one new text, one pipeline)",
            p.stats.text_changes, p.stats.compiles
        );
    })));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesUiCommand::CloseCanvas);
    })));
    s.push_back(Wait(60));
    s.push_back(Do(Box::new(|w| {
        let p = w.resource::<GraphPreviews>();
        println!("RESULT closed: {} tiles, {} draws so far", p.tiles().len(), p.stats.draws);
    })));
    s.push_back(Measure("canvas closed (previews on, graph still open)".into(), 240));
    s.push_back(Exit);
    s
}

fn run(world: &mut World) {
    let mut b = std::mem::take(&mut *world.resource_mut::<Bench>());
    let metrics = (b.dt_ms, b.main_ms, 0.0);
    if b.steps.is_empty() && b.frame == 0 && b.rows.is_none() && b.anim.is_none() {
        b.steps = if preview_enabled() { preview_program() } else { program() };
        b.frame = 1;
    }
    let mut exit = false;
    'f: {
        if b.wait > 0 {
            b.wait -= 1;
            break 'f;
        }
        if let Some((label, left, v)) = b.rows.as_mut() {
            v.push(metrics);
            *left -= 1;
            if *left == 0 {
                stats(label, v);
                b.rows = None;
            }
            break 'f;
        }
        if let Some((label, zoom, i, total, v)) = b.anim.as_mut() {
            v.push(metrics);
            let t = *i as f32 / *total as f32;
            let zoom_it = *zoom;
            view(world, |c| {
                if zoom_it {
                    let z = 0.3 + 1.7 * (0.5 - 0.5 * (t * std::f32::consts::TAU).cos());
                    let p = c.size * 0.5;
                    let (nz, no) = bevy_prism::inspector::widgets::node_canvas::geom::zoom_about(
                        c.zoom,
                        c.offset,
                        z / c.zoom,
                        p,
                        c.max_zoom,
                    );
                    c.zoom = nz;
                    c.offset = no;
                } else {
                    c.offset += Vec2::new((t * 40.0).sin() * 9.0, (t * 30.0).cos() * 5.0);
                }
            });
            *i += 1;
            if *i == *total {
                stats(label, v);
                b.anim = None;
            }
            break 'f;
        }
        match b.steps.pop_front() {
            Some(Step::Wait(n)) => b.wait = n,
            Some(Step::Do(f)) => f(world),
            Some(Step::Measure(l, n)) => b.rows = Some((l, n, Vec::new())),
            Some(Step::Animate(l, z, n)) => b.anim = Some((l, z, 0, n, Vec::new())),
            Some(Step::Exit) => exit = true,
            None => {}
        }
    }
    *world.resource_mut::<Bench>() = b;
    if exit {
        world.write_message(AppExit::Success);
    }
}
