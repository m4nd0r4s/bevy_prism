//! The node library as a resource (proposal §3.2, session G2): [`NodeLibrary`].
//!
//! It holds what the `/// @node` scanner of `prism_nodes` found and lives in three places:
//!
//! - **the built-in libraries**: `bevy_prism::{math, random, color, noise, sdf, uv, scene::math}`,
//!   `bevy_prism::scene`, `bevy_prism::light_std` and `bevy_prism::shading::*` are scanned when the
//!   plugin is built (once per process, so no graph can load before them), and every module
//!   registered with `register_wesl_module` (the particle blocks, a game's own generated or
//!   embedded modules) is scanned when the app is complete and again whenever the registry
//!   changes;
//! - **the folders of [`NodeLibrarySettings::roots`]** (default `nodes`, `shaders/nodes` and
//!   `materials/nodes`): every `.wesl` in them, with its `.nodes.ron` sidecar, is loaded as an
//!   asset, so a function with `/// @node` shows up in the library on the next frame after the
//!   file is saved;
//! - **the modules a graph imports** (`Call("package::shaders::terrain::erode")`): the graph's
//!   loader reads the module (a loader dependency, so editing it reloads the graph) and scans it
//!   before it compiles, so the first compile after a restart already knows the function.
//!
//! **Hot reload.** An [`AssetEvent<Shader>`] of a module in one of those places scans it again; the
//! graphs that call a function whose ports changed (or that was added or removed) are reloaded.
//! A change to a function's body or docs changes no signature, so no graph is recompiled: the
//! module's own shader changes and Bevy rebuilds its pipelines.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bevy::asset::io::{AssetSourceId, Reader};
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use bevy::tasks::futures_lite::StreamExt;
use prism_nodes::{CallSig, ScanError, ScanNote};
use prism_shader::{GeneratedModules, NodeSidecars};

/// Where user nodes live (the settings of [`NodeLibrary`]).
#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct NodeLibrarySettings {
    /// Asset folders whose `.wesl` files are scanned for `/// @node` (recursively), with the
    /// `.nodes.ron` next to each as its sidecar. A folder that does not exist is skipped.
    pub roots: Vec<String>,
}

impl Default for NodeLibrarySettings {
    fn default() -> Self {
        Self {
            roots: ["nodes", "shaders/nodes", "materials/nodes"]
                .map(String::from)
                .to_vec(),
        }
    }
}

/// Asks the library to look at the roots again: a `.wesl` created after startup in one of the
/// [`NodeLibrarySettings::roots`] is loaded (a file that was already there is not touched, and an
/// edit needs no message: the asset's own events carry it). Also sent by changing the settings.
#[derive(Message, Clone, Copy, Debug, Default)]
pub struct RescanNodeRoots;

/// A `.nodes.ron` file loaded as an asset, so editing it reloads the library.
#[derive(Asset, TypePath, Debug, Clone)]
pub struct NodesSidecar {
    /// The text of the file.
    pub text: String,
}

/// Loads `.nodes.ron` as a [`NodesSidecar`].
#[derive(TypePath, Default)]
pub struct NodesSidecarLoader;

impl AssetLoader for NodesSidecarLoader {
    type Asset = NodesSidecar;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        _: &mut LoadContext<'_>,
    ) -> Result<NodesSidecar, std::io::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(NodesSidecar {
            text: String::from_utf8_lossy(&bytes).into_owned(),
        })
    }

    fn extensions(&self) -> &[&str] {
        &["nodes.ron"]
    }
}

/// The module of a user file: `shaders/nodes/terrain.wesl` is `package::shaders::nodes::terrain`.
pub fn user_module(path: &str) -> String {
    let stem = path
        .trim_end_matches(".nodes.ron")
        .trim_end_matches(".wesl");
    format!(
        "package::{}",
        stem.trim_start_matches('/').replace('/', "::")
    )
}

/// The `.wesl` file of a user module (the inverse of [`user_module`]).
pub fn user_module_file(module: &str) -> Option<String> {
    let rest = module.strip_prefix("package::")?;
    Some(format!("{}.wesl", rest.replace("::", "/")))
}

fn hash_of(source: &str, sidecar: Option<&str>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut h);
    sidecar.hash(&mut h);
    h.finish()
}

