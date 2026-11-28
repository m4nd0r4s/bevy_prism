//! Pipeline pre-warm and `prism_pipelines.ron` (`docs/phase-4-design.md` §3.4, prism-sjr.8).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_asset::pipelines_file::{PipelineRecord, PrewarmCommandsExt};
//!
//! fn setup(mut commands: Commands, server: Res<AssetServer>) {
//!     let rock: Handle<StandardMaterial> = server.load("x");
//!     // On demand (loading screen): every known specialization of the type.
//!     commands.prewarm(&[rock.untyped()]);
//! }
//!
//! fn main() {
//!     App::new()
//!         // Records the specializations and, if the file exists, replays its own.
//!         .insert_resource(PipelineRecord::file("prism_pipelines.ron"))
//!         .add_systems(Startup, setup)
//!         .run();
//! }
//! ```
//!
//! - **Recording:** with a [`PipelineRecord`] in the world, the generated `specialize` records
//!   each specialization (`prism_material::record`); [`save_pipeline_record`] (or `AppExit`)
//!   writes the file with the file's entries + the new ones.
//! - **Automatic replay:** when a file material or one created in code appears
//!   (`AssetEvent::Added` of a registered type or of the dynamic one), the file's entries with the
//!   **same key** are replayed in the render world (`prism_bevy_compat::prewarm`), through Bevy's
//!   own `SpecializedMeshPipelines`: the first real appearance finds the pipeline ready.
//! - **On demand:** [`PrewarmCommandsExt::prewarm`] replays, for each handle, the entries with its
//!   key or, if there are none, all of the type's (mesh keys and layouts already seen) with its
//!   key.
//! - **Stamp:** Bevy and Prism versions and the adapter; a file from another combination is
//!   discarded (with a warning), never an error (R8).

use std::path::{Path, PathBuf};

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use prism_bevy_compat::error::RenderAdapterInfo;
use prism_bevy_compat::prewarm::{
    AttributeSpec, LayoutSpec, PrewarmEntry, PrewarmPass, PrewarmQueue, install_prewarm,
};
use prism_material::record::{self, RecordedPipeline};
use serde::{Deserialize, Serialize};

use crate::dynamic::DynamicSurfaceMaterial;
use crate::registry::SurfaceMaterialRegistry;

