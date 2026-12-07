//! The shader graph editor's model and its systems (session G5, proposal §4.1).
//!
//! | Piece | Role |
//! |---|---|
//! | [`GraphEditor`] | the graphs being edited: the graph, its history, the selection, the types of the wires and the diagnostics of the last compile |
//! | [`NodesPanelCommand`] | the one way to change them (the canvas and the tests send the same messages) |
//! | [`PgraphIndex`] | the `.pgraph` files under the asset roots, parsed (the Nodes tab's list, the subgraphs of the palette) |
//! | `ApplyGraph` ([`apply_graph`]) | puts a compile into the app: replaces the graph's `Shader` and records the source map, so the pipelines rebuild only when the generated text changed |
//!
//! Nothing here needs a window or a UI: `tests/graph_editor.rs` builds a material from scratch with
//! commands, undoes and redoes it and checks the shader.

mod code;
mod controls;
mod editor;
pub mod preview;
mod problems;
mod properties;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::AssetPath;
use bevy::asset::io::AssetSourceId;
use bevy::ecs::message::MessageCursor;
use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use bevy::tasks::futures_lite::StreamExt;
use prism_asset::dynamic::DynamicSurfaceMaterial;
use prism_asset::save::{FileStore, SavedHashes, text_hash};
use prism_asset::{
    GraphRegistry, GraphSeed, MatSaveStore, MatStore, NodeLibrary, reseed_material, swap_materials,
};
use prism_nodes::store::light_module;
use prism_nodes::{Dependency, Graph, LightModule, dependencies, parse};

pub use code::{CodeLine, CodeView, code_view, merge_classes, merged_with};
pub use controls::{
    Control, ControlKind, ControlTarget, ControlValue, GROUP_COLORS, Pickers, control_command,
    control_command_with, control_type, current_control, node_controls, panel_command,
    panel_control,
};
use editor::compile_graph;
pub use editor::{
    DEBOUNCE_SECS, EditEnv, Exports, GraphEditor, NodesPanelCommand, Outcome, Pending, Saved,
    Selection, Session, Source, Target, WireRef, has_comments, valid_swizzle, wires_of,
};
pub use preview::{
    ATLAS_LAYER, DEFAULT_CAP, GraphPreviews, MAX_TILES, MainPrefs, NodeLook, NodeOpts, NodeSlot,
    OVER_BUDGET, PreviewCommand, PreviewStats, ThumbShape, ThumbSize, ThumbStatus, WhyKind,
    default_shape, eye_default, light_dir, why_short,
};
pub use problems::{Fix, Problem, ProblemSource, counts, problems};
pub use properties::{
    BLENDS, CULLS, MODELS, NORMAL_SPACES, PortList, PropertyPart, RENDER_METHODS, SettingsPart,
    VARIANT_TYPES, blend_index, default_control, edit_property, edit_settings, format_named_types,
    model_index, parse_named_types,
};

/// One `.pgraph` under the asset roots.
#[derive(Clone, Debug)]
pub struct PgraphFile {
    /// The asset path (`materials/moss_stone.pgraph`).
    pub path: String,
    /// The graph, when the file parses.
    pub graph: Option<Arc<Graph>>,
    /// Why it does not.
    pub error: Option<String>,
}

/// The `.pgraph` files under the asset roots, read and parsed by a task at startup and again on
/// [`RescanPgraph`].
#[derive(Resource, Default)]
pub struct PgraphIndex {
    /// The files, sorted by path.
    pub files: Vec<PgraphFile>,
    /// The hand-written light modules (`.wesl` files that declare `light()` or `ambient()`): what
    /// `model: Custom` with `light: Wesl(path)` forwards to (prism-c9z.59).
    pub light_modules: BTreeMap<String, LightModule>,
    /// Grows every time a scan arrives.
    pub generation: u64,
    /// A scan is running.
    pub scanning: bool,
    slot: Roots,
}

impl PgraphIndex {
    /// The file `path`.
    pub fn get(&self, path: &str) -> Option<&PgraphFile> {
        self.files.iter().find(|f| f.path == path)
    }

