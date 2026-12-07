//! Tidy and Straighten (`prism_nodes::edit::layout`, M4 of the UX overhaul): no overlaps, forward
//! wires only, idempotence, crossings not worse than the input, the selection's anchor, groups,
//! the budget of §7.1, and the rock's Tidy golden (`PRISM_UPDATE_GOLDEN=1` rewrites it).

mod common;

use std::collections::BTreeSet;
use std::time::Instant;

use prism_nodes::edit::layout::{self, TidyOptions};
use prism_nodes::{Graph, GraphStore, Group, Kind, Lit, Node, NodeLibrary, Op, Wire, parse};

use common::Rng;

fn assets() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bevy_prism/assets")
}

fn read(rel: &str) -> Graph {
    let text = std::fs::read_to_string(assets().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    parse(&text).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The store the rock needs (its subgraph).
fn store() -> GraphStore {
    let mut s = GraphStore::new();
    s.insert(
        "materials/lib/wet_grade.pgraph",
        read("materials/lib/wet_grade.pgraph"),
    );
    s
}

/// The size of every box of `graph`, estimated with the real library.
fn sizes(
    graph: &Graph,
    lib: &NodeLibrary,
    store: &GraphStore,
) -> impl Fn(&Node) -> (f32, f32) + use<> {
    let table: std::collections::BTreeMap<String, (f32, f32)> = graph
        .nodes
        .iter()
        .map(|n| {
            (
                n.id.clone(),
                layout::estimate_size(graph, n, lib, store, false),
            )
        })
        .collect();
    move |n: &Node| table[&n.id]
}

/// The size of a box with one row per wired input (at least one).
fn rows(n: &Node) -> (f32, f32) {
    (
        200.0,
        28.0 + 4.0 + n.inputs.0.len().max(1) as f32 * 24.0 + 8.0,
    )
}

fn node(id: &str, from: &[&str]) -> Node {
    let mut n = Node::new(id, Op::Add);
    for (i, f) in from.iter().enumerate() {
        n = n.with(["a", "b"][i], Wire::from(f));
    }
    n
}

fn graph_of(nodes: Vec<Node>) -> Graph {
    let mut g = Graph::new("t", Kind::Surface);
    g.nodes = nodes;
    g
}

/// Eight nodes at one place, wired as a diamond with a long wire and a loner.
fn small() -> Graph {
    graph_of(vec![
        node("a", &[]),
        node("b", &[]),
        node("c", &["a", "b"]),
        node("d", &["a"]),
        node("e", &["c", "d"]),
        node("f", &["a", "e"]),
        node("loner", &[]),
    ])
}

/// A layered random DAG of `count` nodes: ids `n000`.., positions all at the origin.
fn dag(count: usize, seed: u64) -> Graph {
    let mut rng = Rng(seed);
    let width = 20;
    let mut nodes: Vec<Node> = Vec::new();
    for i in 0..count {
        let layer = i / width;
        let mut n = Node::new(&format!("n{i:03}"), Op::Add);
        if layer == 0 {
            n = n
                .with("a", Wire::Const(Lit::F32(1.0)))
                .with("b", Wire::Const(Lit::F32(2.0)));
        } else {
            for port in ["a", "b"] {
                let back = 1 + rng.below(layer.min(3));
                let l = layer - back;
                let src = l * width + rng.below(width);
                n = n.with(port, Wire::from(&format!("n{src:03}")));
            }
        }
        nodes.push(n);
    }
    graph_of(nodes)
}

fn scatter(g: &mut Graph, seed: u64) {
    let mut rng = Rng(seed);
    for n in &mut g.nodes {
        n.at = (rng.below(3000) as f32, rng.below(3000) as f32);
    }
}

/// Tidy twice: the first call leaves no overlap and no wire to the left, the second moves nothing.
fn check(name: &str, g: &mut Graph, size: &dyn Fn(&Node) -> (f32, f32)) {
    let opts = TidyOptions::default();
    let moves = layout::tidy(g, None, size, &opts);
    layout::apply(g, &moves);
    assert_eq!(
        layout::overlaps(g, size),
        Vec::new(),
        "{name}: nodes overlap"
    );
    assert_eq!(
        layout::backward_wires(g, size),
        0,
        "{name}: a wire goes back"
    );
    assert!(
        layout::tidy(g, None, size, &opts).is_empty(),
        "{name}: tidy twice is not tidy once"
    );
    // On the grid, relative to the corner the layout kept.
    let min = |f: fn(&Node) -> f32| g.nodes.iter().map(f).fold(f32::INFINITY, f32::min);
    let (x0, y0) = (min(|n| n.at.0), min(|n| n.at.1));
    for n in &g.nodes {
        assert_eq!((n.at.0 - x0) % 8.0, 0.0, "{name}: {} is off the grid", n.id);
        assert_eq!((n.at.1 - y0) % 8.0, 0.0, "{name}: {} is off the grid", n.id);
    }
}

#[test]
fn a_small_graph_is_tidy_and_idempotent() {
    let mut g = small();
    check("small", &mut g, &rows);
    let x = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().at.0;
    assert_eq!(x("a"), 0.0);
    assert!(x("c") > x("a") && x("e") > x("c") && x("f") > x("e"));
    // The loner is in the first column, below the rest.
    assert_eq!(x("loner"), 0.0);
    let y = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().at.1;
    assert!(y("loner") > y("a") && y("loner") > y("b"));
}

#[test]
fn the_golden_graphs_are_tidy_and_idempotent() {
    let (lib, store) = (common::lib(), store());
    for rel in [
        "materials/moss_stone.pgraph",
        "materials/rock_graph.pgraph",
        "materials/graph_preview/texture_chain.pgraph",
    ] {
        let mut g = read(rel);
        let size = sizes(&g, &lib, &store);
        check(rel, &mut g, &size);
    }
}

#[test]
fn a_graph_of_200_nodes_is_tidy_and_idempotent() {
    let mut g = dag(200, 7);
    scatter(&mut g, 11);
    check("dag200", &mut g, &rows);
}

#[test]
fn the_result_does_not_depend_on_the_positions_nor_the_order_of_the_nodes() {
    let size = &rows;
    let opts = TidyOptions {
        keep_anchor: false,
        ..Default::default()
    };
    let base = dag(120, 3);
    let want = |g: &Graph| {
        let mut h = g.clone();
        let m = layout::tidy(&h, None, size, &opts);
        layout::apply(&mut h, &m);
        h.nodes.sort_by(|a, b| a.id.cmp(&b.id));
        h.nodes.iter().map(|n| n.at).collect::<Vec<_>>()
    };
    let mut scattered = base.clone();
    scatter(&mut scattered, 5);
    assert_eq!(want(&base), want(&scattered));
}

/// The rock's Tidy as text: `id x y`, sorted by id.
fn rock_tidy() -> (Graph, Graph) {
    let (lib, store) = (common::lib(), store());
    // (The file's own layout is the tidied one now: the input is the rock scattered.)
    let mut before = read("materials/rock_graph.pgraph");
    scatter(&mut before, 5);
    let size = sizes(&before, &lib, &store);
    let opts = TidyOptions {
        keep_anchor: false,
        ..Default::default()
    };
    let mut after = before.clone();
    let moves = layout::tidy(&after, None, &size, &opts);
    layout::apply(&mut after, &moves);
    (before, after)
}

#[test]
fn the_rock_tidy_golden() {
    let (lib, store) = (common::lib(), store());
    let (_, after) = rock_tidy();
    let size = sizes(&after, &lib, &store);
    assert_eq!(layout::overlaps(&after, &size), Vec::new());
    assert_eq!(layout::backward_wires(&after, &size), 0);
    let mut lines: Vec<String> = after
        .nodes
        .iter()
        .map(|n| format!("{} {} {}", n.id, n.at.0, n.at.1))
        .collect();
    lines.sort();
    common::assert_golden("u8/rock_graph_tidy.txt", &(lines.join("\n") + "\n"));
}

#[test]
fn tidy_does_not_cross_more_than_the_input_on_the_rock() {
    let (lib, store) = (common::lib(), store());
    let (before, after) = rock_tidy();
    let size = sizes(&before, &lib, &store);
    let (b, a) = (
        layout::crossings(&before, &size),
        layout::crossings(&after, &size),
    );
    println!("rock crossings: before {b}, after {a}");
    assert!(a <= b, "{a} crossings after, {b} before");
}

#[test]
fn tidy_does_not_cross_more_than_the_input_on_a_shuffled_dag() {
    let mut g = dag(200, 21);
    scatter(&mut g, 22);
    let b = layout::crossings(&g, &rows);
    let moves = layout::tidy(&g, None, &rows, &TidyOptions::default());
    layout::apply(&mut g, &moves);
    let a = layout::crossings(&g, &rows);
    println!("dag200 crossings: before {b}, after {a}");
    assert!(a <= b, "{a} crossings after, {b} before");
}

#[test]
fn a_selection_keeps_its_corner_and_nothing_else_moves() {
    let mut g = small();
    let spots = [
        (900.0, 300.0),
        (50.0, 700.0),
        (400.0, 20.0),
        (13.0, 5.0),
        (777.0, 777.0),
        (30.0, 900.0),
        (2000.0, 2000.0),
    ];
    for (n, s) in g.nodes.iter_mut().zip(spots) {
        n.at = s;
    }
    let sel: BTreeSet<String> = ["c", "d", "e"].iter().map(|s| s.to_string()).collect();
    let corner = |g: &Graph| {
        let it = g.nodes.iter().filter(|n| sel.contains(&n.id));
        (
            it.clone().map(|n| n.at.0).fold(f32::INFINITY, f32::min),
            it.map(|n| n.at.1).fold(f32::INFINITY, f32::min),
        )
    };
    let before = corner(&g);
    let others: Vec<(String, (f32, f32))> = g
        .nodes
        .iter()
        .filter(|n| !sel.contains(&n.id))
        .map(|n| (n.id.clone(), n.at))
        .collect();
    let opts = TidyOptions::default();
    let moves = layout::tidy(&g, Some(&sel), &rows, &opts);
    assert!(!moves.is_empty());
    assert!(moves.iter().all(|(id, _)| sel.contains(id)));
    layout::apply(&mut g, &moves);
    assert_eq!(corner(&g), before);
    for (id, at) in others {
        assert_eq!(g.nodes.iter().find(|n| n.id == id).unwrap().at, at);
    }
    // Only the wires inside the selection count: c and d are sources, e is to their right.
    let at = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().at;
    assert!(at("e").0 > at("c").0 && at("e").0 > at("d").0);
    assert_eq!(at("c").0, at("d").0);
    assert!(layout::tidy(&g, Some(&sel), &rows, &opts).is_empty());
}

#[test]
fn straighten_levels_the_wire_to_the_consumer() {
    let a = node("a", &[]).at(0.0, 0.0);
    let b = Node::new("b", Op::Add)
        .with("a", Wire::Const(Lit::F32(1.0)))
        .with("b", Wire::from("a"))
        .at(400.0, 100.0);
    let mut g = graph_of(vec![a, b]);
    let port_y = |_: &Node, port: &str, input: bool| {
        if input {
            32.0 + (if port == "b" { 1.5 } else { 0.5 }) * 24.0
        } else {
            32.0 + 0.5 * 24.0
        }
    };
    let sel: BTreeSet<String> = ["a".to_string()].into();
    let moves = layout::straighten(&g, &sel, &rows, &port_y);
    assert_eq!(moves, vec![("a".to_string(), (0.0, 124.0))]);
    layout::apply(&mut g, &moves);
    let (a, b) = (&g.nodes[0], &g.nodes[1]);
    assert_eq!(a.at.1 + port_y(a, "", false), b.at.1 + port_y(b, "b", true));
    assert_eq!(a.at.0, 0.0);
    assert!(layout::straighten(&g, &sel, &rows, &port_y).is_empty());
}

#[test]
fn straighten_does_not_move_a_node_onto_another() {
    let a = node("a", &[]).at(0.0, 0.0);
    let b = node("b", &["a"]).at(400.0, 100.0);
    // Another node sits where `a` would go.
    let wall = node("wall", &[]).at(0.0, 110.0);
    let g = graph_of(vec![a, b, wall]);
    let port_y = |_: &Node, _: &str, _: bool| 44.0;
    let sel: BTreeSet<String> = ["a".to_string()].into();
    assert!(layout::straighten(&g, &sel, &rows, &port_y).is_empty());
}

#[test]
fn the_members_of_a_group_stay_together() {
    let mut g = graph_of(vec![
        node("a", &[]),
        node("b", &[]),
        node("c", &[]),
        node("d", &[]),
        node("e", &[]),
        node("p", &["a", "b"]),
        node("q", &["c", "d"]),
        node("r", &["e", "p"]),
        node("s", &["q", "r"]),
    ]);
    g.groups.push(Group {
        title: "pair".into(),
        nodes: vec!["a".into(), "d".into()],
        color: None,
    });
    check("groups", &mut g, &rows);
    let mut column: Vec<&Node> = g.nodes.iter().filter(|n| n.at.0 == 0.0).collect();
    column.sort_by(|a, b| a.at.1.total_cmp(&b.at.1));
    let at: Vec<usize> = column
        .iter()
        .enumerate()
        .filter(|(_, n)| n.id == "a" || n.id == "d")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(at.len(), 2);
    assert_eq!(at[1], at[0] + 1, "a non-member sits between the members");
}

#[test]
fn a_cycle_does_not_hang_tidy() {
    let mut g = graph_of(vec![
        node("a", &["c"]),
        node("b", &["a"]),
        node("c", &["b"]),
        node("self", &["self"]),
    ]);
    let moves = layout::tidy(&g, None, &rows, &TidyOptions::default());
    layout::apply(&mut g, &moves);
    assert_eq!(layout::overlaps(&g, &rows), Vec::new());
    let sel: BTreeSet<String> = ["a".to_string(), "b".to_string()].into();
    layout::straighten(&g, &sel, &rows, &|_, _, _| 44.0);
}

#[test]
fn tidy_of_200_nodes_fits_the_budget() {
    let mut g = dag(200, 7);
    scatter(&mut g, 11);
    let opts = TidyOptions::default();
    let mut best = f64::INFINITY;
    for _ in 0..10 {
        let t = Instant::now();
        let moves = layout::tidy(&g, None, &rows, &opts);
        best = best.min(t.elapsed().as_secs_f64() * 1000.0);
        std::hint::black_box(moves);
    }
    println!("tidy of 200 nodes: {best:.3} ms");
    // §7.1: 5 ms in release; a 4x margin for a busy machine.
    #[cfg(not(debug_assertions))]
    assert!(best <= 20.0, "tidy took {best:.3} ms");
}
