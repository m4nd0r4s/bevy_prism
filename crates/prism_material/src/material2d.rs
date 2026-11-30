//! `SurfaceMaterial2d` (feature `2d`, `docs/phase-5-design.md` §4.1–4.2): a `Mesh2d` material
//! written as `surface2d()` (contract `bevy_prism::surface2d@1`). The derive generates
//! `impl Material2d` directly (finding C7), just as the 3D one generates `impl Material`.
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
//!     #[variant] foam: bool,               // def FOAM (@if) → its own pipeline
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
//! # Type attributes: `#[material2d(..)]`
//!
//! | Attribute | Default | Effect |
//! |---|---|---|
//! | `shader = "materials/x.wesl"` | required | user module with `surface2d()` (and an optional `vertex2d()`, detected) |
//! | `blend = Opaque \| Masked(0.5) \| AlphaBlend` | `Opaque` | [`Blend`] → `AlphaMode2d` (`Opaque`, `Mask(c)`, `Blend`) |
//! | `depth_bias` | `0.0` | `Material2d::depth_bias` (draw order) |
//! | `globals(Weather, ..)` | — | [`MaterialGlobals`](crate::globals::MaterialGlobals) at bindings 110.. |
//! | `name = "water2d"` | the type's `snake_case` | `prism_generated::water2d` |
//! | `specialize = my_fn` | — | `fn(&Material2dPipeline, &mut RenderPipelineDescriptor, &MeshVertexBufferLayoutRef, Material2dKey<Self>) -> Result<(), SpecializedMeshPipelineError>`, called last |
//!
//! # Field attributes
//!
//! The same as `SurfaceMaterial` ([`crate::material`]): `#[param]`, `#[texture]`,
//! `#[storage(read)]` (the material becomes a consumer in the GPU graph), `#[variant]`,
//! `#[blend]` (only `Opaque`, `Masked(c)` and `AlphaBlend` exist in 2D; the others become
//! `AlphaBlend`) and `#[instance]` (via `MeshTag`: `<name>::instance_at(in.tag)`). The type gets
//! `MatFields` (fields by name).
//!
//! **Out of v0.5** (decision P6 and wave 4 Deviations): `vertex2d()` `Varyings`. The 2D
//! `.mat.ron`, the dynamic 2D material and the inspector's Materials panel came in v0.5.1
//! (prism-0cz.43; `prism_asset`), and so did debugging (prism-0cz.42): with the `debug` feature the
//! material has the debug binding at `@group(2) @binding(127)`, the pixel inspector, the view
//! modes and the NaN detector work (see `docs/guide/debug.md` §8).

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

/// 2D contract version (`SURFACE2D_CONTRACT_VERSION` in WESL).
pub const SURFACE2D_CONTRACT_VERSION: u32 = 1;

/// WESL path of the `surface2d@1` contract.
pub const SURFACE2D_MODULE: &str = "bevy_prism::surface2d";

/// WESL source of the `surface2d@1` contract (imports nothing from Bevy).
pub const SURFACE2D_WESL: &str = include_str!("wesl/surface2d.wesl");

impl Blend {
    /// Bevy's `AlphaMode2d`: `Opaque`, `Masked(c)` → `Mask(c)`; the transparency modes
    /// (`AlphaBlend`, `Premultiplied`, `Additive`, `Multiply`, `AlphaToCoverage`) → `Blend`
    /// (Bevy's 2D only has these three).
    pub fn alpha_mode_2d(self) -> AlphaMode2d {
        match self {
            Blend::Opaque => AlphaMode2d::Opaque,
            Blend::Masked(c) => AlphaMode2d::Mask(c),
            _ => AlphaMode2d::Blend,
        }
    }
}

/// Per-type configuration of a 2D material (the `#[material2d(..)]` attributes).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceMaterial2dInfo {
    /// Name (`prism_generated::<name>`).
    pub name: &'static str,
    /// Asset path of the user module.
    pub shader: &'static str,
    /// The type's blend (a `#[blend]` field overrides it per instance).
    pub blend: Blend,
    /// `Material2d::depth_bias`.
    pub depth_bias: f32,
    /// Contract version (only `1`).
    pub contract: u32,
}

impl SurfaceMaterial2dInfo {
    /// The defaults from the [module](self) table.
    pub const fn new(name: &'static str, shader: &'static str) -> Self {
        Self {
            name,
            shader,
            blend: Blend::Opaque,
            depth_bias: 0.0,
            contract: 1,
        }
    }

    /// The uniform's `(flags, alpha_cutoff)` for `blend` (the alpha mode in bits 0–1).
    pub fn flags(&self, blend: Blend) -> (u32, f32) {
        alpha_mode_flags(blend.alpha_mode_2d())
    }

