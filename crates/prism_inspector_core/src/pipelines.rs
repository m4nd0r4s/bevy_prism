//! State of the `prism_*` pipelines in the `PipelineCache` (render world) copied to the main world,
//! for the Materials panel (passes and state) and for pipeline errors (§4.6, source 2).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bevy::prelude::*;
use prism_bevy_compat::pipelines::{self, PipelineState};
use prism_bevy_compat::schedule::{Render, RenderApp, RenderSystems};

use crate::model::{PipelineInfo, PipelineStatus};

/// `prism_*` pipelines seen in the last copied frame (main world; shared with the render
/// world).
#[derive(Resource, Clone, Default)]
pub struct PrismPipelines(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// Copies every frame (inspector open); otherwise, every 30 frames (errors).
    every_frame: AtomicBool,
    frame: AtomicU32,
    list: Mutex<Vec<PipelineInfo>>,
}

impl PrismPipelines {
    /// The `prism_*` pipelines, in cache order.
    pub fn list(&self) -> Vec<PipelineInfo> {
        self.0.list.lock().map(|l| l.clone()).unwrap_or_default()
    }

    /// Copies every frame (`true`) or every 30 frames.
    pub fn set_every_frame(&self, on: bool) {
        self.0.every_frame.store(on, Ordering::Relaxed);
    }
}

fn copy_pipelines(world: &mut World) {
    let Some(shared) = world.get_resource::<PrismPipelines>().map(|p| p.0.clone()) else {
        return;
    };
    let n = shared.frame.fetch_add(1, Ordering::Relaxed);
    if !shared.every_frame.load(Ordering::Relaxed) && !n.is_multiple_of(30) {
        return;
    }
    let snap = pipelines::snapshot(world);
    let list: Vec<PipelineInfo> = snap
        .with_prefix("prism_")
        .map(|e| PipelineInfo {
            label: e.label.clone(),
            state: match &e.state {
                PipelineState::Pending => PipelineStatus::Pending,
                PipelineState::Ok => PipelineStatus::Ok,
                PipelineState::Err(m) => PipelineStatus::Err(m.clone()),
            },
        })
        .collect();
    if let Ok(mut l) = shared.list.lock() {
        *l = list;
    }
}

pub(crate) fn build(app: &mut App) {
    let shared = PrismPipelines::default();
    app.insert_resource(shared.clone());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render
            .insert_resource(shared)
            .add_systems(Render, copy_pipelines.in_set(RenderSystems::Cleanup));
    }
}
