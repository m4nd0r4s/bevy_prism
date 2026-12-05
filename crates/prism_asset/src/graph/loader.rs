//! `.pgraph` as a `Shader`: the graph compiled to the text of a user module. The `Shader` is
//! `Shader::from_wesl(text, path)`, so its import path is the path without the extension (Bevy
//! drops any extension) and the file is a shader source like a `.wesl` (spike G0, finding 1).

use std::fmt;
use std::sync::Arc;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use bevy::shader::ShaderImport;
use prism_nodes::{CompileOptions, NodeLibrary, compile, parse};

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
    /// The signatures `Call` nodes may name.
    pub library: Arc<NodeLibrary>,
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
        let compiled = compile(
            &graph,
            &self.library,
            &CompileOptions {
                path: path.clone(),
                ..Default::default()
            },
        );
        self.registry
            .record_compile(&path, &text, &graph, &compiled);
        if !compiled.ok() {
            let mut first = compiled.errors().next().expect("not ok").clone();
            first.attach_source(&path, &text);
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
