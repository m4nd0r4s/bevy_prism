//! The rock scene's geometry, shared by `rock`, `graph_rock` and `tests/graph_rock.rs`: icosphere
//! rocks cut by planes and deformed by noise (the vertex color is the cavity), and a ground with
//! gentle relief. Pure CPU, deterministic.
#![allow(dead_code)]

use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;

pub fn hash(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// 3D value noise in [-1, 1].
pub fn value3(p: Vec3, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let c = |dx, dy, dz| hash(x + dx, y + dy, z + dz, seed);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(c(0, 0, 0), c(1, 0, 0), u.x);
    let x10 = lerp(c(0, 1, 0), c(1, 1, 0), u.x);
    let x01 = lerp(c(0, 0, 1), c(1, 0, 1), u.x);
    let x11 = lerp(c(0, 1, 1), c(1, 1, 1), u.x);
    lerp(lerp(x00, x10, u.y), lerp(x01, x11, u.y), u.z)
}

pub fn fbm3(p: Vec3, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += value3(p * freq, seed + o * 17) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / norm
}

/// A rock: an icosphere cut by planes (flat faces), deformed by noise and flattened at the
/// bottom. The vertex color stores the cavity (0 = deep crack, 1 = ridge).
pub fn rock_mesh(seed: u32) -> Mesh {
    let mut mesh = Sphere::new(1.0).mesh().ico(5).expect("icosphere");
    let Some(VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        unreachable!()
    };
    // Pseudo-random cutting planes (normal, distance).
    let planes: Vec<(Vec3, f32)> = (0..7)
        .map(|k: i32| {
            let n = Vec3::new(
                hash(k, 1, 0, seed),
                hash(k, 2, 0, seed) * 0.7 + 0.25,
                hash(k, 3, 0, seed),
            )
            .normalize();
            (n, 0.5 + 0.25 * hash(k, 4, 0, seed).abs())
        })
        .collect();
    let mut out = Vec::with_capacity(pos.len());
    let mut cavity = Vec::with_capacity(pos.len());
    for p in &pos {
        let dir = Vec3::from_array(*p).normalize();
        let big = fbm3(dir * 1.4 + seed as f32 * 3.1, seed, 3);
        let mut q = dir * (1.0 + 0.22 * big);
        for (n, d) in &planes {
            let h = q.dot(*n) - d;
            if h > 0.0 {
                q -= *n * h * 0.92;
            }
        }
        let fine = fbm3(q * 4.5, seed + 99, 4);
        let crack = 1.0 - (fbm3(q * 2.2, seed + 7, 3) * 3.0).abs().min(1.0);
        q += dir * (0.035 * fine - 0.05 * crack.powi(4));
        q.y = q.y.max(-0.35);
        out.push(q);
        cavity.push((0.6 + 1.4 * fine - 0.9 * crack.powi(4)).clamp(0.0, 1.0));
    }
    let normals = smooth_normals(&out, mesh.indices().expect("indices"));
    let colors: Vec<[f32; 4]> = cavity.iter().map(|c| [*c, *c, *c, 1.0]).collect();
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        out.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

/// Smooth normals by summing faces per position (the icosphere duplicates vertices at the UV seam).
pub fn smooth_normals(pos: &[Vec3], indices: &Indices) -> Vec<[f32; 3]> {
    use std::collections::HashMap;
    let key = |p: Vec3| (p * 1e4).round().as_ivec3();
    let mut acc: HashMap<IVec3, Vec3> = HashMap::new();
    let idx: Vec<usize> = indices.iter().collect();
    for t in idx.as_chunks::<3>().0 {
        let (a, b, c) = (pos[t[0]], pos[t[1]], pos[t[2]]);
        let n = (b - a).cross(c - a);
        for v in [a, b, c] {
            *acc.entry(key(v)).or_default() += n;
        }
    }
    pos.iter().map(|p| acc[&key(*p)].normalize_or(Vec3::Y).to_array()).collect()
}

/// 40×40 m ground with gentle relief (recomputed normals).
pub fn ground_mesh() -> Mesh {
    ground_mesh_sized(40.0, 120)
}

/// A `size`×`size` m ground with the same relief (it depends on the world position only).
pub fn ground_mesh_sized(size: f32, subdivisions: u32) -> Mesh {
    let mut mesh = Plane3d::default().mesh().size(size, size).subdivisions(subdivisions).build();
    let Some(VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        unreachable!()
    };
    let out: Vec<Vec3> = pos
        .iter()
        .map(|p| {
            let v = Vec3::from_array(*p);
            let h = 0.25 * fbm3(v * 0.25, 5, 4) + 0.05 * fbm3(v * 1.7, 9, 3);
            Vec3::new(v.x, h - 0.08, v.z)
        })
        .collect();
    let normals = smooth_normals(&out, mesh.indices().expect("indices"));
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        out.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh
}
