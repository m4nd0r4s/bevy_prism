//! The `.pgraph` reader: text to [`Graph`], with a line for every node, port and property and an
//! error with a "did you mean" for every unknown name.
//!
//! Option fields may be written without `Some(..)` (`contract: "surface@1"`), a `//` comment is
//! welcome (the first editor save rewrites the file in canonical form and drops it), and integers
//! are always explicit (`I32(4)`).

use crate::diag::{FormatError, did_you_mean, suggestion};
use crate::lit::{Lit, srgb_to_linear};
use crate::migrate;
use crate::model::*;
use crate::syntax::{self, Field, K, Lines, Span, V};
use crate::ty::{Dim, Ty};

/// Reads a `.pgraph`. A file of the previous format version is migrated in memory (the graph has
/// the current [`CURRENT_VERSION`]); a newer one is an error that says to update Prism.
pub fn parse(text: &str) -> Result<Graph, FormatError> {
    parse_with(text, &migrate::MIGRATIONS)
}

/// [`parse`] with explicit migrations (the machinery is tested with a synthetic one).
pub fn parse_with(text: &str, migrations: &[migrate::Migration]) -> Result<Graph, FormatError> {
    let mut tree = syntax::parse(text)?;
    let d = Dec {
        src: text,
        lines: Lines::new(text),
    };
    migrate::migrate_tree(&d, &mut tree, migrations)?;
    d.graph(&tree)
}

pub(crate) struct Dec<'a> {
    pub(crate) src: &'a str,
    pub(crate) lines: Lines,
}

type R<T> = Result<T, FormatError>;

/// An enum-like value: `Name`, `Name(a, b)` or `Name(key: v)`.
enum Var<'a> {
    Unit(&'a str, &'a Span),
    Pos(&'a str, &'a Span, &'a [V]),
    Named(&'a str, &'a Span, &'a [Field]),
}

impl Var<'_> {
    fn name(&self) -> &str {
        match self {
            Var::Unit(n, _) | Var::Pos(n, _, _) | Var::Named(n, _, _) => n,
        }
    }
    fn span(&self) -> &Span {
        match self {
            Var::Unit(_, s) | Var::Pos(_, s, _) | Var::Named(_, s, _) => s,
        }
    }
}

fn get<'a>(fields: &'a [Field], key: &str) -> Option<&'a V> {
    fields.iter().find(|f| f.key == key).map(|f| &f.value)
}

impl<'a> Dec<'a> {
    pub(crate) fn err(&self, span: &Span, message: impl Into<String>) -> FormatError {
        self.lines.error(self.src, span, message)
    }

    fn err_help(
        &self,
        span: &Span,
        message: impl Into<String>,
        help: impl Into<String>,
    ) -> FormatError {
        let mut e = self.err(span, message);
        e.help = Some(help.into());
        e
    }

    pub(crate) fn src_of(&self, span: &Span) -> Src {
        let (line, col) = self.lines.line_col(self.src, span.start);
        let len = self
            .src
            .get(span.clone())
            .map_or(1, |t| t.lines().next().map_or(1, |l| l.chars().count()));
        Src {
            line,
            col,
            len: len.max(1) as u32,
        }
    }

    fn describe(v: &V) -> String {
        match &v.kind {
            K::Num { int: true, .. } => "an integer".into(),
            K::Num { .. } => "a number".into(),
            K::Bool(_) => "a bool".into(),
            K::Str(_) => "a string".into(),
            K::Ident(i) => format!("`{i}`"),
            K::Tuple(t) => format!("a tuple of {}", t.len()),
            K::List(_) => "a list".into(),
            K::Struct(_) => "a struct".into(),
            K::Call { name, .. } | K::CallStruct { name, .. } => format!("`{name}(..)`"),
        }
    }

    fn string(&self, v: &V, what: &str) -> R<String> {
        match &v.kind {
            K::Str(s) => Ok(s.clone()),
            _ => Err(self.err(
                &v.span,
                format!("{what}: expected a string, got {}", Self::describe(v)),
            )),
        }
    }

    fn boolean(&self, v: &V, what: &str) -> R<bool> {
        match &v.kind {
            K::Bool(b) => Ok(*b),
            _ => Err(self.err(
                &v.span,
                format!("{what}: expected true or false, got {}", Self::describe(v)),
            )),
        }
    }

    fn num(&self, v: &V, what: &str) -> R<f32> {
        match &v.kind {
            K::Num { value, .. } => Ok(*value as f32),
            _ => Err(self.err(
                &v.span,
                format!("{what}: expected a number, got {}", Self::describe(v)),
            )),
        }
    }

    fn pair(&self, v: &V, what: &str) -> R<(f32, f32)> {
        match &v.kind {
            K::Tuple(t) if t.len() == 2 => Ok((self.num(&t[0], what)?, self.num(&t[1], what)?)),
            _ => Err(self.err(&v.span, format!("{what}: expected `(x, y)`"))),
        }
    }

