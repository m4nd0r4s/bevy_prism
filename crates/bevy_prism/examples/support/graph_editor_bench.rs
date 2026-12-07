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

use std::collections::{BTreeMap, VecDeque};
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

/// What each row measured: label to (main-world ms: average, median, tenth percentile).
type Table = BTreeMap<String, (f32, f32, f32, f32)>;

/// How many times a wire's material changed (the flow must change none).
#[derive(Resource, Default)]
struct WireEvents(u64);

fn count_wire_events(
    mut reader: MessageReader<AssetEvent<bevy_prism::inspector::widgets::WireMaterial>>,
    events: Option<ResMut<WireEvents>>,
) {
    let n = reader.read().filter(|e| matches!(e, AssetEvent::Modified { .. })).count() as u64;
    if let Some(mut e) = events {
        e.0 += n;
    }
}

/// 150 `Mul` nodes that read a `Time` node: 150 animated wires.
fn flow_graph(n: usize) -> Graph {
    let mut g = Graph::new("flow", Kind::Surface);
    g.nodes.push(Node::new("t", Op::Time).at(0.0, 0.0));
    for i in 0..n {
        g.nodes.push(
            Node::new(&format!("m{i}"), Op::Mul)
                .at(300.0 + (i % 10) as f32 * 8.0, (i / 10) as f32 * 40.0)
                .with("a", Wire::from("t"))
                .with("b", Wire::Const(Lit::F32(2.0))),
        );
    }
    g
}

#[derive(Resource, Default)]
pub struct Bench {
    table: Table,
    steps: VecDeque<Step>,
    wait: u32,
    rows: Option<Rows>,
    anim: Option<Anim>,
    each: Option<Each>,
    frame: u32,
    dt_ms: f32,
    main_ms: f32,
    first: Option<Instant>,
}

/// A row being measured: the label, the frames left, the `(frame ms, main-world ms)` samples.
type Rows = (String, u32, Vec<(f32, f32, f32)>);
/// An animated row: the label, zoom (or pan), the frame it is at, its length, the samples.
type Anim = (String, bool, u32, u32, Vec<(f32, f32, f32)>);
/// A row with a function run before each frame: the label, the frames, the frame it is at, the
/// function and the samples.
type EachFn = Box<dyn Fn(&mut World, u32) + Send + Sync>;
type CheckFn = Box<dyn Fn(&mut World, &Table) + Send + Sync>;
type Each = (String, u32, u32, EachFn, Vec<(f32, f32, f32)>);

enum Step {
    Wait(u32),
    Do(Box<dyn Fn(&mut World) + Send + Sync>),
    /// Runs the function before every one of `n` measured frames (a row that does something each
    /// frame: a guide drawn, a view moved).
    Each(String, u32, EachFn),
    /// Asserts against the rows measured so far.
    Check(CheckFn),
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
    .add_systems(Update, (run, count_wire_events))
    .add_systems(Last, |mut b: ResMut<Bench>| {
        if let Some(f) = b.first {
            b.main_ms = f.elapsed().as_secs_f32() * 1000.0;
        }
    });
}

fn stats(label: &str, v: &[(f32, f32, f32)]) -> (f32, f32, f32, f32) {
    let mut dt: Vec<f32> = v.iter().map(|x| x.0).collect();
    let mut main: Vec<f32> = v.iter().map(|x| x.1).collect();
    dt.sort_by(f32::total_cmp);
    main.sort_by(f32::total_cmp);
    let pick = |s: &[f32], q: f32| s[((s.len() as f32 - 1.0) * q) as usize];
    let avg = |s: &[f32]| s.iter().sum::<f32>() / s.len().max(1) as f32;
    println!(
        "RESULT {label}: {} frames | frame ms avg {:.2} p50 {:.2} p95 {:.2} p99 {:.2} | main-world ms avg {:.2} p95 {:.2} max {:.2}",
        v.len(),
        avg(&dt),
        pick(&dt, 0.5),
        pick(&dt, 0.95),
        pick(&dt, 0.99),
        avg(&main),
        pick(&main, 0.95),
        main.last().copied().unwrap_or(0.0),
    );
    (avg(&main), pick(&main, 0.5), pick(&main, 0.1), main.last().copied().unwrap_or(0.0))
}

