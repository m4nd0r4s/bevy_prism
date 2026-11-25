//! Atividade do compute (prism-3xc.9): os sistemas-base do `PrismComputePlugin` só rodam
//! quando há trabalho.
//!
//! Sem jobs, o custo do plugin era quase todo o do executor do Bevy (≈ 2 µs por sistema, ~25
//! sistemas por frame; `docs/perf/overhead.md`). Agora os conjuntos e sistemas-base têm um run
//! condition barato, avaliado pelo executor sem acordar threads:
//!
//! - **main world** ([`compute_active`]): há job vivo (qualquer kernel tipado, `ComputeJob`,
//!   `ComputeSequence`, contados por observers), comando gravado em `GpuCommands` ainda não
//!   planejado, ou um sistema de render do Prism habilitado (`add_prism_render_system`);
//! - **render world** ([`render_compute_active`]): o main world esteve ativo há pouco.
//!
//! Depois do último trabalho, os sistemas continuam por [`GRACE_FRAMES`] frames: o grafo é
//! refeito vazio, o render world limpa o que tinha preparado e o retorno (`JobStatus`,
//! `RunOnce` consumido, timings) chega ao main world. Sem o `FrameCount` do Bevy (o
//! `FrameCountPlugin` está nos `DefaultPlugins` e nos `MinimalPlugins`), tudo roda sempre.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;

use crate::commands::GpuCommandQueue;
use crate::render_system::RenderSystemRegistry;

/// Frames em que os sistemas-base continuam rodando depois do último trabalho.
pub const GRACE_FRAMES: u32 = 8;

/// Estado partilhado entre o main world e o render world.
#[derive(Default)]
struct Inner {
    /// Entidades vivas com um componente de job (todos os tipos).
    live: AtomicUsize,
    /// `FrameCount` do último frame com trabalho no main world.
    last_active: AtomicU32,
}

/// Atividade do compute (ver o [módulo](self)). Um recurso no main world e um clone no render
/// world (o mesmo estado).
#[derive(Resource, Clone, Default)]
pub struct ComputeActivity(Arc<Inner>);

impl ComputeActivity {
    pub(crate) fn job_added(&self) {
        self.0.live.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn job_removed(&self) {
        self.0.live.fetch_sub(1, Ordering::Relaxed);
    }

    /// Entidades com jobs vivas agora.
    pub fn live_jobs(&self) -> usize {
        self.0.live.load(Ordering::Relaxed)
    }

    fn mark(&self, frame: u32) {
        self.0.last_active.store(frame, Ordering::Relaxed);
    }

    fn since_active(&self, frame: u32) -> u32 {
        frame.wrapping_sub(self.0.last_active.load(Ordering::Relaxed))
    }
}

/// Run condition do main world: há trabalho do compute, ou houve há menos de
/// [`GRACE_FRAMES`] frames.
pub fn compute_active(
    activity: Option<Res<ComputeActivity>>,
    frame: Option<Res<FrameCount>>,
    queue: Option<Res<GpuCommandQueue>>,
    registry: Option<Res<RenderSystemRegistry>>,
) -> bool {
    let (Some(activity), Some(frame)) = (activity, frame) else {
        return true;
    };
    let now = activity.live_jobs() > 0
        || queue.is_some_and(|q| q.has_work())
        || registry.is_some_and(|r| r.iter().any(|s| s.enabled));
    if now {
        activity.mark(frame.0);
        return true;
    }
    activity.since_active(frame.0) <= GRACE_FRAMES
}

/// Run condition do render world: o main world esteve ativo há pouco (com folga de dois
/// frames para o render world, que pode estar um frame atrás).
pub fn render_compute_active(
    activity: Option<Res<ComputeActivity>>,
    frame: Option<Res<FrameCount>>,
) -> bool {
    let (Some(activity), Some(frame)) = (activity, frame) else {
        return true;
    };
    activity.live_jobs() > 0 || activity.since_active(frame.0) <= GRACE_FRAMES + 2
}
