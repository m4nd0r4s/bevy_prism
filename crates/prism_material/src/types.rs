//! [`SurfaceMaterialTypes`]: the surface material types registered in the app, with type-erased
//! functions to read and write fields by name (Phase 4, inspector).
//!
//! Filled by [`add_surface_material`](crate::SurfaceMaterialAppExt::add_surface_material)
//! for **every** type, including those without a `.mat.ron` (e.g. a material with `#[storage]`,
//! which has no `Default`). The `prism_asset` registry (`SurfaceMaterialRegistry`) adds what
//! depends on the file (loader, inheritance, save-back).

use std::any::TypeId;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;

use crate::fields::{Changed, MatFields, MatSchema, MatSetError, MatValue};
use crate::material::SurfaceMaterial;

/// Values by name, in schema order.
pub type Values = Vec<(&'static str, MatValue)>;

/// Monomorphized functions of a surface material type.
#[derive(Clone, Debug)]
pub struct SurfaceMaterialType {
    /// `TypeId` of the asset.
    pub type_id: TypeId,
    /// Rust path of the type (`game::Rock`).
    pub type_path: &'static str,
    /// Material name (`rock`).
    pub name: &'static str,
    /// Asset path of the user's WESL module (`materials/rock.wesl`).
    pub shader: String,
    /// Shading model (`#[material(model = ..)]`).
    pub model: crate::material::ShadingModel,
    /// Schema of the editable fields.
    pub schema: fn() -> MatSchema,
    /// Ids of the live assets of this type.
    pub ids: fn(&World) -> Vec<UntypedAssetId>,
    /// Current values of an asset, in schema order.
    pub snapshot: fn(&World, UntypedAssetId) -> Option<Values>,
    /// Writes a field; an equal value → [`Changed::No`] without `AssetEvent::Modified`.
    pub set: fn(&mut World, UntypedAssetId, &str, &MatValue) -> Result<Changed, MatSetError>,
    /// Entities with `MeshMaterial3d<M>` of this asset (the instanced path is not included).
    pub users: fn(&mut World, UntypedAssetId) -> Vec<Entity>,
}

/// The registered surface material types (see the [module](self)).
#[derive(Resource, Default, Clone, Debug)]
pub struct SurfaceMaterialTypes(Vec<SurfaceMaterialType>);

impl SurfaceMaterialTypes {
    /// All of them, in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &SurfaceMaterialType> {
        self.0.iter()
    }

    /// By the asset's `TypeId`.
    pub fn by_type(&self, type_id: TypeId) -> Option<&SurfaceMaterialType> {
        self.0.iter().find(|t| t.type_id == type_id)
    }

    /// By an asset's (untyped) id.
    pub fn by_id(&self, id: UntypedAssetId) -> Option<&SurfaceMaterialType> {
        self.by_type(id.type_id())
    }

    /// By material name.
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
    // Compare on a copy: no `get_mut`, so no `AssetEvent::Modified`.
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
    let mut m = assets.get_mut(id).expect("exists");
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

/// The entry for `M` (called by `add_surface_material`).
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
