//! Surface materials that read compute outputs join Prism's GPU graph (prism-aov.15,
//! `docs/phase-3-design.md` §3.7).
//!
//! Each material **asset** with `#[storage(read)]` (`GpuBuffer`) or `#[texture]` over a
//! `GpuTexture` gets a hidden entity with [`MaterialConsumer`] + [`GpuConsumer`] (one per
//! `AssetId`, not per mesh: a thousand rocks with the same material are one node). The consumer's
//! stage is [`consumer_stage`]: `BeforePrepass` if the material runs in the prepass or in shadows
//! (`vertex()` and `surface()` read the buffer there), otherwise `AfterPrepass` (main pass only).
//!
//! With this, a job **without** a `GpuStage` that writes what the material reads is inferred
//! before it (a global job goes to `FrameStart`), and the graph shows the dependency
//! (DOT/inspector). If a job with an explicit stage writes the resource **after** the read (the
//! material would see the previous frame's value), the `check_material_lag` system warns once
//! and records it in [`MaterialGraphReport`].
//!
//! The actual order on the GPU comes from the executor: `BeforePrepass` runs before the prepass
//! and the shadow passes (A9, `prism_bevy_compat::schedule::before_shadow_passes`) and each
//! stage's commands are queued at the stage's position (`prism_bevy_compat::render::submit`).

use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use prism_compute::{GpuConsumer, GpuLabel, PrismGraph};
use prism_graph::{EdgeKind, GpuStage};

use crate::material::{SurfaceMaterial, SurfaceMaterialInfo};

/// Consumer stage of a material: `BeforePrepass` with prepass or shadows, otherwise
/// `AfterPrepass`.
pub fn consumer_stage(info: &SurfaceMaterialInfo) -> GpuStage {
    if info.prepass || info.shadows {
        GpuStage::BeforePrepass
    } else {
        GpuStage::AfterPrepass
    }
}

/// The hidden entity that represents a material asset in the graph.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MaterialConsumer {
    /// `SurfaceMaterial::NAME`.
    pub material: &'static str,
    /// The asset.
    pub asset: UntypedAssetId,
    /// Label of the graph node (`material:<name>#<n>`), also the entity's `GpuLabel`.
    pub label: String,
}

/// Consumer entity of each asset of `M`.
#[doc(hidden)]
#[derive(Resource)]
pub struct MaterialConsumers<M: Asset> {
    map: HashMap<AssetId<M>, Entity>,
    next: u32,
    _m: PhantomData<fn() -> M>,
}

impl<M: Asset> Default for MaterialConsumers<M> {
    fn default() -> Self {
        Self {
            map: HashMap::new(),
            next: 0,
            _m: PhantomData,
        }
    }
}

/// Creates, updates and removes the consumer entity of each asset of `M` (in `PostUpdate`, before
/// `PrismComputeSystems::Graph`).
pub(crate) fn sync_material_consumers<M: SurfaceMaterial>(
    commands: Commands,
    events: MessageReader<AssetEvent<M>>,
    assets: Res<Assets<M>>,
    consumers: ResMut<MaterialConsumers<M>>,
    current: Query<&GpuConsumer>,
) {
    sync_consumers(
        commands,
        events,
        assets,
        consumers,
        current,
        M::NAME,
        consumer_stage(&M::info()),
        |m: &M| m.gpu_reads(),
    );
}

/// The body of [`sync_material_consumers`] for any material type (2D and the dynamic material
/// use it too): `name` in the label, the consumer's `stage` and the `reads` of each asset.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn sync_consumers<M: Asset>(
    mut commands: Commands,
    mut events: MessageReader<AssetEvent<M>>,
    assets: Res<Assets<M>>,
    mut consumers: ResMut<MaterialConsumers<M>>,
    current: Query<&GpuConsumer>,
    name: &'static str,
    stage: GpuStage,
    reads: impl Fn(&M) -> Vec<prism_graph::GpuResource>,
) {
    for ev in events.read() {
        match *ev {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id } => {
                let reads = assets.get(id).map(&reads).unwrap_or_default();
                let existing = consumers.map.get(&id).copied();
                if reads.is_empty() {
                    if let Some(e) = existing {
                        commands.entity(e).try_despawn();
                        consumers.map.remove(&id);
                    }
                    continue;
                }
                let mut c = GpuConsumer::new(stage);
                for r in reads {
                    c = c.reads(r);
                }
                match existing {
                    Some(e) => {
                        if current.get(e).ok() != Some(&c) {
                            commands.entity(e).insert(c);
                        }
                    }
                    None => {
                        let label = format!("material:{}#{}", name, consumers.next);
                        consumers.next += 1;
                        let e = commands
                            .spawn((
                                Name::new(label.clone()),
                                GpuLabel::new(label.clone()),
                                MaterialConsumer {
                                    material: name,
                                    asset: id.untyped(),
                                    label,
                                },
                                c,
                            ))
                            .id();
                        consumers.map.insert(id, e);
                    }
                }
            }
            AssetEvent::Removed { id } | AssetEvent::Unused { id } => {
                if let Some(e) = consumers.map.remove(&id) {
                    commands.entity(e).try_despawn();
                }
            }
        }
    }
}

/// Materials that, in the last graph, read some resource **before** a job writes it in the same
/// frame (they see the previous frame's value).
#[derive(Resource, Default, Debug, Clone)]
pub struct MaterialGraphReport {
    /// `(consumer label, name of the job that writes afterwards)`.
    pub lagging: Vec<(String, String)>,
}

/// After the graph: a material consumer with a WAR edge to a writer and no RAW from any writer
/// of the same resource reads the previous frame. Warns once per pair.
pub(crate) fn check_material_lag(
    graph: Option<Res<PrismGraph>>,
    consumers: Query<&MaterialConsumer>,
    mut report: ResMut<MaterialGraphReport>,
    mut warned: Local<HashSet<(String, String)>>,
) {
    let Some(graph) = graph else { return };
    report.lagging.clear();
    let edges = graph.edges();
    for mc in &consumers {
        let Some(c) = graph.find(&mc.label) else {
            continue;
        };
        for e in edges.iter().filter(|e| e.from == c) {
            let EdgeKind::WriteAfterRead(r) = &e.kind else {
                continue;
            };
            let fed = edges
                .iter()
                .any(|x| x.to == c && x.kind == EdgeKind::ReadAfterWrite(*r));
            if fed {
                continue;
            }
            let writer = graph.nodes()[e.to].name.clone();
            let key = (mc.label.clone(), writer.clone());
            if warned.insert(key.clone()) {
                warn!(
                    "prism: material `{}` ({}) reads `{}` before `{writer}` writes it: it sees \
                     the previous frame's value. Remove the job's `GpuStage` (the graph places \
                     it before the material) or use a stage up to {}.",
                    mc.material,
                    mc.label,
                    r.short_name(),
                    graph.plan(c).stage.name()
                );
            }
            report.lagging.push(key);
        }
    }
}
