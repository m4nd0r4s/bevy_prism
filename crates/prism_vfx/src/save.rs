//! Save-back of a `Vfx` loaded from a `.vfx.ron`, and "Save as" for a module built in code
//! (`docs/vfx-particles-proposal.md` §3.3, §4.1; the inspector's Particles panel calls these).
//!
//! [`save_vfx`] writes the module values edited in the app (`#[param]` fields, curves and
//! gradients: the Particles panel, or `Assets<M>` from code) back to the file the effect came
//! from, **keeping inheritance and minimal diffs**:
//!
//! - for each emitter's module, each field is compared with what the file chain says (the
//!   `inherits:` chain merged, the way the loader merges it, or the module's `Default` for a field
//!   no file writes);
//! - only a field that differs is written, and only into the **file itself**, never into a
//!   parent: a value the file already has is replaced in place, a missing one is added to the
//!   nearest struct that exists on its path (`emitters`, `"name"`, `module`, `params`), in the
//!   style of its neighbours;
//! - comments, order and every other byte stay, and a save with nothing to write does not touch
//!   the file.
//!
//! It also writes the effect's **spawners** (an emitter's whole `spawn: [..]` list, when it differs
//! from what the chain says) and its **parameter defaults** (`params: { "name": Float(..) }`), the
//! other things the VFX panel edits live (`Vfx::set_spawners`, `Vfx::set_param_default`). Not
//! written: renderer settings and tracks.
//!
//! [`unsaved_modules`] is the same comparison without writing: the inspector's "unsaved" marker.
//! [`save_module_as`] writes a module that was built in code to a new `.vfx.ron` (a one-emitter
//! file with every field, to `inherits:` from another file).
//!
//! # Hot reload does not fight the save
//!
//! Writing the file makes the asset server reload the `Vfx` (with the file watcher on). The save
//! records the hash of what it wrote ([`VfxSaves`]); a reload that brings back exactly that text is
//! recognized as **our own**, and the module values that were edited while the reload was on its
//! way are put back, so a drag in progress is not undone by the echo of the previous save. A reload
//! with any other text is an external edit and wins, as it always did.
//!
//! The files are read and written through [`MatSaveStore`], the
//! same store as the materials' save-back (a test or an editor integration points it elsewhere).

use std::collections::HashMap;
use std::sync::Arc;

use crate::params::ParamValue;
use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::ecs::message::MessageCursor;
use bevy::prelude::*;
use prism_asset::chain::resolve_path;
use prism_asset::save::{FileStore, MatSaveStore, MatStore, text_hash};
use prism_particles::fields::{FieldInfo, FieldValue, ParticleModuleRegistry};
use prism_particles::{ModuleEntry, Spawn};

use crate::ron::build::{
    MAX_INHERIT_DEPTH, ParentRead, Tree, VfxError, merge_module_parents, read_field_value,
    read_param_value, read_spawns, with_message,
};
use crate::ron::doc::{self, Kind, Node, Source};
use crate::ron::edit::{self, Edit, EditError, Seg};
use crate::vfx::Vfx;

/// Why a save failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VfxSaveError {
    /// The `Vfx` was built in code: it has no file (use [`save_module_as`] for its modules).
    NoFile,
    /// The asset does not exist (any more).
    NoAsset,
    /// The file, or one it inherits, could not be read or understood.
    File(VfxError),
    /// The edit could not be made (the file's structure is not what a `.vfx.ron` has there).
    Edit(EditError),
    /// The module's type is not registered, or cannot be written (the reason).
    Module(String),
    /// Writing failed.
    Write {
        /// The file.
        file: String,
        /// Why.
        message: String,
    },
}

impl std::fmt::Display for VfxSaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoFile => f.write_str(
                "this Vfx was built in code (no file): use \"Save as\" on its module instead",
            ),
            Self::NoAsset => f.write_str("the asset does not exist"),
            Self::File(e) => e.fmt(f),
            Self::Edit(e) => e.fmt(f),
            Self::Module(m) => f.write_str(m),
            Self::Write { file, message } => write!(f, "{file}: {message}"),
        }
    }
}

impl std::error::Error for VfxSaveError {}

