//! `SurfaceMaterial2d` (feature `2d`, `docs/phase-5-design.md` §4.1–4.2): um material de
//! `Mesh2d` escrito como `surface2d()` (contrato `bevy_prism::surface2d@1`). O derive gera
//! `impl Material2d` direto (achado C7), como o 3D gera `impl Material`.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial2d, Asset, TypePath, Clone)]
//! #[material2d(shader = "materials/water2d.wesl", blend = AlphaBlend)]
//! struct Water2d {
//!     #[param] tint: LinearRgba,
//!     #[texture] noise: Handle<Image>,
//!     #[variant] foam: bool,               // def FOAM (@if) → pipeline próprio
//! }
//!
//! fn main() {
//!     App::new()
//!         .add_plugins((DefaultPlugins, PrismMaterialPlugin))
//!         .add_surface_material_2d::<Water2d>()
//!         .run();
//! }
//! ```
//!
//! ```wesl
//! // assets/materials/water2d.wesl
//! import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
//! import prism_generated::water2d;
//!
//! fn surface2d(in: Surface2dInput) -> Surface2d {
//!     var s = default_surface2d();
//!     let n = textureSample(water2d::noise, water2d::noise_sampler, in.uv + in.time * 0.05).r;
//!     s.color = water2d::params.tint.rgb * (0.7 + 0.3 * n);
//!     s.alpha = water2d::params.tint.a;
//!     return s;
//! }
//! ```
//!
//! # Atributos de tipo: `#[material2d(..)]`
//!
//! | Atributo | Padrão | Efeito |
//! |---|---|---|
//! | `shader = "materials/x.wesl"` | obrigatório | módulo do usuário com `surface2d()` (e `vertex2d()` opcional, detectado) |
//! | `blend = Opaque \| Masked(0.5) \| AlphaBlend` | `Opaque` | [`Blend`] → `AlphaMode2d` (`Opaque`, `Mask(c)`, `Blend`) |
//! | `depth_bias` | `0.0` | `Material2d::depth_bias` (ordem de desenho) |
//! | `globals(Weather, ..)` | — | [`MaterialGlobals`](crate::globals::MaterialGlobals) nos bindings 110.. |
//! | `name = "water2d"` | `snake_case` do tipo | `prism_generated::water2d` |
//! | `specialize = minha_fn` | — | `fn(&Material2dPipeline, &mut RenderPipelineDescriptor, &MeshVertexBufferLayoutRef, Material2dKey<Self>) -> Result<(), SpecializedMeshPipelineError>`, chamada por último |
//!
//! # Atributos de campo
//!
//! Os do `SurfaceMaterial` ([`crate::material`]): `#[param]`, `#[texture]`, `#[storage(read)]`
//! (o material vira consumidor no grafo da GPU), `#[variant]`, `#[blend]` (só `Opaque`,
//! `Masked(c)` e `AlphaBlend` existem no 2D; os outros viram `AlphaBlend`) e `#[instance]` (pelo
//! `MeshTag`: `<nome>::instance_at(in.tag)`). O tipo ganha `MatFields` (campos por nome).
//!
//! **Fora da v0.5** (decisão P6 e Desvios da leva 4): debug/inspetor de pixel no 2D,
//! `DynamicSurfaceMaterial` 2D, painel do inspector e `.mat.ron` 2D, `Varyings` do `vertex2d()`.

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_bevy_compat::material::{
    MeshVertexBufferLayoutRef, RenderPipelineDescriptor, ShaderDefVal, SpecializedMeshPipelineError,
};
use prism_bevy_compat::material2d::{
    AlphaMode2d, Material2d, Material2dPlugin, REQUIRED_2D_MODULES, REQUIRED_SPRITE_MODULES,
    alpha_mode_flags, push_defs_2d, set_label_2d, templates2d, wesl_modules_present,
};
use prism_shader::GeneratedModulesAppExt;

use crate::PrismMaterialPlugin;
use crate::codegen::{CodegenError, SurfaceUserModules, check_ident_path, sections};
use crate::material::{Blend, MaterialBinding, generate_material_module};
use crate::plugin::{SurfaceValidation, UserModuleLayout, user_module_ready};

pub use prism_macros::SurfaceMaterial2d;

/// Versão do contrato 2D (`SURFACE2D_CONTRACT_VERSION` no WESL).
pub const SURFACE2D_CONTRACT_VERSION: u32 = 1;

