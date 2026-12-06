//! The input ports of every op: names, how each one takes a type, and the default of an
//! unconnected one. This is the compiler's table of intrinsics; a `Call` takes its ports from the
//! [`NodeLibrary`] instead.

use crate::contract::{POST_OUTPUT, SURFACE_OUTPUT, VERTEX_OUTPUT};
use crate::library::NodeLibrary;
use crate::lit::Lit;
use crate::model::{Kind, Op, Space};
use crate::store::GraphStore;
use crate::ty::Ty;

/// How a port takes a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PK {
    /// An operand of an operator (`+ - * / %`): any float scalar or vector, mixed widths allowed
    /// (a scalar goes with a vector in WGSL), integers convert to `f32`. The node's `T` is the
    /// widest.
    Arith,
    /// A polymorphic port: converts to the node's `T` (a scalar splats up).
    T,
    /// `T` or a scalar (`Mix.t`).
    TOrScalar,
    /// Exactly this type (with the implicit conversions of §2.2).
    Fixed(Ty),
    /// Takes whatever is connected.
    Any,
}

/// An input port.
#[derive(Clone, Debug, PartialEq)]
pub struct PortDecl {
    /// Name.
    pub name: String,
    /// How it takes a type.
    pub kind: PK,
    /// What an unconnected port uses.
    pub default: Option<Lit>,
    /// May stay unconnected without a default (an output node's port, `Expression`'s `c`).
    pub optional: bool,
}

fn p(name: &str, kind: PK) -> PortDecl {
    PortDecl {
        name: name.to_string(),
        kind,
        default: None,
        optional: false,
    }
}

fn pd(name: &str, kind: PK, default: f32) -> PortDecl {
    PortDecl {
        default: Some(Lit::F32(default)),
        ..p(name, kind)
    }
}

fn opt(name: &str, kind: PK) -> PortDecl {
    PortDecl {
        optional: true,
        ..p(name, kind)
    }
}

