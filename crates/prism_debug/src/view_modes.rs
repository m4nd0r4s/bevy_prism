//! Visualization modes and the NaN/Inf detector (`docs/phase-4-design.md` §4.5).

use bevy::math::UVec2;

/// Visualization mode of Prism materials (`PRISM_DEBUG_VIEW`). Non-Prism materials draw
/// normally. Depth, view normals and motion vectors come from `bevy_dev_tools`'
/// `RenderDebugOverlay` (B14).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DebugView {
    /// Normal (lit).
    #[default]
    Lit = 0,
    /// `Surface.base_color`, unlit.
    BaseColor = 1,
    /// Final normal (world), `N * 0.5 + 0.5`.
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
    /// Color by hash of the material id.
    MaterialId = 8,
    /// Color by hash of the variant key.
    VariantId = 9,
    /// Additive, 0.1 per fragment, no depth test.
    Overdraw = 10,
    /// Magenta where the `Surface`, the lit color or the output has NaN/Inf; gray elsewhere.
    NanInf = 11,
    /// Color by the size of the variant's composed main-pass fragment WGSL (blue ≤ 32 KB,
    /// red ≥ 256 KB, log2 scale); dark gray while the size has not been measured
    /// ([`crate::complexity`]).
    Complexity = 12,
}

impl DebugView {
    /// All modes, in `F5` order.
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

    /// The mode with number `n` (`None` outside the table).
    pub fn from_u8(n: u8) -> Option<Self> {
        Self::ALL.get(n as usize).copied()
    }

    /// The next mode (cyclic).
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    /// Short name (log/inspector).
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

/// Result of the NaN/Inf detector in one frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NanReport {
    /// Main-world frame that requested the readback.
    pub frame: u32,
    /// Fragments of Prism materials with NaN/Inf in the `Surface`, the lit color or the output
    /// (with overlap, a pixel can count more than once).
    pub count: u32,
    /// The first pixel (lowest y, then lowest x).
    pub first: Option<UVec2>,
}

impl NanReport {
    /// Decodes `nan_count`/`nan_first` from the header.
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
