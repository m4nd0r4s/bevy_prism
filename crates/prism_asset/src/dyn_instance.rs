//! `#[instance]` in a dynamic material: per-entity values without breaking batching.
//!
//! The typed derive generates a `<Type>Instance` component whose `GpuComponentArrayBuffer`
//! gathers the values of every entity into one shared buffer indexed by `MeshTag`
//! (`prism_material::instance`). A dynamic material has no Rust type, so the component is one:
//! [`DynamicInstance`] holds values **by name**, and [`update_dynamic_instances`] encodes them with
//! the layout of the entity's material (`<Name>Instance`, `storage` layout, the same bytes as the
//! typed component's `auto_pad` twin) into one array per definition module, at a stable handle
//! derived from the module name that the material binds at binding 100. In the shader:
//! `<name>::instance_at(in.tag).<field>`. The entities that share a material, a mesh and a
//! definition stay in one batch.
//!
//! An entity that has no value for a field reads the material's default for it (the
//! `instances: ( .. )` section of the `.mat.ron`, or the graph's `Instance` default). Changing an
//! entity's material moves its values to the other definition's array; a layout change of the
//! definition re-encodes every entity.

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::entity::EntityHashMap;
use bevy::mesh::MeshTag;
use bevy::platform::collections::AlignedVec;
use bevy::prelude::*;
use bevy::render::storage::{ShaderBuffer, ShaderBufferData};
use prism_bevy_compat::render::BufferUsages;
use prism_material::instance::instances_handle;

/// The stable handle of the instance array of a definition module: not the typed one's
/// (`instances_handle(<name>)`), so a typed material and a dynamic one with the same name never
/// write the same buffer.
pub(crate) fn array_handle(module: &str) -> Handle<ShaderBuffer> {
    instances_handle(&format!("dynamic/{module}"))
}

use crate::dynamic::{DynamicMaterial3d, DynamicSurfaceDef, DynamicSurfaceMaterial};
use crate::value::MatValue;

/// The values of an entity for its dynamic material's `#[instance]` fields, by name. The fields it
/// does not list read the material's default. `DynamicMaterial3d` requires it, so every entity of
/// a material with instance values has one (empty = all defaults).
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct DynamicInstance(pub Vec<(String, MatValue)>);

impl DynamicInstance {
    /// No values: every field reads the material's default.
    pub fn new() -> Self {
        Self::default()
    }

    /// With the value `value` for the field `name` (replacing an earlier one).
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<MatValue>) -> Self {
        self.set(name, value);
        self
    }

    /// Sets the value of the field `name`.
    pub fn set(&mut self, name: &str, value: impl Into<MatValue>) {
        let value = value.into();
        match self.0.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value,
            None => self.0.push((name.to_string(), value)),
        }
    }

    /// The value set for `name`, if any.
    pub fn get(&self, name: &str) -> Option<&MatValue> {
        self.0.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }
}

/// Marker type of the `MeshTag`s this module writes.
struct DynInstanceTags;

struct Array {
    stride: usize,
    data: Vec<u8>,
    entities: Vec<Entity>,
    /// Elements the buffer on the GPU holds (a power of two): a material's bind group points at
    /// the buffer, so it is only replaced (and the materials re-prepared) when this grows.
    capacity: usize,
}

/// The arrays (one per definition module) and where each entity is.
#[derive(Resource, Default)]
pub(crate) struct DynInstances {
    arrays: HashMap<String, Array>,
    of: EntityHashMap<(String, u32)>,
    /// The bytes the buffer of each module holds on the GPU (a change is a new GPU buffer).
    uploaded: HashMap<String, usize>,
}

impl DynInstances {
    /// Removes `entity` from its array by swapping the last element in; returns the entity that
    /// moved and its new tag. The module is marked dirty by the caller.
    fn remove(&mut self, entity: Entity) -> Option<(String, Option<(Entity, u32)>)> {
        let (module, tag) = self.of.remove(&entity)?;
        let array = self.arrays.get_mut(&module)?;
        let last = array.entities.len() as u32 - 1;
        array.entities.swap_remove(tag as usize);
        let n = array.stride;
        if tag != last {
            let (dst, src) = (tag as usize * n, last as usize * n);
            array.data.copy_within(src..src + n, dst);
        }
        array.data.truncate(last as usize * n);
        if tag == last {
            return Some((module, None));
        }
        let moved = array.entities[tag as usize];
        self.of.insert(moved, (module.clone(), tag));
        Some((module, Some((moved, tag))))
    }
}

