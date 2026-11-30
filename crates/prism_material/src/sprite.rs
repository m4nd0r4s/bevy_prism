//! `SpriteSurface` (feature `2d`, `docs/phase-5-design.md` §4.3): the fragment of a `Sprite`
//! written as `sprite()`, on top of Bevy 0.20.1's `SpriteMaterial<M>` (finding C8). The derive
//! generates `impl MaterialExtension2d` (an extension of `SpriteMeshMaterial`) with **all**
//! bindings from 100 up (Bevy uses 0–2 and 10).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use bevy::sprite_render::SpriteMaterial;
//! use prism_material::prelude::*;
//!
//! #[derive(SpriteSurface, Asset, TypePath, Clone)]
//! #[sprite(shader = "sprites/dissolve.wesl")]
//! struct Dissolve {
//!     #[param] amount: f32,
//!     #[param] edge: LinearRgba,
//!     #[texture] noise: Handle<Image>,
//! }
//!
//! fn main() {
//!     App::new()
//!         .add_plugins((DefaultPlugins, PrismMaterialPlugin))
//!         .add_sprite_surface::<Dissolve>()
//!         .run();
//! }
//!
//! fn spawn(mut commands: Commands, assets: Res<AssetServer>, mut d: ResMut<Assets<Dissolve>>) {
//!     let noise = assets.load("textures/noise.png");
//!     commands.spawn((
//!         Sprite::from_image(assets.load("hero.png")),
//!         SpriteMaterial(d.add(Dissolve { amount: 0.3, edge: LinearRgba::RED, noise })),
//!     ));
//! }
//! ```
//!
//! ```wesl
//! // assets/sprites/dissolve.wesl
//! import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};
//! import prism_generated::dissolve;
//!
//! fn sprite(in: SpriteInput) -> vec4<f32> {
//!     let n = textureSample(dissolve::noise, dissolve::noise_sampler, in.uv).r;
//!     if n < dissolve::params.amount { discard; }
//!     return sprite_final(in, sprite_texture(in));   // the Sprite's atlas, flip, slicing, tint and alpha
//! }
//! ```
//!
//! - **`#[sprite(..)]`:** `shader` (required), `name` (default: the type in `snake_case`).
//! - **Fields:** `#[param]` (uniform `params` at binding 100), `#[texture]` (101.., with
//!   `HAS_<FIELD>` for `Option`) and `#[variant]` (a def per value, through the extension's
//!   `bind_group_data`; the type must be `Copy`, because Bevy's `CombinedBindGroupData` is
//!   `repr(packed)`). No `#[instance]`, `#[storage]` or globals in v0.5.
//! - **Bevy's cache:** `SpriteMaterial<M>` creates one material (`SpriteExt<M>`) per combination
//!   (image, atlas, color, flip, size, anchor…) × asset `M`: many different sprites with the
//!   same `SpriteSurface` are many materials and bind groups (Bevy's behaviour; R5).
//! - The vertex stage is Bevy's sprite vertex; the alpha mode is the sprite's (`Blend`).

use bevy::prelude::*;
use prism_bevy_compat::material::{
    MeshVertexBufferLayoutRef, RenderPipelineDescriptor, ShaderDefVal, SpecializedMeshPipelineError,
};
use prism_bevy_compat::material2d::{
    MaterialExtension2d, SpriteMaterialPlugin, push_defs_2d, set_label_2d,
};
use prism_shader::GeneratedModulesAppExt;

use crate::PrismMaterialPlugin;
use crate::material::{MaterialBinding, generate_material_module};
use crate::material2d::{
    Template2dKind, Template2dPass, Template2dSpec, fill_2d, register_user_module,
};

pub use prism_bevy_compat::material2d::SPRITE_FIRST_BINDING;
pub use prism_macros::SpriteSurface;

/// Configuration of a sprite type (the `#[sprite(..)]` attributes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteSurfaceInfo {
    /// Name (`prism_generated::<name>`).
    pub name: &'static str,
    /// Asset path of the user module (with `fn sprite(in: SpriteInput) -> vec4<f32>`).
    pub shader: &'static str,
}

impl SpriteSurfaceInfo {
    /// `name` + `shader`.
    pub const fn new(name: &'static str, shader: &'static str) -> Self {
        Self { name, shader }
    }

