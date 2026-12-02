//! Several meshes in one mesh-particle draw ([`ParticleRender::meshes`](crate::ParticleRender::meshes);
//! prism-9g0.36).
//!
//! A mesh renderer instances **one** mesh, so a type that should scatter different pieces (shards,
//! leaves, three kinds of debris) merges them into one mesh whose **vertex color carries the index
//! of the piece** (`color.r`, `0`, `1`, ...), and every particle picks its piece with the layout's
//! `#[particle(mesh_index)]` field. The vertex hook (`bevy_prism::particles::draw::mesh_group`
//! in WESL) collapses the vertices of the pieces a particle did not pick to its own center, so
//! their triangles are degenerate and rasterize to nothing; `StdParticleMaterial` does it by itself
//! when it is built from a merged renderer.
//!
//! The cost is the vertex work of **all** the pieces for every particle (the unpicked ones collapse
//! after the vertex shader), which is the trade for one draw call and one list: with a handful of
//! small meshes it is nothing; for a heavy mesh, one type per mesh is the better split. The merged
//! mesh is built on the CPU from the sources once they are loaded (a glTF mesh can arrive late) and
//! again when one changes. Needs the sources' data in the main world (`RenderAssetUsages::MAIN_WORLD`,
//! as Bevy's primitives and glTF meshes have), triangle lists with `Float32x3` positions; normals,
//! UVs and tangents are kept when **every** piece has them (normals and UVs are otherwise filled
//! with `+Y` and `0`, tangents dropped). The sources' own vertex colors are replaced.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, Mesh, PrimitiveTopology, VertexAttributeValues};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;

/// A merged mesh to keep up to date: `target` is rebuilt from `sources` when they are loaded or
/// change.
#[derive(Clone, Debug)]
struct Merge {
    target: Handle<Mesh>,
    sources: Vec<Handle<Mesh>>,
    /// Built at least once (and so, by default, not again until a source changes).
    built: bool,
}

/// The merged meshes of the app's mesh renderers.
#[derive(Resource, Default, Debug)]
pub(crate) struct MeshMerges(Vec<Merge>);

impl MeshMerges {
    /// Registers `target` (a placeholder asset) to be filled from `sources`.
    pub(crate) fn add(&mut self, target: Handle<Mesh>, sources: Vec<Handle<Mesh>>) {
        self.0.push(Merge {
            target,
            sources,
            built: false,
        });
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<MeshMerges>()
        .add_systems(PostUpdate, merge_meshes);
}

fn merge_meshes(
    mut merges: ResMut<MeshMerges>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut events: MessageReader<AssetEvent<Mesh>>,
) {
    if merges.0.is_empty() {
        events.clear();
        return;
    }
    let changed: HashSet<AssetId<Mesh>> = events
        .read()
        .filter_map(|e| match e {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    for m in &mut merges.0 {
        let touched = m.sources.iter().any(|s| changed.contains(&s.id()));
        if m.built && !touched {
            continue;
        }
        let sources: Vec<&Mesh> = m.sources.iter().filter_map(|s| meshes.get(s)).collect();
        if sources.len() != m.sources.len() {
            // A source has not arrived yet (a glTF mesh): the placeholder stays, try next frame.
            m.built = false;
            continue;
        }
        let Some(merged) = merge_meshes_into_one(&sources) else {
            warn!(
                "ParticleRender::meshes: the meshes cannot be merged (they need to be triangle \
                 lists with `Float32x3` positions and their data in the main world)"
            );
            m.built = true;
            continue;
        };
        m.built = true;
        let _ = meshes.insert(m.target.id(), merged);
    }
}

/// One mesh with every source's triangles, the piece's index in the vertex color's red channel.
/// `None` if a source is not a triangle list with `Float32x3` positions, or `sources` is empty.
pub(crate) fn merge_meshes_into_one(sources: &[&Mesh]) -> Option<Mesh> {
    if sources.is_empty() {
        return None;
    }
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut tangents: Vec<[f32; 4]> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let all_tangents = sources.iter().all(|m| {
        matches!(
            m.attribute(Mesh::ATTRIBUTE_TANGENT),
            Some(VertexAttributeValues::Float32x4(_))
        )
    });
    for (piece, mesh) in sources.iter().enumerate() {
        if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
            return None;
        }
        let VertexAttributeValues::Float32x3(p) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)? else {
            return None;
        };
        let base = positions.len() as u32;
        positions.extend_from_slice(p);
        match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(n)) if n.len() == p.len() => {
                normals.extend_from_slice(n);
            }
            _ => normals.extend(std::iter::repeat_n([0.0, 1.0, 0.0], p.len())),
        }
        match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(VertexAttributeValues::Float32x2(uv)) if uv.len() == p.len() => {
                uvs.extend_from_slice(uv);
            }
            _ => uvs.extend(std::iter::repeat_n([0.0, 0.0], p.len())),
        }
        if all_tangents
            && let Some(VertexAttributeValues::Float32x4(t)) =
                mesh.attribute(Mesh::ATTRIBUTE_TANGENT)
        {
            if t.len() == p.len() {
                tangents.extend_from_slice(t);
            } else {
                tangents.extend(std::iter::repeat_n([1.0, 0.0, 0.0, 1.0], p.len()));
            }
        }
        colors.extend(std::iter::repeat_n([piece as f32, 0.0, 0.0, 1.0], p.len()));
        match mesh.indices() {
            Some(Indices::U16(i)) => indices.extend(i.iter().map(|x| base + u32::from(*x))),
            Some(Indices::U32(i)) => indices.extend(i.iter().map(|x| base + *x)),
            None => indices.extend(base..base + p.len() as u32),
        }
    }
    let mut out = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    out.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    out.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    out.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    if all_tangents {
        out.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    }
    out.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    out.insert_indices(Indices::U32(indices));
    Some(out)
}