/// Caminho WESL do contrato `surface2d@1`.
pub const SURFACE2D_MODULE: &str = "bevy_prism::surface2d";

/// Fonte WESL do contrato `surface2d@1` (não importa nada do Bevy).
pub const SURFACE2D_WESL: &str = include_str!("wesl/surface2d.wesl");

impl Blend {
    /// O `AlphaMode2d` do Bevy: `Opaque`, `Masked(c)` → `Mask(c)`; os modos de transparência
    /// (`AlphaBlend`, `Premultiplied`, `Additive`, `Multiply`, `AlphaToCoverage`) → `Blend`
    /// (o 2D do Bevy só tem esses três).
    pub fn alpha_mode_2d(self) -> AlphaMode2d {
        match self {
            Blend::Opaque => AlphaMode2d::Opaque,
            Blend::Masked(c) => AlphaMode2d::Mask(c),
            _ => AlphaMode2d::Blend,
        }
    }
}

/// Configuração por tipo de um material 2D (os `#[material2d(..)]`).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceMaterial2dInfo {
    /// Nome (`prism_generated::<nome>`).
    pub name: &'static str,
    /// Caminho de asset do módulo do usuário.
    pub shader: &'static str,
    /// Blend do tipo (um campo `#[blend]` sobrescreve por instância).
    pub blend: Blend,
    /// `Material2d::depth_bias`.
    pub depth_bias: f32,
    /// Versão do contrato (só `1`).
    pub contract: u32,
}

impl SurfaceMaterial2dInfo {
    /// Os padrões da tabela do [módulo](self).
    pub const fn new(name: &'static str, shader: &'static str) -> Self {
        Self {
            name,
            shader,
            blend: Blend::Opaque,
            depth_bias: 0.0,
            contract: 1,
        }
    }

    /// `(flags, alpha_cutoff)` do uniform para `blend` (o modo de alfa nos bits 0–1).
    pub fn flags(&self, blend: Blend) -> (u32, f32) {
        alpha_mode_flags(blend.alpha_mode_2d())
    }

    /// Spec dos templates (o hook `vertex2d()` é detectado quando o módulo carrega).
    pub fn template_spec(&self) -> Template2dSpec {
        Template2dSpec::new(Template2dKind::Mesh, self.name, self.shader)
    }
}

/// Um material 2D: implementado por `#[derive(SurfaceMaterial2d)]` junto com `Material2d` e
/// `AsBindGroup` (ver o [módulo](self)). Registre com
/// [`add_surface_material_2d`](SurfaceMaterial2dAppExt::add_surface_material_2d).
pub trait SurfaceMaterial2d: Asset + Clone + crate::fields::MatFields {
    /// Nome (`prism_generated::<nome>`).
    const NAME: &'static str;
    /// Configuração por tipo.
    fn info() -> SurfaceMaterial2dInfo;
    /// Bindings do grupo do material (`@group(2)`) declarados em `prism_generated::<nome>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(módulo, fonte)` de `prism_generated::<nome>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// Blend desta instância.
    fn blend(&self) -> Blend {
        Self::info().blend
    }
    /// Nomes dos `MaterialGlobals` (bindings 110..).
    fn globals() -> Vec<&'static str> {
        Vec::new()
    }
    /// Publica os `GpuType`/globals usados.
    fn register_types(_app: &mut App) {}
    /// Recursos de compute lidos (consumidor no grafo, como no 3D).
    fn gpu_reads(&self) -> Vec<prism_graph::GpuResource> {
        Vec::new()
    }
}

/// Que template 2D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Template2dKind {
    /// `SurfaceMaterial2d`: `vertex2d` + `fragment2d`.
    Mesh,
    /// `SpriteSurface`: só o fragment `sprite` (o vertex é o do sprite do Bevy).
    Sprite,
}

/// Um shader gerado 2D.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Template2dPass {
    /// Vertex do material 2D.
    Vertex,
    /// Fragment do material 2D.
    Fragment,
    /// Fragment do sprite.
    Sprite,
}

