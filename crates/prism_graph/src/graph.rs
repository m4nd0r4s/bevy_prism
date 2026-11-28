//! Per-resource DAG construction, stage inference, topological order, batches and DOT.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::fmt::Write as _;

use bevy::ecs::resource::Resource;

use crate::diagnostic::{GraphDiagnostic, GraphSeverity};
use crate::{
    Access, GPU_AMBIGUITY, GPU_CYCLE, GPU_STAGE, GPU_UNKNOWN_LABEL, GpuResource, GpuStage, Scope,
};

/// Node kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// A compute dispatch (can be grouped with other dispatches in the same compute pass).
    Dispatch,
    /// A user render system (`add_prism_render_system`); always isolated.
    RenderSystem,
    /// Non-executed consumer ([`GpuConsumer`](crate::GpuConsumer)); only constrains the graph.
    Consumer,
    /// Another node kind executed in isolation (future extensions).
    Other(&'static str),
}

impl NodeKind {
    /// Prism executes this node.
    pub fn executes(self) -> bool {
        !matches!(self, NodeKind::Consumer)
    }

    /// Can share a compute pass with other dispatches.
    pub fn batchable(self) -> bool {
        matches!(self, NodeKind::Dispatch)
    }
}

/// A node of the GPU graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuNode {
    /// Display name (diagnostics, DOT, timings). Should identify the node.
    pub name: String,
    /// Labels accepted by [`GpuOrder`](crate::GpuOrder) (besides `name`).
    pub labels: Vec<String>,
    /// Kind.
    pub kind: NodeKind,
    /// Scope (stage inference).
    pub scope: Scope,
    /// Explicit stage; `None` = inferred.
    pub stage: Option<GpuStage>,
    /// Minimum stage for inference.
    pub min_stage: Option<GpuStage>,
    /// Explicit order (`JobOrder`): lowest first.
    pub order: i32,
    /// Spawn/registration order (final tie-breaker).
    pub seq: u64,
    /// Accessed resources.
    pub accesses: Vec<(GpuResource, Access)>,
    /// Labels that must run before.
    pub after: Vec<String>,
    /// Labels that must run after.
    pub before: Vec<String>,
}

impl GpuNode {
    /// Node `name` of kind `kind`, with no accesses and an inferred stage.
    pub fn new(name: impl Into<String>, kind: NodeKind) -> Self {
        Self {
            name: name.into(),
            labels: Vec::new(),
            kind,
            scope: Scope::Global,
            stage: None,
            min_stage: None,
            order: 0,
            seq: 0,
            accesses: Vec::new(),
            after: Vec::new(),
            before: Vec::new(),
        }
    }

    /// Explicit stage.
    pub fn stage(mut self, s: GpuStage) -> Self {
        self.stage = Some(s);
        self
    }

    /// Scope.
    pub fn scope(mut self, s: Scope) -> Self {
        self.scope = s;
        self
    }

    /// Minimum stage.
    pub fn min_stage(mut self, s: GpuStage) -> Self {
        self.min_stage = Some(s);
        self
    }

    /// Explicit order.
    pub fn order(mut self, o: i32) -> Self {
        self.order = o;
        self
    }

    /// Spawn order.
    pub fn seq(mut self, s: u64) -> Self {
        self.seq = s;
        self
    }

    /// Extra label.
    pub fn label(mut self, l: impl Into<String>) -> Self {
        self.labels.push(l.into());
        self
    }

    /// Access to a resource.
    pub fn access(mut self, r: impl Into<GpuResource>, a: Access) -> Self {
        self.accesses.push((r.into(), a));
        self
    }

    /// Read.
    pub fn reads(self, r: impl Into<GpuResource>) -> Self {
        self.access(r, Access::Read)
    }

    /// Write.
    pub fn writes(self, r: impl Into<GpuResource>) -> Self {
        self.access(r, Access::Write)
    }

    /// Read and write.
    pub fn read_writes(self, r: impl Into<GpuResource>) -> Self {
        self.access(r, Access::ReadWrite)
    }

    /// Runs after the nodes labeled `l`.
    pub fn after(mut self, l: impl Into<String>) -> Self {
        self.after.push(l.into());
        self
    }

    /// Runs before the nodes labeled `l`.
    pub fn before(mut self, l: impl Into<String>) -> Self {
        self.before.push(l.into());
        self
    }