    /// Spec of the `sprite` template.
    pub fn template_spec(&self) -> Template2dSpec {
        Template2dSpec::new(Template2dKind::Sprite, self.name, self.shader)
    }
}

/// A Prism sprite: implemented by `#[derive(SpriteSurface)]` together with
/// `MaterialExtension2d` and `AsBindGroup`. Register it with
/// [`add_sprite_surface`](SpriteSurfaceAppExt::add_sprite_surface) and put
/// `SpriteMaterial(handle)` on the `Sprite` entity.
pub trait SpriteSurface: Asset + Clone + crate::fields::MatFields {
    /// Name (`prism_generated::<name>`).
    const NAME: &'static str;
    /// Configuration of the type.
    fn info() -> SpriteSurfaceInfo;
    /// Bindings (100..) declared in `prism_generated::<name>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(module, source)` of `prism_generated::<name>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// Publishes the `GpuType`s used.
    fn register_types(_app: &mut App) {}
}

/// Handle of a sprite's generated fragment.
pub fn sprite_shader_handle(name: &str) -> Handle<Shader> {
    crate::material2d::template_2d_handle(name, Template2dPass::Sprite)
}

/// Label of a sprite's pipelines: `prism_material_<name>_sprite`.
pub fn pipeline_label_sprite(name: &str) -> String {
    format!("prism_material_{name}_sprite")
}

/// Shared `MaterialExtension2d::specialize`: the defs (variants, `HAS_*`) and the label.
pub fn specialize_sprite(
    descriptor: &mut RenderPipelineDescriptor,
    _layout: &MeshVertexBufferLayoutRef,
    name: &str,
    defs: &[ShaderDefVal],
) -> Result<(), SpecializedMeshPipelineError> {
    let mut all = vec![ShaderDefVal::from("PRISM_SPRITE")];
    all.extend(defs.iter().cloned());
    push_defs_2d(descriptor, &all);
    set_label_2d(descriptor, pipeline_label_sprite(name));
    Ok(())
}

/// [`App`] extension to register a sprite.
pub trait SpriteSurfaceAppExt {
    /// Registers `M` (implemented by `#[derive(SpriteSurface)]`): the [`PrismMaterialPlugin`] (if
    /// missing), Bevy's `SpriteMaterialPlugin<M>`, the `GpuType`s used, the module
    /// `prism_generated::<name>`, the generated fragment (once the user module loads) and the
    /// binding validation. Call it after `DefaultPlugins` (with the `2d` feature).
    fn add_sprite_surface<M>(&mut self) -> &mut Self
    where
        M: SpriteSurface + MaterialExtension2d,
        M::Data: Clone + std::hash::Hash + Eq + Send + Sync,
        SpriteMaterialPlugin<M>: Plugin;
}

impl SpriteSurfaceAppExt for App {
    fn add_sprite_surface<M>(&mut self) -> &mut Self
    where
        M: SpriteSurface + MaterialExtension2d,
        M::Data: Clone + std::hash::Hash + Eq + Send + Sync,
        SpriteMaterialPlugin<M>: Plugin,
    {
        if !self.is_plugin_added::<PrismMaterialPlugin>() {
            self.add_plugins(PrismMaterialPlugin);
        }
        if self.is_plugin_added::<SpriteMaterialPlugin<M>>() {
            return self;
        }
        self.add_plugins(SpriteMaterialPlugin::<M>::default());
        M::register_types(self);
        // Quarantine (prism-0cz.46): the sprite loses its material and turns magenta.
        crate::error_material::add_sprite::<M>(self);
        // Debug (prism-0cz.42): see `add_surface_material_2d`.
        prism_debug::register_material(self, M::NAME, crate::plugin::touch_materials_of::<M>);
        // Inspector: read/write by name (the same table as the 3D and `Mesh2d` types).
        let shader = M::info().template_spec().user_asset.to_string();
        self.world_mut()
            .get_resource_or_init::<crate::types::SurfaceMaterialTypes>()
            .push(crate::types::entry_of_sprite::<M>(shader));
        if !self.world().contains_resource::<Assets<Shader>>() {
            return self;
        }
        let (module, source) = M::generated_module();
        self.register_wesl_module(&module, source);
        let spec = M::info().template_spec();
        fill_2d(Template2dPass::Sprite, &spec).unwrap_or_else(|e| panic!("{e}"));
        register_user_module(self.world_mut(), spec, M::NAME, M::bindings(), Vec::new());
        self
    }
}
