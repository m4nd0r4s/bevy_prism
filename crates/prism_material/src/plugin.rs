//! Surface material registration: [`SurfaceMaterialAppExt::add_surface_material`]
//! (`docs/phase-3-design.md` §4.2) and detection of the `vertex()` hook and the `Varyings` in the
//! user module, through the WESL AST ([`reflect_user_module`]).

use std::hash::Hash;

use bevy::asset::RecursiveDependencyLoadState;
use bevy::prelude::*;
use prism_bevy_compat::material::{Material, MaterialPlugin};
use prism_shader::GeneratedModulesAppExt;

use crate::PrismMaterialPlugin;
use crate::codegen::{
    SurfaceTemplateSpec, SurfaceUserModules, UserHooks, insert_templates, reflect_user_module,
};
use crate::consumer::{
    MaterialConsumers, MaterialGraphReport, check_material_lag, sync_material_consumers,
};
use crate::material::SurfaceMaterial;
use prism_compute::PrismComputeSystems;

/// [`App`] extension to register a surface material.
pub trait SurfaceMaterialAppExt {
    /// Registers `M` (implemented by `#[derive(SurfaceMaterial)]`): the
    /// [`PrismMaterialPlugin`] (if missing), the `MaterialPlugin<M>`, the `GpuType`s/globals used,
    /// the module `prism_generated::<name>`, the three generated shaders and the user module (with
    /// the `vertex()` hook detected when it loads or changes). Call it after `DefaultPlugins`.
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
        // Phase 4 (inspector): read/write by name for every registered type.
        let shader = M::info().template_spec().user_asset.to_string();
        self.world_mut()
            .get_resource_or_init::<crate::types::SurfaceMaterialTypes>()
            .push(crate::types::entry_of::<M>(shader));
        // Phase 5 §5.6: quarantine (GPU error attributed to the material → error material).
        crate::error_material::add::<M>(self);
        // Phase 4 §4.1: name of the debug id and the "touch" that re-specializes when debug is
        // turned on.
        prism_debug::register_material(self, M::NAME, touch_materials::<M>);
        // Graph (prism-aov.15): one consumer per asset and the one-frame-lag warning.
        self.init_resource::<MaterialConsumers<M>>()
            .init_resource::<MaterialGraphReport>()
            .add_systems(
                PostUpdate,
                sync_material_consumers::<M>.before(PrismComputeSystems::Graph),
            );
        if !self
            .world()
            .contains_resource::<MaterialLagCheckInstalled>()
        {
            self.insert_resource(MaterialLagCheckInstalled).add_systems(
                PostUpdate,
                check_material_lag.after(PrismComputeSystems::Graph),
            );
        }
        if !self.world().contains_resource::<Assets<Shader>>() {
            return self;
        }
        let (module, source) = M::generated_module();
        self.register_wesl_module(&module, source);
        let spec = M::info().template_spec();
        if M::info().reads_scene_color && M::info().prepass {
            warn!(
                "surface material `{}`: `reads_scene_color` with `prepass = true`: the material \
                 goes into the prepass and `bevy_prism::scene::depth*`/`normal` read its own \
                 surface; use #[material(reads_scene_color, prepass = false)] \
                 (docs/phase-5-design.md §3.1)",
                M::NAME
            );
        }
        // Fail early (template marker, invalid path), even though the insertion is deferred.
        crate::codegen::generate(&spec).unwrap_or_else(|e| panic!("{e}"));
        let world = self.world_mut();
        let user = world
            .resource::<AssetServer>()
            .load::<Shader>(spec.user_asset.clone());
        world
            .get_resource_or_init::<SurfaceUserModules>()
            .0
            .push(user.clone());
        world
            .get_resource_or_init::<SurfaceValidation>()
            .0
            .push(UserModuleLayout {
                user: user.id(),
                material: M::NAME,
                file: spec.user_asset.clone(),
                bindings: M::bindings(),
                globals: M::globals(),
                model: M::info().model,
            });
        register_templates(world, spec, user);
        self
    }
}