    fn matches(&self, label: &str) -> bool {
        self.name == label || self.labels.iter().any(|l| l == label)
    }
}

/// Why an edge exists.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// Read after write (the target reads what the source wrote).
    ReadAfterWrite(GpuResource),
    /// Write after read (the source reads the old value before the target overwrites it).
    WriteAfterRead(GpuResource),
    /// Two writes, in submission order.
    WriteAfterWrite(GpuResource),
    /// Explicit constraint ([`GpuOrder`](crate::GpuOrder)) by the given label.
    Order(String),
}

impl EdgeKind {
    fn describe(&self) -> String {
        match self {
            EdgeKind::ReadAfterWrite(r) => format!("RAW {}", r.short_name()),
            EdgeKind::WriteAfterRead(r) => format!("WAR {}", r.short_name()),
            EdgeKind::WriteAfterWrite(r) => format!("WAW {}", r.short_name()),
            EdgeKind::Order(l) => format!("GpuOrder \"{l}\""),
        }
    }
}

/// An edge `from → to` (indices into [`PrismGraph::nodes`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GraphEdge {
    /// Source (runs first).
    pub from: usize,
    /// Target (runs after).
    pub to: usize,
    /// Reason.
    pub kind: EdgeKind,
}

/// Computed plan for a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodePlan {
    /// Stage (explicit or inferred).
    pub stage: GpuStage,
    /// Position in the global execution order (unique).
    pub rank: u32,
    /// Batch (compute pass) within the stage; nodes with the same `batch` share a pass.
    pub batch: u32,
    /// The stage was inferred.
    pub inferred: bool,
}

/// What to do with ambiguous writes (two writes to the same resource whose order is decided only
/// by spawn order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AmbiguityPolicy {
    /// Not reported.
    Ignore,
    /// Warning diagnostic (default).
    #[default]
    Warn,
    /// Error diagnostic (spawn order is still used).
    Deny,
}

/// Graph construction settings (main world resource).
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct GraphSettings {
    /// Policy for ambiguous writes.
    pub ambiguity: AmbiguityPolicy,
    /// Groups consecutive, independent dispatches into a single compute pass (default `true`).
    pub batching: bool,
}

impl Default for GraphSettings {
    fn default() -> Self {
        Self {
            ambiguity: AmbiguityPolicy::Warn,
            batching: true,
        }
    }
}

/// A frame's GPU graph: nodes, edges, plan (stage, position, batch) and diagnostics.
///
/// In the app, it is a main world resource rebuilt every frame by `prism_compute`
/// (for the inspector and for debugging: [`PrismGraph::to_dot`]).
#[derive(Resource, Clone, Debug, Default)]
pub struct PrismGraph {
    nodes: Vec<GpuNode>,
    edges: Vec<GraphEdge>,
    plans: Vec<NodePlan>,
    order: [Vec<usize>; 6],
    diagnostics: Vec<GraphDiagnostic>,
}

const NB: usize = 7;

/// DAG with 7 extra barrier nodes: `B_s → node → B_{s+1}` for a node in stage `s`.
struct Dag {
    n: usize,
    adj: Vec<Vec<usize>>,
    radj: Vec<Vec<usize>>,
}

impl Dag {
    fn new(n: usize) -> Self {
        let mut d = Self {
            n,
            adj: vec![Vec::new(); n + NB],
            radj: vec![Vec::new(); n + NB],
        };
        for i in 0..NB - 1 {
            d.push(n + i, n + i + 1);
        }
        d
    }

    fn barrier(&self, s: usize) -> usize {
        self.n + s
    }

    fn push(&mut self, u: usize, v: usize) {
        if !self.adj[u].contains(&v) {
            self.adj[u].push(v);
            self.radj[v].push(u);
        }
    }

    fn has_edge(&self, u: usize, v: usize) -> bool {
        self.adj[u].contains(&v)
    }

    /// Path `from ⇝ to` (inclusive), if any; `skip` ignores one edge.
    fn path(&self, from: usize, to: usize, skip: Option<(usize, usize)>) -> Option<Vec<usize>> {
        let mut parent: Vec<Option<usize>> = vec![None; self.adj.len()];
        let mut seen = vec![false; self.adj.len()];
        let mut q = VecDeque::new();
        seen[from] = true;
        q.push_back(from);
        while let Some(u) = q.pop_front() {
            if u == to {
                let mut p = vec![to];
                let mut c = to;
                while let Some(pr) = parent[c] {
                    p.push(pr);
                    c = pr;
                }
                p.reverse();
                return Some(p);
            }
            for &v in &self.adj[u] {
                if skip == Some((u, v)) || seen[v] {
                    continue;
                }
                seen[v] = true;
                parent[v] = Some(u);
                q.push_back(v);
            }
        }
        None
    }

