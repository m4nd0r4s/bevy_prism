//! [`MatError`]: erros de `.mat.ron` com arquivo, linha e coluna.

use std::fmt;

use crate::doc::DocError;
use crate::value::MatSetError;

/// Erro de material como dados. A mensagem começa com `arquivo:linha:coluna` quando há posição.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatError {
    /// Erro num ponto de um arquivo (sintaxe, valor, campo desconhecido, tipo).
    At {
        /// Arquivo (caminho de asset).
        file: String,
        /// Linha (1-based).
        line: usize,
        /// Coluna (1-based).
        col: usize,
        /// Mensagem.
        message: String,
    },
    /// Ciclo na cadeia `parent` (`a.mat.ron → b.mat.ron → a.mat.ron`).
    Cycle {
        /// A cadeia, com o arquivo repetido no fim.
        chain: String,
    },
    /// Cadeia `parent` com mais de [`crate::doc::MAX_DEPTH`] arquivos.
    TooDeep {
        /// A cadeia até o corte.
        chain: String,
    },
    /// Não deu para ler um arquivo.
    Io {
        /// Arquivo.
        file: String,
        /// Mensagem.
        message: String,
    },
    /// `set` por nome.
    Field(MatSetError),
    /// Outro erro (sem posição).
    Other(String),
}

impl MatError {
    /// Erro de parse de `file`.
    pub fn doc(file: &str, e: DocError) -> Self {
        Self::At {
            file: file.to_string(),
            line: e.line,
            col: e.col,
            message: e.message,
        }
    }
}

impl fmt::Display for MatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::At {
                file,
                line,
                col,
                message,
            } => write!(f, "{file}:{line}:{col}: {message}"),
            Self::Cycle { chain } => write!(f, "ciclo na herança de materiais: {chain}"),
            Self::TooDeep { chain } => write!(
                f,
                "herança de materiais com mais de {} níveis: {chain}",
                crate::doc::MAX_DEPTH
            ),
            Self::Io { file, message } => write!(f, "{file}: {message}"),
            Self::Field(e) => write!(f, "{e}"),
            Self::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for MatError {}

impl From<MatSetError> for MatError {
    fn from(e: MatSetError) -> Self {
        Self::Field(e)
    }
}