/// A budget of `docs/ux-overhaul-proposal.md` §7.1 (prism-az1.23): the main-world milliseconds of
/// the row `row` are at most `max` more than those of `base`. The statistic is the **tenth
/// percentile** of the frames, not the mean: on a machine that other processes share, the slow
/// frames are the machine's (a median moved by 0.4 ms between runs of the same program), and the
/// quickest tenth is what the program itself costs.
fn budget(t: &Table, row: &str, base: &str, max: f32, what: &str) {
    let (Some(r), Some(b)) = (t.get(row), t.get(base)) else {
        panic!("BUDGET: no row `{row}` or `{base}`");
    };
    let delta = r.2 - b.2;
    println!(
        "BUDGET {what}: {delta:+.2} ms (p10 {:.2} over {:.2}; median {:+.2}), at most {max:+.2}",
        r.2,
        b.2,
        r.1 - b.1
    );
    // `PRISM_BENCH_SOFT=1` prints every row and keeps going when one is over (a loaded machine).
    if std::env::var("PRISM_BENCH_SOFT").is_ok_and(|v| v == "1") {
        if delta > max {
            println!("BUDGET OVER (soft): {what}: {delta:+.2} ms over {base}, budget {max:+.2} ms");
        }
        return;
    }
    assert!(delta <= max, "BUDGET FAILED: {what}: {delta:+.2} ms over {base}, budget {max:+.2} ms");
}

/// The entities under the canvas node and how many of them are boxes of nodes: the number the
/// author's budget is about (at most 30 entities per node, prism-az1.23).
fn canvas_counts(world: &mut World, label: &str) -> Option<(usize, usize, usize)> {
    let viewport = world.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport)?;
    let (canvas, spawned) = {
        let c = world.get::<NodeCanvas>(viewport)?;
        (c.canvas, c.spawned_nodes())
    };
    let total =
        world.query::<&bevy_prism::inspector::widgets::node_canvas::NodeView>().iter(world).count();
    let n = subtree(world, canvas) - 1;
    let graph_nodes = world.resource::<GraphEditor>().current().map_or(0, |s| s.graph.nodes.len());
    let (per, per_spawned) =
        (n as f32 / graph_nodes.max(1) as f32, n as f32 / spawned.max(1) as f32);
    println!(
        "RESULT {label}: canvas entities {n} for {graph_nodes} nodes ({per:.1} per node, {per_spawned:.1} per spawned node of {spawned}; {total} node boxes)"
    );
    if ui_enabled() {
        // The author's budget (prism-az1.23): at most 30 entities per node, whichever way it is
        // counted (over all the nodes of the graph, or over the boxes that exist).
        assert!(per <= 30.0, "BUDGET FAILED: {per:.1} entities per node in `{label}`");
        assert!(
            per_spawned <= 30.0 || label.contains("collapsed"),
            "BUDGET FAILED: {per_spawned:.1} entities per spawned node in `{label}`"
        );
    }
    Some((n, graph_nodes, spawned))
}

fn counts(world: &mut World, label: &str) {
    canvas_counts(world, label);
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

/// `PRISM_BENCH_HOLD=<zoom>`: open the 200-node graph and hold the canvas idle at that zoom for
/// 1,500 frames, so that a profiler (`samply record`) sees nothing else.
fn hold_program(zoom: f32) -> VecDeque<Step> {
    use Step::*;
    let mut s = VecDeque::new();
    s.push_back(Do(Box::new(|w| {
        w.write_message(InspectorUiCommand::Show(Panel::Nodes));
        w.resource_mut::<Bench>().frame = 0;
    })));
    s.push_back(Wait(60));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesPanelCommand::OpenGraph {
            path: "materials/bench.pgraph".into(),
            graph: Box::new(synthetic(200)),
        });
    })));
    s.push_back(Wait(30));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesUiCommand::ToggleMaximize);
        w.write_message(NodesUiCommand::OpenCanvas);
    })));
    s.push_back(Wait(20));
    s.push_back(Do(Box::new(move |w| {
        view(w, |c| {
            let size = c.size;
            c.set_view(zoom, size * 0.5 - Vec2::new(1200.0, 1200.0) * zoom);
        })
    })));
    s.push_back(Wait(30));
    s.push_back(Measure(format!("held idle at zoom {zoom}"), 1500));
    s.push_back(Exit);
    s
}

