//! Emitting from a mesh's surface (`#[mesh_sampler]`, `shape::mesh_surface`; prism-9g0.11).
//!
//! A [`ParticleModule`](crate::ParticleModule) field `#[mesh_sampler] surface: Handle<Mesh>` makes
//! the type upload the mesh as a **triangle table with cumulative areas** (what the simulation
//! kernel's eighth storage buffer, `surface_tris`, holds) and generates, in the module's WESL
//! (`prism_generated::<module>`), a function with the field's name (and the same function as
//! `mesh_surface`, the name of the proposal's shape block):
//!
//! ```wesl
//! import prism_generated::shards::{params, surface};
//!
//! fn spawn(in: SpawnInput) -> Particle {
//!     var p = in.particle;
//!     let s = surface(in.seed);                 // ShapeSample { position, direction }, local space
//!     p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
//!     p.vel = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz * params.speed;
//!     return p;
//! }
//! ```
//!
//! The point is uniform **by area**: a triangle is picked with probability proportional to its
//! area (a binary search over the cumulative table), then a point is picked uniformly inside it
//! (`shape::triangle_point`, the square-root parameterisation). The direction is the triangle's
//! face normal. The mesh is read from `Assets<Mesh>` once it is loaded (a glTF mesh can arrive
//! frames after the type is created: until then the sampler returns the origin and `+Y`) and
//! again whenever the asset changes.
//!
//! Needs the mesh's data in the main world (`RenderAssetUsages::MAIN_WORLD`, which Bevy's
//! primitives and glTF meshes have by default), `PrimitiveTopology::TriangleList`, and
//! `Float32x3` positions. One `#[mesh_sampler]` per module. A skinned surface
//! (`skinned_mesh_surface`) is not built yet.

use bevy::math::{Vec3, Vec4};
use bevy::mesh::{Indices, Mesh, PrimitiveTopology, VertexAttributeValues};

/// Vec4s per triangle in the table.
pub const VEC4S_PER_TRIANGLE: usize = 3;

/// The table the sampler reads for one mesh: for each non-degenerate triangle
/// `(a.xyz, cumulative area share)`, `(b, area)`, `(c, 0)`, in `Vec4`s. The share runs from the
/// first triangle's fraction of the total area to exactly `1.0` at the last, so a uniform number
/// in `[0, 1)` picks a triangle by area. `None` if the mesh is not a triangle list with
/// `Float32x3` positions, or has no area.
pub fn triangle_table(mesh: &Mesh) -> Option<Vec<Vec4>> {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
        return None;
    }
    let VertexAttributeValues::Float32x3(positions) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)?
    else {
        return None;
    };
    let index = |i: usize| -> Option<usize> {
        match mesh.indices() {
            Some(Indices::U16(v)) => v.get(i).map(|x| *x as usize),
            Some(Indices::U32(v)) => v.get(i).map(|x| *x as usize),
            None => Some(i),
        }
    };
    let n = match mesh.indices() {
        Some(i) => i.len(),
        None => positions.len(),
    };
    let mut tris: Vec<(Vec3, Vec3, Vec3, f32)> = Vec::with_capacity(n / 3);
    for t in 0..n / 3 {
        let (Some(i), Some(j), Some(k)) = (index(3 * t), index(3 * t + 1), index(3 * t + 2)) else {
            continue;
        };
        let (Some(a), Some(b), Some(c)) = (positions.get(i), positions.get(j), positions.get(k))
        else {
            continue;
        };
        let (a, b, c) = (Vec3::from(*a), Vec3::from(*b), Vec3::from(*c));
        let area = 0.5 * (b - a).cross(c - a).length();
        if area > 1.0e-12 && area.is_finite() {
            tris.push((a, b, c, area));
        }
    }
    let total: f32 = tris.iter().map(|t| t.3).sum();
    if tris.is_empty() || total <= 0.0 {
        return None;
    }
    let mut table = Vec::with_capacity(tris.len() * VEC4S_PER_TRIANGLE);
    let mut running = 0.0f64;
    let last = tris.len() - 1;
    for (i, (a, b, c, area)) in tris.iter().enumerate() {
        running += f64::from(*area);
        // The last share is exactly one, whatever the rounding.
        let share = if i == last {
            1.0
        } else {
            (running / f64::from(total)) as f32
        };
        table.push(a.extend(share));
        table.push(b.extend(*area));
        table.push(c.extend(0.0));
    }
    Some(table)
}

