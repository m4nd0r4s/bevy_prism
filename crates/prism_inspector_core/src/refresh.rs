//! Builds the [`InspectorModel`](crate::InspectorModel) from the main world (`Last`).

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::asset::RenderAssetUsages;
use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use bevy::text::FontAtlasSet;
use prism_asset::doc::MatDoc;
use prism_asset::{DynamicAsset, DynamicSurfaceMaterial, MatStore};
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer, ShaderBufferData, TextureUsages};
use prism_compute::{Dispatch, JobSchedule, JobStatus, Paused, PrismTimings, Quarantined};
use prism_gpu::{EditorAssets, EditorOwned, GpuBytesMirror, ReadbackError, buffer_element};
use prism_graph::{GpuAccesses, GpuResource, NodeKind, PrismGraph, Scope};
use prism_material::SurfaceMaterialTypes;
use prism_material::fields::{MatType, MatValue, Section};

use crate::layout::{count_non_finite, element_fields};
use crate::model::*;
use crate::pipelines::PrismPipelines;
use crate::{InspectorModel, InspectorState};

/// How many GPU times each job keeps for the chart.
pub const HISTORY: usize = 120;

pub(crate) fn refresh(world: &mut World) {
    let frame = world.get_resource::<FrameCount>().map_or(0, |f| f.0);
    let mut state = world
        .remove_resource::<InspectorState>()
        .unwrap_or_default();
    let materials = materials(world, &mut state);
    let graph = graph(world);
    let jobs = jobs(world, &mut state);
    let buffers = buffers(world, &state);
    let textures = textures(world);
    let (errors, error_severities) = world
        .get_resource::<crate::ErrorLog>()
        .map(|l| (l.entries().to_vec(), l.severities().to_vec()))
        .unwrap_or_default();
    world.insert_resource(state);
    let mut model = world.resource_mut::<InspectorModel>();
    model.materials = materials;
    model.jobs = jobs;
    model.buffers = buffers;
    model.textures = textures;
    model.graph = graph;
    model.errors = errors;
    model.error_severities = error_severities;
    model.frame = frame;
    model.generation += 1;
}

/// Whether the editor owns the asset (`EditorAssets`): the pages leave it out.
fn editor_owned(world: &World, id: impl Into<UntypedAssetId>) -> bool {
    world
        .get_resource::<EditorAssets>()
        .is_some_and(|e| e.contains(id))
}

fn pipelines_of(world: &World, name: &str) -> Vec<PipelineInfo> {
    let prefix = format!("prism_material_{name}_");
    world
        .get_resource::<PrismPipelines>()
        .map(|p| {
            p.list()
                .into_iter()
                .filter(|i| i.label.starts_with(&prefix))
                .collect()
        })
        .unwrap_or_default()
}

/// Where each field is written in the `.mat.ron` chain of `path` (cached per path).
fn sources(
    world: &World,
    state: &mut InspectorState,
    path: &AssetPath<'static>,
) -> HashMap<String, ValueSource> {
    if let Some(s) = state.sources.get(path) {
        return s.clone();
    }
    let store: std::sync::Arc<dyn MatStore> = world
        .get_resource::<prism_asset::MatSaveStore>()
        .map(|s| s.0.clone())
        .unwrap_or_else(|| std::sync::Arc::new(prism_asset::save::FileStore::default_assets()));
    let mut out = HashMap::new();
    let Ok(text) = store.read(path) else {
        return out;
    };
    let read = |p: &AssetPath<'static>| store.read(p);
    let Ok(chain) = prism_asset::chain::read_chain_with(path.clone(), text, read) else {
        return out;
    };
    for (i, file) in chain.iter().enumerate().rev() {
        let Ok(doc) = MatDoc::parse(&file.src) else {
            continue;
        };
        let mut names: Vec<String> = doc
            .root
            .iter()
            .map(|e| e.key.to_string())
            .filter(|k| !matches!(k.as_str(), "type" | "parent" | "shader" | "name"))
            .collect();
        for sec in [&doc.params, &doc.textures, &doc.variants]
            .into_iter()
            .flatten()
        {
            names.extend(sec.fields.iter().map(|e| e.key.to_string()));
        }
        for n in names {
            let src = if i == 0 {
                ValueSource::File
            } else {
                ValueSource::Inherited(file.path.clone())
            };
            out.insert(n, src);
        }
    }
    state.sources.insert(path.clone(), out.clone());
    out
}

