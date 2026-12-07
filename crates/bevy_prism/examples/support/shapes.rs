//! Procedural meshes for the showcase examples (`#[path = "support/shapes.rs"] mod shapes;`): a torus
//! knot, a faceted crystal and a lumpy boulder. Nothing here is an asset.
#![allow(dead_code)] // each example uses some of these

use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;

/// A (p, q) torus knot: a tube of radius `tube` around the curve, `segs` steps along it and `sides`
/// around it. The curve winds around a torus of major radius `radius`; every vertex has its own
/// smooth normal and a UV (u along the knot, v around the tube).
pub fn torus_knot(p: f32, q: f32, radius: f32, tube: f32, segs: u32, sides: u32) -> Mesh {
    let curve = |t: f32| {
        let r = radius * (0.62 + 0.38 * (q * t).cos());
        Vec3::new(r * (p * t).cos(), radius * 0.55 * (q * t).sin(), r * (p * t).sin())
    };
    let (mut pos, mut nrm, mut uv, mut idx) = (vec![], vec![], vec![], vec![]);
    for i in 0..=segs {
        let t = i as f32 / segs as f32 * TAU;
        let c = curve(t);
        let tangent = (curve(t + 0.002) - curve(t - 0.002)).normalize();
        let helper = if tangent.dot(Vec3::Y).abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let n0 = tangent.cross(helper).normalize();
        let b0 = tangent.cross(n0);
        for j in 0..=sides {
            let a = j as f32 / sides as f32 * TAU;
            let n = n0 * a.cos() + b0 * a.sin();
            pos.push((c + n * tube).to_array());
            nrm.push(n.to_array());
            uv.push([i as f32 / segs as f32, j as f32 / sides as f32]);
        }
    }
    let row = sides + 1;
    for i in 0..segs {
        for j in 0..sides {
            let a = i * row + j;
            idx.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
    // The winding above may face inward: make the triangles agree with the normals.
    orient_to_normals(&mut m);
    m
}

/// A smooth lump function of a unit direction, in about -1..1.
fn lump(d: Vec3, seed: f32) -> f32 {
    let s = |k: f32, o: Vec3| (d.dot(o) * k + seed * 1.7).sin();
    0.5 * s(2.3, Vec3::new(0.7, 0.2, 0.6))
        + 0.3 * s(4.1, Vec3::new(-0.3, 0.9, 0.3))
        + 0.2 * s(7.7, Vec3::new(0.2, -0.4, 0.9))
}

/// An icosphere pushed in and out into a crystal-ish chunk, with flat faces.
pub fn crystal(radius: f32, seed: f32) -> Mesh {
    let mut m = Sphere::new(1.0).mesh().ico(2).expect("an icosphere");
    if let Some(VertexAttributeValues::Float32x3(p)) = m.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        for v in p.iter_mut() {
            let d = Vec3::from(*v).normalize();
            let stretch = Vec3::new(0.85, 1.25, 0.85);
            *v = (d * stretch * radius * (1.0 + 0.32 * lump(d, seed))).to_array();
        }
    }
    m.duplicate_vertices();
    m.compute_flat_normals();
    m
}

/// A lumpy boulder: a UV sphere displaced by low-frequency noise, smooth normals.
pub fn boulder(radius: f32, seed: f32) -> Mesh {
    let mut m = Sphere::new(1.0).mesh().uv(96, 64);
    if let Some(VertexAttributeValues::Float32x3(p)) = m.attribute_mut(Mesh::ATTRIBUTE_POSITION) {
        for v in p.iter_mut() {
            let d = Vec3::from(*v).normalize();
            *v = (d * radius * (1.0 + 0.16 * lump(d, seed))).to_array();
        }
    }
    m.compute_smooth_normals();
    m
}

fn orient_to_normals(m: &mut Mesh) {
    let (Some(VertexAttributeValues::Float32x3(p)), Some(VertexAttributeValues::Float32x3(n))) = (
        m.attribute(Mesh::ATTRIBUTE_POSITION).cloned(),
        m.attribute(Mesh::ATTRIBUTE_NORMAL).cloned(),
    ) else {
        return;
    };
    let Some(Indices::U32(idx)) = m.indices_mut() else { return };
    for tri in idx.as_chunks_mut::<3>().0 {
        let (a, b, c) = (
            Vec3::from(p[tri[0] as usize]),
            Vec3::from(p[tri[1] as usize]),
            Vec3::from(p[tri[2] as usize]),
        );
        let face = (b - a).cross(c - a);
        let nrm = Vec3::from(n[tri[0] as usize])
            + Vec3::from(n[tri[1] as usize])
            + Vec3::from(n[tri[2] as usize]);
        if face.dot(nrm) < 0.0 {
            tri.swap(1, 2);
        }
    }
}
