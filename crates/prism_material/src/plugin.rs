//! Registro de surface materials: [`SurfaceMaterialAppExt::add_surface_material`]
//! (`docs/fase-3-design.md` §4.2) e a detecção do hook `vertex()` no módulo do usuário.

use std::hash::Hash;

use bevy::prelude::*;
use prism_bevy_compat::material::{Material, MaterialPlugin};
use prism_shader::GeneratedModulesAppExt;

use crate::PrismMaterialPlugin;
use crate::codegen::{SurfaceTemplateSpec, SurfaceUserModules, insert_templates};
use crate::material::SurfaceMaterial;

/// Extensão do [`App`] para registrar um surface material.
pub trait SurfaceMaterialAppExt {
    /// Registra `M` (implementado por `#[derive(SurfaceMaterial)]`): o
    /// [`PrismMaterialPlugin`] (se faltar), o `MaterialPlugin<M>`, os `GpuType`/globals usados,
    /// o módulo `prism_generated::<nome>`, os três shaders gerados e o módulo do usuário (com o
    /// hook `vertex()` detectado quando ele carrega ou muda). Chame depois dos `DefaultPlugins`.
    fn add_surface_material<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial + Material,
        M::Data: PartialEq + Eq + Hash + Clone;
}

impl SurfaceMaterialAppExt for App {
    fn add_surface_material<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial + Material,
        M::Data: PartialEq + Eq + Hash + Clone,
    {
        if !self.is_plugin_added::<PrismMaterialPlugin>() {
            self.add_plugins(PrismMaterialPlugin);
        }
        if self.is_plugin_added::<MaterialPlugin<M>>() {
            return self;
        }
        self.add_plugins(MaterialPlugin::<M>::default());
        M::register_types(self);
        if !self.world().contains_resource::<Assets<Shader>>() {
            return self;
        }
        let (module, source) = M::generated_module();
        self.register_wesl_module(&module, source);
        let spec = M::info().template_spec();
        let world = self.world_mut();
        {
            let mut shaders = world.resource_mut::<Assets<Shader>>();
            insert_templates(&mut shaders, &spec).unwrap_or_else(|e| panic!("{e}"));
        }
        let user = world
            .resource::<AssetServer>()
            .load::<Shader>(spec.user_asset.clone());
        world
            .get_resource_or_init::<SurfaceUserModules>()
            .0
            .push(user.clone());
        world
            .get_resource_or_init::<SurfaceHooks>()
            .0
            .push((spec, user));
        self
    }
}

/// Specs dos templates de cada surface material registrado, com o módulo do usuário.
#[derive(Resource, Default, Debug)]
pub struct SurfaceHooks(pub Vec<(SurfaceTemplateSpec, Handle<Shader>)>);

/// `true` se a fonte WESL declara `fn vertex(` fora de comentários de linha.
pub fn declares_vertex_hook(source: &str) -> bool {
    source.lines().any(|line| {
        let code = line.split("//").next().unwrap_or("");
        let mut rest = code;
        while let Some(p) = rest.find("fn") {
            let before_ok = p == 0
                || !rest[..p]
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
            let after = &rest[p + 2..];
            if before_ok && after.starts_with(char::is_whitespace) {
                let name = after.trim_start();
                if let Some(tail) = name.strip_prefix("vertex")
                    && tail.trim_start().starts_with('(')
                {
                    return true;
                }
            }
            rest = after;
        }
        false
    })
}

/// Quando um módulo de usuário carrega ou muda, regera os templates se o hook `vertex()`
/// apareceu ou sumiu (o Bevy recompila os pipelines que dependem deles).
pub(crate) fn sync_vertex_hooks(
    mut events: MessageReader<AssetEvent<Shader>>,
    hooks: Option<ResMut<SurfaceHooks>>,
    mut shaders: ResMut<Assets<Shader>>,
) {
    let Some(mut hooks) = hooks else {
        events.clear();
        return;
    };
    let changed: Vec<AssetId<Shader>> = events
        .read()
        .filter_map(|e| match e {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id } => Some(*id),
            _ => None,
        })
        .collect();
    if changed.is_empty() {
        return;
    }
    for (spec, user) in hooks.0.iter_mut() {
        if !changed.contains(&user.id()) {
            continue;
        }
        let Some(src) = shaders.get(user.id()).map(|s| s.source.as_str().to_owned()) else {
            continue;
        };
        let hook = declares_vertex_hook(&src);
        if hook != spec.vertex_hook {
            spec.vertex_hook = hook;
            if let Err(e) = insert_templates(&mut shaders, spec) {
                error!("{e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::declares_vertex_hook;

    #[test]
    fn detects_vertex_hook() {
        assert!(declares_vertex_hook(
            "fn vertex(in: VertexInput) -> VertexOut {"
        ));
        assert!(declares_vertex_hook(
            "fn  vertex (in: VertexInput, v: ptr<function, V>)"
        ));
        assert!(!declares_vertex_hook("// fn vertex(in: VertexInput)"));
        assert!(!declares_vertex_hook("fn vertex_helper(x: f32) -> f32"));
        assert!(!declares_vertex_hook(
            "fn surface(in: SurfaceInput) -> Surface"
        ));
        assert!(!declares_vertex_hook(
            "let default_vertex = myfn vertex(1);"
        ));
    }
}
