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
use prism_asset::GraphSeed;
use prism_nodes::edit::{
    self, Accepts, InPort, OutPort, PaletteItem, Types, input_ports, output_ports, wire_from,
    would_cycle,
};
use prism_nodes::{
    Comment, CompileOptions, Compiled, Dependency, Graph, GraphDiagnostic, GraphStore, Group, Kind,
    LightModule, Lit, Mode, NodeLibrary, Op, Port, Property, Settings, Ty, Wire, code, compile,
    layout_properties, parse, route_through_custom, type_check, write,
};

use prism_nodes::fragment;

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

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.node, self.port)
    }
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.node, self.port)
    }
}

fn count_of(n: usize, what: &str) -> String {
    if n == 1 {
        format!("1 {what}")
    } else {
        format!("{n} {what}s")
    }
}

/// The label of the history step a command records (`Move 3 nodes`,
/// `Connect Mul.out → Surface.base_color`): the History tab lists it.
pub fn command_label(cmd: &NodesPanelCommand, graph: &Graph) -> String {
    use NodesPanelCommand as C;
    match cmd {
        C::AddNode { key, .. } => {
            let name = key.rsplit(':').next().unwrap_or(key);
            format!("Add {name}")
        }
        C::AddOp { label, .. } => format!("Add {}", label.as_deref().unwrap_or("node")),
        C::Connect { from, to } => format!("Connect {from} → {to}"),
        C::Disconnect { to } => format!("Disconnect {to}"),
        C::Reconnect { from, new, .. } => match new {
            Some(t) => format!("Reconnect {from} → {t}"),
            None => format!("Delete wire from {from}"),
        },
        C::SetConst { node, port, .. } => match port {
            Some(p) => format!("Set {node}.{p}"),
            None => format!("Set {node}"),
        },
        C::Move { nodes, .. } => match nodes.as_slice() {
            [(n, _)] => format!("Move {n}"),
            many => format!("Move {}", count_of(many.len(), "node")),
        },
        C::Delete { nodes, wires } => match (nodes.len(), wires.len()) {
            (0, w) => format!("Delete {}", count_of(w, "wire")),
            (n, 0) => format!("Delete {}", count_of(n, "node")),
            (n, w) => format!("Delete {} and {}", count_of(n, "node"), count_of(w, "wire")),
        },
        C::Group { title, .. } => format!("Group as {title}"),
        C::SetLabel { node, .. } => format!("Rename {node}"),
        C::SetOp { node, .. } => format!("Change {node}"),
        C::Promote { node, .. } => format!("Promote {node} to property"),
        C::AddProperty { property } => format!("Add property {}", property.name()),
        C::RemoveProperty { name } => format!("Remove property {name}"),
        C::RenameProperty { from, to } => format!("Rename property {from} to {to}"),
        C::SetProperty { name, .. } => format!("Set property {name}"),
        C::SetSettings { .. } => "Change graph settings".into(),
        C::FillFromHost => "Fill from host".into(),
        C::SetNormalSpace { .. } => "Set normal space".into(),
        C::SetKind { .. } => "Change graph kind".into(),
        C::SetName { name } => format!("Name graph {name}"),
        C::Cut => "Cut".into(),
        C::Paste { .. } => "Paste".into(),
        C::Duplicate => "Duplicate".into(),
        C::SetGroup { index, title, .. } => match (title, graph.groups.get(*index)) {
            (Some(t), _) => format!("Rename group {t}"),
            (None, Some(g)) => format!("Change group {}", g.title),
            (None, None) => "Change group".into(),
        },
        C::Ungroup { index } => match graph.groups.get(*index) {
            Some(g) => format!("Ungroup {}", g.title),
            None => "Ungroup".into(),
        },
        C::SetMute { nodes, mute } => format!(
            "{} {}",
            if *mute { "Mute" } else { "Unmute" },
            match nodes.as_slice() {
                [n] => n.clone(),
                many => count_of(many.len(), "node"),
            }
        ),
        C::Tidy { selection_only, .. } => {
            if *selection_only {
                "Tidy selection".into()
            } else {
                "Tidy".into()
            }
        }
        C::Straighten { .. } => "Straighten".into(),
        C::SetGroupMembers { index, .. } => match graph.groups.get(*index) {
            Some(g) => format!("Change members of {}", g.title),
            None => "Change group".into(),
        },
        C::AddComment { .. } => "Add note".into(),
        C::SetComment { .. } => "Edit note".into(),
        C::DeleteComment { .. } => "Delete note".into(),
        C::InsertReroute { to, .. } => format!("Add reroute on {to}"),
        C::RouteThroughCustom { node } => format!("Route {node} through custom"),
        _ => "Edit".into(),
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
#[derive(Message, Clone, Debug, PartialEq)]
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
    /// Goes to a step of the history in one command (one compile): `applied` steps stay applied
    /// (the History tab's jump, prism-az1.71).
    UndoTo {
        /// How many steps are applied afterwards.
        applied: usize,
    },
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

    // -- Session G6 ---------------------------------------------------------------------------
    /// Sets or clears the label of a node (it names the variable and is the node's title).
    SetLabel {
        /// The node.
        node: String,
        /// The label (`None` or empty clears it).
        label: Option<String>,
    },
    /// Replaces the op of a node with another of the same kind: the mask of a `Swizzle`, the
    /// condition of a `StaticSwitch`, the property an enum switch reads, an `Input` field. The
    /// wires stay.
    SetOp {
        /// The node.
        node: String,
        /// The new op (same variant as the old one).
        op: Op,
    },
    /// **Promote to property**: a `Const` node becomes a `Param` (the layout changes once); with a
    /// `port`, the inline constant of that input becomes a new `Property` node wired into it.
    Promote {
        /// The node.
        node: String,
        /// The input whose inline constant is promoted, or `None` for the `Const` node itself.
        port: Option<String>,
    },
    /// Adds a property at the end of the list (a new layout).
    AddProperty {
        /// The property.
        property: Box<Property>,
    },
    /// Removes a property. The nodes that read it keep their op and show `graph::property`.
    RemoveProperty {
        /// Its name.
        name: String,
    },
    /// Renames a property and every node that names it.
    RenameProperty {
        /// The old name.
        from: String,
        /// The new name.
        to: String,
    },
    /// Replaces a property in place (retype it, change its default, its range, its variants).
    /// A change of the default alone is a value edit: it reaches the material with no new
    /// pipeline.
    SetProperty {
        /// The property to replace.
        name: String,
        /// What it becomes.
        property: Box<Property>,
        /// `false` while a slider is being dragged: the whole drag is one undo step.
        is_final: bool,
    },
    /// Replaces the graph's settings (model, blend, cull, features, the root keys).
    SetSettings {
        /// The settings.
        settings: Box<Settings>,
        /// `false` while a slider is being dragged.
        is_final: bool,
    },
    /// **Fill from host** (prism-c9z.76): declares in the open graph what its host offers now (the
    /// params, textures and variants of the Rust type, a particle graph's layout and attributes),
    /// for a host registered after the graph was opened or a field added to the type meanwhile.
    /// One undo step; it adds, it never removes or retypes.
    FillFromHost,
    /// Sets the space `SurfaceOutput.normal` is read in (`settings.normal_space`): the one-click
    /// fix of the warning that a world-space normal reaches a tangent-space port (prism-c9z.43).
    SetNormalSpace {
        /// The space.
        space: prism_nodes::NormalSpace,
    },
    /// Replaces the graph's `kind` with another of the **same** kind: the ports of a subgraph, the
    /// layout and attributes of a particle graph. Nodes that name a port that is gone show the
    /// error of the compile.
    SetKind {
        /// The kind.
        kind: Box<Kind>,
    },
    /// Sets the graph's `name` (the module is `prism_generated::<name>`).
    SetName {
        /// The name.
        name: String,
    },
    /// Copies the selected nodes (see [`Outcome::Copied`]).
    Copy,
    /// Copies the selected nodes and deletes them (one undo step).
    Cut,
    /// Pastes a fragment: `text` (or what the app's clipboard holds) with its top left corner at
    /// `at` (or at the selection's right).
    Paste {
        /// The fragment; `None` reads the editor's clipboard.
        text: Option<String>,
        /// Canvas position.
        at: Option<(f32, f32)>,
    },
    /// Copies the selection and pastes it 24 units down and to the right.
    Duplicate,
    /// Changes a group (a title, a color; `Some(None)` clears the color).
    SetGroup {
        /// The group's index in the graph's list.
        index: usize,
        /// The new title.
        title: Option<String>,
        /// The new color (`#5b8def`).
        color: Option<Option<String>>,
    },
    /// Removes a group (its nodes stay).
    Ungroup {
        /// The group's index.
        index: usize,
    },
    /// Adds nodes to a group and takes others out (dragging a node into or out of a frame,
    /// proposal §4.7). A node belongs to one group at most: adding it to this one takes it out of
    /// another. A group left with no member is removed.
    SetGroupMembers {
        /// The group's index.
        index: usize,
        /// The nodes to add.
        add: Vec<String>,
        /// The nodes to take out.
        remove: Vec<String>,
    },
    /// **Mute** (proposal §4.2, M1): bypasses the nodes (`mute: true`), or brings them back. A node
    /// nothing can pass through is left as it is and the session's notice says why
    /// ([`Session::can_mute`]). One undo step, one compile.
    SetMute {
        /// The nodes.
        nodes: Vec<String>,
        /// Muted or not.
        mute: bool,
    },
    /// **Tidy** (M4): the layered layout of [`prism_nodes::edit::layout`], of the whole graph or of
    /// the selection (which keeps its top left corner). One undo step.
    Tidy {
        /// Only the selected nodes.
        selection_only: bool,
        /// The size of the boxes the canvas draws, by node; a node that is not listed is
        /// estimated by the model.
        sizes: Vec<(String, (f32, f32))>,
    },
    /// **Straighten** (M4): moves each selected node up or down so that the wire to its consumer
    /// is horizontal. One undo step.
    Straighten {
        /// The size of the boxes, as for `Tidy`.
        sizes: Vec<(String, (f32, f32))>,
    },
    /// Adds a sticky note.
    AddComment {
        /// Canvas position.
        at: (f32, f32),
        /// Canvas size.
        size: (f32, f32),
        /// Text.
        text: String,
    },
    /// Edits a sticky note.
    SetComment {
        /// The note's index.
        index: usize,
        /// New text.
        text: Option<String>,
        /// New position.
        at: Option<(f32, f32)>,
        /// New size.
        size: Option<(f32, f32)>,
        /// `false` while it is being dragged or resized: the whole gesture is one undo step.
        is_final: bool,
    },
    /// Removes a sticky note.
    DeleteComment {
        /// The note's index.
        index: usize,
    },
    /// Selects a group (its frame is selected, not its nodes) or nothing.
    SelectGroup {
        /// The group's index.
        index: Option<usize>,
    },
    /// Selects a sticky note or nothing.
    SelectComment {
        /// The note's index.
        index: Option<usize>,
    },
    /// Inserts a `Reroute` into the wire that ends at `to` (a double click on a wire).
    InsertReroute {
        /// The input the wire ends at.
        to: Target,
        /// Canvas position of the new node.
        at: (f32, f32),
    },
    /// The fix of a `graph::stage` error: routes the value of `node` into the light chains through
    /// `SurfaceOutput.custom` (proposal §3.5).
    RouteThroughCustom {
        /// The node the error names.
        node: String,
    },
    /// Creates a new, empty surface graph (with its `SurfaceOutput`) as `path` and opens it. It
    /// has no file until it is saved.
    New {
        /// The asset path (`materials/stripes.pgraph`).
        path: String,
    },
    /// Writes the current graph to its file (canonical text, atomic, the echo of the file watcher
    /// is ignored).
    Save,
    /// Writes the current graph to a new path and shows that copy.
    SaveAs {
        /// The new asset path.
        path: String,
    },
    /// **Convert to code** (proposal §4.3): writes `<name>.wesl` (the generated module with the
    /// `Exported from ..` header) and `<name>.rs` (the derive struct, its attributes and the
    /// `add_*` call) next to the graph. From then on the files are the project's: they no longer
    /// follow the graph. Works for every kind. See [`GraphEditor::export`].
    ConvertToCode {
        /// The module name of the exported code; the graph's own when `None`. Another name lets the
        /// exported material live in the same app as its graph.
        name: Option<String>,
    },
    /// **Publish as node** (§3.3): writes a subgraph as an annotated `@node` WESL function under a
    /// library root (`nodes/` by default), so the palette lists it after the next rescan. Only a
    /// `kind: Subgraph` graph can be published. See [`GraphEditor::publish`].
    PublishAsNode {
        /// The folder (a node library root: `nodes`, `shaders/nodes`, `materials/nodes`); the
        /// first root, `nodes`, when `None`.
        root: Option<String>,
    },
    /// Applies the compile that waits for its debounce now.
    FlushCompile,
    /// Pauses or resumes applying structural edits to the running material (the "pause compile"
    /// toggle, proposal §9.1 answer 15).
    SetPaused {
        /// Paused.
        paused: bool,
    },
}

/// What a save wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The asset path written.
    pub path: String,
    /// The canonical text that was written.
    pub text: String,
    /// The file held comments that the canonical text does not have.
    pub dropped_comments: bool,
}

