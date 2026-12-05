//! The shader graph editor's model (session G5, proposal §4.1 "UI-less model"): [`GraphEditor`]
//! holds the graphs being edited, [`NodesPanelCommand`] is the single way to change them, and
//! every command that changes the graph's meaning recompiles it, so the type of each wire, the
//! diagnostics and the generated shader are always those of the graph on screen. The UI and the
//! tests use the same path; nothing here needs a window.
//!
//! - **History.** `History<Graph>`: whole-graph snapshots, 100 steps, a gesture is one step (a
//!   drag sends `Move`s with `is_final: false` and one with `true`). Moving a node does not
//!   recompile anything; the snapshot is a clone of the graph (measured in `tests/graph_editor.rs`).
//! - **Compile.** The edited graph is written canonically and read back (what a save and a reload
//!   would do, so every node knows its line), then compiled with the library and the store. The
//!   result waits in [`Session::take_pending`] for the `ApplyGraph` system, which replaces the
//!   `Shader` asset of the graph and records the source map.
//! - **Rules.** A wire never closes a loop, never goes to a port that does not exist, and is
//!   refused when it makes its input fail the type check (the message is the diagnostic).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::prelude::Message;
use prism_nodes::edit::{
    self, Accepts, InPort, OutPort, PaletteItem, Types, input_ports, output_ports, wire_from,
    would_cycle,
};
use prism_nodes::{
    CompileOptions, Compiled, Dependency, Graph, GraphDiagnostic, GraphStore, Group, Lit,
    NodeLibrary, Op, Port, Ty, Wire, code, compile, parse, type_check, write,
};

use crate::history::History;

/// An output port of a node: where a wire starts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Source {
    /// The node.
    pub node: String,
    /// The output (`out` for a node with one value).
    pub port: String,
}

/// An input port of a node: where a wire ends.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Target {
    /// The node.
    pub node: String,
    /// The input.
    pub port: String,
}

impl Source {
    /// The output `port` of `node`.
    pub fn new(node: &str, port: &str) -> Self {
        Self {
            node: node.into(),
            port: port.into(),
        }
    }
}

impl Target {
    /// The input `port` of `node`.
    pub fn new(node: &str, port: &str) -> Self {
        Self {
            node: node.into(),
            port: port.into(),
        }
    }
}

/// A request to the graph editor (see [`graph`](crate::graph)). Applied in `Update`.
#[derive(Message, Clone, Debug)]
pub enum NodesPanelCommand {
    /// Reads a `.pgraph` from the asset source and opens it (it arrives a frame or two later).
    Open {
        /// Asset path (`materials/moss_stone.pgraph`).
        path: String,
    },
    /// Opens a graph that is already in memory (a new graph, a test). Opening a path that is open
    /// replaces it.
    OpenGraph {
        /// The asset path the graph belongs to (the `Shader` it is applied to).
        path: String,
        /// The graph.
        graph: Box<Graph>,
    },
    /// Makes an open graph the one the canvas shows.
    Show {
        /// Asset path.
        path: String,
    },
    /// Closes a graph (its edits are dropped).
    Close {
        /// Asset path.
        path: String,
    },
    /// Adds the palette entry `key` at `at`; with `from` the new node's first fitting input is
    /// connected to that output (a wire dropped on empty canvas). The new node is selected.
    AddNode {
        /// The entry's key (`op:Mul`, `call:bevy_prism::noise::fbm3`, `const:Color`).
        key: String,
        /// Canvas position.
        at: (f32, f32),
        /// The output the node is connected from.
        from: Option<Source>,
    },
    /// Adds a node of any op (a constant with a value, a node the palette does not list).
    AddOp {
        /// The op.
        op: Op,
        /// A label.
        label: Option<String>,
        /// Canvas position.
        at: (f32, f32),
    },
    /// Connects an output to an input (replacing what the input had).
    Connect {
        /// Where the wire starts.
        from: Source,
        /// Where it ends.
        to: Target,
    },
    /// Removes the wire of an input.
    Disconnect {
        /// The input.
        to: Target,
    },
    /// Moves the end of a wire: from the input `old` to `new`, or deletes it (`new: None`).
    Reconnect {
        /// Where the wire starts.
        from: Source,
        /// Where it ended.
        old: Target,
        /// Where it ends now.
        new: Option<Target>,
    },
    /// Sets a constant: the value of a `Const` node (`port: None`) or the inline constant of an
    /// input (replacing its wire).
    SetConst {
        /// The node.
        node: String,
        /// The input, or `None` for the value of the `Const` node itself.
        port: Option<String>,
        /// The value.
        value: Lit,
        /// `false` while a slider is being dragged: the whole drag is one undo step.
        is_final: bool,
    },
    /// Moves nodes to canvas positions.
    Move {
        /// `(node, new position)`.
        nodes: Vec<(String, (f32, f32))>,
        /// `false` while the drag goes on: the whole drag is one undo step.
        is_final: bool,
    },
    /// Deletes nodes (with the wires that read them) and wires.
    Delete {
        /// The nodes.
        nodes: Vec<String>,
        /// The wires.
        wires: Vec<Target>,
    },
    /// Puts nodes in a titled group.
    Group {
        /// The nodes.
        nodes: Vec<String>,
        /// The title.
        title: String,
    },
    /// Undo one step.
    Undo,
    /// Redo one step.
    Redo,
    /// Selects nodes; with `extend` they are toggled in the selection instead of replacing it.
    Select {
        /// The nodes.
        nodes: Vec<String>,
        /// Add to (or remove from) the selection.
        extend: bool,
    },
    /// Selects wires (by the input they end at).
    SelectWires {
        /// The wires.
        wires: Vec<Target>,
        /// Add to (or remove from) the selection.
        extend: bool,
    },
    /// Selects every node.
    SelectAll,
    /// Clears the selection.
    ClearSelection,
}

