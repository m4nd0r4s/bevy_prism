//! Modo de visualização `Complexity` (prism-sjr.30, `docs/fase-4-design.md` §4.5): a cor de cada
//! material vem do tamanho do WGSL composto do fragment do main pass **da variante**.
//!
//! O `specialize` (render world) não compõe shaders. Por isso o tamanho é medido no main world
//! (o `prism_material` compõe a raiz de cada pipeline `prism_material_*_main` visto no modo, com
//! os defs da variante sem os `PRISM_DEBUG*`) e publicado nesta tabela, por
//! `(id do material, hash dos defs da variante)`. O `specialize_debug` lê a tabela e põe o
//! tamanho (KB) no def [`DEF`]; enquanto não há medida, o def é 0 (cinza escuro). Uma medida nova
//! avança a época da [`DebugKey`](crate::DebugKey) ([`refresh_complexity`](crate::refresh_complexity)),
//! e os materiais re-especializam uma vez.

use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use bevy::platform::collections::HashMap;
use prism_shader::ShaderDefVal;

/// Def com o tamanho (KB, arredondado para cima) do WGSL composto da variante.
pub const DEF: &str = "PRISM_DEBUG_COMPLEXITY";

static TABLE: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);

fn def_name(d: &ShaderDefVal) -> &str {
    match d {
        ShaderDefVal::Bool(n, _) | ShaderDefVal::Int(n, _) | ShaderDefVal::UInt(n, _) => n,
    }
}

/// `true` para os defs da variante de debug (`PRISM_DEBUG*`), que não entram na chave.
pub fn is_debug_def(d: &ShaderDefVal) -> bool {
    def_name(d).starts_with("PRISM_DEBUG")
}

/// Chave da tabela: o id do material ([`name_id`](crate::name_id)) e os defs do fragment da
/// variante, sem os `PRISM_DEBUG*`, na ordem do descritor.
pub fn key(material_id: u32, defs: &[ShaderDefVal]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    material_id.hash(&mut h);
    for d in defs.iter().filter(|d| !is_debug_def(d)) {
        d.hash(&mut h);
    }
    h.finish()
}

/// Tamanho medido (bytes do WGSL composto) para `key`.
pub fn bytes(key: u64) -> Option<u32> {
    TABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .and_then(|t| t.get(&key).copied())
}

/// Grava uma medida; `true` se for nova ou diferente.
pub fn record(key: u64, bytes: u32) -> bool {
    let mut t = TABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    t.get_or_insert_with(HashMap::default).insert(key, bytes) != Some(bytes)
}

/// Valor do def [`DEF`] para um tamanho: KB arredondado para cima (0 = sem medida).
pub fn kb(bytes: Option<u32>) -> u32 {
    bytes.map_or(0, |b| b.div_ceil(1024).max(1))
}

/// Medidas na tabela (testes e inspector).
pub fn len() -> usize {
    TABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map_or(0, HashMap::len)
}
