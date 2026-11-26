//! [`SurfaceMaterialRegistry`] e [`SurfaceMaterialAssetExt::add_surface_material_asset`]
//! (`docs/fase-4-design.md` §2.2): a interface apagada por tipo que o inspector, o glTF, o
//! save-back e o material dinâmico usam igualmente.

use std::any::TypeId;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;
use prism_bevy_compat::material::Material;
use prism_material::{SurfaceMaterial, SurfaceMaterialAppExt};

use crate::chain::{self, ChainFile};
use crate::error::MatError;
use crate::loader::{MatFile, MatFileLoader, MatLoader};
use crate::value::{Changed, MatFields, MatSchema, MatValue};

/// Valores por nome, na ordem do esquema.
pub type MatSnapshot = Vec<(&'static str, MatValue)>;

/// Funções monomorfizadas de um tipo de material registrado.
#[derive(Clone)]
pub struct RegistryEntry {
    /// `TypeId` do asset.
    pub type_id: TypeId,
    /// Caminho Rust do tipo (`game::Rock`).
    pub type_path: &'static str,
    /// Nome do material (`rock`).
    pub name: &'static str,
    /// Esquema.
    pub schema: fn() -> MatSchema,
    /// `asset_server.load::<M>(path)`.
    pub load: fn(&AssetServer, AssetPath<'static>) -> UntypedHandle,
    /// Insere `MeshMaterial3d<M>(handle)` na entidade.
    pub insert_mesh_material: fn(&mut EntityWorldMut, UntypedHandle),
    /// Valores atuais do asset.
    pub snapshot: fn(&World, UntypedAssetId) -> Option<MatSnapshot>,
    /// Escreve um campo (compara antes: valor igual → [`Changed::No`] sem `Modified`).
    pub set: fn(&mut World, UntypedAssetId, &str, &MatValue) -> Result<Changed, MatError>,
    /// Valores do `Default` do tipo.
    pub defaults: fn() -> MatSnapshot,
    /// Valores efetivos de uma cadeia (`Default` + arquivos), texturas pelo `AssetServer`.
    pub effective: fn(&AssetServer, &[ChainFile]) -> Result<MatSnapshot, MatError>,
}

/// Registro dos surface materials que têm `.mat.ron` (preenchido por
/// [`SurfaceMaterialAssetExt::add_surface_material_asset`]).
#[derive(Resource, Default, Clone)]
pub struct SurfaceMaterialRegistry {
    entries: Vec<RegistryEntry>,
}

impl SurfaceMaterialRegistry {
    /// Todas as entradas.
    pub fn entries(&self) -> &[RegistryEntry] {
        &self.entries
    }

    /// Pelo nome do `type:` (caminho Rust ou nome do material, decisão P1).
    pub fn by_name(&self, name: &str) -> Option<&RegistryEntry> {
        self.entries
            .iter()
            .find(|e| chain::type_matches(name, e.type_path, e.name))
    }

    /// Pelo `TypeId` do asset.
    pub fn by_type(&self, type_id: TypeId) -> Option<&RegistryEntry> {
        self.entries.iter().find(|e| e.type_id == type_id)
    }

    /// Pelo id (apagado) de um asset.
    pub fn by_id(&self, id: UntypedAssetId) -> Option<&RegistryEntry> {
        self.by_type(id.type_id())
    }
}

/// Registra o `.mat.ron` de um surface material.
pub trait SurfaceMaterialAssetExt {
    /// `add_surface_material::<M>()` (se faltar) + o loader tipado [`MatLoader<M>`], o loader
    /// não tipado [`MatFileLoader`] (uma vez) e a entrada de `M` no [`SurfaceMaterialRegistry`].
    fn add_surface_material_asset<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial + Material + MatFields + Default + TypePath,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone;
}

fn snapshot<M: Asset + MatFields>(world: &World, id: UntypedAssetId) -> Option<MatSnapshot> {
    let id = id.try_typed::<M>().ok()?;
    world
        .get_resource::<Assets<M>>()?
        .get(id)
        .map(|m| m.mat_read())
}

fn set<M: Asset + MatFields>(
    world: &mut World,
    id: UntypedAssetId,
    name: &str,
    value: &MatValue,
) -> Result<Changed, MatError> {
    let id = id
        .try_typed::<M>()
        .map_err(|e| MatError::Other(e.to_string()))?;
    let mut assets = world.resource_mut::<Assets<M>>();
    let Some(current) = assets.get(id) else {
        return Err(MatError::Other(format!("asset {id:?} não existe")));
    };
    // Compara numa cópia do campo: sem `get_mut`, nenhum `AssetEvent::Modified`.
    let schema = M::mat_schema();
    let Some(field) = schema.field(name) else {
        return Err(crate::value::MatSetError::Unknown {
            name: name.to_string(),
            known: schema.fields.iter().map(|f| f.name.to_string()).collect(),
        }
        .into());
    };
    if let Some(c) = value.coerce(&field.ty)
        && current.mat_get(name).as_ref() == Some(&c)
    {
        return Ok(Changed::No);
    }
    let mut m = assets.get_mut(id).expect("existe");
    Ok(m.mat_set(name, value)?)
}

fn effective<M: SurfaceMaterial + MatFields + Default>(
    server: &AssetServer,
    chain: &[ChainFile],
) -> Result<MatSnapshot, MatError> {
    let m: M = crate::loader::build_typed(chain, &mut |p| server.load(p))?;
    Ok(m.mat_read())
}

impl SurfaceMaterialAssetExt for App {
    fn add_surface_material_asset<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial + Material + MatFields + Default + TypePath,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone,
    {
        self.add_surface_material::<M>();
        if !self.world().contains_resource::<AssetServer>() {
            return self;
        }
        self.init_resource::<SurfaceMaterialRegistry>();
        if self
            .world()
            .resource::<SurfaceMaterialRegistry>()
            .by_type(TypeId::of::<M>())
            .is_some()
        {
            return self;
        }
        if !self.world().contains_resource::<MatFileLoaderInstalled>() {
            self.insert_resource(MatFileLoaderInstalled)
                .init_asset::<MatFile>()
                .register_asset_loader(MatFileLoader);
        }
        self.register_asset_loader(MatLoader::<M>::default());
        let entry = RegistryEntry {
            type_id: TypeId::of::<M>(),
            type_path: M::type_path(),
            name: M::NAME,
            schema: M::mat_schema,
            load: |server, path| server.load::<M>(path).untyped(),
            insert_mesh_material: |e, h| {
                e.insert(MeshMaterial3d::<M>(h.typed::<M>()));
            },
            snapshot: snapshot::<M>,
            set: set::<M>,
            defaults: || M::default().mat_read(),
            effective: effective::<M>,
        };
        self.world_mut()
            .resource_mut::<SurfaceMaterialRegistry>()
            .entries
            .push(entry);
        self
    }
}

#[derive(Resource)]
struct MatFileLoaderInstalled;