#[derive(Default)]
struct State {
    lib: prism_nodes::NodeLibrary,
    snapshot: Option<Arc<prism_nodes::NodeLibrary>>,
    /// `module -> hash of what was scanned`.
    hashes: HashMap<String, u64>,
    /// The last source and sidecar text of the user files.
    sources: HashMap<String, String>,
    sidecars: HashMap<String, String>,
    /// Modules a graph imports (a file event on one is in scope wherever it lives).
    watched: BTreeSet<String>,
    /// `graph path -> the library paths it calls`.
    uses: HashMap<String, BTreeSet<String>>,
    to_reload: BTreeSet<String>,
    errors: BTreeMap<String, ScanError>,
    notes: BTreeMap<String, Vec<ScanNote>>,
    generation: u64,
}

/// The node library, as a resource shared with the graph loaders (a cheap handle: clones share
/// the same library). See the module docs.
#[derive(Resource, Clone, Default)]
pub struct NodeLibrary(Arc<Mutex<State>>);

/// What the built-in libraries scan to, once per process.
struct Builtin {
    lib: prism_nodes::NodeLibrary,
    hashes: BTreeMap<String, u64>,
    notes: BTreeMap<String, Vec<ScanNote>>,
}

fn builtin() -> &'static Builtin {
    static BUILTIN: OnceLock<Builtin> = OnceLock::new();
    BUILTIN.get_or_init(|| {
        let sidecar = |table: &[(&str, &'static str)], module: &str| {
            table.iter().find(|(m, _)| *m == module).map(|(_, s)| *s)
        };
        let mut sources: Vec<(&str, &str, Option<&str>)> = Vec::new();
        for (m, s) in prism_shader::library::LIBRARY {
            sources.push((m, s, sidecar(prism_shader::library::LIBRARY_NODES, m)));
        }
        use prism_bevy_compat::material as compat;
        sources.push((
            compat::SCENE_MODULE,
            compat::SCENE_WESL,
            Some(compat::SCENE_NODES),
        ));
        sources.push((
            prism_bevy_compat::post::POST_MODULE,
            prism_bevy_compat::post::POST_WESL,
            None,
        ));
        sources.push((
            compat::LIGHT_STD_MODULE,
            compat::LIGHT_STD_WESL,
            Some(compat::LIGHT_STD_NODES),
        ));
        for (m, s) in prism_material::shading::SHADING_MODULES {
            sources.push((m, s, None));
        }
        let mut lib = prism_nodes::NodeLibrary::empty();
        let mut hashes = BTreeMap::new();
        let mut notes = BTreeMap::new();
        for (module, source, side) in sources {
            match lib.scan_module(module, source, side) {
                Ok(r) => {
                    hashes.insert(module.to_string(), hash_of(source, side));
                    notes.insert(module.to_string(), r.notes);
                }
                // The built-in libraries are checked by a test; a broken one is a Prism bug.
                Err(e) => error!("node library: {e}"),
            }
        }
        Builtin { lib, hashes, notes }
    })
}

