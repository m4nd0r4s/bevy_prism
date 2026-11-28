//! Material pipeline pre-warm (`docs/phase-4-design.md` §3.4, B3).
//!
//! On the Mac pipeline compilation is synchronous (B1): the first appearance of a material (or
//! of a variant) costs a frame hitch. Pre-warm replays the specialization **through the same
//! path Bevy uses** (`base_specialize`/`prepass_specialize` of the asset's
//! `MaterialProperties`, which feed the same `SpecializedMeshPipelines`), with the key and vertex
//! layout recorded from a previous run; the first real appearance finds the pipeline ready.
//!
//! - [`LayoutSpec`]: the `MeshVertexBufferLayout` in serializable form (attribute ids and names,
//!   formats, offsets, stride), and the way back through the render world's
//!   `MeshVertexBufferLayouts` (which dedups by value, so the rebuilt layout is the **same**
//!   `Arc`).
//! - [`material_key_hash`]: the hash of the material's type-erased key (`ErasedMaterialKey`),
//!   stable across runs of the same binary; it is what links a recorded entry to a prepared asset.
//! - [`PrewarmQueue`]: requests from the main world (asset + entries) served in the render world,
//!   after `PrepareAssets` and before `Specialize`, once the `PreparedMaterial` exists.

use std::any::TypeId;
use std::hash::{BuildHasher, Hash};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bevy::asset::UntypedAssetId;
use bevy::material::key::{ErasedMaterialKey, ErasedMaterialPipelineKey, ErasedMeshPipelineKey};
use bevy::mesh::{
    Mesh, MeshAttributeCompressionFlags, MeshVertexAttribute, MeshVertexAttributeId,
    MeshVertexBufferLayout, MeshVertexBufferLayoutRef, MeshVertexBufferLayouts, VertexBufferLayout,
    VertexFormat,
};
use bevy::pbr::{MeshPipelineKey, PreparedMaterial};
use bevy::platform::hash::FixedHasher;
use bevy::prelude::*;
use bevy::render::erased_render_asset::ErasedRenderAssets;
use bevy::render::render_resource::{VertexAttribute, VertexStepMode};

/// Pass of an entry: the main pass pipeline (`base_specialize`) or the prepass one, which also
/// covers shadows and the deferred G-buffer (`prepass_specialize`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrewarmPass {
    /// Main pass (forward/transparent).
    Main,
    /// Prepass, shadows and deferred.
    Prepass,
}

/// A recorded vertex attribute.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AttributeSpec {
    /// Id of the `MeshVertexAttribute` (`Mesh::ATTRIBUTE_POSITION` = 0, ...).
    pub id: u64,
    /// Readable name (`Position`, `Normal`, `Uv0`, ...; the id for custom attributes).
    pub name: String,
    /// Format (`Float32x3`, ...).
    pub format: String,
    /// Offset in bytes.
    pub offset: u64,
    /// `@location` in the shader.
    pub location: u32,
}

/// A `MeshVertexBufferLayout` in serializable form.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayoutSpec {
    /// Stride in bytes.
    pub stride: u64,
    /// `true` = `VertexStepMode::Instance`.
    pub per_instance: bool,
    /// Attributes, in layout order.
    pub attributes: Vec<AttributeSpec>,
    /// `MeshAttributeCompressionFlags` (bits).
    pub compression: u8,
}

/// A recorded specialization.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrewarmEntry {
    /// [`material_key_hash`] of the material's `bind_group_data`.
    pub key_hash: u64,
    /// Bits of the `MeshPipelineKey`.
    pub mesh_key: u64,
    /// Vertex layout.
    pub layout: LayoutSpec,
    /// Pass.
    pub pass: PrewarmPass,
}

const KNOWN_ATTRIBUTES: &[(MeshVertexAttribute, &str)] = &[
    (Mesh::ATTRIBUTE_POSITION, "Position"),
    (Mesh::ATTRIBUTE_NORMAL, "Normal"),
    (Mesh::ATTRIBUTE_UV_0, "Uv0"),
    (Mesh::ATTRIBUTE_UV_1, "Uv1"),
    (Mesh::ATTRIBUTE_TANGENT, "Tangent"),
    (Mesh::ATTRIBUTE_COLOR, "Color"),
    (Mesh::ATTRIBUTE_JOINT_WEIGHT, "JointWeight"),
    (Mesh::ATTRIBUTE_JOINT_INDEX, "JointIndex"),
];

