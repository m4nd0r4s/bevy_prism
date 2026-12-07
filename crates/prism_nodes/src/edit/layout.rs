//! Tidy and Straighten, the layout commands of the node editor (proposal §4.1 "Auto-layout", M4).
//!
//! **Tidy** is a layered layout (Sugiyama, simplified): the columns are the longest path from the
//! sources (sources at the left, but one that feeds a late node is moved next to its first reader;
//! output nodes in the last column), the order inside a column comes
//! from barycenter sweeps over the layered graph (long wires get a virtual node per column they
//! cross, so they take part in the ordering), the vertical position of every node is the
//! closest one to the median of its neighbours that keeps the gaps (an isotonic regression per
//! column), and everything is snapped to [`GRID`]. The members of a [`Group`](crate::Group) stay
//! together as one unit inside a column. The result is a **pure function** of the graph's
//! topology, the node sizes, the selection and the options: the current positions of the nodes
//! are read only for the anchor of a selection, so `tidy` applied twice equals `tidy` applied
//! once (the second call returns no moves).
//!
//! **Straighten** moves each selected node vertically so that the wire to its consumer is
//! horizontal.
//!
//! Nothing here knows about Bevy or about pixels: the caller passes the size of every node box
//! (see [`estimate_size`] for the model's estimate) and, for Straighten, where the ports are.

use std::collections::{BTreeMap, BTreeSet};

use crate::edit::{Types, input_ports, output_ports};
use crate::library::NodeLibrary;
use crate::model::*;
use crate::store::GraphStore;

/// Space between two columns.
pub const COLUMN_GAP: f32 = 80.0;
/// Vertical space between two nodes of a column.
pub const ROW_GAP: f32 = 32.0;
/// Tidy snaps every position to this grid.
pub const GRID: f32 = 8.0;

/// Width of a node box (mirrors `NODE_W` of the inspector's canvas geometry).
const NODE_W: f32 = 200.0;
/// Height of the title bar (mirrors `HEADER_H`).
const HEADER_H: f32 = 28.0;
/// Height of a port row (mirrors `ROW_H`).
const ROW_H: f32 = 24.0;
/// Space between the title bar and the first row (mirrors `TOP_PAD`).
const TOP_PAD: f32 = 4.0;
/// Space under the last row (mirrors `PAD_BOTTOM`).
const PAD_BOTTOM: f32 = 8.0;
/// The box of a reroute (mirrors `REROUTE_SIZE`).
const REROUTE_SIZE: f32 = 20.0;
/// What a node with a thumbnail adds to its height in [`estimate_size`]. It is 0 until the
/// caller passes the exact sizes of its boxes (the thumbnail's size is a choice of each node).
pub const THUMB_H: f32 = 0.0;

/// The size of the box of `node` in canvas units (an estimate of what the canvas draws): 200
/// wide, tall for the title bar and one row per visible input or per output, whichever are more
/// (at least one row); a reroute is a 20 by 20 dot. `with_thumb` adds [`THUMB_H`].
pub fn estimate_size(
    graph: &Graph,
    node: &Node,
    lib: &NodeLibrary,
    store: &GraphStore,
    with_thumb: bool,
) -> (f32, f32) {
    if matches!(node.op, Op::Reroute) {
        return (REROUTE_SIZE, REROUTE_SIZE);
    }
    let ins = input_ports(graph, node, lib, store)
        .iter()
        .filter(|p| !p.hidden)
        .count();
    let outs = output_ports(graph, node, lib, store, &Types::new()).len();
    let rows = ins.max(outs).max(1);
    let thumb = if with_thumb { THUMB_H } else { 0.0 };
    (
        NODE_W,
        HEADER_H + TOP_PAD + rows as f32 * ROW_H + PAD_BOTTOM + thumb,
    )
}