/// The table the simulation kernel reads for a module's samplers: a header of one `vec4` per sampler
/// (`first triangle` and `triangle count`, as `u32` bits), then every sampler's triangles one after
/// the other. A `None` (a mesh not loaded yet, or one with no surface) is the one degenerate
/// triangle of [`empty_table`], so the sampler returns the origin until its mesh arrives.
pub fn combined_table(tables: &[Option<Vec<Vec4>>]) -> Vec<Vec4> {
    let empty = empty_table();
    let mut header = Vec::with_capacity(tables.len());
    let mut body: Vec<Vec4> = Vec::new();
    let mut first = 0u32;
    for t in tables {
        let t = t.as_deref().unwrap_or(&empty);
        let count = (t.len() / VEC4S_PER_TRIANGLE) as u32;
        header.push(Vec4::new(
            f32::from_bits(first),
            f32::from_bits(count),
            0.0,
            0.0,
        ));
        body.extend_from_slice(t);
        first += count;
    }
    header.extend(body);
    header
}

/// The table of a sampler with no mesh yet: one degenerate triangle at the origin.
pub fn empty_table() -> Vec<Vec4> {
    vec![Vec4::new(0.0, 0.0, 0.0, 1.0), Vec4::ZERO, Vec4::ZERO]
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::prelude::*;

    #[test]
    fn the_table_has_cumulative_area_shares() {
        // A 1 x 1 x 4 box: 2 faces of 1 m² and 4 of 4 m², two triangles each.
        let mesh: Mesh = Cuboid::new(1.0, 1.0, 4.0).into();
        let t = triangle_table(&mesh).expect("a box has area");
        assert_eq!(t.len(), 12 * VEC4S_PER_TRIANGLE);
        let shares: Vec<f32> = t.iter().step_by(VEC4S_PER_TRIANGLE).map(|v| v.w).collect();
        assert!(shares.windows(2).all(|w| w[1] >= w[0]), "{shares:?}");
        assert_eq!(*shares.last().unwrap(), 1.0);
        // Per-triangle areas add up to the surface: 2 * 1 + 4 * 4 = 18.
        let area: f32 = t
            .iter()
            .skip(1)
            .step_by(VEC4S_PER_TRIANGLE)
            .map(|v| v.w)
            .sum();
        assert!((area - 18.0).abs() < 1e-4, "{area}");
        // The first triangle's share is its fraction of the area.
        let first = t[1].w / area;
        assert!((shares[0] - first).abs() < 1e-5);
    }

    #[test]
    fn samplers_share_one_table_with_a_header() {
        let cube: Mesh = Cuboid::new(1.0, 1.0, 1.0).into();
        let ball: Mesh = Sphere::new(0.5).mesh().ico(1).unwrap();
        let (a, b) = (
            triangle_table(&cube).unwrap(),
            triangle_table(&ball).unwrap(),
        );
        let (na, nb) = (a.len() / VEC4S_PER_TRIANGLE, b.len() / VEC4S_PER_TRIANGLE);
        // The second mesh has not loaded: its sampler is one degenerate triangle.
        let t = combined_table(&[Some(a.clone()), None, Some(b.clone())]);
        let head = |i: usize| (t[i].x.to_bits() as usize, t[i].y.to_bits() as usize);
        assert_eq!(head(0), (0, na));
        assert_eq!(head(1), (na, 1));
        assert_eq!(head(2), (na + 1, nb));
        assert_eq!(t.len(), 3 + (na + 1 + nb) * VEC4S_PER_TRIANGLE);
        // The first sampler's triangles come right after the header, the third's after the dummy.
        assert_eq!(t[3], a[0]);
        assert_eq!(t[3 + (na + 1) * VEC4S_PER_TRIANGLE], b[0]);
    }

    #[test]
    fn degenerate_and_non_triangle_meshes_are_rejected() {
        let mut flat = Mesh::new(
            PrimitiveTopology::TriangleList,
            bevy::asset::RenderAssetUsages::default(),
        );
        flat.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        );
        assert!(triangle_table(&flat).is_none(), "collinear: no area");
        let lines = Mesh::new(
            PrimitiveTopology::LineList,
            bevy::asset::RenderAssetUsages::default(),
        );
        assert!(triangle_table(&lines).is_none());
        assert_eq!(empty_table().len(), VEC4S_PER_TRIANGLE);
    }
}
