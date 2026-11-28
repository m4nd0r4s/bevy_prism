//! [`MatError`]: `.mat.ron` errors with file, line and column.

use std::fmt;

use crate::doc::DocError;
use crate::value::MatSetError;

/// Materials-as-data error. The message starts with `file:line:column` when there is a position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatError {
    /// Error at a point in a file (syntax, value, unknown field, type).
    At {
        /// File (asset path).
        file: String,
        /// Line (1-based).
        line: usize,
        /// Column (1-based).
        col: usize,
        /// Message.
        message: String,
    },
    /// Cycle in the `parent` chain (`a.mat.ron → b.mat.ron → a.mat.ron`).
    Cycle {
        /// The chain, with the repeated file at the end.
        chain: String,
    },
    /// `parent` chain with more than [`crate::doc::MAX_DEPTH`] files.
    TooDeep {
        /// The chain up to the cutoff.
        chain: String,
    },
    /// A file could not be read.
    Io {
        /// File.
        file: String,
        /// Message.
        message: String,
    },
    /// `set` by name.
    Field(MatSetError),
    /// Other error (no position).
    Other(String),
}

impl MatError {
    /// Parse error in `file`.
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
            Self::Cycle { chain } => write!(f, "cycle in material inheritance: {chain}"),
            Self::TooDeep { chain } => write!(
                f,
                "material inheritance deeper than {} levels: {chain}",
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
