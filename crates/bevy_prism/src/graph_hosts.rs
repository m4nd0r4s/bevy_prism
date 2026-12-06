//! The particle modules as hosts of `kind: Particle` graphs (proposal §3.4, session G8): mirrors
//! `ParticleModuleRegistry` into `prism_asset`'s [`GraphHosts`], so a graph is checked against the
//! module's layout and the editor's palette lists its fields. (The post effects are mirrored by
//! `prism_asset` itself; `prism_asset` does not depend on the particle crates.)

use bevy::prelude::*;
use prism_asset::{GraphHosts, host_ty};
use prism_nodes::{HostKind, HostLayout, HostParam, HostSchema, Ty, ty_from_wgsl};
use prism_particles::ParticleModuleRegistry;
use prism_particles::fields::{FieldType, ModuleEntry};

/// Adds the mirror of the particle module registry to the app (part of `PrismPlugins` with the
/// `vfx` and `graph` features).
pub struct PrismGraphHostsPlugin;

impl Plugin for PrismGraphHostsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GraphHosts>()
            .add_systems(PostUpdate, sync_particle_hosts);
    }
}

/// The host a registered particle module is.
pub fn particle_host(e: &ModuleEntry) -> HostSchema {
    let mut h = HostSchema::new(HostKind::Particle, e.name, e.type_path);
    for f in &e.fields {
        match &f.ty {
            FieldType::Param(t) => match t {
                prism_asset::MatType::Texture { optional } => {
                    h.textures.push((f.name.to_string(), *optional));
                }
                t => {
                    if let Some(ty) = host_ty(t) {
                        h.params.push(HostParam {
                            name: f.name.to_string(),
                            ty,
                            range: f.range.map(|(a, b)| (a as f32, b as f32)),
                        });
                    }
                }
            },
            FieldType::Curve => h.curves.push((f.name.to_string(), Ty::F32)),
            FieldType::CurveVec2 => h.curves.push((f.name.to_string(), Ty::VEC2)),
            FieldType::CurveVec3 => h.curves.push((f.name.to_string(), Ty::VEC3)),
            FieldType::Gradient => h.gradients.push(f.name.to_string()),
            FieldType::Struct { .. } => {}
        }
    }
    h.bindable = e.bindable.iter().map(|(n, _)| n.to_string()).collect();
    h.layout = Some(HostLayout {
        path: format!("{}::{}", e.layout.module, e.layout.struct_name),
        attributes: e
            .layout
            .attributes()
            .into_iter()
            .filter_map(|a| Some((a.name, ty_from_wgsl(&a.wgsl)?)))
            .collect(),
    });
    h
}

fn sync_particle_hosts(
    registry: Option<Res<ParticleModuleRegistry>>,
    mut hosts: ResMut<GraphHosts>,
) {
    let Some(registry) = registry.filter(|r| r.is_changed()) else {
        return;
    };
    for e in registry.entries() {
        hosts.register(particle_host(e));
    }
}
