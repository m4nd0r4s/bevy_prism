//! What `graph_toon` and `graph_lights` share: comparing two captures pixel for pixel and
//! reading which side of a sphere a light falls on.
#![allow(dead_code)]

use bevy::prelude::*;
use bevy_prism::example::{mean_color, world_to_capture};

/// Pixels (RGBA) that differ between two captures of the same size, and how many there are.
pub fn differing(a: &Image, b: &Image) -> (usize, usize) {
    let (Some(da), Some(db)) = (a.data.as_deref(), b.data.as_deref()) else {
        return (usize::MAX, 0);
    };
    let n = da.len() / 4;
    if da.len() != db.len() {
        return (usize::MAX, n);
    }
    let bad = da
        .as_chunks::<4>()
        .0
        .iter()
        .zip(db.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count();
    (bad, n)
}

/// Rec. 709 luma of a linear color.
pub fn luma(c: LinearRgba) -> f32 {
    0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue
}

/// The mean luma on the left and on the right of a sphere (two discs at 0.55 of its radius, level
/// with its center), as `(left, right)`.
pub fn left_right(
    camera: (&Camera, &GlobalTransform),
    window: &Window,
    img: &Image,
    center: Vec3,
    radius: f32,
) -> (f32, f32) {
    let px = |p: Vec3| world_to_capture(camera, window, img, p).unwrap_or(Vec2::NAN);
    let (c, edge) = (px(center), px(center + Vec3::X * radius));
    let r_px = (edge.x - c.x).abs().max(4.0);
    let dx = Vec2::new(0.55 * r_px, 0.0);
    let disc = r_px * 0.18;
    (luma(mean_color(img, c - dx, disc)), luma(mean_color(img, c + dx, disc)))
}

/// How many distinct tones (in 1/255 steps of sRGB) a horizontal line through the middle of a
/// sphere has: a toon light has a handful, a smooth one has many.
pub fn distinct_tones(
    camera: (&Camera, &GlobalTransform),
    window: &Window,
    img: &Image,
    center: Vec3,
    radius: f32,
) -> usize {
    let px = |p: Vec3| world_to_capture(camera, window, img, p).unwrap_or(Vec2::NAN);
    let (c, edge) = (px(center), px(center + Vec3::X * radius));
    let r_px = (edge.x - c.x).abs().max(4.0);
    let mut seen = std::collections::HashSet::new();
    let n = (r_px * 1.6) as i32;
    for k in 0..n {
        let x = c.x - 0.8 * r_px + k as f32;
        if let Ok(col) = img.get_color_at(x as u32, c.y as u32) {
            let s = col.to_srgba();
            seen.insert([s.red, s.green, s.blue].map(|v| (v * 255.0).round() as u8));
        }
    }
    seen.len()
}
