//! The node scanner (proposal §3.2): `/// @node` annotations and `.nodes.ron` sidecars become
//! [`CallSig`]s.
//!
//! `///` lines are comments, so WESL ignores them. The scanner parses the module with
//! `wgsl-parse` (a dependency of `wesl` already), which gives the **byte span of every
//! declaration** and drops comments, and pairs each run of `///` lines directly above a function
//! (attribute lines such as `@if(..)` may sit between) with that function:
//!
//! ```wesl
//! /// Fractal Brownian motion: layered noise, `octaves` layers of `lacunarity` and `gain`.
//! /// @node(category = "Noise", name = "FBM 3D", keywords = "clouds, fractal")
//! /// @param(octaves, range = 1..8, default = 4)
//! /// @param(lacunarity, default = 2.0)
//! /// @stage(any)
//! fn fbm3(p: vec3<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 { .. }
//! ```
//!
//! | Annotation | Meaning |
//! |---|---|
//! | plain text | the description (tooltip and search) |
//! | `@node(category, name, keywords, icon, deprecated, default_input)` | marks the function as a node; `default_input` is the port a dropped wire connects to when several fit |
//! | `@param(port, range = a..b, default = x, ui = "color" \| "hdr" \| "slider", hidden)` | metadata of one input port |
//! | `@out(a, b)` | names the output ports (a struct return: its members, in order; a `vec2` return: its components) |
//! | `@stage(any \| fragment \| vertex \| compute \| light \| ambient)` | where the node may be used (default `any`) |
//! | `@requires(reads = depth, feature = clearcoat)` | what the contract must provide |
//!
//! **The ports come from the signature**, so an annotation never repeats a type: a texture and
//! its sampler (`t: texture_2d<f32>, s: sampler`) become one port named after the texture, a
//! struct return becomes one output per member, and a function with a struct input (or a pointer,
//! an array, ..) is skipped with a note, except `LightInput`, `AmbientInput` and `Surface`, which
//! have no port: the light chains pass their own `l`, `a` and `s` ([`Implicit`]). **Sidecars** (`Nodes(module: .., nodes: [..], hide:
//! [..])`) override the annotation, which overrides the signature, and can make a node out of a
//! function the author does not own.
//!
//! Every function of a module ends in one of the [`FnStatus`]es; the coverage test of the
//! libraries fails on [`FnStatus::Uncovered`] (a function that is neither a node, nor hidden, nor
//! skipped on purpose).

use std::collections::BTreeMap;
use std::fmt;

use wgsl_parse::syntax::{
    Attribute, Expression, Function, GlobalDeclaration, Struct, TypeExpression,
};

use crate::library::{
    CallIn, CallOut, CallSig, Implicit, ImplicitArg, NodeMeta, PortUi, Requirement, StageReq,
};
use crate::lit::Lit;
use crate::model::Space;
use crate::syntax::{self, Field, K, Lines, V};
use crate::ty::{Dim, Scalar, Ty};

/// What became of one function of a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FnStatus {
    /// A node: it has `@node` or a sidecar entry, and a signature the graph can represent.
    Node,
    /// It has `@node` or a sidecar entry, but the graph cannot represent its signature (a struct
    /// input, a pointer, ..): the reason.
    Skipped(String),
    /// A sidecar's `hide` lists it.
    Hidden,
    /// A function that is an entry point (`@compute`, `@vertex`, `@fragment`).
    EntryPoint,
    /// No `@node`, no sidecar entry and not hidden: the coverage test fails on it.
    Uncovered,
}

/// One function of a scanned module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnReport {
    /// The function's name.
    pub name: String,
    /// 1-based line of the `fn`.
    pub line: usize,
    /// What became of it.
    pub status: FnStatus,
}

/// Something the scanner wants the author to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanNote {
    /// The function it is about.
    pub function: Option<String>,
    /// 1-based line (0 when unknown).
    pub line: usize,
    /// What happened.
    pub message: String,
}

impl fmt::Display for ScanNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.function {
            Some(n) => write!(f, "{n} (line {}): {}", self.line, self.message),
            None => write!(f, "line {}: {}", self.line, self.message),
        }
    }
}

/// What a scan of one module found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanReport {
    /// The module.
    pub module: String,
    /// Every function, in source order.
    pub functions: Vec<FnReport>,
    /// Skipped functions, ignored annotations, a stage that contradicts the body, ..
    pub notes: Vec<ScanNote>,
    /// The paths whose signature a graph must be compiled again for (added, removed or changed
    /// against the scan before this one); filled by [`NodeLibrary::scan_module`](crate::NodeLibrary::scan_module).
    pub changed: Vec<String>,
}

impl ScanReport {
    /// The functions that are neither a node, hidden nor skipped on purpose.
    pub fn uncovered(&self) -> Vec<&str> {
        self.of(|s| matches!(s, FnStatus::Uncovered))
    }

    /// The nodes.
    pub fn nodes(&self) -> Vec<&str> {
        self.of(|s| matches!(s, FnStatus::Node))
    }

    /// The functions with `@node` that the graph cannot represent.
    pub fn skipped(&self) -> Vec<(&str, &str)> {
        self.functions
            .iter()
            .filter_map(|f| match &f.status {
                FnStatus::Skipped(why) => Some((f.name.as_str(), why.as_str())),
                _ => None,
            })
            .collect()
    }

    fn of(&self, f: impl Fn(&FnStatus) -> bool) -> Vec<&str> {
        self.functions
            .iter()
            .filter(|x| f(&x.status))
            .map(|x| x.name.as_str())
            .collect()
    }
}

/// The module (or its sidecar) could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanError {
    /// The module.
    pub module: String,
    /// `"wesl"` or `"sidecar"`.
    pub source: &'static str,
    /// 1-based line (0 when unknown).
    pub line: usize,
    /// 1-based column.
    pub col: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} of `{}` ({}:{}): {}",
            self.source, self.module, self.line, self.col, self.message
        )
    }
}

impl std::error::Error for ScanError {}

/// The result of [`scan`].
pub(crate) struct Scanned {
    pub nodes: Vec<CallSig>,
    pub hidden: Vec<String>,
    pub report: ScanReport,
}

