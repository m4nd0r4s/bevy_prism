//! Set-level binding: a [`Vfx`] parameter bound to a module's `#[param]` field
//! ([`VfxEmitter::bind`](crate::VfxEmitter::bind), `bind: { "speed": "scale" }` in a `.vfx.ron`).
//!
//! A module asset is shared by every player of its `Vfx` (one emitter type is one arena and one
//! params uniform), so a bound field takes **one value for the whole effect**: the Vfx's default for
//! the parameter, or what [`VfxSetParams`] says. The write goes through the module's by-name
//! `set_field` (the schema of `#[derive(ParticleModule)]`), so a change is a uniform write, never a
//! pipeline rebuild. A value that is already there is not written.
//!
//! For a value that differs **per player**, read the parameter from `in.instance.params` in the
//! module's WESL (the parameters are packed there, see [`Vfx::param_slots`](crate::Vfx::param_slots))
//! or bind it to a track.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_particles::ParticleModuleRegistry;
use prism_particles::fields::FieldType;

use crate::params::ParamValue;
use crate::vfx::Vfx;

/// Values of the parameters for a whole `Vfx` (every player), the ones bound to module fields read.
///
/// ```
/// use bevy::prelude::*;
/// use prism_vfx::{Vfx, VfxSetParams};
/// let mut set = VfxSetParams::default();
/// let mut vfxs = Assets::<Vfx>::default();
/// let explosion = vfxs.add(Vfx::new().param("scale", 1.0f32));
/// set.set(&explosion, "scale", 2.0f32);
/// assert_eq!(set.get(explosion.id(), "scale").and_then(|v| v.as_f32()), Some(2.0));
/// ```
#[derive(Resource, Default, Debug, Clone)]
pub struct VfxSetParams {
    map: HashMap<AssetId<Vfx>, Vec<(String, ParamValue)>>,
}

impl VfxSetParams {
    /// Sets the parameter `name` of `vfx` for every player (and every module field bound to it).
    pub fn set(
        &mut self,
        vfx: &Handle<Vfx>,
        name: impl Into<String>,
        value: impl Into<ParamValue>,
    ) {
        let (name, value) = (name.into(), value.into());
        let v = self.map.entry(vfx.id()).or_default();
        match v.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => v.push((name, value)),
        }
    }

    /// The set-level value of `name`, if one was set.
    pub fn get(&self, vfx: AssetId<Vfx>, name: &str) -> Option<ParamValue> {
        self.map
            .get(&vfx)?
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
    }

    /// Forgets the set-level values of `vfx` (the defaults apply again).
    pub fn clear(&mut self, vfx: &Handle<Vfx>) {
        self.map.remove(&vfx.id());
    }
}

/// Writes the bound parameters into the module assets.
pub(crate) fn apply(world: &mut World) {
    if world
        .get_resource::<Assets<Vfx>>()
        .is_none_or(|a| a.is_empty())
    {
        return;
    }
    if !world.contains_resource::<ParticleModuleRegistry>() {
        return;
    }
    let work: Vec<(
        bevy::asset::UntypedAssetId,
        &'static str,
        String,
        ParamValue,
    )> = {
        let vfxs = world.resource::<Assets<Vfx>>();
        let set = world.get_resource::<VfxSetParams>();
        let mut out = Vec::new();
        for (id, vfx) in vfxs.iter() {
            for (_, e) in &vfx.emitters {
                for (field, param) in &e.binds {
                    let Some(def) = vfx.params.iter().find(|d| d.name == *param) else {
                        continue;
                    };
                    let value = set
                        .and_then(|s| s.get(id, param))
                        .filter(|v| v.ty() == def.default.ty())
                        .unwrap_or(def.default);
                    out.push((
                        e.emitter.module().id(),
                        e.emitter.module_name(),
                        field.clone(),
                        value,
                    ));
                }
            }
        }
        out
    };
    if work.is_empty() {
        return;
    }
    world.resource_scope(|world, registry: Mut<ParticleModuleRegistry>| {
        for (id, module, field, value) in work {
            let Some(entry) = registry.find(module) else {
                continue;
            };
            let Some(FieldType::Param(ty)) = entry.field(&field).map(|f| f.ty.clone()) else {
                warn_once!("Vfx binding: the module `{module}` has no `#[param]` field `{field}`");
                continue;
            };
            let Some(v) = value.to_field(&ty) else {
                warn_once!(
                    "Vfx binding: `{module}.{field}` is a {} and cannot take a {}",
                    ty.describe(),
                    value.ty().name()
                );
                continue;
            };
            // `NoAsset` (not loaded yet) is fine: it applies the frame it exists.
            let _ = entry.set(world, id, &field, &v);
        }
    });
}
