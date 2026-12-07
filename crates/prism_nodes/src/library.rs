//! The node library: the signatures and the metadata of the WESL functions a `Call` node may name.
//!
//! The library is **filled by the scanner** ([`crate::scan`]): every `/// @node` annotation of a
//! module, every `.nodes.ron` sidecar entry and the signature of the function itself (proposal
//! §3.2; precedence: sidecar over annotation over signature). The compiler only ever asks
//! [`NodeLibrary::get`]. A module is added with [`NodeLibrary::scan_module`], replaced by scanning
//! it again (the report says which functions changed, so a host can recompile the graphs that call
//! them) and dropped with [`NodeLibrary::remove_module`].
//!
//! The intrinsics of the compiler (`Add`, `Mix`, `Transform`, ..) are not in the library: their
//! ports are the compiler's own (its `ops` table), and [`crate::catalog`] lists them for the palette.

use std::collections::{BTreeMap, BTreeSet};

use crate::lit::Lit;
use crate::model::{Graph, Op};
use crate::scan::{self, ScanError, ScanReport};
use crate::ty::Ty;

/// Where a node may be used (the chain's stage must allow it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StageReq {
    /// Any chain.
    Any,
    /// Fragment only (`textureSample`, derivatives, `bevy_prism::scene`).
    Fragment,
    /// Vertex only.
    Vertex,
    /// A compute shader: the particle blocks that need a particle's state (G8).
    Compute,
    /// The `light()` chain (G3).
    Light,
    /// The `ambient()` chain (G3).
    Ambient,
}

impl StageReq {
    /// The name in `@stage(..)`.
    pub fn name(self) -> &'static str {
        match self {
            StageReq::Any => "any",
            StageReq::Fragment => "fragment",
            StageReq::Vertex => "vertex",
            StageReq::Compute => "compute",
            StageReq::Light => "light",
            StageReq::Ambient => "ambient",
        }
    }

    /// Reads [`StageReq::name`].
    pub fn parse(s: &str) -> Option<Self> {
        [
            StageReq::Any,
            StageReq::Fragment,
            StageReq::Vertex,
            StageReq::Compute,
            StageReq::Light,
            StageReq::Ambient,
        ]
        .into_iter()
        .find(|st| st.name() == s)
    }
}

/// What the contract must provide for a node (§3.4), collected into
/// [`Compiled::requirements`](crate::Compiled).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Requirement {
    /// `reads(depth)`, `reads(normal)`, `reads(color)`.
    Reads(String),
    /// `feature(clearcoat)`.
    Feature(String),
}

/// How the editor draws a port's control (`@param(.., ui = ..)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortUi {
    /// A color swatch (a `vec3` or `vec4`).
    Color,
    /// A color swatch that goes above 1.
    Hdr,
    /// A slider (needs a range).
    Slider,
}

impl PortUi {
    /// Reads the name in the annotation.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "color" => Some(PortUi::Color),
            "hdr" => Some(PortUi::Hdr),
            "slider" => Some(PortUi::Slider),
            _ => None,
        }
    }
}

/// An input port of a library function. A texture port stands for two WESL parameters (the
/// texture and its sampler).
#[derive(Clone, Debug, PartialEq)]
pub struct CallIn {
    /// The port name (the WESL parameter name).
    pub name: String,
    /// The type.
    pub ty: Ty,
    /// What an unconnected port uses; `None` makes the port required.
    pub default: Option<Lit>,
    /// The range of the control (`@param(.., range = 1..8)`).
    pub range: Option<(f32, f32)>,
    /// The control (`@param(.., ui = "color")`).
    pub ui: Option<PortUi>,
    /// Not shown on the node (it keeps its default).
    pub hidden: bool,
}

impl CallIn {
    /// A port with no metadata.
    pub fn new(name: &str, ty: Ty, default: Option<Lit>) -> Self {
        Self {
            name: name.to_string(),
            ty,
            default,
            range: None,
            ui: None,
            hidden: false,
        }
    }
}

/// A struct parameter of a library function that has no port: the node passes the light chain's
/// own value (proposal §3.5, prism-c9z.38). `LightInput` is `l` (the `light()` chain only),
/// `AmbientInput` is `a` (the `ambient()` chain only) and `Surface` is `s` (both).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Implicit {
    /// A `LightInput`: the `l` of `light()`.
    Light,
    /// An `AmbientInput`: the `a` of `ambient()`.
    Ambient,
    /// A `Surface`: the `s` of `light()` and `ambient()`.
    Surface,
}

impl Implicit {
    /// The WESL type that stands for it (`LightInput`).
    pub fn type_name(self) -> &'static str {
        match self {
            Implicit::Light => "LightInput",
            Implicit::Ambient => "AmbientInput",
            Implicit::Surface => "Surface",
        }
    }

    /// The parameter of the generated function that holds it (`l`).
    pub fn param(self) -> &'static str {
        match self {
            Implicit::Light => "l",
            Implicit::Ambient => "a",
            Implicit::Surface => "s",
        }
    }

    /// Reads a parameter's type name.
    pub fn parse(type_name: &str) -> Option<Self> {
        [Implicit::Light, Implicit::Ambient, Implicit::Surface]
            .into_iter()
            .find(|i| i.type_name() == type_name)
    }
}