    /// The parsed graphs by path (what a compile may name).
    pub fn graphs(&self) -> BTreeMap<String, Arc<Graph>> {
        self.files
            .iter()
            .filter_map(|f| Some((f.path.clone(), f.graph.clone()?)))
            .collect()
    }
}

/// Asks for the asset folders to be scanned for `.pgraph` files again (a file created after
/// startup).
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct RescanPgraph;

/// The files `Open` is reading.
#[derive(Resource, Default, Clone)]
struct OpenQueue(Arc<Mutex<Vec<Opened>>>);

/// A file `Open` read: its path and its text, or why it could not be read.
type Opened = (String, Result<String, String>);

/// What a scan found: the graphs and the light modules.
type Found = (Vec<PgraphFile>, BTreeMap<String, LightModule>);

type Roots = Arc<Mutex<Option<Found>>>;

fn scan_files(server: AssetServer, out: Roots) {
    let Some(pool) = IoTaskPool::try_get() else {
        *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Found::default());
        return;
    };
    pool.spawn(async move {
        let Ok(source) = server.get_source(AssetSourceId::Default) else {
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Found::default());
            return;
        };
        let reader = source.reader();
        let mut stack: Vec<PathBuf> = vec![PathBuf::new()];
        let mut files: Vec<PathBuf> = Vec::new();
        let mut wesl: Vec<PathBuf> = Vec::new();
        while let Some(dir) = stack.pop() {
            let Ok(mut entries) = reader.read_directory(&dir).await else {
                continue;
            };
            while let Some(child) = entries.next().await {
                let name = child
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.starts_with('.') || name == "target" {
                    continue;
                }
                if matches!(reader.is_directory(&child).await, Ok(true)) {
                    stack.push(child);
                } else if name.ends_with(".pgraph") {
                    files.push(child);
                } else if name.ends_with(".wesl") {
                    wesl.push(child);
                }
            }
        }
        files.sort();
        let mut found = Vec::new();
        for f in files {
            let path = f.to_string_lossy().replace('\\', "/");
            let text = read_text(&server, &f).await;
            found.push(match text {
                Ok(t) => match parse(&t) {
                    Ok(g) => PgraphFile {
                        path,
                        graph: Some(Arc::new(g)),
                        error: None,
                    },
                    Err(e) => PgraphFile {
                        error: Some(e.diagnostic(&path, &t).to_string()),
                        path,
                        graph: None,
                    },
                },
                Err(e) => PgraphFile {
                    path,
                    graph: None,
                    error: Some(e),
                },
            });
        }
        // The hand-written light modules: a `.wesl` that declares `light()` or `ambient()`.
        wesl.sort();
        let mut modules = BTreeMap::new();
        for f in wesl {
            let path = f.to_string_lossy().replace('\\', "/");
            let Ok(text) = read_text(&server, &f).await else {
                continue;
            };
            if (text.contains("fn light") || text.contains("fn ambient"))
                && let Ok(m) = light_module(&path, &text)
                && (m.has_light || m.has_ambient)
            {
                modules.insert(path, m);
            }
        }
        *out.lock().unwrap_or_else(PoisonError::into_inner) = Some((found, modules));
    })
    .detach();
}

async fn read_text(server: &AssetServer, path: &Path) -> Result<String, String> {
    let source = server
        .get_source(AssetSourceId::Default)
        .map_err(|e| e.to_string())?;
    let mut r = source
        .reader()
        .read(path)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    r.read_to_end(&mut bytes)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))?;
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn startup_scan(server: Option<Res<AssetServer>>, mut index: ResMut<PgraphIndex>) {
    let Some(server) = server else { return };
    index.scanning = true;
    scan_files(server.clone(), index.slot.clone());
}

fn rescan(
    mut messages: MessageReader<RescanPgraph>,
    server: Option<Res<AssetServer>>,
    mut index: ResMut<PgraphIndex>,
) {
    let Some(server) = server else { return };
    if messages.read().count() > 0 && !index.scanning {
        index.scanning = true;
        scan_files(server.clone(), index.slot.clone());
    }
}