/// `fbm_3d` to `Fbm 3d`, `sd_box2` to `Sd Box2`.
pub fn title_case(name: &str) -> String {
    name.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| {
                f.to_uppercase().collect::<String>() + c.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// ---------------------------------------------------------------------------
// Annotations
// ---------------------------------------------------------------------------

/// A value in an annotation or a sidecar.
#[derive(Clone, Debug, PartialEq)]
enum Pv {
    Num { v: f64, int: bool },
    Bool(bool),
    Str(String),
    Ident(String),
    Tuple(Vec<Pv>),
    Range(f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
enum Arg {
    Pos(Pv),
    Kv(String, Pv),
}

#[derive(Clone, Debug)]
struct Ann {
    name: String,
    args: Vec<Arg>,
}

/// Splits `s` at the top-level occurrences of `sep` (outside quotes and parentheses).
fn split_top(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut quoted, mut start) = (0i32, false, 0usize);
    let mut prev = '\0';
    for (i, c) in s.char_indices() {
        match c {
            '"' if prev != '\\' => quoted = !quoted,
            '(' | '[' if !quoted => depth += 1,
            ')' | ']' if !quoted => depth -= 1,
            c if c == sep && !quoted && depth == 0 => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
        prev = c;
    }
    out.push(&s[start..]);
    out
}

fn parse_num(s: &str) -> Option<(f64, bool)> {
    let t = s.trim();
    let int = !t.contains(['.', 'e', 'E']);
    let t = t
        .strip_suffix('f')
        .or_else(|| t.strip_suffix('i'))
        .unwrap_or(t);
    t.parse::<f64>().ok().map(|v| (v, int))
}

fn parse_pv(s: &str) -> Result<Pv, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("a value is missing".into());
    }
    if let Some(inner) = t.strip_prefix('"') {
        return inner
            .strip_suffix('"')
            .map(|x| Pv::Str(x.replace("\\\"", "\"")))
            .ok_or_else(|| format!("unterminated string {t}"));
    }
    if let Some(inner) = t.strip_prefix('(') {
        let inner = inner
            .strip_suffix(')')
            .ok_or_else(|| format!("unclosed `(` in {t}"))?;
        let items = split_top(inner, ',')
            .into_iter()
            .filter(|x| !x.trim().is_empty())
            .map(parse_pv)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(Pv::Tuple(items));
    }
    if let Some((a, b)) = t.split_once("..")
        && let (Some((a, _)), Some((b, _))) = (parse_num(a), parse_num(b))
    {
        return Ok(Pv::Range(a, b));
    }
    if let Some((v, int)) = parse_num(t) {
        return Ok(Pv::Num { v, int });
    }
    match t {
        "true" => Ok(Pv::Bool(true)),
        "false" => Ok(Pv::Bool(false)),
        _ if t
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') =>
        {
            Ok(Pv::Ident(t.to_string()))
        }
        _ => Err(format!("cannot read the value `{t}`")),
    }
}

/// `@name(args)` or `@name`.
fn parse_ann(line: &str) -> Result<Ann, String> {
    let rest = line.trim().trim_start_matches('@');
    let (name, args) = match rest.split_once('(') {
        Some((n, a)) => {
            let a = a
                .trim_end()
                .strip_suffix(')')
                .ok_or_else(|| format!("`@{}`: the closing `)` is missing", n.trim()))?;
            (n.trim(), a)
        }
        None => (rest.trim(), ""),
    };
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("`{line}` is not an annotation"));
    }
    let mut out = Vec::new();
    for piece in split_top(args, ',') {
        let p = piece.trim();
        if p.is_empty() {
            continue;
        }
        // `key = value`, where the `=` is outside quotes and parentheses and not `..=`/`==`.
        let parts = split_top(p, '=');
        if parts.len() == 2 && !parts[0].trim().is_empty() && !parts[1].trim().is_empty() {
            out.push(Arg::Kv(
                parts[0].trim().to_string(),
                parse_pv(parts[1]).map_err(|e| format!("`@{name}`: {e}"))?,
            ));
        } else {
            out.push(Arg::Pos(
                parse_pv(p).map_err(|e| format!("`@{name}`: {e}"))?,
            ));
        }
    }
    Ok(Ann {
        name: name.to_string(),
        args: out,
    })
}

/// What the `///` run above a function says.
#[derive(Default)]
struct Annotations {
    description: String,
    node: Option<Vec<Arg>>,
    params: Vec<(String, Vec<Arg>)>,
    out: Option<Vec<String>>,
    stage: Option<StageReq>,
    requires: Vec<Requirement>,
    space: Option<Space>,
}

fn pv_text(pv: &Pv) -> String {
    match pv {
        Pv::Str(s) | Pv::Ident(s) => s.clone(),
        Pv::Num { v, .. } => v.to_string(),
        Pv::Bool(b) => b.to_string(),
        Pv::Tuple(_) | Pv::Range(..) => String::new(),
    }
}

fn read_annotations(
    lines: &[(usize, String)],
    func: &str,
    notes: &mut Vec<ScanNote>,
) -> Annotations {
    let mut a = Annotations::default();
    let mut desc: Vec<&str> = Vec::new();
    let note = |notes: &mut Vec<ScanNote>, line: usize, message: String| {
        notes.push(ScanNote {
            function: Some(func.to_string()),
            line,
            message,
        });
    };
    for (line, text) in lines {
        let t = text.trim();
        if !t.starts_with('@') {
            if !t.is_empty() {
                desc.push(t);
            }
            continue;
        }
        let ann = match parse_ann(t) {
            Ok(x) => x,
            Err(e) => {
                note(notes, *line, e);
                continue;
            }
        };
        match ann.name.as_str() {
            "node" => a.node = Some(ann.args),
            "param" => {
                let mut args = ann.args;
                match args.first() {
                    Some(Arg::Pos(Pv::Ident(port))) => {
                        let port = port.clone();
                        args.remove(0);
                        a.params.push((port, args));
                    }
                    _ => note(
                        notes,
                        *line,
                        "`@param` starts with the port name: `@param(octaves, default = 4)`".into(),
                    ),
                }
            }
            "out" => {
                a.out = Some(
                    ann.args
                        .iter()
                        .filter_map(|x| match x {
                            Arg::Pos(Pv::Ident(n)) => Some(n.clone()),
                            _ => None,
                        })
                        .collect(),
                )
            }
            "stage" => match ann.args.first() {
                Some(Arg::Pos(Pv::Ident(s))) => match StageReq::parse(s) {
                    Some(st) => a.stage = Some(st),
                    None => note(
                        notes,
                        *line,
                        format!(
                            "`@stage({s})`: the stages are any, fragment, vertex, compute, light and ambient"
                        ),
                    ),
                },
                _ => note(notes, *line, "`@stage` takes one stage".into()),
            },
            "space" => match ann.args.first() {
                Some(Arg::Pos(Pv::Ident(s))) => match Space::parse(s) {
                    Some(sp) => a.space = Some(sp),
                    None => note(
                        notes,
                        *line,
                        format!(
                            "`@space({s})`: the spaces are object, world, view, clip and tangent"
                        ),
                    ),
                },
                _ => note(notes, *line, "`@space` takes one space".into()),
            },
            "requires" => {
                for arg in &ann.args {
                    let Arg::Kv(k, v) = arg else {
                        note(
                            notes,
                            *line,
                            "`@requires(reads = depth, feature = clearcoat)`".into(),
                        );
                        continue;
                    };
                    let names: Vec<String> = pv_text(v)
                        .split(['|', ','])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    match k.as_str() {
                        "reads" => a.requires.extend(names.into_iter().map(Requirement::Reads)),
                        "feature" => a
                            .requires
                            .extend(names.into_iter().map(Requirement::Feature)),
                        other => note(
                            notes,
                            *line,
                            format!("`@requires({other} = ..)`: only `reads` and `feature`"),
                        ),
                    }
                }
            }
            other => note(
                notes,
                *line,
                format!(
                    "unknown annotation `@{other}` (the known ones: node, param, out, stage, space, requires)"
                ),
            ),
        }
    }
    a.description = desc.join(" ");
    a
}

