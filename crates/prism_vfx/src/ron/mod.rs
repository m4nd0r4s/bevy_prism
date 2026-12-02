//! `.vfx.ron`: a [`Vfx`] as data, with inheritance and hot reload. There is no derive: the file
//! names existing modules and materials (decision D8).
//!
//! ```ron
//! // assets/vfx/blast.vfx.ron
//! (
//!     inherits: "vfx/blast_base.vfx.ron",        // optional: this file overrides it, field by field
//!     duration: 2.5,
//!     params: {
//!         "color": Color(Rgba(1.0, 0.45, 0.1, 1.0)),   // Float, Vec2, Vec3, Vec4 or Color
//!         "scale": Float(1.0),
//!     },
//!     emitters: {
//!         "sparks": (
//!             module: (type: "sparks", params: (speed: 14.0, drag: 0.6)),
//!             capacity: 2048,
//!             spawn: [Burst(at: 0.02, count: 600)],
//!             max_lifetime: 1.5,
//!             render: Stretched(material: "vfx/spark.mat.ron", velocity_scale: 0.04),
//!             bind: { "speed": "scale" },              // module field <- parameter (set-level)
//!         ),
//!     },
//!     tracks: {
//!         "flash": Light(intensity: Keys([(0.0, 0.0), (0.03, 80000.0), (0.5, 0.0)]), color: Param("color")),
//!         "shake": CameraShake(amplitude: 0.4, duration: 0.35),
//!     },
//!     lod: (cull_distance: 120.0, reduce_from: 40.0, min_spawn_scale: 0.25),
//! )
//! ```
//!
//! The full grammar, an annotated sample, the inheritance and hot reload rules are in the guide
//! (`docs/guide/vfx.md`, section 21). What it needs from the app:
//!
//! - Modules named by `type:` are registered with [`add_vfx_module_data`](crate::VfxModuleAppExt::add_vfx_module_data)
//!   (the module needs a `Default`).
//! - Materials are `.mat.ron` files, inline `.mat.ron` bodies, or the name of a registered particle
//!   material; [`StdParticleMaterial`](prism_particles::StdParticleMaterial) is always known, others are
//!   registered with [`add_vfx_material`](VfxMaterialAppExt::add_vfx_material).
//!
//! Errors name the file, line, column and the **field path** (`emitters.sparks.module.params.speed`),
//! with a suggestion for a misspelled name, and a broken reload keeps the last good version running.

pub(crate) mod build;
pub mod doc;
pub mod edit;

use std::sync::{Arc, RwLock};

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use prism_asset::chain::ChainFile;
use prism_asset::loader::build_typed;
use prism_asset::value::MatFields;
use prism_material::SurfaceMaterial;
use prism_particles::{
    ModuleEntry, ParticleMaterial, ParticleModuleRegistry, ParticleRender, ParticleShape, Stretch,
};

use crate::vfx::Vfx;

pub use build::{MAX_INHERIT_DEPTH, VfxError};

type BuildMaterial = fn(
    &[ChainFile],
    &mut LoadContext<'_>,
    ParticleShape,
    Stretch,
    Option<Handle<Mesh>>,
) -> Result<ParticleRender, prism_asset::MatError>;

/// A particle material a `.vfx.ron` can name, with its type erased.
#[derive(Clone)]
pub struct MaterialEntry {
    /// The material's name (`#[material(name = ..)]`).
    pub name: &'static str,
    /// The Rust path of the type.
    pub type_path: &'static str,
    build: BuildMaterial,
}