/// The options of [`tidy`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TidyOptions {
    /// Space between two columns.
    pub column_gap: f32,
    /// Vertical space between two nodes of a column.
    pub row_gap: f32,
    /// `true`: the result keeps the top left corner of the bounding box of the nodes laid out (the
    /// whole graph, or the selection); the positions are on the grid relative to it. `false`:
    /// the top left corner is the origin.
    pub keep_anchor: bool,
}

impl Default for TidyOptions {
    fn default() -> Self {
        Self {
            column_gap: COLUMN_GAP,
            row_gap: ROW_GAP,
            keep_anchor: true,
        }
    }
}

/// Rounds `v` up to the grid.
fn ceil_grid(v: f64) -> f64 {
    let g = f64::from(GRID);
    (v / g).ceil() * g
}

/// Rounds `v` to the nearest point of the grid.
fn round_grid(v: f64) -> f64 {
    let g = f64::from(GRID);
    (v / g).round() * g
}

/// A size that is a number and not negative.
fn clean(size: (f32, f32)) -> (f64, f64) {
    let f = |v: f32| {
        if v.is_finite() {
            f64::from(v.max(0.0))
        } else {
            0.0
        }
    };
    (f(size.0), f(size.1))
}

/// The wires of a graph between nodes, as indices into `graph.nodes`: `(source, consumer)`.
/// Only the first node of an id counts; a wire to an unknown node, or to the node itself, is not
/// an edge. Each pair appears once, however many ports connect it.
struct Wiring {
    /// Index of the first node of each id.
    index: BTreeMap<String, usize>,
    /// Rank of every node in `(id, position)` order: the tie-break of every choice.
    rank: Vec<usize>,
    /// `true` for the nodes that are the first of their id.
    first: Vec<bool>,
}

impl Wiring {
    fn new(graph: &Graph) -> Self {
        let mut index = BTreeMap::new();
        let mut first = vec![false; graph.nodes.len()];
        for (i, n) in graph.nodes.iter().enumerate() {
            if !index.contains_key(&n.id) {
                index.insert(n.id.clone(), i);
                first[i] = true;
            }
        }
        let mut order: Vec<usize> = (0..graph.nodes.len()).collect();
        order.sort_by(|&a, &b| graph.nodes[a].id.cmp(&graph.nodes[b].id).then(a.cmp(&b)));
        let mut rank = vec![0; order.len()];
        for (r, &i) in order.iter().enumerate() {
            rank[i] = r;
        }
        Self { index, rank, first }
    }

    /// The nodes `node` reads, as `(source, input port name, source port)`, in port order.
    fn reads<'a>(
        &self,
        graph: &'a Graph,
        node: usize,
    ) -> impl Iterator<Item = (usize, &'a str, Option<&'a str>)> {
        graph.nodes[node].inputs.0.iter().filter_map(move |p| {
            let Wire::From(src, port) = &p.wire else {
                return None;
            };
            let s = *self.index.get(src)?;
            (s != node).then_some((s, p.name.as_str(), port.as_deref()))
        })
    }
}

/// An acyclic view of a set of nodes: the edges that are not back edges of a depth-first search
/// (so a graph with a cycle still has a layout), and a topological order.
struct Dag {
    /// Sources first.
    order: Vec<usize>,
    /// The nodes each node reads, sorted by rank.
    preds: Vec<Vec<usize>>,
    /// The nodes that read each node, sorted by rank.
    succs: Vec<Vec<usize>>,
}