impl Template2dPass {
    fn suffix(self) -> &'static str {
        match self {
            Self::Vertex => "vertex2d",
            Self::Fragment => "fragment2d",
            Self::Sprite => "sprite",
        }
    }

    fn template(self) -> &'static str {
        match self {
            Self::Vertex => templates2d::VERTEX2D,
            Self::Fragment => templates2d::FRAGMENT2D,
            Self::Sprite => templates2d::SPRITE,
        }
    }
}

impl Template2dKind {
    /// Os shaders gerados deste tipo.
    pub fn passes(self) -> &'static [Template2dPass] {
        match self {
            Self::Mesh => &[Template2dPass::Vertex, Template2dPass::Fragment],
            Self::Sprite => &[Template2dPass::Sprite],
        }
    }

    /// Nome da função do hook de vértice (só o material 2D tem).
    fn vertex_hook(self) -> Option<&'static str> {
        match self {
            Self::Mesh => Some("vertex2d"),
            Self::Sprite => None,
        }
    }
}

/// O que um material 2D ou um sprite precisa para gerar os templates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template2dSpec {
    /// Material 2D ou sprite.
    pub kind: Template2dKind,
    /// Nome (`prism_generated::<nome>`, `prism_gen/<nome>_<pass>.wesl`).
    pub name: String,
    /// Caminho de asset do módulo do usuário.
    pub user_asset: String,
    /// Caminho WESL do módulo do usuário (`package::materials::water2d`).
    pub user_module: String,
    /// Caminho WESL do módulo gerado.
    pub gen_module: String,
    /// O módulo do usuário tem `fn vertex2d(in: Vertex2dInput) -> Vertex2dOut`.
    pub vertex_hook: bool,
}

impl Template2dSpec {
    /// Spec com `gen_module = prism_generated::<name>`, sem hook.
    pub fn new(kind: Template2dKind, name: &str, user_asset: &str) -> Self {
        Self {
            kind,
            name: name.to_string(),
            user_asset: user_asset.to_string(),
            user_module: crate::codegen::user_module_path(user_asset),
            gen_module: format!("prism_generated::{name}"),
            vertex_hook: false,
        }
    }

    /// Com o hook `vertex2d()` ligado ou não.
    pub fn with_vertex_hook(mut self, on: bool) -> Self {
        self.vertex_hook = on && self.kind.vertex_hook().is_some();
        self
    }

    /// Lê o hook da fonte do módulo do usuário.
    pub fn with_source(self, source: &str) -> Self {
        let on = self
            .kind
            .vertex_hook()
            .is_some_and(|f| declares_fn(source, f));
        self.with_vertex_hook(on)
    }
}

/// `true` se a fonte WESL declara `fn <name>(` fora de comentários de linha.
pub fn declares_fn(source: &str, name: &str) -> bool {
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
            if before_ok
                && after.starts_with(char::is_whitespace)
                && let Some(tail) = after.trim_start().strip_prefix(name)
                && tail.trim_start().starts_with('(')
            {
                return true;
            }
            rest = after;
        }
        false
    })
}

/// Preenche o template de `pass` com `spec`. Falha se sobrar algum marcador `{{…}}`.
///
/// ```
/// use prism_material::material2d::{Template2dKind, Template2dPass, Template2dSpec, fill_2d};
///
/// let spec = Template2dSpec::new(Template2dKind::Mesh, "water2d", "materials/water2d.wesl");
/// let src = fill_2d(Template2dPass::Fragment, &spec).unwrap();
/// assert!(src.contains("package::materials::water2d::surface2d(sin)"));
/// ```
pub fn fill_2d(pass: Template2dPass, spec: &Template2dSpec) -> Result<String, CodegenError> {
    check_ident_path("módulo do usuário", &spec.user_module)?;
    check_ident_path("módulo gerado", &spec.gen_module)?;
    let out = sections(pass.template(), "VERTEX_HOOK", spec.vertex_hook)?
        .replace("{{MATERIAL_NAME}}", &spec.name)
        .replace("{{USER_MODULE}}", &spec.user_module)
        .replace("{{GEN_MODULE}}", &spec.gen_module)
        .replace(
            "{{HAS_VERTEX_HOOK}}",
            if spec.vertex_hook { "sim" } else { "não" },
        );
    if let Some(p) = out.find("{{") {
        let end = out[p..].find("}}").map_or(out.len(), |e| p + e + 2);
        return Err(CodegenError(format!(
            "marcador não preenchido: `{}`",
            &out[p..end]
        )));
    }
    Ok(out)
}