/// What a command did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Done.
    Done,
    /// Done: the id of the node that was added.
    Added(String),
    /// Nothing happened, and why (a wire that would loop, a port that does not exist).
    Rejected(String),
    /// There is no open graph for the command.
    NoGraph,
}

/// What is selected.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Nodes, by id.
    pub nodes: BTreeSet<String>,
    /// Wires, by the input they end at.
    pub wires: BTreeSet<Target>,
}

impl Selection {
    /// Nothing selected.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.wires.is_empty()
    }
}

/// The compile the editor made of an edit, waiting for `ApplyGraph`.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The canonical text of the graph.
    pub text: String,
    /// That text read back (every node knows its line).
    pub graph: Graph,
    /// What the compiler made of it.
    pub compiled: Compiled,
}

/// What a command needs to know besides the graph: the node library and the files that graphs
/// may name (subgraphs, shared light graphs), by asset path.
#[derive(Clone, Default)]
pub struct EditEnv {
    /// The node library.
    pub library: Arc<NodeLibrary>,
    /// The graphs the open graph names (subgraphs, a shared light graph), by asset path: the open
    /// session's edits when there is one, the file otherwise.
    pub files: BTreeMap<String, Arc<Graph>>,
    /// Every subgraph under the asset roots (what the palette offers, prism-c9z.46).
    pub subgraphs: BTreeMap<String, Arc<Graph>>,
}

/// One graph being edited.
pub struct Session {
    /// The asset path (the `Shader` the edits are applied to).
    pub path: String,
    /// The graph as edited.
    pub graph: Graph,
    saved: Graph,
    history: History<Graph>,
    /// What is selected.
    pub selection: Selection,
    /// The type of every output of every node (empty for a node with an error).
    pub types: Types,
    /// What the last compile reported.
    pub diagnostics: Vec<GraphDiagnostic>,
    /// The canonical text of the last compile.
    pub text: String,
    /// The `Compiled::key` of the last compile that had no error.
    pub key: Option<u64>,
    /// The last compile had no error.
    pub ok: bool,
    /// Grows with every change of the graph (its meaning or its layout): the UI redraws on it.
    pub revision: u64,
    /// Grows with every compile.
    pub compiles: u64,
    /// How long the last compile took (ms): write, read back, compile and type.
    pub compile_ms: f32,
    /// The key last applied to the shader.
    pub applied: Option<u64>,
    /// How many times a shader was replaced.
    pub applies: u64,
    pending: Option<Pending>,
}

impl Session {
    fn new(path: &str, graph: Graph) -> Self {
        Self {
            path: path.to_string(),
            saved: graph.clone(),
            graph,
            history: History::default(),
            selection: Selection::default(),
            types: Types::new(),
            diagnostics: Vec::new(),
            text: String::new(),
            key: None,
            ok: false,
            revision: 0,
            compiles: 0,
            compile_ms: 0.0,
            applied: None,
            applies: 0,
            pending: None,
        }
    }

