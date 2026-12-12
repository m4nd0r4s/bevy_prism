//! Materials as data (Phase 4, `docs/phase-4-design.md` §2): typed `.mat.ron` with inheritance,
//! `DynamicSurfaceMaterial` and format-preserving save-back.
//!
//! - [`value`]: value grammar and conversion to [`value::MatValue`].
//! - [`doc`]: `.mat.ron` parsing with the position of each value.
//! - [`chain`]: inheritance (`parent`), cycles and application to a typed material.
//! - [`loader`]: [`loader::MatLoader`] (typed, no extension) and [`loader::MatFileLoader`]
//!   (`mat.ron`, untyped).
//! - [`registry`]: [`registry::SurfaceMaterialRegistry`] and
//!   [`registry::SurfaceMaterialAssetExt::add_surface_material_asset`].
//! - [`dynamic`]: [`DynamicSurfaceMaterial`] (material without a Rust type, via the type-erased
//!   path); with the `2d` feature, `dynamic2d`: `DynamicSurfaceMaterial2d` for `Mesh2d`.
//! - [`ron_doc`]: [`ron_doc::MatDocEdit`] (editing that preserves comments and order).
//! - [`save`]: [`save::save_material`] and [`save::save_material_as`] (save-back).
//! - [`hot`]: hot reload (touches materials when an image changes, ignores our own save);
//!   the shader gate belongs to `prism_shader` ([`prism_shader::ShaderGate`]).
//! - [`pipelines_file`]: pipeline pre-warm and `prism_pipelines.ron`.
//! - [`kernel_preset`]: `ComputeJob` presets in `.kernel.ron`.
//! - [`gltf`]: remapping glTF materials to Prism materials.
//! - `graph` (feature `graph`): the shader graph, `.pgraph` as a `Shader` and as a dynamic
//!   material, and `graph:` in `.mat.ron` (`docs/shader-graph-proposal.md`).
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
pub mod dyn_instance;
mod dyn_user;
pub mod dynamic;
#[cfg(feature = "2d")]
pub mod dynamic2d;
pub mod error;
pub mod gltf;
#[cfg(feature = "graph")]
pub mod graph;
pub mod hot;
pub mod kernel_preset;
pub mod loader;
pub mod pipelines_file;
pub mod registry;
pub mod reload;
pub mod ron_doc;
pub mod save;
pub mod value;

pub use dyn_instance::DynamicInstance;
pub use dynamic::{
    DynamicAsset, DynamicDefs, DynamicMaterial3d, DynamicSurfaceDef, DynamicSurfaceMaterial,
    DynamicSurfaceMaterialPlugin, GraphSeed, SurfaceTextureDim, TextureDecl, register_preview,
};
#[cfg(feature = "2d")]
pub use dynamic2d::{
    DynamicDefs2d, DynamicMaterial2d, DynamicSurfaceMaterial2d, DynamicSurfaceMaterial2dPlugin,
};
pub use error::MatError;
#[cfg(feature = "graph")]
pub use graph::{
    GraphDiagnostics, GraphHosts, GraphRegistry, LibraryProblem, NodeLibrary, NodeLibrarySettings,
    NodesSidecar, PgraphPlugin, RescanNodeRoots, host_from_schema, host_ty, library_problems,
    reseed_material, swap_materials,
};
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
    MaterialSwaps, SurfaceMaterialAssetExt, SurfaceMaterialRegistry, is_2d_material,
    material_users, strong_handle, swap_mesh_material,
};
pub use reload::{PrismAssetKind, PrismAssetReloaded, PrismReloadPlugin};
pub use ron_doc::MatDocEdit;
pub use save::{
    MatSaveStore, MatStore, SaveReport, save_material, save_material_as, unsaved_fields,
};
pub use value::{Changed, MatFields, MatSchema, MatType, MatValue, Section};

/// What you need to load materials from files.
pub mod prelude {
    pub use crate::dyn_instance::DynamicInstance;
    pub use crate::dynamic::{
        DynamicMaterial3d, DynamicSurfaceDef, DynamicSurfaceMaterial, DynamicSurfaceMaterialPlugin,
        SurfaceTextureDim,
    };
    #[cfg(feature = "2d")]
    pub use crate::dynamic2d::{
        DynamicMaterial2d, DynamicSurfaceMaterial2d, DynamicSurfaceMaterial2dPlugin,
    };
    pub use crate::gltf::{GltfRemap, GltfRemapAppExt, GltfRemapped, GltfTex, MaterialRef};
    #[cfg(feature = "graph")]
    pub use crate::graph::PgraphPlugin;
    pub use crate::kernel_preset::{KernelPresetJob, KernelPresetPlugin};
    pub use crate::pipelines_file::{PipelineRecord, PrewarmCommandsExt};
    pub use crate::registry::SurfaceMaterialAssetExt;
    pub use crate::value::{MatFields, MatValue};
}