const FORMATS: &[VertexFormat] = &[
    VertexFormat::Uint8,
    VertexFormat::Uint8x2,
    VertexFormat::Uint8x4,
    VertexFormat::Sint8,
    VertexFormat::Sint8x2,
    VertexFormat::Sint8x4,
    VertexFormat::Unorm8,
    VertexFormat::Unorm8x2,
    VertexFormat::Unorm8x4,
    VertexFormat::Snorm8,
    VertexFormat::Snorm8x2,
    VertexFormat::Snorm8x4,
    VertexFormat::Uint16,
    VertexFormat::Uint16x2,
    VertexFormat::Uint16x4,
    VertexFormat::Sint16,
    VertexFormat::Sint16x2,
    VertexFormat::Sint16x4,
    VertexFormat::Unorm16,
    VertexFormat::Unorm16x2,
    VertexFormat::Unorm16x4,
    VertexFormat::Snorm16,
    VertexFormat::Snorm16x2,
    VertexFormat::Snorm16x4,
    VertexFormat::Float16,
    VertexFormat::Float16x2,
    VertexFormat::Float16x4,
    VertexFormat::Float32,
    VertexFormat::Float32x2,
    VertexFormat::Float32x3,
    VertexFormat::Float32x4,
    VertexFormat::Uint32,
    VertexFormat::Uint32x2,
    VertexFormat::Uint32x3,
    VertexFormat::Uint32x4,
    VertexFormat::Sint32,
    VertexFormat::Sint32x2,
    VertexFormat::Sint32x3,
    VertexFormat::Sint32x4,
    VertexFormat::Float64,
    VertexFormat::Float64x2,
    VertexFormat::Float64x3,
    VertexFormat::Float64x4,
    VertexFormat::Unorm10_10_10_2,
    VertexFormat::Unorm8x4Bgra,
];

/// The `u64` of a `MeshVertexAttributeId` (the field is private; its `Debug` is `MeshVertexAttributeId(n)`).
fn attribute_id_u64(id: MeshVertexAttributeId) -> Option<u64> {
    let s = format!("{id:?}");
    s.strip_prefix("MeshVertexAttributeId(")?
        .strip_suffix(')')?
        .parse()
        .ok()
}

fn attribute_id(id: u64) -> MeshVertexAttributeId {
    MeshVertexAttribute::new("prism_prewarm", id, VertexFormat::Float32).id
}

impl LayoutSpec {
    /// Serializable form of `layout` (`None` with an unreadable attribute id).
    pub fn from_layout(layout: &MeshVertexBufferLayoutRef) -> Option<Self> {
        let l = &layout.0;
        let vb = l.layout();
        let mut attributes = Vec::new();
        for (aid, a) in l.attribute_ids().iter().zip(&vb.attributes) {
            let id = attribute_id_u64(*aid)?;
            let name = KNOWN_ATTRIBUTES
                .iter()
                .find(|(k, _)| k.id == *aid)
                .map_or_else(|| id.to_string(), |(_, n)| (*n).to_string());
            attributes.push(AttributeSpec {
                id,
                name,
                format: format!("{:?}", a.format),
                offset: a.offset,
                location: a.shader_location,
            });
        }
        Some(Self {
            stride: vb.array_stride,
            per_instance: vb.step_mode == VertexStepMode::Instance,
            attributes,
            compression: l.get_attribute_compression().bits(),
        })
    }

    /// The layout back, interned in `layouts` (the same `Arc` the meshes use).
    pub fn to_layout(
        &self,
        layouts: &mut MeshVertexBufferLayouts,
    ) -> Option<MeshVertexBufferLayoutRef> {
        let mut ids = Vec::new();
        let mut attrs = Vec::new();
        for a in &self.attributes {
            let format = *FORMATS.iter().find(|f| format!("{f:?}") == a.format)?;
            ids.push(attribute_id(a.id));
            attrs.push(VertexAttribute {
                format,
                offset: a.offset,
                shader_location: a.location,
            });
        }
        let layout = MeshVertexBufferLayout::new(
            ids,
            VertexBufferLayout {
                array_stride: self.stride,
                step_mode: if self.per_instance {
                    VertexStepMode::Instance
                } else {
                    VertexStepMode::Vertex
                },
                attributes: attrs,
            },
            MeshAttributeCompressionFlags::from_bits_retain(self.compression),
        );
        Some(layouts.insert(layout))
    }
}

/// Hash of a material's type-erased key (`ErasedMaterialKey::new(data)`): the same value the
/// pre-warm computes for the asset prepared with that `bind_group_data`.
pub fn material_key_hash<T>(data: &T) -> u64
where
    T: Clone + Hash + PartialEq + Send + Sync + 'static,
{
    FixedHasher.hash_one(ErasedMaterialKey::new(data.clone()))
}

fn prepared_key_hash(key: &ErasedMaterialKey) -> u64 {
    FixedHasher.hash_one(key)
}