    /// The graph differs from the file it was read from.
    pub fn dirty(&self) -> bool {
        self.graph != self.saved
    }

    /// Declares the graph saved (G6's Save calls it after the write).
    pub fn mark_saved(&mut self) {
        self.saved = self.graph.clone();
    }

    /// Undo and redo steps available.
    pub fn depth(&self) -> (usize, usize) {
        self.history.depth()
    }

    /// A compile is waiting for the `ApplyGraph` system.
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// The compile waiting for the `ApplyGraph` system.
    pub fn take_pending(&mut self) -> Option<Pending> {
        self.pending.take()
    }

    /// Records that `applied` was applied to the shader.
    pub fn mark_applied(&mut self, key: u64) {
        self.applied = Some(key);
        self.applies += 1;
    }

    /// The graphs this one names (subgraphs, a shared light graph): ask once and pass it to
    /// [`inputs_in`](Self::inputs_in) and [`outputs_in`](Self::outputs_in) for many nodes.
    pub fn store(&self, env: &EditEnv) -> GraphStore {
        store_for(&self.graph, env, Some(&self.path))
    }

    /// The input ports of `node`.
    pub fn inputs(&self, node: &str, env: &EditEnv) -> Vec<InPort> {
        self.inputs_in(node, env, &self.store(env))
    }

    /// The input ports of `node`, with the store already built.
    pub fn inputs_in(&self, node: &str, env: &EditEnv, store: &GraphStore) -> Vec<InPort> {
        match self.graph.node(node) {
            Some(n) => input_ports(&self.graph, n, &env.library, store),
            None => Vec::new(),
        }
    }

    /// The output ports of `node`.
    pub fn outputs(&self, node: &str, env: &EditEnv) -> Vec<OutPort> {
        self.outputs_in(node, env, &self.store(env))
    }

    /// The output ports of `node`, with the store already built.
    pub fn outputs_in(&self, node: &str, env: &EditEnv, store: &GraphStore) -> Vec<OutPort> {
        match self.graph.node(node) {
            Some(n) => output_ports(&self.graph, n, &env.library, store, &self.types),
            None => Vec::new(),
        }
    }

    /// The nodes of the palette for this graph: the library, every subgraph of the asset roots,
    /// the graph's own properties.
    pub fn palette(&self, env: &EditEnv) -> Vec<PaletteItem> {
        let mut store = self.store(env);
        for (p, g) in &env.subgraphs {
            if *p != self.path && store.get(p).is_none() {
                store.insert(p, (**g).clone());
            }
        }
        edit::palette_items(&self.graph, &env.library, &store)
    }

    /// Edits the graph in place as one step of the history (`is_final`: a gesture ends). `f`
    /// returns `true` if it changed anything. Only the first change of a gesture clones the graph.
    fn edit(&mut self, is_final: bool, f: impl FnOnce(&mut Graph) -> bool) -> bool {
        if self.history.in_gesture() {
            let changed = f(&mut self.graph);
            let g = &self.graph;
            self.history.record(g, g, is_final);
            if changed {
                self.revision += 1;
            }
            return changed;
        }
        let old = self.graph.clone();
        let changed = f(&mut self.graph);
        if changed {
            self.history.record(&old, &self.graph, is_final);
            self.revision += 1;
        }
        changed
    }

    /// Writes, reads back and compiles the graph; remembers the types and diagnostics and queues
    /// the result for `ApplyGraph`.
    fn recompile(&mut self, env: &EditEnv) {
        let start = std::time::Instant::now();
        let text = write(&self.graph);
        let store = store_for(&self.graph, env, Some(&self.path));
        match parse(&text) {
            Ok(read) => {
                let compiled = compile(
                    &read,
                    &env.library,
                    &CompileOptions {
                        path: self.path.clone(),
                        store: store.clone(),
                        ..Default::default()
                    },
                );
                let (types, type_diags) = type_check(&read, &env.library, &store);
                self.types = types;
                self.diagnostics = compiled.diagnostics.clone();
                // Type errors on nodes no output reads (a compile skips them): the node is red as
                // soon as the wire is made.
                for mut d in type_diags {
                    if d.code == code::TYPE
                        && d.is_error()
                        && !self
                            .diagnostics
                            .iter()
                            .any(|x| x.node == d.node && x.port == d.port && x.code == d.code)
                    {
                        d.attach_source(&self.path, &text);
                        self.diagnostics.push(d);
                    }
                }
                self.ok = compiled.ok();
                if self.ok {
                    self.key = Some(compiled.key);
                }
                self.pending = Some(Pending {
                    text: text.clone(),
                    graph: read,
                    compiled,
                });
            }
            Err(e) => {
                self.types = Types::new();
                self.diagnostics = vec![e.diagnostic(&self.path, &text)];
                self.ok = false;
                self.pending = None;
            }
        }
        self.text = text;
        self.compiles += 1;
        self.compile_ms = start.elapsed().as_secs_f32() * 1000.0;
    }

