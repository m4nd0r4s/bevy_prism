//! Spike G0 (a): a throwaway `.pgraph` reader and graph-to-WESL compiler, just big enough to
//! exercise the loaders, the shader gate and the hot reload.
//!
//! The text format is the one of `docs/shader-graph-proposal.md` §2.5 verbatim (ports as a
//! struct-like map, `From("tint", "rgb")` with an optional second argument, `Const(2.0)`,
//! `Const((0.0, 1.0, 0.0))`, `Const(I32(4))`), so that reading the proposal's own sample tells
//! whether serde + ron 0.12.3 can express it. Only a handful of ops compile; everything else is
//! a graph error that names the node.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::hash::{Hash, Hasher};

use serde::Deserialize;
use serde::de::{self, Deserializer, EnumAccess, MapAccess, SeqAccess, VariantAccess, Visitor};

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

/// A literal (`prism_asset::value::Lit` in G1).
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// `2.0`.
    F32(f32),
    /// `(0.0, 1.0, 0.0)` and `Rgba(..)`.
    Vec(Vec<f32>),
    /// `I32(4)`.
    I32(i32),
    /// `U32(8)`.
    U32(u32),
    /// `true`.
    Bool(bool),
}

/// An enum variant name. `String` does not work for it: ron wants a quoted string there, the
/// derive uses `deserialize_identifier` (finding: hand-written enum visitors need this).
struct Variant(String);
struct VariantVisitor;
impl<'de> Visitor<'de> for VariantVisitor {
    type Value = Variant;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a variant name")
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Variant, E> {
        Ok(Variant(v.to_string()))
    }
}
impl<'de> Deserialize<'de> for Variant {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Variant, D::Error> {
        d.deserialize_identifier(VariantVisitor)
    }
}

struct F32s;
impl<'de> Visitor<'de> for F32s {
    type Value = Vec<f32>;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list of floats")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Vec<f32>, A::Error> {
        let mut v = Vec::new();
        while let Some(x) = a.next_element::<f32>()? {
            v.push(x);
        }
        Ok(v)
    }
}

struct LitVisitor;
impl<'de> Visitor<'de> for LitVisitor {
    type Value = Lit;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a literal")
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Lit, E> {
        Ok(Lit::F32(v as f32))
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Lit, E> {
        Ok(Lit::Bool(v))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, a: A) -> Result<Lit, A::Error> {
        Ok(Lit::Vec(F32s.visit_seq(a)?))
    }
    fn visit_enum<A: EnumAccess<'de>>(self, a: A) -> Result<Lit, A::Error> {
        let (Variant(name), v) = a.variant::<Variant>()?;
        match name.as_str() {
            "I32" => Ok(Lit::I32(v.newtype_variant()?)),
            "U32" => Ok(Lit::U32(v.newtype_variant()?)),
            "Rgba" | "Vec2" | "Vec3" | "Vec4" => Ok(Lit::Vec(v.tuple_variant(4, F32s)?)),
            other => Err(de::Error::custom(format!("unknown literal `{other}`"))),
        }
    }
}

impl<'de> Deserialize<'de> for Lit {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Lit, D::Error> {
        d.deserialize_any(LitVisitor)
    }
}

/// An input of a node: another node (and optionally one of its output ports) or a constant.
#[derive(Clone, Debug, PartialEq)]
pub enum Wire {
    /// `From("node")` or `From("node", "port")`.
    From(String, Option<String>),
    /// `Const(0.5)`.
    Const(Lit),
}

struct FromVisitor;
impl<'de> Visitor<'de> for FromVisitor {
    type Value = Wire;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a node id and an optional port")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Wire, A::Error> {
        let node: String = a
            .next_element()?
            .ok_or_else(|| de::Error::custom("From needs a node id"))?;
        let port: Option<String> = a.next_element()?;
        Ok(Wire::From(node, port))
    }
}

struct WireVisitor;
impl<'de> Visitor<'de> for WireVisitor {
    type Value = Wire;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("From(..) or Const(..)")
    }
    fn visit_enum<A: EnumAccess<'de>>(self, a: A) -> Result<Wire, A::Error> {
        let (Variant(name), v) = a.variant::<Variant>()?;
        match name.as_str() {
            "From" => v.tuple_variant(2, FromVisitor),
            "Const" => Ok(Wire::Const(v.newtype_variant()?)),
            other => Err(de::Error::custom(format!("unknown wire `{other}`"))),
        }
    }
}