    /// Adds `u → v` if it does not close a cycle; otherwise returns the path `v ⇝ u`.
    fn try_add(&mut self, u: usize, v: usize) -> Result<bool, Vec<usize>> {
        if u == v {
            return Err(vec![u]);
        }
        if self.has_edge(u, v) {
            return Ok(false);
        }
        if let Some(p) = self.path(v, u, None) {
            return Err(p);
        }
        self.push(u, v);
        Ok(true)
    }

    fn reach(&self, from: usize, forward: bool) -> Vec<bool> {
        let g = if forward { &self.adj } else { &self.radj };
        let mut seen = vec![false; g.len()];
        let mut stack = vec![from];
        seen[from] = true;
        while let Some(u) = stack.pop() {
            for &v in &g[u] {
                if !seen[v] {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        seen
    }

    /// Topological order (Kahn) of all nodes, including barriers.
    fn topo_all(&self) -> Vec<usize> {
        let total = self.adj.len();
        let mut indeg: Vec<usize> = self.radj.iter().map(Vec::len).collect();
        let mut heap: BinaryHeap<Reverse<usize>> =
            (0..total).filter(|&i| indeg[i] == 0).map(Reverse).collect();
        let mut out = Vec::with_capacity(total);
        while let Some(Reverse(u)) = heap.pop() {
            out.push(u);
            for &v in &self.adj[u] {
                indeg[v] -= 1;
                if indeg[v] == 0 {
                    heap.push(Reverse(v));
                }
            }
        }
        out
    }
}

impl PrismGraph {
    /// Builds a frame's graph.
    ///
    /// 1. **Hard constraints:** explicit stages (`B_s → node → B_{s+1}`, with barriers between
    ///    stages) and [`GpuOrder`](crate::GpuOrder). A cycle here is a [`GPU_CYCLE`] error with
    ///    the full path (the constraint that closes the cycle is ignored).
    /// 2. **Data edges**, per resource, in submission order `(JobOrder, spawn)`: writers in
    ///    sequence (WAW); each reader after the last preceding writer (RAW) and before the next
    ///    one (WAR). A reader that comes before **all** writers reads this frame's result (RAW
    ///    from each writer), unless that closes a cycle (e.g. ping-pong), in which case it reads
    ///    the previous value (WAR). Data edges that contradict hard constraints are dropped
    ///    (previous-frame read).
    /// 3. **Stage inference** (nodes without a stage, from consumers to producers): the latest
    ///    possible stage before the first consumer, respecting the scope (`Global` →
    ///    `FrameStart`/`FrameEnd`; `PerView` → the per-camera stages) and `min_stage`; with no
    ///    consumer, the earliest possible (`FrameStart` for `Global`).
    /// 4. **Ambiguous writes**: two writers with the same explicit order, at least one
    ///    write-only (`Access::Write`), with no other path between them → [`GPU_AMBIGUITY`].
    /// 5. **Order**: topological, with ties broken by stage, `JobOrder` and spawn.
    /// 6. **Batches**: consecutive dispatches with no edge between them share a compute pass.
    pub fn build(nodes: Vec<GpuNode>, settings: &GraphSettings) -> Self {
        let n = nodes.len();
        let mut dag = Dag::new(n);
        let mut edges: Vec<GraphEdge> = Vec::new();
        let mut diags: Vec<GraphDiagnostic> = Vec::new();
        let name = |nodes: &[GpuNode], i: usize| -> String {
            if i < n {
                nodes[i].name.clone()
            } else {
                barrier_name(i - n)
            }
        };

        // 1a. Explicit and minimum stages.
        for (i, node) in nodes.iter().enumerate() {
            if let Some(s) = node.stage {
                let s = s.index();
                let _ = dag.try_add(dag.barrier(s), i);
                let _ = dag.try_add(i, dag.barrier(s + 1));
                if node.scope == Scope::PerView && !GpuStage::ALL[s].is_per_view() {
                    let mut d = GraphDiagnostic::new(
                        GraphSeverity::Error,
                        GPU_STAGE,
                        format!(
                            "`{}` needs the view (per-camera scope), but is in the global stage \
                             `{}`",
                            node.name,
                            GpuStage::ALL[s].name()
                        ),
                    );
                    d.help.push(
                        "use a per-camera stage (BeforePrepass, AfterPrepass, AfterMainPass or \
                         PostProcess)"
                            .into(),
                    );
                    diags.push(d);
                }
            } else if let Some(m) = node.min_stage {
                let _ = dag.try_add(dag.barrier(m.index()), i);
            }
        }

        // 1b. GpuOrder.
        let mut by_label: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            by_label.entry(node.name.as_str()).or_default().push(i);
            for l in &node.labels {
                let v = by_label.entry(l.as_str()).or_default();
                if !v.contains(&i) {
                    v.push(i);
                }
            }
        }
        for (i, node) in nodes.iter().enumerate() {
            let cons = node
                .after
                .iter()
                .map(|l| (l, true))
                .chain(node.before.iter().map(|l| (l, false)));
            for (label, after) in cons {
                let Some(targets) = by_label.get(label.as_str()) else {
                    let mut d = GraphDiagnostic::new(
                        GraphSeverity::Warning,
                        GPU_UNKNOWN_LABEL,
                        format!(
                            "`{}` asks to run {} \"{label}\", but no node has that label in this \
                             frame",
                            node.name,
                            if after { "after" } else { "before" }
                        ),
                    );
                    if let Some(s) = closest(label, by_label.keys().copied()) {
                        d.help.push(format!("did you mean \"{s}\"?"));
                    }
                    diags.push(d);
                    continue;
                };
                for &m in targets {
                    if m == i {
                        continue;
                    }
                    let (u, v) = if after { (m, i) } else { (i, m) };
                    let kind = EdgeKind::Order(label.clone());
                    match dag.try_add(u, v) {
                        Ok(_) => edges.push(GraphEdge {
                            from: u,
                            to: v,
                            kind,
                        }),
                        Err(path) => {
                            // `path` = v ⇝ u; the cycle is u → v ⇝ u.
                            let mut cycle = vec![u];
                            cycle.extend(path);
                            let mut d = GraphDiagnostic::new(
                                GraphSeverity::Error,
                                GPU_CYCLE,
                                format!(
                                    "cycle in GPU dependencies: `{}` → `{}` ({}) contradicts the \
                                     existing order",
                                    nodes[u].name,
                                    nodes[v].name,
                                    kind.describe()
                                ),
                            );
                            d.path = cycle.iter().map(|&k| name(&nodes, k)).collect();
                            for w in cycle.windows(2) {
                                d.notes.push(format!(
                                    "`{}` → `{}`: {}",
                                    name(&nodes, w[0]),
                                    name(&nodes, w[1]),
                                    edge_reason(&edges, n, w[0], w[1], &kind)
                                ));
                            }
                            d.help.push(
                                "remove one of the `GpuOrder` constraints or adjust the \
                                 `GpuStage`; the constraint that closes the cycle was ignored"
                                    .into(),
                            );
                            diags.push(d);
                        }
                    }
                }
            }
        }

        // 2. Data edges.
        let mut resources: Vec<GpuResource> = Vec::new();
        let mut accessors: HashMap<GpuResource, Vec<(usize, Access)>> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            for &(r, a) in &node.accesses {
                let list = accessors.entry(r).or_insert_with(|| {
                    resources.push(r);
                    Vec::new()
                });
                match list.iter_mut().find(|(k, _)| *k == i) {
                    Some((_, acc)) => *acc = acc.union(a),
                    None => list.push((i, a)),
                }
            }
        }
        let key = |i: usize| (nodes[i].order, nodes[i].seq, i);
        let mut waw: Vec<(usize, usize, GpuResource)> = Vec::new();
        let mut backward: Vec<(GpuResource, usize)> = Vec::new();
        let add = |dag: &mut Dag, edges: &mut Vec<GraphEdge>, u, v, kind| match dag.try_add(u, v) {
            Ok(true) => {
                edges.push(GraphEdge {
                    from: u,
                    to: v,
                    kind,
                });
                true
            }
            Ok(false) => {
                if !edges
                    .iter()
                    .any(|e| e.from == u && e.to == v && e.kind == kind)
                {
                    edges.push(GraphEdge {
                        from: u,
                        to: v,
                        kind,
                    });
                }
                true
            }
            Err(_) => false,
        };
        for &r in &resources {
            let list = &accessors[&r];
            let mut writers: Vec<usize> = list
                .iter()
                .filter(|(_, a)| a.writes())
                .map(|(i, _)| *i)
                .collect();
            writers.sort_by_key(|&i| key(i));
            for w in writers.windows(2) {
                // Only an edge created here can be a tie (an existing hard constraint orders the
                // two explicitly).
                let fresh = !dag.has_edge(w[0], w[1]);
                if add(
                    &mut dag,
                    &mut edges,
                    w[0],
                    w[1],
                    EdgeKind::WriteAfterWrite(r),
                ) && fresh
                {
                    waw.push((w[0], w[1], r));
                }
            }
            for &(rd, a) in list {
                if a.writes() {
                    continue;
                }
                let prev = writers.iter().rev().find(|&&w| key(w) < key(rd));
                let next = writers.iter().find(|&&w| key(w) > key(rd));
                match prev {
                    Some(&p) => {
                        if add(&mut dag, &mut edges, p, rd, EdgeKind::ReadAfterWrite(r)) {
                            if let Some(&nx) = next {
                                add(&mut dag, &mut edges, rd, nx, EdgeKind::WriteAfterRead(r));
                            }
                        } else {
                            // The preceding writer (in spawn order) cannot come before the
                            // reader (stage or explicit order): treat it as a reader before all
                            // writers (e.g. a `BeforePrepass` consumer and a `FrameEnd` writer
                            // created after another one without a stage).
                            backward.push((r, rd));
                        }
                    }
                    None if !writers.is_empty() => backward.push((r, rd)),
                    None => {}
                }
            }
        }
        // Readers before all writers: read this frame's result if possible.
        for (r, rd) in backward {
            let mut writers: Vec<usize> = accessors[&r]
                .iter()
                .filter(|(_, a)| a.writes())
                .map(|(i, _)| *i)
                .collect();
            writers.sort_by_key(|&i| key(i));
            for w in writers {
                if !add(&mut dag, &mut edges, w, rd, EdgeKind::ReadAfterWrite(r)) {
                    add(&mut dag, &mut edges, rd, w, EdgeKind::WriteAfterRead(r));
                }
            }
        }

        // 3. Stage inference, from consumers to producers.
        let mut stages: Vec<Option<(GpuStage, bool)>> = nodes
            .iter()
            .map(|nd| nd.stage.map(|s| (s, false)))
            .collect();
        let topo = dag.topo_all();
        for &i in topo.iter().rev() {
            if i >= n || stages[i].is_some() {
                continue;
            }
            let fwd = dag.reach(i, true);
            let bwd = dag.reach(i, false);
            let lb = (0..NB - 1)
                .rev()
                .find(|&s| bwd[dag.barrier(s)])
                .unwrap_or(0);
            let ub = (1..NB).find(|&s| fwd[dag.barrier(s)]).map(|s| s - 1);
            let candidates: &[usize] = match nodes[i].scope {
                Scope::Global => &[0, 5],
                Scope::PerView => &[1, 2, 3, 4],
            };
            let hi = ub.unwrap_or(5);
            let fits = candidates.iter().copied().filter(|&s| s >= lb && s <= hi);
            let pick = if ub.is_some() { fits.max() } else { fits.min() };
            let s = match pick {
                Some(s) => s,
                None => {
                    let s = if hi >= lb { hi } else { lb };
                    let mut d = GraphDiagnostic::new(
                        GraphSeverity::Warning,
                        GPU_STAGE,
                        format!(
                            "no {} stage for `{}` between {} and {}; using {}",
                            match nodes[i].scope {
                                Scope::Global => "global (FrameStart/FrameEnd)",
                                Scope::PerView => "per-camera",
                            },
                            nodes[i].name,
                            GpuStage::ALL[lb].name(),
                            GpuStage::ALL[hi.min(5)].name(),
                            GpuStage::ALL[s.min(5)].name()
                        ),
                    );
                    d.help
                        .push("give the node or its neighbors an explicit `GpuStage`".into());
                    diags.push(d);
                    s.min(5)
                }
            };
            let _ = dag.try_add(dag.barrier(s), i);
            let _ = dag.try_add(i, dag.barrier(s + 1));
            stages[i] = Some((GpuStage::ALL[s], true));
        }

        // 4. Ambiguous writes.
        if settings.ambiguity != AmbiguityPolicy::Ignore {
            let mut seen_pairs = HashSet::new();
            for &(u, v, r) in &waw {
                if nodes[u].order != nodes[v].order || !seen_pairs.insert((u, v)) {
                    continue;
                }
                let acc = |i: usize| {
                    accessors[&r]
                        .iter()
                        .find(|(k, _)| *k == i)
                        .map_or(Access::Read, |(_, a)| *a)
                };
                if acc(u).reads() && acc(v).reads() {
                    continue;
                }
                if dag.path(u, v, Some((u, v))).is_some() {
                    continue;
                }
                let sev = if settings.ambiguity == AmbiguityPolicy::Deny {
                    GraphSeverity::Error
                } else {
                    GraphSeverity::Warning
                };
                let mut d = GraphDiagnostic::new(
                    sev,
                    GPU_AMBIGUITY,
                    format!(
                        "ambiguous writes to `{}`: `{}` and `{}` write the resource and only spawn \
                         order decides which comes first",
                        r.short_name(),
                        nodes[u].name,
                        nodes[v].name
                    ),
                );
                d.path = vec![nodes[u].name.clone(), nodes[v].name.clone()];
                d.help.push(format!(
                    "make the order explicit: `GpuOrder::after(\"{}\")` on `{}`, `JobOrder` or \
                     `GpuStage`",
                    nodes[u].name, nodes[v].name
                ));
                diags.push(d);
            }
        }

        // 5. Topological order among the real nodes.
        let stage_of = |i: usize| stages[i].map_or(GpuStage::FrameStart, |(s, _)| s);
        let mut indeg = vec![0usize; n];
        for u in 0..n {
            for &v in &dag.adj[u] {
                if v < n {
                    indeg[v] += 1;
                }
            }
        }
        let prio = |i: usize| Reverse((stage_of(i), nodes[i].order, nodes[i].seq, i));
        let mut heap: BinaryHeap<_> = (0..n).filter(|&i| indeg[i] == 0).map(prio).collect();
        let mut emitted = Vec::with_capacity(n);
        while let Some(Reverse((_, _, _, u))) = heap.pop() {
            emitted.push(u);
            for &v in &dag.adj[u] {
                if v < n {
                    indeg[v] -= 1;
                    if indeg[v] == 0 {
                        heap.push(prio(v));
                    }
                }
            }
        }
        debug_assert_eq!(emitted.len(), n, "the DAG should be acyclic");
        let mut rank = vec![0u32; n];
        for (r, &i) in emitted.iter().enumerate() {
            rank[i] = r as u32;
        }

        // 6. Per-stage order and batches.
        let mut order: [Vec<usize>; 6] = Default::default();
        for &i in &emitted {
            if nodes[i].kind.executes() {
                order[stage_of(i).index()].push(i);
            }
        }
        let mut batch = vec![0u32; n];
        let mut next_batch = 0u32;
        for list in &order {
            let mut current: Vec<usize> = Vec::new();
            for &i in list {
                let joins = settings.batching
                    && !current.is_empty()
                    && nodes[i].kind.batchable()
                    && nodes[current[0]].kind.batchable()
                    && !current.iter().any(|&c| dag.has_edge(c, i));
                if !joins {
                    next_batch += 1;
                    current.clear();
                }
                current.push(i);
                batch[i] = next_batch - 1;
            }
        }

        let plans = (0..n)
            .map(|i| NodePlan {
                stage: stage_of(i),
                rank: rank[i],
                batch: batch[i],
                inferred: stages[i].is_some_and(|(_, inf)| inf),
            })
            .collect();
        edges.sort_by_key(|e| (rank[e.from], rank[e.to]));
        Self {
            nodes,
            edges,
            plans,
            order,
            diagnostics: diags,
        }
    }

    /// The nodes, in input order.
    pub fn nodes(&self) -> &[GpuNode] {
        &self.nodes
    }

    /// The edges (sorted by execution position).
    pub fn edges(&self) -> &[GraphEdge] {
        &self.edges
    }

    /// Plan of node `i`.
    pub fn plan(&self, i: usize) -> NodePlan {
        self.plans[i]
    }

    /// Plans of all nodes (same order as [`Self::nodes`]).
    pub fn plans(&self) -> &[NodePlan] {
        &self.plans
    }

    /// Nodes executed in the stage, in execution order.
    pub fn stage_order(&self, stage: GpuStage) -> &[usize] {
        &self.order[stage.index()]
    }

    /// Batches (compute passes) of the stage, in execution order.
    pub fn batches(&self, stage: GpuStage) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        let mut last = None;
        for &i in self.stage_order(stage) {
            let b = self.plans[i].batch;
            if last != Some(b) {
                out.push(Vec::new());
                last = Some(b);
            }
            out.last_mut().expect("batch").push(i);
        }
        out
    }