// ---------------------------------------------------------------------------
// Signatures
// ---------------------------------------------------------------------------

type Structs = BTreeMap<String, Vec<(String, Ty)>>;

/// The input ports, output ports and implicit struct arguments of a function.
type Signature = (Vec<CallIn>, Vec<CallOut>, Vec<ImplicitArg>);

fn scalar_of(name: &str) -> Option<Scalar> {
    match name {
        "f32" => Some(Scalar::F32),
        "i32" => Some(Scalar::I32),
        "u32" => Some(Scalar::U32),
        "bool" => Some(Scalar::Bool),
        _ => None,
    }
}

fn template_ident(t: &TypeExpression) -> Option<String> {
    let args = t.template_args.as_ref()?;
    match args.as_slice() {
        [one] => match &*one.expression {
            Expression::TypeOrIdentifier(inner) if inner.template_args.is_none() => {
                Some(inner.ident.name().clone())
            }
            _ => None,
        },
        _ => None,
    }
}

/// The graph type of a WESL type, with `Err(reason)` when a port cannot hold it.
fn ty_of(t: &TypeExpression) -> Result<Ty, String> {
    let name = t.ident.name().clone();
    let name = name.as_str();
    if t.path.is_some() {
        return Err(format!("the type `{name}` comes from another module"));
    }
    if t.template_args.is_none()
        && let Some(s) = scalar_of(name)
    {
        return Ok(Ty::Scalar(s));
    }
    // vec3<f32> and vec3f.
    if let Some(rest) = name.strip_prefix("vec")
        && let Some(n) = rest.chars().next().and_then(|c| c.to_digit(10))
        && (2..=4).contains(&n)
    {
        let suffix = &rest[1..];
        let scalar = match suffix {
            "" => template_ident(t).and_then(|s| scalar_of(&s)),
            "f" => Some(Scalar::F32),
            "i" => Some(Scalar::I32),
            "u" => Some(Scalar::U32),
            _ => None,
        };
        return scalar
            .map(|s| Ty::Vec(n as u8, s))
            .ok_or_else(|| format!("the vector type `{name}` is not of f32, i32, u32 or bool"));
    }
    if let Some(rest) = name.strip_prefix("mat") {
        let mut chars = rest.chars();
        let (c, x, r) = (chars.next(), chars.next(), chars.next());
        let tail: String = chars.collect();
        if let (Some(c), Some('x'), Some(r)) = (c, x, r)
            && c == r
            && matches!(c, '2' | '3' | '4')
        {
            let f32_ok = match tail.as_str() {
                "" => template_ident(t).as_deref() == Some("f32"),
                "f" => true,
                _ => false,
            };
            if f32_ok {
                return Ok(Ty::Mat(c.to_digit(10).unwrap_or(4) as u8));
            }
        }
        return Err(format!(
            "the matrix type `{name}` is not a square f32 matrix"
        ));
    }
    let tex = match name {
        "texture_2d" => Some(Dim::D2),
        "texture_3d" => Some(Dim::D3),
        "texture_cube" => Some(Dim::Cube),
        "texture_2d_array" => Some(Dim::D2Array),
        _ => None,
    };
    if let Some(d) = tex {
        return if template_ident(t).as_deref() == Some("f32") {
            Ok(Ty::Texture(d))
        } else {
            Err(format!("`{name}` must be of f32 to be a texture port"))
        };
    }
    if name == "ptr" {
        return Err("a pointer parameter".into());
    }
    if name == "array" {
        return Err("an array".into());
    }
    Err(format!(
        "the type `{name}` has no port (a struct input, or another type)"
    ))
}

fn members_of(s: &Struct) -> Option<Vec<(String, Ty)>> {
    s.members
        .iter()
        .map(|m| ty_of(&m.ty).ok().map(|t| (m.ident.name().clone(), t)))
        .collect()
}

fn struct_members(g: &wgsl_parse::syntax::TranslationUnit) -> Structs {
    let mut out = Structs::new();
    for d in &g.global_declarations {
        if let GlobalDeclaration::Struct(s) = &**d
            && let Some(m) = members_of(s)
        {
            out.insert(s.ident.name().clone(), m);
        }
    }
    out
}

