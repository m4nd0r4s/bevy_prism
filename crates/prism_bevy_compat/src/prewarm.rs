//! Pre-warm de pipelines de material (`docs/phase-4-design.md` §3.4, B3).
//!
//! No Mac a compilação de pipelines é síncrona (B1): a primeira aparição de um material (ou de
//! uma variante) custa um engasgo no frame. O pre-warm reproduz a especialização **pelo mesmo
//! caminho do Bevy** (`base_specialize`/`prepass_specialize` das `MaterialProperties` do asset,
//! que entram no mesmo `SpecializedMeshPipelines`), com a chave e o layout de vértice gravados
//! de uma execução anterior; a primeira aparição real acha o pipeline pronto.
//!
//! - [`LayoutSpec`]: o `MeshVertexBufferLayout` em forma serializável (ids e nomes dos
//!   atributos, formatos, offsets, stride), e a volta pelo `MeshVertexBufferLayouts` do render
//!   world (que deduplica por valor, então o layout reconstruído é o **mesmo** `Arc`).
//! - [`material_key_hash`]: o hash da chave apagada do material (`ErasedMaterialKey`), estável
//!   entre execuções do mesmo binário; é o que liga uma entrada gravada a um asset preparado.
//! - [`PrewarmQueue`]: pedidos do main world (asset + entradas) atendidos no render world,
//!   depois de `PrepareAssets` e antes de `Specialize`, quando o `PreparedMaterial` existe.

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

/// Pass de uma entrada: o pipeline do main pass (`base_specialize`) ou o de prepass, que cobre
/// também as sombras e o G-buffer do deferred (`prepass_specialize`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrewarmPass {
    /// Main pass (forward/transparente).
    Main,
    /// Prepass, sombras e deferred.
    Prepass,
}

/// Um atributo de vértice gravado.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AttributeSpec {
    /// Id do `MeshVertexAttribute` (`Mesh::ATTRIBUTE_POSITION` = 0, ...).
    pub id: u64,
    /// Nome legível (`Position`, `Normal`, `Uv0`, ...; o id para atributos próprios).
    pub name: String,
    /// Formato (`Float32x3`, ...).
    pub format: String,
    /// Offset em bytes.
    pub offset: u64,
    /// `@location` no shader.
    pub location: u32,
}

/// Um `MeshVertexBufferLayout` em forma serializável.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LayoutSpec {
    /// Stride em bytes.
    pub stride: u64,
    /// `true` = `VertexStepMode::Instance`.
    pub per_instance: bool,
    /// Atributos, na ordem do layout.
    pub attributes: Vec<AttributeSpec>,
    /// `MeshAttributeCompressionFlags` (bits).
    pub compression: u8,
}

/// Uma especialização gravada.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PrewarmEntry {
    /// [`material_key_hash`] do `bind_group_data` do material.
    pub key_hash: u64,
    /// Bits do `MeshPipelineKey`.
    pub mesh_key: u64,
    /// Layout de vértice.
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

/// O `u64` de um `MeshVertexAttributeId` (o campo é privado; o `Debug` é `MeshVertexAttributeId(n)`).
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
    /// Forma serializável de `layout` (`None` com um id de atributo ilegível).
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

    /// O layout de volta, internado em `layouts` (o mesmo `Arc` que as meshes usam).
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

/// Hash da chave apagada (`ErasedMaterialKey::new(data)`) de um material: o mesmo valor que
/// o pre-warm calcula para o asset preparado com esse `bind_group_data`.
pub fn material_key_hash<T>(data: &T) -> u64
where
    T: Clone + Hash + PartialEq + Send + Sync + 'static,
{
    FixedHasher.hash_one(ErasedMaterialKey::new(data.clone()))
}

fn prepared_key_hash(key: &ErasedMaterialKey) -> u64 {
    FixedHasher.hash_one(key)
}

/// Estado do pre-warm de um asset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrewarmStats {
    /// Especializações reproduzidas.
    pub specialized: u64,
    /// Entradas descartadas (layout ilegível, erro do specialize).
    pub failed: u64,
    /// Pedidos atendidos (assets).
    pub assets: u64,
}

struct Request {
    asset: UntypedAssetId,
    entries: Vec<PrewarmEntry>,
    /// Sem entrada com a chave exata, usa as do tipo com a chave do próprio asset.
    any_key: bool,
    age: u32,
}

#[derive(Default)]
struct QueueInner {
    requests: Vec<Request>,
    stats: PrewarmStats,
}

/// Fila de pedidos de pre-warm, partilhada pelos dois mundos ([`install_prewarm`]).
#[derive(Resource, Clone, Default)]
pub struct PrewarmQueue(Arc<Mutex<QueueInner>>);

impl PrewarmQueue {
    fn lock(&self) -> MutexGuard<'_, QueueInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Pede o pre-warm de `asset` com `entries`. Com `any_key = false` só as entradas com a
    /// chave do asset ([`material_key_hash`]) são reproduzidas; com `true`, se nenhuma tiver,
    /// todas as entradas (do tipo) são reproduzidas com a chave do asset.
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

    /// Pedidos ainda na fila (o material ainda não foi preparado).
    pub fn pending(&self) -> usize {
        self.lock().requests.len()
    }

    /// Contadores.
    pub fn stats(&self) -> PrewarmStats {
        self.lock().stats
    }
}

/// Registra a fila nos dois mundos e o sistema do render world. Idempotente.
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

/// Quantos frames um pedido espera o `PreparedMaterial` antes de ser descartado.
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
                    warn!("prism: pre-warm de {:?}: {err}", r.asset);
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
