//! Traits `GpuLayout` e `GpuType` e os impls para os tipos básicos (escalares, glam, cores).

use std::borrow::Cow;

use bevy::color::LinearRgba;
use bevy::math::{
    IVec2, IVec3, IVec4, Mat2, Mat3A, Mat4, UVec2, UVec3, UVec4, Vec2, Vec3, Vec3A, Vec4,
};

use crate::layout::{GpuKind, StructDef, round_up};

/// Layout WGSL de um tipo host-shareable.
///
/// Implementado para `f32`/`u32`/`i32`, `Vec2`/`Vec3`/`Vec4`, `Vec3A`, `UVec*`/`IVec*`, `Mat2`,
/// `Mat3A`, `Mat4`, `LinearRgba` (como `vec4<f32>`), `[T; N]` e para structs com
/// `#[derive(GpuType)]`/`#[gpu_type]`.
///
/// Os consts escondidos (`WGSL_SIZE`, `KIND`, ...) alimentam o cálculo de layout em `const` do
/// derive; não é preciso implementá-los à mão fora deste crate.
#[diagnostic::on_unimplemented(
    message = "`{Self}` não implementa GpuLayout (não tem layout WGSL conhecido)",
    note = "suportados: f32/u32/i32, Vec2/Vec3/Vec4, Vec3A, UVec*/IVec*, Mat2, Mat3A, Mat4, LinearRgba, [T; N] e structs com #[derive(GpuType)]",
    note = "glam::Mat3 tem 36 bytes (3×Vec3 compactos) mas mat3x3<f32> em WGSL tem 48 (colunas com stride 16): use Mat3A"
)]
pub trait GpuLayout: bytemuck::Pod + 'static {
    /// Bytes ocupados (`== size_of::<Self>()`, verificado em `const`).
    const SIZE: u64;
    /// `AlignOf` WGSL no address space `storage`.
    const ALIGN: u64;
    /// `AlignOf` WGSL quando o tipo é membro de um struct em `uniform` (16 para structs/arrays).
    const UNIFORM_ALIGN: u64;
    /// Nome do tipo em WGSL (`"vec3<f32>"`, `"array<Boid, 4>"`, `"Boid"`).
    fn wgsl_type() -> Cow<'static, str>;

    #[doc(hidden)]
    const WGSL_SIZE: u64 = Self::SIZE;
    #[doc(hidden)]
    const KIND: GpuKind;
    #[doc(hidden)]
    const UNIFORM_OK: bool;
    #[doc(hidden)]
    const ARRAY_STRIDE: u64 = 0;
    /// Junta as declarações `struct` de que o tipo depende (dependências primeiro, sem duplicar).
    #[doc(hidden)]
    fn collect_structs(_out: &mut Vec<StructDef>) {}
}

/// Tipo que pode ir para um buffer de GPU tal como está na memória (layout Rust == layout WGSL).
///
/// Implementado por `#[derive(GpuType)]`/`#[gpu_type(..)]` e, sem módulo, pelos tipos básicos
/// (`u32`, `Vec4`, ...) e arrays deles.
///
/// # Safety
///
/// O layout `#[repr(C)]` do tipo tem de ser idêntico ao layout WGSL descrito por [`GpuLayout`]
/// (offsets, tamanho e ausência de padding implícito). O derive verifica isso em `const`.
pub unsafe trait GpuType: GpuLayout + bytemuck::Pod + Send + Sync {
    /// Módulo WESL onde o tipo é publicado (ex.: `Some("game::boids")`), se houver.
    const MODULE: Option<&'static str>;

    /// Declarações WGSL dos structs (dependências primeiro, sem duplicados).
    fn wgsl_definitions() -> String {
        let mut out = Vec::new();
        Self::collect_structs(&mut out);
        out.into_iter()
            .map(|d| d.source)
            .collect::<Vec<_>>()
            .join("\n")
    }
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
        // SAFETY: tamanho e alinhamento conferidos em `const` logo abaixo.
        unsafe impl GpuType for $t {
            const MODULE: Option<&'static str> = None;
        }
        const _: () = {
            assert!(
                core::mem::size_of::<$t>() as u64 == $size,
                concat!("size_of::<", stringify!($t), "> != SIZE")
            );
            // `Mat2` é a exceção: em glam com SIMD tem align 16 (WGSL: 8). Isso não afeta a
            // soundness: um offset diferente num struct é apanhado por `check_layout`.
            assert!(
                core::mem::align_of::<$t>() as u64 <= $align || $size == 16 && $align == 8,
                concat!("align_of::<", stringify!($t), "> > ALIGN WGSL")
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
            "GpuType: [T; N] com stride Rust (size_of::<T>()) diferente do stride WGSL \
             roundUp(AlignOf(T), SizeOf(T)). Ex.: [Vec3; N] tem stride 12 em Rust e 16 em WGSL. \
             Use [Vec3A; N] ou [Vec4; N]."
        );
        assert!(N > 0, "GpuType: arrays de tamanho 0 não existem em WGSL");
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

// SAFETY: o layout de `[T; N]` é verificado no const `SIZE` (stride Rust == stride WGSL).
unsafe impl<T: GpuType, const N: usize> GpuType for [T; N]
where
    [T; N]: bytemuck::Pod,
{
    const MODULE: Option<&'static str> = T::MODULE;
}

/// Enum sem campos `#[repr(u32)]` com `#[derive(GpuType)]`: vira constantes `u32` no WESL
/// (proposta §5.1).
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
/// Um enum não é `Pod` (nem todo `u32` é um discriminante válido), então não pode ser campo de
/// um `GpuType`: guarde `u32` no struct e use [`GpuEnum::to_gpu`]/`u32::from`. Publique as
/// constantes com `app.register_gpu_enum::<E>()`. O enum também pode ser um `#[variant]` de um
/// kernel (via `prism_shader::ShaderDefSource`).
pub trait GpuEnum: Copy + Send + Sync + 'static {
    /// Módulo WESL onde as constantes são publicadas.
    const MODULE: Option<&'static str>;
    /// Nome do enum.
    const NAME: &'static str;
    /// `(variante, valor)` na ordem de declaração.
    const VARIANTS: &'static [(&'static str, u32)];
    /// Valor `u32` da variante.
    fn to_gpu(self) -> u32;
    /// Nome da variante.
    fn variant_name(self) -> &'static str;
    /// A variante com o valor `v` (inverso de [`Self::to_gpu`]), se existir.
    fn from_gpu(v: u32) -> Option<Self>;
    /// Declarações `const <Enum>_<Variante>: u32 = Nu;`.
    fn wgsl_definitions() -> String {
        Self::VARIANTS
            .iter()
            .map(|(v, n)| format!("const {}_{v}: u32 = {n}u;\n", Self::NAME))
            .collect()
    }
}
