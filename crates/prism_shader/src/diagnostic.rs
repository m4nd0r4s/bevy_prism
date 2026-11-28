//! rustc-style shader diagnostics (proposal §5.5).

use std::fmt;

use bevy::prelude::*;

/// Severity of a [`ShaderDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ShaderSeverity {
    /// Error: the shader does not compile or is not compatible with the Rust side.
    #[default]
    Error,
    /// Warning: the shader works, but something is probably wrong.
    Warning,
}

impl fmt::Display for ShaderSeverity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ShaderSeverity::Error => "error",
            ShaderSeverity::Warning => "warning",
        })
    }
}

/// Position in an **original** shader file (`.wesl`/`.wgsl`), not in the composed WGSL.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SourceLocation {
    /// Display name of the file (the `Shader::path`, e.g. `shaders/boids.wesl`).
    pub file: String,
    /// Line, starting at 1.
    pub line: u32,
    /// Column, starting at 1. `None` when only the line (or the declaration) is known.
    pub column: Option<u32>,
    /// Text of the pointed-at line, for the diagnostic snippet.
    pub snippet: Option<String>,
}

/// Shader diagnostic with file:line:column of the original file.
///
/// The [`Display`](fmt::Display) impl follows the rustc format:
///
/// ```text
/// error: automatic conversions cannot convert `f32` to `u32`
///   --> shaders/boids.wesl:11:5
///    |
/// 11 |     b.flags = MAGIC;
///    |     ^
///    = note: ...
///    = help: ...
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ShaderDiagnostic {
    /// Severity.
    pub severity: ShaderSeverity,
    /// Optional code, shown as `error[code]` (e.g. `prism::binding`).
    pub code: Option<String>,
    /// Main message.
    pub message: String,
    /// Original file (shader display name).
    pub file: Option<String>,
    /// Line in the original file (1-based).
    pub line: Option<u32>,
    /// Column in the original file (1-based).
    pub column: Option<u32>,
    /// Text of the pointed-at line.
    pub snippet: Option<String>,
    /// Label shown next to the `^` in the snippet.
    pub label: Option<String>,
    /// Notes (`= note: ...`).
    pub notes: Vec<String>,
    /// Suggestions (`= help: ...`).
    pub help: Vec<String>,
}

impl ShaderDiagnostic {
    /// Creates an error with just the message.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: ShaderSeverity::Error,
            message: message.into(),
            ..default()
        }
    }

    /// Creates a warning with just the message.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: ShaderSeverity::Warning,
            message: message.into(),
            ..default()
        }
    }

    /// Sets the code (`error[code]`).
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Sets file, line, column and snippet from a [`SourceLocation`].
    pub fn with_location(mut self, loc: Option<SourceLocation>) -> Self {
        if let Some(loc) = loc {
            self.file = Some(loc.file);
            self.line = Some(loc.line);
            self.column = loc.column;
            self.snippet = loc.snippet;
        }
        self
    }

    /// Sets only the file (when the line is unknown).
    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    /// Sets the `^` label.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Adds a note.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    /// Adds a suggestion.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help.push(help.into());
        self
    }

    /// The original position, if there is a file and a line.
    pub fn location(&self) -> Option<SourceLocation> {
        Some(SourceLocation {
            file: self.file.clone()?,
            line: self.line?,
            column: self.column,
            snippet: self.snippet.clone(),
        })
    }

    /// `true` if this is a [`ShaderSeverity::Error`].
    pub fn is_error(&self) -> bool {
        self.severity == ShaderSeverity::Error
    }
}

impl fmt::Display for ShaderDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.severity)?;
        if let Some(code) = &self.code {
            write!(f, "[{code}]")?;
        }
        writeln!(f, ": {}", self.message)?;
        let gutter = self.line.map_or(1, |l| l.to_string().len());
        let pad = " ".repeat(gutter);
        if let Some(file) = &self.file {
            write!(f, "{pad}--> {file}")?;
            if let Some(line) = self.line {
                write!(f, ":{line}")?;
                if let Some(col) = self.column {
                    write!(f, ":{col}")?;
                }
            }
            writeln!(f)?;
            if let (Some(line), Some(snippet)) = (self.line, &self.snippet) {
                writeln!(f, "{pad} |")?;
                writeln!(f, "{line} | {}", snippet.trim_end())?;
                let col = self
                    .column
                    .unwrap_or_else(|| (snippet.len() - snippet.trim_start().len()) as u32 + 1);
                let lead: String = snippet
                    .chars()
                    .take(col.saturating_sub(1) as usize)
                    .map(|c| if c == '\t' { '\t' } else { ' ' })
                    .collect();
                write!(f, "{pad} | {lead}^")?;
                if let Some(label) = &self.label {
                    write!(f, " {label}")?;
                }
                writeln!(f)?;
            }
        }
        if !self.notes.is_empty() || !self.help.is_empty() {
            if self.file.is_none() {
                writeln!(f, "{pad} |")?;
            }
            for note in &self.notes {
                writeln!(f, "{pad} = note: {note}")?;
            }
            for help in &self.help {
                writeln!(f, "{pad} = help: {help}")?;
            }
        }
        Ok(())
    }
}

impl std::error::Error for ShaderDiagnostic {}

/// Message emitted when a shader watched by Prism fails (composition, naga validation, missing
/// import or Rust↔shader mismatch).
#[derive(Message, Clone, Debug)]
pub struct ShaderError(pub ShaderDiagnostic);

/// Edit distance (Levenshtein) between `a` and `b`.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.chars().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            cur[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Closest candidate to `name` (rustc-style "did you mean"): edit distance up to
/// `max(1, len/3)`, or a difference in letter case only.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance() {
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("velocity", "velocity"), 0);
    }

    #[test]
    fn suggestion() {
        let names = ["velocities", "positions", "params"];
        assert_eq!(did_you_mean("velocites", names), Some("velocities"));
        assert_eq!(did_you_mean("Params", names), Some("params"));
        assert_eq!(did_you_mean("zzz", names), None);
    }

    #[test]
    fn display_rustc_style() {
        let d = ShaderDiagnostic::error("incompatible type")
            .with_code("prism::binding")
            .with_location(Some(SourceLocation {
                file: "shaders/a.wesl".into(),
                line: 11,
                column: Some(5),
                snippet: Some("    b.flags = MAGIC;".into()),
            }))
            .with_label("here")
            .with_note("a note")
            .with_help("a help");
        let s = d.to_string();
        let expected = "error[prism::binding]: incompatible type\n  \
                        --> shaders/a.wesl:11:5\n   |\n\
                        11 |     b.flags = MAGIC;\n   |     ^ here\n   \
                        = note: a note\n   = help: a help\n";
        assert_eq!(s, expected);
    }
}