/// What **Convert to code** or **Publish as node** wrote: the files, in the order written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exports {
    /// `(asset path, text)` of each file.
    pub files: Vec<(String, String)>,
    /// What the Save line says.
    pub summary: String,
}

/// What a command did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Done.
    Done,
    /// Done: the id of the node that was added.
    Added(String),
    /// Done: the text that was copied (the app puts it on the clipboard).
    Copied(String),
    /// Done: these nodes were pasted.
    Pasted(Vec<String>),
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
    /// A group's frame, by index (cleared by any edit that could move the indices).
    pub group: Option<usize>,
    /// A sticky note, by index.
    pub comment: Option<usize>,
}

impl Selection {
    /// Nothing selected.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
            && self.wires.is_empty()
            && self.group.is_none()
            && self.comment.is_none()
    }

    /// Only nodes and wires (what a command that replaces the selection starts from).
    pub fn of_nodes(nodes: BTreeSet<String>) -> Self {
        Self {
            nodes,
            ..Self::default()
        }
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
    /// The material's layout and defaults that the graph describes (`None` for a graph that does
    /// not own a layout: a host, a subgraph, a light graph, or a layout that does not build).
    pub seed: Option<GraphSeed>,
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
    /// The hand-written light modules the open graph names (`light: Wesl(path)`), by asset path
    /// (prism-c9z.59).
    pub light_modules: BTreeMap<String, LightModule>,
}

