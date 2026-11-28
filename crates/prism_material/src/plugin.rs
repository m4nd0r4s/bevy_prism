//! Registro de surface materials: [`SurfaceMaterialAppExt::add_surface_material`]
//! (`docs/phase-3-design.md` §4.2) e a detecção do hook `vertex()` e dos `Varyings` no módulo do
//! usuário, pela AST do WESL ([`reflect_user_module`]).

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
        // Fase 4 (inspector): leitura/escrita por nome de todo tipo registrado.
        let shader = M::info().template_spec().user_asset.to_string();
        self.world_mut()
            .get_resource_or_init::<crate::types::SurfaceMaterialTypes>()
            .push(crate::types::entry_of::<M>(shader));
        // Fase 5 §5.6: quarentena (erro de GPU atribuído ao material → material de erro).
        crate::error_material::add::<M>(self);
        // Fase 4 §4.1: nome do id de debug e o "toque" que re-especializa ao ligar o debug.
        prism_debug::register_material(self, M::NAME, touch_materials::<M>);
        // Grafo (prism-aov.15): consumidor por asset e aviso de atraso de um frame.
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
                "surface material `{}`: `reads_scene_color` com `prepass = true`: o material entra \
                 no prepass e `bevy_prism::scene::depth*`/`normal` leem a própria superfície; use \
                 #[material(reads_scene_color, prepass = false)] (docs/phase-5-design.md §3.1)",
                M::NAME
            );
        }
        // Falha cedo (marcador de template, caminho inválido), mesmo com a inserção adiada.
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

/// Materiais (nomes em [`SurfaceHooks`]) cujos templates esperam o módulo do usuário carregar
/// (prism-0cz.31, `docs/phase-5-design.md` §5.7). Um template no `Assets<Shader>` antes do módulo
/// que ele importa faz o `ShaderCache` do Bevy logar "unresolved import" se um pipeline compilar
/// nesse intervalo; com o template ausente, o pipeline só espera o shader (sem aviso).
#[derive(Resource, Default, Debug)]
pub struct PendingTemplates(pub Vec<String>);

/// O módulo do usuário e as dependências dele carregaram (ou o load falhou: aí os templates
/// entram para o erro aparecer). Um shader posto direto no `Assets<Shader>` (fora do
/// `AssetServer`) conta como carregado.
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

/// Registra `spec` (com o módulo do usuário `user`) em [`SurfaceHooks`] e insere os templates:
/// já, se o módulo carregou ([`user_module_ready`], com os hooks lidos da fonte); senão quando
/// ele carregar ([`PendingTemplates`], `flush_pending_templates`). Usado pelo tipado e pelo
/// `DynamicSurfaceMaterial` (e pelos templates novos da Fase 5).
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

/// Insere os templates pendentes cujo módulo do usuário já carregou, com os hooks (`vertex()`,
/// `Varyings`) lidos da fonte.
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

/// O `check_material_lag` já foi instalado (um para todos os tipos de material).
#[derive(Resource)]
pub(crate) struct MaterialLagCheckInstalled;

/// Specs dos templates de cada surface material registrado, com o módulo do usuário.
#[derive(Resource, Default, Debug)]
pub struct SurfaceHooks(pub Vec<(SurfaceTemplateSpec, Handle<Shader>)>);

/// O layout gerado de cada surface material registrado, para validar o módulo do usuário quando
/// ele carrega ou muda ([`crate::codegen::validate`], prism-aov.27).
#[derive(Resource, Default, Debug)]
pub struct SurfaceValidation(pub Vec<UserModuleLayout>);

/// O layout gerado de um material (uma entrada de [`SurfaceValidation`]).
#[derive(Clone, Debug)]
pub struct UserModuleLayout {
    /// O módulo do usuário.
    pub user: AssetId<Shader>,
    /// Nome do material (`prism_generated::<nome>`).
    pub material: &'static str,
    /// Caminho de asset do módulo do usuário (o arquivo dos diagnósticos).
    pub file: String,
    /// Bindings gerados.
    pub bindings: Vec<crate::material::MaterialBinding>,
    /// Nomes dos `MaterialGlobals`.
    pub globals: Vec<&'static str>,
    /// Modelo de shading (`Custom` valida as assinaturas de `light()`/`ambient()`).
    pub model: crate::material::ShadingModel,
}

impl UserModuleLayout {
    /// Os diagnósticos do módulo do usuário `source` contra este layout: bindings
    /// ([`validate_user_module`](crate::codegen::validate::validate_user_module)) e, com
    /// `model = Custom`, as assinaturas do light@1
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

/// Diagnósticos da última validação do módulo do usuário de cada material (por nome; vazio =
/// ok). Também vão para o log (`error!`) e, com o `PrismShaderPlugin`, para a mensagem
/// [`ShaderError`](prism_shader::ShaderError).
#[derive(Resource, Default, Debug)]
pub struct SurfaceDiagnostics(
    pub std::collections::HashMap<&'static str, Vec<prism_shader::ShaderDiagnostic>>,
);

/// Valida os módulos de usuário que carregaram ou mudaram contra o layout gerado.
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

/// Registra no [`ShaderGate`](prism_shader::ShaderGate) a validação de bindings do módulo do
/// usuário ([`crate::codegen::validate::validate_user_module`]): um `.wesl` que compila mas não
/// casa com o layout gerado também é rejeitado no hot reload (`docs/phase-4-design.md` §3.2).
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

/// Registra no [`ShaderGate`](prism_shader::ShaderGate) a prévia dos templates (prism-sjr.23):
/// quando o módulo do usuário muda o hook `vertex()` ou os `Varyings`, o portão valida a fonte
/// nova contra os templates regenerados pela spec nova (os mesmos que o [`sync_vertex_hooks`]
/// insere depois, se a fonte for aceita), não contra os antigos.
fn install_gate_preview(app: &mut App) {
    app.world_mut()
        .get_resource_or_init::<prism_shader::ShaderGate>()
        .add_preview(Box::new(|world, id, shader| {
            let Some(hooks) = world.get_resource::<SurfaceHooks>() else {
                return Vec::new();
            };
            let Ok(new_hooks) = user_hooks(shader.source.as_str()) else {
                // Não analisável: o compilador vai acusar o erro com os templates atuais.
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

/// Hooks do módulo do usuário: a reflection pela AST ([`reflect_user_module`]); se o módulo não
/// for analisável (erro de sintaxe, que o compilador do Bevy vai acusar com arquivo e linha),
/// cai na varredura de texto ([`declares_vertex_hook`]) sem varyings.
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

/// `true` se a fonte WESL declara `fn vertex(` fora de comentários de linha (varredura de texto;
/// só o fallback de [`user_hooks`]).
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

/// Quando um módulo de usuário carrega ou muda, regera os templates se o hook `vertex()` ou os
/// `Varyings` mudaram (o Bevy recompila os pipelines que dependem deles).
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
        // Ainda pendente: o `flush_pending_templates` insere com os hooks quando carregar.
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

/// Marca todos os assets `M` como modificados (`AssetMut::into_inner`, B9): o Bevy relê o
/// `bind_group_data()` (com a `DebugKey` nova) e re-especializa.
pub fn touch_materials<M: Material>(world: &mut World) {
    touch_materials_of::<M>(world);
}

/// Como [`touch_materials`], para qualquer asset (o material dinâmico do `prism_asset`).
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