/// The placeholder a merged renderer draws until its sources are loaded: one degenerate triangle.
pub(crate) fn placeholder() -> Mesh {
    let mut m = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    m.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0f32, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
    );
    m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0f32, 1.0, 0.0]; 3]);
    m.insert_attribute(Mesh::ATTRIBUTE_UV_0, vec![[0.0f32, 0.0]; 3]);
    m.insert_attribute(Mesh::ATTRIBUTE_COLOR, vec![[0.0f32, 0.0, 0.0, 1.0]; 3]);
    m.insert_indices(Indices::U32(vec![0, 1, 2]));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merging_keeps_every_triangle_and_tags_the_piece() {
        let a: Mesh = Cuboid::new(1.0, 1.0, 1.0).into();
        let b: Mesh = Sphere::new(0.5).mesh().ico(1).unwrap();
        let (na, nb) = (a.count_vertices(), b.count_vertices());
        let (ia, ib) = (a.indices().unwrap().len(), b.indices().unwrap().len());
        let merged = merge_meshes_into_one(&[&a, &b]).expect("two triangle lists merge");
        assert_eq!(merged.count_vertices(), na + nb);
        assert_eq!(merged.indices().unwrap().len(), ia + ib);
        let Some(VertexAttributeValues::Float32x4(c)) = merged.attribute(Mesh::ATTRIBUTE_COLOR)
        else {
            panic!("the piece index is the vertex color");
        };
        assert!(c[..na].iter().all(|v| v[0] == 0.0));
        assert!(c[na..].iter().all(|v| v[0] == 1.0));
        // The second piece's triangles point at the second piece's vertices.
        let Indices::U32(idx) = merged.indices().unwrap() else {
            panic!("u32 indices");
        };
        assert!(idx[ia..].iter().all(|i| *i as usize >= na));
        assert!(idx[..ia].iter().all(|i| (*i as usize) < na));
    }

    #[test]
    fn a_line_mesh_does_not_merge() {
        let lines = Mesh::new(PrimitiveTopology::LineList, RenderAssetUsages::default());
        assert!(merge_meshes_into_one(&[&lines]).is_none());
        assert!(merge_meshes_into_one(&[]).is_none());
    }
}
