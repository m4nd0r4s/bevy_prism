//! The `GpuLayout` and `GpuType` traits and the impls for the basic types (scalars, glam, colors).

use std::borrow::Cow;

use bevy::color::LinearRgba;
use bevy::math::{
    IVec2, IVec3, IVec4, Mat2, Mat3A, Mat4, UVec2, UVec3, UVec4, Vec2, Vec3, Vec3A, Vec4,
};

use crate::layout::{GpuKind, StructDef, round_up};

/// WGSL layout of a host-shareable type.
///
/// Implemented for `f32`/`u32`/`i32`, `Vec2`/`Vec3`/`Vec4`, `Vec3A`, `UVec*`/`IVec*`, `Mat2`,
/// `Mat3A`, `Mat4`, `LinearRgba` (as `vec4<f32>`), `[T; N]` and for structs with
/// `#[derive(GpuType)]`/`#[gpu_type]`.
///
/// The hidden consts (`WGSL_SIZE`, `KIND`, ...) feed the derive's `const` layout computation;
/// there is no need to implement them by hand outside this crate.
#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement GpuLayout (it has no known WGSL layout)",
    note = "supported: f32/u32/i32, Vec2/Vec3/Vec4, Vec3A, UVec*/IVec*, Mat2, Mat3A, Mat4, LinearRgba, [T; N] and structs with #[derive(GpuType)]",
    note = "glam::Mat3 is 36 bytes (3×packed Vec3) but mat3x3<f32> in WGSL is 48 (columns with stride 16): use Mat3A"
)]
pub trait GpuLayout: bytemuck::Pod + 'static {
    /// Bytes occupied (`== size_of::<Self>()`, checked in `const`).
    const SIZE: u64;
    /// WGSL `AlignOf` in the `storage` address space.
    const ALIGN: u64;
    /// WGSL `AlignOf` when the type is a member of a struct in `uniform` (16 for structs/arrays).
    const UNIFORM_ALIGN: u64;
    /// The type's name in WGSL (`"vec3<f32>"`, `"array<Boid, 4>"`, `"Boid"`).
    fn wgsl_type() -> Cow<'static, str>;

    #[doc(hidden)]
    const WGSL_SIZE: u64 = Self::SIZE;
    #[doc(hidden)]
    const KIND: GpuKind;
    #[doc(hidden)]
    const UNIFORM_OK: bool;
    #[doc(hidden)]
    const ARRAY_STRIDE: u64 = 0;
    /// Collects the `struct` declarations the type depends on (dependencies first, no duplicates).
    #[doc(hidden)]
    fn collect_structs(_out: &mut Vec<StructDef>) {}
}

/// A type that can go into a GPU buffer exactly as it is in memory (Rust layout == WGSL layout).
///
/// Implemented by `#[derive(GpuType)]`/`#[gpu_type(..)]` and, without a module, by the basic
/// types (`u32`, `Vec4`, ...) and arrays of them.
///
/// # Safety
///
/// The type's `#[repr(C)]` layout must be identical to the WGSL layout described by
/// [`GpuLayout`] (offsets, size and no implicit padding). The derive checks this in `const`.
pub unsafe trait GpuType: GpuLayout + bytemuck::Pod + Send + Sync {
    /// WESL module where the type is published (e.g. `Some("game::boids")`), if any.
    const MODULE: Option<&'static str>;