/// Materials (names in [`SurfaceHooks`]) whose templates wait for the user module to load
/// (prism-0cz.31, `docs/phase-5-design.md` §5.7). A template in `Assets<Shader>` before the module
/// it imports makes Bevy's `ShaderCache` log "unresolved import" if a pipeline compiles in that
/// window; with the template absent, the pipeline just waits for the shader (no warning).
#[derive(Resource, Default, Debug)]
pub struct PendingTemplates(pub Vec<String>);

/// The user module and its dependencies have loaded (or the load failed: then the templates go
/// in so the error shows up). A shader put directly into `Assets<Shader>` (outside the
/// `AssetServer`) counts as loaded.
pub fn user_module_ready(world: &World, user: &Handle<Shader>) -> bool {
    match world
        .resource::<AssetServer>()
        .get_recursive_dependency_load_state(user.id())
    {
        Some(RecursiveDependencyLoadState::Loaded | RecursiveDependencyLoadState::Failed(_)) => {
            true
        }
        Some(_) => false,
        None => world.resource::<Assets<Shader>>().contains(user.id()),
    }
}

/// Registers `spec` (with the user module `user`) in [`SurfaceHooks`] and inserts the templates:
/// right away if the module has loaded ([`user_module_ready`], with the hooks read from the
/// source); otherwise once it loads ([`PendingTemplates`], `flush_pending_templates`). Used by
/// the typed material and by `DynamicSurfaceMaterial` (and by the new Phase 5 templates).
pub fn register_templates(world: &mut World, spec: SurfaceTemplateSpec, user: Handle<Shader>) {
    let name = spec.name.clone();
    world
        .get_resource_or_init::<SurfaceHooks>()
        .0
        .push((spec, user));
    let mut pending = world.get_resource_or_init::<PendingTemplates>();
    if !pending.0.contains(&name) {
        pending.0.push(name);
    }
    flush_pending_templates(world);
}

/// Inserts the pending templates whose user module has already loaded, with the hooks
/// (`vertex()`, `Varyings`) read from the source.
pub(crate) fn flush_pending_templates(world: &mut World) {
    let Some(pending) = world.get_resource::<PendingTemplates>() else {
        return;
    };
    if pending.0.is_empty() {
        return;
    }
    let names = pending.0.clone();
    let mut done = Vec::new();
    for name in names {
        let Some((spec, user)) = world
            .get_resource::<SurfaceHooks>()
            .and_then(|h| h.0.iter().find(|(s, _)| s.name == name).cloned())
        else {
            done.push(name);
            continue;
        };
        if !user_module_ready(world, &user) {
            continue;
        }
        let src = world
            .resource::<Assets<Shader>>()
            .get(user.id())
            .map(|s| s.source.as_str().to_owned());
        let spec = match src.as_deref().map(user_hooks) {
            Some(Ok(h)) => spec.with_hooks(&h),
            Some(Err((h, e))) => {
                error!(
                    "surface material `{}` ({}): {e}",
                    spec.name, spec.user_asset
                );
                spec.with_hooks(&h)
            }
            None => spec,
        };
        if let Err(e) = insert_templates(&mut world.resource_mut::<Assets<Shader>>(), &spec) {
            error!("{e}");
        }
        if let Some(mut hooks) = world.get_resource_mut::<SurfaceHooks>()
            && let Some(entry) = hooks.0.iter_mut().find(|(s, _)| s.name == name)
        {
            entry.0 = spec;
        }
        done.push(name);
    }
    world
        .resource_mut::<PendingTemplates>()
        .0
        .retain(|n| !done.contains(n));
}

/// `check_material_lag` has already been installed (one for all material types).
#[derive(Resource)]
pub(crate) struct MaterialLagCheckInstalled;

/// Template specs of each registered surface material, with the user module.
#[derive(Resource, Default, Debug)]
pub struct SurfaceHooks(pub Vec<(SurfaceTemplateSpec, Handle<Shader>)>);