    /// `None`, `Some(x)` or `x` (implicit `Some`).
    fn option<'v>(&self, v: &'v V) -> Option<&'v V> {
        match &v.kind {
            K::Ident(i) if i == "None" => None,
            K::Call { name, args, .. } if name == "Some" && args.len() == 1 => Some(&args[0]),
            _ => Some(v),
        }
    }

    fn list<'v>(&self, v: &'v V, what: &str) -> R<&'v [V]> {
        match &v.kind {
            K::List(l) => Ok(l),
            K::Tuple(t) if t.is_empty() => Ok(&[]),
            _ => Err(self.err(
                &v.span,
                format!("{what}: expected a list `[..]`, got {}", Self::describe(v)),
            )),
        }
    }

    /// The fields of a struct, `Name(..)` or `(..)`, checked against `known`.
    fn fields<'v>(&self, v: &'v V, what: &str, known: &[&str]) -> R<&'v [Field]> {
        let fields: &[Field] = match &v.kind {
            K::Struct(f) | K::CallStruct { fields: f, .. } => f,
            K::Tuple(t) if t.is_empty() => &[],
            K::Call { args, .. } if args.is_empty() => &[],
            _ => {
                return Err(self.err(
                    &v.span,
                    format!(
                        "{what}: expected `( key: value, .. )`, got {}",
                        Self::describe(v)
                    ),
                ));
            }
        };
        for f in fields {
            if !known.contains(&f.key.as_str()) {
                return Err(self.err_help(
                    &f.key_span,
                    format!("unknown field `{}` in {what}", f.key),
                    suggestion(&f.key, known.iter().copied(), "fields"),
                ));
            }
        }
        Ok(fields)
    }

    fn req<'v>(&self, fields: &'v [Field], key: &str, owner: &V, what: &str) -> R<&'v V> {
        get(fields, key)
            .ok_or_else(|| self.err(&owner.span, format!("{what}: missing field `{key}`")))
    }

    fn variant<'v>(&self, v: &'v V, what: &str) -> R<Var<'v>> {
        match &v.kind {
            K::Ident(n) => Ok(Var::Unit(n, &v.span)),
            K::Call {
                name,
                name_span,
                args,
            } => Ok(Var::Pos(name, name_span, args)),
            K::CallStruct {
                name,
                name_span,
                fields,
            } => Ok(Var::Named(name, name_span, fields)),
            _ => Err(self.err(
                &v.span,
                format!("{what}: expected a name, got {}", Self::describe(v)),
            )),
        }
    }

    fn unknown(&self, var: &Var, what: &str, names: &[&str]) -> FormatError {
        self.err_help(
            var.span(),
            format!("unknown {what} `{}`", var.name()),
            suggestion(var.name(), names.iter().copied(), "expected"),
        )
    }

    /// A unit variant out of `table`.
    fn unit<T: Clone>(&self, v: &V, what: &str, table: &[(&str, T)]) -> R<T> {
        let var = self.variant(v, what)?;
        let names: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
        match &var {
            Var::Unit(n, _) => table
                .iter()
                .find(|(t, _)| t == n)
                .map(|(_, x)| x.clone())
                .ok_or_else(|| self.unknown(&var, what, &names)),
            _ => {
                if names.contains(&var.name()) {
                    Err(self.err(&v.span, format!("`{}` takes no argument", var.name())))
                } else {
                    Err(self.unknown(&var, what, &names))
                }
            }
        }
    }

    // ----- Types and literals -----

    pub(crate) fn ty(&self, v: &V) -> R<Ty> {
        let names = Ty::all_names();
        let var = self.variant(v, "type")?;
        match &var {
            Var::Unit(n, _) => Ty::parse(n).ok_or_else(|| {
                self.unknown(
                    &var,
                    "type",
                    &names.iter().map(String::as_str).collect::<Vec<_>>(),
                )
            }),
            _ => Err(self.err(&v.span, "expected a type name (`F32`, `Vec3`, ..)")),
        }
    }

    fn floats(&self, items: &[V], n: &[usize], what: &str, span: &Span) -> R<Vec<f32>> {
        if !n.contains(&items.len()) {
            return Err(self.err(
                span,
                format!(
                    "{what}: expected {} numbers, got {}",
                    n.iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(" or "),
                    items.len()
                ),
            ));
        }
        items.iter().map(|i| self.num(i, what)).collect()
    }

    fn int(&self, v: &V, what: &str) -> R<i64> {
        match &v.kind {
            K::Num { value, int: true } => Ok(*value as i64),
            _ => Err(self.err(
                &v.span,
                format!("{what}: expected an integer, got {}", Self::describe(v)),
            )),
        }
    }

    pub(crate) fn lit(&self, v: &V) -> R<Lit> {
        const NAMES: &[&str] = &[
            "I32", "U32", "Mat4", "Rgba", "Srgba", "Srgb", "Hex", "Vec2", "Vec3", "Vec4", "IVec2",
            "IVec3", "IVec4", "UVec2", "UVec3", "UVec4", "BVec2", "BVec3", "BVec4",
        ];
        match &v.kind {
            K::Num { int: false, value } => Ok(Lit::F32(*value as f32)),
            K::Num { int: true, value } => Err(self.err_help(
                &v.span,
                format!("bare integer `{value}` is ambiguous"),
                format!("write `{value}.0` (f32), `I32({value})` or `U32({value})`"),
            )),
            K::Bool(b) => Ok(Lit::Bool(*b)),
            K::Tuple(items) => Ok(Lit::Vec(self.floats(
                items,
                &[2, 3, 4],
                "vector",
                &v.span,
            )?)),
            K::Call { name, args, .. } => {
                let w = |n: &str| -> usize { n[n.len() - 1..].parse().unwrap_or(0) };
                match name.as_str() {
                    "I32" | "U32" => {
                        let [a] = args.as_slice() else {
                            return Err(
                                self.err(&v.span, format!("`{name}(..)` takes one integer"))
                            );
                        };
                        let i = self.int(a, name)?;
                        if name == "I32" {
                            i32::try_from(i).map(Lit::I32).map_err(|_| {
                                self.err(&a.span, format!("{i} is out of range for i32"))
                            })
                        } else {
                            u32::try_from(i).map(Lit::U32).map_err(|_| {
                                self.err(&a.span, format!("{i} is out of range for u32"))
                            })
                        }
                    }
                    "Mat4" => {
                        if args.len() != 4 {
                            return Err(self.err(
                                &v.span,
                                "`Mat4` takes four columns, `Mat4((x, y, z, w), (..), (..), (..))`",
                            ));
                        }
                        let mut m = [0.0f32; 16];
                        for (i, a) in args.iter().enumerate() {
                            let K::Tuple(items) = &a.kind else {
                                return Err(self.err(&a.span, "a column is `(x, y, z, w)`"));
                            };
                            let f = self.floats(items, &[4], "Mat4 column", &a.span)?;
                            m[i * 4..i * 4 + 4].copy_from_slice(&f);
                        }
                        Ok(Lit::Mat4(m))
                    }
                    "Rgba" => {
                        let f = self.floats(args, &[4], "Rgba", &v.span)?;
                        Ok(Lit::Rgba([f[0], f[1], f[2], f[3]]))
                    }
                    "Srgba" => {
                        let f = self.floats(args, &[4], "Srgba", &v.span)?;
                        Ok(Lit::Rgba([
                            srgb_to_linear(f[0]),
                            srgb_to_linear(f[1]),
                            srgb_to_linear(f[2]),
                            f[3],
                        ]))
                    }
                    "Srgb" => {
                        let f = self.floats(args, &[3], "Srgb", &v.span)?;
                        Ok(Lit::Rgba([
                            srgb_to_linear(f[0]),
                            srgb_to_linear(f[1]),
                            srgb_to_linear(f[2]),
                            1.0,
                        ]))
                    }
                    "Hex" => match args.as_slice() {
                        [
                            V {
                                kind: K::Str(s), ..
                            },
                        ] => parse_hex(s).map(Lit::Rgba).ok_or_else(|| {
                            self.err(
                                &v.span,
                                format!("Hex(\"{s}\"): expected \"#rrggbb\" or \"#rrggbbaa\""),
                            )
                        }),
                        _ => Err(self.err(&v.span, "Hex: expected Hex(\"#rrggbb\")")),
                    },
                    "Vec2" | "Vec3" | "Vec4" => {
                        Ok(Lit::Vec(self.floats(args, &[w(name)], name, &v.span)?))
                    }
                    "IVec2" | "IVec3" | "IVec4" => {
                        if args.len() != w(name) {
                            return Err(
                                self.err(&v.span, format!("{name}: expected {} integers", w(name)))
                            );
                        }
                        let mut out = Vec::new();
                        for a in args {
                            let i = self.int(a, name)?;
                            out.push(i32::try_from(i).map_err(|_| {
                                self.err(&a.span, format!("{i} is out of range for i32"))
                            })?);
                        }
                        Ok(Lit::IVec(out))
                    }
                    "UVec2" | "UVec3" | "UVec4" => {
                        if args.len() != w(name) {
                            return Err(
                                self.err(&v.span, format!("{name}: expected {} integers", w(name)))
                            );
                        }
                        let mut out = Vec::new();
                        for a in args {
                            let i = self.int(a, name)?;
                            out.push(u32::try_from(i).map_err(|_| {
                                self.err(&a.span, format!("{i} is out of range for u32"))
                            })?);
                        }
                        Ok(Lit::UVec(out))
                    }
                    "BVec2" | "BVec3" | "BVec4" => {
                        if args.len() != w(name) {
                            return Err(
                                self.err(&v.span, format!("{name}: expected {} bools", w(name)))
                            );
                        }
                        let mut out = Vec::new();
                        for a in args {
                            out.push(self.boolean(a, name)?);
                        }
                        Ok(Lit::BVec(out))
                    }
                    _ => Err(self.err_help(
                        &v.span,
                        format!("unknown literal `{name}(..)`"),
                        suggestion(name, NAMES.iter().copied(), "literals"),
                    )),
                }
            }
            _ => Err(self.err(
                &v.span,
                format!("expected a constant, got {}", Self::describe(v)),
            )),
        }
    }

    // ----- Nodes -----

    fn one_str(&self, var: &Var, args: &[V]) -> R<String> {
        match args {
            [a] => self.string(a, var.name()),
            _ => Err(self.err(
                var.span(),
                format!(
                    "`{}` takes one argument: `{}(\"..\")`",
                    var.name(),
                    var.name()
                ),
            )),
        }
    }

    fn op(&self, v: &V) -> R<Op> {
        let var = self.variant(v, "op")?;
        let all = Op::all_names();
        let name = var.name().to_string();
        let is_unit = Op::UNIT_OPS.iter().any(|(n, _)| *n == name);
        match &var {
            Var::Unit(..) => {
                if let Some((_, op)) = Op::UNIT_OPS.iter().find(|(n, _)| *n == name) {
                    return Ok(op.clone());
                }
                if Op::ARG_OPS.contains(&name.as_str()) {
                    return Err(self.err(
                        &v.span,
                        format!("`{name}` takes an argument, for example `{name}(\"..\")`"),
                    ));
                }
                // The stop-gaps of G1, superseded by `Transform` (G2): read as what they were.
                match name.as_str() {
                    "ToWorldPosition" => {
                        return Ok(Op::Transform(Space::Object, Space::World, XKind::Position));
                    }
                    "ToWorldNormal" => {
                        return Ok(Op::Transform(Space::Object, Space::World, XKind::Normal));
                    }
                    "ToWorldTangent" => {
                        return Err(self.err_help(
                            &v.span,
                            "`ToWorldTangent` was removed: `Transform` covers positions, directions and normals",
                            "use `Transform(Object, World, Direction)`, `Normalize` and `Combine` with the tangent's `w`",
                        ));
                    }
                    _ => {}
                }
                Err(self.unknown(&var, "op", &all))
            }
            Var::Pos(_, _, args) => {
                if is_unit {
                    return Err(self.err(&v.span, format!("`{name}` takes no argument")));
                }
                match name.as_str() {
                    "Input" => Ok(Op::Input(self.one_str(&var, args)?)),
                    "Property" => Ok(Op::Property(self.one_str(&var, args)?)),
                    "Swizzle" => Ok(Op::Swizzle(self.one_str(&var, args)?)),
                    "StaticSwitch" => Ok(Op::StaticSwitch(self.one_str(&var, args)?)),
                    "StaticSwitchEnum" => Ok(Op::StaticSwitchEnum(self.one_str(&var, args)?)),
                    "Call" => Ok(Op::Call(self.one_str(&var, args)?)),
                    "SurfaceValue" => Ok(Op::SurfaceValue(self.one_str(&var, args)?)),
                    "LightInput" => Ok(Op::LightInput(self.one_str(&var, args)?)),
                    "AmbientInput" => Ok(Op::AmbientInput(self.one_str(&var, args)?)),
                    "Subgraph" => Ok(Op::Subgraph(self.one_str(&var, args)?)),
                    "SubInput" => Ok(Op::SubInput(self.one_str(&var, args)?)),
                    "SubOutput" => Ok(Op::SubOutput(self.one_str(&var, args)?)),
                    "Attribute" => Ok(Op::Attribute(self.one_str(&var, args)?)),
                    "Curve" => Ok(Op::Curve(self.one_str(&var, args)?)),
                    "Gradient" => Ok(Op::Gradient(self.one_str(&var, args)?)),
                    "PlayerParam" => Ok(Op::PlayerParam(self.one_str(&var, args)?)),
                    "Const" => match args {
                        [a] => Ok(Op::Const(self.lit(a)?)),
                        _ => Err(self.err(&v.span, "`Const` takes one constant, for example `Const(0.5)`")),
                    },
                    "Cast" => match args {
                        [a] => Ok(Op::Cast(self.ty(a)?)),
                        _ => Err(self.err(&v.span, "`Cast` takes one type, for example `Cast(F32)`")),
                    },
                    "Bitcast" => match args {
                        [a] => Ok(Op::Bitcast(self.ty(a)?)),
                        _ => Err(self.err(&v.span, "`Bitcast` takes one type, for example `Bitcast(U32)`")),
                    },
                    "Transform" => match args {
                        [f, t, k] => {
                            let spaces: Vec<(&str, Space)> =
                                Space::ALL.iter().map(|x| (x.name(), *x)).collect();
                            let kinds: Vec<(&str, XKind)> =
                                XKind::ALL.iter().map(|x| (x.name(), *x)).collect();
                            Ok(Op::Transform(
                                self.unit(f, "space", &spaces)?,
                                self.unit(t, "space", &spaces)?,
                                self.unit(k, "transform kind", &kinds)?,
                            ))
                        }
                        _ => Err(self.err(
                            &v.span,
                            "`Transform` takes two spaces and a kind: `Transform(Object, World, Position)`",
                        )),
                    },
                    "Compare" => match args {
                        [a] => {
                            let table: Vec<(&str, Cmp)> =
                                Cmp::ALL.iter().map(|c| (c.name(), *c)).collect();
                            Ok(Op::Compare(self.unit(a, "comparison", &table)?))
                        }
                        _ => Err(self.err(&v.span, "`Compare` takes one comparison, for example `Compare(Lt)`")),
                    },
                    "Expression" => match args {
                        [c, t] => Ok(Op::Expression(self.string(c, "Expression")?, self.ty(t)?)),
                        _ => Err(self.err(&v.span, "`Expression` takes the code and its type: `Expression(\"a * 2.0\", F32)`")),
                    },
                    _ => Err(self.unknown(&var, "op", &all)),
                }
            }
            Var::Named(..) => Err(self.unknown(&var, "op", &all)),
        }
    }

    fn wire(&self, v: &V) -> R<Wire> {
        let var = self.variant(v, "wire")?;
        match (&var, var.name()) {
            (Var::Pos(_, _, args), "From") => match args {
                [n] => Ok(Wire::From(self.string(n, "From")?, None)),
                [n, p] => Ok(Wire::From(
                    self.string(n, "From")?,
                    Some(self.string(p, "From")?),
                )),
                _ => Err(self.err(
                    &v.span,
                    "`From` takes a node id and an optional port: `From(\"node\")`, `From(\"node\", \"port\")`",
                )),
            },
            (Var::Pos(_, _, args), "Const") => match args {
                [a] => Ok(Wire::Const(self.lit(a)?)),
                _ => Err(self.err(&v.span, "`Const` takes one constant")),
            },
            _ => Err(self.err_help(
                var.span(),
                format!("expected From(..) or Const(..), got `{}`", var.name()),
                "a wire is `From(\"node\")`, `From(\"node\", \"port\")` or `Const(value)`",
            )),
        }
    }

    fn ports(&self, v: &V) -> R<Ports> {
        let fields: &[Field] = match &v.kind {
            K::Struct(f) => f,
            K::Tuple(t) if t.is_empty() => &[],
            _ => {
                return Err(self.err(
                    &v.span,
                    "`in`: expected `( port: wire, .. )`, for example `in: (a: From(\"x\"), b: Const(2.0))`",
                ));
            }
        };
        let mut out = Vec::new();
        for f in fields {
            let span = f.key_span.start..f.value.span.end;
            out.push(Port {
                name: f.key.clone(),
                wire: self.wire(&f.value)?,
                src: self.src_of(&span),
            });
        }
        Ok(Ports(out))
    }

    /// One of `choices` written as an identifier or a string (`Large`).
    fn choice(&self, v: &V, what: &str, choices: &[&str]) -> R<String> {
        let name = match &v.kind {
            K::Ident(i) => i.clone(),
            K::Str(s) => s.clone(),
            _ => {
                return Err(self.err(
                    &v.span,
                    format!("{what}: expected {}", choices.join(" or ")),
                ));
            }
        };
        if choices.contains(&name.as_str()) {
            Ok(name)
        } else {
            let mut m = format!("{what}: `{name}` is not one of {}", choices.join(", "));
            if let Some(d) = did_you_mean(&name, choices.iter().copied()) {
                m.push_str(&format!(" (did you mean `{d}`?)"));
            }
            Err(self.err(&v.span, m))
        }
    }

    fn node_view(&self, v: &V) -> R<NodeView> {
        let f = self.fields(v, "a look", &["eye", "size", "shape"])?;
        Ok(NodeView {
            eye: match get(f, "eye") {
                Some(e) => Some(self.boolean(e, "eye")?),
                None => None,
            },
            size: match get(f, "size") {
                Some(x) => Some(self.choice(x, "size", &THUMB_SIZES)?),
                None => None,
            },
            shape: match get(f, "shape") {
                Some(x) => Some(self.choice(x, "shape", &THUMB_SHAPES)?),
                None => None,
            },
        })
    }

    fn node(&self, v: &V) -> R<Node> {
        let f = self.fields(
            v,
            "a node",
            &["id", "op", "label", "in", "look", "mute", "at"],
        )?;
        let id_f = f.iter().find(|x| x.key == "id");
        let id_v = self.req(f, "id", v, "a node")?;
        let id = self.string(id_v, "id")?;
        let src = match id_f {
            Some(x) => self.src_of(&(x.key_span.start..x.value.span.end)),
            None => self.src_of(&v.span),
        };
        let op = self.op(self.req(f, "op", v, "a node")?)?;
        let label = match get(f, "label").and_then(|l| self.option(l)) {
            Some(l) => Some(self.string(l, "label")?),
            None => None,
        };
        let inputs = match get(f, "in") {
            Some(i) => self.ports(i)?,
            None => Ports::default(),
        };
        let at = match get(f, "at") {
            Some(a) => self.pair(a, "at")?,
            None => (0.0, 0.0),
        };
        let look = match get(f, "look").and_then(|l| self.option(l)) {
            Some(l) => Some(self.node_view(l)?),
            None => None,
        };
        let mute = match get(f, "mute") {
            Some(m) => self.boolean(m, "mute")?,
            None => false,
        };
        Ok(Node {
            id,
            op,
            label,
            inputs,
            at,
            look,
            mute,
            src,
        })
    }

    // ----- Properties -----

    fn name_src(&self, f: &[Field]) -> Src {
        f.iter()
            .find(|x| x.key == "name")
            .map(|x| self.src_of(&(x.key_span.start..x.value.span.end)))
            .unwrap_or_default()
    }

    /// A value of type `ty`: a color accepts `Rgba(..)` or a 4-tuple.
    fn typed_lit(&self, v: &V, ty: Ty, what: &str) -> R<Lit> {
        let lit = self.lit(v)?;
        let ok = match (&lit, ty) {
            (Lit::Rgba(_), Ty::Color) => true,
            (Lit::Vec(x), Ty::Color) if x.len() == 4 => {
                return Ok(Lit::Rgba([x[0], x[1], x[2], x[3]]));
            }
            (l, t) => l.ty() == t.value(),
        };
        if !ok {
            return Err(self.err(
                &v.span,
                format!("{what}: expected {}, got {}", ty.name(), lit.ty().name()),
            ));
        }
        Ok(lit)
    }

    /// `Variant(name: "quality", values: ["Low", "Medium", "High"], default: Medium)`: an enum
    /// (`ty` is `U32` and may be left out; the default is a variant name or its index).
    fn enum_variant(
        &self,
        f: &[Field],
        v: &V,
        check: &dyn Fn(&str, &[&str]) -> R<()>,
    ) -> R<Property> {
        check("`Variant`", &["name", "ty", "default", "values"])?;
        let n = self.string(self.req(f, "name", v, "`Variant`")?, "name")?;
        if let Some(t) = get(f, "ty")
            && self.ty(t)? != Ty::U32
        {
            return Err(self.err(
                &t.span,
                "an enum `Variant` has `ty: U32` (the variant's index)",
            ));
        }
        let lv = get(f, "values").expect("checked by the caller");
        let mut values: Vec<String> = Vec::new();
        for item in self.list(lv, "values")? {
            let x = self.string(item, "a variant name")?;
            let ok = !x.is_empty()
                && !x.starts_with(|c: char| c.is_ascii_digit())
                && x.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !ok {
                return Err(self.err(
                    &item.span,
                    format!("`{x}` is not a variant name (an identifier)"),
                ));
            }
            if values.contains(&x) {
                return Err(self.err(&item.span, format!("the variant `{x}` is declared twice")));
            }
            values.push(x);
        }
        if values.is_empty() {
            return Err(self.err(&lv.span, "an enum `Variant` needs at least one value"));
        }
        let default = match get(f, "default") {
            None => Lit::U32(0),
            Some(d) => match self.variant(d, "default") {
                Ok(Var::Unit(name, _)) => match values.iter().position(|x| x == name) {
                    Some(i) => Lit::U32(i as u32),
                    None => {
                        return Err(self.err_help(
                            &d.span,
                            format!("`{name}` is not one of the values"),
                            suggestion(name, values.iter().map(String::as_str), "values"),
                        ));
                    }
                },
                _ => {
                    let lit = self.typed_lit(d, Ty::U32, "default")?;
                    match lit {
                        Lit::U32(i) if (i as usize) < values.len() => lit,
                        _ => {
                            return Err(self.err(
                                &d.span,
                                format!(
                                    "the default is a variant name or an index below {}",
                                    values.len()
                                ),
                            ));
                        }
                    }
                }
            },
        };
        Ok(Property::Variant {
            name: n,
            ty: Ty::U32,
            values,
            default,
            src: self.name_src(f),
        })
    }

    fn property(&self, v: &V) -> R<Property> {
        const KINDS: &[&str] = &[
            "Param", "Texture", "Variant", "Instance", "Global", "Curve", "Gradient",
        ];
        let var = self.variant(v, "property")?;
        let Var::Named(kind, _, f) = &var else {
            return Err(self.err_help(
                &v.span,
                format!(
                    "expected `Param(..)`, `Texture(..)`, ..; got `{}`",
                    var.name()
                ),
                "for example `Param(name: \"scale\", ty: F32, default: 0.5)`",
            ));
        };
        let check = |what: &str, known: &[&str]| -> R<()> {
            for x in f.iter() {
                if !known.contains(&x.key.as_str()) {
                    return Err(self.err_help(
                        &x.key_span,
                        format!("unknown field `{}` in {what}", x.key),
                        suggestion(&x.key, known.iter().copied(), "fields"),
                    ));
                }
            }
            Ok(())
        };
        let name = |x: &V| self.string(x, "name");
        match *kind {
            "Param" => {
                check("`Param`", &["name", "ty", "default", "ui"])?;
                let n = name(self.req(f, "name", v, "`Param`")?)?;
                let ty_v = self.req(f, "ty", v, "`Param`")?;
                let ty = self.ty(ty_v)?;
                if ty.is_texture() {
                    return Err(self.err(
                        &ty_v.span,
                        "a `Param` cannot be a texture: use `Texture(..)`",
                    ));
                }
                let dv = self.req(f, "default", v, "`Param`")?;
                let default = self.typed_lit(dv, ty, "default")?;
                let ui = match get(f, "ui").and_then(|u| self.option(u)) {
                    None => None,
                    Some(u) => {
                        let uv = self.variant(u, "ui")?;
                        match (&uv, uv.name()) {
                            (Var::Pos(_, _, a), "Range") if a.len() == 2 => Some(Ui::Range(
                                self.num(&a[0], "Range")?,
                                self.num(&a[1], "Range")?,
                            )),
                            _ => {
                                return Err(self.err_help(
                                    &u.span,
                                    format!("unknown `ui`: `{}`", uv.name()),
                                    "expected `Range(min, max)`",
                                ));
                            }
                        }
                    }
                };
                Ok(Property::Param {
                    name: n,
                    ty,
                    default,
                    ui,
                    src: self.name_src(f),
                })
            }
            "Texture" => {
                check("`Texture`", &["name", "dim", "optional"])?;
                let n = name(self.req(f, "name", v, "`Texture`")?)?;
                let dv = self.req(f, "dim", v, "`Texture`")?;
                let dvar = self.variant(dv, "dim")?;
                let dim = Dim::parse(dvar.name()).filter(|_| matches!(dvar, Var::Unit(..)));
                let dim = dim.ok_or_else(|| {
                    self.unknown(&dvar, "texture dimension", &Dim::ALL.map(Dim::name))
                })?;
                let optional = match get(f, "optional") {
                    Some(o) => self.boolean(o, "optional")?,
                    None => false,
                };
                Ok(Property::Texture {
                    name: n,
                    dim,
                    optional,
                    src: self.name_src(f),
                })
            }
            "Variant" | "Instance" => {
                if *kind == "Variant" && get(f, "values").is_some() {
                    return self.enum_variant(f, v, &check);
                }
                check(&format!("`{kind}`"), &["name", "ty", "default"])?;
                let n = name(self.req(f, "name", v, kind)?)?;
                let ty_v = self.req(f, "ty", v, kind)?;
                let ty = self.ty(ty_v)?;
                let dv = self.req(f, "default", v, kind)?;
                let default = self.typed_lit(dv, ty, "default")?;
                let src = self.name_src(f);
                if *kind == "Variant" {
                    if !matches!(ty, Ty::BOOL | Ty::U32 | Ty::I32) {
                        return Err(self.err(&ty_v.span, "a `Variant` is `Bool`, `U32` or `I32`"));
                    }
                    Ok(Property::Variant {
                        name: n,
                        ty,
                        values: Vec::new(),
                        default,
                        src,
                    })
                } else {
                    if ty.is_texture() {
                        return Err(self.err(&ty_v.span, "an `Instance` cannot be a texture"));
                    }
                    Ok(Property::Instance {
                        name: n,
                        ty,
                        default,
                        src,
                    })
                }
            }
            "Global" => {
                check("`Global`", &["name", "fields"])?;
                let n = name(self.req(f, "name", v, "`Global`")?)?;
                let mut fields: Vec<(String, Ty)> = Vec::new();
                if let Some(l) = get(f, "fields") {
                    for item in self.list(l, "fields")? {
                        let ff = self.fields(item, "a global's field", &["name", "ty"])?;
                        let fname =
                            self.string(self.req(ff, "name", item, "a global's field")?, "name")?;
                        let ty_v = self.req(ff, "ty", item, "a global's field")?;
                        let fty = self.ty(ty_v)?;
                        if fty.is_texture() || fty.width().is_none() {
                            return Err(
                                self.err(&ty_v.span, "a global's field is a scalar or a vector")
                            );
                        }
                        if fields.iter().any(|(x, _)| *x == fname) {
                            return Err(self.err(
                                &item.span,
                                format!("the field `{fname}` is declared twice"),
                            ));
                        }
                        fields.push((fname, fty));
                    }
                }
                Ok(Property::Global {
                    name: n,
                    fields,
                    src: self.name_src(f),
                })
            }
            "Curve" => {
                check("`Curve`", &["name", "ty"])?;
                let n = name(self.req(f, "name", v, "`Curve`")?)?;
                let ty_v = self.req(f, "ty", v, "`Curve`")?;
                let ty = self.ty(ty_v)?;
                if !matches!(ty, Ty::F32 | Ty::VEC2 | Ty::VEC3) {
                    return Err(self.err(
                        &ty_v.span,
                        "a `Curve` is `F32`, `Vec2` or `Vec3` (`ParticleCurve<T>`)",
                    ));
                }
                Ok(Property::Curve {
                    name: n,
                    ty,
                    src: self.name_src(f),
                })
            }
            "Gradient" => {
                check("`Gradient`", &["name"])?;
                Ok(Property::Gradient {
                    name: name(self.req(f, "name", v, "`Gradient`")?)?,
                    src: self.name_src(f),
                })
            }
            _ => Err(self.unknown(&var, "property kind", KINDS)),
        }
    }

    // ----- Settings -----

    fn model(&self, v: &V) -> R<Model> {
        const NAMES: &[&str] = &[
            "Lit", "Unlit", "Toon", "Foliage", "Cloth", "Custom", "Graph",
        ];
        let var = self.variant(v, "model")?;
        match (&var, var.name()) {
            (Var::Unit(..), "Lit") => Ok(Model::Lit),
            (Var::Unit(..), "Unlit") => Ok(Model::Unlit),
            (Var::Unit(..), "Toon") => Ok(Model::Toon),
            (Var::Unit(..), "Foliage") => Ok(Model::Foliage),
            (Var::Unit(..), "Cloth") => Ok(Model::Cloth),
            (Var::Unit(..), "Custom") => Ok(Model::Custom),
            (Var::Unit(..), "Graph") => Ok(Model::Graph(None)),
            (Var::Pos(_, _, a), "Graph") => match a {
                [p] => Ok(Model::Graph(Some(self.string(p, "Graph")?))),
                _ => Err(self.err(&v.span, "`Graph` takes the path of a `kind: Light` graph")),
            },
            _ => Err(self.unknown(&var, "model", NAMES)),
        }
    }

    fn blend(&self, v: &V) -> R<Blend> {
        const NAMES: &[&str] = &[
            "Opaque",
            "Masked",
            "AlphaBlend",
            "Premultiplied",
            "Additive",
            "Multiply",
            "AlphaToCoverage",
        ];
        let var = self.variant(v, "blend")?;
        match (&var, var.name()) {
            (Var::Unit(..), "Opaque") => Ok(Blend::Opaque),
            (Var::Unit(..), "Masked") => Ok(Blend::Masked(0.5)),
            (Var::Pos(_, _, a), "Masked") if a.len() == 1 => {
                Ok(Blend::Masked(self.num(&a[0], "Masked")?))
            }
            (Var::Unit(..), "AlphaBlend") => Ok(Blend::AlphaBlend),
            (Var::Unit(..), "Premultiplied") => Ok(Blend::Premultiplied),
            (Var::Unit(..), "Additive") => Ok(Blend::Additive),
            (Var::Unit(..), "Multiply") => Ok(Blend::Multiply),
            (Var::Unit(..), "AlphaToCoverage") => Ok(Blend::AlphaToCoverage),
            _ => Err(self.unknown(&var, "blend", NAMES)),
        }
    }

    fn settings(&self, v: &V) -> R<Settings> {
        let f = self.fields(
            v,
            "`settings`",
            &[
                "model",
                "blend",
                "cull",
                "double_sided",
                "prepass",
                "shadows",
                "oit",
                "reads_scene_color",
                "fog",
                "depth_write",
                "depth_test",
                "render_method",
                "sort_bias",
                "features",
                "normal_space",
                "light",
            ],
        )?;
        let mut s = Settings::default();
        if let Some(m) = get(f, "model") {
            s.model = self.model(m)?;
        }
        if let Some(b) = get(f, "blend") {
            s.blend = self.blend(b)?;
        }
        if let Some(c) = get(f, "cull") {
            s.cull = self.unit(
                c,
                "cull",
                &[
                    ("Back", Cull::Back),
                    ("Front", Cull::Front),
                    ("None", Cull::None),
                ],
            )?;
        }
        for (key, slot) in [
            ("double_sided", &mut s.double_sided),
            ("prepass", &mut s.prepass),
            ("shadows", &mut s.shadows),
            ("oit", &mut s.oit),
            ("reads_scene_color", &mut s.reads_scene_color),
            ("fog", &mut s.fog),
            ("depth_write", &mut s.depth_write),
            ("depth_test", &mut s.depth_test),
        ] {
            if let Some(b) = get(f, key) {
                *slot = self.boolean(b, key)?;
            }
        }
        if let Some(r) = get(f, "render_method") {
            s.render_method = self.unit(
                r,
                "render method",
                &[
                    ("Auto", RenderMethod::Auto),
                    ("Forward", RenderMethod::Forward),
                    ("Deferred", RenderMethod::Deferred),
                ],
            )?;
        }
        if let Some(b) = get(f, "sort_bias") {
            s.sort_bias = self.num(b, "sort_bias")?;
        }
        if let Some(l) = get(f, "features") {
            const NAMES: &[&str] = &["clearcoat", "anisotropy", "transmission", "subsurface"];
            for item in self.list(l, "features")? {
                let var = self.variant(item, "feature")?;
                match (&var, var.name()) {
                    (Var::Unit(..), "clearcoat") => s.features.clearcoat = true,
                    (Var::Unit(..), "anisotropy") => s.features.anisotropy = true,
                    (Var::Unit(..), "transmission") => s.features.transmission = true,
                    (Var::Unit(..), "subsurface") => s.features.subsurface = true,
                    _ => return Err(self.unknown(&var, "feature", NAMES)),
                }
            }
        }
        if let Some(n) = get(f, "normal_space") {
            s.normal_space = self.unit(
                n,
                "normal space",
                &[
                    ("Tangent", NormalSpace::Tangent),
                    ("World", NormalSpace::World),
                ],
            )?;
        }
        if let Some(l) = get(f, "light").and_then(|l| self.option(l)) {
            let var = self.variant(l, "light")?;
            match (&var, var.name()) {
                (Var::Pos(_, _, a), "Wesl") => {
                    let [p] = a else {
                        return Err(self.err(&l.span, "`Wesl` takes a path"));
                    };
                    s.light = Some(LightRef::Wesl(self.string(p, "Wesl")?));
                }
                _ => return Err(self.unknown(&var, "light", &["Wesl"])),
            }
        }
        Ok(s)
    }

    fn sub_ports(&self, v: &V, what: &str) -> R<Vec<SubPort>> {
        let mut out = Vec::new();
        for p in self.list(v, what)? {
            let f = self.fields(p, "a subgraph port", &["name", "ty"])?;
            out.push(SubPort {
                name: self.string(self.req(f, "name", p, "a subgraph port")?, "name")?,
                ty: self.ty(self.req(f, "ty", p, "a subgraph port")?)?,
            });
        }
        Ok(out)
    }

    fn kind(&self, v: &V) -> R<Kind> {
        const NAMES: &[&str] = &["Surface", "Post", "Particle", "Light", "Subgraph"];
        let var = self.variant(v, "kind")?;
        match (&var, var.name()) {
            (Var::Unit(..), "Surface") => Ok(Kind::Surface),
            (Var::Unit(..), "Post") => Ok(Kind::Post),
            (Var::Unit(..), "Particle") => Ok(Kind::particle()),
            (Var::Named(_, _, f), "Particle") => {
                const FIELDS: &[&str] = &["layout", "attributes"];
                for x in f.iter() {
                    if !FIELDS.contains(&x.key.as_str()) {
                        return Err(self.err_help(
                            &x.key_span,
                            format!("unknown field `{}` in `Particle`", x.key),
                            suggestion(&x.key, FIELDS.iter().copied(), "fields"),
                        ));
                    }
                }
                Ok(Kind::Particle {
                    layout: match get(f, "layout").and_then(|l| self.option(l)) {
                        Some(l) => Some(self.string(l, "layout")?),
                        None => None,
                    },
                    attributes: match get(f, "attributes") {
                        Some(a) => self.sub_ports(a, "attributes")?,
                        None => Vec::new(),
                    },
                })
            }
            (Var::Unit(..), "Light") => Ok(Kind::Light),
            (Var::Unit(..), "Subgraph") => Ok(Kind::Subgraph {
                inputs: Vec::new(),
                outputs: Vec::new(),
            }),
            (Var::Named(_, _, f), "Subgraph") => {
                for x in f.iter() {
                    if !["inputs", "outputs"].contains(&x.key.as_str()) {
                        return Err(self.err_help(
                            &x.key_span,
                            format!("unknown field `{}` in `Subgraph`", x.key),
                            suggestion(&x.key, ["inputs", "outputs"], "fields"),
                        ));
                    }
                }
                Ok(Kind::Subgraph {
                    inputs: match get(f, "inputs") {
                        Some(i) => self.sub_ports(i, "inputs")?,
                        None => Vec::new(),
                    },
                    outputs: match get(f, "outputs") {
                        Some(o) => self.sub_ports(o, "outputs")?,
                        None => Vec::new(),
                    },
                })
            }
            _ => Err(self.unknown(&var, "kind", NAMES)),
        }
    }

    // ----- The graph -----

    fn graph(&self, tree: &V) -> R<Graph> {
        const KEYS: &[&str] = &[
            "version",
            "kind",
            "contract",
            "name",
            "host",
            "settings",
            "properties",
            "nodes",
            "groups",
            "comments",
            "preview",
        ];
        if let K::Call {
            name, name_span, ..
        }
        | K::CallStruct {
            name, name_span, ..
        } = &tree.kind
            && name != "Graph"
        {
            return Err(self.err(
                name_span,
                format!("expected `Graph(..)`, found `{name}(..)`"),
            ));
        }
        let f = self.fields(tree, "the graph", KEYS)?;
        let version = self.version(f, tree)?;
        let kind = self.kind(self.req(f, "kind", tree, "the graph")?)?;
        // A graph without a `name` is named after its file when it compiles.
        let name = match get(f, "name") {
            Some(n) => self.string(n, "name")?,
            None => String::new(),
        };
        let contract = match get(f, "contract").and_then(|c| self.option(c)) {
            Some(c) => self.string(c, "contract")?,
            None => kind.default_contract().to_string(),
        };
        let host = match get(f, "host").and_then(|h| self.option(h)) {
            Some(h) => Some(self.string(h, "host")?),
            None => None,
        };
        let settings = match get(f, "settings") {
            Some(s) => self.settings(s)?,
            None => Settings::default(),
        };
        let mut properties = Vec::new();
        if let Some(p) = get(f, "properties") {
            for x in self.list(p, "properties")? {
                properties.push(self.property(x)?);
            }
        }
        let mut nodes = Vec::new();
        if let Some(n) = get(f, "nodes") {
            for x in self.list(n, "nodes")? {
                nodes.push(self.node(x)?);
            }
        }
        let mut groups = Vec::new();
        if let Some(g) = get(f, "groups") {
            for x in self.list(g, "groups")? {
                let gf = self.fields(x, "a group", &["title", "nodes", "color"])?;
                let mut members = Vec::new();
                if let Some(m) = get(gf, "nodes") {
                    for id in self.list(m, "nodes")? {
                        members.push(self.string(id, "a group member")?);
                    }
                }
                let color = match get(gf, "color").and_then(|c| self.option(c)) {
                    None => None,
                    Some(c) => match &c.kind {
                        K::Call { name, args, .. } if name == "Hex" && args.len() == 1 => {
                            Some(self.string(&args[0], "Hex")?)
                        }
                        K::Str(s) => Some(s.clone()),
                        _ => {
                            return Err(self.err(&c.span, "`color`: expected `Hex(\"#5b8def\")`"));
                        }
                    },
                };
                groups.push(Group {
                    title: self.string(self.req(gf, "title", x, "a group")?, "title")?,
                    nodes: members,
                    color,
                });
            }
        }
        let mut comments = Vec::new();
        if let Some(c) = get(f, "comments") {
            for x in self.list(c, "comments")? {
                let cf = self.fields(x, "a comment", &["text", "at", "size"])?;
                comments.push(Comment {
                    text: self.string(self.req(cf, "text", x, "a comment")?, "text")?,
                    at: match get(cf, "at") {
                        Some(a) => self.pair(a, "at")?,
                        None => (0.0, 0.0),
                    },
                    size: match get(cf, "size") {
                        Some(a) => self.pair(a, "size")?,
                        None => (0.0, 0.0),
                    },
                });
            }
        }
        let preview = match get(f, "preview").and_then(|p| self.option(p)) {
            Some(p) => {
                let pf = self.fields(
                    p,
                    "the preview",
                    &["light", "size", "mesh", "lighting", "background", "pin"],
                )?;
                let choice = |key: &str, choices: &[&str]| -> R<Option<String>> {
                    match get(pf, key) {
                        Some(x) => Ok(Some(self.choice(x, key, choices)?)),
                        None => Ok(None),
                    }
                };
                Some(PreviewPrefs {
                    light: match get(pf, "light") {
                        Some(l) => Some(self.pair(l, "light")?),
                        None => None,
                    },
                    size: choice("size", &THUMB_SIZES)?,
                    mesh: choice("mesh", &PREVIEW_MESHES)?,
                    lighting: choice("lighting", &PREVIEW_LIGHTS)?,
                    background: choice("background", &PREVIEW_BACKGROUNDS)?,
                    pin: match get(pf, "pin").and_then(|x| self.option(x)) {
                        Some(x) => Some(self.string(x, "pin")?),
                        None => None,
                    },
                })
            }
            None => None,
        };
        Ok(Graph {
            version,
            kind,
            contract,
            name,
            host,
            settings,
            properties,
            nodes,
            groups,
            comments,
            preview,
        })
    }

    /// The version, checked (the tree was migrated to the current one already).
    fn version(&self, f: &[Field], tree: &V) -> R<u32> {
        let v = self.req(f, "version", tree, "the graph")?;
        match &v.kind {
            K::Num { value, int: true } if *value >= 0.0 => Ok(*value as u32),
            _ => Err(self.err(&v.span, "`version` must be an integer")),
        }
    }
}

/// `#rrggbb` or `#rrggbbaa` (sRGB) to a linear color.
fn parse_hex(s: &str) -> Option<[f32; 4]> {
    let h = s.strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| {
        u8::from_str_radix(&h[i..i + 2], 16)
            .ok()
            .map(|b| b as f32 / 255.0)
    };
    Some([
        srgb_to_linear(byte(0)?),
        srgb_to_linear(byte(2)?),
        srgb_to_linear(byte(4)?),
        if h.len() == 8 { byte(6)? } else { 1.0 },
    ])
}
