//! What the `.pgraph` loaders remember about each graph they read, and the diagnostics they
//! produce (`GraphRegistry` is shared with the load tasks; [`GraphDiagnostics`] is the resource
//! the editor and the tests read).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::prelude::Resource;
use prism_nodes::{Compiled, Graph, GraphDiagnostic, SourceMap, Src};

/// What was last compiled of one graph file.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// The text of the graph that produced [`Seen::source_map`] (the last **successful** compile:
    /// a failed edit leaves the shader the pipelines have, and so its map).
    pub text: Arc<str>,
    /// Generated line to node.
    pub source_map: Arc<SourceMap>,
    /// Where each node sits in [`Seen::text`].
    pub nodes: Arc<HashMap<String, Src>>,
    /// `Compiled::key` of the last successful compile.
    pub key: u64,
    /// The graph of the last successful compile (what the host check reads).
    pub graph: Option<Arc<Graph>>,
    /// Counts the successful compiles of the file (a load or an editor's edit): what a check that
    /// follows the file compares.
    pub version: u64,
    /// The generated user module.
    pub wesl: Arc<str>,
    /// Times the file was compiled by the `Shader` loader (successfully or not).
    pub shader_loads: u32,
    /// Times the file was read by the material loader (as a `.pgraph` or through `graph:`).
    pub material_loads: u32,
}

/// Shared state of the loaders. A resource, cloned into each loader.
#[derive(Resource, Clone, Default)]
pub struct GraphRegistry(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    seen: HashMap<String, Seen>,
    /// Compiles since the last drain: `(file, diagnostics of that compile)`.
    compiled: Vec<(String, Vec<GraphDiagnostic>)>,
}

impl GraphRegistry {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What was last compiled of `path`.
    pub fn seen(&self, path: &str) -> Option<Seen> {
        self.with(|i| i.seen.get(path).cloned())
    }

    /// A compile of `path` (`text`, parsed as `graph`, compiled as `compiled`). A failure keeps
    /// the previous successful record (and counts the load).
    pub(crate) fn record_compile(
        &self,
        path: &str,
        text: &str,
        graph: &Graph,
        compiled: &Compiled,
        deps: &HashMap<String, String>,
    ) {
        let mut diags = compiled.diagnostics.clone();
        for d in &mut diags {
            // A diagnostic of a subgraph or a light graph already says which file it is in.
            match d.file.clone() {
                f if f.is_empty() || f == path => d.attach_source(path, text),
                f => {
                    if let Some(t) = deps.get(&f) {
                        d.attach_source(&f, t);
                    }
                }
            }
        }
        self.with(|i| {
            let s = i.seen.entry(path.to_string()).or_default();
            s.shader_loads += 1;
            if compiled.ok() {
                s.text = text.into();
                s.source_map = Arc::new(compiled.source_map.clone());
                s.nodes = Arc::new(graph.nodes.iter().map(|n| (n.id.clone(), n.src)).collect());
                s.key = compiled.key;
                s.wesl = compiled.wesl.as_str().into();
                s.graph = Some(Arc::new(graph.clone()));
                s.version += 1;
            }
            i.compiled.push((path.to_string(), diags));
        });
    }

    /// The editor compiled an edited copy of `path` (`text` is its canonical text, `graph` that
    /// text read back, so every node knows its line): the same record a load makes, so the
    /// source map and the diagnostics follow the shader the editor applied. Does not count as a
    /// load. A failure keeps the previous successful record.
    pub fn record_edit(&self, path: &str, text: &str, graph: &Graph, compiled: &Compiled) {
        let mut diags = compiled.diagnostics.clone();
        for d in &mut diags {
            if d.file.is_empty() || d.file == path {
                d.attach_source(path, text);
            }
        }
        self.with(|i| {
            let s = i.seen.entry(path.to_string()).or_default();
            if compiled.ok() {
                s.text = text.into();
                s.source_map = Arc::new(compiled.source_map.clone());
                s.nodes = Arc::new(graph.nodes.iter().map(|n| (n.id.clone(), n.src)).collect());
                s.key = compiled.key;
                s.wesl = compiled.wesl.as_str().into();
                s.graph = Some(Arc::new(graph.clone()));
                s.version += 1;
            }
            i.compiled.push((path.to_string(), diags));
        });
    }

    /// A load of `path` that failed before it compiled (it did not parse).
    pub(crate) fn record_failure(&self, path: &str, diags: Vec<GraphDiagnostic>) {
        self.with(|i| {
            i.seen.entry(path.to_string()).or_default().shader_loads += 1;
            i.compiled.push((path.to_string(), diags));
        });
    }

    /// The material loader read `path`.
    pub(crate) fn record_material(&self, path: &str, diags: Vec<GraphDiagnostic>) {
        self.with(|i| {
            i.seen.entry(path.to_string()).or_default().material_loads += 1;
            if !diags.is_empty() {
                i.compiled.push((path.to_string(), diags));
            }
        });
    }

    /// The graphs that name a typed host (`host: Some(..)`), by file, as last compiled.
    pub(crate) fn hosted(&self) -> Vec<(String, Seen)> {
        self.with(|i| {
            let mut v: Vec<(String, Seen)> = i
                .seen
                .iter()
                .filter(|(_, s)| s.graph.as_ref().is_some_and(|g| g.host.is_some()))
                .map(|(k, s)| (k.clone(), s.clone()))
                .collect();
            v.sort_by(|a, b| a.0.cmp(&b.0));
            v
        })
    }

    pub(crate) fn take_compiled(&self) -> Vec<(String, Vec<GraphDiagnostic>)> {
        self.with(|i| std::mem::take(&mut i.compiled))
    }
}

/// The diagnostics of every graph, by file: what the last compile of each reported, plus the
/// errors of the generated WESL (the gate's, naga's, the binding validation's) that the source map
/// turned back into a node. A successful compile of a file replaces its entry.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct GraphDiagnostics {
    /// File (asset path) to diagnostics.
    pub by_file: BTreeMap<String, Vec<GraphDiagnostic>>,
}

impl GraphDiagnostics {
    /// The diagnostics of `file`.
    pub fn of(&self, file: &str) -> &[GraphDiagnostic] {
        self.by_file.get(file).map_or(&[], Vec::as_slice)
    }

    /// The diagnostics on node `node` of `file`.
    pub fn on_node<'a>(
        &'a self,
        file: &str,
        node: &'a str,
    ) -> impl Iterator<Item = &'a GraphDiagnostic> {
        self.of(file)
            .iter()
            .filter(move |d| d.node.as_deref() == Some(node))
    }

    /// `true` if no file has an error.
    pub fn is_clean(&self) -> bool {
        self.by_file.values().flatten().all(|d| !d.is_error())
    }

    pub(crate) fn set(&mut self, file: &str, diags: Vec<GraphDiagnostic>) {
        if diags.is_empty() {
            self.by_file.remove(file);
        } else {
            self.by_file.insert(file.to_string(), diags);
        }
    }

    pub(crate) fn push(&mut self, file: &str, d: GraphDiagnostic) {
        let v = self.by_file.entry(file.to_string()).or_default();
        if !v.contains(&d) {
            v.push(d);
        }
    }
}