/// Where an [`Implicit`] argument goes in a call: after `before` of the ports (a texture port
/// counts as one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImplicitArg {
    /// How many ports come before it.
    pub before: usize,
    /// Which struct.
    pub kind: Implicit,
}

/// An output port: the whole return value, or one member of it.
#[derive(Clone, Debug, PartialEq)]
pub struct CallOut {
    /// The port name.
    pub name: String,
    /// The type.
    pub ty: Ty,
    /// The member read from the return value (`x`, `f1`); `None` for the whole value.
    pub member: Option<String>,
}

/// What the palette and the tooltips show of a node.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeMeta {
    /// The title (`FBM 3D`); the function name in title case when nobody said.
    pub title: String,
    /// The palette group (`Noise`); the module's name in title case when nobody said.
    pub category: String,
    /// Search words.
    pub keywords: Vec<String>,
    /// An icon name for the editor.
    pub icon: Option<String>,
    /// `Some(note)` when the function is deprecated (a compile warning says why).
    pub deprecated: Option<String>,
    /// The `///` text that is not an annotation (tooltip and search).
    pub description: String,
    /// The earlier name of the function in the same module (a sidecar's `renamed_from`).
    pub renamed_from: Option<String>,
    /// The input a wire dropped on empty canvas connects to when several fit
    /// (`@node(default_input = "t")`, Godot's `get_default_input_port`; proposal M2).
    pub default_input: Option<String>,
}

/// The signature of one library function.
#[derive(Clone, Debug, PartialEq)]
pub struct CallSig {
    /// The WESL path (`bevy_prism::noise::fbm3`).
    pub path: String,
    /// Input ports, in parameter order.
    pub inputs: Vec<CallIn>,
    /// Output ports.
    pub outputs: Vec<CallOut>,
    /// The struct parameters the chain passes by itself (`LightInput`, `AmbientInput`, `Surface`).
    pub implicit: Vec<ImplicitArg>,
    /// Where it may be used.
    pub stage: StageReq,
    /// What the contract must provide.
    pub requires: Vec<Requirement>,
    /// The space of the vector the function returns, when it is always the same (`@space(world)`:
    /// `normal_from_height` returns a world-space normal). The compiler warns when such a value
    /// reaches `SurfaceOutput.normal` and the material reads that port in another space.
    pub out_space: Option<crate::model::Space>,
    /// What the palette shows.
    pub meta: NodeMeta,
}

impl CallSig {
    /// A signature with no metadata and the stage `Any`.
    pub fn new(path: &str, inputs: Vec<CallIn>, outputs: Vec<CallOut>) -> Self {
        let func = path.rsplit("::").next().unwrap_or(path);
        Self {
            path: path.to_string(),
            inputs,
            outputs,
            implicit: Vec::new(),
            stage: StageReq::Any,
            requires: Vec::new(),
            out_space: None,
            meta: NodeMeta {
                title: scan::title_case(func),
                category: String::new(),
                ..NodeMeta::default()
            },
        }
    }

    /// `true` if the function needs the `light()` chain's `LightInput`.
    pub fn needs_light(&self) -> bool {
        self.implicit.iter().any(|i| i.kind == Implicit::Light)
    }

    /// `true` if the function needs the `ambient()` chain's `AmbientInput`.
    pub fn needs_ambient(&self) -> bool {
        self.implicit.iter().any(|i| i.kind == Implicit::Ambient)
    }

    /// `true` if the function needs the chain's `Surface`.
    pub fn needs_surface(&self) -> bool {
        self.implicit.iter().any(|i| i.kind == Implicit::Surface)
    }

    /// The module (`bevy_prism::noise`) and the function (`fbm3`) of the path.
    pub fn split_path(&self) -> Option<(&str, &str)> {
        self.path.rsplit_once("::")
    }

    /// `true` if a graph that calls the function must be compiled again when `other` replaces it:
    /// the ports, their defaults, the stage or the requirements changed (the title, the category
    /// and the description do not reach the generated text).
    pub fn differs_for_compile(&self, other: &CallSig) -> bool {
        self.inputs != other.inputs
            || self.outputs != other.outputs
            || self.implicit != other.implicit
            || self.stage != other.stage
            || self.requires != other.requires
    }
}

/// A `Call` that named a function by its earlier name (a sidecar's `renamed_from`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallRename {
    /// The node.
    pub node: String,
    /// The path the graph had.
    pub from: String,
    /// The path of the function now.
    pub to: String,
}

/// The signatures `Call` nodes may name.
#[derive(Clone, Debug, Default)]
pub struct NodeLibrary {
    sigs: BTreeMap<String, CallSig>,
    /// `module -> the paths its scan produced`.
    by_module: BTreeMap<String, Vec<String>>,
    /// `module -> what the last scan found` (the coverage test reads it).
    reports: BTreeMap<String, ScanReport>,
    /// `module::name` of the functions a sidecar hides.
    hidden: BTreeSet<String>,
    /// `old path -> new path` (a sidecar's `renamed_from`).
    renames: BTreeMap<String, String>,
}

