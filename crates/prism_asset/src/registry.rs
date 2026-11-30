//! [`SurfaceMaterialRegistry`] and [`SurfaceMaterialAssetExt::add_surface_material_asset`]
//! (`docs/phase-4-design.md` §2.2): the type-erased interface that the inspector, glTF, save-back
//! and the dynamic material all use alike.

use std::any::{Any, TypeId};

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;
use prism_bevy_compat::material::Material;
use prism_material::{SurfaceMaterial, SurfaceMaterialAppExt};

use crate::chain::{self, ChainFile};
use crate::error::MatError;
use crate::loader::{MatFile, MatFileLoader, MatLoader};
use crate::value::{Changed, MatFields, MatSchema, MatValue};

/// Values by name, in schema order.
pub type MatSnapshot = Vec<(&'static str, MatValue)>;

/// Monomorphized functions of a registered material type.
#[derive(Clone)]
pub struct RegistryEntry {
    /// The asset's `TypeId`.
    pub type_id: TypeId,
    /// Rust path of the type (`game::Rock`).
    pub type_path: &'static str,
    /// Material name (`rock`).
    pub name: &'static str,
    /// Schema.
    pub schema: fn() -> MatSchema,
    /// `asset_server.load::<M>(path)`.
    pub load: fn(&AssetServer, AssetPath<'static>) -> UntypedHandle,
    /// Inserts `MeshMaterial3d<M>(handle)` on the entity.
    ///
    /// **Order (prism-sjr.24):** changing an entity's material type must happen **before**
    /// `PostUpdate` (where Bevy decides what to re-specialize); swapping later, one frame goes out
    /// with the old type's pipeline and the new one's bind group, and wgpu crashes the app. Use
    /// [`swap_mesh_material`] in an `Update` system (or earlier), or [`MaterialSwaps::queue`],
    /// which applies it on the next `Update` from anywhere.
    pub insert_mesh_material: fn(&mut EntityWorldMut, UntypedHandle),
    /// Current values of the asset.
    pub snapshot: fn(&World, UntypedAssetId) -> Option<MatSnapshot>,
    /// Writes a field (compares first: same value → [`Changed::No`] without `Modified`).
    pub set: fn(&mut World, UntypedAssetId, &str, &MatValue) -> Result<Changed, MatError>,
    /// Values of the type's `Default`.
    pub defaults: fn() -> MatSnapshot,
    /// Effective values of a chain (`Default` + files), textures via the `AssetServer`.
    pub effective: fn(&AssetServer, &[ChainFile]) -> Result<MatSnapshot, MatError>,
    /// Copy of the asset (hot reload: ignore our own save).
    pub clone_asset: fn(&World, UntypedAssetId) -> Option<Box<dyn Any + Send + Sync>>,
    /// Puts back a copy made by `clone_asset`.
    pub restore_asset: fn(&mut World, UntypedAssetId, Box<dyn Any + Send + Sync>),
    /// Touches the assets that use the image (B10); returns how many.
    pub touch_image_users: fn(&mut World, AssetId<Image>) -> usize,
    /// Removes `MeshMaterial3d<M>` from the entity.
    pub remove_mesh_material: fn(&mut EntityWorldMut),
    /// Adds a copy made by `clone_asset` as a new asset.
    pub add_asset: fn(&mut World, Box<dyn Any + Send + Sync>) -> Option<UntypedHandle>,
    /// A strong handle to the live asset `id` (the same asset, not a copy), if it exists.
    pub strong_handle: fn(&mut World, UntypedAssetId) -> Option<UntypedHandle>,
}

/// Registry of the surface materials that have a `.mat.ron` (filled by
/// [`SurfaceMaterialAssetExt::add_surface_material_asset`]).
#[derive(Resource, Default, Clone)]
pub struct SurfaceMaterialRegistry {
    entries: Vec<RegistryEntry>,
}

impl SurfaceMaterialRegistry {
    /// All entries.
    pub fn entries(&self) -> &[RegistryEntry] {
        &self.entries
    }

    /// By the `type:` name (Rust path or material name, decision P1).
    pub fn by_name(&self, name: &str) -> Option<&RegistryEntry> {
        self.entries
            .iter()
            .find(|e| chain::type_matches(name, e.type_path, e.name))
    }

    /// By the asset's `TypeId`.
    pub fn by_type(&self, type_id: TypeId) -> Option<&RegistryEntry> {
        self.entries.iter().find(|e| e.type_id == type_id)
    }

    /// By an asset's (type-erased) id.
    pub fn by_id(&self, id: UntypedAssetId) -> Option<&RegistryEntry> {
        self.by_type(id.type_id())
    }
}

/// Registers the `.mat.ron` of a surface material.
pub trait SurfaceMaterialAssetExt {
    /// `add_surface_material::<M>()` (if missing) + the typed loader [`MatLoader<M>`], the untyped
    /// loader [`MatFileLoader`] (once) and the entry for `M` in the [`SurfaceMaterialRegistry`].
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
        return Err(MatError::Other(format!("asset {id:?} does not exist")));
    };
    // Compare on a copy of the field: without `get_mut`, no `AssetEvent::Modified`.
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
    let mut m = assets.get_mut(id).expect("exists");
    Ok(m.mat_set(name, value)?)
}

fn clone_asset<M: Asset + Clone>(
    world: &World,
    id: UntypedAssetId,
) -> Option<Box<dyn Any + Send + Sync>> {
    let m = world
        .get_resource::<Assets<M>>()?
        .get(id.try_typed::<M>().ok()?)?;
    Some(Box::new(m.clone()))
}

fn restore_asset<M: Asset>(world: &mut World, id: UntypedAssetId, v: Box<dyn Any + Send + Sync>) {
    let (Ok(id), Ok(v)) = (id.try_typed::<M>(), v.downcast::<M>()) else {
        return;
    };
    if let Some(mut m) = world.resource_mut::<Assets<M>>().get_mut(id) {
        *m = *v;
    }
}

fn add_asset<M: Asset>(world: &mut World, v: Box<dyn Any + Send + Sync>) -> Option<UntypedHandle> {
    let v = v.downcast::<M>().ok()?;
    Some(world.resource_mut::<Assets<M>>().add(*v).untyped())
}

fn strong_handle_of<M: Asset>(world: &mut World, id: UntypedAssetId) -> Option<UntypedHandle> {
    let id = id.try_typed::<M>().ok()?;
    world
        .get_resource_mut::<Assets<M>>()?
        .get_strong_handle(id)
        .map(Handle::untyped)
}

fn touch_image_users<M: Asset + MatFields>(world: &mut World, image: AssetId<Image>) -> usize {
    let Some(mut assets) = world.get_resource_mut::<Assets<M>>() else {
        return 0;
    };
    let ids: Vec<AssetId<M>> = assets
        .iter()
        .filter(|(_, m)| {
            m.mat_read()
                .iter()
                .any(|(_, v)| matches!(v, MatValue::Texture(Some(h)) if h.id() == image))
        })
        .map(|(id, _)| id)
        .collect();
    for id in &ids {
        if let Some(m) = assets.get_mut(*id) {
            m.into_inner();
        }
    }
    ids.len()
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
        let log = self
            .world_mut()
            .get_resource_or_init::<crate::hot::LoadLog>()
            .clone();
        self.register_asset_loader(MatLoader::<M>::with_log(log));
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
            clone_asset: clone_asset::<M>,
            restore_asset: restore_asset::<M>,
            touch_image_users: touch_image_users::<M>,
            remove_mesh_material: |e| {
                e.remove::<MeshMaterial3d<M>>();
            },
            add_asset: add_asset::<M>,
            strong_handle: strong_handle_of::<M>,
        };
        self.world_mut()
            .resource_mut::<SurfaceMaterialRegistry>()
            .entries
            .push(entry);
        if !self.world().contains_resource::<MaterialSwaps>() {
            self.init_resource::<MaterialSwaps>()
                .add_systems(Update, apply_material_swaps);
        }
        crate::hot::track_material::<M>(self);
        crate::pipelines_file::track_prewarm::<M>(self);
        self
    }
}