    /// Template spec (the `vertex2d()` hook is detected when the module loads).
    pub fn template_spec(&self) -> Template2dSpec {
        Template2dSpec::new(Template2dKind::Mesh, self.name, self.shader)
    }
}

/// A 2D material: implemented by `#[derive(SurfaceMaterial2d)]` together with `Material2d` and
/// `AsBindGroup` (see the [module](self)). Register it with
/// [`add_surface_material_2d`](SurfaceMaterial2dAppExt::add_surface_material_2d).
pub trait SurfaceMaterial2d: Asset + Clone + crate::fields::MatFields {
    /// Name (`prism_generated::<name>`).
    const NAME: &'static str;
    /// Per-type configuration.
    fn info() -> SurfaceMaterial2dInfo;
    /// Material-group bindings (`@group(2)`) declared in `prism_generated::<name>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(module, source)` of `prism_generated::<name>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// This instance's blend.
    fn blend(&self) -> Blend {
        Self::info().blend
    }
    /// Names of the `MaterialGlobals` (bindings 110..).
    fn globals() -> Vec<&'static str> {
        Vec::new()
    }
    /// Publishes the `GpuType`s/globals used.
    fn register_types(_app: &mut App) {}
    /// Compute resources read (consumer in the graph, as in 3D).
    fn gpu_reads(&self) -> Vec<prism_graph::GpuResource> {
        Vec::new()
    }
}

/// Which 2D template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Template2dKind {
    /// `SurfaceMaterial2d`: `vertex2d` + `fragment2d`.
    Mesh,
    /// `SpriteSurface`: only the `sprite` fragment (the vertex is Bevy's sprite vertex).
    Sprite,
}

/// A generated 2D shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Template2dPass {
    /// 2D material vertex.
    Vertex,
    /// 2D material fragment.
    Fragment,
    /// Sprite fragment.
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
    /// The generated shaders of this kind.
    pub fn passes(self) -> &'static [Template2dPass] {
        match self {
            Self::Mesh => &[Template2dPass::Vertex, Template2dPass::Fragment],
            Self::Sprite => &[Template2dPass::Sprite],
        }
    }

    /// Name of the vertex hook function (only the 2D material has one).
    fn vertex_hook(self) -> Option<&'static str> {
        match self {
            Self::Mesh => Some("vertex2d"),
            Self::Sprite => None,
        }
    }
}

/// What a 2D material or a sprite needs to generate its templates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template2dSpec {
    /// 2D material or sprite.
    pub kind: Template2dKind,
    /// Name (`prism_generated::<name>`, `prism_gen/<name>_<pass>.wesl`).
    pub name: String,
    /// Asset path of the user module.
    pub user_asset: String,
    /// WESL path of the user module (`package::materials::water2d`).
    pub user_module: String,
    /// WESL path of the generated module.
    pub gen_module: String,
    /// The user module has `fn vertex2d(in: Vertex2dInput) -> Vertex2dOut`.
    pub vertex_hook: bool,
}

impl Template2dSpec {
    /// Spec with `gen_module = prism_generated::<name>`, no hook.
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

    /// With the `vertex2d()` hook on or off.
    pub fn with_vertex_hook(mut self, on: bool) -> Self {
        self.vertex_hook = on && self.kind.vertex_hook().is_some();
        self
    }

    /// Reads the hook from the user module's source.
    pub fn with_source(self, source: &str) -> Self {
        let on = self
            .kind
            .vertex_hook()
            .is_some_and(|f| declares_fn(source, f));
        self.with_vertex_hook(on)
    }
}

/// `true` if the WESL source declares `fn <name>(` outside line comments.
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

/// Fills the template of `pass` with `spec`. Fails if any `{{…}}` marker is left over.
///
/// ```
/// use prism_material::material2d::{Template2dKind, Template2dPass, Template2dSpec, fill_2d};
///
/// let spec = Template2dSpec::new(Template2dKind::Mesh, "water2d", "materials/water2d.wesl");
/// let src = fill_2d(Template2dPass::Fragment, &spec).unwrap();
/// assert!(src.contains("package::materials::water2d::surface2d(sin)"));
/// ```
pub fn fill_2d(pass: Template2dPass, spec: &Template2dSpec) -> Result<String, CodegenError> {
    check_ident_path("user module", &spec.user_module)?;
    check_ident_path("generated module", &spec.gen_module)?;
    let out = sections(pass.template(), "VERTEX_HOOK", spec.vertex_hook)?
        .replace("{{MATERIAL_NAME}}", &spec.name)
        .replace("{{USER_MODULE}}", &spec.user_module)
        .replace("{{GEN_MODULE}}", &spec.gen_module)
        .replace(
            "{{HAS_VERTEX_HOOK}}",
            if spec.vertex_hook { "yes" } else { "no" },
        );
    if let Some(p) = out.find("{{") {
        let end = out[p..].find("}}").map_or(out.len(), |e| p + e + 2);
        return Err(CodegenError(format!("unfilled marker: `{}`", &out[p..end])));
    }
    Ok(out)
}