/// Builds the [`Dag`] of nodes `0..n` from `edges` (`(source, consumer)`), with `rank` as the
/// order of every choice.
fn dag(n: usize, rank: &[usize], edges: &[(usize, usize)]) -> Dag {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(s, d) in edges {
        out[s].push(d);
    }
    for o in &mut out {
        o.sort_by_key(|&v| rank[v]);
        o.dedup();
    }
    let mut starts: Vec<usize> = (0..n).collect();
    starts.sort_by_key(|&v| rank[v]);
    // 0 = new, 1 = on the stack, 2 = done.
    let mut state = vec![0u8; n];
    let mut post = Vec::with_capacity(n);
    let mut kept: Vec<(usize, usize)> = Vec::with_capacity(edges.len());
    for &root in &starts {
        if state[root] != 0 {
            continue;
        }
        state[root] = 1;
        let mut stack = vec![(root, 0usize)];
        while let Some(&mut (v, ref mut next)) = stack.last_mut() {
            if let Some(&w) = out[v].get(*next) {
                *next += 1;
                match state[w] {
                    0 => {
                        kept.push((v, w));
                        state[w] = 1;
                        stack.push((w, 0));
                    }
                    1 => {} // a back edge: ignored
                    _ => kept.push((v, w)),
                }
            } else {
                state[v] = 2;
                post.push(v);
                stack.pop();
            }
        }
    }
    post.reverse();
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (s, d) in kept {
        succs[s].push(d);
        preds[d].push(s);
    }
    for l in preds.iter_mut().chain(succs.iter_mut()) {
        l.sort_by_key(|&v| rank[v]);
    }
    Dag {
        order: post,
        preds,
        succs,
    }
}

/// Counts the crossings of the edges between two adjacent layers: `edges` are
/// `(position above, position below)`.
fn layer_crossings(edges: &mut [(usize, usize)], below: usize) -> usize {
    edges.sort_unstable();
    // Inversions of the lower positions, in order of the upper ones (equal upper positions do not
    // cross): a Fenwick tree over the lower positions.
    let mut tree = vec![0usize; below + 1];
    let mut total = 0;
    let mut seen = 0;
    let mut i = 0;
    while i < edges.len() {
        let mut j = i;
        while j < edges.len() && edges[j].0 == edges[i].0 {
            // Edges already inserted whose lower position is strictly greater.
            let mut le = 0;
            let mut k = edges[j].1 + 1;
            while k > 0 {
                le += tree[k];
                k -= k.isolate_lowest_one();
            }
            total += seen - le;
            j += 1;
        }
        for e in &edges[i..j] {
            let mut k = e.1 + 1;
            while k <= below {
                tree[k] += 1;
                k += k.isolate_lowest_one();
            }
            seen += 1;
        }
        i = j;
    }
    total
}

/// The layered graph: every wire spans one layer; a longer wire has virtual nodes in between.
struct Layered {
    /// `layers[l]`: the vertices of layer `l` in order (`< n` are real nodes).
    layers: Vec<Vec<usize>>,
    /// Layer of every vertex.
    layer: Vec<usize>,
    /// The vertices of the previous layer each vertex is wired to.
    up: Vec<Vec<usize>>,
    /// The vertices of the next layer each vertex is wired to.
    down: Vec<Vec<usize>>,
    /// Tie-break rank of every vertex (a virtual node ranks as the source of its wire).
    trank: Vec<usize>,
    /// The group of every real vertex (the first one that has it).
    group: Vec<Option<usize>>,
    /// Number of groups.
    groups: usize,
}

impl Layered {
    fn crossings(&self, pos: &[usize]) -> usize {
        let mut total = 0;
        for l in 0..self.layers.len().saturating_sub(1) {
            let mut edges: Vec<(usize, usize)> = Vec::new();
            for &v in &self.layers[l] {
                for &w in &self.down[v] {
                    edges.push((pos[v], pos[w]));
                }
            }
            total += layer_crossings(&mut edges, self.layers[l + 1].len());
        }
        total
    }

