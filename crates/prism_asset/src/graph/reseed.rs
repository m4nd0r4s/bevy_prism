//! A material that follows its graph while the graph is being edited (session G6, prism-c9z.57).
//!
//! The editor changes a graph's properties and settings in memory; the materials that came from
//! that graph (a `.pgraph` loaded as a material, or a `.mat.ron` with `graph:`) must follow
//! without a save and a reload. [`reseed_material`] rebuilds one from the new [`GraphSeed`] the way
//! the loader would, and keeps what the user set on it: a value that differs from the old
//! default stays (an override of a `.mat.ron`, a tweak in the Materials panel), a value that was
//! still the old default takes the new one. The new material has the new definition when the
//! layout changed (a new `def` id: the pipelines rebuild once and the gate keeps the last good
//! version drawing until the new one validates), and the same one when only a default changed (a
//! uniform write: 0 pipelines).

use bevy::asset::AssetPath;
use bevy::prelude::*;

use crate::chain::ChainFile;
use crate::dynamic::{DynamicSurfaceMaterial, GraphSeed, build_dynamic_with_graph};
use crate::error::MatError;
use crate::value::{MatValue, Section};

/// The default `seed` gives the value `name`.
fn default_of<'a>(seed: &'a GraphSeed, name: &str) -> Option<&'a MatValue> {
    seed.params
        .iter()
        .chain(&seed.variants)
        .chain(&seed.instances)
        .find(|(n, ..)| n == name)
        .map(|(.., v)| v)
}

/// `old`, rebuilt for the layout and defaults of `seed` (see the [module](self)). `old_seed` is
/// what `old` was built from: without it every value takes the new default.
pub fn reseed_material(
    old: &DynamicSurfaceMaterial,
    old_seed: Option<&GraphSeed>,
    seed: &GraphSeed,
) -> Result<DynamicSurfaceMaterial, MatError> {
    let file = AssetPath::from(seed.path.clone());
    let chain = [ChainFile {
        path: file,
        src: format!("( graph: {:?} )", seed.path),
    }];
    let mut m = build_dynamic_with_graph(&chain, &mut |_| Handle::default(), seed)?;
    for (name, section, value) in old.read() {
        match section {
            Section::Root => {
                if old_seed.is_some_and(|s| s.blend != old.blend()) {
                    m.set_blend(old.blend());
                }
            }
            Section::Textures => {
                if matches!(value, MatValue::Texture(Some(_))) {
                    let _ = m.set(&name, value);
                }
            }
            _ => {
                let was_default = old_seed
                    .and_then(|s| default_of(s, &name))
                    .is_none_or(|d| *d == value);
                if !was_default {
                    // A value whose type or enum changed does not fit any more: it is dropped.
                    let _ = m.set(&name, value);
                }
            }
        }
    }
    Ok(m)
}

/// Replaces the dynamic materials `swaps` (each `(asset, its rebuilt material)`) **atomically for
/// the renderer**.
///
/// A new definition (a new layout) has a new generated module, and Bevy hears of the module and
/// of the material through two different events. When a file reloads, the material changes first
/// and the module a frame later (`sync_defs` runs after the asset events), which is a frame where
/// the new material is drawn with the old module: harmless while the new buffer is not smaller
/// than the old one, and a wgpu validation error (the app quits) when it is. So the module is
/// registered **here, before the material is replaced**: both events are sent in the same
/// `PostUpdate` and extracted together. [`sync_defs`](crate::dynamic) then finds the definition
/// registered and does nothing.
///
/// One case is left to `sync_defs`: another live asset still uses the module with the old
/// definition (two materials of the same name with different layouts). Registering the new
/// definition in place would break that one, so the new one is given a module of its own by the
/// usual rename, a frame later.
pub fn swap_materials(
    world: &mut World,
    swaps: Vec<(AssetId<DynamicSurfaceMaterial>, DynamicSurfaceMaterial)>,
) {
    use crate::dynamic::{DynamicDefs, register_def};
    let replaced: Vec<AssetId<DynamicSurfaceMaterial>> = swaps.iter().map(|(id, _)| *id).collect();
    for (id, new) in swaps {
        let def = new.def().clone();
        let old_id = world
            .get_resource::<DynamicDefs>()
            .and_then(|d| d.get(&def.module));
        let shared = old_id.is_some_and(|old| {
            old != def.id()
                && world
                    .resource::<Assets<DynamicSurfaceMaterial>>()
                    .iter()
                    .any(|(other, m)| {
                        !replaced.contains(&other)
                            && m.def().module == def.module
                            && m.def().id() == old
                    })
        });
        if !shared {
            register_def(world, &def);
        }
        if let Some(mut slot) = world
            .resource_mut::<Assets<DynamicSurfaceMaterial>>()
            .get_mut(id)
        {
            *slot = new;
        }
    }
}