/// What each field of material `id` goes back to on a reset, cached until a save.
fn resets_of(
    world: &World,
    state: &mut InspectorState,
    id: UntypedAssetId,
) -> std::sync::Arc<HashMap<String, MatValue>> {
    if let Some(r) = state.resets.get(&id) {
        return r.clone();
    }
    // A failure (the file cannot be read, the type has no `.mat.ron`) is cached as "no default":
    // the panel then shows no reset arrow rather than reading the file every frame.
    let r = std::sync::Arc::new(crate::command::reset_values(world, id).unwrap_or_default());
    state.resets.insert(id, r.clone());
    r
}

/// What field `name` holds in the file of `id`: the baseline taken at the first edit, else (an
/// unedited material) the current value. A material without a file has none.
fn file_value_of(
    state: &InspectorState,
    id: UntypedAssetId,
    name: &str,
    value: &MatValue,
    has_file: bool,
) -> Option<MatValue> {
    if !has_file {
        return None;
    }
    match state.baseline.get(&id) {
        Some(b) => b.get(name).cloned(),
        None => Some(value.clone()),
    }
}

fn materials(world: &World, state: &mut InspectorState) -> Vec<MaterialEntry> {
    let mut out = Vec::new();
    let server = world.get_resource::<AssetServer>();
    let path_of = |id: UntypedAssetId| server.and_then(|s| s.get_path(id).map(|p| p.into_owned()));
    if let Some(types) = world.get_resource::<SurfaceMaterialTypes>() {
        for t in types.iter() {
            let schema = (t.schema)();
            for id in (t.ids)(world) {
                if editor_owned(world, id) {
                    continue;
                }
                let Some(values) = (t.snapshot)(world, id) else {
                    continue;
                };
                let path = path_of(id);
                let src = path
                    .as_ref()
                    .map(|p| sources(world, state, p))
                    .unwrap_or_default();
                let resets = resets_of(world, state, id);
                let mut e = MaterialEntry {
                    id,
                    type_name: t.type_path,
                    name: t.name.to_string(),
                    path: path.clone(),
                    shader: t.shader.clone(),
                    model: (!t.kind.is_2d()).then_some(t.model),
                    kind: t.kind,
                    dynamic: false,
                    params: Vec::new(),
                    textures: Vec::new(),
                    variants: Vec::new(),
                    pipelines: pipelines_of(world, t.name),
                    unsaved: state.unsaved.contains(&id),
                };
                for (name, value) in values {
                    let Some(f) = schema.field(name) else {
                        continue;
                    };
                    let source = match &path {
                        None => ValueSource::Code,
                        Some(_) => src.get(name).cloned().unwrap_or(ValueSource::Default),
                    };
                    let file_value = file_value_of(state, id, name, &value, path.is_some());
                    push_field(
                        &mut e,
                        ParamInfo {
                            name: name.to_string(),
                            section: f.section,
                            ty: f.ty.clone(),
                            value,
                            range: f.range,
                            ui: UiHint::parse(f.ui),
                            source,
                            default: resets.get(name).cloned(),
                            file_value,
                            doc: f.doc,
                            group: f.group,
                        },
                    );
                }
                out.push(e);
            }
        }
    }
    dynamic_entries::<DynamicSurfaceMaterial>(world, state, &mut out);
    #[cfg(feature = "2d")]
    dynamic_entries::<prism_asset::DynamicSurfaceMaterial2d>(world, state, &mut out);
    if let Some(std) = world.get_resource::<Assets<StandardMaterial>>() {
        for (id, m) in std.iter() {
            let id = id.untyped();
            if editor_owned(world, id) {
                continue;
            }
            let path = path_of(id);
            let source = if path.is_some() {
                ValueSource::File
            } else {
                ValueSource::Code
            };
            let resets = resets_of(world, state, id);
            let mut e = MaterialEntry {
                id,
                type_name: "StandardMaterial",
                name: path
                    .as_ref()
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "StandardMaterial".into()),
                path: None,
                shader: String::new(),
                model: None,
                kind: prism_material::MaterialKind::Mesh3d,
                dynamic: false,
                params: Vec::new(),
                textures: Vec::new(),
                variants: Vec::new(),
                pipelines: Vec::new(),
                unsaved: state.unsaved.contains(&id),
            };
            for (name, value) in crate::standard::read(m) {
                let (ty, range) = match &value {
                    MatValue::F32(_) => (MatType::F32, Some((0.0, 1.0))),
                    MatValue::Bool(_) => (MatType::Bool, None),
                    MatValue::Texture(_) => (MatType::Texture { optional: true }, None),
                    v => (v.natural_type(), None),
                };
                let section = match ty {
                    MatType::Bool => Section::Variants,
                    MatType::Texture { .. } => Section::Textures,
                    _ => Section::Params,
                };
                let file_value = file_value_of(state, id, name, &value, path.is_some());
                push_field(
                    &mut e,
                    ParamInfo {
                        name: name.to_string(),
                        section,
                        ty,
                        value,
                        range,
                        ui: UiHint::Auto,
                        source: source.clone(),
                        default: resets.get(name).cloned(),
                        file_value,
                        doc: "",
                        group: None,
                    },
                );
            }
            out.push(e);
        }
    }
    out
}

