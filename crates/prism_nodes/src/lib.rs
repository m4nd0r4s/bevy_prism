//! Shader graph: the `.pgraph` format, the type checker and the graph-to-WESL compiler.
//!
//! Bevy-free and dependency-free on purpose: everything here is a pure function (same graph, same
//! text), so the text goldens run in milliseconds and without a GPU. The integration (loaders,
//! `graph:` in `.mat.ron`, hot reload) lives in `prism_asset`. Design:
//! `docs/shader-graph-proposal.md`.
//!
//! - [`model`]: [`Graph`], [`Node`], [`Op`], [`Property`], [`Settings`].
//! - [`ty`] and [`lit`]: the types, the implicit conversions (§2.2) and the constants.
//! - [`parse`] and [`write()`]: the canonical reader and writer (a parse-then-write round trip of
//!   a canonical file is byte-identical); [`migrate`] versions the format.
//! - [`compile()`]: the ten passes for `kind: Surface` (`surface()` and `vertex()` with
//!   `Varyings`), with a [`SourceMap`] and [`GraphDiagnostic`]s.
//! - [`NodeLibrary`]: the signatures `Call` nodes may name (the seam of the G2 scanner).
//!
//! ```
//! use prism_nodes::{CompileOptions, NodeLibrary, compile, parse};
//!
//! let graph = parse(r#"Graph(
//!     version: 1, kind: Surface, name: "tint",
//!     properties: [Param(name: "gain", ty: F32, default: 0.5)],
//!     nodes: [
//!         (id: "gain", op: Property("gain")),
//!         (id: "out", op: SurfaceOutput, in: (roughness: From("gain"))),
//!     ],
//! )"#).unwrap();
//! let out = compile(&graph, &NodeLibrary::builtin(), &CompileOptions::default());
//! assert!(out.ok());
//! assert!(out.wesl.contains("s.roughness = tint::params.gain;"));
//! ```

#![warn(missing_docs)]

pub mod compile;
pub mod contract;
pub mod diag;
pub mod library;
pub mod lit;
pub mod migrate;
pub mod model;
mod ops;
pub mod read;
pub mod syntax;
pub mod ty;
pub mod write;

pub use compile::{
    CompileOptions, Compiled, Cond, GraphLayout, Mode, SourceMap, Span, Target, compile, text_key,
};
pub use diag::{FormatError, GraphDiagnostic, Severity, code, did_you_mean, edit_distance};
pub use library::{CallIn, CallOut, CallSig, NodeLibrary, Requirement, StageReq};
pub use lit::{Lit, write_f32};
pub use model::*;
pub use read::parse;
pub use ty::{Conv, Dim, Scalar, Shape, Ty};
pub use write::write;
