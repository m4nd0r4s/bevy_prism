//! Pipeline counter and `PipelineCache` states (`docs/phase-4-design.md` §6.2, B3).
//!
//! [`snapshot`] reads `PipelineCache::pipelines()` from the render world and returns
//! `(label, state)` for each pipeline; the hot reload and inheritance tests assert `+N`/`+0` per
//! label prefix (`prism_material_rock_`) and "same id, state `Ok`".

use bevy::asset::Handle;
use bevy::material::descriptor::PipelineDescriptor;
pub use bevy::pbr::SpecializedMaterialPipelineCache;
use bevy::prelude::{Entity, World};
use bevy::render::render_resource::{CachedPipelineState, PipelineCache};
use bevy::render::sync_world::MainEntity;
use bevy::shader::{Shader, ShaderDefVal};

/// Summarized state of a pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineState {
    /// Queued or compiling.
    Pending,
    /// Ready.
    Ok,
    /// Error (the Bevy/wgpu message).
    Err(String),
}

/// A pipeline in the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineEntry {
    /// Index in the `PipelineCache` (the `CachedRenderPipelineId`/`CachedComputePipelineId`).
    pub id: usize,
    /// Descriptor label (empty if unlabeled).
    pub label: String,
    /// State.
    pub state: PipelineState,
}

/// All pipelines in the cache at one instant.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineSnapshot {
    /// In cache order (increasing ids).
    pub entries: Vec<PipelineEntry>,
}

impl PipelineSnapshot {
    /// Pipelines whose label starts with `prefix`.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a PipelineEntry> {
        self.entries
            .iter()
            .filter(move |e| e.label.starts_with(prefix))
    }

    /// How many pipelines have a label starting with `prefix`.
    pub fn count(&self, prefix: &str) -> usize {
        self.with_prefix(prefix).count()
    }

    /// `(label, state)` of each pipeline.
    pub fn by_label(&self) -> Vec<(String, PipelineState)> {
        self.entries
            .iter()
            .map(|e| (e.label.clone(), e.state.clone()))
            .collect()
    }
}

/// Snapshots the `PipelineCache` of `render_world` (empty if the resource doesn't exist).
pub fn snapshot(render_world: &World) -> PipelineSnapshot {
    let Some(cache) = render_world.get_resource::<PipelineCache>() else {
        return PipelineSnapshot::default();
    };
    let entries = cache
        .pipelines()
        .enumerate()
        .map(|(id, p)| PipelineEntry {
            id,
            label: match &p.descriptor {
                PipelineDescriptor::RenderPipelineDescriptor(d) => d.label.as_deref(),
                PipelineDescriptor::ComputePipelineDescriptor(d) => d.label.as_deref(),
                PipelineDescriptor::MeshPipelineDescriptor(d) => d.label.as_deref(),
            }
            .unwrap_or_default()
            .to_string(),
            state: match &p.state {
                CachedPipelineState::Ok(_) => PipelineState::Ok,
                CachedPipelineState::Err(e) => PipelineState::Err(format!("{e}")),
                _ => PipelineState::Pending,
            },
        })
        .collect();
    PipelineSnapshot { entries }
}

/// Whether `meshes` (main-world entities with a material) can be drawn **right now** from the view
/// of `camera`: every one of them has a specialized pipeline for that view and the pipeline is
/// `Ok`. `false` while the camera is not a view (inactive), while a material is not prepared (a
/// texture still loading), while a pipeline is queued or compiling, and for no meshes at all.
///
/// Read in the render world (`SpecializedMaterialPipelineCache` and `PipelineCache` are
/// resources there); the editor's thumbnail atlas uses it to know when its tiles are really
/// drawn (prism-c9z.82).
pub fn meshes_drawable_in_view(
    specialized: &SpecializedMaterialPipelineCache,
    cache: &PipelineCache,
    camera: Entity,
    meshes: &[Entity],
) -> bool {
    if meshes.is_empty() {
        return false;
    }
    let camera = MainEntity::from(camera);
    let Some((_, view)) = specialized
        .iter()
        .find(|(v, _)| v.main_entity == camera && v.auxiliary_entity.is_none())
    else {
        return false;
    };
    meshes.iter().all(|e| {
        view.get(&MainEntity::from(*e)).is_some_and(|id| {
            matches!(
                cache.get_render_pipeline_state(*id),
                CachedPipelineState::Ok(_)
            )
        })
    })
}