    /// Diagnostics (cycles, ambiguities, unknown labels, stages).
    pub fn diagnostics(&self) -> &[GraphDiagnostic] {
        &self.diagnostics
    }

    /// `true` if there is an error diagnostic.
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(GraphDiagnostic::is_error)
    }

    /// Index of the first node with the name or label `label`.
    pub fn find(&self, label: &str) -> Option<usize> {
        self.nodes.iter().position(|nd| nd.matches(label))
    }

    /// Whether there is a path from `from` to `to` (only edges between nodes; the stage does not
    /// count).
    pub fn depends_on(&self, to: usize, from: usize) -> bool {
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = vec![from];
        while let Some(u) = stack.pop() {
            if u == to {
                return true;
            }
            for e in self.edges.iter().filter(|e| e.from == u) {
                if !seen[e.to] {
                    seen[e.to] = true;
                    stack.push(e.to);
                }
            }
        }
        false
    }

    /// Graphviz DOT dump: one cluster per stage (nodes in execution order, with position and
    /// batch), edges with their reason (`RAW buf3`, `GpuOrder "x"`). Consumers are dashed.
    ///
    /// ```
    /// # use prism_graph::*;
    /// let g = PrismGraph::build(vec![GpuNode::new("a", NodeKind::Dispatch)], &GraphSettings::default());
    /// assert!(g.to_dot().starts_with("digraph prism"));
    /// ```
    pub fn to_dot(&self) -> String {
        let mut s = String::from("digraph prism {\n  rankdir=LR;\n  node [shape=box];\n");
        for st in GpuStage::ALL {
            let members: Vec<usize> = (0..self.nodes.len())
                .filter(|&i| self.plans[i].stage == st)
                .collect();
            if members.is_empty() {
                continue;
            }
            let _ = writeln!(
                s,
                "  subgraph cluster_{} {{\n    label=\"{}{}\";",
                st.index(),
                st.name(),
                if st.is_per_view() {
                    " (per camera)"
                } else {
                    ""
                }
            );
            let mut members = members;
            members.sort_by_key(|&i| self.plans[i].rank);
            for i in members {
                let nd = &self.nodes[i];
                let p = self.plans[i];
                let style = match nd.kind {
                    NodeKind::Consumer => ", style=dashed",
                    NodeKind::RenderSystem => ", style=rounded",
                    _ => "",
                };
                let _ = writeln!(
                    s,
                    "    n{i} [label=\"{}\\n#{} batch {}{}\"{style}];",
                    escape(&nd.name),
                    p.rank,
                    p.batch,
                    if p.inferred { " (inferred)" } else { "" }
                );
            }
            s.push_str("  }\n");
        }
        for e in &self.edges {
            let _ = writeln!(
                s,
                "  n{} -> n{} [label=\"{}\"];",
                e.from,
                e.to,
                escape(&e.kind.describe())
            );
        }
        s.push_str("}\n");
        s
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn barrier_name(i: usize) -> String {
    match GpuStage::from_index(i) {
        Some(s) => format!("‹start of {}›", s.name()),
        None => "‹end of frame›".into(),
    }
}

fn edge_reason(edges: &[GraphEdge], n: usize, u: usize, v: usize, closing: &EdgeKind) -> String {
    if u >= n && v >= n {
        return "stage order".into();
    }
    if u >= n || v >= n {
        return "node stage".into();
    }
    let reasons: Vec<String> = edges
        .iter()
        .filter(|e| e.from == u && e.to == v)
        .map(|e| e.kind.describe())
        .collect();
    if reasons.is_empty() {
        closing.describe()
    } else {
        reasons.join(", ")
    }
}

fn closest<'a>(target: &str, options: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    options
        .map(|o| (edit_distance(target, o), o))
        .filter(|(d, o)| *d <= (o.len().max(target.len()) / 3).max(1))
        .min()
        .map(|(_, o)| o)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != *cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}