/// The generated layout of each registered surface material, to validate the user module when
/// it loads or changes ([`crate::codegen::validate`], prism-aov.27).
#[derive(Resource, Default, Debug)]
pub struct SurfaceValidation(pub Vec<UserModuleLayout>);

/// The generated layout of a material (an entry of [`SurfaceValidation`]).
#[derive(Clone, Debug)]
pub struct UserModuleLayout {
    /// The user module.
    pub user: AssetId<Shader>,
    /// Material name (`prism_generated::<name>`).
    pub material: &'static str,
    /// Asset path of the user module (the file in the diagnostics).
    pub file: String,
    /// Generated bindings.
    pub bindings: Vec<crate::material::MaterialBinding>,
    /// Names of the `MaterialGlobals`.
    pub globals: Vec<&'static str>,
    /// Shading model (`Custom` validates the `light()`/`ambient()` signatures).
    pub model: crate::material::ShadingModel,
}

impl UserModuleLayout {
    /// The diagnostics of the user module `source` against this layout: bindings
    /// ([`validate_user_module`](crate::codegen::validate::validate_user_module)) and, with
    /// `model = Custom`, the light@1 signatures
    /// ([`validate_light_functions`](crate::codegen::validate::validate_light_functions)).
    pub fn validate(&self, source: &str) -> Vec<prism_shader::ShaderDiagnostic> {
        let mut out = crate::codegen::validate::validate_user_module(
            source,
            &self.file,
            self.material,
            &self.bindings,
            &self.globals,
        );
        if self.model == crate::material::ShadingModel::Custom {
            out.extend(crate::codegen::validate::validate_light_functions(
                source,
                &self.file,
                self.material,
            ));
        }
        out
    }
}

/// Diagnostics from the last validation of each material's user module (by name; empty =
/// ok). They also go to the log (`error!`) and, with `PrismShaderPlugin`, to the
/// [`ShaderError`](prism_shader::ShaderError) message.
#[derive(Resource, Default, Debug)]
pub struct SurfaceDiagnostics(
    pub std::collections::HashMap<&'static str, Vec<prism_shader::ShaderDiagnostic>>,
);

