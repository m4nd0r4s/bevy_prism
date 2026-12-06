//! WCAG contrast of token pairs (`docs/ux-overhaul-proposal.md` §3.8.2 and §7.2): relative
//! luminance on sRGB, a translucent color composited over its background first.

use bevy::color::Srgba;
use bevy::prelude::Color;

/// The WCAG relative luminance of an opaque sRGB color.
pub fn relative_luminance(c: Srgba) -> f32 {
    let lin = |v: f32| {
        if v <= 0.039_28 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.red) + 0.7152 * lin(c.green) + 0.0722 * lin(c.blue)
}

/// `fg` (composited over `bg` if translucent) against `bg`: the WCAG contrast ratio, 1 to 21.
pub fn contrast_ratio(fg: Color, bg: Color) -> f32 {
    let bg = Srgba::from(bg);
    let fg = Srgba::from(fg);
    let a = fg.alpha;
    let over = Srgba::rgb(
        fg.red * a + bg.red * (1.0 - a),
        fg.green * a + bg.green * (1.0 - a),
        fg.blue * a + bg.blue * (1.0 - a),
    );
    let (l1, l2) = (relative_luminance(over), relative_luminance(bg));
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}