    /// Sorts layer `l` by `bary`, with the members of a group in the layer together.
    fn sort_layer(&mut self, l: usize, bary: &[f64], pos: &mut [usize]) {
        let mut avg = vec![(0.0f64, 0usize); self.groups];
        for &v in &self.layers[l] {
            if let Some(g) = self.group[v] {
                avg[g].0 += bary[v];
                avg[g].1 += 1;
            }
        }
        let key = |v: usize| match self.group[v] {
            Some(g) => (avg[g].0 / avg[g].1 as f64, g),
            None => (bary[v], usize::MAX),
        };
        let mut layer = std::mem::take(&mut self.layers[l]);
        layer.sort_by(|&a, &b| {
            let (ka, kb) = (key(a), key(b));
            ka.0.total_cmp(&kb.0)
                .then(ka.1.cmp(&kb.1))
                .then(self.trank[a].cmp(&self.trank[b]))
                .then(a.cmp(&b))
        });
        for (i, &v) in layer.iter().enumerate() {
            pos[v] = i;
        }
        self.layers[l] = layer;
    }

    fn forward(&mut self, pos: &mut [usize]) {
        for l in 1..self.layers.len() {
            let mut bary = vec![0.0; self.layer.len()];
            for &v in &self.layers[l] {
                let up = &self.up[v];
                bary[v] = up.iter().map(|&u| pos[u] as f64).sum::<f64>() / up.len().max(1) as f64;
            }
            self.sort_layer(l, &bary, pos);
        }
    }

    fn backward(&mut self, pos: &mut [usize]) {
        for l in (0..self.layers.len().saturating_sub(1)).rev() {
            let mut bary = vec![0.0; self.layer.len()];
            for &v in &self.layers[l] {
                let down = &self.down[v];
                bary[v] = if down.is_empty() {
                    pos[v] as f64
                } else {
                    down.iter().map(|&u| pos[u] as f64).sum::<f64>() / down.len() as f64
                };
            }
            self.sort_layer(l, &bary, pos);
        }
    }
}

/// The weighted isotonic regression of `a` (non-decreasing least squares, pool adjacent
/// violators): the closest non-decreasing sequence to `a`.
fn isotonic(a: &[f64], w: &[f64]) -> Vec<f64> {
    // Blocks of (weighted sum, weight, length).
    let mut blocks: Vec<(f64, f64, usize)> = Vec::with_capacity(a.len());
    for (&v, &wt) in a.iter().zip(w) {
        blocks.push((v * wt, wt, 1));
        while blocks.len() > 1 {
            let (s2, w2, n2) = blocks[blocks.len() - 1];
            let (s1, w1, n1) = blocks[blocks.len() - 2];
            if s1 / w1 <= s2 / w2 {
                break;
            }
            blocks.truncate(blocks.len() - 2);
            blocks.push((s1 + s2, w1 + w2, n1 + n2));
        }
    }
    let mut out = Vec::with_capacity(a.len());
    for (s, wt, n) in blocks {
        out.extend(std::iter::repeat_n(s / wt, n));
    }
    out
}

/// The median of `v` (the mean of the two in the middle when even).
fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    Some(if v.len() % 2 == 1 {
        v[m]
    } else {
        (v[m - 1] + v[m]) / 2.0
    })
}