#[derive(Resource)]
struct MatFileLoaderInstalled;

/// Replaces the material of `entity` with `material` (prism-sjr.24): removes every known
/// `MeshMaterial3d` (the [`SurfaceMaterialRegistry`] types, `StandardMaterial` and
/// [`DynamicMaterial3d`](crate::DynamicMaterial3d)) and inserts the one for `material`'s type.
///
/// Call it **before `PostUpdate`** (see [`RegistryEntry::insert_mesh_material`]); from anywhere
/// else, use [`MaterialSwaps::queue`].
pub fn swap_mesh_material(
    world: &mut World,
    entity: Entity,
    material: UntypedHandle,
) -> Result<(), MatError> {
    let registry = world
        .get_resource::<SurfaceMaterialRegistry>()
        .cloned()
        .unwrap_or_default();
    let ty = material.type_id();
    let typed = registry.by_type(ty).cloned();
    let known = typed.is_some()
        || ty == TypeId::of::<StandardMaterial>()
        || ty == TypeId::of::<crate::DynamicSurfaceMaterial>();
    if !known {
        return Err(MatError::Other(format!(
            "unregistered material type ({material:?}): use add_surface_material_asset"
        )));
    }
    let mut e = world
        .get_entity_mut(entity)
        .map_err(|e| MatError::Other(e.to_string()))?;
    for entry in registry.entries() {
        (entry.remove_mesh_material)(&mut e);
    }
    e.remove::<(MeshMaterial3d<StandardMaterial>, crate::DynamicMaterial3d)>();
    match typed {
        Some(entry) => (entry.insert_mesh_material)(&mut e, material),
        None if ty == TypeId::of::<StandardMaterial>() => {
            e.insert(MeshMaterial3d::<StandardMaterial>(material.typed()));
        }
        None => {
            e.insert(crate::DynamicMaterial3d(material.typed()));
        }
    }
    Ok(())
}

