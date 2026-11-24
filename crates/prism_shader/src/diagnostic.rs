//! Diagnósticos de shader no estilo do rustc (proposta §5.5).

use std::fmt;

use bevy::prelude::*;

/// Gravidade de um [`ShaderDiagnostic`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ShaderSeverity {
    /// Erro: o shader não compila ou não é compatível com o lado Rust.
    #[default]
    Error,
    /// Aviso: o shader funciona, mas algo provavelmente está errado.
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

/// Posição num arquivo de shader **original** (`.wesl`/`.wgsl`), não no WGSL composto.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SourceLocation {
    /// Nome de exibição do arquivo (o `Shader::path`, ex.: `shaders/boids.wesl`).
    pub file: String,
    /// Linha, começando em 1.
    pub line: u32,
    /// Coluna, começando em 1. `None` quando só a linha (ou a declaração) é conhecida.
    pub column: Option<u32>,
    /// Texto da linha apontada, para o trecho do diagnóstico.
    pub snippet: Option<String>,
}

/// Diagnóstico de shader com arquivo:linha:coluna do arquivo original.
///
/// O [`Display`](fmt::Display) segue o formato do rustc:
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
    /// Gravidade.
    pub severity: ShaderSeverity,
    /// Código opcional, exibido como `error[código]` (ex.: `prism::binding`).
    pub code: Option<String>,
    /// Mensagem principal.
    pub message: String,
    /// Arquivo original (nome de exibição do shader).
    pub file: Option<String>,
    /// Linha no arquivo original (1-based).
    pub line: Option<u32>,
    /// Coluna no arquivo original (1-based).
    pub column: Option<u32>,
    /// Texto da linha apontada.
    pub snippet: Option<String>,
    /// Rótulo exibido ao lado do `^` no trecho.
    pub label: Option<String>,
    /// Notas (`= note: ...`).
    pub notes: Vec<String>,
    /// Sugestões (`= help: ...`).
    pub help: Vec<String>,
}

impl ShaderDiagnostic {
    /// Cria um erro só com a mensagem.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: ShaderSeverity::Error,
            message: message.into(),
            ..default()
        }
    }

    /// Cria um aviso só com a mensagem.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: ShaderSeverity::Warning,
            message: message.into(),
            ..default()
        }
    }

    /// Define o código (`error[código]`).
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into());
        self
    }

    /// Define arquivo, linha, coluna e trecho a partir de uma [`SourceLocation`].
    pub fn with_location(mut self, loc: Option<SourceLocation>) -> Self {
        if let Some(loc) = loc {
            self.file = Some(loc.file);
            self.line = Some(loc.line);
            self.column = loc.column;
            self.snippet = loc.snippet;
        }
        self
    }

    /// Define só o arquivo (quando a linha é desconhecida).
    pub fn with_file(mut self, file: impl Into<String>) -> Self {
        self.file = Some(file.into());
        self
    }

    /// Define o rótulo do `^`.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Acrescenta uma nota.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    /// Acrescenta uma sugestão.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help.push(help.into());
        self
    }

    /// A posição original, se houver arquivo e linha.
    pub fn location(&self) -> Option<SourceLocation> {
        Some(SourceLocation {
            file: self.file.clone()?,
            line: self.line?,
            column: self.column,
            snippet: self.snippet.clone(),
        })
    }

    /// `true` se for [`ShaderSeverity::Error`].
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

/// Mensagem emitida quando um shader observado pelo Prism falha (composição, validação do naga,
/// import faltante ou incompatibilidade Rust↔shader).
#[derive(Message, Clone, Debug)]
pub struct ShaderError(pub ShaderDiagnostic);

/// Distância de edição (Levenshtein) entre `a` e `b`.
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

/// Candidato mais próximo de `name` (estilo "did you mean" do rustc): distância de edição
/// até `max(1, len/3)`, ou diferença só de maiúsculas/minúsculas.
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
        let d = ShaderDiagnostic::error("tipo incompatível")
            .with_code("prism::binding")
            .with_location(Some(SourceLocation {
                file: "shaders/a.wesl".into(),
                line: 11,
                column: Some(5),
                snippet: Some("    b.flags = MAGIC;".into()),
            }))
            .with_label("aqui")
            .with_note("uma nota")
            .with_help("uma ajuda");
        let s = d.to_string();
        let expected = "error[prism::binding]: tipo incompatível\n  \
                        --> shaders/a.wesl:11:5\n   |\n\
                        11 |     b.flags = MAGIC;\n   |     ^ aqui\n   \
                        = note: uma nota\n   = help: uma ajuda\n";
        assert_eq!(s, expected);
    }
}
