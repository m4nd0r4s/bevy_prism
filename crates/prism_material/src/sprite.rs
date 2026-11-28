//! `SpriteSurface` (feature `2d`, `docs/phase-5-design.md` §4.3): o fragment de um `Sprite`
//! escrito como `sprite()`, sobre o `SpriteMaterial<M>` do Bevy 0.20.1 (achado C8). O derive gera
//! `impl MaterialExtension2d` (extensão do `SpriteMeshMaterial`) com **todas** as bindings a
//! partir de 100 (o Bevy usa 0–2 e 10).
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
//!     return sprite_final(in, sprite_texture(in));   // atlas, flip, slicing, tint e alpha do Sprite
//! }
//! ```
//!
//! - **`#[sprite(..)]`:** `shader` (obrigatório), `name` (padrão: o tipo em `snake_case`).
//! - **Campos:** `#[param]` (uniform `params` no binding 100), `#[texture]` (101.., com
//!   `HAS_<CAMPO>` para `Option`) e `#[variant]` (def por valor, pelo `bind_group_data` da
//!   extensão; o tipo tem de ser `Copy`, porque o `CombinedBindGroupData` do Bevy é
//!   `repr(packed)`). Sem `#[instance]`, `#[storage]` nem globals na v0.5.
//! - **Cache do Bevy:** o `SpriteMaterial<M>` cria um material (`SpriteExt<M>`) por combinação
//!   (imagem, atlas, cor, flip, tamanho, âncora…) × asset `M`: muitos sprites diferentes com o
//!   mesmo `SpriteSurface` são muitos materiais e bind groups (comportamento do Bevy; R5).
//! - O vertex é o do sprite do Bevy; o modo de alfa é o do sprite (`Blend`).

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

/// Configuração de um tipo de sprite (os `#[sprite(..)]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteSurfaceInfo {
    /// Nome (`prism_generated::<nome>`).
    pub name: &'static str,
    /// Caminho de asset do módulo do usuário (com `fn sprite(in: SpriteInput) -> vec4<f32>`).
    pub shader: &'static str,
}

impl SpriteSurfaceInfo {
    /// `name` + `shader`.
    pub const fn new(name: &'static str, shader: &'static str) -> Self {
        Self { name, shader }
    }

    /// Spec do template `sprite`.
    pub fn template_spec(&self) -> Template2dSpec {
        Template2dSpec::new(Template2dKind::Sprite, self.name, self.shader)
    }
}

/// Um sprite do Prism: implementado por `#[derive(SpriteSurface)]` junto com
/// `MaterialExtension2d` e `AsBindGroup`. Registre com
/// [`add_sprite_surface`](SpriteSurfaceAppExt::add_sprite_surface) e ponha
/// `SpriteMaterial(handle)` na entidade do `Sprite`.
pub trait SpriteSurface: Asset + Clone {
    /// Nome (`prism_generated::<nome>`).
    const NAME: &'static str;
    /// Configuração do tipo.
    fn info() -> SpriteSurfaceInfo;
    /// Bindings (100..) declarados em `prism_generated::<nome>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(módulo, fonte)` de `prism_generated::<nome>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// Publica os `GpuType` usados.
    fn register_types(_app: &mut App) {}
}

/// Handle do fragment gerado de um sprite.
pub fn sprite_shader_handle(name: &str) -> Handle<Shader> {
    crate::material2d::template_2d_handle(name, Template2dPass::Sprite)
}

/// Label dos pipelines de um sprite: `prism_material_<nome>_sprite`.
pub fn pipeline_label_sprite(name: &str) -> String {
    format!("prism_material_{name}_sprite")
}

/// `MaterialExtension2d::specialize` comum: os defs (variantes, `HAS_*`) e o label.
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

/// Extensão do [`App`] para registrar um sprite.
pub trait SpriteSurfaceAppExt {
    /// Registra `M` (implementado por `#[derive(SpriteSurface)]`): o [`PrismMaterialPlugin`] (se
    /// faltar), o `SpriteMaterialPlugin<M>` do Bevy, os `GpuType` usados, o módulo
    /// `prism_generated::<nome>`, o fragment gerado (quando o módulo do usuário carregar) e a
    /// validação dos bindings. Chame depois dos `DefaultPlugins` (com a feature `2d`).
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
