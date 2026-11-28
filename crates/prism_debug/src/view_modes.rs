//! Modos de visualização e detector de NaN/Inf (`docs/phase-4-design.md` §4.5).

use bevy::math::UVec2;

/// Modo de visualização dos materiais Prism (`PRISM_DEBUG_VIEW`). Os materiais que não são do
/// Prism desenham normal. Profundidade, normais da view e motion vectors são do
/// `RenderDebugOverlay` do `bevy_dev_tools` (B14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DebugView {
    /// Normal (iluminado).
    #[default]
    Lit = 0,
    /// `Surface.base_color`, sem luz.
    BaseColor = 1,
    /// Normal final (mundo), `N * 0.5 + 0.5`.
    Normal = 2,
    /// `Surface.roughness`.
    Roughness = 3,
    /// `Surface.metallic`.
    Metallic = 4,
    /// `Surface.occlusion`.
    Occlusion = 5,
    /// `Surface.emissive`.
    Emissive = 6,
    /// `Surface.alpha`.
    Alpha = 7,
    /// Cor por hash do id do material.
    MaterialId = 8,
    /// Cor por hash da chave de variante.
    VariantId = 9,
    /// Aditivo, 0,1 por fragmento, sem teste de profundidade.
    Overdraw = 10,
    /// Magenta onde o `Surface`, a cor iluminada ou a saída tem NaN/Inf; o resto cinza.
    NanInf = 11,
    /// Cor pelo tamanho do WGSL composto do fragment do main pass da variante (azul ≤ 32 KB,
    /// vermelho ≥ 256 KB, escala log2); cinza escuro enquanto o tamanho não foi medido
    /// ([`crate::complexity`]).
    Complexity = 12,
}

impl DebugView {
    /// Todos os modos, na ordem do `F5`.
    pub const ALL: [Self; 13] = [
        Self::Lit,
        Self::BaseColor,
        Self::Normal,
        Self::Roughness,
        Self::Metallic,
        Self::Occlusion,
        Self::Emissive,
        Self::Alpha,
        Self::MaterialId,
        Self::VariantId,
        Self::Overdraw,
        Self::NanInf,
        Self::Complexity,
    ];

    /// O modo de número `n` (`None` fora da tabela).
    pub fn from_u8(n: u8) -> Option<Self> {
        Self::ALL.get(n as usize).copied()
    }

    /// O próximo modo (cíclico).
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    /// Nome curto (log/inspector).
    pub fn name(self) -> &'static str {
        match self {
            Self::Lit => "lit",
            Self::BaseColor => "base_color",
            Self::Normal => "normal",
            Self::Roughness => "roughness",
            Self::Metallic => "metallic",
            Self::Occlusion => "occlusion",
            Self::Emissive => "emissive",
            Self::Alpha => "alpha",
            Self::MaterialId => "material_id",
            Self::VariantId => "variant_id",
            Self::Overdraw => "overdraw",
            Self::NanInf => "nan_inf",
            Self::Complexity => "complexity",
        }
    }
}

/// Resultado do detector de NaN/Inf num frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NanReport {
    /// Frame do main world que pediu a leitura.
    pub frame: u32,
    /// Fragmentos de materiais Prism com NaN/Inf no `Surface`, na cor iluminada ou na saída
    /// (com sobreposição, um pixel pode contar mais de uma vez).
    pub count: u32,
    /// O primeiro pixel (menor y, depois menor x).
    pub first: Option<UVec2>,
}

impl NanReport {
    /// Decodifica `nan_count`/`nan_first` do cabeçalho.
    pub fn from_words(frame: u32, count: u32, first: u32) -> Self {
        Self {
            frame,
            count,
            first: (count > 0 && first != u32::MAX)
                .then(|| UVec2::new(first & 0xffff, first >> 16)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cycle_and_decode() {
        assert_eq!(DebugView::NanInf.next(), DebugView::Complexity);
        assert_eq!(DebugView::Complexity.next(), DebugView::Lit);
        assert_eq!(DebugView::from_u8(3), Some(DebugView::Roughness));
        assert_eq!(DebugView::from_u8(12), Some(DebugView::Complexity));
        assert_eq!(DebugView::from_u8(13), None);
        let r = NanReport::from_words(7, 3, (5 << 16) | 9);
        assert_eq!(r.first, Some(UVec2::new(9, 5)));
        assert_eq!(NanReport::from_words(7, 0, u32::MAX).first, None);
    }
}
