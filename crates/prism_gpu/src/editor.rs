//! What an editor owns (session U8s, prism-az1.100): the markers that keep an editor's own
//! entities and assets out of the inspector's lists.
//!
//! An editor built on Prism (the Studio) draws into the same world as the game: pick proxies with
//! an unlit `StandardMaterial` of their own, a viewport image, a gizmo mesh. The inspector lists
//! every material, image and buffer of the world, so without a rule it would list those too.
//! Mark them:
//!
//! ```
//! use bevy::prelude::*;
//! use prism_gpu::{EditorAssets, EditorOwned};
//!
//! fn spawn_proxy(
//!     mut commands: Commands,
//!     mut editor: ResMut<EditorAssets>,
//!     mut materials: ResMut<Assets<StandardMaterial>>,
//!     mut meshes: ResMut<Assets<Mesh>>,
//! ) {
//!     // The material is marked as it is made: Materials does not list it.
//!     let pick = editor.add(&mut materials, StandardMaterial::default());
//!     // The entity is marked: VFX and Compute skip it if it carries one of theirs.
//!     commands.spawn((EditorOwned, Mesh3d(meshes.add(Cuboid::default())), MeshMaterial3d(pick)));
//! }
//! ```
//!
//! - [`EditorAssets`] holds the ids of the assets the editor owns. The Materials, Textures and
//!   Buffers pages (and the palette's "go to" commands, which read the same model) leave them out.
//! - [`EditorOwned`] on an entity keeps it out of the VFX page (players and emitters) and the
//!   Compute page (jobs).
//!
//! Neither changes anything for the game: the assets and entities work as they did.

use std::collections::HashSet;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;

/// An entity that belongs to the editor, not to the game: the inspector's VFX and Compute pages
/// do not list it.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default, Debug, PartialEq)]
pub struct EditorOwned;

/// The assets the editor owns: the inspector's Materials, Textures and Buffers pages do not list
/// them. Weak ids, so marking an asset does not keep it alive.
#[derive(Resource, Clone, Debug, Default)]
pub struct EditorAssets {
    ids: HashSet<UntypedAssetId>,
}

impl EditorAssets {
    /// Marks the asset a handle points to.
    pub fn mark<A: Asset>(&mut self, handle: &Handle<A>) {
        self.ids.insert(handle.id().untyped());
    }

    /// Marks an asset by id.
    pub fn mark_id(&mut self, id: impl Into<UntypedAssetId>) {
        self.ids.insert(id.into());
    }

    /// Takes the mark off.
    pub fn unmark_id(&mut self, id: impl Into<UntypedAssetId>) {
        self.ids.remove(&id.into());
    }

    /// Adds `value` to `assets` and marks it: the handle of an asset the editor makes.
    pub fn add<A: Asset>(&mut self, assets: &mut Assets<A>, value: A) -> Handle<A> {
        let handle = assets.add(value);
        self.mark(&handle);
        handle
    }

    /// Whether the editor owns the asset.
    pub fn contains(&self, id: impl Into<UntypedAssetId>) -> bool {
        self.ids.contains(&id.into())
    }

    /// How many assets are marked.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether nothing is marked.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Forgets the ids of assets that no longer exist in `assets` (an editor that makes many
    /// short-lived assets calls it now and then).
    pub fn retain_alive<A: Asset>(&mut self, assets: &Assets<A>) {
        self.ids
            .retain(|id| id.try_typed::<A>().map_or(true, |t| assets.contains(t)));
    }
}
