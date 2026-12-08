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

/// One entry of a mode's legend: how to read a color of the view.
#[derive(Clone, Debug, PartialEq)]
pub enum LegendKey {
    /// A ramp: colors (linear RGB, as the shader writes them) at positions `0..=1`, with labels at
    /// some positions.
    Ramp {
        /// `(position, linear rgb)`, in order.
        stops: Vec<(f32, [f32; 3])>,
        /// `(position, text)`.
        ticks: Vec<(f32, String)>,
    },
    /// A color and what it means.
    Swatch {
        /// Linear RGB.
        color: [f32; 3],
        /// What it says.
        label: &'static str,
    },
}

/// What the view of a mode means (`docs/ux-overhaul-proposal.md` §5.8): the sentence under its
/// name and the key to its colors.
#[derive(Clone, Debug, PartialEq)]
pub struct Legend {
    /// The mode's title (`Base color`).
    pub title: &'static str,
    /// What each pixel shows.
    pub summary: &'static str,
    /// The key: ramps and swatches, top to bottom.
    pub keys: Vec<LegendKey>,
}

/// The "jet" ramp the Complexity mode draws with (`heat` in `debug_surface.wesl`), `t` in `0..=1`.
pub fn heat(t: f32) -> [f32; 3] {
    let x = t.clamp(0.0, 1.0);
    [
        (1.5 - (4.0 * x - 3.0).abs()).clamp(0.0, 1.0),
        (1.5 - (4.0 * x - 2.0).abs()).clamp(0.0, 1.0),
        (1.5 - (4.0 * x - 1.0).abs()).clamp(0.0, 1.0),
    ]
}

fn gray_ramp(ticks: &[(f32, &str)]) -> LegendKey {
    LegendKey::Ramp {
        stops: vec![(0.0, [0.0; 3]), (1.0, [1.0; 3])],
        ticks: ticks.iter().map(|(p, t)| (*p, (*t).to_string())).collect(),
    }
}

impl DebugView {
    /// The name shown to people (`Base color`; [`name`](Self::name) is the one in logs).
    pub fn title(self) -> &'static str {
        match self {
            Self::Lit => "Lit",
            Self::BaseColor => "Base color",
            Self::Normal => "Normals",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
            Self::Occlusion => "Occlusion",
            Self::Emissive => "Emissive",
            Self::Alpha => "Alpha",
            Self::MaterialId => "Material id",
            Self::VariantId => "Variant id",
            Self::Overdraw => "Overdraw",
            Self::NanInf => "NaN and Inf",
            Self::Complexity => "Complexity",
        }
    }

    /// The legend of the mode: what a color means. `Lit` has none (the scene as it is drawn).
    pub fn legend(self) -> Option<Legend> {
        let (summary, keys) = match self {
            Self::Lit => return None,
            Self::BaseColor => (
                "Surface.base_color, unlit",
                vec![LegendKey::Swatch {
                    color: [0.5, 0.5, 0.5],
                    label: "the albedo, before light",
                }],
            ),
            Self::Normal => (
                "world normal as color: N * 0.5 + 0.5",
                vec![
                    LegendKey::Swatch {
                        color: [1.0, 0.5, 0.5],
                        label: "+X faces right",
                    },
                    LegendKey::Swatch {
                        color: [0.5, 1.0, 0.5],
                        label: "+Y faces up",
                    },
                    LegendKey::Swatch {
                        color: [0.5, 0.5, 1.0],
                        label: "+Z faces the viewer",
                    },
                ],
            ),
            Self::Roughness => (
                "Surface.roughness",
                vec![gray_ramp(&[(0.0, "0 mirror"), (1.0, "1 chalk")])],
            ),
            Self::Metallic => (
                "Surface.metallic",
                vec![gray_ramp(&[(0.0, "0 dielectric"), (1.0, "1 metal")])],
            ),
            Self::Occlusion => (
                "Surface.occlusion",
                vec![gray_ramp(&[(0.0, "0 occluded"), (1.0, "1 open")])],
            ),
            Self::Emissive => (
                "Surface.emissive, as is",
                vec![LegendKey::Swatch {
                    color: [0.0, 0.0, 0.0],
                    label: "black: no emission",
                }],
            ),
            Self::Alpha => (
                "Surface.alpha",
                vec![gray_ramp(&[(0.0, "0 clear"), (1.0, "1 opaque")])],
            ),
            Self::MaterialId => (
                "a color per material: the same color is the same material",
                vec![LegendKey::Swatch {
                    color: [0.6, 0.45, 0.8],
                    label: "click a pixel for the material's name",
                }],
            ),
            Self::VariantId => (
                "a color per variant (the pipeline key) of a material",
                vec![LegendKey::Swatch {
                    color: [0.45, 0.7, 0.6],
                    label: "two colors on one material: two variants",
                }],
            ),
            Self::Overdraw => (
                "fragments drawn on a pixel, 0.1 each, no depth test",
                vec![gray_ramp(&[
                    (0.0, "0"),
                    (0.3, "3"),
                    (0.6, "6"),
                    (1.0, "10 or more"),
                ])],
            ),
            Self::NanInf => (
                "where the Surface, the lit color or the output has NaN or Inf",
                vec![
                    LegendKey::Swatch {
                        color: [1.0, 0.0, 1.0],
                        label: "NaN or Inf",
                    },
                    LegendKey::Swatch {
                        color: [0.18, 0.18, 0.18],
                        label: "finite",
                    },
                ],
            ),
            Self::Complexity => (
                "size of the variant's composed fragment WGSL, log2 scale",
                vec![
                    LegendKey::Ramp {
                        stops: (0..=8)
                            .map(|i| (i as f32 / 8.0, heat(i as f32 / 8.0)))
                            .collect(),
                        ticks: vec![
                            (0.0, "32 KB".into()),
                            (1.0 / 3.0, "64".into()),
                            (2.0 / 3.0, "128".into()),
                            (1.0, "256 KB".into()),
                        ],
                    },
                    LegendKey::Swatch {
                        color: [0.08, 0.08, 0.08],
                        label: "not measured yet",
                    },
                ],
            ),
        };
        Some(Legend {
            title: self.title(),
            summary,
            keys,
        })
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

    /// Every mode but Lit has a legend with a title, a sentence and a key, and the ramps are in
    /// order; the heat ramp is the shader's jet ramp.
    #[test]
    fn every_mode_has_a_legend() {
        assert_eq!(DebugView::Lit.legend(), None);
        for v in DebugView::ALL.into_iter().skip(1) {
            let l = v.legend().unwrap_or_else(|| panic!("{v:?} has no legend"));
            assert_eq!(l.title, v.title());
            assert!(!l.summary.is_empty() && !l.keys.is_empty(), "{v:?}");
            for k in &l.keys {
                if let LegendKey::Ramp { stops, ticks } = k {
                    assert!(stops.windows(2).all(|w| w[0].0 < w[1].0), "{v:?}");
                    assert!(ticks.iter().all(|(p, _)| (0.0..=1.0).contains(p)));
                }
            }
        }
        // Blue at the bottom, red at the top, as the WGSL ramp.
        assert_eq!(heat(0.0), [0.0, 0.0, 0.5]);
        assert_eq!(heat(1.0), [0.5, 0.0, 0.0]);
        assert_eq!(heat(0.5), [0.5, 1.0, 0.5]);
        assert_eq!(heat(0.25)[2], 1.0);
    }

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
