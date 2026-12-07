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
//! - [`catalog`]: every node of the palette, the compiler's intrinsics and the library's functions.
//! - [`edit`]: what an editor needs: the ports of every node, the palette and its search.
//! - [`mod@export`]: "Convert to code" (`<name>.wesl` and the Rust snippet of every kind) and "Publish
//!   as node" (a subgraph as an annotated `@node` function) (§4.3).
//! - [`fragment`]: copy and paste of a piece of a graph as text (the clipboard's payload).
//! - [`NodeLibrary`] and [`scan`]: the signatures and metadata `Call` nodes may name, filled by the
//!   `/// @node` scanner and the `.nodes.ron` sidecars (§3.2).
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
//! let out = compile(&graph, &NodeLibrary::empty(), &CompileOptions::default());
//! assert!(out.ok());
//! assert!(out.wesl.contains("s.roughness = tint::params.gain;"));
//! ```

#![warn(missing_docs)]

pub mod catalog;
pub mod compile;
pub mod contract;
pub mod diag;
pub mod edit;
pub mod export;
pub mod fragment;
pub mod fuzzy;
pub mod host;
pub mod library;
pub mod lit;
pub mod migrate;
pub mod model;
mod ops;
pub mod quick;
pub mod read;
pub mod scan;
pub mod store;
pub mod syntax;
pub mod ty;
pub mod write;

pub use compile::NORMAL_SPACE_HELP;
pub use compile::{
    ATLAS_TILES, CompileOptions, Compiled, Cond, FixError, GraphLayout, Mode, NodePreview,
    PREVIEW_LIGHT_DIR, PREVIEW_LIGHT_PARAM, PreviewChain, PreviewKind, PreviewState, SourceMap,
    Span, TILE_PX, Target, animated_nodes, can_mute, compile, default_name, desugared, enum_flag,
    layout_properties, node_types, route_through_custom, shader_def_name, text_key, type_check,
};
pub use diag::{
    FormatError, GraphDiagnostic, Severity, Suggest, code, did_you_mean, edit_distance,
    suggest_swizzle,
};
pub use export::{ExportOptions, Exported, Published, export, publish_node};
pub use host::{HostKind, HostLayout, HostParam, HostSchema, ty_from_wgsl};
pub use library::{
    CallIn, CallOut, CallRename, CallSig, Implicit, ImplicitArg, NodeLibrary, NodeMeta, PortUi,
    Requirement, StageReq,
};
pub use lit::{Lit, write_f32};
pub use model::*;
pub use read::parse;
pub use scan::{FnReport, FnStatus, ScanError, ScanNote, ScanReport, title_case};
pub use store::{Dependency, GraphStore, LightModule, dependencies};
pub use ty::{Conv, Dim, Scalar, Shape, Ty};
pub use write::write;