/// The elements to allocate for `len` entities: a power of two, at least 4.
fn capacity_for(len: usize) -> usize {
    len.next_power_of_two().max(4)
}

fn buffer_data(array: Option<&Array>, stride: usize, capacity: usize) -> ShaderBufferData {
    let mut data = array.map(|a| a.data.clone()).unwrap_or_default();
    data.resize(capacity * stride.max(4), 0);
    let buffer_size = data.len() as u64;
    ShaderBufferData::Initialized {
        data: AlignedVec::from(data),
        buffer_size,
    }
}

fn new_buffer(stride: usize, module: &str) -> ShaderBuffer {
    ShaderBuffer {
        data: buffer_data(None, stride, capacity_for(0)),
        label: format!("{module} instances").into(),
        buffer_usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        asset_usage: RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        copy_on_resize: true,
    }
}

/// Creates the buffer of `def`'s instance array (one zeroed element) if it does not exist, so the
/// material can bind it before the first entity does.
pub(crate) fn ensure_buffer(world: &mut World, def: &DynamicSurfaceDef) {
    let (_, stride) = def.instance_layout();
    let stride = stride as usize;
    let bytes = capacity_for(0) * stride.max(4);
    let Some(mut buffers) = world.get_resource_mut::<Assets<ShaderBuffer>>() else {
        return;
    };
    let handle = array_handle(&def.module);
    // A layout change: an element of the new layout must fit in the buffer the material binds,
    // or the pipeline's minimum binding size is not met.
    if let Some(mut b) = buffers.get_mut(&handle) {
        let have = match &b.data {
            ShaderBufferData::Initialized { data, .. } => data.len(),
            _ => 0,
        };
        if have < bytes {
            b.data = buffer_data(None, stride, capacity_for(0));
        }
        return;
    }
    let _ = buffers.insert(handle.id(), new_buffer(stride, &def.module));
}

