//! Diagnósticos do grafo no formato do rustc.

use std::fmt;

/// Gravidade de um [`GraphDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphSeverity {
    /// Erro (ex.: ciclo entre restrições explícitas).
    Error,
    /// Aviso (ex.: escrita ambígua resolvida pela ordem de spawn).
    Warning,
}

/// Diagnóstico do grafo, exibido no estilo do rustc:
///
/// ```text
/// error[prism::gpu_cycle]: ciclo nas dependências da GPU
///   --> caminho: a → b → ‹fim de FrameStart› → … → a
///    = nota: `a` → `b`: GpuOrder::after("a")
///    = ajuda: remova uma das restrições ou mude o GpuStage
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GraphDiagnostic {
    /// Gravidade.
    pub severity: GraphSeverity,
    /// Código (`prism::gpu_cycle`, ..).
    pub code: &'static str,
    /// Mensagem principal.
    pub message: String,
    /// Caminho completo (nomes dos nós), quando houver.
    pub path: Vec<String>,
    /// Notas.
    pub notes: Vec<String>,
    /// Sugestões.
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

    /// `true` se for erro.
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
            write!(f, "\n  --> caminho: {}", self.path.join(" → "))?;
        }
        for n in &self.notes {
            write!(f, "\n   = nota: {n}")?;
        }
        for h in &self.help {
            write!(f, "\n   = ajuda: {h}")?;
        }
        Ok(())
    }
}
