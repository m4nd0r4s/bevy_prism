//! The Problems list (session G6, proposal §3.1 and §4.4): everything that is wrong with the open
//! graph and with what it uses, as plain data the Nodes tab draws and a test reads.
//!
//! | Source | What |
//! |---|---|
//! | the open graph | the diagnostics of its last compile (immediate, before the debounce) and the errors of the generated WESL that the source map turned back into a node (`graph::wesl`, from [`GraphDiagnostics`]) |
//! | its dependencies | the diagnostics of the subgraphs and the shared light graph it names (each in its own file: the entry opens that file), and a dependency that does not parse |
//! | the node library | modules that do not parse and scan notes ([`prism_asset::library_problems`]) |
//!
//! An entry that names a node of the open graph selects and frames it when clicked (the node also
//! shows a badge); one in another file opens that file. A `graph::stage` error of a value a light
//! chain cannot have carries the one-click fix [`Fix::RouteThroughCustom`] (§3.5).

use std::collections::BTreeSet;

use prism_asset::{GraphDiagnostics, NodeLibrary, library_problems};
use prism_nodes::{Dependency, Severity, code, dependencies};

use super::PgraphIndex;
use super::editor::{GraphEditor, Session};

/// Where a problem comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProblemSource {
    /// The open graph.
    Graph,
    /// A subgraph or a shared light graph it uses (another file).
    Dependency,
    /// The generated WESL (the gate, naga, the binding validation), mapped to a node.
    Wesl,
    /// The node library.
    Library,
}

/// A one-click fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Route the value of `node` into the light chains through `SurfaceOutput.custom`.
    RouteThroughCustom {
        /// The node the error names.
        node: String,
    },
    /// Set `settings.normal_space` to `World`: a world-space normal reaches `SurfaceOutput.normal`
    /// (prism-c9z.43).
    SetNormalSpaceWorld,
    /// Replace the mask of the `Swizzle` node with a valid one (`Fix: use xy`, prism-az1.83).
    SetSwizzle {
        /// The node.
        node: String,
        /// The mask to write.
        mask: String,
    },
}

/// One entry of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// Error or warning (a scan note is a warning).
    pub severity: Severity,
    /// `graph::type`, `node::scan`, ..
    pub code: String,
    /// What is wrong.
    pub message: String,
    /// What to do about it.
    pub help: Option<String>,
    /// The file it is in (the open graph's path, a dependency, a `.wesl`, a `.nodes.ron`).
    pub file: String,
    /// 1-based line in that file (0 when unknown).
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// The node, when it names one (of the graph in `file`).
    pub node: Option<String>,
    /// The port.
    pub port: Option<String>,
    /// Where it comes from.
    pub source: ProblemSource,
    /// A fix the editor offers.
    pub fix: Option<Fix>,
}

impl Problem {
    /// An error (not a warning).
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// The entry is about a node of the graph that is open (`path`): clicking selects it.
    pub fn is_in(&self, path: &str) -> bool {
        self.node.is_some() && self.file == path
    }

    /// `file:line` for the "Open ..." action.
    pub fn location(&self) -> String {
        if self.line > 0 {
            format!("{}:{}", self.file, self.line)
        } else {
            self.file.clone()
        }
    }
}

fn from_diag(d: &prism_nodes::GraphDiagnostic, own: &str, source: ProblemSource) -> Problem {
    let file = if d.file.is_empty() { own } else { &d.file };
    let fix = (d.code == code::STAGE
        && d.is_error()
        && d.help
            .as_deref()
            .is_some_and(|h| h.contains("SurfaceOutput.custom")))
    .then(|| d.node.clone().map(|node| Fix::RouteThroughCustom { node }))
    .flatten()
    .or_else(|| {
        (d.code == code::CONTRACT
            && d.help.as_deref() == Some(prism_nodes::compile::NORMAL_SPACE_HELP))
        .then_some(Fix::SetNormalSpaceWorld)
    })
    .or_else(|| match (&d.suggest, &d.node) {
        (Some(prism_nodes::Suggest::Swizzle(mask)), Some(node)) => Some(Fix::SetSwizzle {
            node: node.clone(),
            mask: mask.clone(),
        }),
        _ => None,
    });
    Problem {
        severity: d.severity,
        code: d.code.to_string(),
        message: d.message.clone(),
        help: d.help.clone(),
        file: file.to_string(),
        line: d.line,
        col: d.col,
        node: d.node.clone(),
        port: d.port.clone(),
        source: if d.file.is_empty() || d.file == own {
            source
        } else {
            ProblemSource::Dependency
        },
        fix,
    }
}

