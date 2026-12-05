//! Types of the graph and the implicit conversions between them (proposal §2.2).
//!
//! The graph uses WGSL's types, so a wire is always a WGSL expression.

use std::fmt;

/// Scalar kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scalar {
    /// `bool`.
    Bool,
    /// `i32`.
    I32,
    /// `u32`.
    U32,
    /// `f32` (`f16` is not supported in v0.7.0).
    F32,
}

impl Scalar {
    /// The WGSL name.
    pub fn wgsl(self) -> &'static str {
        match self {
            Scalar::Bool => "bool",
            Scalar::I32 => "i32",
            Scalar::U32 => "u32",
            Scalar::F32 => "f32",
        }
    }
}

/// Texture dimensions. One port bundles the texture and its sampler.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dim {
    /// `texture_2d<f32>`.
    D2,
    /// `texture_3d<f32>`.
    D3,
    /// `texture_cube<f32>`.
    Cube,
    /// `texture_2d_array<f32>`.
    D2Array,
}

impl Dim {
    /// All dimensions.
    pub const ALL: [Dim; 4] = [Dim::D2, Dim::D3, Dim::Cube, Dim::D2Array];

    /// The file's name of the dimension (`D2`).
    pub fn name(self) -> &'static str {
        match self {
            Dim::D2 => "D2",
            Dim::D3 => "D3",
            Dim::Cube => "Cube",
            Dim::D2Array => "D2Array",
        }
    }

    /// Reads [`Dim::name`].
    pub fn parse(s: &str) -> Option<Self> {
        Dim::ALL.into_iter().find(|d| d.name() == s)
    }

    /// The WGSL texture type.
    pub fn wgsl(self) -> &'static str {
        match self {
            Dim::D2 => "texture_2d<f32>",
            Dim::D3 => "texture_3d<f32>",
            Dim::Cube => "texture_cube<f32>",
            Dim::D2Array => "texture_2d_array<f32>",
        }
    }
}

/// The type of a port, a wire or a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    /// `bool`, `i32`, `u32`, `f32`.
    Scalar(Scalar),
    /// `vec2`, `vec3` or `vec4` of a scalar (the number is the width).
    Vec(u8, Scalar),
    /// A square `f32` matrix (`mat2x2` .. `mat4x4`).
    Mat(u8),
    /// A texture and its sampler.
    Texture(Dim),
    /// A `vec4<f32>` property in linear space that exposes the ports `rgb`, `a` and `rgba`. Only
    /// a property declares it; as the type of a wire it is [`Ty::value`], a `vec4<f32>`.
    Color,
}

impl Ty {
    /// `bool`.
    pub const BOOL: Ty = Ty::Scalar(Scalar::Bool);
    /// `i32`.
    pub const I32: Ty = Ty::Scalar(Scalar::I32);
    /// `u32`.
    pub const U32: Ty = Ty::Scalar(Scalar::U32);
    /// `f32`.
    pub const F32: Ty = Ty::Scalar(Scalar::F32);
    /// `vec2<f32>`.
    pub const VEC2: Ty = Ty::Vec(2, Scalar::F32);
    /// `vec3<f32>`.
    pub const VEC3: Ty = Ty::Vec(3, Scalar::F32);
    /// `vec4<f32>`.
    pub const VEC4: Ty = Ty::Vec(4, Scalar::F32);

    /// Every type the format can name, in a stable order.
    pub fn all() -> Vec<Ty> {
        let mut v = vec![Ty::BOOL, Ty::I32, Ty::U32, Ty::F32];
        for s in [Scalar::F32, Scalar::I32, Scalar::U32, Scalar::Bool] {
            for n in 2..=4 {
                v.push(Ty::Vec(n, s));
            }
        }
        v.extend([Ty::Mat(2), Ty::Mat(3), Ty::Mat(4)]);
        v.extend(Dim::ALL.map(Ty::Texture));
        v.push(Ty::Color);
        v
    }

    /// `Color` is a `vec4<f32>` once it is a value.
    pub fn value(self) -> Ty {
        if self == Ty::Color { Ty::VEC4 } else { self }
    }