/// Asset path of the generated 2D shader of `name` for `pass`.
pub fn template_2d_asset_path(name: &str, pass: Template2dPass) -> String {
    format!("prism_gen/{name}_{}.wesl", pass.suffix())
}

/// Stable handle (UUID derived from `name` + `pass`) of the generated 2D shader.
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

/// Inserts the generated shaders of `spec` at the stable handles.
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
            .map_err(|e| CodegenError(format!("inserting {}: {e}", pass.suffix())))?;
    }
    Ok(())
}

/// The registered 2D materials and sprites (spec + user module), for hot reload of the hook.
#[derive(Resource, Default, Debug)]
pub struct Surface2dHooks(pub Vec<(Template2dSpec, Handle<Shader>)>);

/// Names whose templates wait for the user module to load (like the 3D `PendingTemplates`,
/// prism-0cz.31: no "unresolved import" at startup).
#[derive(Resource, Default, Debug)]
pub struct Pending2dTemplates(pub Vec<String>);

/// Registers `spec` and inserts the templates once the user module loads.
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

/// Inserts the pending templates whose user module has loaded (with the hook read from the
/// source).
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

/// When a 2D user module changes, regenerates the templates if the `vertex2d()` hook changed.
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

/// Pipeline label of a 2D material: `prism_material_<name>_2d` (pipeline counter and error
/// attribution, like the 3D `prism_material_<name>_<pass>`).
pub fn pipeline_label_2d(name: &str) -> String {
    format!("prism_material_{name}_2d")
}

/// Shared `Material2d::specialize`: the defs (variants, `HAS_*`, globals; vertex and fragment),
/// no culling and the `prism_material_<name>_2d` label.
pub fn specialize_material_2d(
    descriptor: &mut RenderPipelineDescriptor,
    _layout: &MeshVertexBufferLayoutRef,
    name: &str,
    defs: &[ShaderDefVal],
) -> Result<(), SpecializedMeshPipelineError> {
    let mut all = vec![ShaderDefVal::from("PRISM_2D")];
    all.extend(defs.iter().cloned());
    push_defs_2d(descriptor, &all);
    // Bevy's 2D already does not cull; flipped quads (negative scale) stay visible.
    descriptor.primitive.cull_mode = None;
    set_label_2d(descriptor, pipeline_label_2d(name));
    Ok(())
}

/// [`App`] extension to register a 2D material.
pub trait SurfaceMaterial2dAppExt {
    /// Registers `M` (implemented by `#[derive(SurfaceMaterial2d)]`): the [`PrismMaterialPlugin`]
    /// (if missing), the `Material2dPlugin<M>`, the `GpuType`s/globals used, the
    /// `prism_generated::<name>` module, the generated shaders (once the user module loads) and
    /// the validation of the user module's bindings. Requires Bevy's 2D (`DefaultPlugins` with
    /// the `2d` feature). Call it after `DefaultPlugins`.
    fn add_surface_material_2d<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial2d + Material2d,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone;
}

/// Consumer entity of each 2D asset (the same as in 3D).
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
        // No prepass in 2D: only the main pass reads.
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
        // Quarantine (prism-0cz.46): GPU error attributed to the material -> error material.
        crate::error_material::add_2d::<M>(self);
        // Debug (prism-0cz.42): the id's name and the touch that re-specializes when the debug
        // variant turns on or the mode changes.
        prism_debug::register_material(self, M::NAME, crate::plugin::touch_materials_of::<M>);
        // Inspector: read/write by name (the same table as the 3D types).
        let shader = M::info().template_spec().user_asset.to_string();
        self.world_mut()
            .get_resource_or_init::<crate::types::SurfaceMaterialTypes>()
            .push(crate::types::entry_of_2d::<M>(shader));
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

/// Loads the user module of `spec`, registers the binding validation and the templates
/// (2D material and sprite).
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

/// Registers the 2D WESL modules (`bevy_prism::surface2d`, `bevy_prism::sprite`) and the
/// template systems (called by [`PrismMaterialPlugin`]).
pub(crate) fn install(app: &mut App) {
    app.register_wesl_module(SURFACE2D_MODULE, SURFACE2D_WESL)
        .register_wesl_module(
            prism_debug::DEBUG_SURFACE2D_MODULE,
            prism_debug::DEBUG_SURFACE2D_WESL,
        )
        .register_wesl_module(
            prism_bevy_compat::material2d::SPRITE_MODULE,
            prism_bevy_compat::material2d::SPRITE_WESL,
        )
        .add_systems(PreStartup, crate::error_material::create_error_material_2d)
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
        assert!(!sprite.vertex_hook, "a sprite has no vertex hook");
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