/// The files `s` reaches through its dependencies (subgraphs, a shared light graph), by asset
/// path, in the order found.
fn dependency_files(editor: &GraphEditor, index: &PgraphIndex, s: &Session) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(s.path.clone());
    let mut stack: Vec<String> = dependencies(&s.graph)
        .into_iter()
        .filter_map(|d| match d {
            Dependency::Graph(p) => Some(p),
            Dependency::LightModule(_) => None,
        })
        .collect();
    while let Some(p) = stack.pop() {
        if !seen.insert(p.clone()) {
            continue;
        }
        let g = editor
            .session(&p)
            .map(|x| &x.graph)
            .or_else(|| index.get(&p).and_then(|f| f.graph.as_deref()));
        if let Some(g) = g {
            stack.extend(dependencies(g).into_iter().filter_map(|d| match d {
                Dependency::Graph(p) => Some(p),
                Dependency::LightModule(_) => None,
            }));
        }
        out.push(p);
    }
    out
}

/// Every problem of the open graph, its dependencies and the node library: errors first, then
/// warnings, each group in file and line order. Empty when no graph is open.
pub fn problems(
    editor: &GraphEditor,
    index: &PgraphIndex,
    diagnostics: Option<&GraphDiagnostics>,
    library: Option<&NodeLibrary>,
) -> Vec<Problem> {
    let mut out: Vec<Problem> = Vec::new();
    let push = |p: Problem, out: &mut Vec<Problem>| {
        let dup = out.iter().any(|q| {
            q.file == p.file && q.line == p.line && q.code == p.code && q.message == p.message
        });
        if !dup {
            out.push(p);
        }
    };
    if let Some(s) = editor.current() {
        for d in &s.diagnostics {
            push(from_diag(d, &s.path, ProblemSource::Graph), &mut out);
        }
        // The errors of the generated text that a later stage found, mapped to a node.
        if let Some(gd) = diagnostics {
            for d in gd.of(&s.path).iter().filter(|d| d.code == code::WESL) {
                push(from_diag(d, &s.path, ProblemSource::Wesl), &mut out);
            }
        }
        for dep in dependency_files(editor, index, s) {
            // A dependency open in the editor has its own, fresher diagnostics.
            let own: &[prism_nodes::GraphDiagnostic] = match editor.session(&dep) {
                Some(x) => &x.diagnostics,
                None => diagnostics.map_or(&[], |g| g.of(&dep)),
            };
            for d in own {
                let mut p = from_diag(d, &dep, ProblemSource::Dependency);
                p.source = ProblemSource::Dependency;
                p.fix = None;
                push(p, &mut out);
            }
            if let Some(e) = index.get(&dep).and_then(|f| f.error.clone())
                && editor.session(&dep).is_none()
            {
                push(
                    Problem {
                        severity: Severity::Error,
                        code: code::SYNTAX.to_string(),
                        message: e.lines().next().unwrap_or_default().to_string(),
                        help: Some("the file does not parse: open it and fix it".into()),
                        file: dep.clone(),
                        line: 0,
                        col: 0,
                        node: None,
                        port: None,
                        source: ProblemSource::Dependency,
                        fix: None,
                    },
                    &mut out,
                );
            }
        }
    }
    if let Some(lib) = library {
        // The notes of the built-in libraries are curated; the ones of the user's own modules
        // (`package::..`) are what the author needs to see. Errors are always shown.
        for p in library_problems(lib)
            .into_iter()
            .filter(|p| !p.note || p.module.starts_with("package::"))
        {
            push(
                Problem {
                    severity: if p.note {
                        Severity::Warning
                    } else {
                        Severity::Error
                    },
                    code: "node::scan".into(),
                    message: match &p.function {
                        Some(f) => format!("`{f}`: {}", p.message),
                        None => p.message,
                    },
                    help: (!p.note).then(|| {
                        "the module keeps its last good nodes until it parses again".into()
                    }),
                    file: p.file,
                    line: p.line as u32,
                    col: p.col as u32,
                    node: None,
                    port: None,
                    source: ProblemSource::Library,
                    fix: None,
                },
                &mut out,
            );
        }
    }
    out.sort_by(|a, b| {
        (!a.is_error(), a.file.as_str(), a.line).cmp(&(!b.is_error(), b.file.as_str(), b.line))
    });
    out
}

/// How many errors and warnings there are.
pub fn counts(list: &[Problem]) -> (usize, usize) {
    let e = list.iter().filter(|p| p.is_error()).count();
    (e, list.len() - e)
}