impl<'de> Deserialize<'de> for Wire {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Wire, D::Error> {
        d.deserialize_enum("Wire", &["From", "Const"], WireVisitor)
    }
}

/// `in: (a: From("x"), b: Const(2.0))`, a struct-like map with arbitrary keys, in file order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ports(pub Vec<(String, Wire)>);

struct PortsVisitor;
impl<'de> Visitor<'de> for PortsVisitor {
    type Value = Ports;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a map of port name to wire")
    }
    fn visit_unit<E: de::Error>(self) -> Result<Ports, E> {
        Ok(Ports::default())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Ports, A::Error> {
        let mut v = Vec::new();
        while let Some((k, w)) = a.next_entry::<String, Wire>()? {
            v.push((k, w));
        }
        Ok(Ports(v))
    }
}

impl<'de> Deserialize<'de> for Ports {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Ports, D::Error> {
        // `deserialize_map` insists on `{ .. }`; `deserialize_any` lets ron present a struct-like
        // `( a: .., b: .. )` as a map (finding: the keyed port list needs this).
        d.deserialize_any(PortsVisitor)
    }
}

impl Ports {
    fn get(&self, name: &str) -> Option<&Wire> {
        self.0.iter().find(|(k, _)| k == name).map(|(_, w)| w)
    }
}

/// Type of a property (the subset the spike needs).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Ty {
    F32,
    Vec2,
    Vec3,
    Vec4,
    Color,
}

/// A value the material exposes.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub enum Property {
    /// `#[param]`.
    Param {
        name: String,
        ty: Ty,
        default: Lit,
        #[serde(default)]
        ui: Option<Ui>,
    },
    /// `#[texture]`.
    Texture { name: String, dim: Dim },
    /// `#[variant]`.
    Variant {
        name: String,
        ty: Ty2,
        default: bool,
    },
}

/// `ui: Range(a, b)`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub enum Ui {
    Range(f32, f32),
}

/// Texture dimension.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Dim {
    D2,
}

/// Variant type (`Bool`).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Ty2 {
    Bool,
}

/// What a node does.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub enum Op {
    Input(String),
    Property(String),
    Const(Lit),
    Mul,
    Add,
    Sub,
    Mix,
    Dot,
    Smoothstep,
    SampleTexture2d,
    Swizzle(String),
    Call(String),
    StaticSwitch(String),
    /// One WESL expression over the inputs `a`, `b`, `c`, `d`.
    Expression(String),
    SurfaceOutput,
}

/// A node.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Node {
    pub id: String,
    pub op: Op,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default, rename = "in")]
    pub inputs: Ports,
    #[serde(default)]
    pub at: (f32, f32),
}

/// The contract a graph targets.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Surface,
}

/// Settings (read and ignored by the spike).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Settings {
    #[serde(default)]
    pub model: Option<Model>,
    #[serde(default)]
    pub blend: Option<Blend>,
    #[serde(default)]
    pub cull: Option<Cull>,
    #[serde(default)]
    pub double_sided: Option<bool>,
    #[serde(default)]
    pub prepass: Option<bool>,
    #[serde(default)]
    pub shadows: Option<bool>,
}

/// Lighting model.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Model {
    Lit,
    Unlit,
    Custom,
    Toon,
    Foliage,
    Cloth,
}

/// Blend.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub enum Blend {
    Opaque,
    Masked(f32),
    AlphaBlend,
}

/// Cull.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Cull {
    Back,
    Front,
    None,
}

/// A titled set of nodes (editor state).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Group {
    pub title: String,
    pub nodes: Vec<String>,
    pub color: GroupColor,
}

/// `Hex("#5b8def")`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub enum GroupColor {
    Hex(String),
}

/// A sticky note (editor state).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Comment {
    pub text: String,
    pub at: (f32, f32),
    pub size: (f32, f32),
}

/// A `.pgraph`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Graph {
    pub version: u32,
    pub kind: Kind,
    #[serde(default)]
    pub contract: Option<String>,
    pub name: String,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub properties: Vec<Property>,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub comments: Vec<Comment>,
}

