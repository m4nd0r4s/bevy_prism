//! What a compile may need besides the graph it compiles (proposal §3.1, pass 1, "a `GraphStore`
//! (the asset reads of the loader)"): the subgraphs it calls, the shared `kind: Light` graph its
//! `model: Graph("path")` names and the facts about the hand-written light module its
//! `model: Custom` forwards to.
//!
//! The compiler never reads a file. A loader reads the files a graph names ([`dependencies`]),
//! puts the parsed graphs in a [`GraphStore`], and asks again until [`GraphStore::missing`] is
//! empty; every file it read is a loader dependency, so editing one recompiles the graphs that use
//! it. All paths are asset paths, relative to the asset root (`materials/lib/wet_grade.pgraph`).

use std::collections::BTreeMap;

use crate::model::{Graph, LightRef, Model, Op};

/// A file a graph names and a compile needs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dependency {
    /// A `.pgraph`: a `Subgraph("..")` node, or a `model: Graph("..")` light graph.
    Graph(String),
    /// The hand-written light module of `model: Custom` (`light: Wesl("..")`).
    LightModule(String),
}

impl Dependency {
    /// The asset path.
    pub fn path(&self) -> &str {
        match self {
            Dependency::Graph(p) | Dependency::LightModule(p) => p,
        }
    }
}

/// The files `graph` names directly: its subgraphs, its shared light graph and its hand-written
/// light module, sorted and without repeats.
pub fn dependencies(graph: &Graph) -> Vec<Dependency> {
    let mut out: Vec<Dependency> = graph
        .nodes
        .iter()
        .filter_map(|n| match &n.op {
            Op::Subgraph(p) => Some(Dependency::Graph(p.clone())),
            _ => None,
        })
        .collect();
    if let Model::Graph(Some(p)) = &graph.settings.model {
        out.push(Dependency::Graph(p.clone()));
    }
    if let Some(LightRef::Wesl(p)) = &graph.settings.light {
        out.push(Dependency::LightModule(p.clone()));
    }
    out.sort();
    out.dedup();
    out
}

/// What the compiler needs to know of a hand-written light module (`light: Wesl("..")`): where it
/// is as a WESL module, and whether it declares `light()` and `ambient()` with the `light@1`
/// signatures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LightModule {
    /// The asset path (`materials/toon_light.wesl`).
    pub path: String,
    /// The WESL path of the module (`package::materials::toon_light`).
    pub module: String,
    /// It declares `fn light(l: LightInput, s: Surface) -> vec3<f32>`.
    pub has_light: bool,
    /// It declares `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>`.
    pub has_ambient: bool,
}

/// The WESL path of a user module: `materials/toon_light.wesl` is
/// `package::materials::toon_light` (Bevy's `wesl_module_path`).
pub fn module_path(asset_path: &str) -> String {
    let p = asset_path.trim_start_matches('/');
    let p = p
        .strip_suffix(".wesl")
        .or_else(|| p.strip_suffix(".wgsl"))
        .or_else(|| p.strip_suffix(".pgraph"))
        .unwrap_or(p);
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    format!("package::{}", parts.join("::"))
}

/// Reads the WESL `text` of the light module `path`: which of `light()` and `ambient()` it
/// declares. A syntax error is returned as text.
pub fn light_module(path: &str, text: &str) -> Result<LightModule, String> {
    use wgsl_parse::syntax::GlobalDeclaration;
    let unit = wgsl_parse::parse_str(text).map_err(|e| format!("{path}: {}", e.error))?;
    let declares = |name: &str, first: &str| {
        unit.global_declarations.iter().any(|d| match &**d {
            GlobalDeclaration::Function(f) => {
                f.ident.name().as_str() == name
                    && f.parameters.len() == 2
                    && f.parameters[0].ty.ident.name().as_str() == first
                    && f.parameters[1].ty.ident.name().as_str() == "Surface"
            }
            _ => false,
        })
    };
    Ok(LightModule {
        path: path.to_string(),
        module: module_path(path),
        has_light: declares("light", "LightInput"),
        has_ambient: declares("ambient", "AmbientInput"),
    })
}

/// The graphs and light modules a compile can reach, by asset path.
#[derive(Clone, Debug, Default)]
pub struct GraphStore {
    graphs: BTreeMap<String, Graph>,
    light_modules: BTreeMap<String, LightModule>,
}

impl GraphStore {
    /// An empty store: every `Subgraph` node and every `model: Graph("..")` is unresolved.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds (or replaces) the graph read from `path`.
    pub fn insert(&mut self, path: &str, graph: Graph) {
        self.graphs.insert(path.to_string(), graph);
    }

    /// Adds (or replaces) a hand-written light module.
    pub fn insert_light_module(&mut self, module: LightModule) {
        self.light_modules.insert(module.path.clone(), module);
    }

    /// The graph read from `path`.
    pub fn get(&self, path: &str) -> Option<&Graph> {
        self.graphs.get(path)
    }

    /// The light module read from `path`.
    pub fn light_module(&self, path: &str) -> Option<&LightModule> {
        self.light_modules.get(path)
    }

    /// The graphs in the store, by path.
    pub fn graphs(&self) -> impl Iterator<Item = (&str, &Graph)> {
        self.graphs.iter().map(|(p, g)| (p.as_str(), g))
    }

    /// What `graph` and every graph in the store name that the store does not hold yet: the
    /// loader reads these and asks again until it is empty (a subgraph can call another).
    pub fn missing(&self, graph: &Graph) -> Vec<Dependency> {
        let mut out: Vec<Dependency> = dependencies(graph);
        for g in self.graphs.values() {
            out.extend(dependencies(g));
        }
        out.retain(|d| match d {
            Dependency::Graph(p) => !self.graphs.contains_key(p),
            Dependency::LightModule(p) => !self.light_modules.contains_key(p),
        });
        out.sort();
        out.dedup();
        out
    }
}
