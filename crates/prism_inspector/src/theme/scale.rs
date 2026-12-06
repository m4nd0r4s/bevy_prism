//! The scales of `docs/ux-overhaul-proposal.md` §3.8.3 and §3.8.5: type, spacing, radius,
//! elevation, motion, hit targets and the density modes.

use std::time::Duration;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

// ---- type -------------------------------------------------------------------------------------

/// A font face of the type scale.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Inter: labels and text (numbers inside text use its `tnum` feature).
    Sans,
    /// JetBrains Mono: numbers in columns, code.
    Mono,
}

/// A step of the type scale. The scale is a **short fixed list** of `(face, px, weight)`
/// combinations, because the glyph atlas costs a flat 1 MiB page per combination and old pages are
/// never freed (`docs/spikes/ux.md` (a)); a test counts them ([`TextRole::ALL`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextRole {
    /// 11 px, regular: captions, units, small badges.
    Caption,
    /// 11 px, medium: chips.
    CaptionStrong,
    /// 12 px, regular: secondary labels.
    Small,
    /// 12 px, medium: buttons, tabs.
    SmallStrong,
    /// 13 px (12 Compact, 14 Spacious), regular: text.
    Body,
    /// 13 px (follows the density), semibold: row and node titles.
    BodyStrong,
    /// 15 px, semibold: panel titles.
    Title,
    /// 18 px, semibold: headings.
    Heading,
    /// 24 px, semibold: display.
    Display,
    /// JetBrains Mono 12 px: numbers in tables.
    MonoSmall,
    /// JetBrains Mono 13 px (follows the density): numbers in fields.
    MonoBody,
}

/// What a [`TextRole`] resolves to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypeStyle {
    /// The face.
    pub face: Face,
    /// The size in logical px.
    pub px: f32,
    /// The weight: 400, 500 or 600.
    pub weight: u16,
    /// The line height in px (§3.8.3).
    pub line: f32,
}

impl TextRole {
    /// Every step of the scale.
    pub const ALL: [TextRole; 11] = [
        TextRole::Caption,
        TextRole::CaptionStrong,
        TextRole::Small,
        TextRole::SmallStrong,
        TextRole::Body,
        TextRole::BodyStrong,
        TextRole::Title,
        TextRole::Heading,
        TextRole::Display,
        TextRole::MonoSmall,
        TextRole::MonoBody,
    ];

    /// The role's face, size and weight at a density.
    pub fn style(self, density: Density) -> TypeStyle {
        let body = density.metrics().body_px;
        let (face, px, weight, line) = match self {
            TextRole::Caption => (Face::Sans, 11.0, 400, 16.0),
            TextRole::CaptionStrong => (Face::Sans, 11.0, 500, 16.0),
            TextRole::Small => (Face::Sans, 12.0, 400, 18.0),
            TextRole::SmallStrong => (Face::Sans, 12.0, 500, 18.0),
            TextRole::Body => (Face::Sans, body, 400, 20.0),
            TextRole::BodyStrong => (Face::Sans, body, 600, 20.0),
            TextRole::Title => (Face::Sans, 15.0, 600, 22.0),
            TextRole::Heading => (Face::Sans, 18.0, 600, 26.0),
            TextRole::Display => (Face::Sans, 24.0, 600, 32.0),
            TextRole::MonoSmall => (Face::Mono, 12.0, 400, 18.0),
            TextRole::MonoBody => (Face::Mono, body, 400, 20.0),
        };
        TypeStyle {
            face,
            px,
            weight,
            line,
        }
    }
}

/// The sizes the icon font is used at (an icon is drawn in a square of this many px). Each is one
/// atlas page, like a text size.
pub const ICON_SIZES: [f32; 4] = [12.0, 14.0, 16.0, 24.0];

// ---- spacing, radius ---------------------------------------------------------------------------

/// The spacing scale (a 4 px grid with half steps): `space.1..8`.
pub const SPACE: [f32; 8] = [2.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0];

/// `space.n` for `n` in 1 to 8.
///
/// # Panics
///
/// If `n` is not in `1..=8`.
pub const fn space(n: usize) -> f32 {
    SPACE[n - 1]
}

/// The radius scale.
pub mod radius {
    /// Fields and chips.
    pub const SM: f32 = 3.0;
    /// Cards and nodes.
    pub const MD: f32 = 6.0;
    /// The palette, popovers and floating panels.
    pub const LG: f32 = 10.0;
    /// A pill.
    pub const PILL: f32 = 999.0;
}

// ---- elevation ---------------------------------------------------------------------------------

/// The elevation scale of §3.8.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// Flat: no border, no shadow.
    Flat,
    /// Raised: a border only, no shadow.
    Raised,
    /// A popover: a shadow (0 8 24, 45%) and a `border.default`.
    Popover,
    /// A modal: a shadow (0 16 48, 55%) over a 40% scrim.
    Modal,
}

impl Elevation {
    /// The shadow of this level, if any: (y offset, blur) in px and the color token's name.
    pub fn shadow(self) -> Option<(f32, f32)> {
        match self {
            Elevation::Flat | Elevation::Raised => None,
            Elevation::Popover => Some((8.0, 24.0)),
            Elevation::Modal => Some((16.0, 48.0)),
        }
    }

    /// Whether this level has a border.
    pub fn bordered(self) -> bool {
        !matches!(self, Elevation::Flat)
    }
}

// ---- motion ------------------------------------------------------------------------------------