/// The bytes of one element for `inst` over `material`'s defaults.
fn encode(material: &DynamicSurfaceMaterial, inst: &DynamicInstance) -> Vec<u8> {
    let def = material.def();
    let values: Vec<MatValue> = def
        .instances
        .iter()
        .zip(material.instance_defaults())
        .map(|(decl, default)| {
            inst.get(&decl.name)
                .and_then(|v| v.coerce(&decl.ty))
                .unwrap_or_else(|| default.clone())
        })
        .collect();
    def.instance_bytes(&values)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn update_dynamic_instances(
    mut commands: Commands,
    mut state: ResMut<DynInstances>,
    mut materials: ResMut<Assets<DynamicSurfaceMaterial>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
    mut events: MessageReader<AssetEvent<DynamicSurfaceMaterial>>,
    all: Query<(
        Entity,
        &DynamicMaterial3d,
        &DynamicInstance,
        Option<&MeshTag>,
    )>,
    changed: Query<Entity, Or<(Changed<DynamicMaterial3d>, Changed<DynamicInstance>)>>,
    mut removed_material: RemovedComponents<DynamicMaterial3d>,
    mut removed_instance: RemovedComponents<DynamicInstance>,
) {
    let state = &mut *state;
    let tag_of = |t: u32| MeshTag::with_type::<DynInstanceTags>(t);
    // A material that loaded or changed may have another layout: look at every entity then.
    let everything = events
        .read()
        .any(|e| matches!(e, AssetEvent::Added { .. } | AssetEvent::Modified { .. }));
    let mut dirty: Vec<String> = Vec::new();
    let mark = |dirty: &mut Vec<String>, m: &str| {
        if !dirty.iter().any(|d| d == m) {
            dirty.push(m.to_string());
        }
    };
    // Entities that lost the component or were despawned.
    let gone: Vec<Entity> = removed_material
        .read()
        .chain(removed_instance.read())
        .filter(|e| all.get(*e).is_err())
        .collect();
    for e in gone {
        if let Some((module, moved)) = state.remove(e) {
            mark(&mut dirty, &module);
            if let Some((m, t)) = moved {
                commands.entity(m).try_insert(tag_of(t));
            }
        }
        commands.entity(e).try_remove::<MeshTag>();
    }
    let visit: Vec<Entity> = if everything {
        all.iter().map(|(e, ..)| e).collect()
    } else {
        changed.iter().collect()
    };
    for e in visit {
        let Ok((_, handle, inst, tag)) = all.get(e) else {
            continue;
        };
        let material = materials.get(&handle.0);
        let def = material.map(|m| m.def().clone());
        let Some((material, def)) = material.zip(def).filter(|(_, d)| !d.instances.is_empty())
        else {
            // No material yet, or one without instance values: not in any array.
            if let Some((module, moved)) = state.remove(e) {
                mark(&mut dirty, &module);
                if let Some((m, t)) = moved {
                    commands.entity(m).try_insert(tag_of(t));
                }
                commands.entity(e).try_remove::<MeshTag>();
            }
            continue;
        };
        let (_, stride) = def.instance_layout();
        let stride = stride as usize;
        // The module's layout changed: the old elements are not this layout any more.
        if state
            .arrays
            .get(&def.module)
            .is_some_and(|a| a.stride != stride)
            && let Some(old) = state.arrays.remove(&def.module)
        {
            for ent in old.entities {
                state.of.remove(&ent);
            }
            mark(&mut dirty, &def.module);
        }
        let bytes = encode(material, inst);
        // In another module's array: leave it.
        if state.of.get(&e).is_some_and(|(m, _)| *m != def.module)
            && let Some((module, moved)) = state.remove(e)
        {
            mark(&mut dirty, &module);
            if let Some((m, t)) = moved {
                commands.entity(m).try_insert(tag_of(t));
            }
        }
        state
            .arrays
            .entry(def.module.clone())
            .or_insert_with(|| Array {
                stride,
                data: Vec::new(),
                entities: Vec::new(),
                capacity: capacity_for(0),
            });
        let existing = state.of.get(&e).map(|(_, t)| *t);
        let array = state.arrays.get_mut(&def.module).expect("inserted above");
        let t = match existing {
            Some(t) => {
                let at = t as usize * stride;
                if array.data[at..at + stride] != bytes[..] {
                    array.data[at..at + stride].copy_from_slice(&bytes);
                    mark(&mut dirty, &def.module);
                }
                t
            }
            None => {
                let t = array.entities.len() as u32;
                array.data.extend_from_slice(&bytes);
                array.entities.push(e);
                state.of.insert(e, (def.module.clone(), t));
                mark(&mut dirty, &def.module);
                t
            }
        };
        if tag.is_none_or(|m| m.value != t) {
            commands.entity(e).try_insert(tag_of(t));
        }
    }
    let mut resized: Vec<String> = Vec::new();
    for module in dirty {
        let handle = array_handle(&module);
        let array = state.arrays.get_mut(&module);
        let (stride, len, was) = array.as_ref().map_or((4, 0, capacity_for(0)), |a| {
            (a.stride, a.entities.len(), a.capacity)
        });
        let capacity = capacity_for(len).max(was);
        let data = buffer_data(array.as_deref(), stride, capacity);
        let bytes = capacity * stride.max(4);
        if let Some(a) = array {
            a.capacity = capacity;
        }
        if let Some(mut b) = buffers.get_mut(&handle) {
            b.data = data;
        } else {
            let mut b = new_buffer(stride, &module);
            b.data = data;
            let _ = buffers.insert(handle.id(), b);
        }
        // A buffer of another size is a new GPU buffer: the bind groups that point at the old
        // one must be built again.
        if state.uploaded.insert(module.clone(), bytes) != Some(bytes) {
            resized.push(module);
        }
    }
    if !resized.is_empty() {
        let ids: Vec<_> = materials
            .iter()
            .filter(|(_, m)| resized.contains(&m.def().module))
            .map(|(id, _)| id)
            .collect();
        for id in ids {
            if let Some(m) = materials.get_mut(id) {
                m.into_inner();
            }
        }
    }
}
