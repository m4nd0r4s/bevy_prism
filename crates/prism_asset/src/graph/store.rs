//! The files a graph names besides itself, read by a loader (proposal §3.1, pass 1: "subgraphs
//! through a `GraphStore` (the asset reads of the loader), so a subgraph is a loader dependency and
//! reloads its users").
//!
//! A graph names subgraphs (`Subgraph("..")` nodes), a shared light graph (`model: Graph("..")`) and
//! a hand-written light module (`light: Wesl("..")`). [`gather`] reads them through
//! [`LoadContext::read_asset_bytes`], which makes each one a **loader dependency**: editing a
//! subgraph reloads every graph, as a `Shader` and as a material, that uses it. Subgraphs can call
//! subgraphs, so it asks again until nothing is missing.

use std::collections::{BTreeSet, HashMap};

use bevy::asset::{AssetPath, LoadContext};
use prism_nodes::store::light_module;
use prism_nodes::{Dependency, Graph, GraphDiagnostic, GraphStore};

/// What [`gather`] read.
pub(crate) struct Gathered {
    /// The graphs and the light module the compile needs.
    pub store: GraphStore,
    /// The text of every file read, by asset path (for the snippets of diagnostics).
    pub texts: HashMap<String, String>,
    /// Problems reading the files: a syntax error in a subgraph, a light module that does not
    /// parse. A file that could not be read at all is left out of the store, and the compile
    /// reports it as not found.
    pub diags: Vec<GraphDiagnostic>,
}

/// Reads everything `graph` names, and everything those graphs name in turn.
pub(crate) async fn gather(ctx: &mut LoadContext<'_>, graph: &Graph) -> Gathered {
    let mut out = Gathered {
        store: GraphStore::new(),
        texts: HashMap::new(),
        diags: Vec::new(),
    };
    let mut tried: BTreeSet<Dependency> = BTreeSet::new();
    loop {
        let missing: Vec<Dependency> = out
            .store
            .missing(graph)
            .into_iter()
            .filter(|d| !tried.contains(d))
            .collect();
        if missing.is_empty() {
            return out;
        }
        for dep in missing {
            tried.insert(dep.clone());
            let path = dep.path().to_string();
            let Ok(bytes) = ctx.read_asset_bytes(AssetPath::from(path.clone())).await else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            match &dep {
                Dependency::Graph(_) => match prism_nodes::parse(&text) {
                    Ok(g) => out.store.insert(&path, g),
                    Err(e) => out.diags.push(e.diagnostic(&path, &text)),
                },
                Dependency::LightModule(_) => match light_module(&path, &text) {
                    Ok(m) => out.store.insert_light_module(m),
                    Err(e) => out.diags.push(
                        GraphDiagnostic::error(prism_nodes::code::CONTRACT, e)
                            .help("the module `light: Wesl(..)` forwards to must parse"),
                    ),
                },
            }
            out.texts.insert(path, text);
        }
    }
}