impl From<VfxError> for VfxSaveError {
    fn from(e: VfxError) -> Self {
        Self::File(e)
    }
}

impl From<EditError> for VfxSaveError {
    fn from(e: EditError) -> Self {
        Self::Edit(e)
    }
}

/// What a save did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VfxSaveReport {
    /// The file.
    pub path: AssetPath<'static>,
    /// The fields written, as `emitter.field` (empty: nothing differed and the file was not
    /// touched).
    pub written: Vec<String>,
    /// The file's text after the save.
    pub text: String,
}

/// A save whose echo (the reload it causes) has not been seen yet.
#[derive(Debug)]
struct Pending {
    hash: u64,
    vfx: AssetId<Vfx>,
    frames: u32,
    /// The values of every module field as the save wrote them: what a reload brings back.
    saved: Vec<(UntypedAssetId, &'static str, &'static str, FieldValue)>,
    /// The live values of every module field in each of the last frames (the newest last). A
    /// reload replaces the modules' values a frame or two before the asset event that tells us it
    /// was our echo arrives, so the value to put back is the newest one that is not what the
    /// save wrote.
    history:
        std::collections::VecDeque<Vec<(UntypedAssetId, &'static str, &'static str, FieldValue)>>,
}

/// The saves in flight, and what the guard against self-triggered reloads did.
#[derive(Resource, Default, Debug)]
pub struct VfxSaves {
    pending: HashMap<AssetPath<'static>, Pending>,
    /// Reloads that were the echo of our own save.
    pub self_reloads: u32,
    /// Module fields put back after such a reload because they were edited in the meantime.
    pub restored_fields: u32,
    /// Saves made.
    pub saves: u32,
}

/// Frames a save waits for its echo (the app may not watch files at all).
const ECHO_FRAMES: u32 = 600;
/// Frames of live values kept while a save's echo is on the way.
const HISTORY_FRAMES: usize = 4;

fn store(world: &mut World) -> Arc<dyn MatStore> {
    if let Some(s) = world.get_resource::<MatSaveStore>() {
        return s.0.clone();
    }
    let s: Arc<dyn MatStore> = Arc::new(FileStore::default_assets());
    world.insert_resource(MatSaveStore(s.clone()));
    s
}

/// Reads the file and its `inherits:` chain and merges them (the oldest ancestor first), the way
/// the loader does, from the store.
fn read_tree(
    store: &dyn MatStore,
    path: &AssetPath<'static>,
    text: String,
) -> Result<Tree, VfxError> {
    let at = |sources: &[Source], file: usize, offset: usize, field: &str, message: String| {
        let (line, col) = doc::line_col(&sources[file].text, offset);
        VfxError::At {
            file: sources[file].path.clone(),
            line,
            col,
            field: field.to_string(),
            message,
        }
    };
    let mut sources = vec![Source {
        path: path.to_string(),
        text,
    }];
    let mut paths = vec![path.clone()];
    let mut roots: Vec<Node> = Vec::new();
    let mut i = 0;
    loop {
        let root = doc::parse(&sources[i].text, i)
            .map_err(|e| at(&sources, e.file, e.offset, "", e.message))?;
        let parent = match root.field("inherits") {
            None => None,
            Some(n) => match &n.kind {
                Kind::Str(p) => Some((resolve_path(&paths[i], p), n.span.start)),
                _ => {
                    return Err(at(
                        &sources,
                        i,
                        n.span.start,
                        "inherits",
                        "`inherits` must be a path in quotes".into(),
                    ));
                }
            },
        };
        roots.push(root);
        let Some((next, offset)) = parent else { break };
        let chain = || {
            let mut c: Vec<String> = paths.iter().map(ToString::to_string).collect();
            c.push(next.to_string());
            c.join(" -> ")
        };
        if paths.iter().any(|p| p.path() == next.path()) {
            return Err(VfxError::Cycle { chain: chain() });
        }
        if paths.len() >= MAX_INHERIT_DEPTH {
            return Err(VfxError::TooDeep { chain: chain() });
        }
        let text = store.read(&next).map_err(|e| {
            at(
                &sources,
                i,
                offset,
                "inherits",
                format!("cannot read `{next}`: {e}"),
            )
        })?;
        sources.push(Source {
            path: next.to_string(),
            text,
        });
        paths.push(next);
        i += 1;
    }
    let mut it = roots.into_iter().rev();
    let mut merged = it.next().expect("at least the file");
    for over in it {
        merged = doc::merge(merged, over);
    }
    // The module `parent:` files, read from the same store.
    match merge_module_parents(&mut merged, &mut sources, &|p| store.read(p).ok()) {
        Ok(()) => {}
        Err(ParentRead::Err(e)) => return Err(*e),
        Err(ParentRead::Need(need)) => {
            let (p, why) = *need;
            return Err(with_message(why, format!("cannot read `{p}`")));
        }
    }
    Ok(Tree {
        sources,
        root: merged,
    })
}

