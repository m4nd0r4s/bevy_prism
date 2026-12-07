//! Main world: builds the frame's [`PrismGraph`] from the valid jobs, the consumers
//! ([`GpuConsumer`]) and the `add_prism_render_system` systems, and records each node's plan
//! (stage, position, batch) for extraction.

use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use prism_graph::{
    GpuAccesses, GpuConsumer, GpuLabel, GpuNode, GpuOrder, GpuStage, GraphSettings, GraphSeverity,
    NodeKind, PrismGraph,
};

use crate::commands::PlannedCommands;
use crate::job::{JobOrder, JobSeq, Paused};
use crate::plugin::JobPlan;
use crate::render_system::RenderSystemRegistry;

/// A job's plan in the frame graph (stage, global position, batch) and its display name (the same
/// as in [`PrismTimings`](crate::PrismTimings) and the `prism_kernel_*` label). Read-only:
/// `prism_compute` rewrites it every frame (the inspector reads from here).
#[derive(Component, Clone, Debug, Default, PartialEq, Reflect)]
#[reflect(Component, Default)]
pub struct JobSchedule {
    /// Stage (explicit or inferred).
    pub stage: GpuStage,
    /// Position in the global execution order.
    pub rank: u32,
    /// Batch (compute pass) within the stage.
    pub batch: u32,
    /// Display name: the `GpuLabel` or `<kernel>#<entity>`.
    pub name: String,
    /// The node entered this frame's graph (a paused or invalid job gets `false`).
    pub scheduled: bool,
}

/// Plan of the user's render systems (index = registration order), extracted to the
/// render world.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct RenderSystemSchedule(pub Vec<Option<PlannedSystem>>);

/// Plan of a render system: `(stage, rank, batch, name, runs in shadow views)`.
pub(crate) type PlannedSystem = (GpuStage, u32, u32, String, bool);

type NodeQuery<'a> = (
    Entity,
    &'a GpuAccesses,
    &'a JobPlan,
    &'a JobSeq,
    Option<&'a GpuStage>,
    Option<&'a JobOrder>,
    Option<&'a GpuLabel>,
    Option<&'a GpuOrder>,
    &'a mut JobSchedule,
);

