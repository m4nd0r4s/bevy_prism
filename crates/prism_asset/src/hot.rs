//! Hot reload of file materials (`docs/phase-4-design.md` §3.1, prism-sjr.5).
//!
//! Most of hot reload is Bevy's (reloading the `.mat.ron` → `AssetEvent::Modified`, the parent
//! reloads the children, B6) and the shader gate's ([`prism_shader::ShaderGate`], §3.2). This
//! module covers what is missing:
//!
//! - **Image contents** (B10): Bevy 0.20.1 does not rebuild a material's bind group when an
//!   `Image` changes. On an `AssetEvent<Image>::Modified`, [`touch_image_users`] touches
//!   (`AssetMut::into_inner`, B9) every file material (typed from the registry and dynamic) that
//!   uses the image, and Bevy re-prepares the bind group with the new view. Can be turned off via
//!   [`HotReloadSettings::touch_materials_on_image_change`] (the control of the
//!   `hot_texture_content` test).
//! - **Our own save** (§2.5, R9): `save_material` writes the file and, with the watcher enabled,
//!   the file comes back as a reload. The `.mat.ron` loaders record the hash of each text they
//!   load ([`LoadLog`]); a `Modified` whose reload brought back exactly the text Prism saved
//!   ([`SavedHashes`]) is **ignored**: the material goes back to the value it had at the start of
//!   the reload frame (edits made between the save and the reload are not lost). A different text
//!   (another editor changed the file afterwards) is a normal reload. A `Modified` without a
//!   reload (an in-memory `set`) does not count.
//! - **Reloaded from disk** (prism-0cz.28): a `Modified` of a material whose `.mat.ron` was loaded
//!   again (not the first load) becomes the [`MaterialReloaded`] message; the inspector uses it to
//!   clear the "unsaved" mark when the in-memory value matches the file again.

use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;

use crate::dynamic::{DynamicAsset, DynamicSurfaceMaterial};
use crate::registry::SurfaceMaterialRegistry;
use crate::save::{SavedHashes, text_hash};

/// Material hot reload settings.
#[derive(Resource, Clone, Debug)]
pub struct HotReloadSettings {
    /// Touch the materials that use an image when its contents change (B10). Default: `true`.
    pub touch_materials_on_image_change: bool,
    /// Ignore the reload caused by our own save (§2.5). Default: `true`.
    pub ignore_own_saves: bool,
}

impl Default for HotReloadSettings {
    fn default() -> Self {
        Self {
            touch_materials_on_image_change: true,
            ignore_own_saves: true,
        }
    }
}

/// Material hot reload counters (for tests and the inspector).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotReloadStats {
    /// Materials touched by modified images.
    pub touched_by_images: u64,
    /// Reloads ignored because they were our own save.
    pub own_saves_ignored: u64,
    /// Reloads of saved files that came back with a different text (edited externally).
    pub external_after_save: u64,
}

/// Hot reload plugin for file materials. Added by
/// [`add_surface_material_asset`](crate::SurfaceMaterialAssetExt::add_surface_material_asset)
/// and by [`DynamicSurfaceMaterialPlugin`](crate::DynamicSurfaceMaterialPlugin).
pub struct MatHotReloadPlugin;

impl Plugin for MatHotReloadPlugin {
    fn build(&self, app: &mut App) {
        crate::reload::ensure_plugin(app);
        app.init_resource::<HotReloadSettings>()
            .init_resource::<HotReloadStats>()
            .init_resource::<SavedHashes>()
            .init_resource::<PendingSaves>()
            .init_resource::<LoadLog>()
            .init_resource::<RecentLoads>()
            .init_resource::<ModifiedMaterials>()
            .init_resource::<ReloadTracker>()
            .add_message::<MaterialReloaded>()
            .add_systems(First, snapshot_saved_materials)
            .add_systems(
                PostUpdate,
                (touch_on_image_change, ignore_own_saves)
                    .after(bevy::asset::AssetEventSystems)
                    .after(CollectModifiedSystems),
            );
    }
}

