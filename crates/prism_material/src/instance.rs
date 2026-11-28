//! `#[instance]`: parâmetros por entidade sem quebrar o batching (prism-aov.13,
//! `docs/phase-3-design.md` §4.4).
//!
//! Para um material `Rock` com `#[instance] wetness: f32`, o derive gera o componente
//! `RockInstance { pub wetness: f32 }` que implementa o trait `GpuComponentArrayBuffer` do Bevy
//! 0.20 (A6) com `QueryFilter = Changed<Self>` (o `Out` é um gêmeo `GpuType` com padding). O
//! `prism_bevy_compat::instance_array` (porte do plugin do Bevy, com remoção tolerante) junta os
//! componentes de todas as entidades num `ShaderBuffer` partilhado e dá a cada entidade um
//! `MeshTag` com o índice dela; o material liga esse buffer no binding
//! [`INSTANCE_BINDING`] e o módulo gerado declara
//!
//! ```wesl
//! @group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<RockInstance>;
//! fn instance_at(tag: u32) -> RockInstance { return instances[tag]; }
//! ```
//!
//! No shader: `rock::instance_at(in.tag).wetness` (`SurfaceInput.tag`/`VertexInput.tag` já são o
//! `MeshTag`). Como o material, o mesh e o pipeline são os mesmos, as entidades continuam no mesmo
//! lote (um multi-draw; verificado em `tests/surface_instance.rs`).
//!
//! O `AsBindGroup` do material não tem acesso ao `World`: o buffer tem um **handle estável**
//! derivado do nome do material ([`instances_handle`]).
//!
//! Limitações herdadas do desenho do Bevy: um `#[instance]` por entidade; um `MeshTag` do usuário
//! é sobrescrito (com aviso); o buffer inteiro é reenviado quando alguma instância muda;
//! uma entidade **sem** o componente lê `instances[0]` (a primeira entidade registrada, ou zeros).
//! O valor do campo `#[instance]` no próprio material é ignorado.

use std::marker::PhantomData;

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_bevy_compat::instance_array::PrismComponentArrayPlugin;
use prism_bevy_compat::material::{GpuComponentArrayBuffer, ShaderBuffer};

/// `@binding` do buffer de instâncias no grupo do material (§4.2).
pub const INSTANCE_BINDING: u32 = 100;

/// Handle estável (UUID derivado do nome do material) do buffer de instâncias.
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

/// Registra o array de `C` no buffer [`instances_handle`]`(material)` (idempotente). Chamado
/// pelo código gerado em `add_surface_material`.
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
