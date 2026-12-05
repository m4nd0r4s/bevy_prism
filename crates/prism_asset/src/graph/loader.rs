//! `.pgraph` as a `Shader`: the graph compiled to the text of a user module. The `Shader` is
//! `Shader::from_wesl(text, path)`, so its import path is the path without the extension (Bevy
//! drops any extension) and the file is a shader source like a `.wesl` (spike G0, finding 1).

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use bevy::shader::ShaderImport;
use prism_nodes::{CompileOptions, compile, parse};
use std::fmt;

use super::library::{NodeLibrary, imported_user_modules, sidecar_file};
use super::registry::GraphRegistry;

/// A graph that could not be loaded as a shader. The text is the first error in rustc format;
/// every diagnostic is in [`GraphDiagnostics`](super::GraphDiagnostics) and raised as a
/// `ShaderError`.
#[derive(Debug)]
pub struct GraphLoadError(pub String);

impl fmt::Display for GraphLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GraphLoadError {}

/// The path as the diagnostics and the registry spell it (`/` separators).
pub(crate) fn path_key(path: &AssetPath<'_>) -> String {
    path.path().to_string_lossy().replace('\\', "/")
}

/// The loader of `.pgraph` for [`Shader`] (the only loader that claims the extension; the
/// material loader is picked by its asset type, so a plugin's order never decides which one runs,
/// prism-c9z.23).
#[derive(TypePath)]
pub struct PgraphShaderLoader {
    /// What the loaders remember.
    pub registry: GraphRegistry,
    /// The node library: the signatures `Call` nodes may name (shared with the resource).
    pub library: NodeLibrary,
}

impl AssetLoader for PgraphShaderLoader {
    type Asset = Shader;
    type Settings = ();
    type Error = GraphLoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<Shader, GraphLoadError> {
        let path = path_key(ctx.path());
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| GraphLoadError(format!("{path}: {e}")))?;
        let text = String::from_utf8(bytes).map_err(|e| GraphLoadError(format!("{path}: {e}")))?;
        let graph = match parse(&text) {
            Ok(g) => g,
            Err(e) => {
                let d = e.diagnostic(&path, &text);
                let msg = d.to_string();
                self.registry.record_failure(&path, vec![d]);
                return Err(GraphLoadError(msg));
            }
        };
        // The user modules the graph calls: read here (a loader dependency, so editing one reloads
        // the graph) and scanned before the compile, so a function with `/// @node` is known the
        // first time. Then the graph's calls are recorded, so a later change of one of those
        // functions' ports reloads it.
        let (calls, modules) = imported_user_modules(&graph);
        for (module, file) in &modules {
            let Ok(bytes) = ctx.read_asset_bytes(AssetPath::from(file.clone())).await else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let sidecar = ctx
                .read_asset_bytes(AssetPath::from(sidecar_file(file)))
                .await
                .ok()
                .map(|b| String::from_utf8_lossy(&b).into_owned());
            self.library.watch(module);
            if let Err(e) = self.library.scan_module(module, &text, sidecar.as_deref()) {
                warn!("node library: {e}");
            }
        }
        self.library.record_uses(&path, calls);
        let library = self.library.snapshot();
        // The subgraphs, the shared light graph and the light module the graph names: read here,
        // so each is a loader dependency (editing one reloads this graph).
        let gathered = super::store::gather(ctx, &graph).await;
        let mut compiled = compile(
            &graph,
            &library,
            &CompileOptions {
                path: path.clone(),
                store: gathered.store,
                ..Default::default()
            },
        );
        compiled.diagnostics.extend(gathered.diags);
        self.registry
            .record_compile(&path, &text, &graph, &compiled, &gathered.texts);
        if !compiled.ok() {
            let mut first = compiled.errors().next().expect("not ok").clone();
            match gathered.texts.get(&first.file) {
                Some(t) if !first.file.is_empty() => {
                    let f = first.file.clone();
                    first.attach_source(&f, t);
                }
                _ => first.attach_source(&path, &text),
            }
            return Err(GraphLoadError(first.to_string()));
        }
        let mut shader = Shader::from_wesl(compiled.wesl, path.clone());
        // The user modules the graph imports (`Call` nodes of user libraries): the same scan as
        // `bevy_shader`'s `ShaderLoader`, so editing one of them reloads the graph (prism-c9z.27).
        let candidates: Vec<String> = shader
            .imports
            .iter()
            .filter_map(|import| match import {
                ShaderImport::AssetPath(p) => Some(format!("{}.wesl", p.trim_start_matches('/'))),
                ShaderImport::Custom(_) => None,
            })
            .collect();
        for file in candidates {
            if ctx
                .read_asset_bytes(AssetPath::from(file.clone()))
                .await
                .is_ok()
            {
                shader
                    .file_dependencies
                    .push(ctx.load(AssetPath::from(file)));
            }
        }
        Ok(shader)
    }

    fn extensions(&self) -> &[&str] {
        &["pgraph"]
    }
}
