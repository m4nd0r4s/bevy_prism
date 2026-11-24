//! Spike G — runtime de `GpuType`: trait `GpuLayout`, cálculo de layout WGSL em `const`,
//! mensagens de erro em tempo de compilação e gerador de WESL.
//!
//! O proc-macro (`spike_g_gputype_derive`) só vê tokens; não sabe o tamanho de `Vec3`.
//! Por isso toda a aritmética de layout vive aqui, em `const fn`, alimentada pelos
//! consts associados de `GpuLayout`. O macro só gera as chamadas.

extern crate self as spike_g_gputype;

pub use spike_g_gputype_derive::{GpuType, gpu_type};

#[doc(hidden)]
pub mod __private {
    pub use bytemuck;
    pub use core;
}

use bevy::color::LinearRgba;
use bevy::math::{IVec2, IVec3, IVec4, Mat3A, Mat4, UVec2, UVec3, UVec4, Vec2, Vec3, Vec3A, Vec4};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GpuKind {
    Scalar,
    Vector,
    Matrix,
    Array,
    Struct,
}

/// Layout WGSL de um tipo host-shareable.
///
/// # Safety
/// `SIZE` tem de ser igual a `size_of::<Self>()` e `align_of::<Self>() <= ALIGN`
/// (verificado por asserts em `const` nos impls deste crate e nos gerados pelo derive).
#[diagnostic::on_unimplemented(
    message = "`{Self}` não implementa GpuLayout (não tem layout WGSL conhecido)",
    note = "suportados: f32/u32/i32, Vec2/Vec3/Vec4, Vec3A, UVec*/IVec*, Mat3A, Mat4, LinearRgba, [T; N] e structs com #[derive(GpuType)]",
    note = "glam::Mat3 tem 36 bytes (3×Vec3 compactos) mas mat3x3<f32> em WGSL tem 48 (colunas com stride 16): use Mat3A"
)]
pub unsafe trait GpuLayout: bytemuck::Pod {
    /// Bytes ocupados no layout (= `size_of::<Self>()`).
    const SIZE: usize;
    /// Tamanho natural do tipo WGSL correspondente (≠ SIZE só p/ Vec3A: 16 vs 12).
    const WGSL_SIZE: usize;
    /// Alinhamento WGSL (`AlignOf`).
    const ALIGN: usize;
    const KIND: GpuKind;
    /// Pode aparecer no address space `uniform` (stride de array múltiplo de 16, structs validados).
    const UNIFORM_OK: bool;
    /// Stride do elemento se for array (0 caso contrário).
    const ARRAY_STRIDE: usize = 0;
    fn wgsl_type() -> String;
    /// Junta as declarações `struct` necessárias (dependências primeiro), sem duplicar.
    fn collect_structs(_out: &mut Vec<(String, String)>) {}
}

pub const fn round_up(align: usize, n: usize) -> usize {
    n.div_ceil(align) * align
}