/// The input ports of `op`, or `None` for a `Call` the library does not know and a `Subgraph`
/// the store does not hold (or that is not a subgraph). `kind` is the kind of the graph the node
/// is in: a `SubOutput` takes the type of the output it names.
pub fn ports(
    op: &Op,
    lib: &NodeLibrary,
    store: &GraphStore,
    kind: Option<&Kind>,
) -> Option<Vec<PortDecl>> {
    use PK::*;
    Some(match op {
        Op::Input(_) | Op::Property(_) | Op::Const(_) => vec![],
        Op::Add | Op::Sub => vec![pd("a", Arith, 0.0), pd("b", Arith, 0.0)],
        Op::Mul | Op::Div => vec![pd("a", Arith, 1.0), pd("b", Arith, 1.0)],
        Op::Mod => vec![pd("a", Arith, 0.0), pd("b", Arith, 1.0)],
        Op::Neg => vec![p("x", Arith)],
        Op::OneMinus
        | Op::Reciprocal
        | Op::Trunc
        | Op::InverseSqrt
        | Op::Exp2
        | Op::Log2
        | Op::Asin
        | Op::Acos
        | Op::Atan
        | Op::Sinh
        | Op::Cosh
        | Op::Tanh
        | Op::Degrees
        | Op::Radians
        | Op::Ddx
        | Op::Ddy
        | Op::Fwidth => vec![p("x", T)],
        Op::Fma => vec![p("a", T), p("b", T), pd("c", T, 0.0)],
        Op::FaceForward => vec![p("n", T), p("i", T), p("nref", T)],
        Op::Transpose | Op::Determinant | Op::SplitMatrix => vec![p("m", Any)],
        Op::MakeMatrix => vec![
            opt("c0", Any),
            opt("c1", Any),
            opt("c2", Any),
            opt("c3", Any),
        ],
        Op::Append => vec![p("a", Any), pd("b", Fixed(Ty::F32), 0.0)],
        Op::Bitcast(_) => vec![p("v", Any)],
        Op::And | Op::Or => vec![p("a", Any), p("b", Any)],
        Op::Not => vec![p("x", Any)],
        Op::Any | Op::All => vec![p("v", Any)],
        Op::Pi | Op::Tau | Op::E | Op::Golden => vec![],
        Op::Time | Op::SinTime | Op::ViewDirection | Op::ScreenPosition => vec![],
        Op::Fresnel => vec![
            p("n", Fixed(Ty::VEC3)),
            p("v", Fixed(Ty::VEC3)),
            pd("power", Fixed(Ty::F32), 5.0),
        ],
        Op::Transform(from, _, _) => vec![p(
            "v",
            Fixed(if *from == Space::Clip {
                Ty::VEC4
            } else {
                Ty::VEC3
            }),
        )],
        Op::Abs
        | Op::Sign
        | Op::Floor
        | Op::Ceil
        | Op::Round
        | Op::Fract
        | Op::Saturate
        | Op::Sqrt
        | Op::Exp
        | Op::Log
        | Op::Sin
        | Op::Cos
        | Op::Tan
        | Op::ToInt => vec![p("x", T)],
        Op::Min | Op::Max => vec![p("a", T), p("b", T)],
        Op::Clamp => vec![p("x", T), pd("lo", T, 0.0), pd("hi", T, 1.0)],
        Op::Mix => vec![p("a", T), p("b", T), pd("t", TOrScalar, 0.5)],
        Op::Step => vec![pd("edge", T, 0.5), p("x", T)],
        Op::Smoothstep => vec![pd("e0", T, 0.0), pd("e1", T, 1.0), p("x", T)],
        Op::Pow => vec![p("a", T), pd("b", T, 2.0)],
        Op::Atan2 => vec![p("y", T), p("x", T)],
        Op::Dot | Op::Distance => vec![p("a", T), p("b", T)],
        Op::Cross => vec![p("a", Fixed(Ty::VEC3)), p("b", Fixed(Ty::VEC3))],
        Op::Normalize | Op::Length => vec![p("v", T)],
        Op::Reflect => vec![p("i", T), p("n", T)],
        Op::Refract => vec![p("i", T), p("n", T), pd("eta", Fixed(Ty::F32), 1.0)],
        Op::Swizzle(_) | Op::Cast(_) => vec![p("v", Any)],
        Op::Combine => vec![
            pd("x", Fixed(Ty::F32), 0.0),
            pd("y", Fixed(Ty::F32), 0.0),
            opt("z", Fixed(Ty::F32)),
            opt("w", Fixed(Ty::F32)),
        ],
        Op::Split => vec![p("v", Any)],
        Op::Select => vec![p("f", T), p("t", T), p("cond", Any)],
        Op::Compare(_) => vec![p("a", T), p("b", T)],
        Op::SampleTexture2d
        | Op::SampleTexture2dLevel
        | Op::SampleTextureCube
        | Op::SampleTextureCubeLevel
        | Op::SampleTexture3d
        | Op::SampleTexture3dLevel
        | Op::SampleTexture2dArray
        | Op::SampleTexture2dArrayLevel => {
            use crate::ty::Dim;
            let (dim, level) = op.sample().expect("a sampling op");
            let mut v = vec![p("tex", Fixed(Ty::Texture(dim)))];
            v.push(match dim {
                Dim::D2 | Dim::D2Array => p("uv", Fixed(Ty::VEC2)),
                Dim::Cube => p("dir", Fixed(Ty::VEC3)),
                Dim::D3 => p("uvw", Fixed(Ty::VEC3)),
            });
            if dim == Dim::D2Array {
                v.push(p("layer", Fixed(Ty::I32)));
            }
            if level {
                v.push(pd("level", Fixed(Ty::F32), 0.0));
            }
            v
        }
        Op::StaticSwitch(_) => vec![p("on", Any), p("off", Any)],
        // The variants are the graph's, so the ports are known after the graph is read: the
        // compiler turns the node into nested `StaticSwitch`es first.
        Op::StaticSwitchEnum(_) => Vec::new(),
        Op::Varying => vec![p("v", Any)],
        Op::Reroute => vec![p("v", Any)],
        Op::Call(path) => {
            let sig = lib.get(path)?;
            sig.inputs
                .iter()
                .map(|i| PortDecl {
                    name: i.name.clone(),
                    kind: Fixed(i.ty),
                    default: i.default.clone(),
                    optional: false,
                })
                .collect()
        }
        Op::Expression(..) => ["a", "b", "c", "d"].iter().map(|n| opt(n, Any)).collect(),
        Op::Subgraph(path) => match store.get(path)?.kind {
            Kind::Subgraph { ref inputs, .. } => inputs
                .iter()
                .map(|i| PortDecl {
                    name: i.name.clone(),
                    kind: Fixed(i.ty),
                    default: None,
                    optional: false,
                })
                .collect(),
            _ => return None,
        },
        Op::SubInput(_) => vec![],
        Op::SubOutput(name) => {
            let ty = match kind {
                Some(Kind::Subgraph { outputs, .. }) => {
                    outputs.iter().find(|o| &o.name == name).map(|o| o.ty)
                }
                _ => None,
            };
            vec![p("v", ty.map_or(Any, Fixed))]
        }
        Op::SurfaceOutput => SURFACE_OUTPUT
            .iter()
            .map(|(n, t)| opt(n, Fixed(*t)))
            .collect(),
        Op::VertexOutput => VERTEX_OUTPUT
            .iter()
            .map(|(n, t)| opt(n, Fixed(*t)))
            .collect(),
        // The light chains: the radiance, and the inputs read fields of `l`, `a` and `s`.
        Op::LightOutput | Op::AmbientOutput => vec![opt("radiance", Fixed(Ty::VEC3))],
        Op::SurfaceValue(_) | Op::LightInput(_) | Op::AmbientInput(_) => vec![],
        // The post and particle targets (G8).
        Op::PostOutput => POST_OUTPUT.iter().map(|(n, t)| opt(n, Fixed(*t))).collect(),
        Op::SpawnOutput | Op::UpdateOutput => match kind {
            Some(Kind::Particle { attributes, .. }) => attributes
                .iter()
                .map(|a| opt(&a.name, Fixed(a.ty)))
                .collect(),
            _ => vec![],
        },
        Op::Attribute(_) | Op::PlayerParam(_) => vec![],
        Op::Curve(_) | Op::Gradient(_) => vec![p("t", Fixed(Ty::F32))],
    })
}