/// Caminho de asset do shader 2D gerado de `name` para `pass`.
pub fn template_2d_asset_path(name: &str, pass: Template2dPass) -> String {
    format!("prism_gen/{name}_{}.wesl", pass.suffix())
}

/// Handle estável (UUID derivado de `name` + `pass`) do shader 2D gerado.
pub fn template_2d_handle(name: &str, pass: Template2dPass) -> Handle<Shader> {
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = format!("prism_gen/{name}/{}", pass.suffix());
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x5052_4953_4d5f_3244, key.as_bytes());
    Handle::Uuid(
        Uuid::from_u128(((hi as u128) << 64) | lo as u128),
        std::marker::PhantomData,
    )
}

/// Insere os shaders gerados de `spec` nos handles estáveis.
pub fn insert_templates_2d(
    shaders: &mut Assets<Shader>,
    spec: &Template2dSpec,
) -> Result<(), CodegenError> {
    for &pass in spec.kind.passes() {
        let src = fill_2d(pass, spec)?;
        shaders
            .insert(
                template_2d_handle(&spec.name, pass).id(),
                Shader::from_wesl(src, template_2d_asset_path(&spec.name, pass)),
            )
            .map_err(|e| CodegenError(format!("inserir {}: {e}", pass.suffix())))?;
    }
    Ok(())
}

/// Os materiais 2D e sprites registrados (spec + módulo do usuário), para o hot reload do hook.
#[derive(Resource, Default, Debug)]
pub struct Surface2dHooks(pub Vec<(Template2dSpec, Handle<Shader>)>);

/// Nomes cujos templates esperam o módulo do usuário carregar (como o `PendingTemplates` do 3D,
/// prism-0cz.31: sem "unresolved import" no arranque).
#[derive(Resource, Default, Debug)]
pub struct Pending2dTemplates(pub Vec<String>);

/// Registra `spec` e insere os templates quando o módulo do usuário carregar.
pub fn register_templates_2d(world: &mut World, spec: Template2dSpec, user: Handle<Shader>) {
    let name = spec.name.clone();
    world
        .get_resource_or_init::<Surface2dHooks>()
        .0
        .push((spec, user));
    let mut pending = world.get_resource_or_init::<Pending2dTemplates>();
    if !pending.0.contains(&name) {
        pending.0.push(name);
    }
    flush_pending_2d_templates(world);
}

/// Insere os templates pendentes cujo módulo do usuário já carregou (com o hook lido da fonte).
pub(crate) fn flush_pending_2d_templates(world: &mut World) {
    let Some(pending) = world.get_resource::<Pending2dTemplates>() else {
        return;
    };
    if pending.0.is_empty() {
        return;
    }
    let names = pending.0.clone();
    let mut done = Vec::new();
    for name in names {
        let Some((spec, user)) = world
            .get_resource::<Surface2dHooks>()
            .and_then(|h| h.0.iter().find(|(s, _)| s.name == name).cloned())
        else {
            done.push(name);
            continue;
        };
        let bevy_modules = match spec.kind {
            Template2dKind::Mesh => REQUIRED_2D_MODULES,
            Template2dKind::Sprite => REQUIRED_SPRITE_MODULES,
        };
        if !user_module_ready(world, &user)
            || !wesl_modules_present(world.resource::<Assets<Shader>>(), bevy_modules)
        {
            continue;
        }
        let spec = match world.resource::<Assets<Shader>>().get(user.id()) {
            Some(s) => spec.with_source(s.source.as_str()),
            None => spec,
        };
        if let Err(e) = insert_templates_2d(&mut world.resource_mut::<Assets<Shader>>(), &spec) {
            error!("{e}");
        }
        if let Some(mut hooks) = world.get_resource_mut::<Surface2dHooks>()
            && let Some(entry) = hooks.0.iter_mut().find(|(s, _)| s.name == name)
        {
            entry.0 = spec;
        }
        done.push(name);
    }
    world
        .resource_mut::<Pending2dTemplates>()
        .0
        .retain(|n| !done.contains(n));
}

