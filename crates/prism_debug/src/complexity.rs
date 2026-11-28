//! The `Complexity` visualization mode (prism-sjr.30, `docs/phase-4-design.md` §4.5): each
//! material's color comes from the size of the composed main-pass fragment WGSL **of the
//! variant**.
//!
//! `specialize` (render world) does not compose shaders. So the size is measured in the main world
//! (`prism_material` composes the root of every `prism_material_*_main` pipeline seen in this
//! mode, with the variant's defs minus the `PRISM_DEBUG*` ones) and published in this table, keyed
//! by `(material id, hash of the variant's defs)`. `specialize_debug` reads the table and puts the
//! size (KB) in the [`DEF`] def; while there is no measurement, the def is 0 (dark gray). A new
//! measurement advances the epoch of the [`DebugKey`](crate::DebugKey) (`refresh_complexity`, with
//! the `debug` feature), and the materials re-specialize once.

use std::hash::{Hash, Hasher};
use std::sync::Mutex;

use bevy::platform::collections::HashMap;
use prism_shader::ShaderDefVal;

/// Def holding the size (KB, rounded up) of the variant's composed WGSL.
pub const DEF: &str = "PRISM_DEBUG_COMPLEXITY";

static TABLE: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);

fn def_name(d: &ShaderDefVal) -> &str {
    match d {
        ShaderDefVal::Bool(n, _) | ShaderDefVal::Int(n, _) | ShaderDefVal::UInt(n, _) => n,
    }
}

/// `true` for the debug variant's defs (`PRISM_DEBUG*`), which do not enter the key.
pub fn is_debug_def(d: &ShaderDefVal) -> bool {
    def_name(d).starts_with("PRISM_DEBUG")
}

/// Table key: the material id ([`name_id`](crate::name_id)) and the variant's fragment defs,
/// minus the `PRISM_DEBUG*` ones, in descriptor order.
pub fn key(material_id: u32, defs: &[ShaderDefVal]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    material_id.hash(&mut h);
    for d in defs.iter().filter(|d| !is_debug_def(d)) {
        d.hash(&mut h);
    }
    h.finish()
}

/// Measured size (bytes of composed WGSL) for `key`.
pub fn bytes(key: u64) -> Option<u32> {
    TABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .and_then(|t| t.get(&key).copied())
}

/// Records a measurement; `true` if it is new or different.
pub fn record(key: u64, bytes: u32) -> bool {
    let mut t = TABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    t.get_or_insert_with(HashMap::default).insert(key, bytes) != Some(bytes)
}

/// Value of the [`DEF`] def for a size: KB rounded up (0 = not measured).
pub fn kb(bytes: Option<u32>) -> u32 {
    bytes.map_or(0, |b| b.div_ceil(1024).max(1))
}

/// Measurements in the table (tests and inspector).
pub fn len() -> usize {
    TABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map_or(0, HashMap::len)
}