fn poll_scan(mut index: ResMut<PgraphIndex>) {
    if !index.scanning {
        return;
    }
    let done = index
        .slot
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some((files, modules)) = done {
        index.files = files;
        index.light_modules = modules;
        index.generation += 1;
        index.scanning = false;
    }
}

/// Which graphs `graph` reaches through its dependencies (subgraphs, a shared light graph), found
/// in the open sessions' edits first and the index of files after. `root` is the asset path of
/// `graph` itself (never read back as its own dependency).
/// The environment for compiling `graph` (at `root`): the subgraphs, shared light graphs and light
/// modules it names, from the open sessions first and the index otherwise. [`edit_env`] is this for
/// the open graph; opening a graph needs it for the graph being opened.
pub fn env_for(
    editor: &GraphEditor,
    index: &PgraphIndex,
    library: Option<&NodeLibrary>,
    root: &str,
    graph: &Graph,
) -> EditEnv {
    let library = library.map_or_else(Default::default, NodeLibrary::snapshot);
    let mut files = BTreeMap::new();
    let mut light_modules = BTreeMap::new();
    // Only what the graph names (and what those name, from the files): cloning every open graph
    // on every command would be the cost of a graph nobody asked for.
    let mut stack: Vec<Dependency> = dependencies(graph);
    while let Some(dep) = stack.pop() {
        let p = dep.path().to_string();
        match dep {
            Dependency::LightModule(_) => {
                if let Some(m) = index.light_modules.get(&p) {
                    light_modules.insert(p, m.clone());
                }
            }
            Dependency::Graph(_) => {
                if p == root || files.contains_key(&p) {
                    continue;
                }
                let g = match editor.session(&p) {
                    Some(s) => Some(Arc::new(s.graph.clone())),
                    None => index.get(&p).and_then(|f| f.graph.clone()),
                };
                if let Some(g) = g {
                    stack.extend(dependencies(&g));
                    files.insert(p, g);
                }
            }
        }
    }
    let subgraphs = index
        .files
        .iter()
        .filter_map(|f| {
            let g = f.graph.as_ref()?;
            matches!(g.kind, prism_nodes::Kind::Subgraph { .. })
                .then(|| (f.path.clone(), g.clone()))
        })
        .collect();
    EditEnv {
        library,
        files,
        subgraphs,
        light_modules,
    }
}

/// The environment a command runs in (and the canvas reads ports in): the library, and the files
/// the current graph names (an open graph's edits win over the file on disk).
pub fn edit_env(
    editor: &GraphEditor,
    index: &PgraphIndex,
    library: Option<&NodeLibrary>,
) -> EditEnv {
    match editor.current() {
        Some(cur) => env_for(editor, index, library, &cur.path, &cur.graph),
        None => env_for(
            editor,
            index,
            library,
            "",
            &Graph::new("", prism_nodes::Kind::Surface),
        ),
    }
}

/// How the app reaches the OS clipboard: the editor's copy and paste go through
/// `bevy_clipboard::Clipboard` (the OS clipboard with `bevy/system_clipboard`, which the
/// `inspector` feature turns on, else an in-process buffer). A test turns it off so that it never
/// touches the clipboard of the machine it runs on.
#[derive(Resource, Clone, Copy, Debug)]
pub struct GraphClipboard {
    /// Read and write `bevy_clipboard::Clipboard`; off: only the editor's own buffer.
    pub system: bool,
}

impl Default for GraphClipboard {
    fn default() -> Self {
        Self { system: true }
    }
}

