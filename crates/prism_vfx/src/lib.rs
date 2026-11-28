//! Partículas GPU construídas só com a API pública do Prism (dogfooding;
//! `docs/phase-5-design.md` §5): um **módulo de efeito** em WESL (`spawn()` e `update()`), um
//! componente [`ParticleEffect`] e, por frame, uma sequência de dispatches na GPU.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_vfx::prelude::*;
//!
//! #[derive(VfxModule, Asset, TypePath, Clone)]
//! #[vfx(shader = "vfx/sparks.wesl", capacity = 65_536, collide = Depth)]
//! struct Sparks {
//!     #[param] gravity: Vec3,
//!     #[param] drag: f32,
//! }
//!
//! fn setup(mut commands: Commands, mut effects: ResMut<Assets<Sparks>>) {
//!     commands.spawn((
//!         ParticleEffect::new(effects.add(Sparks { gravity: Vec3::Y * -9.8, drag: 0.2 }))
//!             .spawn_rate(2_000.0)
//!             .sort(VfxSort::BackToFront),
//!         Transform::from_xyz(0.0, 1.0, 0.0),
//!     ));
//! }
//!
//! App::new()
//!     .add_plugins(DefaultPlugins)
//!     // + os plugins do Prism (`bevy_prism::PrismPlugins` já inclui o `PrismVfxPlugin`)
//!     .add_vfx_module::<Sparks>()
//!     .add_systems(Startup, setup);
//! ```
//!
//! ```wesl
//! // assets/vfx/sparks.wesl
//! import bevy_prism::vfx::{Particle, SpawnInput, UpdateInput, random3};
//! import prism_generated::sparks;
//! fn spawn(in: SpawnInput) -> Particle {
//!     var p = in.particle;
//!     p.vel = random3(in.seed) * 4.0;
//!     p.life = 1.5;
//!     return p;
//! }
//! fn update(in: UpdateInput, p: Particle) -> Particle {
//!     var q = p;
//!     q.vel += sparks::params.gravity * in.dt;
//!     return q;
//! }
//! ```
//!
//! # Por frame, por efeito
//!
//! 1. `FrameStart`: início (contadores), nascimentos (`spawn_rate` × dt e `burst`, nos slots
//!    mortos), `update()` em toda partícula viva (o `prism_vfx` integra `pos += vel * dt`,
//!    envelhece e mata com `age >= life`, reconstrói a lista de mortos e grava os eventos de morte
//!    se algum efeito é filho deste), e os nascimentos por evento dos sub-emissores
//!    ([`ParticleEffect::on_death_of`]: `n` filhos por morte do pai, no mesmo frame).
//! 2. Por câmera (`AfterPrepass`), com `collide = Depth` ou [`VfxSort::BackToFront`]: colisão
//!    com a depth/normal do prepass (`bevy_prism::scene::math`) e a chave de ordenação.
//! 3. `Compact` das vivas → separação → `RadixSort` (se ordenado) → `ArgsFromCount` → montagem
//!    das instâncias (indireta) → `GpuInstances::indirect_at` + [`InstancedMaterial`] com o
//!    `SurfaceMaterial` do usuário ([`VfxRender::billboard`]).
//!
//! # Fronteira
//!
//! Só depende das crates públicas do Prism (`prism_compute`, `prism_gpu`, `prism_shader`,
//! `prism_std`, `prism_instances`, `prism_material`), nunca do `prism_bevy_compat`
//! (`tests/boundary.rs`).
//!
//! [`InstancedMaterial`]: prism_instances::InstancedMaterial

#![warn(missing_docs)]

extern crate self as prism_vfx;

mod effect;
mod kernels;
pub mod types;

use bevy::prelude::*;
use prism_gpu::GpuType;
use prism_shader::GeneratedModulesAppExt;

pub use effect::{
    ParticleEffect, ParticleEffectStats, VfxBuffers, VfxCollision, VfxMaterial, VfxRender,
    VfxRuntime, VfxSort, VfxSystems,
};
pub use kernels::{sim_asset_path, sim_handle, sim_source, user_module_path};
pub use prism_macros::VfxModule;
pub use types::{KeyId, Particle};

