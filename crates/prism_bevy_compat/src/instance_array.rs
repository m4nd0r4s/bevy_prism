//! Buffer de componentes por entidade indexado pelo `MeshTag` (base do `#[instance]` dos
//! surface materials, prism-aov.13).
//!
//! Porte do `GpuComponentArrayBufferPlugin` do Bevy 0.20.1
//! (`bevy_render/gpu_component_array_buffer.rs`), com o **mesmo** contrato (o trait
//! [`GpuComponentArrayBuffer`], um `ShaderBuffer` partilhado, `MeshTag` = índice no array,
//! remoção por swap) e duas diferenças:
//!
//! - **Remoção tolerante:** no Bevy, despachar no mesmo frame várias entidades com o componente
//!   faz o `update_components` enfileirar `insert(MeshTag)` numa entidade "deslocada" que também
//!   foi despachada, e o comando entra em pânico ("Entity despawned"). Aqui os `MeshTag` usam
//!   `try_insert` e uma entidade removida que nunca entrou no array é ignorada.
//! - **Handle dado por quem registra** ([`PrismComponentArrayPlugin::new`]): o `AsBindGroup` do
//!   material (sem acesso ao `World`) liga um handle estável.

use std::marker::PhantomData;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::mesh::MeshTag;
use bevy::platform::collections::AlignedVec;
use bevy::prelude::*;
use bevy::render::gpu_component_array_buffer::GpuComponentArrayBuffer;
use bevy::render::storage::{ShaderBuffer, ShaderBufferData};

/// Plugin que mantém o [`PrismComponentArray<C>`] no `PostUpdate`.
pub struct PrismComponentArrayPlugin<C: GpuComponentArrayBuffer> {
    buffer: Handle<ShaderBuffer>,
    _m: PhantomData<fn() -> C>,
}

impl<C: GpuComponentArrayBuffer> PrismComponentArrayPlugin<C> {
    /// O array de `C` no `ShaderBuffer` de `buffer` (criado/substituído no `build`).
    pub fn new(buffer: Handle<ShaderBuffer>) -> Self {
        Self {
            buffer,
            _m: PhantomData,
        }
    }
}

/// Os dados de `C` de todas as entidades, na ordem dos `MeshTag`.
#[derive(Resource)]
pub struct PrismComponentArray<C: GpuComponentArrayBuffer> {
    /// O buffer ligado pelos materiais.
    pub buffer: Handle<ShaderBuffer>,
    /// Bytes dos `C::Out`, na ordem dos tags.
    data: Vec<u8>,
    entity_to_tag: EntityHashMap<u32>,
    tag_to_entity: Vec<Entity>,
    _m: PhantomData<fn() -> C>,
}

impl<C: GpuComponentArrayBuffer> PrismComponentArray<C> {
    /// Número de entidades no array.
    pub fn len(&self) -> usize {
        self.tag_to_entity.len()
    }

    /// Sem entidades?
    pub fn is_empty(&self) -> bool {
        self.tag_to_entity.is_empty()
    }

    /// `MeshTag` (índice) de `entity`.
    pub fn tag(&self, entity: Entity) -> Option<u32> {
        self.entity_to_tag.get(&entity).copied()
    }

    fn set(&mut self, tag: u32, data: C::Out) {
        let n = size_of::<C::Out>();
        let at = tag as usize * n;
        self.data[at..at + n].copy_from_slice(bytemuck::bytes_of(&data));
    }

    fn push(&mut self, entity: Entity, data: C::Out) -> u32 {
        let tag = self.tag_to_entity.len() as u32;
        self.data.extend_from_slice(bytemuck::bytes_of(&data));
        self.tag_to_entity.push(entity);
        self.entity_to_tag.insert(entity, tag);
        tag
    }