/// A stage (vertex, fragment or compute) of a cached pipeline: the root shader and the
/// descriptor's `shader_defs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineStage {
    /// Pipeline label.
    pub label: String,
    /// Root shader of the stage.
    pub shader: bevy::asset::AssetId<bevy::shader::Shader>,
    /// `shader_defs` of the stage (without the cache's global ones; see [`PipelineShaders::global_defs`]).
    pub defs: Vec<bevy::shader::ShaderDefVal>,
}

#[derive(Default, Debug)]
struct TapInner {
    prefix: String,
    cursor: usize,
    new: Vec<PipelineStage>,
    /// Every stage seen, in order (for readers other than the gate: [`PipelineShaders::stages_since`]).
    log: Vec<PipelineStage>,
    global_defs: Option<Vec<bevy::shader::ShaderDefVal>>,
}

/// The stages of the `PipelineCache` pipelines whose label starts with a prefix, collected in
/// the render world and read in the main world (the `prism_shader` validation gate, §3.2,
/// recomposes **every variant seen so far** on the CPU with these defs).
///
/// Shared between both worlds (an `Arc`); [`install_pipeline_shader_tap`] creates and registers it.
#[derive(bevy::prelude::Resource, Clone, Default, Debug)]
pub struct PipelineShaders(std::sync::Arc<std::sync::Mutex<TapInner>>);

impl PipelineShaders {
    fn lock(&self) -> std::sync::MutexGuard<'_, TapInner> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// New stages since the last call (each pipeline appears once: cache ids only grow; a
    /// modified shader re-queues the same id, B2).
    pub fn take_new(&self) -> Vec<PipelineStage> {
        std::mem::take(&mut self.lock().new)
    }

    /// Stages seen from position `from` of the log onwards, and the next position. Doesn't
    /// consume (the gate owns [`Self::take_new`]); each reader keeps its own position.
    pub fn stages_since(&self, from: usize) -> (Vec<PipelineStage>, usize) {
        let inner = self.lock();
        let from = from.min(inner.log.len());
        (inner.log[from..].to_vec(), inner.log.len())
    }

    /// The global `shader_defs` that `PipelineCache` adds to every shader
    /// (`pipeline_cache.rs:246-275`: `AVAILABLE_STORAGE_BUFFER_BINDINGS` and the comparisons),
    /// after the first render frame.
    pub fn global_defs(&self) -> Option<Vec<bevy::shader::ShaderDefVal>> {
        self.lock().global_defs.clone()
    }
}

/// The global defs of `PipelineCache::new` (a replica: the field is private).
fn global_shader_defs(
    device: &bevy::render::renderer::RenderDevice,
) -> Vec<bevy::shader::ShaderDefVal> {
    use bevy::shader::ShaderDefVal;
    let mut defs = Vec::new();
    if cfg!(target_abi = "sim") {
        defs.push("NO_CUBE_ARRAY_TEXTURES_SUPPORT".into());
    }
    let n = device.limits().max_storage_buffers_per_shader_stage;
    defs.push(ShaderDefVal::UInt(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS".into(),
        n,
    ));
    defs.push(ShaderDefVal::Bool(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3".into(),
        n >= 3,
    ));
    defs.push(ShaderDefVal::Bool(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6".into(),
        n >= 6,
    ));
    defs
}