/// The input and output ports of `f`, or why it is not a node.
fn signature(f: &Function, structs: &Structs) -> Result<Signature, String> {
    let mut inputs: Vec<CallIn> = Vec::new();
    let mut implicit: Vec<ImplicitArg> = Vec::new();
    let mut i = 0;
    while i < f.parameters.len() {
        let p = &f.parameters[i];
        let name = p.ident.name().clone();
        // `LightInput`, `AmbientInput` and `Surface` are the light chain's own values.
        if let Some(kind) = Implicit::parse(p.ty.ident.name().as_str())
            && p.ty.template_args.is_none()
        {
            implicit.push(ImplicitArg {
                before: inputs.len(),
                kind,
            });
            i += 1;
            continue;
        }
        let ty = ty_of(&p.ty).map_err(|e| format!("parameter `{name}`: {e}"))?;
        if ty.is_texture() {
            let next = f.parameters.get(i + 1);
            let is_sampler = next.is_some_and(|n| {
                n.ty.ident.name().as_str() == "sampler" && n.ty.template_args.is_none()
            });
            if !is_sampler {
                return Err(format!(
                    "parameter `{name}`: a texture port needs its `sampler` right after it"
                ));
            }
            i += 1;
        }
        inputs.push(CallIn::new(&name, ty, None));
        i += 1;
    }
    let Some(ret) = &f.return_type else {
        return Err("it returns nothing".into());
    };
    let rname = ret.ident.name().clone();
    let outputs = if let Some(members) = structs.get(&rname).filter(|_| ret.path.is_none()) {
        members
            .iter()
            .map(|(n, t)| CallOut {
                name: n.clone(),
                ty: *t,
                member: Some(n.clone()),
            })
            .collect()
    } else {
        let ty = ty_of(ret).map_err(|e| format!("return type: {e}"))?;
        if ty.is_texture() {
            return Err("it returns a texture".into());
        }
        vec![CallOut {
            name: "out".into(),
            ty,
            member: None,
        }]
    };
    Ok((inputs, outputs, implicit))
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

fn as_f32(pv: &Pv) -> Option<f32> {
    match pv {
        Pv::Num { v, .. } => Some(*v as f32),
        _ => None,
    }
}

/// The literal `pv` stands for as a value of `ty` (the type comes from the signature, so a bare
/// `4` is an `i32` for an `i32` port and `4.0` an `f32` for an `f32` one).
fn lit_for(ty: Ty, pv: &Pv) -> Result<Lit, String> {
    let bad = || format!("a default for a `{}` port cannot be {pv:?}", ty.wgsl());
    match (ty, pv) {
        (Ty::Scalar(Scalar::F32), Pv::Num { v, .. }) => Ok(Lit::F32(*v as f32)),
        (Ty::Scalar(Scalar::I32), Pv::Num { v, .. }) if v.fract() == 0.0 => Ok(Lit::I32(*v as i32)),
        (Ty::Scalar(Scalar::U32), Pv::Num { v, .. }) if v.fract() == 0.0 && *v >= 0.0 => {
            Ok(Lit::U32(*v as u32))
        }
        (Ty::Scalar(Scalar::Bool), Pv::Bool(b)) => Ok(Lit::Bool(*b)),
        (Ty::Vec(n, s), Pv::Tuple(items)) if items.len() == n as usize => match s {
            Scalar::F32 => items
                .iter()
                .map(as_f32)
                .collect::<Option<Vec<_>>>()
                .map(Lit::Vec)
                .ok_or_else(bad),
            Scalar::I32 => items
                .iter()
                .map(|x| as_f32(x).map(|f| f as i32))
                .collect::<Option<Vec<_>>>()
                .map(Lit::IVec)
                .ok_or_else(bad),
            Scalar::U32 => items
                .iter()
                .map(|x| as_f32(x).map(|f| f as u32))
                .collect::<Option<Vec<_>>>()
                .map(Lit::UVec)
                .ok_or_else(bad),
            Scalar::Bool => items
                .iter()
                .map(|x| match x {
                    Pv::Bool(b) => Some(*b),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .map(Lit::BVec)
                .ok_or_else(bad),
        },
        // One number for a float vector is a splat: `default = 0.5` for a `vec3<f32>`.
        (Ty::Vec(n, Scalar::F32), Pv::Num { v, .. }) => Ok(Lit::Vec(vec![*v as f32; n as usize])),
        _ => Err(bad()),
    }
}

fn range_of(pv: &Pv) -> Option<(f32, f32)> {
    match pv {
        Pv::Range(a, b) => Some((*a as f32, *b as f32)),
        Pv::Tuple(t) if t.len() == 2 => Some((as_f32(&t[0])?, as_f32(&t[1])?)),
        _ => None,
    }
}

/// Applies the keys of `@param(..)` (or a sidecar's `params`) to a port.
fn apply_param(
    port: &mut CallIn,
    args: &[(String, Pv)],
    func: &str,
    line: usize,
    notes: &mut Vec<ScanNote>,
) {
    for (k, v) in args {
        let mut warn = |message: String| {
            notes.push(ScanNote {
                function: Some(func.to_string()),
                line,
                message,
            })
        };
        match k.as_str() {
            "range" => match range_of(v) {
                Some(r) => port.range = Some(r),
                None => warn(format!("`@param({}, range = ..)` takes `a..b`", port.name)),
            },
            "default" => match lit_for(port.ty, v) {
                Ok(l) => port.default = Some(l),
                Err(e) => warn(format!("`@param({})`: {e}", port.name)),
            },
            "ui" => match PortUi::parse(&pv_text(v)) {
                Some(u) => port.ui = Some(u),
                None => warn(format!(
                    "`@param({}, ui = ..)` is color, hdr or slider",
                    port.name
                )),
            },
            "hidden" => port.hidden = !matches!(v, Pv::Bool(false)),
            other => warn(format!(
                "`@param({}, {other} = ..)`: the keys are range, default, ui and hidden",
                port.name
            )),
        }
    }
}

/// `@param(.., hidden)` as `hidden = true`.
fn kv_args(args: Vec<Arg>) -> Vec<(String, Pv)> {
    args.into_iter()
        .filter_map(|a| match a {
            Arg::Kv(k, v) => Some((k, v)),
            Arg::Pos(Pv::Ident(flag)) => Some((flag, Pv::Bool(true))),
            Arg::Pos(_) => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Sidecar
// ---------------------------------------------------------------------------

#[derive(Default)]
struct SidecarEntry {
    function: String,
    line: usize,
    fields: Vec<(String, Pv)>,
    params: Vec<(String, Vec<(String, Pv)>)>,
    out: Option<Vec<String>>,
}

#[derive(Default)]
struct Sidecar {
    nodes: Vec<SidecarEntry>,
    hide: Vec<String>,
}

fn v_to_pv(v: &V) -> Option<Pv> {
    match &v.kind {
        K::Num { value, int } => Some(Pv::Num {
            v: *value,
            int: *int,
        }),
        K::Bool(b) => Some(Pv::Bool(*b)),
        K::Str(s) => Some(Pv::Str(s.clone())),
        K::Ident(s) => Some(Pv::Ident(s.clone())),
        K::Tuple(items) | K::List(items) => items
            .iter()
            .map(v_to_pv)
            .collect::<Option<Vec<_>>>()
            .map(Pv::Tuple),
        _ => None,
    }
}

fn struct_fields(v: &V) -> Option<&[Field]> {
    match &v.kind {
        K::Struct(f) | K::CallStruct { fields: f, .. } => Some(f),
        K::Tuple(t) if t.is_empty() => Some(&[]),
        _ => None,
    }
}

fn read_sidecar(module: &str, text: &str, notes: &mut Vec<ScanNote>) -> Result<Sidecar, ScanError> {
    let lines = Lines::new(text);
    let err = |span: &std::ops::Range<usize>, message: String| {
        let (line, col) = lines.line_col(text, span.start);
        ScanError {
            module: module.to_string(),
            source: "sidecar",
            line: line as usize,
            col: col as usize,
            message,
        }
    };
    let tree = syntax::parse(text).map_err(|e| ScanError {
        module: module.to_string(),
        source: "sidecar",
        line: e.line as usize,
        col: e.col as usize,
        message: e.message,
    })?;
    let fields = struct_fields(&tree).ok_or_else(|| {
        err(
            &tree.span,
            "a sidecar is `Nodes(module: .., nodes: [..], hide: [..])`".into(),
        )
    })?;
    let mut out = Sidecar::default();
    for f in fields {
        match f.key.as_str() {
            "module" => {
                let K::Str(m) = &f.value.kind else {
                    return Err(err(&f.value.span, "`module` is a string".into()));
                };
                if m != module {
                    notes.push(ScanNote {
                        function: None,
                        line: lines.line_col(text, f.value.span.start).0 as usize,
                        message: format!(
                            "the sidecar says `module: \"{m}\"` but it was read for `{module}`"
                        ),
                    });
                }
            }
            "hide" => {
                let K::List(items) = &f.value.kind else {
                    return Err(err(
                        &f.value.span,
                        "`hide` is a list of function names".into(),
                    ));
                };
                for it in items {
                    match &it.kind {
                        K::Str(s) => out.hide.push(s.clone()),
                        _ => return Err(err(&it.span, "`hide` lists strings".into())),
                    }
                }
            }
            "nodes" => {
                let K::List(items) = &f.value.kind else {
                    return Err(err(
                        &f.value.span,
                        "`nodes` is a list of `(fn: \"name\", ..)`".into(),
                    ));
                };
                for it in items {
                    let ef = struct_fields(it).ok_or_else(|| {
                        err(&it.span, "a node entry is `(fn: \"name\", ..)`".into())
                    })?;
                    let mut e = SidecarEntry {
                        line: lines.line_col(text, it.span.start).0 as usize,
                        ..SidecarEntry::default()
                    };
                    for x in ef {
                        match x.key.as_str() {
                            "fn" => match &x.value.kind {
                                K::Str(s) => e.function = s.clone(),
                                _ => return Err(err(&x.value.span, "`fn` is a string".into())),
                            },
                            "params" => {
                                let ps = struct_fields(&x.value).ok_or_else(|| {
                                    err(
                                        &x.value.span,
                                        "`params: (port: (range: (a, b), ..))`".into(),
                                    )
                                })?;
                                for p in ps {
                                    let pf = struct_fields(&p.value).ok_or_else(|| {
                                        err(
                                            &p.value.span,
                                            "a port entry is `(range: .., default: ..)`".into(),
                                        )
                                    })?;
                                    let mut kv = Vec::new();
                                    for q in pf {
                                        let pv = v_to_pv(&q.value).ok_or_else(|| {
                                            err(
                                                &q.value.span,
                                                format!("cannot read the value of `{}`", q.key),
                                            )
                                        })?;
                                        kv.push((q.key.clone(), pv));
                                    }
                                    e.params.push((p.key.clone(), kv));
                                }
                            }
                            "out" => match &x.value.kind {
                                K::List(l) | K::Tuple(l) => {
                                    e.out = Some(
                                        l.iter()
                                            .filter_map(|v| match &v.kind {
                                                K::Str(s) | K::Ident(s) => Some(s.clone()),
                                                _ => None,
                                            })
                                            .collect(),
                                    )
                                }
                                _ => {
                                    return Err(err(
                                        &x.value.span,
                                        "`out` is a list of names".into(),
                                    ));
                                }
                            },
                            "category" | "name" | "keywords" | "icon" | "deprecated" | "stage"
                            | "description" | "renamed_from" | "requires" | "default_input" => {
                                let pv = v_to_pv(&x.value).ok_or_else(|| {
                                    err(
                                        &x.value.span,
                                        format!("cannot read the value of `{}`", x.key),
                                    )
                                })?;
                                e.fields.push((x.key.clone(), pv));
                            }
                            other => {
                                return Err(err(
                                    &x.key_span,
                                    format!(
                                        "unknown field `{other}` in a sidecar node (fn, category, name, keywords, icon, deprecated, default_input, stage, description, renamed_from, params, out)"
                                    ),
                                ));
                            }
                        }
                    }
                    if e.function.is_empty() {
                        return Err(err(&it.span, "a node entry needs `fn: \"name\"`".into()));
                    }
                    out.nodes.push(e);
                }
            }
            other => {
                return Err(err(
                    &f.key_span,
                    format!("unknown field `{other}` in a sidecar (module, nodes, hide)"),
                ));
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// The scan
// ---------------------------------------------------------------------------

/// The `///` run directly above the function that starts at byte `start`, with the 1-based line
/// of each, and the 1-based line of the function.
fn doc_run(source: &str, start: usize) -> (Vec<(usize, String)>, usize) {
    let lines: Vec<&str> = source.split('\n').collect();
    let mut offset = 0usize;
    let mut fn_line = 0usize;
    for (i, l) in lines.iter().enumerate() {
        if start < offset + l.len() + 1 {
            fn_line = i;
            break;
        }
        offset += l.len() + 1;
    }
    // `start` is the first token of the declaration: its first attribute (`@if(..)`) or the `fn`.
    // Attribute lines may sit above or below the docs; the docs are the run of `///` lines that
    // touches the declaration on either side of its attributes.
    let is_attr = |l: &str| {
        let t = l.trim_start();
        t.starts_with('@') && !t.starts_with("///")
    };
    let mut top = fn_line;
    while top > 0 && is_attr(lines[top - 1]) {
        top -= 1;
    }
    let mut run = Vec::new();
    let mut k = top;
    while k > 0 {
        let t = lines[k - 1].trim_start();
        if let Some(text) = t.strip_prefix("///") {
            run.push((k, text.trim().to_string()));
            k -= 1;
        } else {
            break;
        }
    }
    run.reverse();
    // Docs between the attributes and the `fn`.
    let mut line = fn_line;
    if run.is_empty() {
        let mut j = fn_line;
        while j < lines.len() {
            let t = lines[j].trim_start();
            if let Some(text) = t.strip_prefix("///") {
                run.push((j + 1, text.trim().to_string()));
            } else if !is_attr(lines[j]) {
                break;
            }
            j += 1;
        }
        if !run.is_empty() {
            line = j;
        }
    }
    (run, line + 1)
}

/// Words in a function that only exist in a fragment: derivatives and implicit-LOD sampling.
const FRAGMENT_ONLY: &[&str] = &[
    "textureSample(",
    "textureSampleBias(",
    "textureSampleCompare(",
    "dpdx(",
    "dpdy(",
    "fwidth(",
    "dpdxFine(",
    "dpdyFine(",
];

fn strip_comments(s: &str) -> String {
    s.lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Scans `source`, the WESL of `module`, with the text of its sidecar.
pub(crate) fn scan(
    module: &str,
    source: &str,
    sidecar: Option<&str>,
) -> Result<Scanned, ScanError> {
    let unit = wgsl_parse::parse_str(source).map_err(|e| {
        let (line, col) = Lines::new(source).line_col(source, e.span.start);
        ScanError {
            module: module.to_string(),
            source: "wesl",
            line: line as usize,
            col: col as usize,
            message: e.error.to_string(),
        }
    })?;
    let structs = struct_members(&unit);
    let mut notes = Vec::new();
    let side = match sidecar {
        Some(text) => read_sidecar(module, text, &mut notes)?,
        None => Sidecar::default(),
    };
    let default_category = module
        .rsplit("::")
        .next()
        .map(title_case)
        .unwrap_or_default();

    let mut nodes = Vec::new();
    let mut functions = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for decl in &unit.global_declarations {
        let GlobalDeclaration::Function(f) = &**decl else {
            continue;
        };
        let name = f.ident.name().clone();
        seen.push(name.clone());
        let span = decl.span();
        let (doc, line) = doc_run(source, span.start);
        let entry_point = f.attributes.iter().any(|a| {
            matches!(
                &**a,
                Attribute::Compute | Attribute::Vertex | Attribute::Fragment
            )
        });
        if entry_point {
            functions.push(FnReport {
                name,
                line,
                status: FnStatus::EntryPoint,
            });
            continue;
        }
        let hidden = side.hide.contains(&name);
        let entry = side.nodes.iter().find(|e| e.function == name);
        let ann = read_annotations(&doc, &name, &mut notes);
        let is_node = ann.node.is_some() || entry.is_some();
        if hidden {
            if is_node {
                notes.push(ScanNote {
                    function: Some(name.clone()),
                    line,
                    message: "it is in `hide` and also marked as a node: `hide` wins".into(),
                });
            }
            functions.push(FnReport {
                name,
                line,
                status: FnStatus::Hidden,
            });
            continue;
        }
        if !is_node {
            functions.push(FnReport {
                name,
                line,
                status: FnStatus::Uncovered,
            });
            continue;
        }
        let (mut inputs, mut outputs, implicit) = match signature(f, &structs) {
            Ok(s) => s,
            Err(why) => {
                notes.push(ScanNote {
                    function: Some(name.clone()),
                    line,
                    message: format!("skipped: {why}"),
                });
                functions.push(FnReport {
                    name,
                    line,
                    status: FnStatus::Skipped(why),
                });
                continue;
            }
        };

        // Precedence: the signature, then the annotation, then the sidecar.
        let path = format!("{module}::{name}");
        let mut meta = NodeMeta {
            title: title_case(&name),
            category: default_category.clone(),
            description: ann.description.clone(),
            ..NodeMeta::default()
        };
        let mut stage = ann.stage.unwrap_or(StageReq::Any);
        let mut requires = ann.requires.clone();
        let mut out_names = ann.out.clone();
        let mut port_edits: Vec<(String, Vec<(String, Pv)>)> = ann
            .params
            .iter()
            .map(|(p, a)| (p.clone(), kv_args(a.clone())))
            .collect();
        let mut fields: Vec<(String, Pv)> = ann.node.clone().map(kv_args).unwrap_or_default();
        if let Some(e) = entry {
            // Sidecar fields replace the annotation's one by one.
            fields.extend(e.fields.iter().cloned());
            port_edits.extend(e.params.iter().cloned());
            if e.out.is_some() {
                out_names.clone_from(&e.out);
            }
        }
        for (k, v) in &fields {
            let text = pv_text(v);
            match k.as_str() {
                "category" => meta.category = text,
                "name" => meta.title = text,
                "keywords" => {
                    meta.keywords = text
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                }
                "icon" => meta.icon = Some(text),
                "deprecated" => {
                    meta.deprecated = Some(if matches!(v, Pv::Bool(true)) {
                        "deprecated".to_string()
                    } else {
                        text
                    })
                }
                "description" => meta.description = text,
                "renamed_from" => meta.renamed_from = Some(text),
                "default_input" => {
                    if inputs.iter().any(|i| i.name == text) {
                        meta.default_input = Some(text);
                    } else {
                        notes.push(ScanNote {
                            function: Some(name.clone()),
                            line,
                            message: format!(
                                "`default_input = \"{text}\"`: the function has no parameter `{text}` (it has {})",
                                inputs
                                    .iter()
                                    .map(|i| format!("`{}`", i.name))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                        });
                    }
                }
                "stage" => match StageReq::parse(&text) {
                    Some(st) => stage = st,
                    None => notes.push(ScanNote {
                        function: Some(name.clone()),
                        line,
                        message: format!("the stage `{text}` does not exist"),
                    }),
                },
                "requires" => {
                    // `requires: "reads:depth"` is not needed: sidecars use annotations for it.
                    notes.push(ScanNote {
                        function: Some(name.clone()),
                        line,
                        message: "`requires` belongs in the `@requires` annotation".into(),
                    });
                }
                "node" => {}
                other => notes.push(ScanNote {
                    function: Some(name.clone()),
                    line,
                    message: format!("`@node({other} = ..)` is not a key (category, name, keywords, icon, deprecated, default_input)"),
                }),
            }
        }
        for (port, kv) in &port_edits {
            match inputs.iter_mut().find(|i| i.name == *port) {
                Some(p) => apply_param(p, kv, &name, line, &mut notes),
                None => notes.push(ScanNote {
                    function: Some(name.clone()),
                    line,
                    message: format!(
                        "`@param({port})`: the function has no parameter `{port}` (it has {})",
                        inputs
                            .iter()
                            .map(|i| i.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                }),
            }
        }
        if let Some(names) = &out_names {
            apply_out(&mut outputs, names, &name, line, &mut notes);
        }
        // A stage that contradicts the body.
        let body = strip_comments(source.get(span.range()).unwrap_or(""));
        if let Some(w) = FRAGMENT_ONLY.iter().find(|w| body.contains(**w))
            && matches!(stage, StageReq::Any | StageReq::Vertex | StageReq::Compute)
        {
            notes.push(ScanNote {
                function: Some(name.clone()),
                line,
                message: format!(
                    "its body calls `{w}..`, which is fragment-only: it needs `@stage(fragment)`"
                ),
            });
        }
        nodes.push(CallSig {
            path,
            inputs,
            outputs,
            implicit,
            stage,
            requires: {
                requires.sort();
                requires.dedup();
                requires
            },
            out_space: ann.space,
            meta,
        });
        functions.push(FnReport {
            name,
            line,
            status: FnStatus::Node,
        });
    }
    // Sidecar entries for functions that do not exist.
    for e in &side.nodes {
        if !seen.contains(&e.function) {
            notes.push(ScanNote {
                function: Some(e.function.clone()),
                line: e.line,
                message: "the sidecar names a function the module does not have".into(),
            });
        }
    }
    for h in &side.hide {
        if !seen.contains(h) {
            notes.push(ScanNote {
                function: Some(h.clone()),
                line: 0,
                message: "`hide` names a function the module does not have".into(),
            });
        }
    }
    Ok(Scanned {
        nodes,
        hidden: side.hide,
        report: ScanReport {
            module: module.to_string(),
            functions,
            notes,
            changed: Vec::new(),
        },
    })
}

/// `@out(a, b)`: names the outputs (the members of a struct return, in order) or splits a vector.
fn apply_out(
    outputs: &mut Vec<CallOut>,
    names: &[String],
    func: &str,
    line: usize,
    notes: &mut Vec<ScanNote>,
) {
    let mut warn = |message: String| {
        notes.push(ScanNote {
            function: Some(func.to_string()),
            line,
            message,
        })
    };
    if outputs.len() == 1 && outputs[0].member.is_none() {
        let ty = outputs[0].ty;
        match (ty.width(), ty.scalar()) {
            (Some(w @ 2..=4), Some(s))
                if !matches!(ty, Ty::Mat(_)) && names.len() == w as usize =>
            {
                let comp = ["x", "y", "z", "w"];
                *outputs = names
                    .iter()
                    .enumerate()
                    .map(|(k, n)| CallOut {
                        name: n.clone(),
                        ty: Ty::Scalar(s),
                        member: Some(comp[k].to_string()),
                    })
                    .collect();
            }
            _ if names.len() == 1 => outputs[0].name.clone_from(&names[0]),
            _ => warn(format!(
                "`@out` lists {} names but the return value is a `{}`: a vector is split into one name per component",
                names.len(),
                ty.wgsl()
            )),
        }
    } else if names.len() == outputs.len() {
        for (o, n) in outputs.iter_mut().zip(names) {
            o.name.clone_from(n);
        }
    } else {
        warn(format!(
            "`@out` lists {} names but the struct return has {} members",
            names.len(),
            outputs.len()
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NodeLibrary;

    const SRC: &str = r#"
import bevy_prism::math::TAU;

struct Pair { a: f32, b: vec3<f32> }

// A plain comment is not a doc.
fn plain(x: f32) -> f32 { return x; }

/// Fractal Brownian motion: layered noise.
/// More text on the second line.
/// @node(category = "Noise", name = "FBM 3D", keywords = "clouds, fractal", icon = "wave")
/// @param(octaves, range = 1..8, default = 4)
/// @param(lacunarity, default = 2.0)
/// @param(p, default = (0.0, 1.0, 2.0))
/// @stage(any)
fn fbm3(p: vec3<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 { return 0.0; }

/// @node
/// @out(f1, f2)
fn worley(p: vec2<f32>) -> vec2<f32> { return p; }

/// @node
/// @stage(fragment)
/// @requires(reads = depth, feature = clearcoat)
fn sample(t: texture_2d<f32>, s: sampler, uv: vec2<f32>) -> vec4<f32> { return textureSample(t, s, uv); }

/// @node
fn pair(x: f32) -> Pair { var p: Pair; return p; }

/// @node
fn takes_struct(p: Pair) -> f32 { return p.a; }

/// @node
fn takes_ptr(p: ptr<function, u32>) -> f32 { return 0.0; }

@if(FANCY)
/// @node(deprecated = "use fbm3")
fn attributed(x: f32) -> f32 { return x; }

/// @node
fn forgot_stage(t: texture_2d<f32>, s: sampler) -> vec4<f32> { return textureSample(t, s, vec2<f32>(0.0)); }

fn helper(x: f32) -> f32 { return x; }

@compute @workgroup_size(1)
fn entry() {}
"#;

    fn scan_src(side: Option<&str>) -> (NodeLibrary, ScanReport) {
        let mut lib = NodeLibrary::empty();
        let r = lib.scan_module("game::nodes", SRC, side).expect("scans");
        (lib, r)
    }

    #[test]
    fn pairs_a_run_of_doc_lines_with_the_function_below() {
        let (lib, _) = scan_src(None);
        let fbm = lib.get("game::nodes::fbm3").expect("fbm3 is a node");
        assert_eq!(fbm.meta.title, "FBM 3D");
        assert_eq!(fbm.meta.category, "Noise");
        assert_eq!(fbm.meta.keywords, ["clouds", "fractal"]);
        assert_eq!(fbm.meta.icon.as_deref(), Some("wave"));
        assert_eq!(
            fbm.meta.description,
            "Fractal Brownian motion: layered noise. More text on the second line."
        );
        let names: Vec<&str> = fbm.inputs.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["p", "octaves", "lacunarity", "gain"]);
        assert_eq!(fbm.inputs[0].default, Some(Lit::Vec(vec![0.0, 1.0, 2.0])));
        assert_eq!(fbm.inputs[1].default, Some(Lit::I32(4)));
        assert_eq!(fbm.inputs[1].range, Some((1.0, 8.0)));
        assert_eq!(fbm.inputs[2].default, Some(Lit::F32(2.0)));
        assert_eq!(fbm.inputs[3].default, None);
        assert_eq!(fbm.outputs.len(), 1);
        // A plain `//` is not a doc, and `plain` is not a node.
        assert!(lib.get("game::nodes::plain").is_none());
    }

    #[test]
    fn ports_come_from_the_signature() {
        let (lib, r) = scan_src(None);
        // A vec2 return is split by `@out`.
        let w = lib.get("game::nodes::worley").unwrap();
        assert_eq!(w.meta.title, "Worley");
        let outs: Vec<(&str, Option<&str>)> = w
            .outputs
            .iter()
            .map(|o| (o.name.as_str(), o.member.as_deref()))
            .collect();
        assert_eq!(outs, [("f1", Some("x")), ("f2", Some("y"))]);
        // A texture and its sampler are one port named after the texture.
        let s = lib.get("game::nodes::sample").unwrap();
        assert_eq!(s.inputs.len(), 2);
        assert_eq!(s.inputs[0].name, "t");
        assert_eq!(s.inputs[0].ty, Ty::Texture(Dim::D2));
        assert_eq!(s.stage, StageReq::Fragment);
        assert_eq!(
            s.requires,
            [
                Requirement::Reads("depth".into()),
                Requirement::Feature("clearcoat".into())
            ]
        );
        // A struct return is one output per member.
        let p = lib.get("game::nodes::pair").unwrap();
        let outs: Vec<(&str, Ty)> = p.outputs.iter().map(|o| (o.name.as_str(), o.ty)).collect();
        assert_eq!(outs, [("a", Ty::F32), ("b", Ty::VEC3)]);
        // A struct (or pointer) input is skipped with a note.
        assert!(lib.get("game::nodes::takes_struct").is_none());
        assert!(lib.get("game::nodes::takes_ptr").is_none());
        let skipped: Vec<&str> = r.skipped().iter().map(|(n, _)| *n).collect();
        assert_eq!(skipped, ["takes_struct", "takes_ptr"]);
        assert!(r.notes.iter().any(
            |n| n.function.as_deref() == Some("takes_struct") && n.message.contains("skipped")
        ));
    }

    #[test]
    fn attributes_between_the_docs_and_the_fn_are_fine() {
        let (lib, _) = scan_src(None);
        let a = lib.get("game::nodes::attributed").expect("a node");
        assert_eq!(a.meta.deprecated.as_deref(), Some("use fbm3"));
    }

    #[test]
    fn every_function_has_a_status() {
        let (_, r) = scan_src(None);
        assert_eq!(r.uncovered(), ["plain", "helper"]);
        let entry = r.functions.iter().find(|f| f.name == "entry").unwrap();
        assert_eq!(entry.status, FnStatus::EntryPoint);
        assert!(r.nodes().contains(&"fbm3"));
        // A body that needs a fragment, with no `@stage(fragment)`, is told.
        assert!(
            r.notes
                .iter()
                .any(|n| n.function.as_deref() == Some("forgot_stage")
                    && n.message.contains("@stage(fragment)"))
        );
        assert!(!r.notes.iter().any(
            |n| n.function.as_deref() == Some("sample") && n.message.contains("fragment-only")
        ));
    }

    #[test]
    fn a_sidecar_overrides_the_annotation_hides_and_renames() {
        let side = r#"Nodes(
            module: "game::nodes",
            nodes: [
                (fn: "fbm3", category: "Terrain", name: "Erosion",
                    params: (octaves: (range: (2.0, 6.0), default: 3, hidden: true))),
                (fn: "plain", category: "Misc"),
                (fn: "worley", renamed_from: "cells"),
            ],
            hide: ["helper"],
        )"#;
        let (lib, r) = scan_src(Some(side));
        let fbm = lib.get("game::nodes::fbm3").unwrap();
        // The sidecar wins field by field; what it does not say, the annotation still does.
        assert_eq!(fbm.meta.category, "Terrain");
        assert_eq!(fbm.meta.title, "Erosion");
        assert_eq!(fbm.meta.keywords, ["clouds", "fractal"]);
        assert_eq!(fbm.inputs[1].range, Some((2.0, 6.0)));
        assert_eq!(fbm.inputs[1].default, Some(Lit::I32(3)));
        assert!(fbm.inputs[1].hidden);
        // A sidecar entry makes a node of a function that has no annotation.
        let plain = lib.get("game::nodes::plain").unwrap();
        assert_eq!(plain.meta.category, "Misc");
        // `hide` and `renamed_from`.
        assert!(lib.is_hidden("game::nodes::helper"));
        assert_eq!(
            lib.renamed("game::nodes::cells"),
            Some("game::nodes::worley")
        );
        assert!(r.uncovered().is_empty(), "{:?}", r.uncovered());
    }

    #[test]
    fn a_bad_annotation_is_a_note_and_a_bad_module_keeps_the_library() {
        let mut lib = NodeLibrary::empty();
        lib.scan_module(
            "game::a",
            "/// @node\n/// @param(nope, default = 1.0)\n/// @bogus(x)\nfn f(x: f32) -> f32 { return x; }\n",
            None,
        )
        .unwrap();
        let r = lib.report("game::a").unwrap();
        assert!(
            r.notes
                .iter()
                .any(|n| n.message.contains("no parameter `nope`"))
        );
        assert!(
            r.notes
                .iter()
                .any(|n| n.message.contains("unknown annotation `@bogus`"))
        );
        // A syntax error leaves the old entries.
        let err = lib
            .scan_module("game::a", "fn f(x: f32 -> f32 {", None)
            .unwrap_err();
        assert_eq!(err.source, "wesl");
        assert!(lib.get("game::a::f").is_some());
    }

    #[test]
    fn a_second_scan_reports_what_a_graph_must_recompile_for() {
        let mut lib = NodeLibrary::empty();
        let v1 = "/// @node\nfn f(x: f32) -> f32 { return x; }\n/// @node\nfn g(x: f32) -> f32 { return x; }\n";
        let r = lib.scan_module("game::m", v1, None).unwrap();
        assert_eq!(r.changed, ["game::m::f", "game::m::g"]);
        // A new port on `f`, `g` untouched, a body change on neither.
        let v2 = "/// @node\nfn f(x: f32, y: f32) -> f32 { return x + y; }\n/// @node\nfn g(x: f32) -> f32 { return x * 2.0; }\n";
        let r = lib.scan_module("game::m", v2, None).unwrap();
        assert_eq!(r.changed, ["game::m::f"]);
        // A removed function.
        let r = lib
            .scan_module(
                "game::m",
                "/// @node\nfn g(x: f32) -> f32 { return x; }\n",
                None,
            )
            .unwrap();
        assert_eq!(r.changed, ["game::m::f"]);
        assert!(lib.get("game::m::f").is_none());
    }

    #[test]
    fn types_cover_what_the_libraries_use() {
        let src = "/// @node\nfn f(a: vec3f, b: vec2<i32>, c: vec4<u32>, d: mat3x3<f32>, e: bool, g: mat4x4f) -> vec4<bool> { return vec4<bool>(); }\n";
        let mut lib = NodeLibrary::empty();
        lib.scan_module("game::t", src, None).unwrap();
        let s = lib.get("game::t::f").unwrap();
        let tys: Vec<Ty> = s.inputs.iter().map(|i| i.ty).collect();
        assert_eq!(
            tys,
            [
                Ty::VEC3,
                Ty::Vec(2, Scalar::I32),
                Ty::Vec(4, Scalar::U32),
                Ty::Mat(3),
                Ty::BOOL,
                Ty::Mat(4)
            ]
        );
        assert_eq!(s.outputs[0].ty, Ty::Vec(4, Scalar::Bool));
    }
}
