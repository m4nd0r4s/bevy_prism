//! Inspetor de thread de compute (`docs/phase-4-design.md` §4.4): o relatório. A leitura dos
//! bindings do job antes/depois do dispatch é do `prism_compute` (que conhece os jobs e a
//! reflection), que preenche [`ThreadReport::bindings`].

use bevy::math::UVec3;
use bevy::prelude::*;

use crate::watch::WatchValue;

/// Elemento `linear(gid)` de um `var<storage>` do job, lido antes e depois do dispatch.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadBinding {
    /// Nome do binding no shader.
    pub name: String,
    /// Tipo WGSL do elemento.
    pub element_type: String,
    /// Índice do elemento lido.
    pub index: u64,
    /// Bytes do elemento no frame anterior ao dispatch (`None`: ainda não lido).
    pub before: Option<Vec<u8>>,
    /// Bytes do elemento depois do dispatch (o buffer inteiro lido no fim do frame `frame`).
    pub after: Option<Vec<u8>>,
    /// Frame do main world da leitura `after` (`before` é a leitura anterior a ela).
    pub frame: u32,
    /// Campos (`nome`, offset em bytes, tipo WGSL) do elemento, se for um struct conhecido.
    pub fields: Vec<(String, u32, String)>,
}

impl ThreadBinding {
    /// Os bytes de `which` (antes/depois) como um `T` (`None` sem dados ou tamanho errado).
    pub fn read<T: bytemuck::AnyBitPattern>(bytes: Option<&Vec<u8>>) -> Option<T> {
        let b = bytes?;
        (b.len() == size_of::<T>()).then(|| bytemuck::pod_read_unaligned(b))
    }
}

/// Relatório do inspetor de thread (um frame).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadReport {
    /// Job escolhido.
    pub job: Entity,
    /// `global_invocation_id` escolhido.
    pub gid: UVec3,
    /// Frame do main world que pediu a leitura.
    pub frame: u32,
    /// Invocações que chamaram `debug::select_thread` e eram a thread escolhida (0 se o kernel
    /// não usa `debug::select_thread`).
    pub hits: u32,
    /// Valores de `debug::watch_*` da thread.
    pub watch: Vec<(u32, WatchValue)>,
    /// Elementos dos bindings de storage do job (preenchido pelo `prism_compute`).
    pub bindings: Vec<ThreadBinding>,
}
