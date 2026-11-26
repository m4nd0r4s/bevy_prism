//! Cálculo de layout WGSL em `const` e gerador de declarações WESL (spike G).
//!
//! O proc-macro só vê tokens e não sabe o tamanho de `Vec3`. Por isso toda a aritmética de
//! layout vive aqui, em `const fn`, alimentada pelos consts associados de
//! [`GpuLayout`]. O código gerado por `#[derive(GpuType)]` só faz as chamadas.
//!
//! Regras seguidas: <https://www.w3.org/TR/WGSL/#alignment-and-size> e
//! <https://www.w3.org/TR/WGSL/#address-space-layout-constraints>.

use std::borrow::Cow;

use crate::GpuLayout;

/// Categoria WGSL de um tipo host-shareable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GpuKind {
    /// `f32`, `u32`, `i32`.
    Scalar,
    /// `vecN<T>`.
    Vector,
    /// `matCxR<f32>`.
    Matrix,
    /// `array<T, N>`.
    Array,
    /// `struct`.
    Struct,
}

/// Arredonda `n` para o múltiplo de `align` seguinte (`roundUp` da spec WGSL).
pub const fn round_up(align: u64, n: u64) -> u64 {
    n.div_ceil(align) * align
}

/// Descrição de um campo usada no cálculo em `const`.
#[derive(Clone, Copy, Debug)]
pub struct FieldInfo {
    /// Bytes ocupados (`size_of`).
    pub size: u64,
    /// Tamanho natural do tipo WGSL (≠ `size` só para `Vec3A`: 12 vs 16).
    pub wgsl_size: u64,
    /// `AlignOf` WGSL (storage).
    pub align: u64,
    /// Categoria WGSL.
    pub kind: GpuKind,
    /// Pode aparecer no address space `uniform`.
    pub uniform_ok: bool,
    /// Stride do elemento, se for array (0 caso contrário).
    pub array_stride: u64,
}

impl FieldInfo {
    /// Informação de layout de `T`.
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

    /// Alinhamento efetivo no address space (em `uniform`, structs e arrays alinham a 16).
    pub const fn eff_align(&self, uniform: bool) -> u64 {
        if uniform && self.composite() {
            round_up(16, self.align)
        } else {
            self.align
        }
    }
}

/// Layout WGSL calculado de um struct (offsets dos campos reais + padding a inserir).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StructLayout<const N: usize> {
    /// Offset de cada campo.
    pub offsets: [u64; N],
    /// Bytes de padding **antes** do campo `i` (`pad_before[0] == 0`).
    pub pad_before: [u64; N],
    /// Bytes de padding depois do último campo.
    pub tail_pad: u64,
    /// `SizeOf` do struct.
    pub size: u64,
    /// `AlignOf` do struct.
    pub align: u64,
}

/// Calcula o layout WGSL de um struct com os campos dados.
///
/// `offset_i = roundUp(align_i, offset_{i-1} + size_{i-1})`; `size = roundUp(max align, fim)`.
/// Em `uniform`, o `AlignOf` de membros struct/array arredonda para 16 e o membro seguinte a um
/// struct fica a pelo menos `roundUp(16, SizeOf(S))`.
pub const fn struct_layout<const N: usize>(
    fields: [FieldInfo; N],
    uniform: bool,
) -> StructLayout<N> {
    let mut offsets = [0u64; N];
    let mut pad_before = [0u64; N];
    let mut end = 0u64;
    let mut next_min = 0u64;
    let mut align = 1u64;
    let mut i = 0;
    while i < N {
        let f = fields[i];
        let a = f.eff_align(uniform);
        let off = round_up(a, next_min);
        offsets[i] = off;
        pad_before[i] = off - end;
        end = off + f.size;
        next_min = if uniform && matches!(f.kind, GpuKind::Struct) {
            off + round_up(16, f.size)
        } else {
            end
        };
        if a > align {
            align = a;
        }
        i += 1;
    }
    let size = round_up(align, next_min);
    StructLayout {
        offsets,
        pad_before,
        tail_pad: size - end,
        size,
        align,
    }
}