/// Quando um módulo de usuário 2D muda, regera os templates se o hook `vertex2d()` mudou.
pub(crate) fn sync_2d_hooks(
    mut events: MessageReader<AssetEvent<Shader>>,
    hooks: Option<ResMut<Surface2dHooks>>,
    pending: Option<Res<Pending2dTemplates>>,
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
        if !changed.contains(&user.id())
            || pending.as_ref().is_some_and(|p| p.0.contains(&spec.name))
        {
            continue;
        }
        let Some(src) = shaders.get(user.id()).map(|s| s.source.as_str().to_owned()) else {
            continue;
        };
        let new = spec.clone().with_source(&src);
        if new != *spec {
            *spec = new;
            if let Err(e) = insert_templates_2d(&mut shaders, spec) {
                error!("{e}");
            }
        }
    }
}

/// Label dos pipelines de um material 2D: `prism_material_<nome>_2d` (contador de pipelines e
/// atribuição de erros, como o `prism_material_<nome>_<pass>` do 3D).
pub fn pipeline_label_2d(name: &str) -> String {
    format!("prism_material_{name}_2d")
}

/// `Material2d::specialize` comum: os defs (variantes, `HAS_*`, globals; vertex e fragment),
/// sem cull e o label `prism_material_<nome>_2d`.
pub fn specialize_material_2d(
    descriptor: &mut RenderPipelineDescriptor,
    _layout: &MeshVertexBufferLayoutRef,
    name: &str,
    defs: &[ShaderDefVal],
) -> Result<(), SpecializedMeshPipelineError> {
    let mut all = vec![ShaderDefVal::from("PRISM_2D")];
    all.extend(defs.iter().cloned());
    push_defs_2d(descriptor, &all);
    // O 2D do Bevy já não faz cull; quads virados (escala negativa) continuam visíveis.
    descriptor.primitive.cull_mode = None;
    set_label_2d(descriptor, pipeline_label_2d(name));
    Ok(())
}

/// Extensão do [`App`] para registrar um material 2D.
pub trait SurfaceMaterial2dAppExt {
    /// Registra `M` (implementado por `#[derive(SurfaceMaterial2d)]`): o [`PrismMaterialPlugin`]
    /// (se faltar), o `Material2dPlugin<M>`, os `GpuType`/globals usados, o módulo
    /// `prism_generated::<nome>`, os shaders gerados (quando o módulo do usuário carregar) e a
    /// validação dos bindings do módulo do usuário. Exige o 2D do Bevy (`DefaultPlugins` com a
    /// feature `2d`). Chame depois dos `DefaultPlugins`.
    fn add_surface_material_2d<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial2d + Material2d,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone;
}

/// Entidade do consumidor de cada asset 2D (o mesmo do 3D).
fn sync_material2d_consumers<M: SurfaceMaterial2d>(
    commands: Commands,
    events: MessageReader<AssetEvent<M>>,
    assets: Res<Assets<M>>,
    consumers: ResMut<crate::consumer::MaterialConsumers<M>>,
    current: Query<&prism_compute::GpuConsumer>,
) {
    crate::consumer::sync_consumers(
        commands,
        events,
        assets,
        consumers,
        current,
        M::NAME,
        // Sem prepass no 2D: só o main pass lê.
        prism_graph::GpuStage::AfterPrepass,
        |m: &M| m.gpu_reads(),
    );
}

impl SurfaceMaterial2dAppExt for App {
    fn add_surface_material_2d<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial2d + Material2d,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone,
    {
        if !self.is_plugin_added::<PrismMaterialPlugin>() {
            self.add_plugins(PrismMaterialPlugin);
        }
        if self.is_plugin_added::<Material2dPlugin<M>>() {
            return self;
        }
        self.add_plugins(Material2dPlugin::<M>::default());
        M::register_types(self);
        self.init_resource::<crate::consumer::MaterialConsumers<M>>()
            .init_resource::<crate::consumer::MaterialGraphReport>()
            .add_systems(
                PostUpdate,
                sync_material2d_consumers::<M>.before(prism_compute::PrismComputeSystems::Graph),
            );
        if !self
            .world()
            .contains_resource::<crate::plugin::MaterialLagCheckInstalled>()
        {
            self.insert_resource(crate::plugin::MaterialLagCheckInstalled)
                .add_systems(
                    PostUpdate,
                    crate::consumer::check_material_lag
                        .after(prism_compute::PrismComputeSystems::Graph),
                );
        }
        if !self.world().contains_resource::<Assets<Shader>>() {
            return self;
        }
        let (module, source) = M::generated_module();
        self.register_wesl_module(&module, source);
        let spec = M::info().template_spec();
        for &pass in spec.kind.passes() {
            fill_2d(pass, &spec).unwrap_or_else(|e| panic!("{e}"));
        }
        register_user_module(self.world_mut(), spec, M::NAME, M::bindings(), M::globals());
        self
    }
}