/// Display name of a job: the `GpuLabel` or `<kernel>#<entity>`.
fn job_name(e: Entity, acc: &GpuAccesses, label: Option<&GpuLabel>) -> String {
    match label {
        Some(l) => l.0.to_string(),
        None => format!("{}#{}", acc.kind_name, e.index()),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_graph(
    settings: Res<GraphSettings>,
    mut jobs: Query<NodeQuery, Without<Paused>>,
    consumers: Query<(Entity, &GpuConsumer, Option<&GpuLabel>, Option<&GpuOrder>)>,
    registry: Res<RenderSystemRegistry>,
    mut commands: ResMut<PlannedCommands>,
    mut sys_schedule: ResMut<RenderSystemSchedule>,
    mut graph: ResMut<PrismGraph>,
    mut reported: Local<HashSet<String>>,
    mut last_input: Local<Option<Vec<GpuNode>>>,
) {
    let mut nodes = Vec::new();
    let mut job_entities = Vec::new();
    for (e, acc, plan, seq, stage, order, label, gorder, _) in &jobs {
        if !plan.valid {
            continue;
        }
        let mut n = GpuNode::new(job_name(e, acc, label), NodeKind::Dispatch)
            .scope(acc.scope)
            .seq(seq.0)
            .order(order.map_or(0, |o| o.0))
            .label(acc.kind_name);
        if let Some(l) = label {
            n = n.label(l.0.to_string());
        }
        n.stage = stage.copied();
        n.min_stage = acc.min_stage;
        n.accesses.clone_from(&acc.accesses);
        if let Some(o) = gorder {
            n.after.clone_from(&o.after);
            n.before.clone_from(&o.before);
        }
        nodes.push(n);
        job_entities.push(e);
    }
    let n_jobs = nodes.len();
    let mut sys_indices = Vec::new();
    for (i, s) in registry.systems.iter().enumerate() {
        if !s.enabled {
            continue;
        }
        let mut n = GpuNode::new(s.name.clone(), NodeKind::RenderSystem)
            .seq(s.seq)
            .order(s.order);
        n.stage = s.stage;
        n.scope = s.scope;
        n.labels.clone_from(&s.labels);
        n.accesses.clone_from(&s.accesses);
        n.after.clone_from(&s.gpu_order.after);
        n.before.clone_from(&s.gpu_order.before);
        nodes.push(n);
        sys_indices.push(i);
    }
    let n_before_cmds = nodes.len();
    for c in &commands.cmds {
        let mut n = GpuNode::new(c.name.clone(), NodeKind::Dispatch)
            .seq(c.seq)
            .order(c.order);
        n.stage = c.stage;
        n.labels.clone_from(&c.labels);
        n.accesses.clone_from(&c.accesses);
        n.after.clone_from(&c.after);
        n.before.clone_from(&c.before);
        nodes.push(n);
    }
    for (k, (e, c, label, gorder)) in consumers.iter().enumerate() {
        let name = label.map_or_else(|| format!("consumer#{}", e.index()), |l| l.0.to_string());
        let mut n = GpuNode::new(name, NodeKind::Consumer)
            .stage(c.stage)
            .seq(u64::MAX / 2 + k as u64);
        for &r in &c.reads {
            n = n.reads(r);
        }
        if let Some(o) = gorder {
            n.after.clone_from(&o.after);
            n.before.clone_from(&o.before);
        }
        nodes.push(n);
    }

    // The graph only changes when the input changes: with the same nodes (and the same settings) as
    // the previous frame, it reuses the `PrismGraph` (fixed CPU cost per frame, see
    // docs/perf/overhead.md). Commands recorded every frame change the input (new seq).
    let reuse = !settings.is_changed() && last_input.as_ref() == Some(&nodes);
    let g = if reuse {
        std::mem::take(graph.bypass_change_detection())
    } else {
        *last_input = Some(nodes.clone());
        PrismGraph::build(nodes, &settings)
    };
    for d in g.diagnostics() {
        let text = d.to_string();
        if reported.insert(text.clone()) {
            match d.severity {
                GraphSeverity::Error => error!("{text}"),
                GraphSeverity::Warning => warn!("{text}"),
            }
        }
    }

    // Job plan.
    let mut planned = HashSet::new();
    for (k, &e) in job_entities.iter().enumerate() {
        let p = g.plan(k);
        planned.insert(e);
        if let Ok((.., mut sched)) = jobs.get_mut(e) {
            sched.set_if_neq(JobSchedule {
                stage: p.stage,
                rank: p.rank,
                batch: p.batch,
                name: g.nodes()[k].name.clone(),
                scheduled: true,
            });
        }
    }
    for (e, .., mut sched) in &mut jobs {
        if !planned.contains(&e) && sched.scheduled {
            sched.scheduled = false;
        }
    }
    // System plan.
    let mut out = vec![None; registry.systems.len()];
    for (k, &i) in sys_indices.iter().enumerate() {
        let node = n_jobs + k;
        let p = g.plan(node);
        out[i] = Some((
            p.stage,
            p.rank,
            p.batch,
            g.nodes()[node].name.clone(),
            registry.systems[i].shadow_views,
        ));
    }
    sys_schedule.0 = out;
    // Command plan.
    for (k, c) in commands.cmds.iter_mut().enumerate() {
        let p = g.plan(n_before_cmds + k);
        c.schedule = Some((p.stage, p.rank, p.batch));
    }
    if reuse {
        // Put it back without marking a change.
        *graph.bypass_change_detection() = g;
    } else {
        *graph = g;
    }
}