    fn prune_selection(&mut self) {
        let g = &self.graph;
        self.selection.nodes.retain(|n| g.node(n).is_some());
        self.selection.wires.retain(|t| {
            g.node(&t.node)
                .and_then(|n| n.inputs.get(&t.port))
                .is_some_and(|p| matches!(p.wire, Wire::From(..)))
        });
    }
}

/// The graphs `graph` names (subgraphs, a shared light graph), found in the open sessions' edits
/// first and the index of files after. A `.wesl` light module is not read by the editor.
fn store_for(graph: &Graph, env: &EditEnv, skip: Option<&str>) -> GraphStore {
    let mut store = GraphStore::new();
    let mut tried: BTreeSet<Dependency> = BTreeSet::new();
    loop {
        let missing: Vec<Dependency> = store
            .missing(graph)
            .into_iter()
            .filter(|d| !tried.contains(d))
            .collect();
        if missing.is_empty() {
            return store;
        }
        for dep in missing {
            tried.insert(dep.clone());
            if let Dependency::Graph(p) = &dep
                && skip != Some(p.as_str())
                && let Some(g) = env.files.get(p)
            {
                store.insert(p, (**g).clone());
            }
        }
    }
}

/// The graphs being edited and what the canvas shows (see [`graph`](crate::graph)). A Bevy resource;
/// the tests use it directly through [`GraphEditor::apply`].
#[derive(bevy::prelude::Resource, Default)]
pub struct GraphEditor {
    sessions: BTreeMap<String, Session>,
    current: Option<String>,
    /// Grows with every change of any session or of which one is current.
    pub generation: u64,
    /// What the last command did.
    pub last: Option<Outcome>,
    /// Why the last `Open` failed.
    pub error: Option<String>,
}

impl GraphEditor {
    /// The graph the canvas shows.
    pub fn current(&self) -> Option<&Session> {
        self.sessions.get(self.current.as_deref()?)
    }

    /// The graph the canvas shows, mutably.
    pub fn current_mut(&mut self) -> Option<&mut Session> {
        let p = self.current.clone()?;
        self.sessions.get_mut(&p)
    }

    /// The open graph at `path`.
    pub fn session(&self, path: &str) -> Option<&Session> {
        self.sessions.get(path)
    }

    /// The open graph at `path`, mutably.
    pub fn session_mut(&mut self, path: &str) -> Option<&mut Session> {
        self.sessions.get_mut(path)
    }

