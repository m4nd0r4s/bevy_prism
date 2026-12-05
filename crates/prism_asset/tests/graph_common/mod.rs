//! Shared by the `graph_*` tests: the in-memory hot reload harness with the graph loaders, the
//! probes that count what a reload costs (events, pipelines rebuilt) and a sphere to look at.
#![allow(dead_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bevy::asset::LoadState;
use bevy::material::descriptor::PipelineDescriptor;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::render_resource::{CachedPipelineState, Pipeline, PipelineCache};
use prism_asset::prelude::*;
use prism_asset::{GraphDiagnostics, GraphRegistry};
use prism_shader::ShaderError;
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSession, PreviewSettings,
    Rgba8Image,
};

/// The hot reload harness with the dynamic material plugin (which adds the graph loaders).
/// `prep` writes files before anything is registered; `register` adds typed materials.
pub fn hot(
    name: &str,
    prep: impl FnOnce(&HotAssets),
    register: impl FnOnce(&mut App),
) -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name} (no GPU adapter)");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    prep(&fs);
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
    install_probes(gpu.app());
    register(gpu.app());
    Some((gpu, fs))
}

/// Collects the `ShaderError`s and the shader events of `.pgraph` files.
pub fn install_probes(app: &mut App) {
    app.init_resource::<ShaderEvents>()
        .init_resource::<Errors>()
        .add_systems(
            PostUpdate,
            collect_shader_events.after(bevy::asset::AssetEventSystems),
        )
        .add_systems(Last, collect_errors);
}

/// The `ShaderError`s seen.
#[derive(Resource, Default)]
pub struct Errors(pub Vec<prism_shader::ShaderDiagnostic>);

fn collect_errors(mut ev: MessageReader<ShaderError>, mut out: ResMut<Errors>) {
    out.0.extend(ev.read().map(|e| e.0.clone()));
}

/// `AssetEvent<Shader>`s of `.pgraph` shaders, as the readers after the no-op guard see them.
#[derive(Resource, Default)]
pub struct ShaderEvents(pub Vec<(String, &'static str)>);

fn collect_shader_events(
    mut ev: MessageReader<AssetEvent<Shader>>,
    shaders: Res<Assets<Shader>>,
    mut out: ResMut<ShaderEvents>,
) {
    for e in ev.read() {
        let (id, kind) = match e {
            AssetEvent::Added { id } => (id, "added"),
            AssetEvent::Modified { id } => (id, "modified"),
            _ => continue,
        };
        if let Some(s) = shaders.get(*id)
            && s.path.ends_with(".pgraph")
        {
            out.0.push((s.path.clone(), kind));
        }
    }
}

impl ShaderEvents {
    pub fn count(&self, path: &str, kind: &str) -> usize {
        self.0
            .iter()
            .filter(|(p, k)| p == path && *k == kind)
            .count()
    }
}

pub fn errors(gpu: &GpuTestContext) -> Vec<prism_shader::ShaderDiagnostic> {
    gpu.world().resource::<Errors>().0.clone()
}

pub fn registry(gpu: &GpuTestContext) -> GraphRegistry {
    gpu.world().resource::<GraphRegistry>().clone()
}

pub fn diagnostics(gpu: &GpuTestContext) -> GraphDiagnostics {
    gpu.world().resource::<GraphDiagnostics>().clone()
}

/// Loads `path` as `A` and waits for it and its dependencies.
pub fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(&format!("loading {path}"), 900, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{path}: {e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    h
}

/// A sphere with the dynamic material `h` in the center: the session and a first capture.
pub fn dyn_sphere(
    gpu: &mut GpuTestContext,
    h: &Handle<DynamicSurfaceMaterial>,
) -> (PreviewSession, Rgba8Image) {
    let h = h.clone();
    let s = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                DynamicMaterial3d(h),
                a.transforms[0],
            ));
        },
    );
    let img = gpu.preview_capture(&s);
    (s, img)
}

