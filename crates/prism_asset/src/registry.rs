//! [`SurfaceMaterialRegistry`] and [`SurfaceMaterialAssetExt::add_surface_material_asset`]
//! (`docs/phase-4-design.md` §2.2): the type-erased interface that the inspector, glTF, save-back
//! and the dynamic material all use alike.

use std::any::{Any, TypeId};

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;
use prism_bevy_compat::material::Material;
use prism_material::{MaterialKind, SurfaceMaterial, SurfaceMaterialAppExt};

use crate::chain::{self, ChainFile};
use crate::error::MatError;
use crate::loader::{MatFile, MatFileLoader, MatLoader};
use crate::value::{Changed, MatFields, MatSchema, MatValue};

/// Values by name, in schema order.
pub type MatSnapshot = Vec<(&'static str, MatValue)>;

/// Monomorphized functions of a registered material type.
#[derive(Clone)]
pub struct RegistryEntry {
    /// Where it draws: `MeshMaterial3d`, `MeshMaterial2d` or `SpriteMaterial`.
    pub kind: MaterialKind,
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
    /// Inserts the type's component (`MeshMaterial3d<M>`, `MeshMaterial2d<M>` or
    /// `SpriteMaterial<M>`, see [`Self::kind`]) on the entity.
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
    /// Removes the type's component from the entity.
    pub remove_mesh_material: fn(&mut EntityWorldMut),
    /// Adds a copy made by `clone_asset` as a new asset.
    pub add_asset: fn(&mut World, Box<dyn Any + Send + Sync>) -> Option<UntypedHandle>,
    /// A strong handle to the live asset `id` (the same asset, not a copy), if it exists.
    pub strong_handle: fn(&mut World, UntypedAssetId) -> Option<UntypedHandle>,
    /// The entities that draw with the asset `id` (the type's component holds its handle).
    pub users: fn(&World, UntypedAssetId) -> Vec<Entity>,
}

/// The entities whose component `C` (a wrapper of a handle to `A`) points at `id`.
fn users_of<C: Component, A: Asset>(
    world: &World,
    id: UntypedAssetId,
    handle: fn(&C) -> &Handle<A>,
) -> Vec<Entity> {
    let Some(mut q) = world.try_query::<(Entity, &C)>() else {
        return Vec::new();
    };
    q.iter(world)
        .filter(|(_, c)| handle(c).id().untyped() == id)
        .map(|(e, _)| e)
        .collect()
}

/// The entities that draw with the material asset `id`: a registered type's component, a
/// `StandardMaterial` or a dynamic material (the Materials page's "Used by").
pub fn material_users(world: &World, id: UntypedAssetId) -> Vec<Entity> {
    let mut out = match world
        .get_resource::<SurfaceMaterialRegistry>()
        .and_then(|r| r.by_id(id))
    {
        Some(entry) => (entry.users)(world, id),
        None => Vec::new(),
    };
    out.extend(users_of::<MeshMaterial3d<StandardMaterial>, StandardMaterial>(world, id, |c| &c.0));
    out.extend(users_of::<
        crate::DynamicMaterial3d,
        crate::DynamicSurfaceMaterial,
    >(world, id, |c| &c.0));
    #[cfg(feature = "2d")]
    out.extend(users_of::<
        crate::DynamicMaterial2d,
        crate::DynamicSurfaceMaterial2d,
    >(world, id, |c| &c.0));
    out.sort();
    out.dedup();
    out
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

    /// The same for a [`SurfaceMaterial2d`](prism_material::material2d::SurfaceMaterial2d)
    /// (feature `2d`): `add_surface_material_2d::<M>()` + the typed loader + the registry entry
    /// (the inspector's save-back and defaults).
    #[cfg(feature = "2d")]
    fn add_surface_material_2d_asset<M>(&mut self) -> &mut Self
    where
        M: prism_material::material2d::SurfaceMaterial2d
            + prism_bevy_compat::material2d::Material2d
            + MatFields
            + Default
            + TypePath,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone;

    /// The same for a [`SpriteSurface`](prism_material::sprite::SpriteSurface) (feature `2d`):
    /// `add_sprite_surface::<M>()` + the typed loader + the registry entry.
    #[cfg(feature = "2d")]
    fn add_sprite_surface_asset<M>(&mut self) -> &mut Self
    where
        M: prism_material::sprite::SpriteSurface
            + prism_bevy_compat::material2d::MaterialExtension2d
            + MatFields
            + Default
            + TypePath,
        M::Data: Clone + std::hash::Hash + Eq + Send + Sync,
        prism_bevy_compat::material2d::SpriteMaterialPlugin<M>: Plugin;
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

fn effective<M: MatFields + Default + TypePath>(
    server: &AssetServer,
    chain: &[ChainFile],
) -> Result<MatSnapshot, MatError> {
    let m: M = crate::loader::build_typed(chain, &mut |p| server.load(p))?;
    Ok(m.mat_read())
}

/// Registers the `.mat.ron` loaders and the registry entry of `M` (any kind). Returns `false`
/// if the type was already registered.
fn register_entry<M>(
    app: &mut App,
    kind: MaterialKind,
    insert: fn(&mut EntityWorldMut, UntypedHandle),
    remove: fn(&mut EntityWorldMut),
    users: fn(&World, UntypedAssetId) -> Vec<Entity>,
) -> bool
where
    M: Asset + Clone + MatFields + Default + TypePath,
{
    if !app.world().contains_resource::<AssetServer>() {
        return false;
    }
    app.init_resource::<SurfaceMaterialRegistry>();
    if app
        .world()
        .resource::<SurfaceMaterialRegistry>()
        .by_type(TypeId::of::<M>())
        .is_some()
    {
        return false;
    }
    if !app.world().contains_resource::<MatFileLoaderInstalled>() {
        app.insert_resource(MatFileLoaderInstalled)
            .init_asset::<MatFile>()
            .register_asset_loader(MatFileLoader);
    }
    let log = app
        .world_mut()
        .get_resource_or_init::<crate::hot::LoadLog>()
        .clone();
    app.register_asset_loader(MatLoader::<M>::with_log(log));
    let schema = M::mat_schema();
    let entry = RegistryEntry {
        kind,
        type_id: TypeId::of::<M>(),
        type_path: M::type_path(),
        name: schema.name,
        schema: M::mat_schema,
        load: |server, path| server.load::<M>(path).untyped(),
        insert_mesh_material: insert,
        snapshot: snapshot::<M>,
        set: set::<M>,
        defaults: || M::default().mat_read(),
        effective: effective::<M>,
        clone_asset: clone_asset::<M>,
        restore_asset: restore_asset::<M>,
        touch_image_users: touch_image_users::<M>,
        remove_mesh_material: remove,
        add_asset: add_asset::<M>,
        strong_handle: strong_handle_of::<M>,
        users,
    };
    app.world_mut()
        .resource_mut::<SurfaceMaterialRegistry>()
        .entries
        .push(entry);
    if !app.world().contains_resource::<MaterialSwaps>() {
        app.init_resource::<MaterialSwaps>()
            .add_systems(Update, apply_material_swaps);
    }
    crate::hot::track_material::<M>(app);
    crate::pipelines_file::track_prewarm::<M>(app);
    true
}

impl SurfaceMaterialAssetExt for App {
    fn add_surface_material_asset<M>(&mut self) -> &mut Self
    where
        M: SurfaceMaterial + Material + MatFields + Default + TypePath,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone,
    {
        // A typed material whose `shader` is a `.pgraph` loads it as a `Shader` right away: the
        // loader has to be there first (prism-c9z.27).
        #[cfg(feature = "graph")]
        if !self.is_plugin_added::<crate::graph::PgraphPlugin>() {
            self.add_plugins(crate::graph::PgraphPlugin::default());
        }
        self.add_surface_material::<M>();
        register_entry::<M>(
            self,
            MaterialKind::Mesh3d,
            |e, h| {
                e.insert(MeshMaterial3d::<M>(h.typed::<M>()));
            },
            |e| {
                e.remove::<MeshMaterial3d<M>>();
            },
            |w, id| users_of::<MeshMaterial3d<M>, M>(w, id, |c| &c.0),
        );
        self
    }

    #[cfg(feature = "2d")]
    fn add_surface_material_2d_asset<M>(&mut self) -> &mut Self
    where
        M: prism_material::material2d::SurfaceMaterial2d
            + prism_bevy_compat::material2d::Material2d
            + MatFields
            + Default
            + TypePath,
        M::Data: PartialEq + Eq + std::hash::Hash + Clone,
    {
        use prism_material::material2d::SurfaceMaterial2dAppExt;
        self.add_surface_material_2d::<M>();
        register_entry::<M>(
            self,
            MaterialKind::Mesh2d,
            |e, h| {
                e.insert(bevy::sprite_render::MeshMaterial2d::<M>(h.typed::<M>()));
            },
            |e| {
                e.remove::<bevy::sprite_render::MeshMaterial2d<M>>();
            },
            |w, id| users_of::<bevy::sprite_render::MeshMaterial2d<M>, M>(w, id, |c| &c.0),
        );
        self
    }

    #[cfg(feature = "2d")]
    fn add_sprite_surface_asset<M>(&mut self) -> &mut Self
    where
        M: prism_material::sprite::SpriteSurface
            + prism_bevy_compat::material2d::MaterialExtension2d
            + MatFields
            + Default
            + TypePath,
        M::Data: Clone + std::hash::Hash + Eq + Send + Sync,
        prism_bevy_compat::material2d::SpriteMaterialPlugin<M>: Plugin,
    {
        use prism_material::sprite::SpriteSurfaceAppExt;
        self.add_sprite_surface::<M>();
        register_entry::<M>(
            self,
            MaterialKind::Sprite,
            |e, h| {
                e.insert(bevy::sprite_render::SpriteMaterial::<M>(h.typed::<M>()));
            },
            |e| {
                e.remove::<bevy::sprite_render::SpriteMaterial<M>>();
            },
            |w, id| users_of::<bevy::sprite_render::SpriteMaterial<M>, M>(w, id, |c| &c.0),
        );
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
    let is_dyn_2d = is_dynamic_2d(ty);
    let known = typed.is_some()
        || ty == TypeId::of::<StandardMaterial>()
        || ty == TypeId::of::<crate::DynamicSurfaceMaterial>()
        || is_dyn_2d;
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
    #[cfg(feature = "2d")]
    e.remove::<crate::DynamicMaterial2d>();
    match typed {
        Some(entry) => (entry.insert_mesh_material)(&mut e, material),
        None if ty == TypeId::of::<StandardMaterial>() => {
            e.insert(MeshMaterial3d::<StandardMaterial>(material.typed()));
        }
        #[cfg(feature = "2d")]
        None if is_dyn_2d => {
            e.insert(crate::DynamicMaterial2d(material.typed()));
        }
        None => {
            e.insert(crate::DynamicMaterial3d(material.typed()));
        }
    }
    Ok(())
}

/// Does the material asset `id` draw in 2D (a registered `SurfaceMaterial2d` or `SpriteSurface`,
/// or the `DynamicSurfaceMaterial2d`)? The 3D preview and `swap_mesh_material` cannot draw it on
/// a `Mesh3d`.
pub fn is_2d_material(world: &World, id: UntypedAssetId) -> bool {
    is_dynamic_2d(id.type_id())
        || world
            .get_resource::<prism_material::SurfaceMaterialTypes>()
            .and_then(|t| t.by_id(id))
            .is_some_and(|t| t.kind.is_2d())
        || world
            .get_resource::<SurfaceMaterialRegistry>()
            .and_then(|r| r.by_id(id))
            .is_some_and(|e| e.kind.is_2d())
}

/// Is `ty` the `DynamicSurfaceMaterial2d` asset (always `false` without the `2d` feature)?
fn is_dynamic_2d(ty: TypeId) -> bool {
    #[cfg(feature = "2d")]
    {
        ty == TypeId::of::<crate::DynamicSurfaceMaterial2d>()
    }
    #[cfg(not(feature = "2d"))]
    {
        let _ = ty;
        false
    }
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
    #[cfg(feature = "2d")]
    if is_dynamic_2d(ty) {
        return strong_handle_of::<crate::DynamicSurfaceMaterial2d>(world, id);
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
