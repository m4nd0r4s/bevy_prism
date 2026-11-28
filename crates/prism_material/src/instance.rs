//! `#[instance]`: per-entity parameters without breaking batching (prism-aov.13,
//! `docs/phase-3-design.md` §4.4).
//!
//! For a `Rock` material with `#[instance] wetness: f32`, the derive generates the component
//! `RockInstance { pub wetness: f32 }`, which implements Bevy 0.20's `GpuComponentArrayBuffer`
//! trait (A6) with `QueryFilter = Changed<Self>` (`Out` is a padded `GpuType` twin). The
//! `prism_bevy_compat::instance_array` (a port of Bevy's plugin, with tolerant removal) gathers
//! the components of all entities into a shared `ShaderBuffer` and gives each entity a
//! `MeshTag` with its index; the material binds that buffer at binding
//! [`INSTANCE_BINDING`] and the generated module declares
//!
//! ```wesl
//! @group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<RockInstance>;
//! fn instance_at(tag: u32) -> RockInstance { return instances[tag]; }
//! ```
//!
//! In the shader: `rock::instance_at(in.tag).wetness` (`SurfaceInput.tag`/`VertexInput.tag` are
//! already the `MeshTag`). Since the material, mesh and pipeline are the same, the entities stay
//! in the same batch (one multi-draw; verified in `tests/surface_instance.rs`).
//!
//! The material's `AsBindGroup` has no access to the `World`: the buffer has a **stable handle**
//! derived from the material name ([`instances_handle`]).
//!
//! Limitations inherited from Bevy's design: one `#[instance]` per entity; a user `MeshTag`
//! is overwritten (with a warning); the whole buffer is re-uploaded when any instance changes;
//! an entity **without** the component reads `instances[0]` (the first registered entity, or
//! zeros). The value of the `#[instance]` field on the material itself is ignored.

use std::marker::PhantomData;

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_bevy_compat::instance_array::PrismComponentArrayPlugin;
use prism_bevy_compat::material::{GpuComponentArrayBuffer, ShaderBuffer};

/// `@binding` of the instance buffer in the material group (§4.2).
pub const INSTANCE_BINDING: u32 = 100;

/// Stable handle (UUID derived from the material name) of the instance buffer.
pub fn instances_handle(material: &str) -> Handle<ShaderBuffer> {
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = format!("prism_instances/{material}");
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x494e_5354_414e_4345, key.as_bytes());
    Handle::Uuid(
        Uuid::from_u128(((hi as u128) << 64) | lo as u128),
        PhantomData,
    )
}

/// Registers the array of `C` in the buffer [`instances_handle`]`(material)` (idempotent).
/// Called by the generated code in `add_surface_material`.
pub fn add_instance_buffer<C: GpuComponentArrayBuffer>(app: &mut App, material: &str) {
    if app.is_plugin_added::<PrismComponentArrayPlugin<C>>()
        || !app.world().contains_resource::<Assets<ShaderBuffer>>()
    {
        return;
    }
    app.add_plugins(PrismComponentArrayPlugin::<C>::new(instances_handle(
        material,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_are_stable_and_distinct() {
        assert_eq!(instances_handle("rock"), instances_handle("rock"));
        assert_ne!(instances_handle("rock"), instances_handle("grass"));
    }
}