/// Versão de runtime de [`struct_layout`] (número de campos conhecido só em execução, como nos
/// materiais dinâmicos do `prism_asset`): `(offsets, size, align)`, com a mesma aritmética.
pub fn struct_layout_dyn(fields: &[FieldInfo], uniform: bool) -> (Vec<u64>, u64, u64) {
    let mut offsets = Vec::with_capacity(fields.len());
    let mut next_min = 0u64;
    let mut align = 1u64;
    for f in fields {
        let a = f.eff_align(uniform);
        let off = round_up(a, next_min);
        offsets.push(off);
        let end = off + f.size;
        next_min = if uniform && matches!(f.kind, GpuKind::Struct) {
            off + round_up(16, f.size)
        } else {
            end
        };
        align = align.max(a);
    }
    (offsets, round_up(align, next_min), align)
}

/// `true` se um struct com layout `layout` (calculado para storage) também é válido, com os
/// mesmos bytes, no address space `uniform`.
pub const fn uniform_compatible<const N: usize>(
    fields: [FieldInfo; N],
    layout: &StructLayout<N>,
) -> bool {
    let u = struct_layout(fields, true);
    if u.size != layout.size {
        return false;
    }
    let mut i = 0;
    while i < N {
        if u.offsets[i] != layout.offsets[i] || (fields[i].composite() && !fields[i].uniform_ok) {
            return false;
        }
        i += 1;
    }
    true
}

// ---------------------------------------------------------------------------
// Mensagens de erro montadas em `const` (`panic!("{}", &str)` é permitido em `const`).
// ---------------------------------------------------------------------------

/// Buffer de texto montado em `const`, usado nas mensagens de erro de compilação.
pub struct ConstMsg {
    buf: [u8; 1024],
    len: usize,
}

impl ConstMsg {
    /// Mensagem vazia.
    pub const fn new() -> Self {
        ConstMsg {
            buf: [0; 1024],
            len: 0,
        }
    }

    /// Acrescenta texto.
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

    /// Acrescenta um número em decimal.
    pub const fn n(mut self, mut v: u64) -> Self {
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

    /// O texto montado.
    pub const fn as_str(&self) -> &str {
        match core::str::from_utf8(self.buf.split_at(self.len).0) {
            Ok(s) => s,
            Err(_) => "GpuType: erro de layout",
        }
    }

    /// `true` se nada foi escrito.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Default for ConstMsg {
    fn default() -> Self {
        Self::new()
    }
}

/// Compara o layout Rust real (`offset_of!`/`size_of`) com o layout WGSL. Devolve uma mensagem
/// vazia se estiver tudo certo.
#[allow(clippy::too_many_arguments)]
pub const fn check_layout<const N: usize>(
    ty: &str,
    names: [&str; N],
    fields: [FieldInfo; N],
    layout: &StructLayout<N>,
    rust_offsets: [u64; N],
    rust_field_sizes: [u64; N],
    rust_size: u64,
    rust_fields_sum: u64,
    uniform: bool,
) -> ConstMsg {
    let space = if uniform { "uniform" } else { "storage" };
    let mut i = 0;
    while i < N {
        let f = fields[i];
        if rust_field_sizes[i] != f.size {
            return ConstMsg::new()
                .s("GpuType `")
                .s(ty)
                .s("`: o tipo do campo `")
                .s(names[i])
                .s("` declara GpuLayout::SIZE = ")
                .n(f.size)
                .s(", mas size_of = ")
                .n(rust_field_sizes[i])
                .s(". O impl de GpuLayout desse tipo está errado.");
        }
        if uniform && f.composite() && !f.uniform_ok {
            return ConstMsg::new()
                .s("GpuType `")
                .s(ty)
                .s("`: campo `")
                .s(names[i])
                .s("` não é válido no address space uniform (")
                .s(if f.array_stride > 0 {
                    "array com stride de elemento "
                } else {
                    "struct que não é válido em uniform"
                })
                .n(f.array_stride)
                .s(if f.array_stride > 0 { " B; uniform exige múltiplo de 16). " } else { "). " })
                .s("Sugestões: use [UVec4; N]/[Vec4; N], marque o struct interno com uniform, ou use storage.");
        }
        if rust_offsets[i] != layout.offsets[i] {
            return ConstMsg::new()
                .s("GpuType `")
                .s(ty)
                .s("`: campo `")
                .s(names[i])
                .s("` está no offset Rust ")
                .n(rust_offsets[i])
                .s(", mas o layout WGSL (")
                .s(space)
                .s(") exige offset ")
                .n(layout.offsets[i])
                .s(" (AlignOf = ")
                .n(f.eff_align(uniform))
                .s(", SizeOf = ")
                .n(f.size)
                .s("). Sugestões: use Vec3A no lugar de Vec3, reordene os campos (vec3 seguido de escalar), ")
                .s("ou troque #[derive(GpuType)] por #[gpu_type(auto_pad)] para inserir padding.");
        }
        i += 1;
    }
    if rust_size != layout.size {
        return ConstMsg::new()
            .s("GpuType `")
            .s(ty)
            .s("`: size_of Rust = ")
            .n(rust_size)
            .s(", mas SizeOf WGSL (")
            .s(space)
            .s(") = ")
            .n(layout.size)
            .s(" (AlignOf = ")
            .n(layout.align)
            .s("); falta padding final. Use #[gpu_type(auto_pad)] ou adicione um campo de padding.");
    }
    if rust_fields_sum != rust_size {
        return ConstMsg::new()
            .s("GpuType `")
            .s(ty)
            .s("`: o layout Rust tem ")
            .n(rust_size - rust_fields_sum)
            .s(" byte(s) de padding implícito; bytemuck::Pod exige padding explícito. Use #[gpu_type(auto_pad)].");
    }
    ConstMsg::new()
}

// ---------------------------------------------------------------------------
// Geração de WESL (runtime: os nomes dos tipos são `String`).
// ---------------------------------------------------------------------------

/// Um campo para o gerador de `struct` WGSL.
pub struct WgslField {
    /// Nome do campo.
    pub name: &'static str,
    /// Tipo WGSL (`vec3<f32>`, `Boid`, ...).
    pub ty: Cow<'static, str>,
    /// Layout do tipo.
    pub info: FieldInfo,
}

/// Declaração WGSL de um struct `GpuType`, com o módulo WESL onde ele é publicado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructDef {
    /// Nome do struct.
    pub name: &'static str,
    /// Módulo WESL (`"game::boids"`), se houver.
    pub module: Option<&'static str>,
    /// Declaração `struct Nome { .. }`.
    pub source: String,
}