/// The dynamic materials of kind `A` (3D or 2D) in the model.
fn dynamic_entries<A: DynamicAsset>(
    world: &World,
    state: &mut InspectorState,
    out: &mut Vec<MaterialEntry>,
) {
    let Some(dynamics) = world.get_resource::<Assets<A>>() else {
        return;
    };
    let server = world.get_resource::<AssetServer>();
    let path_of = |id: UntypedAssetId| server.and_then(|s| s.get_path(id).map(|p| p.into_owned()));
    let ids: Vec<_> = dynamics.ids().collect();
    for id in ids {
        let Some(asset) = dynamics.get(id) else {
            continue;
        };
        let m = asset.material();
        // The editor's preview materials (`prism_gen/..`, session G7) are not the author's.
        if m.def().shader.starts_with("prism_gen/") {
            continue;
        }
        let id = id.untyped();
        if editor_owned(world, id) {
            continue;
        }
        let path = path_of(id);
        let src = path
            .as_ref()
            .map(|p| sources(world, state, p))
            .unwrap_or_default();
        let def = m.def().clone();
        let resets = resets_of(world, state, id);
        let mut e = MaterialEntry {
            id,
            type_name: if A::KIND.is_2d() {
                "DynamicSurfaceMaterial2d"
            } else {
                "DynamicSurfaceMaterial"
            },
            name: def.name.clone(),
            path: path.clone(),
            shader: def.shader.clone(),
            model: (!A::KIND.is_2d()).then_some(def.info.model),
            kind: A::KIND,
            dynamic: true,
            params: Vec::new(),
            textures: Vec::new(),
            variants: Vec::new(),
            pipelines: pipelines_of(world, &def.module),
            unsaved: state.unsaved.contains(&id),
        };
        for (name, section, value) in m.read() {
            let ty = match section {
                Section::Params => def
                    .params
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.ty.clone()),
                Section::Variants => def
                    .variants
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.ty.clone()),
                Section::Instances => def
                    .instances
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.ty.clone()),
                Section::Textures => Some(MatType::Texture { optional: true }),
                Section::Root => Some(MatType::Blend),
            }
            .unwrap_or_else(|| value.natural_type());
            let range = def.ui.iter().find(|(n, _)| *n == name).map(|(_, r)| *r);
            let source = match &path {
                None => ValueSource::Code,
                Some(_) => src.get(&name).cloned().unwrap_or(ValueSource::Default),
            };
            let default = resets.get(&name).cloned();
            let file_value = file_value_of(state, id, &name, &value, path.is_some());
            push_field(
                &mut e,
                ParamInfo {
                    name,
                    section,
                    ty,
                    value,
                    range,
                    ui: if range.is_some() {
                        UiHint::Slider
                    } else {
                        UiHint::Auto
                    },
                    source,
                    default,
                    file_value,
                    doc: "",
                    group: None,
                },
            );
        }
        out.push(e);
    }
}

fn push_field(e: &mut MaterialEntry, p: ParamInfo) {
    match p.section {
        Section::Params | Section::Instances => e.params.push(p),
        Section::Textures => e.textures.push(p),
        Section::Variants | Section::Root => e.variants.push(p),
    }
}