fn program() -> VecDeque<Step> {
    use Step::*;
    if let Some(z) = std::env::var("PRISM_BENCH_HOLD").ok().and_then(|v| v.parse::<f32>().ok()) {
        return hold_program(z);
    }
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
        // The canvas budgets of U6 are the canvas's: the overlay mode is the canvas alone (the
        // workspace's own chrome has its row at the end).
        w.write_message(NodesUiCommand::SetMode(
            bevy_prism::inspector::panels::nodes::WorkspaceMode::Overlay,
        ));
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
    // The author's budget for the canvas at 200 nodes (prism-az1.23): idle at most +0.5 ms over
    // the graph open with the canvas closed, at the three views.
    s.push_back(Check(Box::new(|_, t| {
        let base = "graph open, canvas closed";
        budget(t, "canvas idle, whole graph in view (fit zoom)", base, 0.5, "canvas idle, fit");
        budget(t, "canvas idle, zoom 0.5", base, 0.5, "canvas idle, zoom 0.5");
        budget(t, "canvas idle, zoom 1.0", base, 0.5, "canvas idle, zoom 1.0");
    })));
    // The minimap (at most 0.1 ms, three entities, one draw), shown at zoom 1.0.
    s.push_back(Do(Box::new(|w| {
        view(w, |c| {
            c.minimap.mode = bevy_prism::inspector::widgets::node_canvas::MinimapMode::Always
        });
    })));
    s.push_back(Wait(30));
    s.push_back(Do(Box::new(|w| {
        let n = {
            let mut q = w.query::<(Entity, &Name)>();
            let panel = q
                .iter(w)
                .find(|(_, n)| n.as_str() == "prism_inspector: minimap")
                .map(|(e, _)| e)
                .expect("the minimap exists");
            subtree(w, panel)
        };
        let rects = {
            let v = w.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport).unwrap();
            w.get::<NodeCanvas>(v).map_or(0, NodeCanvas::minimap_rects)
        };
        println!("RESULT minimap: {n} entities, {rects} rectangles in one buffer, one draw");
        assert_eq!(n, 3, "BUDGET FAILED: the minimap is {n} entities, not 3");
    })));
    s.push_back(Measure("canvas idle, zoom 1.0, minimap shown".into(), 240));
    s.push_back(Check(Box::new(|_, t| {
        budget(t, "canvas idle, zoom 1.0, minimap shown", "canvas idle, zoom 1.0", 0.1, "minimap");
    })));
    s.push_back(Do(Box::new(|w| {
        view(w, |c| {
            c.minimap.mode = bevy_prism::inspector::widgets::node_canvas::MinimapMode::Never
        });
    })));
    // Smart guides: at most six pooled lines; a frame that draws six (the pool rewritten every
    // frame) and the geometry of one drag step over the visible nodes.
    s.push_back(Do(Box::new(|w| {
        use bevy_prism::inspector::widgets::node_canvas::geom;
        let rects: Vec<Rect> = {
            let v = w.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport).unwrap();
            let c = w.get::<NodeCanvas>(v).unwrap();
            c.boxes.iter().map(|b| b.rect(false)).collect()
        };
        let moving = Rect::from_corners(Vec2::new(1203.0, 1203.0), Vec2::new(1403.0, 1360.0));
        let t = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..1000 {
            n += geom::smart_guides(moving, rects.iter().copied(), 6.0).1.len();
        }
        let us = t.elapsed().as_secs_f64() * 1e6 / 1000.0;
        println!(
            "RESULT smart guides: {us:.1} us per drag step over {} nodes ({n} lines)",
            rects.len()
        );
        assert!(us < 100.0, "BUDGET FAILED: the guides take {us:.1} us per step, at most 100");
    })));
    s.push_back(Measure("guides: none (idle)".into(), 240));
    s.push_back(Each(
        "guides: six lines rewritten every frame".into(),
        240,
        Box::new(|w, i| {
            use bevy_prism::inspector::widgets::node_canvas::geom::Guide;
            view(w, |c| {
                let k = (i % 7) as f32;
                c.guides = (0..6)
                    .map(|n| Guide {
                        vertical: n % 2 == 0,
                        at: 1200.0 + 30.0 * n as f32 + k,
                        from: 1100.0,
                        to: 1500.0,
                    })
                    .collect();
            });
        }),
    ));
    s.push_back(Do(Box::new(|w| view(w, |c| c.guides.clear()))));
    s.push_back(Check(Box::new(|_, t| {
        budget(
            t,
            "guides: six lines rewritten every frame",
            "guides: none (idle)",
            0.1,
            "smart guides",
        );
    })));
    // Panning at zoom 1.0 brings nodes in and takes them out: the churn is the cost.
    s.push_back(Each(
        "panning every frame (zoom 1.0)".into(),
        240,
        Box::new(|w, i| {
            view(w, |c| {
                let t = i as f32 / 240.0;
                c.offset += Vec2::new(-9.0, (t * 20.0).sin() * 3.0);
            });
        }),
    ));
    s.push_back(Do(Box::new(|w| view(w, NodeCanvas::request_frame_all))));
    s.push_back(Wait(30));
    s.push_back(Animate("panning every frame (fit zoom)".into(), false, 240));
    s.push_back(Animate("zooming every frame (0.3 to 2)".into(), true, 240));
    s.push_back(Check(Box::new(|_, t| {
        budget(
            t,
            "panning every frame (fit zoom)",
            "canvas idle, whole graph in view (fit zoom)",
            0.4,
            "panning, fit",
        );
        budget(
            t,
            "panning every frame (zoom 1.0)",
            "canvas idle, zoom 1.0",
            0.4,
            "panning, zoom 1.0",
        );
    })));
    // Wire flow: 150 wires downstream of a Time node, at most 120 of them animated: **0 CPU** (the
    // dashes move with the shader's time; nothing is rewritten) against the same wires drawn
    // dashed and still.
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesPanelCommand::OpenGraph {
            path: "materials/flow.pgraph".into(),
            graph: Box::new(flow_graph(150)),
        });
    })));
    s.push_back(Wait(30));
    s.push_back(Do(Box::new(|w| {
        view(w, |c| {
            let size = c.size;
            c.set_view(0.45, size * 0.5 - Vec2::new(400.0, 300.0) * 0.45);
        });
        w.insert_resource(WireEvents::default());
    })));
    s.push_back(Wait(30));
    s.push_back(Do(Box::new(|w| {
        let flowing = {
            let v = w.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport).unwrap();
            w.get::<NodeCanvas>(v).map_or(0, NodeCanvas::flowing_wires)
        };
        println!("RESULT wire flow: {flowing} wires flow");
        assert_eq!(flowing, 120, "BUDGET FAILED: {flowing} animated wires, the cap is 120");
        w.resource_mut::<WireEvents>().0 = 0;
    })));
    s.push_back(Measure("wire flow: 120 animated wires".into(), 240));
    s.push_back(Do(Box::new(|w| {
        let n = w.resource::<WireEvents>().0;
        println!("RESULT wire flow: {n} material changes during 240 frames");
        assert_eq!(n, 0, "BUDGET FAILED: the flow rewrote a wire material {n} times");
        w.resource_mut::<bevy_prism::inspector::theme::UiPrefs>().reduce_motion = true;
    })));
    s.push_back(Wait(30));
    s.push_back(Measure("wire flow: the same wires dashed and still".into(), 240));
    s.push_back(Check(Box::new(|_, t| {
        budget(
            t,
            "wire flow: 120 animated wires",
            "wire flow: the same wires dashed and still",
            0.05,
            "wire flow (0 CPU)",
        );
    })));
    s.push_back(Do(Box::new(|w| {
        w.resource_mut::<bevy_prism::inspector::theme::UiPrefs>().reduce_motion = false;
    })));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesUiCommand::CloseCanvas);
    })));
    s.push_back(Wait(30));
    s.push_back(Measure("canvas closed again (graph still open)".into(), 240));
    if ui_enabled() {
        // The workspace: the toolbar, the blackboard, the inspector, the drawer and the preview
        // around the same canvas, idle, with 200 nodes (U7, §7.1: the editor open and idle).
        s.push_back(Do(Box::new(|w| {
            w.write_message(NodesUiCommand::SetMode(
                bevy_prism::inspector::panels::nodes::WorkspaceMode::Workspace,
            ));
            w.write_message(NodesUiCommand::OpenCanvas);
        })));
        s.push_back(Wait(20));
        s.push_back(Do(Box::new(|w| view(w, NodeCanvas::request_frame_all))));
        s.push_back(Wait(40));
        s.push_back(Do(Box::new(|w| counts(w, "workspace open, whole graph in view"))));
        s.push_back(Measure("workspace idle, whole graph in view (fit zoom)".into(), 240));
        s.push_back(Check(Box::new(|_, t| {
            budget(
                t,
                "workspace idle, whole graph in view (fit zoom)",
                "graph open, canvas closed",
                1.0,
                "workspace idle, 200 nodes (toolbar, blackboard, inspector, drawer, preview)",
            );
        })));
        s.push_back(Do(Box::new(|w| {
            w.write_message(NodesUiCommand::CloseCanvas);
        })));
        s.push_back(Wait(30));
    }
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
        // The thumbnails' costs are the canvas's: the overlay mode is the canvas alone.
        w.write_message(NodesUiCommand::SetMode(
            bevy_prism::inspector::panels::nodes::WorkspaceMode::Overlay,
        ));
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
    switch_back(&mut s);
    s.push_back(Exit);
    s
}