    /// Remove `entity` trocando o último elemento para o lugar dele; devolve a entidade
    /// deslocada e o novo tag dela.
    fn remove(&mut self, entity: Entity) -> Option<(Entity, u32)> {
        let tag = self.entity_to_tag.remove(&entity)?;
        let last = self.tag_to_entity.len() as u32 - 1;
        self.tag_to_entity.swap_remove(tag as usize);
        let n = size_of::<C::Out>();
        if tag != last {
            let (dst, src) = (tag as usize * n, last as usize * n);
            self.data.copy_within(src..src + n, dst);
        }
        self.data.resize(last as usize * n, 0);
        if tag == last {
            return None;
        }
        let moved = self.tag_to_entity[tag as usize];
        self.entity_to_tag.insert(moved, tag);
        Some((moved, tag))
    }

    fn shader_buffer_data(&self) -> ShaderBufferData {
        let data = if self.data.is_empty() {
            AlignedVec::from(vec![0u8; size_of::<C::Out>()])
        } else {
            AlignedVec::from(self.data.clone())
        };
        let buffer_size = data.len() as u64;
        ShaderBufferData::Initialized { data, buffer_size }
    }
}

impl<C: GpuComponentArrayBuffer> Plugin for PrismComponentArrayPlugin<C> {
    fn build(&self, app: &mut App) {
        let array = PrismComponentArray::<C> {
            buffer: self.buffer.clone(),
            data: Vec::new(),
            entity_to_tag: EntityHashMap::default(),
            tag_to_entity: Vec::new(),
            _m: PhantomData,
        };
        let buffer = ShaderBuffer {
            data: array.shader_buffer_data(),
            label: C::label(),
            buffer_usage: C::buffer_usage(),
            asset_usage: RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
            copy_on_resize: true,
        };
        let inserted = app
            .world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(self.buffer.id(), buffer);
        if let Err(e) = inserted {
            error!("prism: buffer de instâncias não criado: {e}");
        }
        app.insert_resource(array)
            .add_systems(PostUpdate, update_component_array::<C>);
    }
}

/// Entidades com `C` alterado (e o `MeshTag` atual delas).
type ChangedComponents<'w, 's, C> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static MeshTag>,
        <C as GpuComponentArrayBuffer>::QueryData,
    ),
    <C as GpuComponentArrayBuffer>::QueryFilter,
>;

fn update_component_array<C: GpuComponentArrayBuffer>(
    mut commands: Commands,
    query: ChangedComponents<C>,
    mut array: ResMut<PrismComponentArray<C>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut removed: RemovedComponents<C>,
    mut processed: Local<EntityHashSet>,
) {
    processed.clear();
    let mut dirty = false;
    let tag_of = |t: u32| MeshTag::with_type::<PrismComponentArray<C>>(t);
    for (entity, maybe_tag, item) in &query {
        processed.insert(entity);
        match C::extract_component(item) {
            None => {
                if let Some((moved, t)) = array.remove(entity) {
                    commands.entity(moved).try_insert(tag_of(t));
                }
                commands.entity(entity).try_remove::<MeshTag>();
                dirty = true;
            }
            Some(data) => {
                if let Some(t) = array.tag(entity) {
                    array.set(t, data);
                    if maybe_tag.is_none_or(|m| m.value != t) {
                        commands.entity(entity).try_insert(tag_of(t));
                    }
                } else {
                    if maybe_tag.is_some() {
                        warn!(
                            "prism: a entidade {entity:?} já tinha um `MeshTag`; o `#[instance]` \
                             o substituiu"
                        );
                    }
                    let t = array.push(entity, data);
                    commands.entity(entity).try_insert(tag_of(t));
                }
                dirty = true;
            }
        }
    }
    for entity in removed.read().filter(|e| !processed.contains(e)) {
        if let Some((moved, t)) = array.remove(entity) {
            commands.entity(moved).try_insert(tag_of(t));
            dirty = true;
        }
    }
    if dirty && let Some(mut buf) = buffers.get_mut(&array.buffer) {
        buf.data = array.shader_buffer_data();
    }
}