fn graph(world: &World) -> GraphSnapshot {
    let Some(g) = world.get_resource::<PrismGraph>() else {
        return GraphSnapshot::default();
    };
    let nodes = g
        .nodes()
        .iter()
        .zip(g.plans())
        .map(|(n, p)| GraphNodeInfo {
            name: n.name.clone(),
            kind: match n.kind {
                NodeKind::Dispatch => "dispatch".into(),
                NodeKind::RenderSystem => "render".into(),
                NodeKind::Consumer => "consumer".into(),
                NodeKind::Other(s) => s.into(),
            },
            stage: p.stage,
            rank: p.rank,
            batch: p.batch,
            inferred: p.inferred,
        })
        .collect();
    let edges = g
        .edges()
        .iter()
        .map(|e| {
            let why = match &e.kind {
                prism_graph::EdgeKind::ReadAfterWrite(r) => format!("RAW {}", r.short_name()),
                prism_graph::EdgeKind::WriteAfterRead(r) => format!("WAR {}", r.short_name()),
                prism_graph::EdgeKind::WriteAfterWrite(r) => format!("WAW {}", r.short_name()),
                prism_graph::EdgeKind::Order(l) => format!("order {l}"),
            };
            (e.from, e.to, why)
        })
        .collect();
    let diagnostics = g.diagnostics().iter().map(|d| d.message.clone()).collect();
    GraphSnapshot {
        nodes,
        edges,
        diagnostics,
    }
}

type JobQuery<'a> = (
    Entity,
    &'a JobStatus,
    Option<&'a JobSchedule>,
    Option<&'a GpuAccesses>,
    Has<Paused>,
    Has<Quarantined>,
    Option<&'a Dispatch>,
    Has<crate::command::InspectorPaused>,
);

/// How many axes a dispatch uses (1 to 3): the thread inspector asks for as many coordinates.
fn dispatch_dims(d: Option<&Dispatch>) -> u8 {
    let axes = |v: UVec3| {
        if v.z > 1 {
            3
        } else if v.y > 1 {
            2
        } else {
            1
        }
    };
    match d {
        Some(Dispatch::Threads(v) | Dispatch::Workgroups(v)) => axes(*v),
        Some(Dispatch::PerPixel(_)) => 2,
        _ => 1,
    }
}

/// A dispatch as the job list shows it: `64 × 1 × 1 threads`, `1,000,000 elements`.
fn describe_dispatch(world: &World, d: Option<&Dispatch>) -> String {
    let v = |v: UVec3| format!("{} × {} × {}", v.x, v.y, v.z);
    match d {
        None => "—".into(),
        Some(Dispatch::Threads(t)) => format!("{} threads", v(*t)),
        Some(Dispatch::Workgroups(g)) => format!("{} groups", v(*g)),
        Some(Dispatch::PerElement { buffer, elem_size }) => {
            let size = world
                .get_resource::<Assets<ShaderBuffer>>()
                .and_then(|a| a.get(buffer))
                .map(|b| match &b.data {
                    ShaderBufferData::Uninitialized(n) => *n,
                    ShaderBufferData::Initialized { buffer_size, .. } => *buffer_size,
                });
            match size {
                Some(n) => format!("{} elements", n / (*elem_size).max(1)),
                None => "per element".into(),
            }
        }
        Some(Dispatch::PerPixel(image)) => {
            match world
                .get_resource::<Assets<Image>>()
                .and_then(|a| a.get(image))
            {
                Some(i) => format!("{} × {} pixels", i.width(), i.height()),
                None => "per pixel".into(),
            }
        }
        Some(Dispatch::Indirect { .. }) => "indirect".into(),
    }
}

