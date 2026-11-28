//! Pre-warm de pipelines e `prism_pipelines.ron` (`docs/phase-4-design.md` §3.4, prism-sjr.8).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_asset::pipelines_file::{PipelineRecord, PrewarmCommandsExt};
//!
//! fn setup(mut commands: Commands, server: Res<AssetServer>) {
//!     let rock: Handle<StandardMaterial> = server.load("x");
//!     // Sob demanda (tela de carregamento): todas as especializações conhecidas do tipo.
//!     commands.prewarm(&[rock.untyped()]);
//! }
//!
//! fn main() {
//!     App::new()
//!         // Grava as especializações e, se o arquivo existir, reproduz as dele.
//!         .insert_resource(PipelineRecord::file("prism_pipelines.ron"))
//!         .add_systems(Startup, setup)
//!         .run();
//! }
//! ```
//!
//! - **Gravação:** com um [`PipelineRecord`] no mundo, o `specialize` gerado grava cada
//!   especialização (`prism_material::record`); [`save_pipeline_record`] (ou o `AppExit`)
//!   escreve o arquivo com as entradas do arquivo + as novas.
//! - **Reprodução automática:** quando um material de arquivo ou criado em código aparece
//!   (`AssetEvent::Added` de um tipo registrado ou do dinâmico), as entradas do arquivo com a
//!   **mesma chave** são reproduzidas no render world (`prism_bevy_compat::prewarm`), pelo mesmo
//!   `SpecializedMeshPipelines` do Bevy: a primeira aparição real acha o pipeline pronto.
//! - **Sob demanda:** [`PrewarmCommandsExt::prewarm`] reproduz, para cada handle, as entradas
//!   com a chave dele ou, se não houver, todas as do tipo (mesh keys e layouts já vistos) com a
//!   chave dele.
//! - **Carimbo:** versões do Bevy e do Prism e o adapter; um arquivo de outra combinação é
//!   descartado (com aviso), nunca vira erro (R8).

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

/// Versão do Bevy no carimbo.
pub const BEVY_VERSION: &str = "0.20.1";
/// Versão do Prism no carimbo.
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

/// Nome do adapter no carimbo (`apple-m4-pro-metal`).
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

/// O registro de pipelines (`prism_pipelines.ron`): ligado, grava as especializações; o arquivo,
/// se existir e tiver o carimbo certo, é reproduzido (pre-warm).
#[derive(Resource, Clone, Debug)]
pub struct PipelineRecord {
    path: PathBuf,
    entries: Vec<RecordedPipeline>,
    loaded: bool,
    discarded: Option<String>,
}

impl PipelineRecord {
    /// Registro no arquivo `path` (caminho do sistema de arquivos, relativo ao diretório de
    /// trabalho; não é um asset).
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            entries: Vec::new(),
            loaded: false,
            discarded: None,
        }
    }

    /// O arquivo.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// As entradas lidas do arquivo (vazio sem arquivo ou com carimbo diferente).
    pub fn entries(&self) -> &[RecordedPipeline] {
        &self.entries
    }

    /// `true` depois de o arquivo ter sido lido (ou de não existir).
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Por que o arquivo foi descartado (carimbo diferente, erro de parse), se foi.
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
                warn!("prism: prism_pipelines.ron descartado: {msg}");
                self.discarded = Some(msg);
                return;
            }
        };
        if file.bevy != BEVY_VERSION || file.prism != PRISM_VERSION || file.adapter != adapter {
            let msg = format!(
                "carimbo ({}, {}, {}) diferente de ({BEVY_VERSION}, {PRISM_VERSION}, {adapter})",
                file.bevy, file.prism, file.adapter
            );
            warn!("prism: {}: descartado: {msg}", self.path.display());
            self.discarded = Some(msg);
            return;
        }
        self.entries = file.entries.iter().map(from_file).collect();
        info!(
            "prism: {} especializações de pipeline em {}",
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

/// Grava o arquivo do [`PipelineRecord`]: as entradas lidas dele + as gravadas nesta execução,
/// sem repetição. Devolve quantas entradas foram escritas.
pub fn save_pipeline_record(world: &World) -> Result<usize, String> {
    let rec = world
        .get_resource::<PipelineRecord>()
        .ok_or("sem PipelineRecord")?;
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
        "// Gerado pelo Prism (prism_asset::pipelines_file): especializações de pipeline para o \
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

/// Pre-warm sob demanda.
pub trait PrewarmCommandsExt {
    /// Reproduz, para cada material, as especializações conhecidas (do arquivo e desta
    /// execução) com a chave dele; se nenhuma tiver a chave dele, todas as do tipo (mesh keys e
    /// layouts já vistos) com a chave dele.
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

/// O que [`PrewarmCommandsExt::prewarm`] faz, direto no `World`. Devolve quantos pedidos
/// entraram na fila.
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

/// Plugin do pre-warm (adicionado pelo registro dos materiais de arquivo e pelo dinâmico). Sem
/// um [`PipelineRecord`] no mundo, não faz nada.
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

/// Registra o pre-warm automático dos assets `A` (um por tipo de material).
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
        Ok(n) => info!("prism: {n} especializações de pipeline gravadas"),
        Err(e) => warn!("prism: não foi possível gravar o prism_pipelines.ron: {e}"),
    }
}