    /// The scalar kind of a scalar or a vector (an `f32` for a matrix).
    pub fn scalar(self) -> Option<Scalar> {
        match self.value() {
            Ty::Scalar(s) | Ty::Vec(_, s) => Some(s),
            Ty::Mat(_) => Some(Scalar::F32),
            _ => None,
        }
    }

    /// 1 for a scalar, 2 to 4 for a vector, `None` for the rest.
    pub fn width(self) -> Option<u8> {
        match self.value() {
            Ty::Scalar(_) => Some(1),
            Ty::Vec(n, _) => Some(n),
            _ => None,
        }
    }

    /// `true` for a texture.
    pub fn is_texture(self) -> bool {
        matches!(self, Ty::Texture(_))
    }

    /// `true` for a scalar or a vector of `f32` (what the polymorphic nodes work on).
    pub fn is_float(self) -> bool {
        self.width().is_some() && self.scalar() == Some(Scalar::F32)
    }

    /// The `f32` type of width `n` (1 is the scalar).
    pub fn float(n: u8) -> Ty {
        if n == 1 {
            Ty::F32
        } else {
            Ty::Vec(n, Scalar::F32)
        }
    }

    /// The name the format uses (`F32`, `Vec3`, `IVec3`, `Texture2d`).
    pub fn name(self) -> String {
        match self {
            Ty::Scalar(Scalar::Bool) => "Bool".into(),
            Ty::Scalar(Scalar::I32) => "I32".into(),
            Ty::Scalar(Scalar::U32) => "U32".into(),
            Ty::Scalar(Scalar::F32) => "F32".into(),
            Ty::Vec(n, Scalar::F32) => format!("Vec{n}"),
            Ty::Vec(n, Scalar::I32) => format!("IVec{n}"),
            Ty::Vec(n, Scalar::U32) => format!("UVec{n}"),
            Ty::Vec(n, Scalar::Bool) => format!("BVec{n}"),
            Ty::Mat(n) => format!("Mat{n}"),
            Ty::Texture(Dim::D2) => "Texture2d".into(),
            Ty::Texture(Dim::D3) => "Texture3d".into(),
            Ty::Texture(Dim::Cube) => "TextureCube".into(),
            Ty::Texture(Dim::D2Array) => "Texture2dArray".into(),
            Ty::Color => "Color".into(),
        }
    }

    /// Every name [`Ty::parse`] accepts.
    pub fn all_names() -> Vec<String> {
        Ty::all().into_iter().map(Ty::name).collect()
    }

    /// Reads [`Ty::name`].
    pub fn parse(s: &str) -> Option<Ty> {
        Ty::all().into_iter().find(|t| t.name() == s)
    }

    /// The WGSL spelling (`Color` is a `vec4<f32>`).
    pub fn wgsl(self) -> String {
        match self.value() {
            Ty::Scalar(s) => s.wgsl().into(),
            Ty::Vec(n, s) => format!("vec{n}<{}>", s.wgsl()),
            Ty::Mat(n) => format!("mat{n}x{n}<f32>"),
            Ty::Texture(d) => d.wgsl().into(),
            Ty::Color => unreachable!("value() maps Color"),
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.wgsl())
    }
}

/// How a wire's shape changes on the way into a port (the badge the editor draws).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Unchanged.
    None,
    /// A scalar fills a vector (`vec3<f32>(x)`, or the operator form).
    Splat(u8),
    /// The first `n` components (`.xy`, `.xyz`).
    Truncate(u8),
}

/// An implicit conversion: the shape first, then `i32`/`u32` to `f32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Conv {
    /// Truncate or splat.
    pub shape: Shape,
    /// `f32(x)`, `vec3<f32>(v)`.
    pub to_float: bool,
}

impl Conv {
    /// No conversion.
    pub const NONE: Conv = Conv {
        shape: Shape::None,
        to_float: false,
    };

    /// `true` for [`Conv::NONE`].
    pub fn is_none(self) -> bool {
        self == Conv::NONE
    }
}