/// Gera `struct Nome { .. }` com `@align`/`@size` só onde o layout natural WGSL diverge do
/// layout alvo (`offsets`, `size`).
pub fn struct_decl(
    name: &str,
    fields: &[WgslField],
    offsets: &[u64],
    size: u64,
    uniform: bool,
) -> String {
    use std::fmt::Write;
    let n = fields.len();
    let mut size_attr: Vec<Option<u64>> = vec![None; n];
    let mut align_attr: Vec<Option<u64>> = vec![None; n];
    let mut natural_end = 0u64;
    let mut max_align = 1u64;
    for (i, f) in fields.iter().enumerate() {
        let mut a = f.info.align;
        if uniform && f.info.composite() && a < 16 {
            align_attr[i] = Some(16);
            a = 16;
        }
        max_align = max_align.max(a);
        let nat_off = round_up(a, natural_end);
        if nat_off != offsets[i] {
            assert!(
                i > 0 && offsets[i] > nat_off,
                "layout alvo inatingível em WGSL"
            );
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
            let _ = write!(s, "@align({a}) ");
        }
        if let Some(z) = size_attr[i] {
            let _ = write!(s, "@size({z}) ");
        }
        let _ = writeln!(s, "{}: {},  // offset {}", f.name, f.ty, offsets[i]);
    }
    let _ = writeln!(s, "}}  // size {size}");
    s
}

#[cfg(test)]
mod dyn_tests {
    use super::*;
    use bevy::math::{Vec2, Vec3, Vec4};

    #[test]
    fn dyn_layout_matches_const_layout() {
        let fields = [
            FieldInfo::of::<Vec4>(),
            FieldInfo::of::<f32>(),
            FieldInfo::of::<Vec3>(),
            FieldInfo::of::<Vec2>(),
            FieldInfo::of::<u32>(),
        ];
        for uniform in [false, true] {
            let c = struct_layout(fields, uniform);
            let (offsets, size, align) = struct_layout_dyn(&fields, uniform);
            assert_eq!(offsets, c.offsets.to_vec());
            assert_eq!((size, align), (c.size, c.align));
        }
    }
}
