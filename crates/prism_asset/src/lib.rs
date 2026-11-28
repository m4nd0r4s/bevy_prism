//! Materiais como dados (Fase 4, `docs/phase-4-design.md` §2): `.mat.ron` tipado com herança,
//! `DynamicSurfaceMaterial` e save-back preservando formatação.
//!
//! - [`value`]: gramática dos valores e conversão para [`value::MatValue`].
//! - [`doc`]: parse do `.mat.ron` com a posição de cada valor.
//! - [`chain`]: herança (`parent`), ciclos e aplicação a um material tipado.
//! - [`loader`]: [`loader::MatLoader`] (tipado, sem extensão) e [`loader::MatFileLoader`]
//!   (`mat.ron`, não tipado).
//! - [`registry`]: [`registry::SurfaceMaterialRegistry`] e
//!   [`registry::SurfaceMaterialAssetExt::add_surface_material_asset`].
//! - [`dynamic`]: [`DynamicSurfaceMaterial`] (material sem tipo Rust, pelo caminho apagado).
//! - [`ron_doc`]: [`ron_doc::MatDocEdit`] (edição que preserva comentários e ordem).
//! - [`save`]: [`save::save_material`] e [`save::save_material_as`] (save-back).
//! - [`hot`]: hot reload (toque dos materiais quando uma imagem muda, o próprio save ignorado);
//!   o portão de shaders é do `prism_shader` ([`prism_shader::ShaderGate`]).
//! - [`pipelines_file`]: pre-warm de pipelines e `prism_pipelines.ron`.
//! - [`kernel_preset`]: presets de `ComputeJob` em `.kernel.ron`.
//! - [`gltf`]: remapeamento de materiais de glTF para materiais Prism.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_asset::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
//! #[material(shader = "materials/rock.wesl")]
//! struct Rock {
//!     #[param] tint: LinearRgba,
//!     #[param] moss_amount: f32,
//! }
//!
//! fn setup(server: Res<AssetServer>) {
//!     let _rock: Handle<Rock> = server.load("materials/rock.mat.ron");
//! }
//!
//! fn main() {
//!     App::new()
//!         .add_plugins((DefaultPlugins, PrismMaterialPlugin))
//!         .add_surface_material_asset::<Rock>()
//!         .add_systems(Startup, setup)
//!         .run();
//! }
//! ```

#![warn(missing_docs)]

pub mod chain;
pub mod doc;
pub mod dynamic;
pub mod error;
pub mod gltf;
pub mod hot;
pub mod kernel_preset;
pub mod loader;
pub mod pipelines_file;
pub mod registry;
pub mod ron_doc;
pub mod save;
pub mod value;

pub use dynamic::{
    DefConflict, DynamicDefs, DynamicMaterial3d, DynamicSurfaceDef, DynamicSurfaceMaterial,
    DynamicSurfaceMaterialPlugin,
};
pub use error::MatError;
pub use hot::{
    HotReloadSettings, HotReloadStats, LoadLog, MatHotReloadPlugin, MaterialReloaded,
    touch_image_users,
};
pub use kernel_preset::{KernelPreset, KernelPresetJob, KernelPresetPlugin};
pub use loader::{MatFile, MatFileLoader, MatLoader};
pub use pipelines_file::{
    PipelinePrewarmPlugin, PipelineRecord, PrewarmCommandsExt, prewarm_now, save_pipeline_record,
};
pub use registry::{
    MaterialSwaps, SurfaceMaterialAssetExt, SurfaceMaterialRegistry, swap_mesh_material,
};
pub use ron_doc::MatDocEdit;
pub use save::{
    MatSaveStore, MatStore, SaveReport, save_material, save_material_as, unsaved_fields,
};
pub use value::{Changed, MatFields, MatSchema, MatType, MatValue, Section};

/// O que é preciso para carregar materiais de arquivo.
pub mod prelude {
    pub use crate::dynamic::{
        DynamicMaterial3d, DynamicSurfaceDef, DynamicSurfaceMaterial, DynamicSurfaceMaterialPlugin,
    };
    pub use crate::gltf::{GltfRemap, GltfRemapAppExt, GltfRemapped, GltfTex, MaterialRef};
    pub use crate::kernel_preset::{KernelPresetJob, KernelPresetPlugin};
    pub use crate::pipelines_file::{PipelineRecord, PrewarmCommandsExt};
    pub use crate::registry::SurfaceMaterialAssetExt;
    pub use crate::value::{MatFields, MatValue};
}
