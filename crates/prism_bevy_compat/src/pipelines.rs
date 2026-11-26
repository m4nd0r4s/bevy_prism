//! Contador de pipelines e estados do `PipelineCache` (`docs/fase-4-design.md` §6.2, B3).
//!
//! [`snapshot`] lê `PipelineCache::pipelines()` do render world e devolve `(label, estado)` de
//! cada pipeline; os testes de hot reload e de herança afirmam `+N`/`+0` por prefixo de label
//! (`prism_material_rock_`) e "mesmo id, estado `Ok`".

use bevy::material::descriptor::PipelineDescriptor;
use bevy::prelude::World;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache};

/// Estado resumido de um pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineState {
    /// Na fila ou compilando.
    Pending,
    /// Pronto.
    Ok,
    /// Erro (a mensagem do Bevy/wgpu).
    Err(String),
}

/// Um pipeline do cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineEntry {
    /// Índice no `PipelineCache` (o `CachedRenderPipelineId`/`CachedComputePipelineId`).
    pub id: usize,
    /// Label do descritor (vazio sem label).
    pub label: String,
    /// Estado.
    pub state: PipelineState,
}

/// Todos os pipelines do cache num instante.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineSnapshot {
    /// Na ordem do cache (ids crescentes).
    pub entries: Vec<PipelineEntry>,
}

impl PipelineSnapshot {
    /// Pipelines cujo label começa com `prefix`.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a PipelineEntry> {
        self.entries
            .iter()
            .filter(move |e| e.label.starts_with(prefix))
    }

    /// Quantos pipelines têm label começando com `prefix`.
    pub fn count(&self, prefix: &str) -> usize {
        self.with_prefix(prefix).count()
    }

    /// `(label, estado)` de cada pipeline.
    pub fn by_label(&self) -> Vec<(String, PipelineState)> {
        self.entries
            .iter()
            .map(|e| (e.label.clone(), e.state.clone()))
            .collect()
    }
}

/// Fotografa o `PipelineCache` de `render_world` (vazio se o recurso não existir).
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