impl NodeLibrary {
    /// An empty library: every `Call` is an unknown node.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Adds (or replaces) a signature that no module owns (a test, or a host that builds nodes
    /// without WESL text).
    pub fn insert(&mut self, sig: CallSig) {
        self.sigs.insert(sig.path.clone(), sig);
    }

    /// Scans the WESL `source` of `module` (`bevy_prism::noise`), with the text of its
    /// `.nodes.ron` sidecar when it has one, and replaces what the module had in the library.
    /// On a syntax error the library keeps what it had and the error says where.
    pub fn scan_module(
        &mut self,
        module: &str,
        source: &str,
        sidecar: Option<&str>,
    ) -> Result<ScanReport, ScanError> {
        let scanned = scan::scan(module, source, sidecar)?;
        let old: BTreeMap<String, CallSig> = self
            .by_module
            .get(module)
            .into_iter()
            .flatten()
            .filter_map(|p| self.sigs.get(p).map(|s| (p.clone(), s.clone())))
            .collect();
        self.remove_module(module);
        let mut report = scanned.report;
        let mut paths = Vec::new();
        for sig in scanned.nodes {
            paths.push(sig.path.clone());
            if let Some(old_name) = &sig.meta.renamed_from {
                self.renames
                    .insert(format!("{module}::{old_name}"), sig.path.clone());
            }
            self.sigs.insert(sig.path.clone(), sig);
        }
        for name in &scanned.hidden {
            self.hidden.insert(format!("{module}::{name}"));
        }
        // What a graph that calls the module must recompile for: added, removed and changed.
        let mut changed = Vec::new();
        for p in &paths {
            match old.get(p) {
                Some(o) if !o.differs_for_compile(&self.sigs[p]) => {}
                _ => changed.push(p.clone()),
            }
        }
        for p in old.keys() {
            if !paths.contains(p) {
                changed.push(p.clone());
            }
        }
        changed.sort();
        report.changed = changed;
        self.by_module.insert(module.to_string(), paths);
        self.reports.insert(module.to_string(), report.clone());
        Ok(report)
    }

    /// Forgets what `module` added.
    pub fn remove_module(&mut self, module: &str) {
        if let Some(paths) = self.by_module.remove(module) {
            for p in paths {
                self.sigs.remove(&p);
            }
        }
        self.reports.remove(module);
        let prefix = format!("{module}::");
        self.hidden.retain(|h| !h.starts_with(&prefix));
        self.renames.retain(|old, _| !old.starts_with(&prefix));
    }

    /// The modules that were scanned, sorted.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        self.reports.keys().map(String::as_str)
    }

    /// What the last scan of `module` found.
    pub fn report(&self, module: &str) -> Option<&ScanReport> {
        self.reports.get(module)
    }

    /// The signature of `path`.
    pub fn get(&self, path: &str) -> Option<&CallSig> {
        self.sigs.get(path)
    }

    /// `true` if a sidecar hides `path` (a helper that is not a node).
    pub fn is_hidden(&self, path: &str) -> bool {
        self.hidden.contains(path)
    }

    /// The path `old` was renamed to (a sidecar's `renamed_from`).
    pub fn renamed(&self, old: &str) -> Option<&str> {
        self.renames.get(old).map(String::as_str)
    }

    /// Every path, sorted.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.sigs.keys().map(String::as_str)
    }

    /// Every signature, sorted by path.
    pub fn iter(&self) -> impl Iterator<Item = &CallSig> {
        self.sigs.values()
    }

    /// How many nodes the library holds.
    pub fn len(&self) -> usize {
        self.sigs.len()
    }

    /// `true` if the library holds no node.
    pub fn is_empty(&self) -> bool {
        self.sigs.is_empty()
    }

    /// The library's nodes by category, sorted by category then title.
    pub fn by_category(&self) -> BTreeMap<&str, Vec<&CallSig>> {
        let mut m: BTreeMap<&str, Vec<&CallSig>> = BTreeMap::new();
        for s in self.sigs.values() {
            m.entry(s.meta.category.as_str()).or_default().push(s);
        }
        for v in m.values_mut() {
            v.sort_by(|a, b| a.meta.title.cmp(&b.meta.title));
        }
        m
    }

    /// A copy of `graph` where the `Call`s of a renamed function name the new path (a sidecar's
    /// `renamed_from`), with what changed for each node; `None` when nothing was renamed.
    pub fn migrate(&self, graph: &Graph) -> Option<(Graph, Vec<CallRename>)> {
        if self.renames.is_empty() {
            return None;
        }
        let mut out = graph.clone();
        let mut hits = Vec::new();
        for n in &mut out.nodes {
            if let Op::Call(p) = &n.op
                && !self.sigs.contains_key(p)
                && let Some(new) = self.renames.get(p)
            {
                hits.push(CallRename {
                    node: n.id.clone(),
                    from: p.clone(),
                    to: new.clone(),
                });
                n.op = Op::Call(new.clone());
            }
        }
        (!hits.is_empty()).then_some((out, hits))
    }
}