/// One graph being edited.
pub struct Session {
    /// The asset path (the `Shader` the edits are applied to).
    pub path: String,
    /// The graph as edited.
    pub graph: Graph,
    saved: Graph,
    history: History<Graph>,
    /// The label of the command being applied: the step it records in the history.
    cur_label: String,
    /// What is selected.
    pub selection: Selection,
    /// The type of every output of every node (empty for a node with an error).
    pub types: Types,
    /// What the last compile reported.
    pub diagnostics: Vec<GraphDiagnostic>,
    /// The canonical text of the last compile.
    pub text: String,
    /// The nodes whose value changes in time (`Compiled::animated` of the last compile): the
    /// canvas flows the wires they feed.
    pub animated: std::collections::BTreeSet<String>,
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
    /// The layout and defaults last put into the materials that use this graph.
    pub applied_seed: Option<GraphSeed>,
    /// How many times the materials' layout or defaults were replaced.
    pub layout_applies: u64,
    /// Editor clock (seconds) of the last change that waits to be applied: the debounce counts
    /// from it.
    pub changed_at: f32,
    /// Apply the waiting compile at the next `ApplyGraph`, whatever the debounce says.
    pub flush: bool,
    /// The last good compile (what the Code view shows): the generated module and its source map.
    pub good: Option<Arc<Compiled>>,
    /// The graph has a file (it was read from one or saved to one).
    pub has_file: bool,
    /// The file the graph was read from held `//` comments, which the canonical writer drops: the
    /// first save says so once.
    pub comments_in_file: bool,
    /// A message for the Save line (what the last save did, the one-time notice).
    pub notice: Option<String>,
    /// The session is a picture of something else (the GPU dependency graph): no command edits
    /// it, only the selection moves ([`GraphEditor::open_read_only`]).
    pub read_only: bool,
    pending: Option<Pending>,
}

impl Session {
    fn new(path: &str, graph: Graph) -> Self {
        Self {
            path: path.to_string(),
            saved: graph.clone(),
            graph,
            history: History::default(),
            cur_label: String::new(),
            selection: Selection::default(),
            types: Types::new(),
            animated: Default::default(),
            diagnostics: Vec::new(),
            text: String::new(),
            key: None,
            ok: false,
            revision: 0,
            compiles: 0,
            compile_ms: 0.0,
            applied: None,
            applies: 0,
            applied_seed: None,
            layout_applies: 0,
            changed_at: 0.0,
            flush: false,
            good: None,
            has_file: false,
            comments_in_file: false,
            notice: None,
            read_only: false,
            pending: None,
        }
    }

    /// The graph differs from the file it was read from, or has no file yet.
    pub fn dirty(&self) -> bool {
        !self.has_file || self.graph != self.saved
    }

    /// Declares the graph saved (Save calls it after the write).
    pub fn mark_saved(&mut self) {
        self.saved = self.graph.clone();
        self.has_file = true;
    }

    /// The text a save writes: the canonical text of the graph as edited.
    pub fn canonical_text(&self) -> String {
        write(&self.graph)
    }

    /// Undo and redo steps available.
    pub fn depth(&self) -> (usize, usize) {
        self.history.depth()
    }

    /// How many steps were ever recorded: unlike the depth it moves at the 100-step limit too.
    pub fn steps_recorded(&self) -> u64 {
        self.history.recorded()
    }