fn jobs(world: &mut World, state: &mut InspectorState) -> Vec<JobEntry> {
    let timings = world.get_resource::<PrismTimings>().cloned();
    let fresh = timings
        .as_ref()
        .is_some_and(|t| t.frames != state.timing_frame);
    if let Some(t) = &timings {
        state.timing_frame = t.frames;
    }
    // An entity the editor owns (`EditorOwned`) is not the game's job.
    let mut q = world.query_filtered::<JobQuery, Without<EditorOwned>>();
    let mut out: Vec<JobEntry> = q
        .iter(world)
        .map(
            |(entity, status, schedule, acc, paused, quarantined, dispatch, by_inspector)| {
                let name = schedule
                    .map(|s| s.name.clone())
                    .filter(|n| !n.is_empty())
                    .or_else(|| acc.map(|a| a.kind_name.to_string()))
                    .unwrap_or_else(|| format!("job#{}", entity.index()));
                let gpu_ms = timings
                    .as_ref()
                    .and_then(|t| t.get(&name))
                    .map(|t| t.gpu_ms);
                let hist = state.history.entry(entity).or_default();
                if fresh && let Some(ms) = gpu_ms {
                    hist.push_back(ms as f32);
                    if hist.len() > HISTORY {
                        hist.pop_front();
                    }
                }
                let history: Vec<f32> = hist.iter().copied().collect();
                let mean_ms = (!history.is_empty()).then(|| {
                    history.iter().map(|&v| f64::from(v)).sum::<f64>() / history.len() as f64
                });
                JobEntry {
                    entity,
                    name,
                    kind: acc.map_or_else(String::new, |a| a.kind_name.to_string()),
                    dispatch: describe_dispatch(world, dispatch),
                    dispatch_dims: dispatch_dims(dispatch),
                    paused_by_inspector: by_inspector,
                    status: status.clone(),
                    stage: schedule.filter(|s| s.scheduled).map(|s| s.stage),
                    per_view: acc.is_some_and(|a| a.scope == Scope::PerView),
                    paused,
                    quarantined,
                    gpu_ms,
                    mean_ms,
                    history,
                    resources: acc
                        .map(|a| a.accesses.iter().map(|(r, _)| r.short_name()).collect())
                        .unwrap_or_default(),
                }
            },
        )
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    let live: Vec<Entity> = out.iter().map(|j| j.entity).collect();
    state.history.retain(|e, _| live.contains(e));
    out
}

