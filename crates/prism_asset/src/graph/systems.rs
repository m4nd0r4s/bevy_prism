//! The systems of the graph integration: diagnostics out as `ShaderError`, `ShaderError` of the
//! generated text back to a node.

use bevy::asset::AssetPath;
use bevy::prelude::*;
use prism_nodes::{GraphDiagnostic, Severity, code};
use prism_shader::{ShaderDiagnostic, ShaderError, ShaderSeverity, SourceLocation};

use super::registry::{GraphDiagnostics, GraphRegistry};
use crate::chain::{self, ChainFile};
use crate::doc::MatDoc;
use crate::error::MatError;

/// A graph diagnostic as a shader diagnostic that points at the node's line in the `.pgraph`.
pub(crate) fn shader_diagnostic(d: &GraphDiagnostic, file: &str) -> ShaderDiagnostic {
    let mut s = match d.severity {
        Severity::Error => ShaderDiagnostic::error(d.message.clone()),
        Severity::Warning => ShaderDiagnostic::warning(d.message.clone()),
    }
    .with_code(d.code);
    // A node of a subgraph or of a shared light graph is in that file, not in the graph compiled.
    let file = if d.file.is_empty() { file } else { &d.file };
    s = if d.line > 0 {
        s.with_location(Some(SourceLocation {
            file: file.to_string(),
            line: d.line,
            column: Some(d.col.max(1)),
            snippet: d.snippet.clone(),
        }))
    } else {
        s.with_file(file)
    };
    if let Some(n) = &d.node {
        s = s.with_label(match &d.port {
            Some(p) => format!("node `{n}`, port `{p}`"),
            None => format!("node `{n}`"),
        });
    }
    if let Some(h) = &d.help {
        s = s.with_help(h.clone());
    }
    s
}

/// What the loaders compiled since the last frame: the resource the editor reads and a
/// `ShaderError` for each diagnostic.
pub(super) fn raise_graph_diagnostics(
    registry: Res<GraphRegistry>,
    mut diags: ResMut<GraphDiagnostics>,
    mut out: MessageWriter<ShaderError>,
    mut last: Local<std::collections::HashMap<String, Vec<GraphDiagnostic>>>,
) {
    for (file, list) in registry.take_compiled() {
        // Bevy retries a failed reload as an untyped load, which compiles the graph again: the
        // same errors are raised once, until the file compiles differently.
        if last.get(&file) != Some(&list) {
            for d in &list {
                out.write(ShaderError(shader_diagnostic(d, &file)));
            }
            last.insert(file.clone(), list.clone());
        }
        diags.set(&file, list);
    }
}

/// A `ShaderError` of a generated shader (the gate's, naga's, the binding validation's) back to a
/// node through the source map of the graph that produced the text. Errors the graph compiler
/// raised itself (`graph::*`) already point at the `.pgraph`.
///
/// naga's validation errors name the function (`fn surface`, column 1), which no node owns: they
/// are kept, as "in the generated `surface()`", for the Code view. Every type error is found by
/// the compiler's own pass before naga sees the text (prism-c9z.25).
pub(super) fn map_shader_errors(
    mut errors: MessageReader<ShaderError>,
    registry: Res<GraphRegistry>,
    mut diags: ResMut<GraphDiagnostics>,
) {
    for ShaderError(d) in errors.read() {
        let Some(file) = d.file.as_deref().filter(|f| f.ends_with(".pgraph")) else {
            continue;
        };
        if d.code.as_deref().is_some_and(|c| c.starts_with("graph::")) {
            continue;
        }
        let (Some(seen), Some(line)) = (registry.seen(file), d.line) else {
            continue;
        };
        let first = d.message.lines().next().unwrap_or_default();
        let mut g = match d.severity {
            ShaderSeverity::Error => GraphDiagnostic::error(code::WESL, first),
            ShaderSeverity::Warning => GraphDiagnostic::warning(code::WESL, first),
        };
        match seen.source_map.lookup(line, d.column) {
            Some((node, port)) => {
                let src = seen.nodes.get(&node).copied().unwrap_or_default();
                g = match &port {
                    Some(p) => g.on_port(&node, p, src, None),
                    None => g.on_node(&node, src),
                };
                g.message = format!("{first} (generated line {line})");
            }
            None => {
                g.message = format!("{first} (in the generated code, line {line})");
                g = g.help(
                    "this error is not tied to one node (naga names the function): read the generated code",
                );
            }
        }
        if g.help.is_none() {
            g.help = d.help.first().cloned();
        }
        g.attach_source(file, &seen.text);
        diags.push(file, g);
    }
}

/// The `graph:` of a `.mat.ron` chain (child first), resolved against the file that declares it.
pub(crate) fn chain_graph(chain: &[ChainFile]) -> Result<Option<AssetPath<'static>>, MatError> {
    for c in chain {
        let file = c.path.to_string();
        let doc = MatDoc::parse(&c.src).map_err(|e| MatError::doc(&file, e))?;
        if let Some(g) = doc.string("graph").map_err(|e| MatError::doc(&file, e))? {
            return Ok(Some(chain::resolve_path(&c.path, &g)));
        }
    }
    Ok(None)
}
