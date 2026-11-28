//! [`SurfaceMaterialTypes`]: os tipos de surface material registrados no app, com funções
//! apagadas por tipo para ler e escrever os campos por nome (Fase 4, inspector).
//!
//! Preenchido por [`add_surface_material`](crate::SurfaceMaterialAppExt::add_surface_material)
//! para **todo** tipo, inclusive os sem `.mat.ron` (ex.: um material com `#[storage]`, que não
//! tem `Default`). O registro do `prism_asset` (`SurfaceMaterialRegistry`) acrescenta o que
//! depende do arquivo (loader, herança, save-back).

use std::any::TypeId;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;

use crate::fields::{Changed, MatFields, MatSchema, MatSetError, MatValue};
use crate::material::SurfaceMaterial;

/// Valores por nome, na ordem do esquema.
pub type Values = Vec<(&'static str, MatValue)>;

/// Funções monomorfizadas de um tipo de surface material.
#[derive(Clone, Debug)]
pub struct SurfaceMaterialType {
    /// `TypeId` do asset.
    pub type_id: TypeId,
    /// Caminho Rust do tipo (`game::Rock`).
    pub type_path: &'static str,
    /// Nome do material (`rock`).
    pub name: &'static str,
    /// Caminho de asset do módulo WESL do usuário (`materials/rock.wesl`).
    pub shader: String,
    /// Modelo de shading (`#[material(model = ..)]`).
    pub model: crate::material::ShadingModel,
    /// Esquema dos campos editáveis.
    pub schema: fn() -> MatSchema,
    /// Ids dos assets vivos deste tipo.
    pub ids: fn(&World) -> Vec<UntypedAssetId>,
    /// Valores atuais de um asset, na ordem do esquema.
    pub snapshot: fn(&World, UntypedAssetId) -> Option<Values>,
    /// Escreve um campo; valor igual → [`Changed::No`] sem `AssetEvent::Modified`.
    pub set: fn(&mut World, UntypedAssetId, &str, &MatValue) -> Result<Changed, MatSetError>,
    /// Entidades com `MeshMaterial3d<M>` deste asset (o caminho instanciado não entra).
    pub users: fn(&mut World, UntypedAssetId) -> Vec<Entity>,
}

/// Os tipos de surface material registrados (ver o [módulo](self)).
#[derive(Resource, Default, Clone, Debug)]
pub struct SurfaceMaterialTypes(Vec<SurfaceMaterialType>);

impl SurfaceMaterialTypes {
    /// Todos, na ordem de registro.
    pub fn iter(&self) -> impl Iterator<Item = &SurfaceMaterialType> {
        self.0.iter()
    }

    /// Pelo `TypeId` do asset.
    pub fn by_type(&self, type_id: TypeId) -> Option<&SurfaceMaterialType> {
        self.0.iter().find(|t| t.type_id == type_id)
    }

    /// Pelo id (apagado) de um asset.
    pub fn by_id(&self, id: UntypedAssetId) -> Option<&SurfaceMaterialType> {
        self.by_type(id.type_id())
    }

    /// Pelo nome do material.
    pub fn by_name(&self, name: &str) -> Option<&SurfaceMaterialType> {
        self.0.iter().find(|t| t.name == name)
    }

    pub(crate) fn push(&mut self, t: SurfaceMaterialType) {
        if self.by_type(t.type_id).is_none() {
            self.0.push(t);
        }
    }
}

fn ids<M: Asset>(world: &World) -> Vec<UntypedAssetId> {
    world
        .get_resource::<Assets<M>>()
        .map(|a| a.ids().map(|id| id.untyped()).collect())
        .unwrap_or_default()
}

fn snapshot<M: Asset + MatFields>(world: &World, id: UntypedAssetId) -> Option<Values> {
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
) -> Result<Changed, MatSetError> {
    let unknown = || MatSetError::Unknown {
        name: name.to_string(),
        known: Vec::new(),
    };
    let id = id.try_typed::<M>().map_err(|_| unknown())?;
    let mut assets = world.resource_mut::<Assets<M>>();
    let Some(current) = assets.get(id) else {
        return Err(unknown());
    };
    // Compara numa cópia: sem `get_mut`, nenhum `AssetEvent::Modified`.
    let schema = M::mat_schema();
    let Some(field) = schema.field(name) else {
        return Err(MatSetError::Unknown {
            name: name.to_string(),
            known: schema.fields.iter().map(|f| f.name.to_string()).collect(),
        });
    };
    if let Some(c) = value.coerce(&field.ty)
        && current.mat_get(name).as_ref() == Some(&c)
    {
        return Ok(Changed::No);
    }
    let mut m = assets.get_mut(id).expect("existe");
    m.mat_set(name, value)
}

fn users<M: SurfaceMaterial + prism_bevy_compat::material::Material>(
    world: &mut World,
    id: UntypedAssetId,
) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut q = world.query::<(Entity, &MeshMaterial3d<M>)>();
    out.extend(
        q.iter(world)
            .filter(|(_, m)| m.0.id().untyped() == id)
            .map(|(e, _)| e),
    );
    out
}

/// A entrada de `M` (chamado pelo `add_surface_material`).
pub(crate) fn entry_of<M>(shader: String) -> SurfaceMaterialType
where
    M: SurfaceMaterial + prism_bevy_compat::material::Material,
{
    SurfaceMaterialType {
        type_id: TypeId::of::<M>(),
        type_path: M::mat_schema().type_path,
        name: M::NAME,
        shader,
        model: M::info().model,
        schema: M::mat_schema,
        ids: ids::<M>,
        snapshot: snapshot::<M>,
        set: set::<M>,
        users: users::<M>,
    }
}