/// Graph nodes that touch `r`.
fn consumers_of(world: &World, r: &GpuResource) -> Vec<String> {
    world
        .get_resource::<PrismGraph>()
        .map(|g| {
            g.nodes()
                .iter()
                .filter(|n| n.accesses.iter().any(|(x, _)| x == r))
                .map(|n| n.name.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn buffers(world: &World, state: &InspectorState) -> Vec<BufferEntry> {
    let Some(assets) = world.get_resource::<Assets<ShaderBuffer>>() else {
        return Vec::new();
    };
    let mut out: Vec<BufferEntry> = assets
        .iter()
        .filter(|(_, b)| b.buffer_usage.contains(BufferUsages::STORAGE))
        .filter(|(id, _)| !editor_owned(world, *id))
        .map(|(id, b)| {
            let size = match &b.data {
                ShaderBufferData::Uninitialized(n) => *n,
                ShaderBufferData::Initialized { buffer_size, .. } => *buffer_size,
            };
            let element = buffer_element(id);
            let fields = element
                .as_ref()
                .map(|e| element_fields(&e.wgsl, &e.definitions, e.size))
                .unwrap_or_default();
            let stride = element.as_ref().map_or(4, |e| e.size.max(1));
            let resource = GpuResource::Buffer(id);
            let name = b.label.to_string();
            let view = state.reads.get(&id).map(|(rows, mirror)| {
                let m = world.get::<GpuBytesMirror>(*mirror);
                let bytes = m.and_then(|m| m.latest()).map(|b| {
                    // The copy starts at `start & !3`; the element may start later.
                    let start = rows.start * stride;
                    let skip = (start - (start & !3)) as usize;
                    b.get(skip..).unwrap_or_default().to_vec()
                });
                let nan_count = bytes
                    .as_deref()
                    .map_or(0, |b| count_non_finite(b, stride, &fields));
                BufferView {
                    rows: rows.clone(),
                    bytes,
                    frame: m.map_or(0, GpuBytesMirror::frame),
                    nan_count,
                    error: world.get::<ReadbackError>(*mirror).map(ToString::to_string),
                }
            });
            BufferEntry {
                id,
                name,
                size,
                len: size / stride,
                cpu_copy: b.asset_usage.contains(RenderAssetUsages::MAIN_WORLD),
                consumers: consumers_of(world, &resource),
                element,
                fields,
                view,
            }
        })
        .collect();
    // Those used by the graph first, then by name.
    out.sort_by(|a, b| {
        b.consumers
            .is_empty()
            .cmp(&a.consumers.is_empty())
            .reverse()
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    out
}

/// Names in the order a person reads them: `Image#2` before `Image#10` (digit runs compare as
/// numbers).
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut n = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        n.push(c);
                    }
                    n.trim_start_matches('0').to_string()
                };
                let (x, y) = (run(&mut a), run(&mut b));
                let o = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
                if o.is_ne() {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod natural_tests {
    use super::natural_cmp;

    #[test]
    fn digit_runs_compare_as_numbers() {
        let mut v = vec![
            "Image#10", "Image#2", "Image#0", "Image#20", "Image#1", "a.png",
        ];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            v,
            [
                "Image#0", "Image#1", "Image#2", "Image#10", "Image#20", "a.png"
            ]
        );
    }
}

fn textures(world: &World) -> Vec<TextureEntry> {
    let Some(images) = world.get_resource::<Assets<Image>>() else {
        return Vec::new();
    };
    let server = world.get_resource::<AssetServer>();
    let atlases: HashSet<AssetId<Image>> = world
        .get_resource::<FontAtlasSet>()
        .map(|s| {
            s.values()
                .flat_map(|v| v.iter().map(|a| a.texture.id()))
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<TextureEntry> = images
        .iter()
        .filter(|(id, _)| !editor_owned(world, *id))
        .map(|(id, img)| {
            let d = &img.texture_descriptor;
            let name = server
                .and_then(|s| s.get_path(id))
                .map(|p| p.to_string())
                .unwrap_or_else(|| {
                    // `AssetId::Index` imprime `AssetIndex { index: N, generation: G }`.
                    let dbg = format!("{id:?}");
                    let n = dbg
                        .split("index: ")
                        .nth(1)
                        .and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next())
                        .unwrap_or("?")
                        .to_string();
                    format!("Image#{n}")
                });
            let gpu_written = gpu_written(img);
            TextureEntry {
                id,
                name,
                size: UVec3::new(d.size.width, d.size.height, d.size.depth_or_array_layers),
                format: format!("{:?}", d.format),
                mips: d.mip_level_count,
                cpu_data: img.data.is_some() && !gpu_written,
                gpu_written,
                font_atlas: atlases.contains(&id),
                view: view_dimension(img),
                sample: sample_kind(d.format),
                channels: crate::texel::channels_of(d.format),
                consumers: consumers_of(world, &GpuResource::Image(id)),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.consumers
            .len()
            .cmp(&a.consumers.len())
            .then_with(|| natural_cmp(&a.name, &b.name))
    });
    out
}

/// The dimension a shader sees the image with: the image's explicit view descriptor, otherwise
/// what wgpu infers (a 2D texture with more than one layer is a `texture_2d_array`).
fn view_dimension(img: &Image) -> ViewDimension {
    use prism_bevy_compat::render::render_resource::{TextureDimension, TextureViewDimension as V};
    let d = &img.texture_descriptor;
    let explicit = img
        .texture_view_descriptor
        .as_ref()
        .and_then(|v| v.dimension);
    match explicit {
        Some(V::D1) => ViewDimension::D1,
        Some(V::D2) => ViewDimension::D2,
        Some(V::D2Array) => ViewDimension::D2Array,
        Some(V::D3) => ViewDimension::D3,
        Some(V::Cube) => ViewDimension::Cube,
        Some(V::CubeArray) => ViewDimension::CubeArray,
        None => match d.dimension {
            TextureDimension::D1 => ViewDimension::D1,
            TextureDimension::D3 => ViewDimension::D3,
            TextureDimension::D2 if d.size.depth_or_array_layers > 1 => ViewDimension::D2Array,
            TextureDimension::D2 => ViewDimension::D2,
        },
    }
}

fn sample_kind(format: prism_gpu::TextureFormat) -> SampleKind {
    use prism_bevy_compat::render::render_resource::TextureSampleType as T;
    match format.sample_type(None, None) {
        Some(T::Float { filterable: true }) => SampleKind::FilterableFloat,
        Some(T::Float { filterable: false }) => SampleKind::UnfilterableFloat,
        Some(T::Uint) => SampleKind::Uint,
        Some(T::Sint) => SampleKind::Sint,
        Some(T::Depth) => SampleKind::Depth,
        None => SampleKind::Other,
    }
}

/// Render or storage target: the GPU writes it, the CPU copy (if any) stays frozen at the
/// initial fill.
pub(crate) fn gpu_written(img: &Image) -> bool {
    let usage = img.texture_descriptor.usage;
    usage.contains(TextureUsages::RENDER_ATTACHMENT)
        || usage.contains(TextureUsages::STORAGE_BINDING)
}

/// Per-job time history.
pub(crate) type History = HashMap<Entity, VecDeque<f32>>;