/// Advances the editor's clock (the debounce counts on it).
fn tick_clock(time: Option<Res<Time<Real>>>, mut editor: ResMut<GraphEditor>) {
    if let Some(t) = time {
        editor.clock = t.elapsed_secs();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_commands(
    mut commands: MessageReader<NodesPanelCommand>,
    mut editor: ResMut<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    server: Option<Res<AssetServer>>,
    queue: Res<OpenQueue>,
    clip_mode: Res<GraphClipboard>,
    mut clipboard: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    for cmd in commands.read() {
        if let NodesPanelCommand::Open { path } = cmd {
            // Opening something that is open shows it.
            if editor.session(path).is_some() {
                let env = edit_env(&editor, &index, library.as_deref());
                editor.apply(NodesPanelCommand::Show { path: path.clone() }, &env);
                continue;
            }
            let (Some(server), Some(pool)) = (server.as_deref(), IoTaskPool::try_get()) else {
                editor.error = Some(format!("{path}: there is no asset server to read it"));
                continue;
            };
            let (server, path, queue) = (server.clone(), path.clone(), queue.0.clone());
            pool.spawn(async move {
                let text = read_text(&server, Path::new(&path)).await;
                queue
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((path, text));
            })
            .detach();
            continue;
        }
        // A paste with no text reads the clipboard now.
        if matches!(cmd, NodesPanelCommand::Paste { text: None, .. })
            && clip_mode.system
            && let Some(c) = clipboard.as_deref_mut()
            && let Some(Ok(t)) = c.fetch_text().poll_result()
        {
            editor.clipboard = t;
        }
        let env = edit_env(&editor, &index, library.as_deref());
        let out = editor.apply(cmd.clone(), &env);
        if let Outcome::Copied(text) = out {
            editor.clipboard = text.clone();
            if clip_mode.system
                && let Some(c) = clipboard.as_deref_mut()
                && let Err(e) = c.set_text(text)
            {
                warn!(
                    "graph editor: the OS clipboard did not take the copy ({e}); it stays in the editor"
                );
            }
        }
    }
}

fn poll_open(
    mut editor: ResMut<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    queue: Res<OpenQueue>,
) {
    let done: Vec<_> = std::mem::take(&mut *queue.0.lock().unwrap_or_else(PoisonError::into_inner));
    for (path, text) in done {
        match text {
            Ok(t) => {
                // The environment is the one of the graph being opened: the subgraphs it names,
                // not the ones of the graph that happens to be open now.
                let env = match prism_nodes::parse(&t) {
                    Ok(g) => env_for(&editor, &index, library.as_deref(), &path, &g),
                    Err(_) => edit_env(&editor, &index, library.as_deref()),
                };
                if let Err(e) = editor.open_text(&path, &t, &env) {
                    warn!("graph editor: {e}");
                }
            }
            Err(e) => {
                warn!("graph editor: {e}");
                editor.error = Some(e);
            }
        }
        editor.generation += 1;
    }
}

/// **Save** and **Save as** (the commands do nothing in the model: the file store belongs to the
/// app). The canonical text is written atomically through the [`MatSaveStore`], its hash goes
/// into [`SavedHashes`] (so the file watcher's echo of our own write is ignored) and the waiting
/// compile is applied now, so the text the echo brings back is the one the shader already has.
fn save_graphs(world: &mut World, mut cursor: Local<MessageCursor<NodesPanelCommand>>) {
    let cmds: Vec<NodesPanelCommand> = {
        let Some(messages) = world.get_resource::<Messages<NodesPanelCommand>>() else {
            return;
        };
        cursor
            .read(messages)
            .filter(|c| {
                matches!(
                    c,
                    NodesPanelCommand::Save | NodesPanelCommand::SaveAs { .. }
                )
            })
            .cloned()
            .collect()
    };
    for cmd in cmds {
        let as_path = match cmd {
            NodesPanelCommand::SaveAs { path } => Some(path),
            _ => None,
        };
        let store: Arc<dyn MatStore> = match world.get_resource::<MatSaveStore>() {
            Some(s) => s.0.clone(),
            None => {
                let s: Arc<dyn MatStore> = Arc::new(FileStore::default_assets());
                world.insert_resource(MatSaveStore(s.clone()));
                s
            }
        };
        let env = {
            let editor = world.resource::<GraphEditor>();
            let index = world.resource::<PgraphIndex>();
            edit_env(editor, index, world.get_resource::<NodeLibrary>())
        };
        let mut written: Vec<(String, String)> = Vec::new();
        let result = world.resource_scope(|world, mut editor: Mut<GraphEditor>| {
            // The thumbnail choices go into the file with the graph (prism-c9z.68).
            if let Some(previews) = world.get_resource::<GraphPreviews>()
                && let Some(s) = editor.current_mut()
            {
                let path = s.path.clone();
                previews.export_looks(&path, &mut s.graph);
            }
            editor.save(as_path.as_deref(), &env, &mut |path, text| {
                store
                    .write(&AssetPath::from(path.to_string()), text)
                    .map_err(|e| format!("{path}: {e}"))?;
                written.push((path.to_string(), text.to_string()));
                Ok(())
            })
        });
        match result {
            Ok(saved) => {
                {
                    let mut hashes = world.get_resource_or_init::<SavedHashes>();
                    hashes.0.insert(
                        AssetPath::from(saved.path.clone()).into_owned(),
                        text_hash(&saved.text),
                    );
                }
                if let Some(s) = world.resource_mut::<GraphEditor>().session_mut(&saved.path) {
                    s.flush = true;
                }
                if saved.dropped_comments {
                    info!(
                        "graph editor: {} had `//` comments, which the canonical writer drops \
                         (use the sticky notes, `comments:`)",
                        saved.path
                    );
                }
                world.resource_mut::<GraphEditor>().generation += 1;
            }
            Err(e) => {
                warn!("graph editor: save failed: {e}");
                let mut editor = world.resource_mut::<GraphEditor>();
                if let Some(s) = editor.current_mut() {
                    s.notice = Some(format!("Save failed: {e}"));
                }
                editor.error = Some(e);
            }
        }
    }
}

/// **Convert to code** and **Publish as node**: the files are written through the same
/// [`MatSaveStore`] as a save (atomically, and the file watcher's echo of a `.wesl` that a
/// material loads is the app's business: the exported file is the project's now). After a
/// publish the node roots are rescanned, so the palette lists the new node.
fn export_graphs(world: &mut World, mut cursor: Local<MessageCursor<NodesPanelCommand>>) {
    let cmds: Vec<NodesPanelCommand> = {
        let Some(messages) = world.get_resource::<Messages<NodesPanelCommand>>() else {
            return;
        };
        cursor
            .read(messages)
            .filter(|c| {
                matches!(
                    c,
                    NodesPanelCommand::ConvertToCode { .. }
                        | NodesPanelCommand::PublishAsNode { .. }
                )
            })
            .cloned()
            .collect()
    };
    for cmd in cmds {
        let store: Arc<dyn MatStore> = match world.get_resource::<MatSaveStore>() {
            Some(s) => s.0.clone(),
            None => {
                let s: Arc<dyn MatStore> = Arc::new(FileStore::default_assets());
                world.insert_resource(MatSaveStore(s.clone()));
                s
            }
        };
        let env = {
            let editor = world.resource::<GraphEditor>();
            let index = world.resource::<PgraphIndex>();
            edit_env(editor, index, world.get_resource::<NodeLibrary>())
        };
        let mut write = |path: &str, text: &str| {
            store
                .write(&AssetPath::from(path.to_string()), text)
                .map_err(|e| format!("{path}: {e}"))
        };
        let (result, published) =
            world.resource_scope(|_, mut editor: Mut<GraphEditor>| match &cmd {
                NodesPanelCommand::ConvertToCode { name } => {
                    (editor.export(name.as_deref(), &env, &mut write), false)
                }
                NodesPanelCommand::PublishAsNode { root } => {
                    (editor.publish(root.as_deref(), &env, &mut write), true)
                }
                _ => unreachable!("filtered above"),
            });
        match result {
            Ok(done) => {
                info!("graph editor: {}", done.summary);
                world.resource_mut::<GraphEditor>().exports = Some(done);
                if published {
                    world.write_message(prism_asset::RescanNodeRoots);
                }
            }
            Err(e) => {
                warn!("graph editor: {e}");
                world.resource_mut::<GraphEditor>().error = Some(e);
            }
        }
    }
}

/// The paths of the graphs (open or in the index) that reach `path` through their dependencies.
fn dependents(editor: &GraphEditor, index: &PgraphIndex, path: &str) -> Vec<String> {
    let mut graphs: BTreeMap<String, &Graph> = BTreeMap::new();
    for f in &index.files {
        if let Some(g) = &f.graph {
            graphs.insert(f.path.clone(), g);
        }
    }
    for s in editor.sessions() {
        graphs.insert(s.path.clone(), &s.graph);
    }
    let mut reach: BTreeSet<String> = BTreeSet::new();
    reach.insert(path.to_string());
    // A fixed point over the (small) set of graph files: who names something in `reach`.
    loop {
        let before = reach.len();
        for (p, g) in &graphs {
            if !reach.contains(p) && dependencies(g).iter().any(|d| reach.contains(d.path())) {
                reach.insert(p.clone());
            }
        }
        if reach.len() == before {
            break;
        }
    }
    reach.remove(path);
    reach.into_iter().collect()
}

/// What `apply_one` did.
#[derive(Default)]
struct Applied {
    /// The graph's `Shader` asset was replaced.
    shader: bool,
    /// The materials to rebuild (applied by [`swap_materials`], all in one go).
    swaps: Vec<(AssetId<DynamicSurfaceMaterial>, DynamicSurfaceMaterial)>,
}

/// Puts one compile into the app: the registry's record, the `Shader` asset and the materials.
#[allow(clippy::too_many_arguments)]
fn apply_one(
    path: &str,
    p: &Pending,
    s_applied: Option<u64>,
    old_seed: Option<&GraphSeed>,
    registry: Option<&GraphRegistry>,
    server: &AssetServer,
    shaders: &mut Assets<Shader>,
    materials: Option<&Assets<DynamicSurfaceMaterial>>,
) -> Applied {
    let mut out = Applied::default();
    if let Some(reg) = registry {
        reg.record_edit(path, &p.text, &p.graph, &p.compiled);
    }
    if p.compiled.ok()
        && s_applied != Some(p.compiled.key)
        && let Some(handle) = server.get_handle::<Shader>(path.to_string())
    {
        let mut shader = Shader::from_wesl(p.compiled.wesl.clone(), path.to_string());
        if let Some(old) = shaders.get(&handle) {
            shader.file_dependencies = old.file_dependencies.clone();
        }
        out.shader = shaders.insert(handle.id(), shader).is_ok();
    } else if p.compiled.ok() {
        // Nothing loaded the graph as a shader: the compile is recorded, there is no asset to
        // replace.
        out.shader = false;
    }
    if let (Some(seed), Some(materials)) = (&p.seed, materials) {
        let ids: Vec<AssetId<DynamicSurfaceMaterial>> = materials
            .iter()
            .filter(|(_, m)| m.def().shader == path)
            .map(|(id, _)| id)
            .collect();
        for id in ids {
            let Some(old) = materials.get(id) else {
                continue;
            };
            let new = match reseed_material(old, old_seed, seed) {
                Ok(m) => m,
                Err(e) => {
                    warn!("graph editor: `{path}`: the material does not follow the graph: {e}");
                    continue;
                }
            };
            // The same definition and the same values: nothing to write (no `Modified`).
            let same_def = new.def().id() == old.def().id();
            let same_values = same_def
                && new
                    .read()
                    .iter()
                    .zip(old.read().iter())
                    .all(|(a, b)| a == b)
                && new.instance_defaults() == old.instance_defaults();
            if !same_values {
                out.swaps.push((id, new));
            }
        }
    }
    out
}

/// **ApplyGraph**: puts what the editor compiled into the app, under the live-compile policy of
/// proposal §9.1 (answer 15):
///
/// - a **value edit** (a default of a param, an instance default, a range) reaches the materials
///   at once: it is a uniform write, with no new pipeline;
/// - a **structural edit** (a wire, a `Const`, a label, a property added or retyped, a setting
///   that is part of the pipeline) waits [`GraphEditor::debounce_secs`] after the last change, so
///   dragging a slider or typing never compiles a shader, and never while
///   [`GraphEditor::paused`] is on (the graph still compiles, so the Problems list and the badges
///   follow). [`NodesPanelCommand::FlushCompile`] and Save apply it now.
///
/// Applying records the compile in the [`GraphRegistry`] (so the diagnostics, the errors overlay
/// and the source map follow the shader that is applied), replaces the graph's `Shader` asset
/// when the generated text changed, rebuilds the materials that came from the graph for the new
/// layout and defaults ([`reseed_material`]) and recompiles every graph that uses this one (a
/// subgraph, a shared light graph, prism-c9z.59). The pipelines that use a replaced shader rebuild
/// through the shader gate like for a file edit, and a graph whose text did not change (a moved
/// node) rebuilds nothing: the no-op guard of `prism_shader` drops that `Modified`.
#[allow(clippy::too_many_arguments)]
pub fn apply_graph(
    mut commands: Commands,
    mut editor: ResMut<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    registry: Option<Res<GraphRegistry>>,
    server: Option<Res<AssetServer>>,
    mut shaders: ResMut<Assets<Shader>>,
    materials: Option<Res<Assets<DynamicSurfaceMaterial>>>,
) {
    let Some(server) = server else { return };
    let (paused, debounce, clock) = (editor.paused, editor.debounce_secs, editor.clock);
    let paths: Vec<String> = editor
        .sessions()
        .filter(|s| s.has_pending())
        .map(|s| s.path.clone())
        .collect();
    let mut applied_paths: Vec<String> = Vec::new();
    let mut swaps: Vec<(AssetId<DynamicSurfaceMaterial>, DynamicSurfaceMaterial)> = Vec::new();
    for path in paths {
        let Some(s) = editor.session_mut(&path) else {
            continue;
        };
        let Some(p) = s.pending_ref() else { continue };
        let ok = p.compiled.ok();
        // A graph with errors applies nothing, neither its shader nor its layout: the last good
        // version keeps drawing and the Problems list says what is wrong. The errors are
        // recorded once the debounce is over (so typing does not flash the overlay).
        let shader_new = ok && s.applied != Some(p.compiled.key);
        let layout_new = ok
            && p.seed.is_some()
            && s.applied_seed.as_ref().map(seed_layout_key) != p.seed.as_ref().map(seed_layout_key);
        let structural = shader_new || layout_new || !ok;
        let due = s.flush || (!paused && clock - s.changed_at >= debounce);
        if structural && !due {
            continue;
        }
        let Some(p) = s.take_pending() else { continue };
        s.flush = false;
        if !ok {
            if let Some(reg) = registry.as_deref() {
                reg.record_edit(&path, &p.text, &p.graph, &p.compiled);
            }
            continue;
        }
        let old_seed = s.applied_seed.clone();
        let out = apply_one(
            &path,
            &p,
            s.applied,
            old_seed.as_ref(),
            registry.as_deref(),
            &server,
            &mut shaders,
            materials.as_deref(),
        );
        if out.shader {
            s.mark_applied(p.compiled.key);
        } else if shader_new {
            // Nothing loaded this graph as a shader (a subgraph, a light graph, a graph that is
            // only open in the editor): the compile is what changed, and the graphs that use it
            // follow below.
            s.applied = Some(p.compiled.key);
        }
        if let Some(seed) = &p.seed {
            if !out.swaps.is_empty() {
                s.layout_applies += 1;
            }
            s.applied_seed = Some(seed.clone());
        }
        if shader_new || !out.swaps.is_empty() {
            applied_paths.push(path.clone());
        }
        swaps.extend(out.swaps);
    }
    // The graphs that use what was applied recompile (once, here: not per keystroke).
    for changed in applied_paths {
        for user in dependents(&editor, &index, &changed) {
            let more = recompile_user(
                &mut editor,
                &index,
                library.as_deref(),
                registry.as_deref(),
                &server,
                &mut shaders,
                materials.as_deref(),
                &user,
            );
            swaps.extend(more);
        }
    }
    if !swaps.is_empty() {
        commands.queue(move |world: &mut World| swap_materials(world, swaps));
    }
    editor.generation += 1;
}

/// A hash of what makes a layout: the definition a seed builds. Defaults and ranges are values.
fn seed_layout_key(seed: &GraphSeed) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let ty = |t: &prism_asset::MatType| t.describe().to_string();
    seed.path.hash(&mut h);
    seed.name.hash(&mut h);
    for (n, t, _) in &seed.params {
        (n, ty(t)).hash(&mut h);
    }
    for (n, d) in &seed.textures {
        (n, format!("{d:?}")).hash(&mut h);
    }
    for (n, t, _) in &seed.variants {
        (n, ty(t), format!("{t:?}")).hash(&mut h);
    }
    for (n, t, _) in &seed.instances {
        (n, ty(t)).hash(&mut h);
    }
    seed.globals.hash(&mut h);
    format!(
        "{:?}{:?}{:?}{:?}{}{}{}{:?}{}{:?}",
        seed.model,
        seed.cull,
        seed.flags,
        seed.blend,
        seed.double_sided,
        seed.fog,
        seed.depth_write,
        seed.render_method,
        seed.depth_test,
        seed.features
    )
    .hash(&mut h);
    seed.sort_bias.to_bits().hash(&mut h);
    h.finish()
}

/// Recompiles the graph `user` (an open session, or a file of the index that is loaded as a
/// shader) because something it uses was applied, and applies the result.
#[allow(clippy::too_many_arguments)]
fn recompile_user(
    editor: &mut GraphEditor,
    index: &PgraphIndex,
    library: Option<&NodeLibrary>,
    registry: Option<&GraphRegistry>,
    server: &AssetServer,
    shaders: &mut Assets<Shader>,
    materials: Option<&Assets<DynamicSurfaceMaterial>>,
    user: &str,
) -> Vec<(AssetId<DynamicSurfaceMaterial>, DynamicSurfaceMaterial)> {
    if editor.session(user).is_some() {
        let graph = editor.session(user).map(|s| s.graph.clone());
        let Some(graph) = graph else {
            return Vec::new();
        };
        let env = env_for(editor, index, library, user, &graph);
        let clock = editor.clock;
        if let Some(s) = editor.session_mut(user) {
            s.recompile_now(&env);
            s.changed_at = clock;
            s.flush = true;
        }
        return Vec::new();
    }
    // Not open: only a graph that something loaded (a shader or a material) has anything to update.
    let Some(file) = index.get(user) else {
        return Vec::new();
    };
    let Some(graph) = &file.graph else {
        return Vec::new();
    };
    if server.get_handle::<Shader>(user.to_string()).is_none() && materials.is_none() {
        return Vec::new();
    }
    let env = env_for(editor, index, library, user, graph);
    let Some(p) = compile_graph(user, graph, &env).map(|(_, p, _)| p) else {
        return Vec::new();
    };
    if !p.compiled.ok() {
        // The subgraph edit broke this graph: it keeps its last good version; the errors are
        // recorded for the Problems list.
        if let Some(reg) = registry {
            reg.record_edit(user, &p.text, &p.graph, &p.compiled);
        }
        return Vec::new();
    }
    let applied = registry.and_then(|r| r.seen(user)).map(|s| s.key);
    apply_one(
        user, &p, applied, None, registry, server, shaders, materials,
    )
    .swaps
}

/// Registers the graph editor (added by [`InspectorCorePlugin`](crate::InspectorCorePlugin)).
/// Mirrors the registered hosts into the editor (the post effects and particle modules a graph can
/// be written for).
fn sync_hosts(hosts: Option<Res<prism_asset::GraphHosts>>, mut editor: ResMut<GraphEditor>) {
    let Some(hosts) = hosts.filter(|h| h.is_changed()) else {
        return;
    };
    if editor.hosts.as_slice() != hosts.all() {
        editor.hosts = hosts.all().to_vec();
    }
}

pub(crate) fn build(app: &mut App) {
    preview::build(app);
    app.init_resource::<GraphEditor>()
        .init_resource::<PgraphIndex>()
        .init_resource::<GraphClipboard>()
        .init_resource::<OpenQueue>()
        .add_message::<NodesPanelCommand>()
        .add_message::<RescanPgraph>()
        .add_systems(Startup, startup_scan)
        .add_systems(
            Update,
            (
                sync_hosts,
                tick_clock,
                rescan,
                poll_scan,
                poll_open,
                apply_commands,
                save_graphs,
                export_graphs,
                apply_graph.run_if(resource_exists::<Assets<Shader>>),
                preview::update_previews.run_if(resource_exists::<Assets<DynamicSurfaceMaterial>>),
            )
                .chain()
                .in_set(crate::InspectorSystems::Commands),
        );
}
