//! Medida do modo `Complexity` (prism-sjr.30; ver [`prism_debug::complexity`]): no modo, cada
//! pipeline `prism_material_*_main` novo tem o fragment composto na CPU com os defs da variante
//! (sem os `PRISM_DEBUG*`, mais os globais do `PipelineCache`), e o tamanho do WGSL vai para a
//! tabela. Uma medida nova re-especializa os materiais uma vez. Fora do modo, nada roda.

use bevy::prelude::*;
use prism_bevy_compat::pipelines::PipelineShaders;
use prism_bevy_compat::shader::compose;
use prism_debug::DebugView;
use prism_debug::complexity;
use prism_shader::ShaderDefVal;

fn uint_def(defs: &[ShaderDefVal], name: &str) -> Option<u32> {
    defs.iter().find_map(|d| match d {
        ShaderDefVal::UInt(n, v) if n == name => Some(*v),
        _ => None,
    })
}

/// `PostUpdate`: mede os pipelines novos do main pass no modo `Complexity`.
pub(crate) fn measure_complexity(world: &mut World, mut cursor: Local<usize>) {
    let Some(tap) = world.get_resource::<PipelineShaders>().cloned() else {
        return;
    };
    let (stages, next) = tap.stages_since(*cursor);
    *cursor = next;
    if prism_debug::debug_state().1 != DebugView::Complexity {
        return;
    }
    let globals = tap.global_defs().unwrap_or_default();
    let mut changed = false;
    for st in stages {
        if !st.label.starts_with("prism_material_") || !st.label.ends_with("_main") {
            continue;
        }
        // Só o fragment da variante de debug tem os defs `PRISM_DEBUG*`.
        let (Some(material), Some(view)) = (
            uint_def(&st.defs, "PRISM_DEBUG_MATERIAL"),
            uint_def(&st.defs, "PRISM_DEBUG_VIEW"),
        ) else {
            continue;
        };
        if view != DebugView::Complexity as u32 {
            continue;
        }
        let key = complexity::key(material, &st.defs);
        if complexity::bytes(key).is_some() {
            continue;
        }
        let mut defs = globals.clone();
        defs.extend(
            st.defs
                .iter()
                .filter(|d| !complexity::is_debug_def(d))
                .cloned(),
        );
        let shaders = world.resource::<Assets<Shader>>();
        let Ok(c) = compose(shaders, st.shader, &defs) else {
            continue;
        };
        debug!(
            "prism: complexidade de `{}`: {} bytes de WGSL",
            st.label,
            c.wgsl.len()
        );
        changed |= complexity::record(key, c.wgsl.len() as u32);
    }
    if changed {
        prism_debug::refresh_complexity(world);
    }
}