macro_rules! prim {
    ($t:ty, $size:expr, $wsize:expr, $align:expr, $kind:ident, $name:expr) => {
        unsafe impl GpuLayout for $t {
            const SIZE: usize = $size;
            const WGSL_SIZE: usize = $wsize;
            const ALIGN: usize = $align;
            const KIND: GpuKind = GpuKind::$kind;
            const UNIFORM_OK: bool = true;
            fn wgsl_type() -> String {
                $name.into()
            }
        }
        const _: () = {
            assert!(core::mem::size_of::<$t>() == $size, concat!("size_of::<", stringify!($t), "> != SIZE"));
            assert!(core::mem::align_of::<$t>() <= $align, concat!("align_of::<", stringify!($t), "> > ALIGN WGSL"));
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
prim!(Mat3A, 48, 48, 16, Matrix, "mat3x3<f32>");
prim!(Mat4, 64, 64, 16, Matrix, "mat4x4<f32>");
prim!(LinearRgba, 16, 16, 16, Vector, "vec4<f32>");

unsafe impl<T: GpuLayout, const N: usize> GpuLayout for [T; N]
where
    [T; N]: bytemuck::Pod,
{
    const SIZE: usize = {
        let stride = round_up(T::ALIGN, T::SIZE);
        assert!(
            core::mem::size_of::<T>() == stride,
            "GpuType: [T; N] com stride Rust (size_of::<T>()) diferente do stride WGSL roundUp(AlignOf(T), SizeOf(T)). \
             Ex.: [Vec3; N] tem stride 12 em Rust e 16 em WGSL. Use [Vec3A; N] ou [Vec4; N]."
        );
        N * stride
    };
    const WGSL_SIZE: usize = Self::SIZE;
    const ALIGN: usize = T::ALIGN;
    const KIND: GpuKind = GpuKind::Array;
    const UNIFORM_OK: bool = T::UNIFORM_OK && round_up(T::ALIGN, T::SIZE) % 16 == 0;
    const ARRAY_STRIDE: usize = round_up(T::ALIGN, T::SIZE);
    fn wgsl_type() -> String {
        format!("array<{}, {}>", T::wgsl_type(), N)
    }
    fn collect_structs(out: &mut Vec<(String, String)>) {
        T::collect_structs(out)
    }
}

/// Descrição de um campo usada no cálculo em `const`.
#[derive(Clone, Copy, Debug)]
pub struct FieldInfo {
    pub size: usize,
    pub wgsl_size: usize,
    pub align: usize,
    pub kind: GpuKind,
    pub uniform_ok: bool,
    pub array_stride: usize,
}

impl FieldInfo {
    pub const fn of<T: GpuLayout>() -> Self {
        FieldInfo {
            size: T::SIZE,
            wgsl_size: T::WGSL_SIZE,
            align: T::ALIGN,
            kind: T::KIND,
            uniform_ok: T::UNIFORM_OK,
            array_stride: T::ARRAY_STRIDE,
        }
    }
    const fn composite(&self) -> bool {
        matches!(self.kind, GpuKind::Array | GpuKind::Struct)
    }
    /// Alinhamento efetivo no address space (uniform arredonda structs/arrays para 16).
    pub const fn eff_align(&self, uniform: bool) -> usize {
        if uniform && self.composite() { round_up(16, self.align) } else { self.align }
    }
}

/// Layout WGSL calculado (offsets dos campos reais + padding a inserir).
#[derive(Clone, Copy, Debug)]
pub struct StructLayout<const N: usize> {
    pub offsets: [usize; N],
    /// bytes de padding ANTES do campo i (pad_before[0] == 0).
    pub pad_before: [usize; N],
    pub tail_pad: usize,
    pub size: usize,
    pub align: usize,
}

/// Regras WGSL (https://www.w3.org/TR/WGSL/#alignment-and-size):
/// offset_i = roundUp(align_i, offset_{i-1} + size_{i-1}); size = roundUp(max align, fim).
/// Em `uniform`: AlignOf de struct/array membro arredonda p/ 16, e o membro seguinte a um
/// struct fica a ≥ roundUp(16, SizeOf(S)).
pub const fn struct_layout<const N: usize>(fields: [FieldInfo; N], uniform: bool) -> StructLayout<N> {
    let mut offsets = [0usize; N];
    let mut pad_before = [0usize; N];
    let mut end = 0usize; // fim real (bytes ocupados) do campo anterior
    let mut next_min = 0usize; // offset mínimo do próximo campo
    let mut align = 1usize;
    let mut i = 0;
    while i < N {
        let f = fields[i];
        let a = f.eff_align(uniform);
        let off = round_up(a, next_min);
        offsets[i] = off;
        pad_before[i] = off - end;
        end = off + f.size;
        next_min = if uniform && matches!(f.kind, GpuKind::Struct) { off + round_up(16, f.size) } else { end };
        if a > align {
            align = a;
        }
        i += 1;
    }
    let size = round_up(align, next_min);
    StructLayout { offsets, pad_before, tail_pad: size - end, size, align }
}

// ---------------------------------------------------------------------------
// Mensagens de erro em const (panic!("{}", &str) é permitido em const).
// ---------------------------------------------------------------------------

pub struct ConstMsg {
    buf: [u8; 1024],
    len: usize,
}

impl ConstMsg {
    pub const fn new() -> Self {
        ConstMsg { buf: [0; 1024], len: 0 }
    }
    pub const fn s(mut self, s: &str) -> Self {
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() && self.len < self.buf.len() {
            self.buf[self.len] = b[i];
            self.len += 1;
            i += 1;
        }
        self
    }
    pub const fn n(mut self, mut v: usize) -> Self {
        let mut tmp = [0u8; 20];
        let mut k = 0;
        if v == 0 {
            tmp[0] = b'0';
            k = 1;
        }
        while v > 0 {
            tmp[k] = b'0' + (v % 10) as u8;
            v /= 10;
            k += 1;
        }
        while k > 0 && self.len < self.buf.len() {
            k -= 1;
            self.buf[self.len] = tmp[k];
            self.len += 1;
        }
        self
    }
    pub const fn as_str(&self) -> &str {
        match core::str::from_utf8(self.buf.split_at(self.len).0) {
            Ok(s) => s,
            Err(_) => "GpuType: erro de layout",
        }
    }
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Default for ConstMsg {
    fn default() -> Self {
        Self::new()
    }
}

/// Compara o layout Rust real (offset_of!/size_of) com o layout WGSL. Devolve mensagem vazia se OK.
#[allow(clippy::too_many_arguments)]
pub const fn check_layout<const N: usize>(
    ty: &str,
    names: [&str; N],
    fields: [FieldInfo; N],
    layout: &StructLayout<N>,
    rust_offsets: [usize; N],
    rust_size: usize,
    rust_fields_sum: usize,
    uniform: bool,
) -> ConstMsg {
    let space = if uniform { "uniform" } else { "storage" };
    let mut i = 0;
    while i < N {
        let f = fields[i];
        if uniform && f.composite() && !f.uniform_ok {
            return ConstMsg::new()
                .s("GpuType `").s(ty).s("`: campo `").s(names[i])
                .s("` não é válido no address space uniform (")
                .s(if f.array_stride > 0 { "array com stride de elemento " } else { "struct não marcado #[gpu(uniform)]" })
                .n(f.array_stride)
                .s(if f.array_stride > 0 { " B; uniform exige múltiplo de 16). " } else { "). " })
                .s("Sugestões: use [UVec4; N]/[Vec4; N], marque o struct interno com uniform, ou use storage.");
        }
        if rust_offsets[i] != layout.offsets[i] {
            return ConstMsg::new()
                .s("GpuType `").s(ty).s("`: campo `").s(names[i]).s("` está no offset Rust ")
                .n(rust_offsets[i]).s(", mas o layout WGSL (").s(space).s(") exige offset ")
                .n(layout.offsets[i]).s(" (AlignOf = ").n(f.eff_align(uniform)).s(", SizeOf = ").n(f.size)
                .s("). Sugestões: use Vec3A no lugar de Vec3, reordene os campos (vec3 seguido de escalar), ")
                .s("ou troque #[derive(GpuType)] por #[gpu_type(auto_pad)] para inserir padding.");
        }
        i += 1;
    }
    if rust_size != layout.size {
        return ConstMsg::new()
            .s("GpuType `").s(ty).s("`: size_of Rust = ").n(rust_size).s(", mas SizeOf WGSL (").s(space)
            .s(") = ").n(layout.size).s(" (AlignOf = ").n(layout.align)
            .s("); falta padding final. Use #[gpu_type(auto_pad)] ou adicione um campo de padding.");
    }
    if rust_fields_sum != rust_size {
        return ConstMsg::new()
            .s("GpuType `").s(ty).s("`: o layout Rust tem ").n(rust_size - rust_fields_sum)
            .s(" byte(s) de padding implícito — bytemuck::Pod exige padding explícito. Use #[gpu_type(auto_pad)].");
    }
    ConstMsg::new()
}

// ---------------------------------------------------------------------------
// Geração de WESL (runtime: nomes de tipos são String).
// ---------------------------------------------------------------------------

pub struct WgslField {
    pub name: &'static str,
    pub ty: String,
    pub info: FieldInfo,
}

/// Gera `struct Nome { ... }` com `@align`/`@size` só onde o layout natural WGSL diverge do alvo.
pub fn struct_decl(name: &str, fields: &[WgslField], offsets: &[usize], size: usize, uniform: bool) -> String {
    let n = fields.len();
    let mut size_attr: Vec<Option<usize>> = vec![None; n];
    let mut align_attr: Vec<Option<usize>> = vec![None; n];
    let mut natural_end = 0usize;
    let mut max_align = 1usize;
    for (i, f) in fields.iter().enumerate() {
        let mut a = f.info.align;
        if uniform && f.info.composite() && a < 16 {
            align_attr[i] = Some(16);
            a = 16;
        }
        max_align = max_align.max(a);
        let nat_off = round_up(a, natural_end);
        if nat_off != offsets[i] {
            assert!(i > 0 && offsets[i] > nat_off, "layout alvo inatingível em WGSL");
            size_attr[i - 1] = Some(offsets[i] - offsets[i - 1]);
        }
        natural_end = offsets[i] + f.info.wgsl_size;
    }
    if n > 0 && round_up(max_align, natural_end) != size {
        size_attr[n - 1] = Some(size - offsets[n - 1]);
    }
    let mut s = format!("struct {name} {{\n");
    for (i, f) in fields.iter().enumerate() {
        s.push_str("    ");
        if let Some(a) = align_attr[i] {
            s.push_str(&format!("@align({a}) "));
        }
        if let Some(z) = size_attr[i] {
            s.push_str(&format!("@size({z}) "));
        }
        s.push_str(&format!("{}: {},  // offset {}\n", f.name, f.ty, offsets[i]));
    }
    s.push_str(&format!("}}  // size {size}\n"));
    s
}

/// Módulo WESL completo (structs dependentes primeiro).
pub fn wesl_module_of<T: GpuLayout>() -> String {
    let mut out = Vec::new();
    T::collect_structs(&mut out);
    out.into_iter().map(|(_, d)| d).collect::<Vec<_>>().join("\n")
}