/// A sphere with the typed material `h`.
pub fn sphere<M: Material>(
    gpu: &mut GpuTestContext,
    h: &Handle<M>,
) -> (PreviewSession, Rgba8Image) {
    let h = h.clone();
    let s = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
        },
    );
    let img = gpu.preview_capture(&s);
    (s, img)
}

/// `(cache id, label, GPU pipeline id)` of the pipelines whose label starts with `prefix`. The
/// GPU pipeline id is new for every pipeline Bevy creates, so a change of it under the same cache
/// id means the pipeline was **rebuilt** (Bevy recompiles under the same id).
pub fn generations(gpu: &mut GpuTestContext, prefix: &str) -> Vec<(usize, String, String)> {
    let render = gpu.app().get_sub_app(RenderApp).expect("render world");
    let cache = render.world().resource::<PipelineCache>();
    cache
        .pipelines()
        .enumerate()
        .filter_map(|(i, p)| {
            let label = match &p.descriptor {
                PipelineDescriptor::RenderPipelineDescriptor(d) => d.label.as_deref(),
                PipelineDescriptor::ComputePipelineDescriptor(d) => d.label.as_deref(),
                PipelineDescriptor::MeshPipelineDescriptor(d) => d.label.as_deref(),
            }
            .unwrap_or_default();
            if !label.starts_with(prefix) {
                return None;
            }
            let g = match &p.state {
                CachedPipelineState::Ok(
                    Pipeline::RenderPipeline(r) | Pipeline::MeshPipeline(r),
                ) => {
                    format!("{:?}", r.id())
                }
                CachedPipelineState::Ok(_) => "compute".to_string(),
                CachedPipelineState::Err(e) => format!("ERR {e}"),
                _ => "pending".to_string(),
            };
            Some((i, label.to_string(), g))
        })
        .collect()
}

/// How many pipelines of `before` have a different GPU pipeline in `after` (same cache id).
pub fn rebuilt(before: &[(usize, String, String)], after: &[(usize, String, String)]) -> usize {
    before
        .iter()
        .filter(|(i, _, g)| after.iter().any(|(j, _, h)| j == i && h != g))
        .count()
}

/// Cache ids of the pipelines with the prefix that are new in `after`.
pub fn added(before: &[(usize, String, String)], after: &[(usize, String, String)]) -> usize {
    after
        .iter()
        .filter(|(j, _, _)| !before.iter().any(|(i, _, _)| i == j))
        .count()
}

/// Counts, in the render world's extraction, the `Modified` events of `.pgraph` shaders that
/// `extract_shaders` gets to see (its own cursor over the same queue).
#[derive(Resource, Default, Clone)]
pub struct ExtractSeen(pub Arc<AtomicU32>);

pub fn install_extract_probe(gpu: &mut GpuTestContext) -> ExtractSeen {
    use bevy::render::{Extract, ExtractSchedule};
    let seen = ExtractSeen::default();
    let counter = seen.clone();
    let render = gpu.app().get_sub_app_mut(RenderApp).expect("render world");
    render.add_systems(
        ExtractSchedule,
        move |mut ev: Extract<MessageReader<AssetEvent<Shader>>>,
              shaders: Extract<Res<Assets<Shader>>>| {
            for e in ev.read() {
                if let AssetEvent::Modified { id } = e
                    && shaders
                        .get(*id)
                        .is_some_and(|s| s.path.ends_with(".pgraph"))
                {
                    counter.0.fetch_add(1, Ordering::SeqCst);
                }
            }
        },
    );
    seen
}

impl ExtractSeen {
    pub fn get(&self) -> u32 {
        self.0.load(Ordering::SeqCst)
    }
    pub fn reset(&self) {
        self.0.store(0, Ordering::SeqCst);
    }
}

/// The text of `path` in the in-memory assets, with `from` replaced by `to` once (panics if it is
/// not there), written back as an editor would.
pub fn edit(fs: &HotAssets, path: &str, from: &str, to: &str) -> String {
    let src = fs.read(path).unwrap();
    assert!(src.contains(from), "`{from}` is not in {path}");
    let new = src.replacen(from, to, 1);
    fs.modify(path, &new);
    new
}
