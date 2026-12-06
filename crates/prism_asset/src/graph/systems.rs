//! The systems of the graph integration: diagnostics out as `ShaderError`, `ShaderError` of the
//! generated text back to a node.

use bevy::asset::AssetPath;
use bevy::prelude::*;
use prism_nodes::{GraphDiagnostic, Severity, code};
use prism_shader::{ShaderDiagnostic, ShaderError, ShaderSeverity, SourceLocation};

use super::library::{NodeLibrary, library_problems};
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
        // naga names the function, not the statement: for an error that quotes a member (`invalid
        // field accessor `heat``, a particle graph that writes an attribute the layout lacks) the
        // generated line that uses it is the one the node wrote.
        let located = seen.source_map.lookup(line, d.column).or_else(|| {
            // Only an attribute of a particle graph's layout: a member of anything else (a
            // material's `params`) has its own, better, diagnostics.
            let attributes: Vec<&str> = match seen.graph.as_deref().map(|g| &g.kind) {
                Some(prism_nodes::Kind::Particle { attributes, .. }) => {
                    attributes.iter().map(|a| a.name.as_str()).collect()
                }
                _ => Vec::new(),
            };
            member_line(&seen.wesl, line, first, &attributes)
                .and_then(|l| seen.source_map.lookup(l, None))
        });
        match located {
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

/// The first line at or after `from` (1-based) of the generated text that reads or writes the
/// member quoted in `message` (`.heat`, as in `p.heat = ..`).
fn member_line(wesl: &str, from: u32, message: &str, members: &[&str]) -> Option<u32> {
    let start = message.find('`')? + 1;
    let name = &message[start..start + message[start..].find('`')?];
    if !members.contains(&name) {
        return None;
    }
    let needle = format!(".{name}");
    wesl.lines()
        .enumerate()
        .skip(from.saturating_sub(1) as usize)
        .find_map(|(i, l)| {
            let at = l.find(&needle)?;
            let after = l[at + needle.len()..].chars().next();
            (!after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')).then_some(i as u32 + 1)
        })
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

/// The node library's scan errors and notes as `ShaderError`s (prism-c9z.40), so the Errors
/// panel and the overlay see them next to the graphs' own: a module that does not parse is
/// an error at its line (the library keeps its last good nodes), and a scan note is a warning.
/// Each distinct problem is raised once, when the library changes.
pub(super) fn raise_library_problems(
    library: Res<NodeLibrary>,
    mut out: MessageWriter<ShaderError>,
    mut generation: Local<u64>,
    mut seen: Local<std::collections::BTreeSet<String>>,
) {
    let g = library.generation();
    if *generation == g {
        return;
    }
    *generation = g;
    // The notes of the built-in libraries are known and curated; the ones of the user's files are
    // what the author needs to see.
    let problems: Vec<_> = library_problems(&library)
        .into_iter()
        .filter(|p| !p.note || p.module.starts_with("package::"))
        .collect();
    // A problem that is gone can be raised again if it comes back.
    let now: std::collections::BTreeSet<String> = problems
        .iter()
        .map(|p| format!("{}:{}:{}:{}", p.file, p.line, p.note, p.message))
        .collect();
    seen.retain(|k| now.contains(k));
    for p in problems {
        let key = format!("{}:{}:{}:{}", p.file, p.line, p.note, p.message);
        if !seen.insert(key) {
            continue;
        }
        let d = if p.note {
            ShaderDiagnostic::warning(p.message.clone()).with_code("node::scan")
        } else {
            ShaderDiagnostic::error(p.message.clone())
                .with_code("node::scan")
                .with_help("the module keeps its last good nodes until it parses again")
        };
        let d = if p.line > 0 {
            d.with_location(Some(SourceLocation {
                file: p.file.clone(),
                line: p.line as u32,
                column: (p.col > 0).then_some(p.col as u32),
                snippet: None,
            }))
        } else {
            d.with_file(p.file.clone())
        };
        let d = match &p.function {
            Some(f) => d.with_label(format!("function `{f}`")),
            None => d,
        };
        out.write(ShaderError(d));
    }
}