/// Parses a `.pgraph`. `//` comments are accepted by RON.
pub fn parse(text: &str) -> Result<Graph, GraphError> {
    // `implicit_some`: the proposal's sample writes `contract: "surface@1"` and `label: "x"` for
    // `Option` fields; plain RON wants `Some(..)` (finding: the reader must enable it).
    ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str::<Graph>(text)
        .map_err(|e| GraphError {
            code: "graph::syntax",
            message: e.to_string(),
            node: None,
            port: None,
        })
}

// ---------------------------------------------------------------------------
// Diagnostics and source map
// ---------------------------------------------------------------------------

/// A graph-level problem (the `GraphDiagnostic` of the proposal, reduced).
#[derive(Clone, Debug, PartialEq)]
pub struct GraphError {
    pub code: &'static str,
    pub message: String,
    pub node: Option<String>,
    pub port: Option<String>,
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "error[{}]: {}", self.code, self.message)?;
        if let Some(n) = &self.node {
            write!(f, " (node `{n}`")?;
            if let Some(p) = &self.port {
                write!(f, ", port `{p}`")?;
            }
            f.write_str(")")?;
        }
        Ok(())
    }
}

impl std::error::Error for GraphError {}

fn err(code: &'static str, node: &str, port: Option<&str>, message: String) -> GraphError {
    GraphError {
        code,
        message,
        node: Some(node.to_string()),
        port: port.map(str::to_string),
    }
}

/// A byte range of one generated line (1-based columns, end exclusive) that came from a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub node: String,
    pub port: Option<String>,
}

/// Generated line -> the nodes that wrote it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceMap {
    /// Index `line - 1`.
    pub lines: Vec<Vec<Span>>,
}

impl SourceMap {
    /// The innermost node at `line:col` (the whole line's statement owner when `col` is unknown
    /// or outside every inlined span).
    pub fn lookup(&self, line: u32, col: Option<u32>) -> Option<(String, Option<String>)> {
        let spans = self.lines.get(line.checked_sub(1)? as usize)?;
        let owner = spans.first()?;
        if let Some(c) = col {
            // Spans are pushed outermost first, so the last match is the innermost.
            if let Some(s) = spans[1..].iter().rev().find(|s| s.start <= c && c < s.end) {
                return Some((s.node.clone(), s.port.clone()));
            }
        }
        Some((owner.node.clone(), owner.port.clone()))
    }
}

// ---------------------------------------------------------------------------
// Compiler
// ---------------------------------------------------------------------------

/// The result of compiling a graph.
#[derive(Clone, Debug)]
pub struct Compiled {
    /// The user module (`Shader::from_wesl` text).
    pub wesl: String,
    /// Hash of `wesl`: an equal key replaces no shader.
    pub key: u64,
    /// Generated line -> node.
    pub map: SourceMap,
}

/// Field order of `Surface` (the schedule order of the proposal §3.1, pass 6).
const SURFACE_FIELDS: [&str; 9] = [
    "base_color",
    "alpha",
    "metallic",
    "roughness",
    "reflectance",
    "normal",
    "emissive",
    "occlusion",
    "custom",
];

/// An expression and where each node's text sits inside it (byte offsets, outermost first).
struct Expr {
    text: String,
    spans: Vec<(usize, usize, String, Option<String>)>,
}