/// A strong handle to the live material asset `id` (the same asset, not a copy): for the
/// [`SurfaceMaterialRegistry`] types, `StandardMaterial` and the dynamic material. `None` if the
/// asset does not exist or its type is not one of those (then
/// [`swap_mesh_material`] would not accept it either).
pub fn strong_handle(world: &mut World, id: UntypedAssetId) -> Option<UntypedHandle> {
    let ty = id.type_id();
    let typed = world
        .get_resource::<SurfaceMaterialRegistry>()
        .and_then(|r| r.by_type(ty).cloned());
    if let Some(entry) = typed {
        return (entry.strong_handle)(world, id);
    }
    if ty == TypeId::of::<StandardMaterial>() {
        return strong_handle_of::<StandardMaterial>(world, id);
    }
    if ty == TypeId::of::<crate::DynamicSurfaceMaterial>() {
        return strong_handle_of::<crate::DynamicSurfaceMaterial>(world, id);
    }
    None
}

/// Queue of material swaps applied on the next `Update` (prism-sjr.24): to swap from any system
/// (including `PostUpdate`) without crashing the app.
#[derive(Resource, Default)]
pub struct MaterialSwaps(Vec<(Entity, UntypedHandle)>);

impl MaterialSwaps {
    /// Requests a material swap for `entity` (applied on the next `Update`).
    pub fn queue(&mut self, entity: Entity, material: impl Into<UntypedHandle>) {
        self.0.push((entity, material.into()));
    }
}

/// `Update`: applies the swaps requested in [`MaterialSwaps`].
pub(crate) fn apply_material_swaps(world: &mut World) {
    let Some(mut swaps) = world.get_resource_mut::<MaterialSwaps>() else {
        return;
    };
    if swaps.0.is_empty() {
        return;
    }
    for (entity, material) in std::mem::take(&mut swaps.0) {
        if let Err(e) = swap_mesh_material(world, entity, material) {
            warn!("prism_asset: material swap for entity {entity}: {e}");
        }
    }
}