    /// The labels of the history, oldest first, and how many steps are applied.
    pub fn history_labels(&self) -> (Vec<String>, usize) {
        self.history.labels()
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

    /// A preview compile of the graph as edited (session G7): `Mode::Preview(nodes)` for the
    /// thumbnail atlas, `Mode::PreviewNode(node)` for "Preview this node". `preview_light` reads
    /// the light's direction from the material's `pv_light` param (a uniform) instead of a
    /// constant. Nothing is applied: the result is text and what each node shows.
    pub fn compile_preview(&self, env: &EditEnv, mode: Mode, preview_light: bool) -> Compiled {
        compile(
            &self.graph,
            &env.library,
            &CompileOptions {
                path: self.path.clone(),
                mode,
                preview_light,
                store: self.store(env),
                ..Default::default()
            },
        )
    }

    /// The layout and defaults of the material this graph defines (what a material loaded from it
    /// starts with), as edited. `None` for a graph that is not a material of its own.
    pub fn material_seed(&self, env: &EditEnv) -> Option<GraphSeed> {
        layout_seed(&self.graph, &self.store(env), &self.path)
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

    /// Can `node` be muted: something passes through it (proposal §4.2)? `Err` says why not.
    pub fn can_mute(&self, node: &str, env: &EditEnv) -> Result<(), String> {
        prism_nodes::can_mute(&self.graph, node, &env.library, &self.store(env))
    }

    /// Edits the graph in place as one step of the history (`is_final`: a gesture ends). `f`
    /// returns `true` if it changed anything. Only the first change of a gesture clones the graph.
    fn edit(&mut self, is_final: bool, f: impl FnOnce(&mut Graph) -> bool) -> bool {
        if self.history.in_gesture() {
            let changed = f(&mut self.graph);
            let g = &self.graph;
            self.history.record_labeled(g, g, is_final, &self.cur_label);
            if changed {
                self.revision += 1;
            }
            return changed;
        }
        let old = self.graph.clone();
        let changed = f(&mut self.graph);
        if changed {
            self.history
                .record_labeled(&old, &self.graph, is_final, &self.cur_label);
            self.revision += 1;
        }
        changed
    }

    /// Writes, reads back and compiles the graph; remembers the types and diagnostics and queues
    /// the result for `ApplyGraph`.
    fn recompile(&mut self, env: &EditEnv) {
        let start = std::time::Instant::now();
        match compile_full(&self.path, &self.graph, env) {
            Ok(full) => {
                self.types = full.types;
                self.animated = full.pending.compiled.animated.clone();
                self.diagnostics = full.diagnostics;
                self.ok = full.pending.compiled.ok();
                if self.ok {
                    self.key = Some(full.pending.compiled.key);
                    self.good = Some(Arc::new(full.pending.compiled.clone()));
                }
                if self.applied_seed.is_none() {
                    // The first compile of an open graph: this is what the file holds, and so what
                    // a material loaded from it starts with.
                    self.applied_seed = full.pending.seed.clone();
                }
                self.text = full.text;
                self.pending = Some(full.pending);
            }
            Err(e) => {
                let (text, d) = *e;
                self.types = Types::new();
                self.animated = prism_nodes::animated_nodes(&self.graph);
                self.diagnostics = vec![d];
                self.ok = false;
                self.pending = None;
                self.text = text;
            }
        }
        self.compiles += 1;
        self.compile_ms = start.elapsed().as_secs_f32() * 1000.0;
    }

    /// [`recompile`](Self::recompile) for the app (a graph this one uses changed).
    pub(crate) fn recompile_now(&mut self, env: &EditEnv) {
        self.recompile(env);
        self.revision += 1;
    }

    /// The compile waiting for `ApplyGraph`, without taking it.
    pub(crate) fn pending_ref(&self) -> Option<&Pending> {
        self.pending.as_ref()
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

/// What compiling a graph gave: the canonical text, the compile, the types and every diagnostic.
struct Full {
    text: String,
    pending: Pending,
    types: Types,
    diagnostics: Vec<GraphDiagnostic>,
}

/// Writes `graph` canonically, reads it back (every node then knows its line) and compiles it
/// with the library and the files it names. `Err` is the text and the diagnostic of a canonical
/// text that does not read back (a bug, or a name the format cannot hold).
fn compile_full(
    path: &str,
    graph: &Graph,
    env: &EditEnv,
) -> Result<Full, Box<(String, GraphDiagnostic)>> {
    let text = write(graph);
    let store = store_for(graph, env, Some(path));
    let read = match parse(&text) {
        Ok(r) => r,
        Err(e) => {
            let d = e.diagnostic(path, &text);
            return Err(Box::new((text, d)));
        }
    };
    let compiled = compile(
        &read,
        &env.library,
        &CompileOptions {
            path: path.to_string(),
            store: store.clone(),
            ..Default::default()
        },
    );
    let (types, type_diags) = type_check(&read, &env.library, &store);
    let mut diagnostics = compiled.diagnostics.clone();
    // Type errors on nodes no output reads (a compile skips them): the node is red as soon as the
    // wire is made.
    for mut d in type_diags {
        if d.code == code::TYPE
            && d.is_error()
            && !diagnostics
                .iter()
                .any(|x| x.node == d.node && x.port == d.port && x.code == d.code)
        {
            d.attach_source(path, &text);
            diagnostics.push(d);
        }
    }
    let seed = layout_seed(&read, &store, path);
    Ok(Full {
        pending: Pending {
            text: text.clone(),
            graph: read,
            compiled,
            seed,
        },
        text,
        types,
        diagnostics,
    })
}

/// The compile of a graph that is not open in the editor (a user of an edited subgraph).
pub(crate) fn compile_graph(
    path: &str,
    graph: &Graph,
    env: &EditEnv,
) -> Option<(String, Pending, Types)> {
    compile_full(path, graph, env)
        .ok()
        .map(|f| (f.text, f.pending, f.types))
}

/// The layout and defaults of the material `graph` describes: its properties (with the ones of a
/// shared light graph), as the loader reads them. `None` for what is not a material.
fn layout_seed(graph: &Graph, store: &GraphStore, path: &str) -> Option<GraphSeed> {
    if graph.host.is_some() || !matches!(graph.kind, Kind::Surface) {
        return None;
    }
    let mut g = graph.clone();
    g.properties = layout_properties(graph, store, path).ok()?;
    GraphSeed::from_graph(&g, path).ok()
}

/// Does `text` have a `//` or `/* */` comment outside its strings (what a canonical rewrite drops)?
pub fn has_comments(text: &str) -> bool {
    let b = text.as_bytes();
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        match b[i] {
            b'\\' if in_str => i += 1,
            b'"' => in_str = !in_str,
            b'/' if !in_str && matches!(b.get(i + 1), Some(b'/' | b'*')) => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// The graphs `graph` names (subgraphs, a shared light graph), found in the open sessions' edits
/// first and the index of files after, and the hand-written light modules it names.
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
            match &dep {
                Dependency::Graph(p) if skip != Some(p.as_str()) => {
                    if let Some(g) = env.files.get(p) {
                        store.insert(p, (**g).clone());
                    }
                }
                Dependency::LightModule(p) => {
                    if let Some(m) = env.light_modules.get(p) {
                        store.insert_light_module(m.clone());
                    }
                }
                Dependency::Graph(_) => {}
            }
        }
    }
}

/// The graphs being edited and what the canvas shows (see [`graph`](crate::graph)). A Bevy resource;
/// the tests use it directly through [`GraphEditor::apply`].
#[derive(bevy::prelude::Resource)]
pub struct GraphEditor {
    sessions: BTreeMap<String, Session>,
    current: Option<String>,
    /// Grows with every change of any session or of which one is current.
    pub generation: u64,
    /// What the last command did.
    pub last: Option<Outcome>,
    /// Why the last `Open` failed.
    pub error: Option<String>,
    /// What the last Convert to code or Publish as node wrote.
    pub exports: Option<Exports>,
    /// Structural edits wait this long (seconds, editor clock) after the last change before they
    /// reach the running material (proposal §9.1 answer 15: 150 to 200 ms).
    pub debounce_secs: f32,
    /// "Pause compile": nothing structural reaches the material while it is on (the graph still
    /// compiles, so the Problems list and the badges follow).
    pub paused: bool,
    /// The editor's clock in seconds (the app advances it; a test sets it).
    pub clock: f32,
    /// What the last `Copy` or `Cut` put on the clipboard (the app writes it to the system's).
    pub copied: Option<String>,
    /// Text a `Paste` without text reads, when the app has no system clipboard to ask.
    pub clipboard: String,
    /// The typed hosts the app registered (`PostProcessMaterial`s, `ParticleModule`s): a post or
    /// particle graph that names one gets what the host offers declared when it is opened, so the
    /// palette lists it (proposal §3.4). Mirrored from `GraphHosts` by the app's system.
    pub hosts: Vec<prism_nodes::HostSchema>,
}

/// The default debounce of structural edits (seconds).
pub const DEBOUNCE_SECS: f32 = 0.175;

impl Default for GraphEditor {
    fn default() -> Self {
        Self {
            sessions: BTreeMap::new(),
            current: None,
            generation: 0,
            last: None,
            error: None,
            exports: None,
            debounce_secs: DEBOUNCE_SECS,
            paused: false,
            clock: 0.0,
            copied: None,
            clipboard: String::new(),
            hosts: Vec::new(),
        }
    }
}

impl GraphEditor {
    /// The host a post or particle graph names, if the app registered it.
    pub fn host_of(&self, graph: &Graph) -> Option<&prism_nodes::HostSchema> {
        let kind = match graph.kind {
            Kind::Post => prism_nodes::HostKind::Post,
            Kind::Particle { .. } => prism_nodes::HostKind::Particle,
            _ => return None,
        };
        let name = graph.host.as_deref()?;
        self.hosts.iter().find(|h| h.kind == kind && h.name == name)
    }

    /// The history of the open graph at `path`: the labels and the position.
    pub fn history_view(&self, path: &str) -> crate::undo::HistoryView {
        self.sessions
            .get(path)
            .map(|s| {
                let (labels, applied) = s.history_labels();
                crate::undo::HistoryView { labels, applied }
            })
            .unwrap_or_default()
    }

    /// The asset path of the graph the canvas shows.
    pub fn current_path(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// The session that is current.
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
    pub fn open(&mut self, path: &str, mut graph: Graph, env: &EditEnv) {
        // A hosted post or particle graph declares what its host offers (the fields it reads, the
        // layout's attributes): the baseline of the session, so opening alone is not an edit.
        if let Some(h) = self.host_of(&graph) {
            h.fill(&mut graph);
        }
        let mut s = Session::new(path, graph);
        s.recompile(env);
        self.sessions.insert(path.to_string(), s);
        self.current = Some(path.to_string());
        self.generation += 1;
    }

    /// Opens `graph` as `path` **read-only**: it is not compiled (it is not a shader), it has no
    /// file, and [`apply`](Self::apply) rejects every command but the ones that move the
    /// selection. The Dependencies page draws the GPU graph through this, with the same canvas
    /// the shader graphs use.
    pub fn open_read_only(&mut self, path: &str, graph: Graph) {
        let mut s = Session::new(path, graph);
        s.read_only = true;
        s.ok = true;
        s.has_file = true;
        self.sessions.insert(path.to_string(), s);
        self.current = Some(path.to_string());
        self.generation += 1;
    }

    /// Reads `text` as the graph `path` (a file that exists) and opens it.
    pub fn open_text(&mut self, path: &str, text: &str, env: &EditEnv) -> Result<(), String> {
        match parse(text) {
            Ok(g) => {
                self.open(path, g, env);
                if let Some(s) = self.sessions.get_mut(path) {
                    s.has_file = true;
                    s.comments_in_file = has_comments(text);
                }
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

    /// Saves the current graph: `write(path, text)` is given the canonical text and the path (the
    /// graph's own, or `as_path`). A graph saved under a new path becomes a new session (a copy,
    /// compiled, shown); the old one stays open. Afterwards the graph is not dirty, and the
    /// session's [`notice`](Session::notice) says what happened (once: a file that had comments
    /// says they were dropped).
    pub fn save(
        &mut self,
        as_path: Option<&str>,
        env: &EditEnv,
        write: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<Saved, String> {
        let Some(s) = self.current_mut() else {
            return Err("there is no graph to save".into());
        };
        let text = s.canonical_text();
        let path = as_path.map_or_else(|| s.path.clone(), str::to_string);
        write(&path, &text)?;
        let dropped = s.comments_in_file && as_path.is_none_or(|p| p == s.path);
        if as_path.is_none_or(|p| p == s.path) {
            s.mark_saved();
            s.comments_in_file = false;
            s.notice = Some(if dropped {
                format!(
                    "Saved {path}. The comments (`//`) of the file were dropped: the graph is \
                     written in canonical form; use the sticky notes (`comments:`) instead"
                )
            } else {
                format!("Saved {path}")
            });
        } else {
            let graph = s.graph.clone();
            let mut copy = Session::new(&path, graph);
            copy.recompile(env);
            copy.mark_saved();
            copy.notice = Some(format!("Saved as {path}"));
            self.sessions.insert(path.clone(), copy);
            self.current = Some(path.clone());
        }
        self.generation += 1;
        Ok(Saved {
            path,
            text,
            dropped_comments: dropped,
        })
    }

    /// **Convert to code** of the current graph (`prism_nodes::export`): the files to write, next
    /// to the graph (`materials/rock.pgraph` gives `materials/<name>.wesl` and `.rs`). `write`
    /// is called once per file. The session's notice says what was written, or why nothing was
    /// (a graph with an error exports nothing).
    pub fn export(
        &mut self,
        name: Option<&str>,
        env: &EditEnv,
        write: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<Exports, String> {
        let Some(s) = self.current_mut() else {
            return Err("there is no graph to convert".into());
        };
        let options = prism_nodes::ExportOptions {
            path: s.path.clone(),
            name: name.map(str::to_string),
            store: s.store(env),
        };
        let folder = s.path.rfind('/').map_or("", |i| &s.path[..=i]).to_string();
        let result = prism_nodes::export(&s.graph, &env.library, &options);
        let out = match result {
            Ok(e) => {
                let files = vec![
                    (format!("{folder}{}", e.wesl_file), e.wesl),
                    (format!("{folder}{}", e.rust_file), e.rust),
                ];
                for (p, t) in &files {
                    write(p, t)?;
                }
                let summary = format!(
                    "Converted to code: {} and {} (they no longer follow the graph)",
                    files[0].0, files[1].0
                );
                Ok(Exports { files, summary })
            }
            Err(d) => Err(first_error(&d)),
        };
        s.notice = Some(match &out {
            Ok(e) => e.summary.clone(),
            Err(e) => format!("Convert to code failed: {e}"),
        });
        self.generation += 1;
        out
    }

    /// **Publish as node** of the current graph, which must be a subgraph: the annotated WESL
    /// under `root` (default `nodes`).
    pub fn publish(
        &mut self,
        root: Option<&str>,
        env: &EditEnv,
        write: &mut dyn FnMut(&str, &str) -> Result<(), String>,
    ) -> Result<Exports, String> {
        let Some(s) = self.current_mut() else {
            return Err("there is no graph to publish".into());
        };
        let options = prism_nodes::ExportOptions {
            path: s.path.clone(),
            name: None,
            store: s.store(env),
        };
        let out = match prism_nodes::publish_node(&s.graph, &env.library, &options) {
            Ok(p) => {
                let root = root.unwrap_or("nodes").trim_end_matches('/');
                let path = format!("{root}/{}", p.file);
                write(&path, &p.wesl)?;
                Ok(Exports {
                    summary: format!(
                        "Published `{}` as a node: {path} (rescan the node roots to list it)",
                        p.function
                    ),
                    files: vec![(path, p.wesl)],
                })
            }
            Err(d) => Err(first_error(&d)),
        };
        s.notice = Some(match &out {
            Ok(e) => e.summary.clone(),
            Err(e) => format!("Publish as node failed: {e}"),
        });
        self.generation += 1;
        out
    }

    /// Runs one command on the current graph.
    pub fn apply(&mut self, cmd: NodesPanelCommand, env: &EditEnv) -> Outcome {
        use NodesPanelCommand as C;
        if self.current().is_some_and(|s| s.read_only)
            && !matches!(
                cmd,
                C::Select { .. }
                    | C::SelectWires { .. }
                    | C::SelectAll
                    | C::ClearSelection
                    | C::SelectGroup { .. }
                    | C::SelectComment { .. }
            )
        {
            let out = Outcome::Rejected("this graph is read-only".into());
            self.last = Some(out.clone());
            return out;
        }
        let before = self.current().map(|s| s.compiles);
        if let Some(s) = self.current_mut() {
            s.cur_label = command_label(&cmd, &s.graph);
        }
        let out = self.apply_inner(cmd, env);
        let clock = self.clock;
        if let Some(s) = self.current_mut()
            && Some(s.compiles) != before
        {
            // A change that compiled something starts the debounce again.
            s.changed_at = clock;
        }
        self.generation += 1;
        if let Outcome::Copied(t) = &out {
            self.copied = Some(t.clone());
        }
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
            C::New { path } => {
                let mut g = Graph::new(&prism_nodes::default_name(&path), Kind::Surface);
                g.nodes
                    .push(prism_nodes::Node::new("out", Op::SurfaceOutput).at(400.0, 0.0));
                self.open(&path, g, env);
                Outcome::Done
            }
            // Written by the app's save system (it owns the file store): see `GraphEditor::save`.
            C::FillFromHost => {
                let Some(host) = self.current().and_then(|s| self.host_of(&s.graph)).cloned()
                else {
                    return Outcome::Rejected(
                        "the graph has no host registered (a `host:` that names a post effect or a particle module the app registered)".into(),
                    );
                };
                let Some(s) = self.current_mut() else {
                    return Outcome::NoGraph;
                };
                let mut added = 0;
                s.edit(true, |g| {
                    added = host.fill(g);
                    added > 0
                });
                if added == 0 {
                    s.notice = Some(format!(
                        "`{}` offers nothing the graph does not have",
                        host.name
                    ));
                    return Outcome::Done;
                }
                s.recompile(env);
                s.notice = Some(format!(
                    "Filled {added} from `{}`: the fields of {}",
                    host.name, host.type_path
                ));
                Outcome::Done
            }
            C::Save | C::SaveAs { .. } => Outcome::Done,
            // Written by the app's export system too: see `GraphEditor::export` and `publish`.
            C::ConvertToCode { .. } | C::PublishAsNode { .. } => Outcome::Done,
            C::SetPaused { paused } => {
                self.paused = paused;
                Outcome::Done
            }
            C::FlushCompile => {
                if let Some(s) = self.current_mut() {
                    s.flush = true;
                }
                Outcome::Done
            }
            C::Paste { text: None, at } => {
                let text = self.clipboard.clone();
                match self.current_mut() {
                    Some(s) => Self::on_session(
                        s,
                        C::Paste {
                            text: Some(text),
                            at,
                        },
                        env,
                    ),
                    None => Outcome::NoGraph,
                }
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
                // `lit:0.5`, `lit:1,0,0`, `lit:#ff8800`, `lit:*`: what the quick-add makes of a
                // typed query (the entry of the kind, with the typed value).
                let typed_item;
                let item = match key.strip_prefix("lit:") {
                    Some(text) => {
                        let Some(t) = prism_nodes::quick::typed_entry(text) else {
                            return Outcome::Rejected(format!("`{text}` is not a number"));
                        };
                        let base = match &t.op {
                            Op::Const(Lit::F32(_)) => "const:Float".to_string(),
                            Op::Const(Lit::Vec(v)) => format!("const:Vec{}", v.len()),
                            Op::Const(_) => "const:Color".to_string(),
                            other => format!("op:{}", other.name()),
                        };
                        let Some(base) = items.iter().find(|i| i.key == base) else {
                            return Outcome::Rejected(format!("the palette has no node `{base}`"));
                        };
                        typed_item = PaletteItem {
                            item: edit::Item::Op(t.op),
                            label: t.label,
                            ..base.clone()
                        };
                        &typed_item
                    }
                    None => {
                        let Some(item) = items.iter().find(|i| i.key == key) else {
                            return Outcome::Rejected(format!("the palette has no node `{key}`"));
                        };
                        item
                    }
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
                Self::delete(s, &nodes, &wires, env);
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
            C::UndoTo { applied } => {
                let (labels, now) = s.history_labels();
                let want = applied.min(labels.len());
                if want == now {
                    return Outcome::Done;
                }
                for _ in 0..want.abs_diff(now) {
                    let cur = s.graph.clone();
                    let step = if want < now {
                        s.history.undo(&cur)
                    } else {
                        s.history.redo(&cur)
                    };
                    match step {
                        Some(g) => s.graph = g,
                        None => break,
                    }
                }
                s.revision += 1;
                s.prune_selection();
                s.recompile(env);
                Outcome::Done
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
                    s.selection = Selection::of_nodes(nodes.into_iter().collect());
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
                        wires: wires.into_iter().collect(),
                        ..Selection::default()
                    };
                }
                s.revision += 1;
                Outcome::Done
            }
            C::SelectAll => {
                s.selection =
                    Selection::of_nodes(s.graph.nodes.iter().map(|n| n.id.clone()).collect());
                s.revision += 1;
                Outcome::Done
            }
            C::ClearSelection => {
                s.selection = Selection::default();
                s.revision += 1;
                Outcome::Done
            }

            C::SetLabel { node, label } => {
                if s.graph.node(&node).is_none() {
                    return Outcome::Rejected(format!("the graph has no node `{node}`"));
                }
                let label = label.filter(|l| !l.trim().is_empty());
                let changed = s.edit(true, |g| {
                    let Some(n) = g.nodes.iter_mut().find(|n| n.id == node) else {
                        return false;
                    };
                    let c = n.label != label;
                    n.label = label;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::SetOp { node, op } => {
                let Some(n) = s.graph.node(&node) else {
                    return Outcome::Rejected(format!("the graph has no node `{node}`"));
                };
                if std::mem::discriminant(&n.op) != std::mem::discriminant(&op) {
                    return Outcome::Rejected(format!(
                        "`{node}` is a `{}`: its op can only be replaced by another `{}`",
                        n.op.name(),
                        n.op.name()
                    ));
                }
                if let Op::Swizzle(mask) = &op
                    && let Err(e) = valid_swizzle(mask)
                {
                    return Outcome::Rejected(e);
                }
                if let Op::StaticSwitch(cond) = &op
                    && cond.trim().is_empty()
                {
                    return Outcome::Rejected("a static switch needs a condition".into());
                }
                let changed = s.edit(true, |g| {
                    let Some(n) = g.nodes.iter_mut().find(|n| n.id == node) else {
                        return false;
                    };
                    let c = n.op != op;
                    n.op = op;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::Promote { node, port } => {
                let mut result = Err(String::new());
                let changed = s.edit(true, |g| {
                    result = edit::promote(g, &node, port.as_deref());
                    result.is_ok()
                });
                match result {
                    Ok(name) if changed => {
                        s.recompile(env);
                        Outcome::Added(name)
                    }
                    Ok(_) => Outcome::Done,
                    Err(e) => Outcome::Rejected(e),
                }
            }
            C::AddProperty { property } => {
                if let Err(e) = edit::valid_property_name(property.name()) {
                    return Outcome::Rejected(e);
                }
                if s.graph.property(property.name()).is_some() {
                    return Outcome::Rejected(format!(
                        "the graph already has a property `{}`",
                        property.name()
                    ));
                }
                let name = property.name().to_string();
                s.edit(true, |g| {
                    g.properties.push(*property);
                    true
                });
                s.recompile(env);
                Outcome::Added(name)
            }
            C::RemoveProperty { name } => {
                if s.graph.property(&name).is_none() {
                    return Outcome::Rejected(format!("the graph has no property `{name}`"));
                }
                s.edit(true, |g| {
                    g.properties.retain(|p| p.name() != name);
                    true
                });
                s.recompile(env);
                Outcome::Done
            }
            C::RenameProperty { from, to } => {
                let mut result = Ok(());
                let changed = s.edit(true, |g| {
                    result = edit::rename_property(g, &from, &to);
                    result.is_ok() && from != to
                });
                match result {
                    Ok(()) => {
                        if changed {
                            s.recompile(env);
                        }
                        Outcome::Done
                    }
                    Err(e) => Outcome::Rejected(e),
                }
            }
            C::SetProperty {
                name,
                property,
                is_final,
            } => {
                let Some(i) = s.graph.properties.iter().position(|p| p.name() == name) else {
                    return Outcome::Rejected(format!("the graph has no property `{name}`"));
                };
                if property.name() != name {
                    return Outcome::Rejected(
                        "`SetProperty` keeps the name: use `RenameProperty`".into(),
                    );
                }
                let changed = s.edit(is_final, |g| {
                    let c = g.properties[i] != *property;
                    g.properties[i] = *property;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::SetSettings { settings, is_final } => {
                let changed = s.edit(is_final, |g| {
                    let c = g.settings != *settings;
                    g.settings = *settings;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::SetNormalSpace { space } => {
                let changed = s.edit(true, |g| {
                    let c = g.settings.normal_space != space;
                    g.settings.normal_space = space;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::SetKind { kind } => {
                if std::mem::discriminant(&s.graph.kind) != std::mem::discriminant(&*kind) {
                    return Outcome::Rejected(
                        "`SetKind` edits the ports of the same kind of graph".into(),
                    );
                }
                let changed = s.edit(true, |g| {
                    let c = g.kind != *kind;
                    g.kind = *kind;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::SetName { name } => {
                if let Err(e) = edit::valid_property_name(&name) {
                    return Outcome::Rejected(e.replace("a valid name", "a valid graph name"));
                }
                let changed = s.edit(true, |g| {
                    let c = g.name != name;
                    g.name = name;
                    c
                });
                if changed {
                    s.recompile(env);
                }
                Outcome::Done
            }
            C::Copy | C::Cut => {
                let ids = s.selection.nodes.clone();
                let Some(text) = fragment::copy_fragment(&s.graph, &ids) else {
                    return Outcome::Rejected(
                        "nothing to copy: select nodes (outputs are not copied)".into(),
                    );
                };
                if matches!(cmd, C::Cut) {
                    let gone: Vec<String> = ids
                        .into_iter()
                        .filter(|id| s.graph.node(id).is_some_and(|n| !n.op.is_output()))
                        .collect();
                    Self::delete(s, &gone, &[], env);
                }
                Outcome::Copied(text)
            }
            C::Paste { text, at } => {
                let Some(text) = text else {
                    return Outcome::Rejected("there is nothing to paste".into());
                };
                let frag = match fragment::read_fragment(&text) {
                    Ok(f) => f,
                    Err(e) => return Outcome::Rejected(e),
                };
                let at = at.unwrap_or_else(|| s.paste_point());
                let mut pasted = fragment::Pasted::default();
                s.edit(true, |g| {
                    pasted = fragment::paste_fragment(g, &frag, at);
                    true
                });
                s.selection = Selection::of_nodes(pasted.ids.iter().cloned().collect());
                s.recompile(env);
                Outcome::Pasted(pasted.ids)
            }
            C::Duplicate => {
                let ids = s.selection.nodes.clone();
                let Some(text) = fragment::copy_fragment(&s.graph, &ids) else {
                    return Outcome::Rejected("nothing to duplicate: select nodes".into());
                };
                let Ok(frag) = fragment::read_fragment(&text) else {
                    return Outcome::Rejected("the selection did not copy".into());
                };
                let top_left = ids
                    .iter()
                    .filter_map(|i| s.graph.node(i))
                    .filter(|n| !n.op.is_output())
                    .fold((f32::MAX, f32::MAX), |m, n| {
                        (m.0.min(n.at.0), m.1.min(n.at.1))
                    });
                let at = (top_left.0 + 24.0, top_left.1 + 24.0);
                let mut pasted = fragment::Pasted::default();
                s.edit(true, |g| {
                    pasted = fragment::paste_fragment(g, &frag, at);
                    true
                });
                s.selection = Selection::of_nodes(pasted.ids.iter().cloned().collect());
                s.recompile(env);
                Outcome::Pasted(pasted.ids)
            }
            C::SetGroup {
                index,
                title,
                color,
            } => {
                if index >= s.graph.groups.len() {
                    return Outcome::Rejected(format!("there is no group {index}"));
                }
                if let Some(Some(c)) = &color
                    && edit::parse_hex_color(c).is_none()
                {
                    return Outcome::Rejected(format!("`{c}` is not a color like `#5b8def`"));
                }
                s.edit(true, |g| {
                    let gr = &mut g.groups[index];
                    let mut c = false;
                    if let Some(t) = &title {
                        c |= gr.title != *t;
                        gr.title = t.clone();
                    }
                    if let Some(col) = &color {
                        c |= gr.color != *col;
                        gr.color = col.clone();
                    }
                    c
                });
                Outcome::Done
            }
            C::SetGroupMembers { index, add, remove } => {
                if index >= s.graph.groups.len() {
                    return Outcome::Rejected(format!("there is no group {index}"));
                }
                let known = |g: &Graph, id: &String| g.node(id).is_some();
                let add: Vec<String> = add.into_iter().filter(|n| known(&s.graph, n)).collect();
                let changed = s.edit(true, |g| {
                    let mut c = false;
                    for gr in g.groups.iter_mut() {
                        let before = gr.nodes.len();
                        gr.nodes.retain(|n| !add.contains(n));
                        c |= gr.nodes.len() != before;
                    }
                    let gr = &mut g.groups[index];
                    let before = gr.nodes.len();
                    gr.nodes.retain(|n| !remove.contains(n));
                    c |= gr.nodes.len() != before;
                    for n in &add {
                        if !gr.nodes.contains(n) {
                            gr.nodes.push(n.clone());
                            c = true;
                        }
                    }
                    if c {
                        g.groups.retain(|x| !x.nodes.is_empty());
                    }
                    c
                });
                if changed && s.selection.group.is_some_and(|i| i >= s.graph.groups.len()) {
                    s.selection.group = None;
                }
                Outcome::Done
            }
            C::SetMute { nodes, mute } => {
                if s.graph.nodes.is_empty() {
                    return Outcome::Done;
                }
                let mut ids: Vec<String> = Vec::new();
                let mut refused: Option<String> = None;
                for id in nodes {
                    if s.graph.node(&id).is_none() {
                        continue;
                    }
                    if mute && let Err(why) = s.can_mute(&id, env) {
                        refused.get_or_insert(format!("`{id}` can't be muted: {why}"));
                        continue;
                    }
                    ids.push(id);
                }
                let changed = s.edit(true, |g| {
                    let mut c = false;
                    for n in g.nodes.iter_mut().filter(|n| ids.contains(&n.id)) {
                        c |= n.mute != mute;
                        n.mute = mute;
                    }
                    c
                });
                if changed {
                    s.recompile(env);
                }
                match (changed, refused) {
                    (false, Some(why)) => {
                        s.notice = Some(why.clone());
                        Outcome::Rejected(why)
                    }
                    (_, Some(why)) => {
                        s.notice = Some(why);
                        Outcome::Done
                    }
                    _ => Outcome::Done,
                }
            }
            C::Tidy {
                selection_only,
                sizes,
            } => {
                use prism_nodes::edit::layout;
                let store = s.store(env);
                let sizes: BTreeMap<String, (f32, f32)> = sizes.into_iter().collect();
                let sel = selection_only.then(|| s.selection.nodes.clone());
                let moves = {
                    let g = &s.graph;
                    let size = |n: &prism_nodes::Node| {
                        sizes.get(&n.id).copied().unwrap_or_else(|| {
                            layout::estimate_size(g, n, &env.library, &store, true)
                        })
                    };
                    layout::tidy(g, sel.as_ref(), &size, &layout::TidyOptions::default())
                };
                if moves.is_empty() {
                    return Outcome::Done;
                }
                s.cur_label = format!(
                    "{} {}",
                    if selection_only {
                        "Tidy selection:"
                    } else {
                        "Tidy"
                    },
                    count_of(moves.len(), "node")
                );
                s.edit(true, |g| {
                    layout::apply(g, &moves);
                    true
                });
                Outcome::Done
            }
            C::Straighten { sizes } => {
                use prism_nodes::edit::layout;
                let store = s.store(env);
                let sizes: BTreeMap<String, (f32, f32)> = sizes.into_iter().collect();
                let sel = s.selection.nodes.clone();
                let moves = {
                    let g = &s.graph;
                    let size = |n: &prism_nodes::Node| {
                        sizes.get(&n.id).copied().unwrap_or_else(|| {
                            layout::estimate_size(g, n, &env.library, &store, true)
                        })
                    };
                    // The row of a port is its place among the node's visible ports.
                    let port_y = |n: &prism_nodes::Node, port: &str, input: bool| {
                        const HEADER: f32 = 28.0;
                        const TOP_PAD: f32 = 4.0;
                        const ROW: f32 = 24.0;
                        let row = if input {
                            input_ports(g, n, &env.library, &store)
                                .iter()
                                .filter(|p| !p.hidden)
                                .position(|p| p.name == port)
                        } else {
                            output_ports(g, n, &env.library, &store, &s.types)
                                .iter()
                                .position(|o| port.is_empty() || o.name == port)
                        };
                        HEADER + TOP_PAD + (row.unwrap_or(0) as f32 + 0.5) * ROW
                    };
                    layout::straighten(g, &sel, &size, &port_y)
                };
                if moves.is_empty() {
                    return Outcome::Done;
                }
                s.cur_label = format!("Straighten {}", count_of(moves.len(), "node"));
                s.edit(true, |g| {
                    layout::apply(g, &moves);
                    true
                });
                Outcome::Done
            }
            C::Ungroup { index } => {
                if index >= s.graph.groups.len() {
                    return Outcome::Rejected(format!("there is no group {index}"));
                }
                s.edit(true, |g| {
                    g.groups.remove(index);
                    true
                });
                s.selection.group = None;
                Outcome::Done
            }
            C::AddComment { at, size, text } => {
                let n = s.graph.comments.len();
                s.edit(true, |g| {
                    g.comments.push(Comment {
                        text,
                        at,
                        size: (size.0.max(80.0), size.1.max(40.0)),
                    });
                    true
                });
                s.selection = Selection {
                    comment: Some(n),
                    ..Selection::default()
                };
                Outcome::Done
            }
            C::SetComment {
                index,
                text,
                at,
                size,
                is_final,
            } => {
                if index >= s.graph.comments.len() {
                    return Outcome::Rejected(format!("there is no comment {index}"));
                }
                s.edit(is_final, |g| {
                    let c = &mut g.comments[index];
                    let mut any = false;
                    if let Some(t) = &text {
                        any |= c.text != *t;
                        c.text = t.clone();
                    }
                    if let Some(a) = at
                        && a.0.is_finite()
                        && a.1.is_finite()
                    {
                        any |= c.at != a;
                        c.at = a;
                    }
                    if let Some(sz) = size
                        && sz.0.is_finite()
                        && sz.1.is_finite()
                    {
                        let sz = (sz.0.max(80.0), sz.1.max(40.0));
                        any |= c.size != sz;
                        c.size = sz;
                    }
                    any
                });
                Outcome::Done
            }
            C::DeleteComment { index } => {
                if index >= s.graph.comments.len() {
                    return Outcome::Rejected(format!("there is no comment {index}"));
                }
                s.edit(true, |g| {
                    g.comments.remove(index);
                    true
                });
                s.selection.comment = None;
                Outcome::Done
            }
            C::SelectGroup { index } => {
                s.selection = Selection {
                    group: index.filter(|i| *i < s.graph.groups.len()),
                    ..Selection::default()
                };
                s.revision += 1;
                Outcome::Done
            }
            C::SelectComment { index } => {
                s.selection = Selection {
                    comment: index.filter(|i| *i < s.graph.comments.len()),
                    ..Selection::default()
                };
                s.revision += 1;
                Outcome::Done
            }
            C::InsertReroute { to, at } => {
                let mut result = Err(String::new());
                s.edit(true, |g| {
                    result = edit::insert_reroute(g, &to.node, &to.port, at);
                    result.is_ok()
                });
                match result {
                    Ok(id) => {
                        s.selection = Selection::of_nodes([id.clone()].into());
                        s.recompile(env);
                        Outcome::Added(id)
                    }
                    Err(e) => Outcome::Rejected(e),
                }
            }
            C::RouteThroughCustom { node } => {
                let store = s.store(env);
                match route_through_custom(&s.graph, &env.library, &store, &node) {
                    Ok(fixed) => {
                        s.edit(true, |g| {
                            *g = fixed;
                            true
                        });
                        s.recompile(env);
                        Outcome::Done
                    }
                    Err(e) => Outcome::Rejected(e.to_string()),
                }
            }
            C::Open { .. }
            | C::OpenGraph { .. }
            | C::Show { .. }
            | C::Close { .. }
            | C::New { .. }
            | C::Save
            | C::SaveAs { .. }
            | C::FillFromHost
            | C::ConvertToCode { .. }
            | C::PublishAsNode { .. }
            | C::SetPaused { .. }
            | C::FlushCompile => {
                unreachable!("handled by the editor")
            }
        }
    }

    /// Deletes nodes (with the wires that read them) and wires, as one step.
    fn delete(s: &mut Session, nodes: &[String], wires: &[Target], env: &EditEnv) {
        let changed = s.edit(true, |g| {
            let mut any = false;
            for t in wires {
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
            s.selection.group = None;
            s.prune_selection();
            s.recompile(env);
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
    /// Where a paste without a position lands: to the right of the selection, or of the graph.
    pub fn paste_point(&self) -> (f32, f32) {
        let pick: Vec<&prism_nodes::Node> = if self.selection.nodes.is_empty() {
            self.graph.nodes.iter().collect()
        } else {
            self.selection
                .nodes
                .iter()
                .filter_map(|i| self.graph.node(i))
                .collect()
        };
        if pick.is_empty() {
            return (0.0, 0.0);
        }
        let right = pick.iter().map(|n| n.at.0).fold(f32::MIN, f32::max) + 240.0;
        let top = pick.iter().map(|n| n.at.1).fold(f32::MAX, f32::min);
        (right, top)
    }

    /// The type of the output `src` names, when it is known.
    pub fn source_type(&self, src: &Source, env: &EditEnv) -> Option<Ty> {
        self.outputs(&src.node, env)
            .into_iter()
            .find(|o| o.name == src.port)
            .and_then(|o| o.ty)
    }
}

/// A swizzle mask: one to four of `xyzw` or of `rgba` (not mixed).
pub fn valid_swizzle(mask: &str) -> Result<(), String> {
    let ok =
        |set: &str| !mask.is_empty() && mask.len() <= 4 && mask.chars().all(|c| set.contains(c));
    if ok("xyzw") || ok("rgba") {
        Ok(())
    } else {
        Err(format!(
            "`{mask}` is not a swizzle: one to four of `xyzw` (or of `rgba`), not mixed"
        ))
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

/// The first error of a failed export, for one line of text.
fn first_error(diags: &[GraphDiagnostic]) -> String {
    diags
        .iter()
        .find(|d| d.is_error())
        .or(diags.first())
        .map_or_else(
            || "the graph does not compile".into(),
            |d| d.message.clone(),
        )
}