/// Carrega o módulo do usuário de `spec`, registra a validação dos bindings e os templates
/// (material 2D e sprite).
pub(crate) fn register_user_module(
    world: &mut World,
    spec: Template2dSpec,
    name: &'static str,
    bindings: Vec<MaterialBinding>,
    globals: Vec<&'static str>,
) {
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
            material: name,
            file: spec.user_asset.clone(),
            bindings,
            globals,
            model: crate::material::ShadingModel::Lit,
        });
    register_templates_2d(world, spec, user);
}

/// Registra os módulos WESL 2D (`bevy_prism::surface2d`, `bevy_prism::sprite`) e os sistemas de
/// templates (chamado pelo [`PrismMaterialPlugin`]).
pub(crate) fn install(app: &mut App) {
    app.register_wesl_module(SURFACE2D_MODULE, SURFACE2D_WESL)
        .register_wesl_module(
            prism_bevy_compat::material2d::SPRITE_MODULE,
            prism_bevy_compat::material2d::SPRITE_WESL,
        )
        .init_resource::<Surface2dHooks>()
        .init_resource::<Pending2dTemplates>()
        .add_systems(
            PostUpdate,
            (flush_pending_2d_templates, sync_2d_hooks)
                .chain()
                .after(prism_shader::ShaderGateSystems),
        );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_fill_completely() {
        for hook in [false, true] {
            let spec = Template2dSpec::new(Template2dKind::Mesh, "water2d", "materials/w.wesl")
                .with_vertex_hook(hook);
            let v = fill_2d(Template2dPass::Vertex, &spec).unwrap();
            let f = fill_2d(Template2dPass::Fragment, &spec).unwrap();
            assert!(!v.contains("{{") && !f.contains("{{"));
            assert_eq!(v.contains("package::materials::w::vertex2d(vin)"), hook);
            assert!(f.contains("prism_generated::water2d::params.flags"));
        }
        let sprite = Template2dSpec::new(Template2dKind::Sprite, "dissolve", "sprites/d.wesl")
            .with_vertex_hook(true);
        assert!(!sprite.vertex_hook, "sprite não tem hook de vértice");
        let s = fill_2d(Template2dPass::Sprite, &sprite).unwrap();
        assert!(s.contains("package::sprites::d::sprite(in)"));
        assert_ne!(
            template_2d_handle("a", Template2dPass::Vertex),
            template_2d_handle("a", Template2dPass::Fragment)
        );
        assert_ne!(
            template_2d_handle("a", Template2dPass::Fragment).id(),
            crate::codegen::template_handle("a", crate::codegen::TemplatePass::Fragment).id()
        );
    }

    #[test]
    fn detects_vertex2d_and_blend_modes() {
        assert!(declares_fn(
            "fn vertex2d(in: Vertex2dInput) -> Vertex2dOut {",
            "vertex2d"
        ));
        assert!(!declares_fn("// fn vertex2d(in: X)", "vertex2d"));
        assert!(!declares_fn("fn vertex(in: X)", "vertex2d"));
        assert!(!declares_fn("fn vertex2d_helper(x: f32)", "vertex2d"));
        assert_eq!(Blend::Opaque.alpha_mode_2d(), AlphaMode2d::Opaque);
        assert_eq!(Blend::Masked(0.3).alpha_mode_2d(), AlphaMode2d::Mask(0.3));
        assert_eq!(Blend::Additive.alpha_mode_2d(), AlphaMode2d::Blend);
        let info = SurfaceMaterial2dInfo::new("t", "t.wesl");
        assert_eq!(info.flags(Blend::Masked(0.25)), (1, 0.25));
    }

    #[test]
    fn contract_version_matches() {
        let line =
            format!("const SURFACE2D_CONTRACT_VERSION: u32 = {SURFACE2D_CONTRACT_VERSION}u;");
        assert!(SURFACE2D_WESL.contains(&line));
        assert!(!SURFACE2D_WESL.contains("import bevy_"));
    }
}