impl MaterialEntry {
    /// The entry of `M`.
    pub fn of<M>() -> Self
    where
        M: ParticleMaterial + SurfaceMaterial + MatFields + Default + TypePath + Asset,
    {
        let schema = M::mat_schema();
        Self {
            name: schema.name,
            type_path: schema.type_path,
            build: |chain, ctx, shape, stretch, mesh| {
                let m = build_typed::<M>(chain, &mut |p: AssetPath<'static>| ctx.load::<Image>(p))?;
                if shape != ParticleShape::Billboard && !M::ATTRS {
                    return Err(prism_asset::MatError::Other(format!(
                        "`{}` does not read the particle attributes, so it can only draw billboards \
                         (set `const ATTRS: bool = true` in its `ParticleMaterial` impl)",
                        M::type_path()
                    )));
                }
                Ok(ParticleRender::from_value(shape, m, stretch, mesh))
            },
        }
    }

    /// Does `name` (a material's `type:` or a bare material name in a `.vfx.ron`) name this one?
    pub fn matches(&self, name: &str) -> bool {
        let short = self.type_path.rsplit("::").next().unwrap_or(self.type_path);
        name == self.name || name == self.type_path || name == short
    }
}

/// What the loader looks names up in: the modules a `type:` can name and the particle materials a
/// `material:` can name. Shared with the loader (which runs on another thread), so registering
/// after the plugin was built still reaches it.
#[derive(Resource, Clone, Default)]
pub struct VfxRegistries {
    modules: Arc<RwLock<Vec<ModuleEntry>>>,
    materials: Arc<RwLock<Vec<MaterialEntry>>>,
}

impl VfxRegistries {
    /// Registers the module of `entry` (it must be buildable by name).
    pub fn add_module(&self, entry: ModuleEntry) {
        let mut v = self.modules.write().unwrap_or_else(|e| e.into_inner());
        if !v.iter().any(|e| e.name == entry.name) {
            v.push(entry);
        }
    }

    /// Registers a material.
    pub fn add_material(&self, entry: MaterialEntry) {
        let mut v = self.materials.write().unwrap_or_else(|e| e.into_inner());
        if !v.iter().any(|e| e.type_path == entry.type_path) {
            v.push(entry);
        }
    }

    /// The names of the modules a `type:` can use.
    pub fn module_names(&self) -> Vec<&'static str> {
        self.modules
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| e.name)
            .collect()
    }

    /// The names of the materials a `material:` can use.
    pub fn material_names(&self) -> Vec<&'static str> {
        self.materials
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|e| e.name)
            .collect()
    }
}

/// [`App`] extension: particle materials a `.vfx.ron` can use.
pub trait VfxMaterialAppExt {
    /// Makes the particle material `M` nameable from a `.vfx.ron` (a `material:` path to a
    /// `.mat.ron` whose `type:` names it, an inline `.mat.ron` body, or its name). `M` must be
    /// registered as a surface material on its own (`add_surface_material`).
    fn add_vfx_material<M>(&mut self) -> &mut Self
    where
        M: ParticleMaterial + SurfaceMaterial + MatFields + Default + TypePath + Asset;
}

impl VfxMaterialAppExt for App {
    fn add_vfx_material<M>(&mut self) -> &mut Self
    where
        M: ParticleMaterial + SurfaceMaterial + MatFields + Default + TypePath + Asset,
    {
        self.world_mut()
            .get_resource_or_init::<VfxRegistries>()
            .add_material(MaterialEntry::of::<M>());
        self
    }
}

/// The loader of `.vfx.ron` (extension `vfx.ron`).
#[derive(TypePath)]
pub struct VfxLoader {
    registries: VfxRegistries,
}

impl VfxLoader {
    /// A loader that looks modules and materials up in `registries`.
    pub fn new(registries: VfxRegistries) -> Self {
        Self { registries }
    }
}

impl AssetLoader for VfxLoader {
    type Asset = Vfx;
    type Settings = ();
    type Error = VfxError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<Vfx, VfxError> {
        let path = ctx.path().clone_owned();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| VfxError::Io {
                file: path.to_string(),
                message: e.to_string(),
            })?;
        let text = String::from_utf8(bytes).map_err(|e| VfxError::Io {
            file: path.to_string(),
            message: e.to_string(),
        })?;
        let mut tree = build::read_tree(ctx, path.clone(), text).await?;
        build::read_module_parents(ctx, &mut tree).await?;
        let chains = build::read_material_chains(ctx, &tree).await?;
        let modules = self
            .registries
            .modules
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let materials = self
            .registries
            .materials
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        build::build_vfx(ctx, &tree, chains, &modules, &materials)
    }

    fn extensions(&self) -> &[&str] {
        &["vfx.ron"]
    }
}

pub(crate) fn build(app: &mut App) {
    let registries = app
        .world_mut()
        .get_resource_or_init::<VfxRegistries>()
        .clone();
    // `StdParticleMaterial` is always known.
    registries.add_material(MaterialEntry::of::<prism_particles::StdParticleMaterial>());
    // Modules registered with `add_particle_module_default` before this plugin.
    if let Some(reg) = app.world().get_resource::<ParticleModuleRegistry>() {
        for e in reg.entries().iter().filter(|e| e.can_construct()) {
            registries.add_module(e.clone());
        }
    }
    if app.world().contains_resource::<AssetServer>() {
        app.register_asset_loader(VfxLoader::new(registries));
    }
}
