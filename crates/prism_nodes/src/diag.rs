//! Diagnostics: a code, a node and a port, `file:line` and a `help` (proposal §3.1).

use std::fmt;

use crate::model::Src;

/// The diagnostic codes.
pub mod code {
    /// The file does not parse (syntax, an unknown field, a bad value).
    pub const SYNTAX: &str = "graph::syntax";
    /// The format `version` is newer than this Prism reads, or does not exist.
    pub const VERSION: &str = "graph::version";
    /// Duplicate ids, a missing or repeated output node.
    pub const STRUCTURE: &str = "graph::structure";
    /// A wire cycle.
    pub const CYCLE: &str = "graph::cycle";
    /// A wire whose type does not fit its port, or a bad constant.
    pub const TYPE: &str = "graph::type";
    /// A value used in a stage that cannot have it.
    pub const STAGE: &str = "graph::stage";
    /// A missing or unknown input, a wire from a missing node or port.
    pub const INPUT: &str = "graph::input";
    /// An unknown or changed library node, or a node the compiler does not know.
    pub const NODE: &str = "graph::node";
    /// An unknown or misused property.
    pub const PROPERTY: &str = "graph::property";
    /// A kind, contract or setting this compiler does not write yet.
    pub const CONTRACT: &str = "graph::contract";
    /// A subgraph problem (reserved for G3).
    pub const SUBGRAPH: &str = "graph::subgraph";
    /// An error of the generated WESL (the gate's, naga's, the binding validation's) that the
    /// source map turned back into a node, or into the generated function.
    pub const WESL: &str = "graph::wesl";
}

/// Severity of a [`GraphDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The graph does not compile.
    Error,
    /// The graph compiles, but something is probably wrong.
    Warning,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        })
    }
}

/// A problem found in a graph, with the node and the port it belongs to and where that node sits
/// in the `.pgraph`.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphDiagnostic {
    /// Error or warning.
    pub severity: Severity,
    /// One of [`code`].
    pub code: &'static str,
    /// The message.
    pub message: String,
    /// The node (its id).
    pub node: Option<String>,
    /// The port.
    pub port: Option<String>,
    /// The file the graph was read from (empty when unknown).
    pub file: String,
    /// 1-based line of the node (or of the port's wire) in the `.pgraph`, 0 when unknown.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// Length of the pointed-at text, for the underline.
    pub len: u32,
    /// The text of that line, for the snippet.
    pub snippet: Option<String>,
    /// What to do about it.
    pub help: Option<String>,
    /// A one-click fix the editor can offer (`Fix: use xy`).
    pub suggest: Option<Suggest>,
}

/// A fix a diagnostic carries as data: the editor turns it into a button and a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Suggest {
    /// Replace the mask of the `Swizzle` node with this one.
    Swizzle(String),
}

/// A mask that would be valid for a `Swizzle` over a vector of `width` components, close to
/// `mask`: the letters of one set (`xyzw` or `rgba`, the first letter chooses), those inside the
/// width, at most four. `None` when nothing of the mask can be kept or it is already valid.
pub fn suggest_swizzle(mask: &str, width: Option<u8>) -> Option<String> {
    let index = |c: char| "xyzw".find(c).or_else(|| "rgba".find(c));
    let rgba = mask.chars().next().is_some_and(|c| "rgba".contains(c));
    let letters: &str = if rgba { "rgba" } else { "xyzw" };
    let w = width.unwrap_or(4) as usize;
    let out: String = mask
        .chars()
        .filter_map(index)
        .filter(|&i| i < w)
        .take(4)
        .filter_map(|i| letters.chars().nth(i))
        .collect();
    (!out.is_empty() && out != mask).then_some(out)
}

impl GraphDiagnostic {
    /// An error with no position.
    pub fn error(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            node: None,
            port: None,
            file: String::new(),
            line: 0,
            col: 0,
            len: 0,
            snippet: None,
            help: None,
            suggest: None,
        }
    }

    /// A warning with no position.
    pub fn warning(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            ..Self::error(code, message)
        }
    }

    /// On `node`.
    pub fn on_node(mut self, node: &str, src: Src) -> Self {
        self.node = Some(node.to_string());
        self.at(src)
    }

    /// On the port `port` of `node`, pointing at the port's wire when it has a position.
    pub fn on_port(mut self, node: &str, port: &str, node_src: Src, port_src: Option<Src>) -> Self {
        self.node = Some(node.to_string());
        self.port = Some(port.to_string());
        match port_src.filter(Src::is_known) {
            Some(s) => self.at(s),
            None => self.at(node_src),
        }
    }

    /// At `src`.
    pub fn at(mut self, src: Src) -> Self {
        self.line = src.line;
        self.col = src.col;
        self.len = src.len;
        self
    }

    /// With a one-click fix.
    pub fn suggest(mut self, s: Suggest) -> Self {
        self.suggest = Some(s);
        self
    }

    /// With a `help:`.
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// `true` for an error.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// Sets the file and, from the text of the `.pgraph`, the snippet.
    pub fn attach_source(&mut self, file: &str, text: &str) {
        self.file = file.to_string();
        if self.line > 0 {
            self.snippet = text
                .lines()
                .nth(self.line as usize - 1)
                .map(|l| l.trim_end().to_string());
        }
    }
}