/// Bevy version in the stamp.
pub const BEVY_VERSION: &str = "0.20.1";
/// Prism version in the stamp.
pub const PRISM_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct FileAttr {
    name: String,
    id: u64,
    format: String,
    offset: u64,
    location: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct FileLayout {
    stride: u64,
    #[serde(default)]
    per_instance: bool,
    attributes: Vec<FileAttr>,
    #[serde(default)]
    compression: u8,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
enum FilePass {
    Main,
    Prepass,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct FileEntry {
    material: String,
    name: String,
    key: u64,
    mesh_key: u64,
    pass: FilePass,
    layout: FileLayout,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
struct PipelinesFile {
    bevy: String,
    prism: String,
    adapter: String,
    entries: Vec<FileEntry>,
}

fn to_file(r: &RecordedPipeline) -> FileEntry {
    let e = &r.entry;
    FileEntry {
        material: r.material.clone(),
        name: r.name.clone(),
        key: e.key_hash,
        mesh_key: e.mesh_key,
        pass: match e.pass {
            PrewarmPass::Main => FilePass::Main,
            PrewarmPass::Prepass => FilePass::Prepass,
        },
        layout: FileLayout {
            stride: e.layout.stride,
            per_instance: e.layout.per_instance,
            attributes: e
                .layout
                .attributes
                .iter()
                .map(|a| FileAttr {
                    name: a.name.clone(),
                    id: a.id,
                    format: a.format.clone(),
                    offset: a.offset,
                    location: a.location,
                })
                .collect(),
            compression: e.layout.compression,
        },
    }
}

fn from_file(f: &FileEntry) -> RecordedPipeline {
    RecordedPipeline {
        material: f.material.clone(),
        name: f.name.clone(),
        entry: PrewarmEntry {
            key_hash: f.key,
            mesh_key: f.mesh_key,
            pass: match f.pass {
                FilePass::Main => PrewarmPass::Main,
                FilePass::Prepass => PrewarmPass::Prepass,
            },
            layout: LayoutSpec {
                stride: f.layout.stride,
                per_instance: f.layout.per_instance,
                attributes: f
                    .layout
                    .attributes
                    .iter()
                    .map(|a| AttributeSpec {
                        id: a.id,
                        name: a.name.clone(),
                        format: a.format.clone(),
                        offset: a.offset,
                        location: a.location,
                    })
                    .collect(),
                compression: f.layout.compression,
            },
        },
    }
}

/// Adapter name in the stamp (`apple-m4-pro-metal`).
pub fn adapter_stamp(info: &RenderAdapterInfo) -> String {
    let raw = format!("{} {:?}", info.name, info.backend).to_lowercase();
    let mut out = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The pipeline record (`prism_pipelines.ron`): when present, records the specializations; the
/// file, if it exists and has the right stamp, is replayed (pre-warm).
#[derive(Resource, Clone, Debug)]
pub struct PipelineRecord {
    path: PathBuf,
    entries: Vec<RecordedPipeline>,
    loaded: bool,
    discarded: Option<String>,
}

impl PipelineRecord {
    /// Record in the file `path` (a filesystem path, relative to the working directory; not an
    /// asset).
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            entries: Vec::new(),
            loaded: false,
            discarded: None,
        }
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The entries read from the file (empty without a file or with a different stamp).
    pub fn entries(&self) -> &[RecordedPipeline] {
        &self.entries
    }

    /// `true` after the file has been read (or found not to exist).
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Why the file was discarded (different stamp, parse error), if it was.
    pub fn discarded(&self) -> Option<&str> {
        self.discarded.as_deref()
    }

    fn load(&mut self, adapter: &str) {
        self.loaded = true;
        let Ok(text) = std::fs::read_to_string(&self.path) else {
            return;
        };
        let file: PipelinesFile = match ron::from_str(&text) {
            Ok(f) => f,
            Err(e) => {
                let msg = format!("{}: {e}", self.path.display());
                warn!("prism: prism_pipelines.ron discarded: {msg}");
                self.discarded = Some(msg);
                return;
            }
        };
        if file.bevy != BEVY_VERSION || file.prism != PRISM_VERSION || file.adapter != adapter {
            let msg = format!(
                "stamp ({}, {}, {}) differs from ({BEVY_VERSION}, {PRISM_VERSION}, {adapter})",
                file.bevy, file.prism, file.adapter
            );
            warn!("prism: {}: discarded: {msg}", self.path.display());
            self.discarded = Some(msg);
            return;
        }
        self.entries = file.entries.iter().map(from_file).collect();
        info!(
            "prism: {} pipeline specializations in {}",
            self.entries.len(),
            self.path.display()
        );
    }

    fn of_type(&self, type_path: &str) -> Vec<PrewarmEntry> {
        self.entries
            .iter()
            .filter(|r| r.material == type_path)
            .map(|r| r.entry.clone())
            .collect()
    }
}

/// Writes the [`PipelineRecord`] file: the entries read from it + the ones recorded in this run,
/// without duplicates. Returns how many entries were written.
pub fn save_pipeline_record(world: &World) -> Result<usize, String> {
    let rec = world
        .get_resource::<PipelineRecord>()
        .ok_or("no PipelineRecord")?;
    let adapter = world
        .get_resource::<RenderAdapterInfo>()
        .map(adapter_stamp)
        .unwrap_or_default();
    let mut all = rec.entries.clone();
    for r in record::recorded() {
        if !all.contains(&r) {
            all.push(r);
        }
    }
    let file = PipelinesFile {
        bevy: BEVY_VERSION.into(),
        prism: PRISM_VERSION.into(),
        adapter,
        entries: all.iter().map(to_file).collect(),
    };
    let text = ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default())
        .map_err(|e| e.to_string())?;
    let text = format!(
        "// Generated by Prism (prism_asset::pipelines_file): pipeline specializations for \
         pre-warm.\n{text}\n"
    );
    if let Some(dir) = rec.path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = rec.path.with_extension("ron.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &rec.path).map_err(|e| e.to_string())?;
    Ok(all.len())
}

/// On-demand pre-warm.
pub trait PrewarmCommandsExt {
    /// Replays, for each material, the known specializations (from the file and from this run)
    /// with its key; if none has its key, all of the type's (mesh keys and layouts already seen)
    /// with its key.
    fn prewarm(&mut self, materials: &[UntypedHandle]);
}

impl PrewarmCommandsExt for Commands<'_, '_> {
    fn prewarm(&mut self, materials: &[UntypedHandle]) {
        let ids: Vec<UntypedAssetId> = materials.iter().map(UntypedHandle::id).collect();
        self.queue(move |world: &mut World| {
            prewarm_now(world, &ids);
        });
    }
}

fn type_path_of(world: &World, id: UntypedAssetId) -> Option<&'static str> {
    if id.type_id() == std::any::TypeId::of::<DynamicSurfaceMaterial>() {
        return Some(<DynamicSurfaceMaterial as TypePath>::type_path());
    }
    world
        .get_resource::<SurfaceMaterialRegistry>()?
        .by_id(id)
        .map(|e| e.type_path)
}

/// What [`PrewarmCommandsExt::prewarm`] does, directly on the `World`. Returns how many requests
/// were queued.
pub fn prewarm_now(world: &mut World, materials: &[UntypedAssetId]) -> usize {
    let queue = world
        .get_resource::<PrewarmQueue>()
        .cloned()
        .unwrap_or_default();
    let recorded = record::recorded();
    let mut n = 0;
    for id in materials {
        let Some(tp) = type_path_of(world, *id) else {
            continue;
        };
        let mut entries = world
            .get_resource::<PipelineRecord>()
            .map(|r| r.of_type(tp))
            .unwrap_or_default();
        for r in recorded.iter().filter(|r| r.material == tp) {
            if !entries.contains(&r.entry) {
                entries.push(r.entry.clone());
            }
        }
        if !entries.is_empty() {
            queue.request(*id, entries, true);
            n += 1;
        }
    }
    n
}

/// Pre-warm plugin (added by file material registration and by the dynamic material). Without a
/// [`PipelineRecord`] in the world, it does nothing.
pub struct PipelinePrewarmPlugin;

impl Plugin for PipelinePrewarmPlugin {
    fn build(&self, app: &mut App) {
        install_prewarm(app);
        app.init_resource::<AddedMaterials>()
            .add_systems(PreUpdate, load_pipeline_record)
            .add_systems(
                PostUpdate,
                request_for_added
                    .after(bevy::asset::AssetEventSystems)
                    .after(CollectAddedSystems),
            )
            .add_systems(Last, save_on_exit);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CollectAddedSystems;

#[derive(Resource, Default)]
struct AddedMaterials(Vec<UntypedAssetId>);

/// Registers automatic pre-warm for assets `A` (one per material type).
pub(crate) fn track_prewarm<A: Asset>(app: &mut App) {
    if !app.is_plugin_added::<PipelinePrewarmPlugin>() {
        app.add_plugins(PipelinePrewarmPlugin);
    }
    app.add_systems(
        PostUpdate,
        collect_added::<A>
            .after(bevy::asset::AssetEventSystems)
            .in_set(CollectAddedSystems),
    );
}

fn collect_added<A: Asset>(
    mut events: MessageReader<AssetEvent<A>>,
    record: Option<Res<PipelineRecord>>,
    mut out: ResMut<AddedMaterials>,
) {
    if record.is_none() {
        events.clear();
        return;
    }
    for e in events.read() {
        if let AssetEvent::Added { id } = e {
            out.0.push(id.untyped());
        }
    }
}

fn load_pipeline_record(
    record: Option<ResMut<PipelineRecord>>,
    adapter: Option<Res<RenderAdapterInfo>>,
) {
    let Some(mut record) = record else {
        return;
    };
    if record.loaded {
        return;
    }
    let adapter = adapter.map(|a| adapter_stamp(&a)).unwrap_or_default();
    record.load(&adapter);
    record::set_recording(true);
}

fn request_for_added(world: &mut World) {
    let added = std::mem::take(&mut world.resource_mut::<AddedMaterials>().0);
    if added.is_empty() {
        return;
    }
    let Some(rec) = world.get_resource::<PipelineRecord>() else {
        return;
    };
    if rec.entries.is_empty() {
        return;
    }
    let queue = world
        .get_resource::<PrewarmQueue>()
        .cloned()
        .unwrap_or_default();
    for id in added {
        let Some(tp) = type_path_of(world, id) else {
            continue;
        };
        let entries = world.resource::<PipelineRecord>().of_type(tp);
        queue.request(id, entries, false);
    }
}

fn save_on_exit(world: &mut World, mut exit: Local<bevy::ecs::message::MessageCursor<AppExit>>) {
    let Some(events) = world.get_resource::<Messages<AppExit>>() else {
        return;
    };
    if exit.read(events).next().is_none() || !world.contains_resource::<PipelineRecord>() {
        return;
    }
    match save_pipeline_record(world) {
        Ok(n) => info!("prism: {n} pipeline specializations written"),
        Err(e) => warn!("prism: could not write prism_pipelines.ron: {e}"),
    }
}