/// Pre-warm state of an asset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrewarmStats {
    /// Specializations replayed.
    pub specialized: u64,
    /// Entries dropped (unreadable layout, specialize error).
    pub failed: u64,
    /// Requests served (assets).
    pub assets: u64,
}

struct Request {
    asset: UntypedAssetId,
    entries: Vec<PrewarmEntry>,
    /// With no entry for the exact key, uses the type's entries with the asset's own key.
    any_key: bool,
    age: u32,
}

#[derive(Default)]
struct QueueInner {
    requests: Vec<Request>,
    stats: PrewarmStats,
}

/// Queue of pre-warm requests, shared by both worlds ([`install_prewarm`]).
#[derive(Resource, Clone, Default)]
pub struct PrewarmQueue(Arc<Mutex<QueueInner>>);

impl PrewarmQueue {
    fn lock(&self) -> MutexGuard<'_, QueueInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Requests the pre-warm of `asset` with `entries`. With `any_key = false` only the entries
    /// with the asset's key ([`material_key_hash`]) are replayed; with `true`, if none has it,
    /// every entry (of the type) is replayed with the asset's key.
    pub fn request(&self, asset: UntypedAssetId, entries: Vec<PrewarmEntry>, any_key: bool) {
        if entries.is_empty() {
            return;
        }
        self.lock().requests.push(Request {
            asset,
            entries,
            any_key,
            age: 0,
        });
    }

    /// Requests still queued (the material hasn't been prepared yet).
    pub fn pending(&self) -> usize {
        self.lock().requests.len()
    }

    /// Counters.
    pub fn stats(&self) -> PrewarmStats {
        self.lock().stats
    }
}

/// Registers the queue in both worlds and the render-world system. Idempotent.
pub fn install_prewarm(app: &mut App) -> PrewarmQueue {
    if let Some(q) = app.world().get_resource::<PrewarmQueue>() {
        return q.clone();
    }
    let q = PrewarmQueue::default();
    app.insert_resource(q.clone());
    if let Some(render) = app.get_sub_app_mut(crate::schedule::RenderApp) {
        use crate::schedule::{Render, RenderSystems};
        render.insert_resource(q.clone()).add_systems(
            Render,
            run_prewarm
                .after(RenderSystems::PrepareAssets)
                .before(RenderSystems::Specialize),
        );
    }
    q
}

/// How many frames a request waits for the `PreparedMaterial` before being dropped.
const MAX_AGE: u32 = 600;

fn run_prewarm(world: &mut World) {
    let Some(queue) = world.get_resource::<PrewarmQueue>().cloned() else {
        return;
    };
    let requests = std::mem::take(&mut queue.lock().requests);
    if requests.is_empty() {
        return;
    }
    let mut keep = Vec::new();
    let mut stats = PrewarmStats::default();
    for mut r in requests {
        let props = world
            .get_resource::<ErasedRenderAssets<PreparedMaterial>>()
            .and_then(|m| m.get(r.asset))
            .map(|p| p.properties.clone());
        let Some(props) = props else {
            r.age += 1;
            if r.age < MAX_AGE {
                keep.push(r);
            }
            continue;
        };
        let hash = prepared_key_hash(&props.material_key);
        let exact: Vec<&PrewarmEntry> = r.entries.iter().filter(|e| e.key_hash == hash).collect();
        let chosen: Vec<&PrewarmEntry> = if exact.is_empty() && r.any_key {
            r.entries.iter().collect()
        } else {
            exact
        };
        stats.assets += 1;
        for e in chosen {
            let Some(layout) = world.resource_scope(|_, mut l: Mut<MeshVertexBufferLayouts>| {
                e.layout.to_layout(&mut l)
            }) else {
                stats.failed += 1;
                continue;
            };
            let key = ErasedMaterialPipelineKey {
                type_id: asset_type_id(r.asset),
                mesh_key: ErasedMeshPipelineKey::new(MeshPipelineKey::from_bits_retain(e.mesh_key)),
                material_key: props.material_key.clone(),
            };
            let result = match e.pass {
                PrewarmPass::Main => props
                    .base_specialize
                    .map(|f| f(world, key, &layout, &props)),
                PrewarmPass::Prepass => props
                    .prepass_specialize
                    .map(|f| f(world, &key, &layout, &props)),
            };
            match result {
                Some(Ok(_)) => stats.specialized += 1,
                Some(Err(err)) => {
                    warn!("prism: pre-warm of {:?}: {err}", r.asset);
                    stats.failed += 1;
                }
                None => stats.failed += 1,
            }
        }
    }
    let mut q = queue.lock();
    q.requests.extend(keep);
    q.stats.specialized += stats.specialized;
    q.stats.failed += stats.failed;
    q.stats.assets += stats.assets;
}

fn asset_type_id(id: UntypedAssetId) -> TypeId {
    id.type_id()
}