/// Why a conversion is not allowed, with the `help:` text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoConv {
    /// What to do instead.
    pub help: Option<String>,
}

fn no(help: &str) -> Result<Conv, NoConv> {
    Err(NoConv {
        help: Some(help.to_string()),
    })
}

/// The implicit conversion from `from` into `to` (the table of §2.2), or why there is none.
pub fn convert(from: Ty, to: Ty) -> Result<Conv, NoConv> {
    let (from, to) = (from.value(), to.value());
    if from == to {
        return Ok(Conv::NONE);
    }
    if from.is_texture() || to.is_texture() {
        return Err(NoConv {
            help: from
                .is_texture()
                .then(|| "sample the texture first (`SampleTexture2d`)".to_string()),
        });
    }
    if matches!(from, Ty::Mat(_)) || matches!(to, Ty::Mat(_)) {
        return Err(NoConv { help: None });
    }
    let (Some(fs), Some(ts), Some(fw), Some(tw)) =
        (from.scalar(), to.scalar(), from.width(), to.width())
    else {
        return Err(NoConv { help: None });
    };
    let to_float = match (fs, ts) {
        (a, b) if a == b => false,
        (Scalar::I32 | Scalar::U32, Scalar::F32) => true,
        (Scalar::Bool, _) => return no("use `Select` to turn a bool into a number"),
        (Scalar::F32, Scalar::I32 | Scalar::U32) => {
            return no("use `ToInt`, `Floor` or `Round` to say what you mean");
        }
        (Scalar::I32, Scalar::U32) | (Scalar::U32, Scalar::I32) => {
            return no("use `Cast` to change between `i32` and `u32`");
        }
        _ => return Err(NoConv { help: None }),
    };
    let shape = match (fw, tw) {
        (a, b) if a == b => Shape::None,
        // A scalar fills a vector (only into `f32`; the integer scalars go through `f32`).
        (1, n) if ts == Scalar::F32 => Shape::Splat(n),
        (1, _) => return Err(NoConv { help: None }),
        (_, 1) => {
            return no("pick a component with `Swizzle(\"x\")` or `Split`");
        }
        (m, n) if m > n => Shape::Truncate(n),
        _ => return no("use `Combine` to widen a vector (the padding is a choice)"),
    };
    Ok(Conv { shape, to_float })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for n in Ty::all_names() {
            assert_eq!(Ty::parse(&n).unwrap().name(), n);
        }
        assert_eq!(Ty::parse("Vec3"), Some(Ty::VEC3));
        assert_eq!(Ty::parse("vec3"), None);
        assert_eq!(Ty::VEC3.wgsl(), "vec3<f32>");
        assert_eq!(Ty::Color.wgsl(), "vec4<f32>");
        assert_eq!(Ty::Mat(3).wgsl(), "mat3x3<f32>");
    }

    #[test]
    fn conversions_follow_the_table() {
        let ok = |a, b| convert(a, b).unwrap();
        assert_eq!(ok(Ty::F32, Ty::VEC3).shape, Shape::Splat(3));
        assert_eq!(ok(Ty::VEC4, Ty::VEC3).shape, Shape::Truncate(3));
        assert!(ok(Ty::I32, Ty::F32).to_float);
        assert_eq!(
            ok(Ty::I32, Ty::VEC2),
            Conv {
                shape: Shape::Splat(2),
                to_float: true
            }
        );
        assert!(ok(Ty::Color, Ty::VEC4).is_none());
        for (a, b) in [
            (Ty::VEC2, Ty::VEC3),
            (Ty::VEC4, Ty::F32),
            (Ty::F32, Ty::I32),
            (Ty::BOOL, Ty::F32),
            (Ty::I32, Ty::U32),
            (Ty::Texture(Dim::D2), Ty::VEC4),
            (Ty::Texture(Dim::D2), Ty::Texture(Dim::D3)),
        ] {
            assert!(convert(a, b).is_err(), "{a} -> {b}");
        }
        assert!(convert(Ty::VEC2, Ty::VEC3).unwrap_err().help.is_some());
    }
}