fn tap_pipelines(
    tap: bevy::prelude::Res<PipelineShaders>,
    cache: Option<bevy::prelude::Res<PipelineCache>>,
    device: Option<bevy::prelude::Res<bevy::render::renderer::RenderDevice>>,
) {
    let Some(cache) = cache else { return };
    let mut inner = tap.lock();
    if inner.global_defs.is_none()
        && let Some(device) = device
    {
        inner.global_defs = Some(global_shader_defs(&device));
    }
    let start = inner.cursor;
    let mut found = Vec::new();
    let mut n = 0;
    for p in cache.pipelines().skip(start) {
        n += 1;
        type Stage<'a> = (&'a Handle<Shader>, &'a Vec<ShaderDefVal>);
        let (label, stages): (Option<&str>, Vec<Stage<'_>>) = match &p.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(d) => {
                let mut v = vec![(&d.vertex.shader, &d.vertex.shader_defs)];
                if let Some(f) = &d.fragment {
                    v.push((&f.shader, &f.shader_defs));
                }
                (d.label.as_deref(), v)
            }
            PipelineDescriptor::ComputePipelineDescriptor(d) => {
                (d.label.as_deref(), vec![(&d.shader, &d.shader_defs)])
            }
            PipelineDescriptor::MeshPipelineDescriptor(_) => (None, Vec::new()),
        };
        let Some(label) = label.filter(|l| l.starts_with(inner.prefix.as_str())) else {
            continue;
        };
        for (shader, defs) in stages {
            found.push(PipelineStage {
                label: label.to_string(),
                shader: shader.id(),
                defs: defs.clone(),
            });
        }
    }
    inner.cursor = start + n;
    inner.log.extend(found.iter().cloned());
    inner.new.extend(found);
}

/// Creates a [`PipelineShaders`] for the pipelines whose label starts with `prefix`, registers
/// it in both worlds and the collection system in the render world (at the end of the render
/// frame). Without a render world (CPU tests), returns a tap that never receives anything.
pub fn install_pipeline_shader_tap(app: &mut bevy::prelude::App, prefix: &str) -> PipelineShaders {
    use bevy::prelude::IntoScheduleConfigs;
    let tap = PipelineShaders::default();
    tap.lock().prefix = prefix.to_string();
    app.insert_resource(tap.clone());
    if let Some(render) = app.get_sub_app_mut(crate::schedule::RenderApp) {
        render.insert_resource(tap.clone()).add_systems(
            crate::schedule::Render,
            tap_pipelines.in_set(crate::schedule::RenderSystems::Cleanup),
        );
    }
    tap
}

/// A cached pipeline with its layout and stages (for reflection tests: "the material
/// has/doesn't have the debug binding", Phase 4 §4.1).
#[derive(Clone, Debug)]
pub struct PipelineDetails {
    /// Label.
    pub label: String,
    /// `(group, bindings)` of the pipeline layout.
    pub layout: Vec<(u32, Vec<u32>)>,
    /// Stages (vertex, fragment or compute) with the descriptor's `shader_defs`.
    pub stages: Vec<PipelineStage>,
}

/// The pipelines of `render_world` whose label starts with `prefix`, plus the global defs the
/// cache adds to every shader (to compose a stage the way Bevy does, with
/// [`crate::shader::compose`]).
pub fn details(render_world: &World, prefix: &str) -> (Vec<PipelineDetails>, Vec<ShaderDefVal>) {
    let globals = render_world
        .get_resource::<bevy::render::renderer::RenderDevice>()
        .map(global_shader_defs)
        .unwrap_or_default();
    let Some(cache) = render_world.get_resource::<PipelineCache>() else {
        return (Vec::new(), globals);
    };
    let mut out = Vec::new();
    for p in cache.pipelines() {
        type Stage<'a> = (&'a Handle<Shader>, &'a Vec<ShaderDefVal>);
        let (label, layout, stages): (Option<&str>, _, Vec<Stage<'_>>) = match &p.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(d) => {
                let mut v = vec![(&d.vertex.shader, &d.vertex.shader_defs)];
                if let Some(f) = &d.fragment {
                    v.push((&f.shader, &f.shader_defs));
                }
                (d.label.as_deref(), &d.layout, v)
            }
            PipelineDescriptor::ComputePipelineDescriptor(d) => (
                d.label.as_deref(),
                &d.layout,
                vec![(&d.shader, &d.shader_defs)],
            ),
            PipelineDescriptor::MeshPipelineDescriptor(_) => continue,
        };
        let Some(label) = label.filter(|l| l.starts_with(prefix)) else {
            continue;
        };
        out.push(PipelineDetails {
            label: label.to_string(),
            layout: layout
                .iter()
                .enumerate()
                .map(|(g, l)| (g as u32, l.entries.iter().map(|e| e.binding).collect()))
                .collect(),
            stages: stages
                .into_iter()
                .map(|(shader, defs)| PipelineStage {
                    label: label.to_string(),
                    shader: shader.id(),
                    defs: defs.clone(),
                })
                .collect(),
        });
    }
    (out, globals)
}