/// The motion durations of §3.8.3 (ease-out cubic everywhere).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    /// 80 ms: hover and press.
    Fast,
    /// 140 ms: popovers, toasts, drawers.
    Base,
    /// 220 ms: layout, tidy.
    Slow,
}

impl Motion {
    /// The duration, or zero with `reduce_motion` (which also turns off wire flow and inertia).
    pub fn duration(self, reduce_motion: bool) -> Duration {
        if reduce_motion {
            return Duration::ZERO;
        }
        Duration::from_millis(match self {
            Motion::Fast => 80,
            Motion::Base => 140,
            Motion::Slow => 220,
        })
    }
}

/// Ease-out cubic: `t` in 0 to 1.
pub fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// ---- density -----------------------------------------------------------------------------------

/// The density modes of §3.8.5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Density {
    /// Big monitors, many fields.
    Compact,
    /// The default.
    #[default]
    Comfortable,
    /// Laptops with a mouse that jitters, touch.
    Spacious,
}

/// The sizes a density sets. Node geometry (`NODE_W`, `ROW_H`, `HEADER_H`) is **not** here: the
/// canvas has its own zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityMetrics {
    /// A list or table row, in px.
    pub row: f32,
    /// A field's height.
    pub field: f32,
    /// The gap between siblings.
    pub gap: f32,
    /// The body font.
    pub body_px: f32,
    /// The minimum size of an interactive control (the visible control may be smaller).
    pub hit: f32,
}

impl Density {
    /// Every mode.
    pub const ALL: [Density; 3] = [Density::Compact, Density::Comfortable, Density::Spacious];

    /// The mode's sizes.
    pub const fn metrics(self) -> DensityMetrics {
        match self {
            Density::Compact => DensityMetrics {
                row: 22.0,
                field: 22.0,
                gap: 4.0,
                body_px: 12.0,
                hit: 20.0,
            },
            Density::Comfortable => DensityMetrics {
                row: 26.0,
                field: 26.0,
                gap: 6.0,
                body_px: 13.0,
                hit: 24.0,
            },
            Density::Spacious => DensityMetrics {
                row: 32.0,
                field: 32.0,
                gap: 8.0,
                body_px: 14.0,
                hit: 32.0,
            },
        }
    }

    /// The mode's name, for menus and the gallery.
    pub const fn label(self) -> &'static str {
        match self {
            Density::Compact => "Compact",
            Density::Comfortable => "Comfortable",
            Density::Spacious => "Spacious",
        }
    }
}

// ---- pillars -----------------------------------------------------------------------------------

/// The five pillars of §3.8.2: each has an accent for navigation and identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pillar {
    /// Compute, Buffers, Dependencies.
    Compute,
    /// Materials.
    Materials,
    /// VFX, Particles.
    Vfx,
    /// Nodes (the graph workspace).
    Graph,
    /// Textures, Problems, debug.
    Tools,
}

impl Pillar {
    /// Every pillar.
    pub const ALL: [Pillar; 5] = [
        Pillar::Compute,
        Pillar::Materials,
        Pillar::Vfx,
        Pillar::Graph,
        Pillar::Tools,
    ];

    /// The accent token (`prism.accent.*`).
    pub fn accent(self) -> bevy::feathers::theme::ThemeToken {
        use super::colors::token as t;
        match self {
            Pillar::Compute => t::ACCENT_COMPUTE,
            Pillar::Materials => t::ACCENT_MATERIALS,
            Pillar::Vfx => t::ACCENT_VFX,
            Pillar::Graph => t::ACCENT_GRAPH,
            Pillar::Tools => t::ACCENT_TOOLS,
        }
    }

    /// The accent at 14% (`-dim`).
    pub fn dim(self) -> bevy::feathers::theme::ThemeToken {
        use super::colors::token as t;
        match self {
            Pillar::Compute => t::ACCENT_COMPUTE_DIM,
            Pillar::Materials => t::ACCENT_MATERIALS_DIM,
            Pillar::Vfx => t::ACCENT_VFX_DIM,
            Pillar::Graph => t::ACCENT_GRAPH_DIM,
            Pillar::Tools => t::ACCENT_TOOLS_DIM,
        }
    }

    /// The accent 12% lighter (`-strong`).
    pub fn strong(self) -> bevy::feathers::theme::ThemeToken {
        use super::colors::token as t;
        match self {
            Pillar::Compute => t::ACCENT_COMPUTE_STRONG,
            Pillar::Materials => t::ACCENT_MATERIALS_STRONG,
            Pillar::Vfx => t::ACCENT_VFX_STRONG,
            Pillar::Graph => t::ACCENT_GRAPH_STRONG,
            Pillar::Tools => t::ACCENT_TOOLS_STRONG,
        }
    }

    /// The pillar's name.
    pub const fn label(self) -> &'static str {
        match self {
            Pillar::Compute => "Compute",
            Pillar::Materials => "Materials",
            Pillar::Vfx => "VFX",
            Pillar::Graph => "Graph",
            Pillar::Tools => "Tools",
        }
    }
}

/// A [`BoxShadow`] for an elevation (none for `Flat` and `Raised`).
pub fn box_shadow(level: Elevation, color: Color) -> Option<BoxShadow> {
    let (y, blur) = level.shadow()?;
    Some(BoxShadow::new(
        color,
        Val::Px(0.0),
        Val::Px(y),
        Val::Px(0.0),
        Val::Px(blur),
    ))
}