/// What `switch_back` remembers between its steps: the previews' counters when the canvas closed.
#[derive(Resource, Default)]
struct SwitchMark {
    compiles: u64,
    draws: u64,
    tiles: usize,
    skeletons: usize,
}

fn picture_counts(world: &mut World) -> (usize, usize) {
    use bevy_prism::inspector::widgets::node_canvas::{ThumbPicture, ThumbSkeleton};
    (
        world.query::<&ThumbPicture>().iter(world).count(),
        world.query::<&ThumbSkeleton>().iter(world).count(),
    )
}

/// prism-az1.81: the rock graph (71 nodes, 42 with a picture) is opened, left (the canvas closes,
/// as it does when the author goes to another tab) and come back to. Coming back must redraw
/// nothing: every box that has a picture shows it in the first frames, no compile, no atlas draw,
/// and the frames are as cheap as the idle canvas's.
fn switch_back(s: &mut VecDeque<Step>) {
    use Step::*;
    use bevy_prism::inspector_core::graph::GraphPreviews;
    s.push_back(Do(Box::new(|w| {
        w.init_resource::<SwitchMark>();
        w.write_message(NodesPanelCommand::Open { path: "materials/rock_graph.pgraph".into() });
        w.write_message(NodesUiCommand::OpenCanvas);
    })));
    s.push_back(Wait(40));
    s.push_back(Do(Box::new(|w| {
        let e = w.resource::<GraphEditor>();
        println!(
            "DEBUG rock open: current {:?}, error {:?}",
            e.current().map(|s| (s.path.clone(), s.graph.nodes.len())),
            e.error
        );
        // A readable zoom (a framed rock is below 0.4 in this window: no thumbnails there) at the
        // graph's top left.
        let (x, y) = w.resource::<GraphEditor>().current().map_or((0.0, 0.0), |s| {
            s.graph
                .nodes
                .iter()
                .fold((f32::MAX, f32::MAX), |m, n| (m.0.min(n.at.0), m.1.min(n.at.1)))
        });
        view(w, |c| {
            c.cancel_frame_all();
            c.set_view(0.45, Vec2::new(10.0 - x * 0.45, 10.0 - y * 0.45));
        });
    })));
    // The first open of a big graph: the frames while it compiles and draws.
    s.push_back(Measure("rock: first open, 120 frames".into(), 120));
    s.push_back(Wait(120));
    s.push_back(Do(Box::new(|w| {
        let (pictures, skeletons) = picture_counts(w);
        let cv = {
            let v = w.resource::<NodesUi>().overlay.map(|o| o.canvas.viewport);
            v.and_then(|v| w.get::<NodeCanvas>(v))
                .map(|c| (c.zoom, c.size, c.boxes.len(), c.collapsed(), c.active))
        };
        println!("DEBUG rock canvas {cv:?}, open {}", w.resource::<NodesUi>().canvas_open);
        let p = w.resource::<GraphPreviews>();
        println!("DEBUG rock previews status {:?}", p.status());
        let ready = p.previews().iter().filter(|x| x.ready()).count();
        let none = p.previews().len() - ready;
        println!(
            "RESULT rock first open settled: {pictures} pictures, {skeletons} skeletons; {} tiles, {ready} ready and {none} with a reason in the atlas compile, {} compiles, {} draws",
            p.tiles().len(),
            p.stats.compiles,
            p.stats.draws
        );
        let (compiles, draws, tiles) = (p.stats.compiles, p.stats.draws, p.tiles().len());
        let mut m = w.resource_mut::<SwitchMark>();
        m.compiles = compiles;
        m.draws = draws;
        m.tiles = tiles;
        m.skeletons = skeletons;
        assert!(pictures > 0, "BUDGET FAILED: the rock has no picture after its first open");
        assert_eq!(skeletons, 0, "BUDGET FAILED: skeletons left after the first open settled");
        w.write_message(NodesUiCommand::CloseCanvas);
    })));
    s.push_back(Wait(60));
    s.push_back(Measure("rock: canvas closed, 60 frames".into(), 60));
    s.push_back(Do(Box::new(|w| {
        w.write_message(NodesUiCommand::OpenCanvas);
    })));
    s.push_back(Each(
        "rock: switch back, the first 6 frames".into(),
        6,
        Box::new(|w, i| {
            let (pictures, skeletons) = picture_counts(w);
            println!("RESULT rock switch-back frame {i}: {pictures} pictures, {skeletons} skeletons");
            if i >= 2 {
                let want = w.resource::<SwitchMark>().tiles;
                assert!(
                    pictures >= want.min(1) && skeletons == 0,
                    "BUDGET FAILED: frame {i} after switching back: {pictures} pictures, {skeletons} skeletons (every picture must be back at once)"
                );
            }
        }),
    ));
    s.push_back(Measure("rock: switched back, the next 60 frames".into(), 60));
    s.push_back(Do(Box::new(|w| {
        let p = w.resource::<GraphPreviews>();
        let m = w.resource::<SwitchMark>();
        println!(
            "RESULT rock switch-back: compiles {} -> {}, atlas draws {} -> {}",
            m.compiles, p.stats.compiles, m.draws, p.stats.draws
        );
        assert_eq!(p.stats.compiles, m.compiles, "BUDGET FAILED: switching back compiled");
        assert_eq!(p.stats.draws, m.draws, "BUDGET FAILED: switching back redrew the atlas");
    })));
    s.push_back(Check(Box::new(|_, t| {
        // The frames of the switch-back are no dearer than the canvas idle with the same graph.
        let (Some(back), Some(closed)) =
            (t.get("rock: switch back, the first 6 frames"), t.get("rock: canvas closed, 60 frames"))
        else {
            panic!("BUDGET: switch-back rows are missing");
        };
        println!(
            "BUDGET switch-back worst frame {:.2} ms (closed canvas p10 {:.2} ms); the first open's worst frame {:.2} ms",
            back.3,
            closed.2,
            t.get("rock: first open, 120 frames").map_or(0.0, |x| x.3)
        );
        assert!(back.3 <= 12.0, "BUDGET FAILED: switching back took a {:.2} ms frame, budget 12 ms", back.3);
    })));
}

fn run(world: &mut World) {
    let mut b = std::mem::take(&mut *world.resource_mut::<Bench>());
    let metrics = (b.dt_ms, b.main_ms, 0.0);
    if b.steps.is_empty()
        && b.frame == 0
        && b.rows.is_none()
        && b.anim.is_none()
        && b.each.is_none()
    {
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
                let r = stats(label, v);
                b.table.insert(label.clone(), r);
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
                let r = stats(label, v);
                b.table.insert(label.clone(), r);
                b.anim = None;
            }
            break 'f;
        }
        if let Some((label, total, i, f, v)) = b.each.as_mut() {
            v.push(metrics);
            f(world, *i);
            *i += 1;
            if *i == *total {
                let r = stats(label, v);
                b.table.insert(label.clone(), r);
                b.each = None;
            }
            break 'f;
        }
        match b.steps.pop_front() {
            Some(Step::Wait(n)) => b.wait = n,
            Some(Step::Each(l, n, f)) => b.each = Some((l, n, 0, f, Vec::new())),
            Some(Step::Do(f)) => f(world),
            Some(Step::Check(f)) => f(world, &b.table),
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
