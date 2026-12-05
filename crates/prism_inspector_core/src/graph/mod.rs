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

mod editor;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::io::AssetSourceId;
use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use bevy::tasks::futures_lite::StreamExt;
use prism_asset::{GraphRegistry, NodeLibrary};
use prism_nodes::{Graph, dependencies, parse};

pub use editor::{
    EditEnv, GraphEditor, NodesPanelCommand, Outcome, Pending, Selection, Session, Source, Target,
    WireRef, wires_of,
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
    /// Grows every time a scan arrives.
    pub generation: u64,
    /// A scan is running.
    pub scanning: bool,
    slot: Arc<Mutex<Option<Vec<PgraphFile>>>>,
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

type Roots = Arc<Mutex<Option<Vec<PgraphFile>>>>;

fn scan_files(server: AssetServer, out: Roots) {
    let Some(pool) = IoTaskPool::try_get() else {
        *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
        return;
    };
    pool.spawn(async move {
        let Ok(source) = server.get_source(AssetSourceId::Default) else {
            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(Vec::new());
            return;
        };
        let reader = source.reader();
        let mut stack: Vec<PathBuf> = vec![PathBuf::new()];
        let mut files: Vec<PathBuf> = Vec::new();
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
        *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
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
    if let Some(files) = done {
        index.files = files;
        index.generation += 1;
        index.scanning = false;
    }
}

/// The environment a command runs in (and the canvas reads ports in): the library, and the files the current graph names (an
/// open graph's edits win over the file on disk).
pub fn edit_env(
    editor: &GraphEditor,
    index: &PgraphIndex,
    library: Option<&NodeLibrary>,
) -> EditEnv {
    let library = library.map_or_else(Default::default, NodeLibrary::snapshot);
    let mut files = BTreeMap::new();
    if let Some(cur) = editor.current() {
        // Only what the graph names (and what those name, from the files): cloning every open graph
        // on every command would be the cost of a graph nobody asked for.
        let mut stack: Vec<String> = dependencies(&cur.graph)
            .into_iter()
            .map(|d| d.path().to_string())
            .collect();
        while let Some(p) = stack.pop() {
            if files.contains_key(&p) {
                continue;
            }
            let g = match editor.session(&p) {
                Some(s) => Some(Arc::new(s.graph.clone())),
                None => index.get(&p).and_then(|f| f.graph.clone()),
            };
            if let Some(g) = g {
                stack.extend(dependencies(&g).into_iter().map(|d| d.path().to_string()));
                files.insert(p, g);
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
    }
}

fn apply_commands(
    mut commands: MessageReader<NodesPanelCommand>,
    mut editor: ResMut<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    server: Option<Res<AssetServer>>,
    queue: Res<OpenQueue>,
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
        let env = edit_env(&editor, &index, library.as_deref());
        editor.apply(cmd.clone(), &env);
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
        let env = edit_env(&editor, &index, library.as_deref());
        match text {
            Ok(t) => {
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

/// **ApplyGraph**: puts what the editor compiled into the app. The compile is recorded in the
/// [`GraphRegistry`] (so the diagnostics, the errors overlay and the source map follow the shader
/// that is applied), and when it has no error and the generated text changed, the graph's `Shader`
/// asset is replaced. The pipelines that use it rebuild through the shader gate like for a file
/// edit, and a graph whose text did not change (a moved node) rebuilds nothing: the no-op guard of
/// `prism_shader` drops that `Modified`. A graph nothing has loaded as a shader has no asset to
/// replace; the compile is still recorded.
pub fn apply_graph(
    mut editor: ResMut<GraphEditor>,
    registry: Option<Res<GraphRegistry>>,
    server: Option<Res<AssetServer>>,
    mut shaders: ResMut<Assets<Shader>>,
) {
    let Some(server) = server else { return };
    if !editor.sessions().any(|s| s.has_pending()) {
        return;
    }
    let paths: Vec<String> = editor
        .sessions()
        .filter(|s| s.has_pending())
        .map(|s| s.path.clone())
        .collect();
    for path in paths {
        let Some(s) = editor.session_mut(&path) else {
            continue;
        };
        let Some(p) = s.take_pending() else { continue };
        if let Some(reg) = &registry {
            reg.record_edit(&path, &p.text, &p.graph, &p.compiled);
        }
        if !p.compiled.ok() || s.applied == Some(p.compiled.key) {
            continue;
        }
        let Some(handle) = server.get_handle::<Shader>(&path) else {
            continue;
        };
        let mut shader = Shader::from_wesl(p.compiled.wesl.clone(), path.clone());
        if let Some(old) = shaders.get(&handle) {
            shader.file_dependencies = old.file_dependencies.clone();
        }
        let key = p.compiled.key;
        if shaders.insert(handle.id(), shader).is_ok() {
            s.mark_applied(key);
        }
    }
    editor.generation += 1;
}

/// Registers the graph editor (added by [`InspectorCorePlugin`](crate::InspectorCorePlugin)).
pub(crate) fn build(app: &mut App) {
    app.init_resource::<GraphEditor>()
        .init_resource::<PgraphIndex>()
        .init_resource::<OpenQueue>()
        .add_message::<NodesPanelCommand>()
        .add_message::<RescanPgraph>()
        .add_systems(Startup, startup_scan)
        .add_systems(
            Update,
            (
                rescan,
                poll_scan,
                poll_open,
                apply_commands,
                apply_graph.run_if(resource_exists::<Assets<Shader>>),
            )
                .chain()
                .in_set(crate::InspectorSystems::Commands),
        );
}
