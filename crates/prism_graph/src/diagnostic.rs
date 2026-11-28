//! Graph diagnostics in rustc format.

use std::fmt;

/// Severity of a [`GraphDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphSeverity {
    /// Error (e.g. a cycle between explicit constraints).
    Error,
    /// Warning (e.g. an ambiguous write resolved by spawn order).
    Warning,
}

/// Graph diagnostic, displayed rustc-style:
///
/// ```text
/// error[prism::gpu_cycle]: cycle in GPU dependencies
///   --> path: a → b → ‹start of BeforePrepass› → … → a
///    = note: `a` → `b`: GpuOrder::after("a")
///    = help: remove one of the constraints or change the GpuStage
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GraphDiagnostic {
    /// Severity.
    pub severity: GraphSeverity,
    /// Code (`prism::gpu_cycle`, ..).
    pub code: &'static str,
    /// Main message.
    pub message: String,
    /// Full path (node names), if any.
    pub path: Vec<String>,
    /// Notes.
    pub notes: Vec<String>,
    /// Suggestions.
    pub help: Vec<String>,
}

impl GraphDiagnostic {
    pub(crate) fn new(severity: GraphSeverity, code: &'static str, message: String) -> Self {
        Self {
            severity,
            code,
            message,
            path: Vec::new(),
            notes: Vec::new(),
            help: Vec::new(),
        }
    }

    /// `true` if it is an error.
    pub fn is_error(&self) -> bool {
        self.severity == GraphSeverity::Error
    }
}

impl fmt::Display for GraphDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            GraphSeverity::Error => "error",
            GraphSeverity::Warning => "warning",
        };
        write!(f, "{sev}[{}]: {}", self.code, self.message)?;
        if !self.path.is_empty() {
            write!(f, "\n  --> path: {}", self.path.join(" → "))?;
        }
        for n in &self.notes {
            write!(f, "\n   = note: {n}")?;
        }
        for h in &self.help {
            write!(f, "\n   = help: {h}")?;
        }
        Ok(())
    }
}