/// The new top left position of every node that moves, when the nodes in `selection` (all of the
/// graph's when `None`) are laid out as columns (see the module docs), in graph order.
///
/// With a selection only the wires between selected nodes count, and the nodes outside it do not
/// move. Nodes without wires in scope go to the first column, below the others. `size` gives
/// every node's box. An empty result means the layout is already tidy (`tidy` is idempotent).
/// A cycle in the graph does not stop the layout: the wires that close it are ignored.
pub fn tidy(
    graph: &Graph,
    selection: Option<&BTreeSet<String>>,
    size: &dyn Fn(&Node) -> (f32, f32),
    opts: &TidyOptions,
) -> Vec<(String, (f32, f32))> {
    let wiring = Wiring::new(graph);
    // The nodes in scope, as indices into `graph.nodes` (local index = position in `scope`).
    let scope: Vec<usize> = (0..graph.nodes.len())
        .filter(|&i| wiring.first[i] && selection.is_none_or(|s| s.contains(&graph.nodes[i].id)))
        .collect();
    let n = scope.len();
    if n == 0 {
        return Vec::new();
    }
    let mut local = vec![usize::MAX; graph.nodes.len()];
    for (l, &i) in scope.iter().enumerate() {
        local[i] = l;
    }
    let rank: Vec<usize> = scope.iter().map(|&i| wiring.rank[i]).collect();
    let sizes: Vec<(f64, f64)> = scope
        .iter()
        .map(|&i| clean(size(&graph.nodes[i])))
        .collect();
    let mut edges = Vec::new();
    for (l, &i) in scope.iter().enumerate() {
        for (s, _, _) in wiring.reads(graph, i) {
            if local[s] != usize::MAX {
                edges.push((local[s], l));
            }
        }
    }
    let dag = dag(n, &rank, &edges);

    // Layers: the longest path from the sources; an output node nobody reads goes to the last.
    let isolated: Vec<bool> = (0..n)
        .map(|v| dag.preds[v].is_empty() && dag.succs[v].is_empty())
        .collect();
    let mut layer = vec![0usize; n];
    for &v in &dag.order {
        layer[v] = dag.preds[v]
            .iter()
            .map(|&p| layer[p] + 1)
            .max()
            .unwrap_or(0);
    }
    // A source goes next to its first reader, not to the left edge: a `Property` of the rock that
    // feeds a node ten columns in would otherwise draw a wire across the whole graph.
    for v in 0..n {
        if dag.preds[v].is_empty()
            && let Some(first) = dag.succs[v].iter().map(|&w| layer[w]).min()
        {
            layer[v] = first.saturating_sub(1).max(layer[v]);
        }
    }
    let is_end =
        |v: usize| graph.nodes[scope[v]].op.is_output() && dag.succs[v].is_empty() && !isolated[v];
    let last = (0..n)
        .filter(|&v| !isolated[v] && !is_end(v))
        .map(|v| layer[v])
        .max()
        .unwrap_or(0);
    for (v, l) in layer.iter_mut().enumerate() {
        if is_end(v) {
            *l = (*l).max(last);
        }
    }
    let connected: Vec<usize> = (0..n).filter(|&v| !isolated[v]).collect();
    let layer_count = connected.iter().map(|&v| layer[v] + 1).max().unwrap_or(0);

    // Groups: those whose members are all in scope (two at least), a node in the first of them.
    let mut group_of: Vec<Option<usize>> = vec![None; n];
    let mut groups = 0;
    for g in &graph.groups {
        let members: Vec<usize> = g
            .nodes
            .iter()
            .filter_map(|id| wiring.index.get(id))
            .map(|&i| local[i])
            .collect();
        let whole = g.nodes.iter().all(|id| {
            wiring
                .index
                .get(id)
                .is_some_and(|&i| local[i] != usize::MAX)
        });
        if members.len() < 2 || !whole {
            continue;
        }
        for m in members {
            if group_of[m].is_none() {
                group_of[m] = Some(groups);
            }
        }
        groups += 1;
    }

    // The layered graph, with virtual nodes for the wires that cross columns.
    let mut lay = Layered {
        layers: vec![Vec::new(); layer_count],
        layer: layer.clone(),
        up: vec![Vec::new(); n],
        down: vec![Vec::new(); n],
        trank: rank.clone(),
        group: group_of,
        groups,
    };
    for &v in &connected {
        lay.layers[layer[v]].push(v);
    }
    for &v in &connected {
        for &w in &dag.succs[v] {
            let mut prev = v;
            for l in layer[v] + 1..layer[w] {
                let d = lay.layer.len();
                lay.layer.push(l);
                lay.up.push(vec![prev]);
                lay.down.push(Vec::new());
                lay.trank.push(rank[v]);
                lay.group.push(None);
                lay.down[prev].push(d);
                lay.layers[l].push(d);
                prev = d;
            }
            lay.up[w].push(prev);
            lay.down[prev].push(w);
        }
    }
    let total = lay.layer.len();
    let mut pos = vec![0usize; total];
    // The first order: layer 0 by id, the rest by a forward sweep.
    if layer_count > 0 {
        let bary: Vec<f64> = (0..total).map(|v| lay.trank[v] as f64).collect();
        lay.sort_layer(0, &bary, &mut pos);
        lay.forward(&mut pos);
    }
    let mut best = lay.layers.clone();
    let mut best_cross = lay.crossings(&pos);
    for _ in 0..4 {
        if best_cross == 0 {
            break;
        }
        lay.backward(&mut pos);
        lay.forward(&mut pos);
        let c = lay.crossings(&pos);
        if c < best_cross {
            best_cross = c;
            best = lay.layers.clone();
        }
    }
    let columns: Vec<Vec<usize>> = best
        .into_iter()
        .map(|l| l.into_iter().filter(|&v| v < n).collect())
        .collect();

    // Rows: separation of consecutive nodes of a column, on the grid.
    let gap = ceil_grid(f64::from(opts.row_gap.max(0.0)));
    let sep: Vec<f64> = sizes.iter().map(|s| ceil_grid(s.1) + gap).collect();
    let mut y = vec![0.0f64; n];
    for col in &columns {
        let mut at = 0.0;
        for &v in col {
            y[v] = at;
            at += sep[v];
        }
    }
    let center = |y: &[f64], v: usize| y[v] + sizes[v].1 / 2.0;
    let place = |y: &mut Vec<f64>, col: &[usize], nb: &[Vec<usize>]| {
        let mut target = Vec::with_capacity(col.len());
        let mut weight = Vec::with_capacity(col.len());
        let mut off = Vec::with_capacity(col.len());
        let mut at = 0.0;
        for &v in col {
            let mut cs: Vec<f64> = nb[v].iter().map(|&u| center(y, u)).collect();
            let (t, w) = match median(&mut cs) {
                Some(c) => (c - sizes[v].1 / 2.0, 1.0),
                None => (y[v], 0.01),
            };
            target.push(t - at);
            weight.push(w);
            off.push(at);
            at += sep[v];
        }
        let z = isotonic(&target, &weight);
        for (i, &v) in col.iter().enumerate() {
            y[v] = z[i] + off[i];
        }
    };
    for _ in 0..4 {
        for col in columns.iter().skip(1) {
            place(&mut y, col, &dag.preds);
        }
        for col in columns.iter().rev().skip(1) {
            place(&mut y, col, &dag.succs);
        }
    }
    let top = connected
        .iter()
        .map(|&v| y[v])
        .fold(f64::INFINITY, f64::min);
    let top = if top.is_finite() { top } else { 0.0 };
    for &v in &connected {
        y[v] = round_grid(y[v] - top);
    }
    // After the rounding: the gaps hold (rounding is monotone and the separations are on the
    // grid), the pass makes sure of it.
    for col in &columns {
        for w in col.windows(2) {
            y[w[1]] = y[w[1]].max(y[w[0]] + sep[w[0]]);
        }
    }

    // Columns: x by the widest node, the nodes without wires below the first column.
    let mut x = vec![0.0f64; n];
    let iso: Vec<usize> = (0..n).filter(|&v| isolated[v]).collect();
    let mut col_x = 0.0;
    let mut col_width: Vec<f64> = columns
        .iter()
        .map(|c| c.iter().map(|&v| sizes[v].0).fold(0.0, f64::max))
        .collect();
    if col_width.is_empty() {
        col_width.push(0.0);
    }
    let first_width = iso.iter().map(|&v| sizes[v].0).fold(col_width[0], f64::max);
    col_width[0] = first_width;
    let col_gap = ceil_grid(f64::from(opts.column_gap.max(0.0)));
    for (l, col) in columns.iter().enumerate() {
        for &v in col {
            x[v] = col_x;
        }
        col_x += ceil_grid(col_width[l]) + col_gap;
    }
    let mut bottom = columns
        .first()
        .map(|c| c.iter().map(|&v| y[v] + sep[v]).fold(0.0, f64::max))
        .unwrap_or(0.0);
    for &v in &iso {
        x[v] = 0.0;
        y[v] = bottom;
        bottom += sep[v];
    }

    // Where the layout goes.
    let origin = if opts.keep_anchor {
        let fold = |f: &dyn Fn(&(f32, f32)) -> f32| {
            let m = scope
                .iter()
                .map(|&i| f(&graph.nodes[i].at))
                .filter(|v| v.is_finite())
                .fold(f32::INFINITY, f32::min);
            if m.is_finite() { m } else { 0.0 }
        };
        (fold(&|a| a.0), fold(&|a| a.1))
    } else {
        (0.0, 0.0)
    };
    let mut moves = Vec::new();
    for (l, &i) in scope.iter().enumerate() {
        let new = (origin.0 + x[l] as f32, origin.1 + y[l] as f32);
        if new != graph.nodes[i].at {
            moves.push((graph.nodes[i].id.clone(), new));
        }
    }
    moves
}