impl NodeLibrary {
    /// A library with the built-in modules scanned.
    pub fn with_builtin() -> Self {
        let b = builtin();
        let state = State {
            lib: b.lib.clone(),
            hashes: b.hashes.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            notes: b.notes.clone(),
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The library as the compiler reads it: a snapshot, cheap to take and to hold.
    pub fn snapshot(&self) -> Arc<prism_nodes::NodeLibrary> {
        self.with(|s| {
            s.snapshot
                .get_or_insert_with(|| Arc::new(s.lib.clone()))
                .clone()
        })
    }

    /// The signature of `path`.
    pub fn get(&self, path: &str) -> Option<CallSig> {
        self.with(|s| s.lib.get(path).cloned())
    }

    /// How many nodes the library holds.
    pub fn len(&self) -> usize {
        self.with(|s| s.lib.len())
    }

    /// `true` if the library holds no node.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Adds signatures that no WESL text describes (what [`PgraphPlugin::with_library`] takes).
    ///
    /// [`PgraphPlugin::with_library`]: crate::PgraphPlugin::with_library
    pub fn insert_all(&self, lib: &prism_nodes::NodeLibrary) {
        self.with(|s| {
            for sig in lib.iter() {
                s.lib.insert(sig.clone());
            }
            s.snapshot = None;
            s.generation += 1;
        });
    }

    /// Counts the changes: a host that mirrors the library (the palette) compares it.
    pub fn generation(&self) -> u64 {
        self.with(|s| s.generation)
    }

    /// The modules whose last scan failed (a syntax error in the WESL or the sidecar). The library
    /// keeps the module's previous nodes.
    pub fn errors(&self) -> BTreeMap<String, ScanError> {
        self.with(|s| s.errors.clone())
    }

    /// What the scans of each module reported (skipped functions, ignored annotations, ..).
    pub fn notes(&self) -> BTreeMap<String, Vec<ScanNote>> {
        self.with(|s| s.notes.clone())
    }

    /// Scans `source` as `module`, with its sidecar. Nothing happens when the text is what was
    /// scanned last. Returns the paths whose ports changed (or that were added or removed); the
    /// graphs that call them are queued to reload.
    pub fn scan_module(
        &self,
        module: &str,
        source: &str,
        sidecar: Option<&str>,
    ) -> Result<Vec<String>, ScanError> {
        let hash = hash_of(source, sidecar);
        self.with(|s| {
            if s.hashes.get(module) == Some(&hash) {
                return Ok(Vec::new());
            }
            match s.lib.scan_module(module, source, sidecar) {
                Ok(report) => {
                    s.hashes.insert(module.to_string(), hash);
                    s.errors.remove(module);
                    s.notes.insert(module.to_string(), report.notes.clone());
                    s.snapshot = None;
                    s.generation += 1;
                    let reload: Vec<String> = s
                        .uses
                        .iter()
                        .filter(|(_, calls)| report.changed.iter().any(|c| calls.contains(c)))
                        .map(|(g, _)| g.clone())
                        .collect();
                    s.to_reload.extend(reload);
                    Ok(report.changed)
                }
                Err(e) => {
                    // Remember the text so the same error is not found again every frame.
                    s.hashes.insert(module.to_string(), hash);
                    s.errors.insert(module.to_string(), e.clone());
                    // The nodes did not change, but what the Problems list shows did.
                    s.generation += 1;
                    Err(e)
                }
            }
        })
    }

    /// Forgets a user module (its file was removed).
    pub fn remove_module(&self, module: &str) {
        self.with(|s| {
            s.lib.remove_module(module);
            s.hashes.remove(module);
            s.sources.remove(module);
            s.sidecars.remove(module);
            s.errors.remove(module);
            s.notes.remove(module);
            s.snapshot = None;
            s.generation += 1;
        });
    }

    /// Marks `module` as imported by a graph.
    pub(crate) fn watch(&self, module: &str) {
        self.with(|s| {
            s.watched.insert(module.to_string());
        });
    }

    /// The library paths `graph` calls, so that a change to one of them reloads it.
    pub(crate) fn record_uses(&self, graph: &str, calls: BTreeSet<String>) {
        self.with(|s| {
            s.uses.insert(graph.to_string(), calls);
        });
    }

    /// The graphs a scan asked to reload, since the last call.
    pub(crate) fn take_reloads(&self) -> Vec<String> {
        self.with(|s| std::mem::take(&mut s.to_reload).into_iter().collect())
    }

    /// Is the module of a user file in the library's scope: under a root, or imported by a graph.
    fn in_scope(&self, module: &str, path: &str, roots: &[String]) -> bool {
        let under = roots.iter().any(|r| {
            let r = r.trim_matches('/');
            path.trim_start_matches('/').starts_with(&format!("{r}/"))
        });
        under || self.with(|s| s.watched.contains(module))
    }

    /// A user file changed: scans its module with the last text of its sidecar.
    fn scan_user(&self, module: &str, source: Option<String>, sidecar: Option<Option<String>>) {
        let (source, sidecar) = self.with(|s| {
            if let Some(src) = source {
                s.sources.insert(module.to_string(), src);
            }
            match sidecar {
                Some(Some(t)) => {
                    s.sidecars.insert(module.to_string(), t);
                }
                Some(None) => {
                    s.sidecars.remove(module);
                }
                None => {}
            }
            (
                s.sources.get(module).cloned(),
                s.sidecars.get(module).cloned(),
            )
        });
        // A sidecar alone (its module not loaded yet) waits for the module.
        let Some(source) = source else { return };
        if let Err(e) = self.scan_module(module, &source, sidecar.as_deref()) {
            warn!("node library: {e}");
        }
    }
}

// ---------------------------------------------------------------------------
// Systems
// ---------------------------------------------------------------------------

/// Scans every module registered with `register_wesl_module` (and its sidecar) that changed.
pub(super) fn scan_registered_modules(
    library: Res<NodeLibrary>,
    modules: Option<Res<GeneratedModules>>,
    sidecars: Option<Res<NodeSidecars>>,
) {
    let Some(modules) = modules else { return };
    scan_registered(&library, &modules, sidecars.as_deref());
}

pub(super) fn scan_registered(
    library: &NodeLibrary,
    modules: &GeneratedModules,
    sidecars: Option<&NodeSidecars>,
) {
    for (module, source) in modules.iter() {
        // The per-material modules `prism_generated::*` hold bindings, never nodes.
        if module.starts_with("prism_generated::") {
            continue;
        }
        let side = sidecars.and_then(|s| s.get(module));
        if let Err(e) = library.scan_module(module, source, side) {
            warn!("node library: {e}");
        }
    }
}

pub(super) fn registered_modules_changed(
    modules: Option<Res<GeneratedModules>>,
    sidecars: Option<Res<NodeSidecars>>,
) -> bool {
    modules.is_some_and(|m| m.is_changed()) || sidecars.is_some_and(|s| s.is_changed())
}

/// The files of the roots, read by the startup task, waiting to be loaded.
#[derive(Resource, Default, Clone)]
pub(super) struct RootFiles(Arc<Mutex<Vec<PathBuf>>>);

/// The handles that keep the root files loaded (so their events keep coming).
#[derive(Resource, Default)]
pub(super) struct RootHandles {
    shaders: Vec<Handle<Shader>>,
    sidecars: Vec<Handle<NodesSidecar>>,
    seen: std::collections::HashSet<String>,
}

/// Runs [`list_roots`] again on a [`RescanNodeRoots`] or when the settings change.
pub(super) fn rescan_wanted(
    mut messages: MessageReader<RescanNodeRoots>,
    settings: Res<NodeLibrarySettings>,
) -> bool {
    let asked = messages.read().count() > 0;
    asked || settings.is_changed()
}

/// Lists the `.wesl` and `.nodes.ron` files under the roots, in the asset source's own reader (so
/// it works for any source, memory included), without an error for a root that does not exist.
pub(super) fn list_roots(
    server: Res<AssetServer>,
    settings: Res<NodeLibrarySettings>,
    files: Res<RootFiles>,
) {
    let server = server.clone();
    let roots = settings.roots.clone();
    let out = files.0.clone();
    IoTaskPool::get()
        .spawn(async move {
            let Ok(source) = server.get_source(AssetSourceId::Default) else {
                return;
            };
            let reader = source.reader();
            let mut stack: Vec<PathBuf> = Vec::new();
            for r in &roots {
                let root = PathBuf::from(r.trim_matches('/'));
                if matches!(reader.is_directory(&root).await, Ok(true)) {
                    stack.push(root);
                }
            }
            let mut found = Vec::new();
            while let Some(dir) = stack.pop() {
                let Ok(mut entries) = reader.read_directory(&dir).await else {
                    continue;
                };
                while let Some(child) = entries.next().await {
                    if matches!(reader.is_directory(&child).await, Ok(true)) {
                        stack.push(child);
                    } else {
                        let name = child.to_string_lossy();
                        if name.ends_with(".wesl") || name.ends_with(".nodes.ron") {
                            found.push(child);
                        }
                    }
                }
            }
            found.sort();
            out.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extend(found);
        })
        .detach();
}

/// Loads what the startup task found.
pub(super) fn load_root_files(
    files: Res<RootFiles>,
    server: Res<AssetServer>,
    mut handles: ResMut<RootHandles>,
) {
    let found: Vec<PathBuf> =
        std::mem::take(&mut *files.0.lock().unwrap_or_else(PoisonError::into_inner));
    for p in found {
        let path = p.to_string_lossy().replace('\\', "/");
        // A rescan lists the files again: the ones already loaded are left alone.
        if !handles.seen.insert(path.clone()) {
            continue;
        }
        if path.ends_with(".nodes.ron") {
            handles.sidecars.push(server.load(path));
        } else {
            handles.shaders.push(server.load(path));
        }
    }
}

fn asset_path_of(
    server: &AssetServer,
    id: impl Into<bevy::asset::UntypedAssetId>,
) -> Option<String> {
    server
        .get_path(id)
        .map(|p: AssetPath<'_>| p.path().to_string_lossy().replace('\\', "/"))
}

/// A user module (or its sidecar) was loaded, edited or removed: the library scans it again.
pub(super) fn scan_user_files(
    mut shader_events: MessageReader<AssetEvent<Shader>>,
    mut sidecar_events: MessageReader<AssetEvent<NodesSidecar>>,
    server: Res<AssetServer>,
    shaders: Res<Assets<Shader>>,
    sidecars: Res<Assets<NodesSidecar>>,
    settings: Res<NodeLibrarySettings>,
    library: Res<NodeLibrary>,
) {
    for e in shader_events.read() {
        let (AssetEvent::Added { id }
        | AssetEvent::Modified { id }
        | AssetEvent::LoadedWithDependencies { id }) = e
        else {
            continue;
        };
        let Some(path) = asset_path_of(&server, *id) else {
            continue;
        };
        if !path.ends_with(".wesl") {
            continue;
        }
        let module = user_module(&path);
        if !library.in_scope(&module, &path, &settings.roots) {
            continue;
        }
        if let Some(shader) = shaders.get(*id) {
            library.scan_user(&module, Some(shader.source.as_str().to_string()), None);
        }
    }
    for e in sidecar_events.read() {
        match e {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id } => {
                let Some(path) = asset_path_of(&server, *id) else {
                    continue;
                };
                let module = user_module(&path);
                if !library.in_scope(&module, &path, &settings.roots) {
                    continue;
                }
                if let Some(s) = sidecars.get(*id) {
                    library.scan_user(&module, None, Some(Some(s.text.clone())));
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                // A removed sidecar: the module is scanned without it.
                if let Some(path) = asset_path_of(&server, *id) {
                    let module = user_module(&path);
                    library.scan_user(&module, None, Some(None));
                }
            }
        }
    }
}

/// Reloads the graphs that call a function whose ports changed.
pub(super) fn reload_dependents(library: Res<NodeLibrary>, server: Res<AssetServer>) {
    for graph in library.take_reloads() {
        server.reload(graph);
    }
}

/// The user modules a graph imports: `(module, asset path of the .wesl)`.
pub(crate) fn imported_user_modules(
    graph: &prism_nodes::Graph,
) -> (BTreeSet<String>, Vec<(String, String)>) {
    let mut calls = BTreeSet::new();
    let mut modules: BTreeMap<String, String> = BTreeMap::new();
    for n in &graph.nodes {
        if let prism_nodes::Op::Call(p) = &n.op {
            calls.insert(p.clone());
            if let Some((m, _)) = p.rsplit_once("::")
                && let Some(file) = user_module_file(m)
            {
                modules.insert(m.to_string(), file);
            }
        }
    }
    (calls, modules.into_iter().collect())
}

/// The sidecar file next to a module's file.
pub(crate) fn sidecar_file(wesl: &str) -> String {
    Path::new(wesl)
        .with_extension("nodes.ron")
        .to_string_lossy()
        .replace('\\', "/")
}

/// A problem of the node library, for the editor's Problems list and the error overlay
/// (prism-c9z.40): a module that does not parse (it keeps its last good nodes), or a note of a
/// scan (a skipped function, an unknown annotation, a body that needs `@stage(fragment)`).
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryProblem {
    /// The WESL module (`package::shaders::nodes::terrain`).
    pub module: String,
    /// The file to open: the `.wesl`, or the `.nodes.ron` of a sidecar error (the module's path
    /// when it is not a user file).
    pub file: String,
    /// 1-based line (0 when unknown).
    pub line: usize,
    /// 1-based column.
    pub col: usize,
    /// What is wrong.
    pub message: String,
    /// The function a note is about.
    pub function: Option<String>,
    /// `true` for a scan note (shown as a warning), `false` for an error.
    pub note: bool,
}

/// Every problem the library knows: scan errors first, then notes, in module order.
pub fn library_problems(library: &NodeLibrary) -> Vec<LibraryProblem> {
    let wesl_file = |module: &str| user_module_file(module).unwrap_or_else(|| module.to_string());
    let mut out = Vec::new();
    for (module, e) in library.errors() {
        let file = match e.source {
            "sidecar" => sidecar_file(&wesl_file(&module)),
            _ => wesl_file(&module),
        };
        out.push(LibraryProblem {
            module,
            file,
            line: e.line,
            col: e.col,
            message: e.message,
            function: None,
            note: false,
        });
    }
    for (module, notes) in library.notes() {
        for n in notes {
            out.push(LibraryProblem {
                file: wesl_file(&module),
                module: module.clone(),
                line: n.line,
                col: 0,
                message: n.message,
                function: n.function,
                note: true,
            });
        }
    }
    out
}
