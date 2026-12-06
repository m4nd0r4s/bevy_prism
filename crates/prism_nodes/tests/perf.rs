//! Compile time (proposal §4.6): the rock-sized graph in at most 2 ms and a synthetic 500-node
//! graph in at most 20 ms, on an M4 Pro, **release**. The limits are asserted only in release
//! (`cargo test --release -p prism_nodes --test perf -- --nocapture` prints the numbers); a debug
//! build only checks that nothing is quadratic or worse (a generous limit).

mod common;

use std::time::Instant;

use common::*;
use prism_nodes::{Graph, Kind, Lit, Node, Op, Property, Ty, Wire, compile};

/// A layered DAG of about `n` nodes with the mix a real material has: shared inputs and
/// properties, arithmetic, switches, library calls and a few labels.
fn synthetic(n: usize) -> Graph {
    let mut g = Graph::new("synthetic", Kind::Surface);
    g.properties = vec![
        Property::Param {
            name: "scale".into(),
            ty: Ty::F32,
            default: Lit::F32(0.5),
            ui: None,
            src: Default::default(),
        },
        Property::Variant {
            name: "a".into(),
            ty: Ty::BOOL,
            values: Vec::new(),
            default: Lit::Bool(true),
            src: Default::default(),
        },
        Property::Variant {
            name: "b".into(),
            ty: Ty::BOOL,
            values: Vec::new(),
            default: Lit::Bool(false),
            src: Default::default(),
        },
    ];
    let mut nodes = vec![
        Node::new("pos", Op::Input("world_position".into())),
        Node::new("nrm", Op::Input("world_normal".into())),
        Node::new("scale", Op::Property("scale".into())),
    ];
    let mut pool: Vec<String> = vec!["pos".into(), "nrm".into()];
    let mut rng = Rng(7);
    let mut i = 0;
    while nodes.len() < n {
        let id = format!("n{i}");
        // The first input is the previous node (so every node is live), the second a random
        // earlier one (so values are shared).
        let a = Wire::from(pool.last().unwrap());
        let b = Wire::from(&pool[rng.below(pool.len())]);
        let node = match i % 8 {
            0 | 4 => Node::new(&id, Op::Add).with("a", a).with("b", b),
            1 | 5 => Node::new(&id, Op::Mul)
                .with("a", a)
                .with("b", Wire::from("scale")),
            2 => Node::new(&id, Op::Mix)
                .with("a", a)
                .with("b", b)
                .with("t", Wire::Const(Lit::F32(0.3))),
            3 => Node::new(
                &id,
                Op::StaticSwitch(if i % 16 == 3 { "A" } else { "!B" }.into()),
            )
            .with("on", a)
            .with("off", b),
            6 => {
                let f = format!("f{i}");
                nodes.push(Node::new(&f, Op::Call("bevy_prism::noise::fbm3".into())).with("p", a));
                Node::new(&id, Op::Mul)
                    .with("a", b)
                    .with("b", Wire::from(&f))
            }
            _ => Node::new(&id, Op::Normalize).with("v", a),
        };
        let node = if i % 11 == 0 {
            node.label(&format!("lbl{i}"))
        } else {
            node
        };
        nodes.push(node);
        pool.push(id);
        i += 1;
    }
    let last = pool.last().unwrap().clone();
    let mid = pool[pool.len() / 2].clone();
    nodes.push(
        Node::new("out", Op::SurfaceOutput)
            .with("base_color", Wire::from(&last))
            .with("emissive", Wire::from(&mid)),
    );
    g.nodes = nodes;
    g
}

/// The best of `runs` compiles, in milliseconds.
fn best_ms(g: &Graph, runs: usize) -> f64 {
    let lib = lib();
    let o = opts("synthetic");
    (0..runs)
        .map(|_| {
            let t = Instant::now();
            let c = compile(g, &lib, &o);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            assert!(c.ok(), "{:?}", c.diagnostics);
            assert!(
                c.wesl.lines().count() > g.nodes.len() / 3,
                "most nodes are live"
            );
            std::hint::black_box(c);
            ms
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn compile_time_targets() {
    let rock = synthetic(75);
    let big = synthetic(500);
    assert!(
        (75..=77).contains(&rock.nodes.len()),
        "{}",
        rock.nodes.len()
    );
    assert!(big.nodes.len() >= 500);
    let moss = graph("moss_stone.pgraph");
    let (t_moss, t_rock, t_big) = (best_ms(&moss, 50), best_ms(&rock, 50), best_ms(&big, 20));
    println!(
        "compile: moss_stone ({} nodes) {t_moss:.3} ms, rock-sized ({} nodes) {t_rock:.3} ms, 500 nodes ({}) {t_big:.3} ms",
        moss.nodes.len(),
        rock.nodes.len(),
        big.nodes.len()
    );
    let release = !cfg!(debug_assertions);
    // Release: the targets of §4.6. Debug: only a guard against a blow-up.
    let (limit_rock, limit_big) = if release {
        (2.0, 20.0)
    } else {
        (200.0, 1000.0)
    };
    assert!(
        t_rock <= limit_rock,
        "rock-sized graph: {t_rock:.3} ms > {limit_rock} ms"
    );
    assert!(
        t_big <= limit_big,
        "500 nodes: {t_big:.3} ms > {limit_big} ms"
    );
}

/// The real acceptance graph (`rock_graph.pgraph`: 71 nodes, a subgraph, nested static switches,
/// library calls), which prism-c9z.37 asked for in place of the synthetic one: release, at most
/// 2 ms (§4.6).
#[test]
fn the_real_rock_graph_compiles_within_the_target() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bevy_prism/assets");
    let read =
        |p: &str| prism_nodes::parse(&std::fs::read_to_string(root.join(p)).unwrap()).unwrap();
    let rock = read("materials/rock_graph.pgraph");
    let mut store = prism_nodes::GraphStore::new();
    store.insert(
        "materials/lib/wet_grade.pgraph",
        read("materials/lib/wet_grade.pgraph"),
    );
    let lib = lib();
    let o = prism_nodes::CompileOptions {
        path: "materials/rock_graph.pgraph".into(),
        store,
        ..Default::default()
    };
    let best = (0..100)
        .map(|_| {
            let t = Instant::now();
            let c = compile(&rock, &lib, &o);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            assert!(c.ok(), "{:?}", c.diagnostics);
            std::hint::black_box(c);
            ms
        })
        .fold(f64::INFINITY, f64::min);
    println!(
        "compile: the real rock graph ({} nodes) {best:.3} ms",
        rock.nodes.len()
    );
    let limit = if cfg!(debug_assertions) { 200.0 } else { 2.0 };
    assert!(best <= limit, "the rock graph: {best:.3} ms > {limit} ms");
}

/// What the plugin pays at startup: scanning every built-in module (22 modules, about 3,200 lines
/// of WESL with 270 functions). Release: at most 100 ms; debug: a guard against a blow-up.
#[test]
fn scanning_the_built_in_libraries_is_cheap() {
    let sources = common::library::all();
    let lines: usize = sources.iter().map(|(_, s, _)| s.lines().count()).sum();
    let best = (0..5)
        .map(|_| {
            let t = Instant::now();
            let lib = common::library::scan(&sources);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            std::hint::black_box(lib.len());
            ms
        })
        .fold(f64::INFINITY, f64::min);
    println!(
        "scan: {} modules, {lines} lines, {best:.1} ms",
        sources.len()
    );
    let limit = if cfg!(debug_assertions) {
        3000.0
    } else {
        100.0
    };
    assert!(best <= limit, "{best:.1} ms > {limit} ms");
}
