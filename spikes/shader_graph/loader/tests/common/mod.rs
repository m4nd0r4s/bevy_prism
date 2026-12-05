//! Shared by the spike's tests: materials, helpers and the pipeline "generation" probe.
#![allow(dead_code)]

use bevy::asset::LoadState;
use bevy::material::descriptor::PipelineDescriptor;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::render_resource::{CachedPipelineState, Pipeline, PipelineCache};
use prism_asset::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSession, PreviewSettings,
    Rgba8Image,
};
use spike_pgraph_loader::PgraphPlugin;

pub const TINT: LinearRgba = LinearRgba::new(0.62, 0.58, 0.52, 1.0);

/// Typed host whose shader is a graph.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/stone.pgraph")]
pub struct Stone {
    #[param]
    pub tint: LinearRgba,
    #[param]
    pub gain: f32,
}

/// The hand-written twin of [`Stone`].
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/stone_ref.wesl")]
pub struct StoneRef {
    #[param]
    pub tint: LinearRgba,
    #[param]
    pub gain: f32,
}

/// Set by a test before it builds its context: install the no-op guard from the start (it must
/// see the initial `Added` of the shader to know what "unchanged" means).
pub static GUARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Same material with a hot reload harness, or `None` (SKIP) without a GPU. `prep` writes files
/// before anything is registered; `register` adds the materials (after [`PgraphPlugin`]).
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
    if GUARD.load(std::sync::atomic::Ordering::SeqCst) || std::env::var_os("PGRAPH_GUARD").is_some()
    {
        gpu.app()
            .insert_resource(spike_pgraph_loader::NoopShaderGuard);
    }
    gpu.app()
        .add_plugins((PgraphPlugin, DynamicSurfaceMaterialPlugin))
        .init_resource::<ShaderEvents>()
        .init_resource::<DynEvents>()
        .add_systems(
            PostUpdate,
            (collect_shader_events, collect_dyn_events).after(bevy::asset::AssetEventSystems),
        );
    register(gpu.app());
    Some((gpu, fs))
}

/// `AssetEvent<Shader>`s of `.pgraph` shaders (by asset path).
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

/// `AssetEvent<DynamicSurfaceMaterial>`s.
#[derive(Resource, Default)]
pub struct DynEvents(pub Vec<&'static str>);

fn collect_dyn_events(
    mut ev: MessageReader<AssetEvent<DynamicSurfaceMaterial>>,
    mut out: ResMut<DynEvents>,
) {
    for e in ev.read() {
        match e {
            AssetEvent::Added { .. } => out.0.push("added"),
            AssetEvent::Modified { .. } => out.0.push("modified"),
            _ => {}
        }
    }
}

pub fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(&format!("loading {path}"), 600, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{path}: {e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    h
}

/// A sphere with `h` in the center.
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

/// A sphere with the dynamic material `h` in the center.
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

/// `(cache id, label, GPU pipeline id)` of the pipelines whose label starts with `prefix`. The GPU
/// pipeline id (`RenderPipelineId`) is new for every pipeline Bevy creates, so a change of it with
/// the same cache id means the pipeline was **rebuilt**.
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

/// Cache ids of the pipelines with `prefix` that are new in `after`.
pub fn added(before: &[(usize, String, String)], after: &[(usize, String, String)]) -> usize {
    after
        .iter()
        .filter(|(j, _, _)| !before.iter().any(|(i, _, _)| i == j))
        .count()
}

/// Counts, in the render world's extraction, the `Modified` events of `.pgraph` shaders that
/// `extract_shaders` also gets to see (its own cursor over the same queue).
#[derive(Resource, Default, Clone)]
pub struct ExtractSeen(pub std::sync::Arc<std::sync::atomic::AtomicU32>);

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
                    counter.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            }
        },
    );
    seen
}
