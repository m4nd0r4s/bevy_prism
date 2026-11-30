//! Measurement for the `Complexity` mode (prism-sjr.30; see [`prism_debug::complexity`]): in this
//! mode, each new `prism_material_*_main` pipeline has its fragment composed on the CPU with the
//! variant's defs (without the `PRISM_DEBUG*` ones, plus the `PipelineCache` globals), and the WGSL
//! size goes into the table. A new measurement re-specializes the materials once. Outside the
//! mode, nothing runs.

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

/// `PostUpdate`: measures the new main-pass pipelines in `Complexity` mode.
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
        // `_main` (3D, also `_instanced_main`), `_2d` (`SurfaceMaterial2d`) and `_sprite`: the
        // main passes. Prepass, deferred and shadow variants have no debug fragment.
        if !st.label.starts_with("prism_material_")
            || !["_main", "_2d", "_sprite"]
                .iter()
                .any(|suffix| st.label.ends_with(suffix))
        {
            continue;
        }
        // Only the debug variant's fragment has the `PRISM_DEBUG*` defs.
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
            "prism: complexity of `{}`: {} bytes of WGSL",
            st.label,
            c.wgsl.len()
        );
        changed |= complexity::record(key, c.wgsl.len() as u32);
    }
    if changed {
        prism_debug::refresh_complexity(world);
    }
}