/// The merged tree's node for `emitters."name".module.params.field`.
fn field_node<'a>(root: &'a Node, emitter: &str, field: &str) -> Option<&'a Node> {
    let Kind::Map(entries) = &root.field("emitters")?.kind else {
        return None;
    };
    let e = entries
        .iter()
        .find(|(k, _)| matches!(&k.kind, Kind::Str(s) if s == emitter))?;
    e.1.field("module")?.field("params")?.field(field)
}

/// The merged tree's node for the emitter `name`.
fn emitter_node<'a>(root: &'a Node, name: &str) -> Option<&'a Node> {
    let Kind::Map(entries) = &root.field("emitters")?.kind else {
        return None;
    };
    entries
        .iter()
        .find(|(k, _)| matches!(&k.kind, Kind::Str(s) if s == name))
        .map(|(_, v)| v)
}

/// Everything a save works out before it writes.
struct Plan {
    store: Arc<dyn MatStore>,
    path: AssetPath<'static>,
    old: String,
    new: String,
    written: Vec<String>,
}

fn plan(world: &mut World, id: AssetId<Vfx>) -> Result<Plan, VfxSaveError> {
    let store = store(world);
    let server = world.resource::<AssetServer>().clone();
    let path = server
        .get_path(id)
        .map(|p| p.without_label().into_owned())
        .ok_or(VfxSaveError::NoFile)?;
    let old = store.read(&path).map_err(|message| VfxError::Io {
        file: path.to_string(),
        message,
    })?;
    let tree = read_tree(store.as_ref(), &path, old.clone())?;
    let registry = world
        .get_resource::<ParticleModuleRegistry>()
        .ok_or_else(|| VfxSaveError::Module("no particle module is registered".into()))?
        .clone();
    let vfx = world
        .resource::<Assets<Vfx>>()
        .get(id)
        .ok_or(VfxSaveError::NoAsset)?;
    // (emitter name, module name, module asset, spawners)
    let modules: Vec<(String, &'static str, UntypedAssetId, Vec<Spawn>)> = vfx
        .emitters()
        .map(|(n, e)| {
            (
                n.to_string(),
                e.emitter().module_name(),
                e.emitter().module().id(),
                e.emitter().spawners().to_vec(),
            )
        })
        .collect();
    let param_defaults: Vec<(String, ParamValue)> = vfx
        .params()
        .iter()
        .map(|d| (d.name.clone(), d.default))
        .collect();
    let mut edits: Vec<Edit> = Vec::new();
    let mut written = Vec::new();
    // The parameter defaults: `params: { "name": Float(..) }`.
    for (name, live) in param_defaults {
        let node = tree.root.field("params").and_then(|p| match &p.kind {
            Kind::Map(entries) => entries
                .iter()
                .find(|(k, _)| matches!(&k.kind, Kind::Str(s) if *s == name))
                .map(|(_, v)| v),
            _ => None,
        });
        let in_file =
            node.and_then(|n| read_param_value(&tree.sources, n, &format!("params.{name}")).ok());
        if in_file == Some(live) {
            continue;
        }
        edits.push(Edit {
            path: vec![Seg::field("params"), Seg::key(name.clone())],
            value: edit::write_param(&live),
        });
        written.push(format!("params.{name}"));
    }
    for (emitter, module, asset, spawns) in modules {
        // The spawners: the whole `spawn: [..]` list, when it differs from what the chain says.
        let in_file: Vec<Spawn> = emitter_node(&tree.root, &emitter)
            .and_then(|e| e.field("spawn"))
            .and_then(|n| read_spawns(&tree.sources, n, &format!("emitters.{emitter}.spawn")).ok())
            .unwrap_or_default();
        if in_file != spawns {
            let at = vec![
                Seg::field("emitters"),
                Seg::key(emitter.clone()),
                Seg::field("spawn"),
            ];
            let indent = edit::indent_at(&old, &at);
            edits.push(Edit {
                value: edit::write_spawns(&spawns, &indent),
                path: at,
            });
            written.push(format!("{emitter}.spawn"));
        }
        let Some(entry) = registry.find(module) else {
            return Err(VfxSaveError::Module(format!(
                "the module `{module}` of the emitter `{emitter}` is not registered"
            )));
        };
        for info in &entry.fields {
            let Some(live) = entry.get(world, asset, info.name) else {
                continue;
            };
            let in_file = match field_node(&tree.root, &emitter, info.name) {
                Some(n) => read_field_value(
                    &tree.sources,
                    info,
                    n,
                    &format!("emitters.{emitter}.module.params.{}", info.name),
                )
                .ok(),
                None => entry.default_field(info.name),
            };
            if in_file.as_ref() == Some(&live) {
                continue;
            }
            let at = vec![
                Seg::field("emitters"),
                Seg::key(emitter.clone()),
                Seg::field("module"),
                Seg::field("params"),
                Seg::field(info.name),
            ];
            let indent = edit::indent_at(&old, &at);
            let Some(value) = edit::write_value(&live, &indent) else {
                return Err(VfxSaveError::Module(format!(
                    "`{emitter}.{}` ({}) cannot be written to a .vfx.ron yet",
                    info.name,
                    info.ty.describe()
                )));
            };
            edits.push(Edit { path: at, value });
            written.push(format!("{emitter}.{}", info.name));
        }
    }
    let new = edit::apply(&old, &edits)?;
    Ok(Plan {
        store,
        path,
        old,
        new,
        written,
    })
}

/// The module fields of `id` that differ from what its file chain says, as `emitter.field`
/// (empty: the live values are the file's). Reads the files; writes nothing. This is the
/// comparison [`save_vfx`] makes: the inspector's "unsaved" marker.
pub fn unsaved_modules(world: &mut World, id: AssetId<Vfx>) -> Result<Vec<String>, VfxSaveError> {
    plan(world, id).map(|p| p.written)
}

/// Writes the module values of `id` back to the `.vfx.ron` it was loaded from (see the
/// [module](self)). The file is only written if it changes.
pub fn save_vfx(world: &mut World, id: AssetId<Vfx>) -> Result<VfxSaveReport, VfxSaveError> {
    let Plan {
        store,
        path,
        old,
        new,
        written,
    } = plan(world, id)?;
    if new != old {
        store
            .write(&path, &new)
            .map_err(|message| VfxSaveError::Write {
                file: path.to_string(),
                message,
            })?;
        let values = snapshot(world, id);
        let mut saves = world.get_resource_or_init::<VfxSaves>();
        saves.saves += 1;
        saves.pending.insert(
            path.clone(),
            Pending {
                hash: text_hash(&new),
                vfx: id,
                frames: 0,
                saved: values,
                history: Default::default(),
            },
        );
    }
    Ok(VfxSaveReport {
        path,
        written,
        text: new,
    })
}

/// The live value of every module field of `id`.
fn snapshot(
    world: &World,
    id: AssetId<Vfx>,
) -> Vec<(UntypedAssetId, &'static str, &'static str, FieldValue)> {
    let (Some(registry), Some(vfx)) = (
        world.get_resource::<ParticleModuleRegistry>(),
        world.resource::<Assets<Vfx>>().get(id),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (_, e) in vfx.emitters() {
        let Some(entry) = registry.find(e.emitter().module_name()) else {
            continue;
        };
        let asset = e.emitter().module().id();
        for info in &entry.fields {
            if let Some(v) = entry.get(world, asset, info.name) {
                out.push((asset, entry.name, info.name, v));
            }
        }
    }
    out
}

/// The `Vfx` (loaded from a file) and the emitter that a module asset belongs to, if it is one
/// of a `Vfx`'s: the module of a `.vfx.ron` emitter is saved with its effect.
pub fn vfx_of_module(world: &World, module: UntypedAssetId) -> Option<(AssetId<Vfx>, String)> {
    let server = world.get_resource::<AssetServer>()?;
    let vfxs = world.get_resource::<Assets<Vfx>>()?;
    vfxs.iter().find_map(|(id, v)| {
        server.get_path(id)?;
        v.emitters()
            .find(|(_, e)| e.emitter().module().id() == module)
            .map(|(n, _)| (id, n.to_string()))
    })
}

/// The fields of the module asset `module` that are not what its file says (a module of a
/// `.vfx.ron`), as field names. `None` for a module that is not from a file.
pub fn unsaved_fields_of(world: &mut World, module: UntypedAssetId) -> Option<Vec<String>> {
    let (vfx, emitter) = vfx_of_module(world, module)?;
    let prefix = format!("{emitter}.");
    let all = unsaved_modules(world, vfx).ok()?;
    Some(
        all.into_iter()
            .filter_map(|w| w.strip_prefix(&prefix).map(str::to_string))
            .collect(),
    )
}

/// Writes the module asset `module` to a **new** `.vfx.ron` at `path`: one emitter, named like the
/// module, with every field (`inherits:` it from another effect to reuse the values, or add a
/// spawner and play it). For a module built in code, which has no file. The module's type must
/// have been registered with `add_vfx_module_data` (a `type:` in a file names it).
pub fn save_module_as<'a>(
    world: &mut World,
    module: UntypedAssetId,
    path: impl Into<AssetPath<'a>>,
) -> Result<VfxSaveReport, VfxSaveError> {
    let path = path.into().into_owned();
    let store = store(world);
    let registry = world
        .get_resource::<ParticleModuleRegistry>()
        .ok_or_else(|| VfxSaveError::Module("no particle module is registered".into()))?
        .clone();
    let entry: &ModuleEntry = registry
        .entries()
        .iter()
        .find(|e| e.assets(world).contains(&module))
        .ok_or(VfxSaveError::NoAsset)?;
    if !entry.can_construct() {
        return Err(VfxSaveError::Module(format!(
            "the module `{}` was registered without a `Default`: register it with \
             `add_vfx_module_data::<M>()` so a `.vfx.ron` can name it",
            entry.name
        )));
    }
    let indent = " ".repeat(20);
    let mut fields = String::new();
    for info in &entry.fields {
        let Some(v) = entry.get(world, module, info.name) else {
            continue;
        };
        match edit::write_value(&v, &indent) {
            Some(t) => fields.push_str(&format!("{indent}{}: {t},\n", info.name)),
            None => warn!(
                "Save as: `{}.{}` ({}) cannot be written to a .vfx.ron yet; it is left out",
                entry.name,
                info.name,
                info.ty.describe()
            ),
        }
    }
    let name = entry.name;
    let text = format!(
        "// The module `{name}`, saved from the Particles panel. Play it by adding a spawner to its\n\
         // emitter, or `inherits:` this file from another effect to reuse its values.\n\
         (\n    emitters: {{\n        {name:?}: (\n            module: (\n                \
         type: {name:?},\n                params: (\n{fields}                ),\n            \
         ),\n        ),\n    }},\n)\n"
    );
    doc::parse(&text, 0).map_err(|e| VfxSaveError::Edit(EditError::Parse(e.message)))?;
    store
        .write(&path, &text)
        .map_err(|message| VfxSaveError::Write {
            file: path.to_string(),
            message,
        })?;
    world.get_resource_or_init::<VfxSaves>().saves += 1;
    Ok(VfxSaveReport {
        path,
        written: entry.fields.iter().map(|f| f.name.to_string()).collect(),
        text,
    })
}

// ------------------------------------------------------------------------------------------------
// The guard against our own reloads
// ------------------------------------------------------------------------------------------------

/// `First`: keeps the live values of the saved effects while their echo is on the way.
fn track_pending(world: &mut World) {
    let Some(saves) = world.get_resource::<VfxSaves>() else {
        return;
    };
    if saves.pending.is_empty() {
        return;
    }
    let ids: Vec<(AssetPath<'static>, AssetId<Vfx>)> = saves
        .pending
        .iter()
        .map(|(p, s)| (p.clone(), s.vfx))
        .collect();
    let mut fresh = Vec::new();
    for (path, id) in ids {
        fresh.push((path, snapshot(world, id)));
    }
    let mut saves = world.resource_mut::<VfxSaves>();
    for (path, values) in fresh {
        if let Some(p) = saves.pending.get_mut(&path) {
            p.frames += 1;
            if !values.is_empty() {
                p.history.push_back(values);
                while p.history.len() > HISTORY_FRAMES {
                    p.history.pop_front();
                }
            }
        }
    }
    saves.pending.retain(|_, p| p.frames <= ECHO_FRAMES);
}

/// `PreUpdate`, before the players handle a reload: a `Modified` of a saved effect whose file is
/// exactly what we wrote is our echo. Puts back what was edited after the save.
fn guard_self_reloads(world: &mut World, mut cursor: Local<MessageCursor<AssetEvent<Vfx>>>) {
    let events: Vec<AssetId<Vfx>> = cursor
        .read(world.resource::<Messages<AssetEvent<Vfx>>>())
        .filter_map(|e| match e {
            AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    if world.resource::<VfxSaves>().pending.is_empty() {
        return;
    }
    for id in events {
        let Some(path) = world
            .resource::<AssetServer>()
            .get_path(id)
            .map(|p| p.without_label().into_owned())
        else {
            continue;
        };
        let Some(pending) = world.resource::<VfxSaves>().pending.get(&path) else {
            continue;
        };
        let (hash, saved, history) = (pending.hash, pending.saved.clone(), pending.history.clone());
        let store = store(world);
        let ours = store.read(&path).is_ok_and(|text| text_hash(&text) == hash);
        if !ours {
            world.resource_mut::<VfxSaves>().pending.remove(&path);
            continue;
        }
        let registry = world.resource::<ParticleModuleRegistry>().clone();
        let mut restored = 0;
        // A field that is back to what the save wrote was replaced by the reload; if it was edited
        // since, the newest value from before that is the one to put back.
        for (asset, module, field, written) in saved {
            let Some(entry) = registry.find(module) else {
                continue;
            };
            if entry.get(world, asset, field).as_ref() != Some(&written) {
                continue;
            }
            let pick = history
                .iter()
                .rev()
                .filter_map(|snap| {
                    snap.iter()
                        .find(|(a, m, f, _)| *a == asset && *m == module && *f == field)
                })
                .map(|e| e.3.clone())
                .find(|v| *v != written);
            if let Some(v) = pick
                && entry.set(world, asset, field, &v).is_ok()
            {
                restored += 1;
            }
        }
        let mut saves = world.resource_mut::<VfxSaves>();
        saves.pending.remove(&path);
        saves.self_reloads += 1;
        saves.restored_fields += restored;
        debug!("{path}: the reload is the echo of our own save ({restored} fields put back)");
    }
}

pub(crate) fn build(app: &mut App) {
    use bevy::app::{First, PreUpdate};
    app.init_resource::<VfxSaves>()
        .add_systems(First, track_pending)
        .add_systems(
            PreUpdate,
            guard_self_reloads.before(crate::player::VfxPlayerSystems::Players),
        );
}

/// `FieldInfo` helper for the panel: is the field written to a `.vfx.ron` by [`save_vfx`]?
pub fn is_saveable(info: &FieldInfo) -> bool {
    use prism_material::fields::MatType;
    use prism_particles::fields::FieldType;
    match &info.ty {
        FieldType::Curve
        | FieldType::CurveVec2
        | FieldType::CurveVec3
        | FieldType::Gradient
        | FieldType::Struct { .. } => true,
        FieldType::Param(t) => matches!(
            t,
            MatType::F32
                | MatType::U32
                | MatType::I32
                | MatType::Bool
                | MatType::Vec2
                | MatType::Vec3
                | MatType::Vec4
                | MatType::Mat4
                | MatType::Color
        ),
    }
}
