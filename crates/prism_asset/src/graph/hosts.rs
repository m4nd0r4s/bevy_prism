//! The typed hosts of the post and particle targets (proposal §3.4, session G8): what the Rust
//! types that own a `kind: Post` or `kind: Particle` graph's layout offer ([`GraphHosts`]), and the
//! check that runs when either side changes (a graph is compiled, a host is registered).
//!
//! A host is registered by the crate that owns the trait: the post effects are read here from
//! `PostEffectRegistry`, the particle modules by `bevy_prism` from `ParticleModuleRegistry`
//! (`GraphHosts::register`). A graph that names a host nobody registered is not checked (the
//! binding validation and naga still report what is wrong, mapped to the node).

use std::collections::HashMap;

use bevy::prelude::*;
use prism_material::fields::{MatSchema, MatType, Section};
use prism_material::post::PostEffectRegistry;
use prism_nodes::{
    GraphDiagnostic, HostKind, HostParam, HostSchema, Kind, Ty, host::check as check_graph_host,
};
use prism_shader::ShaderError;

use super::library::NodeLibrary;
use super::registry::{GraphDiagnostics, GraphRegistry};
use super::systems::shader_diagnostic;

/// The hosts a graph can name, by kind and name. Filled by the registries of the host crates;
/// read by the check and by the editor's palette.
#[derive(Resource, Default, Debug, Clone)]
pub struct GraphHosts {
    schemas: Vec<HostSchema>,
    generation: u64,
}

impl GraphHosts {
    /// Registers `schema`, replacing the host of the same kind and name. Counts as a change only
    /// when the schema differs from what was there.
    pub fn register(&mut self, schema: HostSchema) {
        match self
            .schemas
            .iter_mut()
            .find(|s| s.kind == schema.kind && s.name == schema.name)
        {
            Some(s) if *s == schema => {}
            Some(s) => {
                *s = schema;
                self.generation += 1;
            }
            None => {
                self.schemas.push(schema);
                self.generation += 1;
            }
        }
    }

    /// The host `name` of `kind`.
    pub fn find(&self, kind: HostKind, name: &str) -> Option<&HostSchema> {
        self.schemas
            .iter()
            .find(|s| s.kind == kind && s.name == name)
    }

    /// Every registered host.
    pub fn all(&self) -> &[HostSchema] {
        &self.schemas
    }

    /// Counts the changes (what a mirror of the hosts compares).
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// The type of a `MatType` in a graph property, for the types a post effect's fields have.
pub fn host_ty(t: &MatType) -> Option<Ty> {
    Some(match t {
        MatType::F32 => Ty::F32,
        MatType::U32 => Ty::U32,
        MatType::I32 => Ty::I32,
        MatType::Vec2 => Ty::VEC2,
        MatType::Vec3 => Ty::VEC3,
        MatType::Vec4 => Ty::VEC4,
        MatType::Color => Ty::Color,
        MatType::Mat4 => Ty::Mat(4),
        MatType::Bool => Ty::BOOL,
        _ => return None,
    })
}

/// The schema of a field list (`MatSchema`) as a host: params, textures and variants.
pub fn host_from_schema(kind: HostKind, type_path: &str, schema: &MatSchema) -> HostSchema {
    let mut h = HostSchema::new(kind, schema.name, type_path);
    for f in &schema.fields {
        match (f.section, &f.ty) {
            (Section::Params, t) => {
                if let Some(ty) = host_ty(t) {
                    h.params.push(HostParam {
                        name: f.name.to_string(),
                        ty,
                        range: f.range.map(|(a, b)| (a as f32, b as f32)),
                    });
                }
            }
            (Section::Textures, MatType::Texture { optional }) => {
                h.textures.push((f.name.to_string(), *optional));
            }
            (Section::Variants, t @ (MatType::Bool | MatType::U32 | MatType::I32)) => {
                if let Some(ty) = host_ty(t) {
                    h.variants.push((f.name.to_string(), ty));
                }
            }
            _ => {}
        }
    }
    h
}

/// Mirrors `PostEffectRegistry` into [`GraphHosts`] when an effect is registered.
pub(super) fn sync_post_hosts(
    registry: Option<Res<PostEffectRegistry>>,
    mut hosts: ResMut<GraphHosts>,
) {
    let Some(registry) = registry.filter(|r| r.is_changed()) else {
        return;
    };
    for e in registry.entries() {
        let Some(schema) = &e.schema else { continue };
        let mut h = host_from_schema(HostKind::Post, e.type_path, schema);
        h.name = e.name.to_string();
        let r = e.info.reads;
        for (on, name) in [
            (r.depth, "depth"),
            (r.normal, "normal"),
            (r.motion, "motion"),
        ] {
            if on {
                h.reads.push(name.to_string());
            }
        }
        hosts.register(h);
    }
}

/// Runs the host check on every hosted graph whose compile or host changed, and puts the result
/// in [`GraphDiagnostics`] and out as `ShaderError`s (each once).
pub(super) fn check_graph_hosts(
    registry: Res<GraphRegistry>,
    hosts: Res<GraphHosts>,
    library: Res<NodeLibrary>,
    mut diags: ResMut<GraphDiagnostics>,
    mut out: MessageWriter<ShaderError>,
    mut done: Local<HashMap<String, (u64, u64, u64)>>,
    mut raised: Local<HashMap<String, Vec<GraphDiagnostic>>>,
) {
    let snapshot = library.snapshot();
    for (file, seen) in registry.hosted() {
        let Some(graph) = &seen.graph else { continue };
        let kind = match graph.kind {
            Kind::Post => HostKind::Post,
            Kind::Particle { .. } => HostKind::Particle,
            _ => continue,
        };
        let Some(name) = graph.host.as_deref() else {
            continue;
        };
        let key = (seen.version, hosts.generation(), library.generation());
        if done.get(&file) == Some(&key) {
            continue;
        }
        let Some(host) = hosts.find(kind, name) else {
            // Nobody registered it (yet): checked when it is.
            continue;
        };
        done.insert(file.clone(), key);
        let mut list = check_graph_host(graph, &snapshot, host);
        for d in &mut list {
            d.attach_source(&file, &seen.text);
        }
        let before = raised.get(&file).cloned().unwrap_or_default();
        for d in &list {
            if !before.contains(d) {
                out.write(ShaderError(shader_diagnostic(d, &file)));
            }
            diags.push(&file, d.clone());
        }
        raised.insert(file, list);
    }
}
