//! Surface materials que leem compute entram no grafo da GPU do Prism (prism-aov.15,
//! `docs/phase-3-design.md` §3.7).
//!
//! Cada **asset** de material com `#[storage(read)]` (`GpuBuffer`) ou `#[texture]` sobre um
//! `GpuTexture` ganha uma entidade oculta com [`MaterialConsumer`] + [`GpuConsumer`] (uma por
//! `AssetId`, não por mesh: mil rochas com o mesmo material são um nó). O estágio do consumidor é
//! [`consumer_stage`]: `BeforePrepass` se o material roda no prepass ou nas sombras (o `vertex()`
//! e o `surface()` leem o buffer lá), senão `AfterPrepass` (só o main pass).
//!
//! Com isso, um job **sem** `GpuStage` que escreve o que o material lê é inferido antes dele (um
//! job global vai para `FrameStart`), e o grafo mostra a dependência (DOT/inspetor). Se um job
//! com estágio explícito escreve o recurso **depois** da leitura (o material veria o valor do
//! frame anterior), o sistema `check_material_lag` avisa uma vez e registra em [`MaterialGraphReport`].
//!
//! A ordem real na GPU vem do executor: `BeforePrepass` roda antes do prepass e dos shadow
//! passes (A9, `prism_bevy_compat::schedule::before_shadow_passes`) e os comandos de cada estágio
//! entram na fila na posição do estágio (`prism_bevy_compat::render::submit`).

use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use prism_compute::{GpuConsumer, GpuLabel, PrismGraph};
use prism_graph::{EdgeKind, GpuStage};

use crate::material::{SurfaceMaterial, SurfaceMaterialInfo};

/// Estágio do consumidor de um material: `BeforePrepass` com prepass ou sombras, senão
/// `AfterPrepass`.
pub fn consumer_stage(info: &SurfaceMaterialInfo) -> GpuStage {
    if info.prepass || info.shadows {
        GpuStage::BeforePrepass
    } else {
        GpuStage::AfterPrepass
    }
}

/// A entidade oculta que representa um asset de material no grafo.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct MaterialConsumer {
    /// `SurfaceMaterial::NAME`.
    pub material: &'static str,
    /// O asset.
    pub asset: UntypedAssetId,
    /// Rótulo do nó no grafo (`material:<nome>#<n>`), também o `GpuLabel` da entidade.
    pub label: String,
}

/// Entidade do consumidor de cada asset de `M`.
#[derive(Resource)]
pub(crate) struct MaterialConsumers<M: Asset> {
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

/// Cria, atualiza e remove a entidade consumidora de cada asset de `M` (no `PostUpdate`, antes de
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

/// O corpo de [`sync_material_consumers`] para qualquer tipo de material (o 2D usa também):
/// `name` no rótulo, `stage` do consumidor e `reads` de cada asset.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_consumers<M: Asset>(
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

/// Materiais que, no último grafo, leem algum recurso **antes** de um job escrevê-lo no mesmo
/// frame (veem o valor do frame anterior).
#[derive(Resource, Default, Debug, Clone)]
pub struct MaterialGraphReport {
    /// `(rótulo do consumidor, nome do job que escreve depois)`.
    pub lagging: Vec<(String, String)>,
}

/// Depois do grafo: um consumidor de material com uma aresta WAR para um escritor e sem RAW de
/// nenhum escritor do mesmo recurso lê o frame anterior. Avisa uma vez por par.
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
                    "prism: o material `{}` ({}) lê `{}` antes de `{writer}` escrevê-lo: vê o \
                     valor do frame anterior. Tire o `GpuStage` do job (o grafo o põe antes do \
                     material) ou use um estágio até {}.",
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