/// Colisão de um tipo de efeito (`#[vfx(collide = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VfxCollide {
    /// Sem colisão.
    #[default]
    None,
    /// Com a depth (e as normais) do prepass de cada câmera (`DepthPrepass` + `NormalPrepass`,
    /// `Msaa::Off`).
    Depth,
}

/// Configuração de um tipo de efeito (de `#[vfx(..)]`).
#[derive(Clone, Copy, Debug)]
pub struct VfxInfo {
    /// Caminho de asset do módulo WESL do efeito.
    pub shader: &'static str,
    /// Partículas no máximo (vivas ao mesmo tempo).
    pub capacity: u32,
    /// Colisão.
    pub collide: VfxCollide,
}

/// Um tipo de efeito: o módulo WESL com `spawn()`/`update()` e os parâmetros `#[param]`
/// (`prism_generated::<nome>::params`). Implementado por `#[derive(VfxModule)]`.
pub trait VfxModule: Asset + Clone {
    /// Os parâmetros `#[param]` como uniform.
    type Params: GpuType + Copy + Default + Send + Sync + 'static;
    /// Nome em snake_case (`sparks`).
    const NAME: &'static str;
    /// Módulo de bindings gerado (`prism_generated::sparks`).
    const MODULE: &'static str;
    /// Configuração do tipo.
    fn info() -> VfxInfo;
    /// Os parâmetros atuais.
    fn params(&self) -> Self::Params;
}

/// Extensão do [`App`] para registrar tipos de efeito.
pub trait VfxModuleAppExt {
    /// Registra o efeito `M`: o asset, o shader de simulação gerado, o kernel e os sistemas.
    /// Adiciona o [`PrismVfxPlugin`] se faltar. Idempotente.
    fn add_vfx_module<M: VfxModule>(&mut self) -> &mut Self;
}

impl VfxModuleAppExt for App {
    fn add_vfx_module<M: VfxModule>(&mut self) -> &mut Self {
        if self.world().contains_resource::<effect::Registered<M>>() {
            return self;
        }
        if !self.is_plugin_added::<PrismVfxPlugin>() {
            self.add_plugins(PrismVfxPlugin);
        }
        self.init_asset::<M>();
        self.insert_resource(effect::Registered::<M>::default());
        kernels::register_sim::<M>(self);
        // O módulo do usuário, carregado já (o shader gerado o importa).
        if let Some(server) = self.world().get_resource::<AssetServer>() {
            let h: Handle<Shader> = server.load(M::info().shader);
            self.world_mut()
                .resource_mut::<effect::UserModules>()
                .0
                .push(h.untyped());
        }
        effect::add_systems::<M>(self);
        self
    }
}

/// Plugin do `prism_vfx`: o módulo WESL `bevy_prism::vfx` (e `bevy_prism::vfx::draw`), os
/// kernels fixos e os sistemas. Adicione depois dos plugins do Prism (o
/// `bevy_prism::PrismPlugins` já o inclui com a feature `vfx`).
pub struct PrismVfxPlugin;

impl Plugin for PrismVfxPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Assets<Shader>>() {
            use prism_gpu::GpuTypeAppExt;
            app.register_gpu_type::<Particle>()
                .register_gpu_type::<KeyId>()
                .register_wesl_module("bevy_prism::vfx", include_str!("wesl/vfx.wesl"))
                .register_wesl_module("bevy_prism::vfx::draw", include_str!("wesl/draw.wesl"));
        }
        kernels::register_fixed(app);
        effect::build(app);
    }
}

/// API de uso do `prism_vfx`.
pub mod prelude {
    pub use crate::{
        ParticleEffect, ParticleEffectStats, PrismVfxPlugin, VfxBuffers, VfxCollide, VfxCollision,
        VfxMaterial, VfxModule, VfxModuleAppExt, VfxRender, VfxSort,
    };
}

/// Caminhos usados pelo código gerado por `#[derive(VfxModule)]`. Não é API pública.
#[doc(hidden)]
pub mod __private {
    pub use prism_gpu as gpu;
}