    /// WGSL declarations of the structs (dependencies first, no duplicates).
    fn wgsl_definitions() -> String {
        let mut out = Vec::new();
        Self::collect_structs(&mut out);
        out.into_iter()
            .map(|d| d.source)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A member of a `#[derive(GpuType)]` struct, for reading and writing it **by name** (a
/// `#[param]` of a custom type in a particle module's schema and `.vfx.ron`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuMember {
    /// The field's name.
    pub name: &'static str,
    /// Its WGSL type (`f32`, `vec3<f32>`, `array<..>`, a struct's name).
    pub wgsl: String,
    /// Byte offset in the Rust struct (equal to the WGSL offset, which the derive checks).
    pub offset: usize,
    /// Bytes the field occupies.
    pub size: usize,
}

/// A named-field struct made by `#[derive(GpuType)]`: its members, by name.
pub trait GpuStruct: GpuType {
    /// The real fields (not the padding the derive inserts), in declaration order.
    fn members() -> Vec<GpuMember>;
}

macro_rules! prim {
    ($t:ty, $size:expr, $wsize:expr, $align:expr, $kind:ident, $name:expr) => {
        impl GpuLayout for $t {
            const SIZE: u64 = $size;
            const ALIGN: u64 = $align;
            const UNIFORM_ALIGN: u64 = $align;
            const WGSL_SIZE: u64 = $wsize;
            const KIND: GpuKind = GpuKind::$kind;
            const UNIFORM_OK: bool = true;
            fn wgsl_type() -> Cow<'static, str> {
                Cow::Borrowed($name)
            }
        }
        // SAFETY: size and alignment checked in `const` right below.
        unsafe impl GpuType for $t {
            const MODULE: Option<&'static str> = None;
        }
        const _: () = {
            assert!(
                core::mem::size_of::<$t>() as u64 == $size,
                concat!("size_of::<", stringify!($t), "> != SIZE")
            );
            // `Mat2` is the exception: in glam with SIMD it has align 16 (WGSL: 8). This doesn't
            // affect soundness: a different offset in a struct is caught by `check_layout`.
            assert!(
                core::mem::align_of::<$t>() as u64 <= $align || $size == 16 && $align == 8,
                concat!("align_of::<", stringify!($t), "> > WGSL ALIGN")
            );
        };
    };
}

prim!(f32, 4, 4, 4, Scalar, "f32");
prim!(u32, 4, 4, 4, Scalar, "u32");
prim!(i32, 4, 4, 4, Scalar, "i32");
prim!(Vec2, 8, 8, 8, Vector, "vec2<f32>");
prim!(Vec3, 12, 12, 16, Vector, "vec3<f32>");
prim!(Vec4, 16, 16, 16, Vector, "vec4<f32>");
prim!(Vec3A, 16, 12, 16, Vector, "vec3<f32>");
prim!(UVec2, 8, 8, 8, Vector, "vec2<u32>");
prim!(UVec3, 12, 12, 16, Vector, "vec3<u32>");
prim!(UVec4, 16, 16, 16, Vector, "vec4<u32>");
prim!(IVec2, 8, 8, 8, Vector, "vec2<i32>");
prim!(IVec3, 12, 12, 16, Vector, "vec3<i32>");
prim!(IVec4, 16, 16, 16, Vector, "vec4<i32>");
prim!(Mat2, 16, 16, 8, Matrix, "mat2x2<f32>");
prim!(Mat3A, 48, 48, 16, Matrix, "mat3x3<f32>");
prim!(Mat4, 64, 64, 16, Matrix, "mat4x4<f32>");
prim!(LinearRgba, 16, 16, 16, Vector, "vec4<f32>");

impl<T: GpuLayout, const N: usize> GpuLayout for [T; N]
where
    [T; N]: bytemuck::Pod,
{
    const SIZE: u64 = {
        let stride = round_up(T::ALIGN, T::SIZE);
        assert!(
            core::mem::size_of::<T>() as u64 == stride,
            "GpuType: [T; N] with a Rust stride (size_of::<T>()) different from the WGSL stride \
             roundUp(AlignOf(T), SizeOf(T)). E.g.: [Vec3; N] has stride 12 in Rust and 16 in WGSL. \
             Use [Vec3A; N] or [Vec4; N]."
        );
        assert!(N > 0, "GpuType: zero-sized arrays don't exist in WGSL");
        N as u64 * stride
    };
    const ALIGN: u64 = T::ALIGN;
    const UNIFORM_ALIGN: u64 = round_up(16, T::ALIGN);
    const KIND: GpuKind = GpuKind::Array;
    const UNIFORM_OK: bool = T::UNIFORM_OK && round_up(T::ALIGN, T::SIZE).is_multiple_of(16);
    const ARRAY_STRIDE: u64 = round_up(T::ALIGN, T::SIZE);
    fn wgsl_type() -> Cow<'static, str> {
        Cow::Owned(format!("array<{}, {}>", T::wgsl_type(), N))
    }
    fn collect_structs(out: &mut Vec<StructDef>) {
        T::collect_structs(out)
    }
}

// SAFETY: the layout of `[T; N]` is checked in the `SIZE` const (Rust stride == WGSL stride).
unsafe impl<T: GpuType, const N: usize> GpuType for [T; N]
where
    [T; N]: bytemuck::Pod,
{
    const MODULE: Option<&'static str> = T::MODULE;
}

/// Fieldless `#[repr(u32)]` enum with `#[derive(GpuType)]`: becomes `u32` constants in WESL
/// (proposal §5.1).
///
/// ```
/// use prism_gpu::{GpuEnum, GpuType};
///
/// #[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq)]
/// #[gpu(module = "game::boids")]
/// #[repr(u32)]
/// enum BoidState { Idle, Flocking = 4, Fleeing }
///
/// assert_eq!(BoidState::Fleeing.to_gpu(), 5);
/// assert_eq!(
///     BoidState::wgsl_definitions(),
///     "const BoidState_Idle: u32 = 0u;\nconst BoidState_Flocking: u32 = 4u;\nconst BoidState_Fleeing: u32 = 5u;\n"
/// );
/// ```
///
/// An enum is not `Pod` (not every `u32` is a valid discriminant), so it can't be a field of a
/// `GpuType`: store a `u32` in the struct and use [`GpuEnum::to_gpu`]/`u32::from`. Publish the
/// constants with `app.register_gpu_enum::<E>()`. The enum can also be a kernel's `#[variant]`
/// (via `prism_shader::ShaderDefSource`).
pub trait GpuEnum: Copy + Send + Sync + 'static {
    /// WESL module where the constants are published.
    const MODULE: Option<&'static str>;
    /// The enum's name.
    const NAME: &'static str;
    /// `(variant, value)` in declaration order.
    const VARIANTS: &'static [(&'static str, u32)];
    /// The variant's `u32` value.
    fn to_gpu(self) -> u32;
    /// The variant's name.
    fn variant_name(self) -> &'static str;
    /// The variant with value `v` (inverse of [`Self::to_gpu`]), if it exists.
    fn from_gpu(v: u32) -> Option<Self>;
    /// `const <Enum>_<Variant>: u32 = Nu;` declarations.
    fn wgsl_definitions() -> String {
        Self::VARIANTS
            .iter()
            .map(|(v, n)| format!("const {}_{v}: u32 = {n}u;\n", Self::NAME))
            .collect()
    }
}