impl fmt::Display for GraphDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}[{}]: {}", self.severity, self.code, self.message)?;
        let file = if self.file.is_empty() {
            "<graph>"
        } else {
            &self.file
        };
        if self.line > 0 {
            write!(f, "\n  --> {file}:{}:{}", self.line, self.col.max(1))?;
        } else {
            write!(f, "\n  --> {file}")?;
        }
        if let Some(n) = &self.node {
            write!(f, " (node `{n}`")?;
            if let Some(p) = &self.port {
                write!(f, ", port `{p}`")?;
            }
            f.write_str(")")?;
        }
        if let (Some(snippet), true) = (&self.snippet, self.line > 0) {
            let num = self.line.to_string();
            let pad = " ".repeat(num.len());
            let col = self.col.max(1) as usize - 1;
            write!(f, "\n{pad} |\n{num} | {snippet}\n{pad} | ")?;
            f.write_str(&" ".repeat(col))?;
            f.write_str(&"^".repeat(self.len.max(1) as usize))?;
        }
        if let Some(h) = &self.help {
            write!(f, "\n   = help: {h}")?;
        }
        Ok(())
    }
}

/// A problem reading the file, with line and column.
#[derive(Clone, Debug, PartialEq)]
pub struct FormatError {
    /// The code: [`code::SYNTAX`] or [`code::VERSION`].
    pub code: &'static str,
    /// Message.
    pub message: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// Length of the pointed-at text.
    pub len: u32,
    /// What to do about it ("did you mean ...").
    pub help: Option<String>,
}

impl FormatError {
    /// The error as a diagnostic of `file` (`text` fills the snippet).
    pub fn diagnostic(&self, file: &str, text: &str) -> GraphDiagnostic {
        let mut d = GraphDiagnostic::error(self.code, self.message.clone()).at(Src {
            line: self.line,
            col: self.col,
            len: self.len,
        });
        d.help = self.help.clone();
        d.attach_source(file, text);
        d
    }
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.message)?;
        if let Some(h) = &self.help {
            write!(f, " ({h})")?;
        }
        Ok(())
    }
}

impl std::error::Error for FormatError {}

/// Edit distance (Levenshtein, with an adjacent swap counting as one edit: `modle` is one edit
/// from `model`).
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, c) in rows[0].iter_mut().enumerate() {
        *c = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (rows[i - 1][j - 1] + cost)
                .min(rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = d;
        }
    }
    rows[a.len()][b.len()]
}

/// Closest candidate to `name` (rustc-style "did you mean"): edit distance up to
/// `max(1, len / 3)`, or a difference in letter case only.
pub fn did_you_mean<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let limit = (name.chars().count() / 3).max(1);
    candidates
        .into_iter()
        .filter(|c| *c != name)
        .filter_map(|c| {
            let d = if c.eq_ignore_ascii_case(name) {
                0
            } else {
                edit_distance(name, c)
            };
            (d <= limit).then_some((d, c))
        })
        .min_by_key(|(d, _)| *d)
        .map(|(_, c)| c)
}

/// `did you mean `x`?` followed by the list of candidates, as one help text. A long list (an
/// op, a type) is left out when there is a suggestion: the suggestion is the answer.
pub fn suggestion<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str> + Clone,
    what: &str,
) -> String {
    let list: Vec<&str> = candidates.clone().into_iter().collect();
    match did_you_mean(name, candidates) {
        Some(s) if list.len() > 12 => format!("did you mean `{s}`?"),
        Some(s) => format!("did you mean `{s}`? {what}: {}", list.join(", ")),
        None => format!("{what}: {}", list.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_the_closest_name() {
        assert_eq!(did_you_mean("Mull", ["Mul", "Max"]), Some("Mul"));
        assert_eq!(did_you_mean("zzzz", ["Mul", "Max"]), None);
        assert_eq!(did_you_mean("mul", ["Mul"]), Some("Mul"));
    }

    #[test]
    fn renders_like_rustc() {
        let mut d = GraphDiagnostic::error(code::TYPE, "`Mul` input `b` takes `f32`")
            .on_port(
                "base",
                "b",
                Src {
                    line: 11,
                    col: 5,
                    len: 60,
                },
                Some(Src {
                    line: 11,
                    col: 56,
                    len: 14,
                }),
            )
            .help("sample the texture first (`SampleTexture2d`)");
        d.attach_source(
            "materials/moss_stone.pgraph",
            &"\n".repeat(10).add_line("        (id: \"base\", op: Mul)"),
        );
        let s = d.to_string();
        assert!(s.starts_with("error[graph::type]: "), "{s}");
        assert!(s.contains("--> materials/moss_stone.pgraph:11:56 (node `base`, port `b`)"));
        assert!(s.contains("11 |         (id: \"base\""));
        assert!(s.contains("= help: sample the texture first"));
    }

    trait AddLine {
        fn add_line(self, l: &str) -> String;
    }
    impl AddLine for String {
        fn add_line(mut self, l: &str) -> String {
            self.push_str(l);
            self
        }
    }
}