/// Registers the `Modified` collection for `A` (one per material type).
pub(crate) fn track_material<A: Asset>(app: &mut App) {
    if !app.is_plugin_added::<MatHotReloadPlugin>() {
        app.add_plugins(MatHotReloadPlugin);
    }
    app.add_systems(
        PostUpdate,
        collect_modified::<A>
            .after(bevy::asset::AssetEventSystems)
            .in_set(CollectModifiedSystems),
    );
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CollectModifiedSystems;

/// Ids of materials with `AssetEvent::Modified` this frame.
#[derive(Resource, Default)]
struct ModifiedMaterials(Vec<UntypedAssetId>);

fn collect_modified<A: Asset>(
    mut events: MessageReader<AssetEvent<A>>,
    mut out: ResMut<ModifiedMaterials>,
) {
    for e in events.read() {
        if let AssetEvent::Modified { id } = e {
            out.0.push(id.untyped());
        }
    }
}

/// Hashes of the `.mat.ron` texts loaded by the loaders (shared with the load tasks).
#[derive(Resource, Clone, Default)]
pub struct LoadLog(Arc<Mutex<Vec<(String, u64)>>>);

impl LoadLog {
    /// Records that `path` was loaded with `text`.
    pub fn push(&self, path: &AssetPath<'_>, text: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((path_key(path), text_hash(text)));
    }

    fn drain(&self) -> Vec<(String, u64)> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn path_key(path: &AssetPath<'_>) -> String {
    path.path().to_string_lossy().replace('\\', "/")
}

/// A file material was reloaded from disk (the `.mat.ron` was read again and the asset replaced;
/// includes the echo of our own save, which [`MatHotReloadPlugin`] undoes). Written in
/// `PostUpdate`.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialReloaded(pub UntypedAssetId);

/// Paths already loaded once, and reloads (second load onwards) waiting for the `Modified`:
/// path → age in frames.
#[derive(Resource, Default)]
struct ReloadTracker {
    seen: HashSet<String>,
    pending: HashMap<String, u32>,
}

/// Recent loads of saved files, waiting for the `Modified` that applies them: path → (hash,
/// age in frames).
#[derive(Resource, Default)]
struct RecentLoads(HashMap<String, (u64, u32)>);

/// Copy of each saved material not yet reloaded, taken at the start of each frame.
#[derive(Resource, Default)]
struct PendingSaves(HashMap<UntypedAssetId, (AssetPath<'static>, Box<dyn Any + Send + Sync>)>);

fn clone_dynamic<A: DynamicAsset>(
    world: &World,
    id: UntypedAssetId,
) -> Option<Box<dyn Any + Send + Sync>> {
    let m = world
        .get_resource::<Assets<A>>()?
        .get(id.try_typed::<A>().ok()?)?;
    Some(Box::new(m.clone()))
}

fn restore_dynamic<A: DynamicAsset>(
    world: &mut World,
    id: UntypedAssetId,
    value: Box<dyn Any + Send + Sync>,
) {
    let (Ok(id), Ok(v)) = (id.try_typed::<A>(), value.downcast::<A>()) else {
        return;
    };
    if let Some(mut m) = world.resource_mut::<Assets<A>>().get_mut(id) {
        *m = *v;
    }
}

fn clone_asset(world: &World, id: UntypedAssetId) -> Option<Box<dyn Any + Send + Sync>> {
    if id.type_id() == TypeId::of::<DynamicSurfaceMaterial>() {
        return clone_dynamic::<DynamicSurfaceMaterial>(world, id);
    }
    #[cfg(feature = "2d")]
    if id.type_id() == TypeId::of::<crate::DynamicSurfaceMaterial2d>() {
        return clone_dynamic::<crate::DynamicSurfaceMaterial2d>(world, id);
    }
    let entry = world.get_resource::<SurfaceMaterialRegistry>()?.by_id(id)?;
    (entry.clone_asset)(world, id)
}

fn restore_asset(world: &mut World, id: UntypedAssetId, value: Box<dyn Any + Send + Sync>) {
    if id.type_id() == TypeId::of::<DynamicSurfaceMaterial>() {
        return restore_dynamic::<DynamicSurfaceMaterial>(world, id, value);
    }
    #[cfg(feature = "2d")]
    if id.type_id() == TypeId::of::<crate::DynamicSurfaceMaterial2d>() {
        return restore_dynamic::<crate::DynamicSurfaceMaterial2d>(world, id, value);
    }
    let restore = world
        .get_resource::<SurfaceMaterialRegistry>()
        .and_then(|r| r.by_id(id))
        .map(|e| e.restore_asset);
    if let Some(f) = restore {
        f(world, id, value);
    }
}

/// `First`: with the watcher enabled and a pending save, copies the current value of the saved
/// materials (the `AssetServer` reload replaces them in `PreUpdate`).
fn snapshot_saved_materials(world: &mut World) {
    let pending_paths: Vec<AssetPath<'static>> = match world.get_resource::<SavedHashes>() {
        Some(h) if !h.0.is_empty() => h.0.keys().cloned().collect(),
        _ => return,
    };
    let Some(server) = world.get_resource::<AssetServer>() else {
        return;
    };
    if !server.watching_for_changes()
        || !world
            .get_resource::<HotReloadSettings>()
            .is_some_and(|s| s.ignore_own_saves)
    {
        return;
    }
    let ids: Vec<(UntypedAssetId, AssetPath<'static>)> = pending_paths
        .iter()
        .flat_map(|p| {
            server
                .get_path_ids(p.clone())
                .into_iter()
                .map(move |id| (id, p.clone()))
        })
        .collect();
    let mut snap = HashMap::new();
    for (id, path) in ids {
        if let Some(v) = clone_asset(world, id) {
            snap.insert(id, (path, v));
        }
    }
    world.resource_mut::<PendingSaves>().0 = snap;
}

/// `PostUpdate`: a `Modified` of a saved material that came from a reload with exactly the saved
/// text is the echo of our own save: the material goes back to its value at the start of the
/// frame.
fn ignore_own_saves(world: &mut World) {
    let modified = std::mem::take(&mut world.resource_mut::<ModifiedMaterials>().0);
    // New loads of saved files (the others don't matter).
    let loads = world.resource::<LoadLog>().drain();
    {
        let mut tracker = world.resource_mut::<ReloadTracker>();
        tracker.pending.retain(|_, age| {
            *age += 1;
            *age < 600
        });
        for (path, _) in &loads {
            if !tracker.seen.insert(path.clone()) {
                tracker.pending.insert(path.clone(), 0);
            }
        }
    }
    if !modified.is_empty() && !world.resource::<ReloadTracker>().pending.is_empty() {
        for id in &modified {
            let Some(key) = world
                .resource::<AssetServer>()
                .get_path(*id)
                .map(|p| path_key(&p))
            else {
                continue;
            };
            if world
                .resource_mut::<ReloadTracker>()
                .pending
                .remove(&key)
                .is_some()
            {
                world.write_message(MaterialReloaded(*id));
                if let Some(kind) = crate::PrismAssetKind::of_path(&key) {
                    world.write_message(crate::PrismAssetReloaded::ok(key, kind));
                }
            }
        }
    }
    {
        let saved: Vec<String> = world
            .resource::<SavedHashes>()
            .0
            .keys()
            .map(|p| path_key(p))
            .collect();
        let mut recent = world.resource_mut::<RecentLoads>();
        recent.0.retain(|_, (_, age)| {
            *age += 1;
            *age < 600
        });
        for (path, hash) in loads {
            if saved.contains(&path) {
                recent.0.insert(path, (hash, 0));
            }
        }
    }
    if modified.is_empty() || world.resource::<RecentLoads>().0.is_empty() {
        return;
    }
    for id in modified {
        let Some(path) = world
            .resource::<AssetServer>()
            .get_path(id)
            .map(|p| p.into_owned())
        else {
            continue;
        };
        let key = path_key(&path);
        let Some((loaded, _)) = world.resource_mut::<RecentLoads>().0.remove(&key) else {
            continue; // `Modified` without a reload (an in-memory `set`).
        };
        let saved = {
            let mut hashes = world.resource_mut::<SavedHashes>();
            let k = hashes.0.keys().find(|p| path_key(p) == key).cloned();
            k.and_then(|k| hashes.0.remove(&k))
        };
        let pending = world.resource_mut::<PendingSaves>().0.remove(&id);
        match (saved, pending) {
            (Some(h), Some((_, value))) if h == loaded => {
                debug!("prism: reload of `{path}` is our own save; ignored");
                restore_asset(world, id, value);
                world.resource_mut::<HotReloadStats>().own_saves_ignored += 1;
            }
            (Some(_), _) => world.resource_mut::<HotReloadStats>().external_after_save += 1,
            _ => {}
        }
    }
}

/// `PostUpdate`: touches the materials that use a modified image (B10).
fn touch_on_image_change(
    world: &mut World,
    mut cursor: Local<bevy::ecs::message::MessageCursor<AssetEvent<Image>>>,
) {
    let images: Vec<AssetId<Image>> = {
        let Some(events) = world.get_resource::<Messages<AssetEvent<Image>>>() else {
            return;
        };
        cursor
            .read(events)
            .filter_map(|e| match e {
                AssetEvent::Modified { id } => Some(*id),
                _ => None,
            })
            .collect()
    };
    if images.is_empty()
        || !world
            .get_resource::<HotReloadSettings>()
            .is_some_and(|s| s.touch_materials_on_image_change)
    {
        return;
    }
    let mut n = 0;
    for image in images {
        n += touch_image_users(world, image);
    }
    world.resource_mut::<HotReloadStats>().touched_by_images += n as u64;
}

fn touch_dynamic_image_users<A: DynamicAsset>(world: &mut World, image: AssetId<Image>) -> usize {
    let Some(mut assets) = world.get_resource_mut::<Assets<A>>() else {
        return 0;
    };
    let ids: Vec<_> = assets
        .iter()
        .filter(|(_, m)| m.material().uses_image(image))
        .map(|(id, _)| id)
        .collect();
    for id in &ids {
        if let Some(m) = assets.get_mut(*id) {
            m.into_inner();
        }
    }
    ids.len()
}

/// Touches (`into_inner`, B9) every file material (registered typed or dynamic) that uses `image`,
/// so Bevy rebuilds the bind group (B10). Returns how many were touched.
pub fn touch_image_users(world: &mut World, image: AssetId<Image>) -> usize {
    let mut n = 0;
    let touchers: Vec<_> = world
        .get_resource::<SurfaceMaterialRegistry>()
        .map(|r| r.entries().iter().map(|e| e.touch_image_users).collect())
        .unwrap_or_default();
    for f in touchers {
        n += f(world, image);
    }
    n += touch_dynamic_image_users::<DynamicSurfaceMaterial>(world, image);
    #[cfg(feature = "2d")]
    {
        n += touch_dynamic_image_users::<crate::DynamicSurfaceMaterial2d>(world, image);
    }
    n
}