    /// Every open graph.
    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values()
    }

    /// Opens `graph` as `path`, compiles it and makes it current.
    pub fn open(&mut self, path: &str, graph: Graph, env: &EditEnv) {
        let mut s = Session::new(path, graph);
        s.recompile(env);
        self.sessions.insert(path.to_string(), s);
        self.current = Some(path.to_string());
        self.generation += 1;
    }

    /// Reads `text` as the graph `path` and opens it.
    pub fn open_text(&mut self, path: &str, text: &str, env: &EditEnv) -> Result<(), String> {
        match parse(text) {
            Ok(g) => {
                self.open(path, g, env);
                self.error = None;
                Ok(())
            }
            Err(e) => {
                let msg = e.diagnostic(path, text).to_string();
                self.error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// Runs one command on the current graph.
    pub fn apply(&mut self, cmd: NodesPanelCommand, env: &EditEnv) -> Outcome {
        let out = self.apply_inner(cmd, env);
        self.generation += 1;
        self.last = Some(out.clone());
        out
    }

    fn apply_inner(&mut self, cmd: NodesPanelCommand, env: &EditEnv) -> Outcome {
        use NodesPanelCommand as C;
        match cmd {
            C::Open { .. } => Outcome::Rejected("`Open` is read by the app's system".into()),
            C::OpenGraph { path, graph } => {
                self.open(&path, *graph, env);
                Outcome::Done
            }
            C::Show { path } => {
                if self.sessions.contains_key(&path) {
                    self.current = Some(path);
                    Outcome::Done
                } else {
                    Outcome::NoGraph
                }
            }
            C::Close { path } => {
                self.sessions.remove(&path);
                if self.current.as_deref() == Some(path.as_str()) {
                    self.current = self.sessions.keys().next().cloned();
                }
                Outcome::Done
            }
            other => match self.current_mut() {
                Some(s) => Self::on_session(s, other, env),
                None => Outcome::NoGraph,
            },
        }
    }

    fn on_session(s: &mut Session, cmd: NodesPanelCommand, env: &EditEnv) -> Outcome {
        use NodesPanelCommand as C;
        match cmd {
            C::AddNode { key, at, from } => {
                let items = s.palette(env);
                let Some(item) = items.iter().find(|i| i.key == key) else {
                    return Outcome::Rejected(format!("the palette has no node `{key}`"));
                };
                let node = edit::new_node(&s.graph, item, at);
                let id = node.id.clone();
                let mut wire: Option<(String, Wire)> = None;
                if let Some(src) = &from {
                    let ty = s.source_type(src, env);
                    let port = match ty {
                        Some(t) => item.first_input_for(t),
                        None => (!item.inputs.is_empty()).then_some(0),
                    };
                    let Some(port) = port else {
                        return Outcome::Rejected(format!(
                            "`{}` has no input a `{}` fits",
                            item.title,
                            ty.map_or("value".into(), edit::short_ty)
                        ));
                    };
                    let outs = s.outputs(&src.node, env);
                    wire = Some((
                        item.inputs[port].0.clone(),
                        wire_from(&src.node, &outs, &src.port),
                    ));
                }
                s.edit(true, |g| {
                    let mut n = node;
                    if let Some((port, w)) = wire {
                        n.inputs.set(&port, w);
                    }
                    g.nodes.push(n);
                    true
                });
                s.selection = Selection::default();
                s.selection.nodes.insert(id.clone());
                s.recompile(env);
                Outcome::Added(id)
            }
            C::AddOp { op, label, at } => {
                let node = edit::node_for_op(&s.graph, op, label, at);
                let id = node.id.clone();
                s.edit(true, |g| {
                    g.nodes.push(node);
                    true
                });
                s.selection = Selection::default();
                s.selection.nodes.insert(id.clone());
                s.recompile(env);
                Outcome::Added(id)
            }
            C::Connect { from, to } => Self::connect(s, from, Some(to), None, env),
            C::Reconnect { from, old, new } => Self::connect(s, from, new, Some(old), env),
            C::Disconnect { to } => {
                let changed = s.edit(true, |g| remove_wire(g, &to));
                if changed {
                    s.prune_selection();
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::SetConst {
                node,
                port,
                value,
                is_final,
            } => {
                if s.graph.node(&node).is_none() {
                    return Outcome::Rejected(format!("the graph has no node `{node}`"));
                }
                if port.is_none()
                    && !matches!(s.graph.node(&node).map(|n| &n.op), Some(Op::Const(_)))
                {
                    return Outcome::Rejected(format!("`{node}` is not a `Const` node"));
                }
                let changed = s.edit(is_final, |g| {
                    let Some(n) = g.nodes.iter_mut().find(|n| n.id == node) else {
                        return false;
                    };
                    match &port {
                        None => {
                            let new = Op::Const(value.clone());
                            let c = n.op != new;
                            n.op = new;
                            c
                        }
                        Some(p) => {
                            let new = Wire::Const(value.clone());
                            let c = n.inputs.get(p).map(|x| &x.wire) != Some(&new);
                            n.inputs.set(p, new);
                            c
                        }
                    }
                });
                if changed {
                    s.prune_selection();
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::Move { nodes, is_final } => {
                s.edit(is_final, |g| {
                    let mut any = false;
                    for (id, at) in &nodes {
                        if !(at.0.is_finite() && at.1.is_finite()) {
                            continue;
                        }
                        if let Some(n) = g.nodes.iter_mut().find(|n| &n.id == id)
                            && n.at != *at
                        {
                            n.at = *at;
                            any = true;
                        }
                    }
                    any
                });
                Outcome::Done
            }
            C::Delete { nodes, wires } => {
                let changed = s.edit(true, |g| {
                    let mut any = false;
                    for t in &wires {
                        any |= remove_wire(g, t);
                    }
                    if !nodes.is_empty() {
                        let gone: BTreeSet<&String> = nodes.iter().collect();
                        let before = g.nodes.len();
                        g.nodes.retain(|n| !gone.contains(&n.id));
                        any |= g.nodes.len() != before;
                        for n in &mut g.nodes {
                            let b = n.inputs.0.len();
                            n.inputs.0.retain(|p| match &p.wire {
                                Wire::From(src, _) => !gone.contains(src),
                                Wire::Const(_) => true,
                            });
                            any |= n.inputs.0.len() != b;
                        }
                        for gr in &mut g.groups {
                            gr.nodes.retain(|n| !gone.contains(n));
                        }
                        g.groups.retain(|gr| !gr.nodes.is_empty());
                    }
                    any
                });
                if changed {
                    s.prune_selection();
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::Group { nodes, title } => {
                let nodes: Vec<String> = nodes
                    .into_iter()
                    .filter(|n| s.graph.node(n).is_some())
                    .collect();
                if nodes.is_empty() {
                    return Outcome::Rejected("a group needs nodes".into());
                }
                s.edit(true, |g| {
                    for gr in &mut g.groups {
                        gr.nodes.retain(|n| !nodes.contains(n));
                    }
                    g.groups.retain(|gr| !gr.nodes.is_empty());
                    g.groups.push(Group {
                        title,
                        nodes,
                        color: None,
                    });
                    true
                });
                Outcome::Done
            }
            C::Undo => {
                let cur = s.graph.clone();
                match s.history.undo(&cur) {
                    Some(prev) => {
                        s.graph = prev;
                        s.revision += 1;
                        s.prune_selection();
                        s.recompile(env);
                        Outcome::Done
                    }
                    None => Outcome::Rejected("nothing to undo".into()),
                }
            }
            C::Redo => {
                let cur = s.graph.clone();
                match s.history.redo(&cur) {
                    Some(next) => {
                        s.graph = next;
                        s.revision += 1;
                        s.prune_selection();
                        s.recompile(env);
                        Outcome::Done
                    }
                    None => Outcome::Rejected("nothing to redo".into()),
                }
            }
            C::Select { nodes, extend } => {
                let nodes: Vec<String> = nodes
                    .into_iter()
                    .filter(|n| s.graph.node(n).is_some())
                    .collect();
                if extend {
                    for n in nodes {
                        if !s.selection.nodes.remove(&n) {
                            s.selection.nodes.insert(n);
                        }
                    }
                } else {
                    s.selection = Selection {
                        nodes: nodes.into_iter().collect(),
                        wires: BTreeSet::new(),
                    };
                }
                s.revision += 1;
                Outcome::Done
            }
            C::SelectWires { wires, extend } => {
                if extend {
                    for w in wires {
                        if !s.selection.wires.remove(&w) {
                            s.selection.wires.insert(w);
                        }
                    }
                } else {
                    s.selection = Selection {
                        nodes: BTreeSet::new(),
                        wires: wires.into_iter().collect(),
                    };
                }
                s.revision += 1;
                Outcome::Done
            }
            C::SelectAll => {
                s.selection = Selection {
                    nodes: s.graph.nodes.iter().map(|n| n.id.clone()).collect(),
                    wires: BTreeSet::new(),
                };
                s.revision += 1;
                Outcome::Done
            }
            C::ClearSelection => {
                s.selection = Selection::default();
                s.revision += 1;
                Outcome::Done
            }
            C::Open { .. } | C::OpenGraph { .. } | C::Show { .. } | C::Close { .. } => {
                unreachable!("handled by the editor")
            }
        }
    }

    /// `Connect` and `Reconnect` (one history step each).
    fn connect(
        s: &mut Session,
        from: Source,
        to: Option<Target>,
        old: Option<Target>,
        env: &EditEnv,
    ) -> Outcome {
        let Some(src) = s.graph.node(&from.node) else {
            return Outcome::Rejected(format!("the graph has no node `{}`", from.node));
        };
        let outs = s.outputs(&src.id, env);
        let Some(out) = outs.iter().find(|o| o.name == from.port) else {
            return Outcome::Rejected(format!("`{}` has no output `{}`", from.node, from.port));
        };
        let src_ty = out.ty;
        let wire = wire_from(&from.node, &outs, &from.port);
        if let Some(to) = &to {
            let Some(dst) = s.graph.node(&to.node) else {
                return Outcome::Rejected(format!("the graph has no node `{}`", to.node));
            };
            if would_cycle(&s.graph, &from.node, &to.node) {
                return Outcome::Rejected(if from.node == to.node {
                    "a node cannot read itself".into()
                } else {
                    format!(
                        "`{}` already feeds `{}`: the wire would close a loop",
                        to.node, from.node
                    )
                });
            }
            let ins = s.inputs(&dst.id, env);
            let Some(port) = ins.iter().find(|p| p.name == to.port) else {
                return Outcome::Rejected(format!("`{}` has no input `{}`", to.node, to.port));
            };
            if let Some(t) = src_ty
                && port.accepts.conv(t).is_none()
            {
                let why = match port.accepts {
                    Accepts::Fixed(want) => format!(
                        "`{}` takes a `{}`, not a `{}`",
                        to.port,
                        edit::short_ty(want),
                        edit::short_ty(t)
                    ),
                    _ => format!("`{}` does not take a `{}`", to.port, edit::short_ty(t)),
                };
                return Outcome::Rejected(why);
            }
        }
        // The previous state, for a wire the type pass refuses.
        let before_diags: BTreeSet<String> = s
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| format!("{:?}{:?}{}", d.node, d.port, d.message))
            .collect();
        let before = s.graph.clone();
        let revision = s.revision;
        let changed = s.edit(true, |g| {
            let mut any = false;
            if let Some(o) = &old {
                any |= remove_wire(g, o);
            }
            if let Some(t) = &to
                && let Some(n) = g.nodes.iter_mut().find(|n| n.id == t.node)
            {
                let c = n.inputs.get(&t.port).map(|x| &x.wire) != Some(&wire);
                n.inputs.set(&t.port, wire.clone());
                any |= c;
            }
            any
        });
        if !changed {
            return Outcome::Done;
        }
        s.recompile(env);
        if let Some(t) = &to {
            let bad = s.diagnostics.iter().find(|d| {
                d.is_error()
                    && d.code == code::TYPE
                    && d.node.as_deref() == Some(t.node.as_str())
                    && d.port.as_deref() == Some(t.port.as_str())
                    && !before_diags.contains(&format!("{:?}{:?}{}", d.node, d.port, d.message))
            });
            if let Some(d) = bad {
                let msg = d.message.clone();
                s.graph = before;
                s.revision = revision;
                s.history.discard_last();
                s.recompile(env);
                return Outcome::Rejected(msg);
            }
        }
        s.prune_selection();
        Outcome::Done
    }
}

impl Session {
    /// The type of the output `src` names, when it is known.
    pub fn source_type(&self, src: &Source, env: &EditEnv) -> Option<Ty> {
        self.outputs(&src.node, env)
            .into_iter()
            .find(|o| o.name == src.port)
            .and_then(|o| o.ty)
    }
}

/// Removes the wire that ends at `to` (an inline constant stays). Returns `true` if it was there.
fn remove_wire(g: &mut Graph, to: &Target) -> bool {
    let Some(n) = g.nodes.iter_mut().find(|n| n.id == to.node) else {
        return false;
    };
    let before = n.inputs.0.len();
    n.inputs
        .0
        .retain(|p: &Port| !(p.name == to.port && matches!(p.wire, Wire::From(..))));
    n.inputs.0.len() != before
}

/// A wire of a graph: the node and output it reads (`port` is `None` for a node's only or default
/// output) and the input it ends at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireRef {
    /// The node the wire starts at.
    pub from: String,
    /// The output named in the file.
    pub port: Option<String>,
    /// The input it ends at.
    pub to: Target,
}

/// A graph's wires, in node order: what the canvas draws.
pub fn wires_of(graph: &Graph) -> Vec<WireRef> {
    let mut v = Vec::new();
    for n in &graph.nodes {
        for p in &n.inputs.0 {
            if let Wire::From(src, port) = &p.wire {
                v.push(WireRef {
                    from: src.clone(),
                    port: port.clone(),
                    to: Target::new(&n.id, &p.name),
                });
            }
        }
    }
    v
}