/// Validates the user modules that loaded or changed against the generated layout.
pub(crate) fn validate_user_modules(
    mut events: MessageReader<AssetEvent<Shader>>,
    layouts: Option<Res<SurfaceValidation>>,
    shaders: Res<Assets<Shader>>,
    mut diagnostics: ResMut<SurfaceDiagnostics>,
    errors: Option<ResMut<Messages<prism_shader::ShaderError>>>,
) {
    let Some(layouts) = layouts else {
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
    let mut errors = errors;
    for l in layouts.0.iter().filter(|l| changed.contains(&l.user)) {
        let Some(src) = shaders.get(l.user).map(|s| s.source.as_str()) else {
            continue;
        };
        let found = l.validate(src);
        if diagnostics.0.get(l.material) == Some(&found) {
            continue;
        }
        for d in &found {
            error!("{d}");
            if let Some(m) = errors.as_mut() {
                m.write(prism_shader::ShaderError(d.clone()));
            }
        }
        diagnostics.0.insert(l.material, found);
    }
}

/// Registers the user module binding validation
/// ([`crate::codegen::validate::validate_user_module`]) with the
/// [`ShaderGate`](prism_shader::ShaderGate): a `.wesl` that compiles but does not match the
/// generated layout is also rejected on hot reload (`docs/phase-4-design.md` §3.2).
pub(crate) fn install_gate_validator(app: &mut App) {
    app.world_mut()
        .get_resource_or_init::<prism_shader::ShaderGate>()
        .add_validator(Box::new(|world, id, shader| {
            let Some(layouts) = world.get_resource::<SurfaceValidation>() else {
                return Vec::new();
            };
            layouts
                .0
                .iter()
                .filter(|l| l.user == id)
                .flat_map(|l| l.validate(shader.source.as_str()))
                .collect()
        }));
    install_gate_preview(app);
}

/// Registers the template preview (prism-sjr.23) with the
/// [`ShaderGate`](prism_shader::ShaderGate): when the user module changes the `vertex()` hook or
/// the `Varyings`, the gate validates the new source against the templates regenerated from the
/// new spec (the same ones [`sync_vertex_hooks`] inserts afterwards, if the source is accepted),
/// not against the old ones.
fn install_gate_preview(app: &mut App) {
    app.world_mut()
        .get_resource_or_init::<prism_shader::ShaderGate>()
        .add_preview(Box::new(|world, id, shader| {
            let Some(hooks) = world.get_resource::<SurfaceHooks>() else {
                return Vec::new();
            };
            let Ok(new_hooks) = user_hooks(shader.source.as_str()) else {
                // Not parseable: the compiler will report the error with the current templates.
                return Vec::new();
            };
            let mut out = Vec::new();
            for (spec, _) in hooks.0.iter().filter(|(_, u)| u.id() == id) {
                if new_hooks == spec.hooks() {
                    continue;
                }
                let spec = spec.clone().with_hooks(&new_hooks);
                let Ok(generated) = crate::codegen::generate(&spec) else {
                    continue;
                };
                for pass in crate::codegen::TemplatePass::ALL {
                    out.push((
                        crate::codegen::template_handle(&spec.name, pass).id(),
                        Shader::from_wesl(
                            generated.get(pass).to_string(),
                            crate::codegen::template_asset_path(&spec.name, pass),
                        ),
                    ));
                }
            }
            out
        }));
}

/// Hooks of the user module: reflection through the AST ([`reflect_user_module`]); if the module
/// cannot be parsed (a syntax error, which Bevy's compiler will report with file and line), it
/// falls back to the text scan ([`declares_vertex_hook`]) without varyings.
pub fn user_hooks(source: &str) -> Result<UserHooks, (UserHooks, String)> {
    reflect_user_module(source).map_err(|e| {
        (
            UserHooks {
                vertex_hook: declares_vertex_hook(source),
                varyings: Vec::new(),
                ambient_hook: false,
            },
            e.to_string(),
        )
    })
}

/// `true` if the WESL source declares `fn vertex(` outside line comments (text scan; only the
/// fallback of [`user_hooks`]).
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

/// When a user module loads or changes, regenerates the templates if the `vertex()` hook or the
/// `Varyings` changed (Bevy recompiles the pipelines that depend on them).
pub(crate) fn sync_vertex_hooks(
    mut events: MessageReader<AssetEvent<Shader>>,
    hooks: Option<ResMut<SurfaceHooks>>,
    pending: Option<Res<PendingTemplates>>,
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
        // Still pending: `flush_pending_templates` inserts it with the hooks once it loads.
        if pending.as_ref().is_some_and(|p| p.0.contains(&spec.name)) {
            continue;
        }
        let Some(src) = shaders.get(user.id()).map(|s| s.source.as_str().to_owned()) else {
            continue;
        };
        let hooks = match user_hooks(&src) {
            Ok(h) => h,
            Err((fallback, e)) => {
                error!(
                    "surface material `{}` ({}): {e}",
                    spec.name, spec.user_asset
                );
                fallback
            }
        };
        if hooks != spec.hooks() {
            *spec = spec.clone().with_hooks(&hooks);
            if let Err(e) = insert_templates(&mut shaders, spec) {
                error!("{e}");
            }
        }
    }
}

/// Marks all `M` assets as modified (`AssetMut::into_inner`, B9): Bevy re-reads
/// `bind_group_data()` (with the new `DebugKey`) and re-specializes.
pub fn touch_materials<M: Material>(world: &mut World) {
    touch_materials_of::<M>(world);
}

/// Like [`touch_materials`], for any asset (the dynamic material of `prism_asset`).
pub fn touch_materials_of<A: Asset>(world: &mut World) {
    let Some(mut assets) = world.get_resource_mut::<Assets<A>>() else {
        return;
    };
    let ids: Vec<AssetId<A>> = assets.ids().collect();
    for id in ids {
        if let Some(m) = assets.get_mut(id) {
            m.into_inner();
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
