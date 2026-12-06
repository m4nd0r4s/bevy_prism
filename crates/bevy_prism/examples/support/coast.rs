//! The geometry of `storm_coast`: a cove cut into a plateau, a headland with a lighthouse on it,
//! boulders at the foot of the cliffs. Pure CPU and deterministic. The terrain's height function
//! (`land_dist`, `coast_height`) is the same one `assets/shaders/storm_coast/seed.wesl` uses to put
//! the blades on the ground: keep the two in step.
#![allow(dead_code)]

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

#[path = "rock_geometry.rs"]
mod rock_geometry;
pub use rock_geometry::rock_mesh;

/// Height of the plateau (m, the sea is 0).
pub const PLATEAU: f32 = 11.0;
/// The lighthouse's foot: on the headland's tip.
pub const LIGHTHOUSE: Vec2 = Vec2::new(25.0, -28.0);

fn warp(x: f32, z: f32) -> Vec2 {
    Vec2::new(
        1.6 * (z * 0.21 + 1.1).sin() + 2.4 * (z * 0.083).sin() + 0.5 * (z * 0.67 + 0.3).sin(),
        1.3 * (x * 0.19).sin() + 2.0 * (x * 0.071 + 2.0).sin() + 0.4 * (x * 0.55).sin(),
    )
}

/// Signed distance to a rounded box (negative inside).
fn sd_round_box(p: Vec2, center: Vec2, half: Vec2, r: f32) -> f32 {
    let q = (p - center).abs() - half + Vec2::splat(r);
    q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - r
}

/// Distance to the coast (m): positive inland, negative at sea. The land is the main plateau
/// (z > 6), a headland on the right and a promontory on the left; between them is the cove.
pub fn land_dist(x: f32, z: f32) -> f32 {
    let p = Vec2::new(x, z) + warp(x, z);
    let main = p.y - 6.0;
    let right = -sd_round_box(p, Vec2::new(26.0, -14.0), Vec2::new(15.0, 21.0), 5.0);
    let left = -sd_round_box(p, Vec2::new(-42.0, -10.0), Vec2::new(17.0, 15.0), 6.0);
    main.max(right).max(left)
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Terrain height (m).
pub fn coast_height(x: f32, z: f32) -> f32 {
    let d = land_dist(x, z);
    let top = PLATEAU
        + 0.9 * (x * 0.12 + 0.7).sin() * (z * 0.09).sin()
        + 0.3 * (x * 0.35 + z * 0.27).sin()
        + 0.1 * (x * 0.9).sin() * (z * 1.1).sin()
        + 0.045 * (z - 6.0).max(0.0);
    if d >= 0.0 {
        top - 1.0 * (1.0 - smooth(0.0, 3.0, d))
    } else {
        // The cliff: steep, with a little rock relief, down to the sea floor.
        let relief = 0.45 * (d * 2.3 + z * 0.37).sin() * smooth(-6.0, -0.5, d)
            + 0.3 * (d * 5.1 + x * 0.6).sin();
        (top - 1.0 + 4.0 * d + relief).max(-7.0)
    }
}

/// The terrain as a mesh over `[x0, x1] x [z0, z1]` with `step` meters between vertices.
pub fn terrain_mesh(x0: f32, x1: f32, z0: f32, z1: f32, step: f32) -> Mesh {
    let nx = ((x1 - x0) / step).round() as u32;
    let nz = ((z1 - z0) / step).round() as u32;
    let mut pos = Vec::with_capacity(((nx + 1) * (nz + 1)) as usize);
    let mut uv = Vec::new();
    for j in 0..=nz {
        for i in 0..=nx {
            let x = x0 + (x1 - x0) * i as f32 / nx as f32;
            let z = z0 + (z1 - z0) * j as f32 / nz as f32;
            pos.push([x, coast_height(x, z), z]);
            uv.push([i as f32 / nx as f32, j as f32 / nz as f32]);
        }
    }
    let mut idx = Vec::with_capacity((nx * nz * 6) as usize);
    for j in 0..nz {
        for i in 0..nx {
            let a = j * (nx + 1) + i;
            let (b, c, d) = (a + 1, a + nx + 1, a + nx + 2);
            // Counter-clockwise seen from above (+Y).
            idx.extend([a, c, b, b, c, d]);
        }
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
    mesh.compute_smooth_normals();
    mesh
}

/// Where the boulders sit: deterministic positions in the band at the foot of the cliffs.
pub fn boulders(count: usize) -> Vec<(Vec3, f32, u32)> {
    let hash = |i: u32, k: u32| -> f32 {
        let mut h = i.wrapping_mul(0x9e37_79b9) ^ k.wrapping_mul(0x85eb_ca6b);
        h ^= h >> 15;
        h = h.wrapping_mul(0x2c1b_3c6d);
        h ^= h >> 13;
        (h & 0xffff) as f32 / 65535.0
    };
    let mut out = Vec::new();
    let mut i = 0;
    while out.len() < count && i < 40_000 {
        i += 1;
        let x = -64.0 + 120.0 * hash(i, 1);
        let z = -40.0 + 56.0 * hash(i, 2);
        let d = land_dist(x, z);
        if !(-5.5..=-1.2).contains(&d) {
            continue;
        }
        let size = 0.7 + 2.3 * hash(i, 3) * hash(i, 4);
        out.push((Vec3::new(x, -0.4 + 0.5 * size * hash(i, 5), z), size, i));
    }
    out
}