struct Ctx<'a> {
    graph: &'a Graph,
    nodes: HashMap<&'a str, &'a Node>,
    module: String,
    uses: HashMap<String, u32>,
    bound: HashMap<String, String>,
    stack: Vec<String>,
    lets: Vec<(String, String, Expr)>,
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::F32(x) => format!("{x:?}"),
        Lit::I32(x) => format!("{x}"),
        Lit::U32(x) => format!("{x}u"),
        Lit::Bool(b) => format!("{b}"),
        Lit::Vec(v) => {
            let parts: Vec<String> = v.iter().map(|x| format!("{x:?}")).collect();
            format!("vec{}<f32>({})", v.len(), parts.join(", "))
        }
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl<'a> Ctx<'a> {
    fn count_uses(&mut self, id: &str, seen: &mut HashSet<String>) {
        let Some(n) = self.nodes.get(id).copied() else {
            return;
        };
        if !seen.insert(id.to_string()) {
            return;
        }
        for (_, w) in &n.inputs.0 {
            if let Wire::From(src, _) = w {
                *self.uses.entry(src.clone()).or_default() += 1;
            }
        }
        let srcs: Vec<String> = n
            .inputs
            .0
            .iter()
            .filter_map(|(_, w)| match w {
                Wire::From(s, _) => Some(s.clone()),
                _ => None,
            })
            .collect();
        for s in srcs {
            self.count_uses(&s, seen);
        }
    }

    /// The expression of `wire` as an input of `node.port`.
    fn wire(&mut self, node: &Node, port: &str, nested: bool) -> Result<Expr, GraphError> {
        match node.inputs.get(port) {
            None => Err(err(
                "graph::input",
                &node.id,
                Some(port),
                format!("`{}` has no input `{port}`", node.id),
            )),
            Some(Wire::Const(l)) => Ok(Expr {
                text: lit(l),
                spans: vec![],
            }),
            Some(Wire::From(src, out)) => {
                let (src, out) = (src.clone(), out.clone());
                let mut e = self.node(&src, nested, &node.id, port)?;
                if let Some(o) = out {
                    // A property of a color: `.rgb`; a struct member of a library call: `.f1`.
                    e.text = format!("{}.{o}", e.text);
                }
                Ok(e)
            }
        }
    }

    /// The expression of node `id`, bound with `let` if labeled or used twice.
    fn node(
        &mut self,
        id: &str,
        nested: bool,
        user: &str,
        user_port: &str,
    ) -> Result<Expr, GraphError> {
        let Some(n) = self.nodes.get(id).copied() else {
            return Err(err(
                "graph::input",
                user,
                Some(user_port),
                format!("`{user}`.{user_port} is wired from `{id}`, which does not exist"),
            ));
        };
        if let Some(name) = self.bound.get(id) {
            return Ok(Expr {
                text: name.clone(),
                spans: vec![(0, name.len(), id.to_string(), None)],
            });
        }
        if self.stack.iter().any(|s| s == id) {
            let mut chain = self.stack.clone();
            chain.push(id.to_string());
            return Err(err(
                "graph::cycle",
                id,
                None,
                format!("wire cycle: {}", chain.join(" -> ")),
            ));
        }
        self.stack.push(id.to_string());
        let inner = self.op(n, nested);
        self.stack.pop();
        let mut e = inner?;
        // Outermost span: the whole text belongs to this node.
        e.spans.insert(0, (0, e.text.len(), id.to_string(), None));
        let uses = self.uses.get(id).copied().unwrap_or(0);
        if n.label.is_some() || uses > 1 {
            let name = self.fresh_name(n);
            self.bound.insert(id.to_string(), name.clone());
            self.lets.push((name.clone(), id.to_string(), e));
            return Ok(Expr {
                text: name.clone(),
                spans: vec![(0, name.len(), id.to_string(), None)],
            });
        }
        Ok(e)
    }

    fn fresh_name(&self, n: &Node) -> String {
        let base = n
            .label
            .clone()
            .filter(|l| is_ident(l))
            .unwrap_or_else(|| n.id.clone());
        let mut name = base.clone();
        let mut i = 2;
        while self.bound.values().any(|v| *v == name)
            || ["in", "s", "target", "fn", "let", "var"].contains(&name.as_str())
        {
            name = format!("{base}{i}");
            i += 1;
        }
        name
    }

    fn join(&mut self, parts: Vec<(&str, Expr)>, shape: impl Fn(&[String]) -> String) -> Expr {
        // Builds `shape(texts)` and shifts every part's spans to its place in the result.
        let texts: Vec<String> = parts.iter().map(|(_, e)| e.text.clone()).collect();
        let text = shape(&texts);
        let mut spans = Vec::new();
        let mut from = 0;
        for (_, e) in parts {
            if let Some(at) = text[from..].find(&e.text) {
                let base = from + at;
                for (s, t, n, p) in e.spans {
                    spans.push((base + s, base + t, n, p));
                }
                from = base + e.text.len();
            }
        }
        Expr { text, spans }
    }

    fn op(&mut self, n: &Node, nested: bool) -> Result<Expr, GraphError> {
        let paren = |s: String| if nested { format!("({s})") } else { s };
        match &n.op {
            Op::Input(f) => Ok(Expr {
                text: format!("in.{f}"),
                spans: vec![],
            }),
            Op::Property(p) => {
                let known = self.graph.properties.iter().any(|q| match q {
                    Property::Param { name, .. }
                    | Property::Texture { name, .. }
                    | Property::Variant { name, .. } => name == p,
                });
                // With a host the layout is the Rust type's: emit the access and let the
                // binding validation of the gate report an undeclared name (proposal §2.9).
                if !known && self.graph.host.is_none() {
                    return Err(err(
                        "graph::property",
                        &n.id,
                        None,
                        format!("the graph declares no property `{p}`"),
                    ));
                }
                Ok(Expr {
                    text: format!("{}::params.{p}", self.module),
                    spans: vec![],
                })
            }
            Op::Const(l) => Ok(Expr {
                text: lit(l),
                spans: vec![],
            }),
            Op::Mul | Op::Add | Op::Sub => {
                let sym = match n.op {
                    Op::Mul => "*",
                    Op::Add => "+",
                    _ => "-",
                };
                let a = self.wire(n, "a", true)?;
                let b = self.wire(n, "b", true)?;
                Ok(self.join(vec![("a", a), ("b", b)], |t| {
                    paren(format!("{} {sym} {}", t[0], t[1]))
                }))
            }
            Op::Mix => {
                let a = self.wire(n, "a", false)?;
                let b = self.wire(n, "b", false)?;
                let t = self.wire(n, "t", false)?;
                Ok(self.join(vec![("a", a), ("b", b), ("t", t)], |t| {
                    format!("mix({}, {}, {})", t[0], t[1], t[2])
                }))
            }
            Op::Dot => {
                let a = self.wire(n, "a", false)?;
                let b = self.wire(n, "b", false)?;
                Ok(self.join(vec![("a", a), ("b", b)], |t| {
                    format!("dot({}, {})", t[0], t[1])
                }))
            }
            Op::Smoothstep => {
                let a = self.wire(n, "e0", false)?;
                let b = self.wire(n, "e1", false)?;
                let x = self.wire(n, "x", false)?;
                Ok(self.join(vec![("e0", a), ("e1", b), ("x", x)], |t| {
                    format!("smoothstep({}, {}, {})", t[0], t[1], t[2])
                }))
            }
            Op::Swizzle(mask) => {
                let v = self.wire(n, "v", true)?;
                Ok(self.join(vec![("v", v)], |t| format!("{}.{mask}", t[0])))
            }
            Op::Expression(code) => {
                let mut text = code.clone();
                for port in ["a", "b", "c", "d"] {
                    if n.inputs.get(port).is_some() {
                        let e = self.wire(n, port, true)?;
                        text = replace_word(&text, port, &e.text);
                    }
                }
                Ok(Expr {
                    text,
                    spans: vec![],
                })
            }
            Op::Call(f) => {
                let _ = f;
                Err(err(
                    "graph::node",
                    &n.id,
                    None,
                    "library calls are not part of the spike".into(),
                ))
            }
            Op::SampleTexture2d | Op::StaticSwitch(_) => Err(err(
                "graph::node",
                &n.id,
                None,
                "textures and static switches are not part of the spike".into(),
            )),
            Op::SurfaceOutput => Err(err(
                "graph::node",
                &n.id,
                None,
                "an output node cannot be an input".into(),
            )),
        }
    }
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut String| {
        if cur == word {
            out.push_str(with);
        } else {
            out.push_str(cur);
        }
        cur.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            cur.push(c);
        } else {
            flush(&mut cur, &mut out);
            out.push(c);
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// The module whose `params` the graph reads (`prism_generated::<module>`).
pub fn module_name(g: &Graph) -> &str {
    g.host.as_deref().unwrap_or(&g.name)
}

/// Compiles `graph` (read from `path`, for the header) to the text of a `surface@1` user module.
pub fn compile(graph: &Graph, path: &str) -> Result<Compiled, GraphError> {
    if graph.version != 1 {
        return Err(GraphError {
            code: "graph::version",
            message: format!("format version {} (this spike reads 1)", graph.version),
            node: None,
            port: None,
        });
    }
    let mut nodes = HashMap::new();
    for n in &graph.nodes {
        if nodes.insert(n.id.as_str(), n).is_some() {
            return Err(err(
                "graph::structure",
                &n.id,
                None,
                format!("node id `{}` is used twice", n.id),
            ));
        }
    }
    let outs: Vec<&Node> = graph
        .nodes
        .iter()
        .filter(|n| n.op == Op::SurfaceOutput)
        .collect();
    let [out] = outs.as_slice() else {
        return Err(GraphError {
            code: "graph::structure",
            message: format!("expected one SurfaceOutput, found {}", outs.len()),
            node: None,
            port: None,
        });
    };
    let mut cx = Ctx {
        graph,
        nodes,
        module: module_name(graph).to_string(),
        uses: HashMap::new(),
        bound: HashMap::new(),
        stack: Vec::new(),
        lets: Vec::new(),
    };
    cx.count_uses(&out.id, &mut HashSet::new());
    for (port, _) in &out.inputs.0 {
        if !SURFACE_FIELDS.contains(&port.as_str()) {
            return Err(err(
                "graph::input",
                &out.id,
                Some(port),
                format!("SurfaceOutput has no port `{port}`"),
            ));
        }
    }
    // Schedule: output ports in `Surface` field order, post-order inside each.
    let mut assigns: Vec<(&str, Expr)> = Vec::new();
    for field in SURFACE_FIELDS {
        if out.inputs.get(field).is_some() {
            let e = cx.wire(out, field, false)?;
            assigns.push((field, e));
        }
    }

    // Emit.
    let mut lines: Vec<String> = Vec::new();
    let mut map = SourceMap::default();
    let mut push = |lines: &mut Vec<String>, text: String, spans: Vec<Span>| {
        lines.push(text);
        map.lines.push(spans);
    };
    push(
        &mut lines,
        format!("// Generated from {path} (surface@1). Edit the graph, not this file."),
        vec![],
    );
    push(
        &mut lines,
        "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};".into(),
        vec![],
    );
    push(
        &mut lines,
        format!("import prism_generated::{};", cx.module),
        vec![],
    );
    push(&mut lines, String::new(), vec![]);
    push(
        &mut lines,
        "fn surface(in: SurfaceInput) -> Surface {".into(),
        vec![],
    );
    push(&mut lines, "    var s = default_surface();".into(), vec![]);
    let mk = |indent: usize, e: &Expr, base: usize, owner: &str, port: Option<&str>| {
        // Owner first (whole statement), then the inlined nodes, outermost first.
        let mut v = vec![Span {
            start: 1,
            end: u32::MAX,
            node: owner.to_string(),
            port: port.map(str::to_string),
        }];
        for (s, t, n, p) in &e.spans {
            v.push(Span {
                start: (indent + base + s + 1) as u32,
                end: (indent + base + t + 1) as u32,
                node: n.clone(),
                port: p.clone(),
            });
        }
        v
    };
    for (name, id, e) in &cx.lets {
        let head = format!("    let {name} = ");
        let spans = mk(0, e, head.len(), id, None);
        push(&mut lines, format!("{head}{};", e.text), spans);
    }
    for (field, e) in &assigns {
        let head = format!("    s.{field} = ");
        let spans = mk(0, e, head.len(), &out.id, Some(field));
        push(&mut lines, format!("{head}{};", e.text), spans);
    }
    push(&mut lines, "    return s;".into(), vec![]);
    push(&mut lines, "}".into(), vec![]);
    let mut wesl = lines.join("\n");
    wesl.push('\n');
    let mut h = std::collections::hash_map::DefaultHasher::new();
    wesl.hash(&mut h);
    Ok(Compiled {
        key: h.finish(),
        wesl,
        map,
    })
}

/// Properties by name (for the dynamic loader's layout).
pub fn property_names(g: &Graph) -> BTreeMap<String, &Property> {
    g.properties
        .iter()
        .map(|p| {
            let n = match p {
                Property::Param { name, .. }
                | Property::Texture { name, .. }
                | Property::Variant { name, .. } => name.clone(),
            };
            (n, p)
        })
        .collect()
}