/// How the output type of an intrinsic follows from its `T`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutRule {
    /// `T`.
    T,
    /// `f32` (`Dot`, `Length`, `Distance`).
    F32,
    /// `bool` of `T`'s width (`Compare`).
    BoolT,
    /// `i32` of `T`'s width (`ToInt`).
    IntT,
    /// Computed by the type checker from more than the ports (`Swizzle`, `Property`, `Call`, ..).
    Custom,
}

/// The output rule of `op`.
pub fn out_rule(op: &Op) -> OutRule {
    match op {
        Op::Dot | Op::Length | Op::Distance | Op::Fresnel => OutRule::F32,
        Op::Compare(_) => OutRule::BoolT,
        Op::ToInt => OutRule::IntT,
        Op::Add
        | Op::Sub
        | Op::Mul
        | Op::Div
        | Op::Mod
        | Op::Neg
        | Op::Abs
        | Op::Sign
        | Op::Floor
        | Op::Ceil
        | Op::Round
        | Op::Fract
        | Op::Min
        | Op::Max
        | Op::Clamp
        | Op::Saturate
        | Op::Mix
        | Op::Step
        | Op::Smoothstep
        | Op::Pow
        | Op::Sqrt
        | Op::Exp
        | Op::Log
        | Op::Sin
        | Op::Cos
        | Op::Tan
        | Op::Atan2
        | Op::Normalize
        | Op::Reflect
        | Op::Refract
        | Op::Select
        | Op::OneMinus
        | Op::Reciprocal
        | Op::Fma
        | Op::Trunc
        | Op::InverseSqrt
        | Op::Exp2
        | Op::Log2
        | Op::Asin
        | Op::Acos
        | Op::Atan
        | Op::Sinh
        | Op::Cosh
        | Op::Tanh
        | Op::Degrees
        | Op::Radians
        | Op::FaceForward
        | Op::Ddx
        | Op::Ddy
        | Op::Fwidth => OutRule::T,
        _ => OutRule::Custom,
    }
}