/// `true` when two boxes overlap (touching edges do not).
fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

/// The box `(x, y, w, h)` of `node` at its position.
fn rect(node: &Node, size: &dyn Fn(&Node) -> (f32, f32)) -> (f32, f32, f32, f32) {
    let (w, h) = size(node);
    (node.at.0, node.at.1, w, h)
}

/// Straighten: moves each node of `selection` that has a consumer vertically, so that the row of
/// the output it feeds the consumer from is level with the row of the consumer's input.
/// `port_y(node, port, is_input)` is the offset of a port's row from the top of the node's box
/// (the port is `""` for a wire that names no output). The consumer is the first (by id) node
/// that reads the node, whether it is selected or not; the nodes are visited from the sinks to
/// the sources, so that the consumer is already where it stays. Only `y` changes. A node whose
/// straightened box would overlap another node of the graph stays where it is. Idempotent.
/// Returns the new top left corner of every node that moves, in graph order.
pub fn straighten(
    graph: &Graph,
    selection: &BTreeSet<String>,
    size: &dyn Fn(&Node) -> (f32, f32),
    port_y: &dyn Fn(&Node, &str, bool) -> f32,
) -> Vec<(String, (f32, f32))> {
    let wiring = Wiring::new(graph);
    let n = graph.nodes.len();
    let mut edges = Vec::new();
    for i in (0..n).filter(|&i| wiring.first[i]) {
        for (s, _, _) in wiring.reads(graph, i) {
            edges.push((s, i));
        }
    }
    let dag = dag(n, &wiring.rank, &edges);
    let mut cur: Vec<(f32, f32)> = graph.nodes.iter().map(|nd| nd.at).collect();
    let boxes = |cur: &[(f32, f32)], i: usize| {
        let (w, h) = size(&graph.nodes[i]);
        (cur[i].0, cur[i].1, w, h)
    };
    // Moving a node can free the place another one was refused: go again until nothing moves.
    for _ in 0..8 {
        let mut moved = false;
        for &v in dag.order.iter().rev() {
            if !wiring.first[v] || !selection.contains(&graph.nodes[v].id) {
                continue;
            }
            let Some(&c) = dag.succs[v].first() else {
                continue;
            };
            let Some((_, in_port, out_port)) = wiring.reads(graph, c).find(|&(s, _, _)| s == v)
            else {
                continue;
            };
            let (node, consumer) = (&graph.nodes[v], &graph.nodes[c]);
            let new_y = cur[c].1 + port_y(consumer, in_port, true)
                - port_y(node, out_port.unwrap_or(""), false);
            if !new_y.is_finite() || new_y == cur[v].1 {
                continue;
            }
            let mut probe = cur.clone();
            probe[v].1 = new_y;
            let me = boxes(&probe, v);
            let free = (0..n)
                .filter(|&u| u != v)
                .all(|u| !overlap(me, boxes(&probe, u)));
            if free {
                cur[v].1 = new_y;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    graph
        .nodes
        .iter()
        .zip(&cur)
        .filter(|(nd, at)| nd.at != **at)
        .map(|(nd, at)| (nd.id.clone(), *at))
        .collect()
}

/// The pairs of nodes (by id, in graph order) whose boxes overlap at their positions. Boxes that
/// only touch do not overlap.
pub fn overlaps(graph: &Graph, size: &dyn Fn(&Node) -> (f32, f32)) -> Vec<(String, String)> {
    let boxes: Vec<_> = graph.nodes.iter().map(|n| rect(n, size)).collect();
    let mut out = Vec::new();
    for a in 0..boxes.len() {
        for b in a + 1..boxes.len() {
            if overlap(boxes[a], boxes[b]) {
                out.push((graph.nodes[a].id.clone(), graph.nodes[b].id.clone()));
            }
        }
    }
    out
}

/// The wires of the graph as straight segments: from the middle of the right edge of the source
/// box to the middle of the left edge of the consumer's box.
fn segments(graph: &Graph, size: &dyn Fn(&Node) -> (f32, f32)) -> Vec<((f64, f64), (f64, f64))> {
    let wiring = Wiring::new(graph);
    let mut out = Vec::new();
    for i in (0..graph.nodes.len()).filter(|&i| wiring.first[i]) {
        for (s, _, _) in wiring.reads(graph, i) {
            let (src, dst) = (&graph.nodes[s], &graph.nodes[i]);
            let (sw, sh) = size(src);
            let (_, dh) = size(dst);
            out.push((
                (f64::from(src.at.0 + sw), f64::from(src.at.1 + sh / 2.0)),
                (f64::from(dst.at.0), f64::from(dst.at.1 + dh / 2.0)),
            ));
        }
    }
    out
}

/// The number of pairs of wires that properly cross, drawn as straight segments between the
/// middle of the source's right edge and the middle of the consumer's left edge (wires that share
/// an end, or touch, do not cross), at the nodes' positions.
pub fn crossings(graph: &Graph, size: &dyn Fn(&Node) -> (f32, f32)) -> usize {
    let segs = segments(graph, size);
    let side = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        let v = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if v > 0.0 {
            1
        } else if v < 0.0 {
            -1
        } else {
            0
        }
    };
    let mut count = 0;
    for i in 0..segs.len() {
        for j in i + 1..segs.len() {
            let ((a, b), (c, d)) = (segs[i], segs[j]);
            let (d1, d2) = (side(a, b, c), side(a, b, d));
            let (d3, d4) = (side(c, d, a), side(c, d, b));
            if d1 * d2 < 0 && d3 * d4 < 0 {
                count += 1;
            }
        }
    }
    count
}

/// The number of wires whose source is not strictly left of its consumer: the source's box
/// (`size` gives its width) reaches the consumer's left edge.
pub fn backward_wires(graph: &Graph, size: &dyn Fn(&Node) -> (f32, f32)) -> usize {
    let wiring = Wiring::new(graph);
    let mut count = 0;
    for i in (0..graph.nodes.len()).filter(|&i| wiring.first[i]) {
        for (s, _, _) in wiring.reads(graph, i) {
            let src = &graph.nodes[s];
            if src.at.0 + size(src).0 > graph.nodes[i].at.0 {
                count += 1;
            }
        }
    }
    count
}

/// Sets the position of every node in `moves` (what [`tidy`] and [`straighten`] return).
pub fn apply(graph: &mut Graph, moves: &[(String, (f32, f32))]) {
    for (id, at) in moves {
        if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == *id) {
            n.at = *at;
        }
    }
}
