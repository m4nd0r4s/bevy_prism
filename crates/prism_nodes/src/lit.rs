//! Literals of the `.pgraph` format: the grammar of `.mat.ron` values (`Const(2.0)`,
//! `Const((0.0, 1.0, 0.0))`, `Const(I32(4))`, `Rgba(..)`), as a Bevy-free type.

use crate::ty::{Scalar, Ty};

/// A constant. Integers are always explicit (`I32(4)`, `U32(8)`): a bare `4` is ambiguous and the
/// reader rejects it, exactly as a dynamic `.mat.ron` does.
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// `2.0`.
    F32(f32),
    /// `I32(4)`.
    I32(i32),
    /// `U32(8)`.
    U32(u32),
    /// `true`.
    Bool(bool),
    /// `(0.0, 1.0, 0.0)`: a `vec2`, `vec3` or `vec4` of `f32`.
    Vec(Vec<f32>),
    /// `Rgba(r, g, b, a)`: a linear color (`vec4<f32>`). `Srgba(..)`, `Srgb(..)` and `Hex("#..")`
    /// are converted when read.
    Rgba([f32; 4]),
    /// `IVec3(1, 2, 3)`.
    IVec(Vec<i32>),
    /// `UVec2(1, 2)`.
    UVec(Vec<u32>),
    /// `BVec2(true, false)`.
    BVec(Vec<bool>),
    /// `Mat4((x, y, z, w), (..), (..), (..))`: a `mat4x4<f32>`, column by column (16 floats,
    /// column-major).
    Mat4([f32; 16]),
}

impl Lit {
    /// The type of the literal (`Rgba` is a `vec4<f32>`).
    pub fn ty(&self) -> Ty {
        match self {
            Lit::F32(_) => Ty::F32,
            Lit::I32(_) => Ty::I32,
            Lit::U32(_) => Ty::U32,
            Lit::Bool(_) => Ty::BOOL,
            Lit::Vec(v) => Ty::Vec(v.len() as u8, Scalar::F32),
            Lit::Rgba(_) => Ty::Vec(4, Scalar::F32),
            Lit::IVec(v) => Ty::Vec(v.len() as u8, Scalar::I32),
            Lit::UVec(v) => Ty::Vec(v.len() as u8, Scalar::U32),
            Lit::BVec(v) => Ty::Vec(v.len() as u8, Scalar::Bool),
            Lit::Mat4(_) => Ty::Mat(4),
        }
    }

    /// `true` if every float in the literal is finite (WGSL has no literal for `inf` or `NaN`).
    pub fn is_finite(&self) -> bool {
        match self {
            Lit::F32(x) => x.is_finite(),
            Lit::Vec(v) => v.iter().all(|x| x.is_finite()),
            Lit::Rgba(v) => v.iter().all(|x| x.is_finite()),
            Lit::Mat4(v) => v.iter().all(|x| x.is_finite()),
            _ => true,
        }
    }

    /// The literal as WESL text (`2.0`, `4`, `8u`, `vec3<f32>(0.0, 1.0, 0.0)`).
    pub fn wesl(&self) -> String {
        fn join<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
            v.iter().map(f).collect::<Vec<_>>().join(", ")
        }
        match self {
            Lit::F32(x) => write_f32(*x),
            Lit::I32(x) => x.to_string(),
            Lit::U32(x) => format!("{x}u"),
            Lit::Bool(b) => b.to_string(),
            Lit::Vec(v) => format!("vec{}<f32>({})", v.len(), join(v, |x| write_f32(*x))),
            Lit::Rgba(v) => format!("vec4<f32>({})", join(v, |x| write_f32(*x))),
            Lit::IVec(v) => format!("vec{}<i32>({})", v.len(), join(v, i32::to_string)),
            Lit::UVec(v) => format!("vec{}<u32>({})", v.len(), join(v, |x| format!("{x}u"))),
            Lit::BVec(v) => format!("vec{}<bool>({})", v.len(), join(v, bool::to_string)),
            Lit::Mat4(v) => format!("mat4x4<f32>({})", join(v, |x| write_f32(*x))),
        }
    }

    /// The literal in the format's own syntax (the canonical writer's).
    pub fn ron(&self) -> String {
        fn join<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
            v.iter().map(f).collect::<Vec<_>>().join(", ")
        }
        match self {
            Lit::F32(x) => write_f32(*x),
            Lit::I32(x) => format!("I32({x})"),
            Lit::U32(x) => format!("U32({x})"),
            Lit::Bool(b) => b.to_string(),
            Lit::Vec(v) => format!("({})", join(v, |x| write_f32(*x))),
            Lit::Rgba(v) => format!("Rgba({})", join(v, |x| write_f32(*x))),
            Lit::IVec(v) => format!("IVec{}({})", v.len(), join(v, i32::to_string)),
            Lit::UVec(v) => format!("UVec{}({})", v.len(), join(v, u32::to_string)),
            Lit::BVec(v) => format!("BVec{}({})", v.len(), join(v, bool::to_string)),
            Lit::Mat4(v) => format!(
                "Mat4({})",
                v.chunks(4)
                    .map(|c| format!("({})", join(c, |x| write_f32(*x))))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// `f32` in the shortest form that reads back identically, always with a point (`1.0`, not `1`);
/// the same function as `prism_asset::value::write_f32`.
pub fn write_f32(x: f32) -> String {
    let s = format!("{x}");
    if s.contains(['.', 'e', 'E']) || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

/// A canvas coordinate: an integer when it is one (`900`), `write_f32` otherwise.
pub fn write_pos(x: f32) -> String {
    if x.fract() == 0.0 && x.abs() < 1e9 {
        format!("{}", x as i64)
    } else {
        write_f32(x)
    }
}

/// sRGB (non-linear) channel to linear.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_floats_the_way_mat_ron_does() {
        assert_eq!(write_f32(1.0), "1.0");
        assert_eq!(write_f32(0.62), "0.62");
        assert_eq!(write_f32(-3.5), "-3.5");
        assert_eq!(write_pos(900.0), "900");
        assert_eq!(write_pos(-40.0), "-40");
        assert_eq!(write_pos(900.5), "900.5");
    }

    #[test]
    fn wesl_text() {
        assert_eq!(Lit::F32(0.85).wesl(), "0.85");
        assert_eq!(Lit::I32(4).wesl(), "4");
        assert_eq!(Lit::U32(8).wesl(), "8u");
        assert_eq!(
            Lit::Vec(vec![0.0, 1.0, 0.0]).wesl(),
            "vec3<f32>(0.0, 1.0, 0.0)"
        );
        assert_eq!(Lit::UVec(vec![1, 2]).wesl(), "vec2<u32>(1u, 2u)");
    }
}