/// The WGSL builtin or operator an intrinsic with the shape `name(args)` emits.
pub fn builtin_name(op: &Op) -> Option<&'static str> {
    Some(match op {
        Op::Abs => "abs",
        Op::Sign => "sign",
        Op::Floor => "floor",
        Op::Ceil => "ceil",
        Op::Round => "round",
        Op::Fract => "fract",
        Op::Min => "min",
        Op::Max => "max",
        Op::Clamp => "clamp",
        Op::Saturate => "saturate",
        Op::Mix => "mix",
        Op::Step => "step",
        Op::Smoothstep => "smoothstep",
        Op::Pow => "pow",
        Op::Sqrt => "sqrt",
        Op::Exp => "exp",
        Op::Log => "log",
        Op::Sin => "sin",
        Op::Cos => "cos",
        Op::Tan => "tan",
        Op::Atan2 => "atan2",
        Op::Dot => "dot",
        Op::Cross => "cross",
        Op::Normalize => "normalize",
        Op::Length => "length",
        Op::Distance => "distance",
        Op::Reflect => "reflect",
        Op::Refract => "refract",
        Op::Select => "select",
        Op::Fma => "fma",
        Op::Trunc => "trunc",
        Op::InverseSqrt => "inverseSqrt",
        Op::Exp2 => "exp2",
        Op::Log2 => "log2",
        Op::Asin => "asin",
        Op::Acos => "acos",
        Op::Atan => "atan",
        Op::Sinh => "sinh",
        Op::Cosh => "cosh",
        Op::Tanh => "tanh",
        Op::Degrees => "degrees",
        Op::Radians => "radians",
        Op::FaceForward => "faceForward",
        Op::Transpose => "transpose",
        Op::Determinant => "determinant",
        Op::Any => "any",
        Op::All => "all",
        Op::Ddx => "dpdx",
        Op::Ddy => "dpdy",
        Op::Fwidth => "fwidth",
        _ => return None,
    })
}

/// A short name for the variable of an unlabeled node (`mul`, `mix`, `fbm3`).
pub fn base_name(op: &Op) -> String {
    match op {
        Op::Add => "add".into(),
        Op::Sub => "sub".into(),
        Op::Mul => "mul".into(),
        Op::Div => "div".into(),
        Op::Mod => "mod_".into(),
        Op::Neg => "neg".into(),
        Op::Compare(c) => format!("cmp_{}", c.name().to_ascii_lowercase()),
        Op::Swizzle(_) => "swizzle".into(),
        Op::Combine => "combine".into(),
        Op::Split => "split".into(),
        Op::Cast(_) => "cast".into(),
        Op::ToInt => "to_int".into(),
        o if o.sample().is_some() => "sample".into(),
        Op::StaticSwitchEnum(_) => "pick".into(),
        Op::StaticSwitch(c) => {
            let id: String = c
                .chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() {
                        ch.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            if c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
                id
            } else {
                "switch".into()
            }
        }
        Op::Varying => "varying".into(),
        Op::Call(p) => p.rsplit("::").next().unwrap_or("call").to_string(),
        Op::Subgraph(p) => p
            .rsplit('/')
            .next()
            .and_then(|f| f.strip_suffix(".pgraph"))
            .unwrap_or("subgraph")
            .to_string(),
        Op::LightInput(f) | Op::AmbientInput(f) => f.to_ascii_lowercase(),
        Op::SurfaceValue(f) => f.clone(),
        Op::SubInput(n) => n.clone(),
        Op::Expression(..) => "expr".into(),
        Op::OneMinus => "one_minus".into(),
        Op::InverseSqrt => "inverse_sqrt".into(),
        Op::FaceForward => "face_forward".into(),
        Op::MakeMatrix => "matrix".into(),
        Op::SplitMatrix => "columns".into(),
        Op::Bitcast(_) => "bitcast".into(),
        Op::Not => "not".into(),
        Op::Any => "any_".into(),
        Op::All => "all_".into(),
        Op::Pi => "pi".into(),
        Op::Tau => "tau".into(),
        Op::E => "e".into(),
        Op::Golden => "golden".into(),
        Op::And => "and".into(),
        Op::Or => "or".into(),
        Op::Transform(_, to, kind) => format!(
            "{}_{}",
            to.name().to_ascii_lowercase(),
            kind.name().to_ascii_lowercase()
        ),
        Op::Ddx => "ddx".into(),
        Op::Ddy => "ddy".into(),
        Op::Time => "time".into(),
        Op::SinTime => "sin_time".into(),
        Op::ViewDirection => "view_dir".into(),
        Op::ScreenPosition => "screen_pos".into(),
        Op::Input(f) => f.clone(),
        Op::Property(p)
        | Op::Attribute(p)
        | Op::Curve(p)
        | Op::Gradient(p)
        | Op::PlayerParam(p) => p.clone(),
        Op::Const(_) => "value".into(),
        other => builtin_name(other).unwrap_or("value").to_string(),
    }
}
