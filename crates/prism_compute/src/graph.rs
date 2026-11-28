//! Main world: monta o [`PrismGraph`] do frame a partir dos jobs válidos, dos consumidores
//! ([`GpuConsumer`]) e dos sistemas `add_prism_render_system`, e grava o plano de cada nó
//! (estágio, posição, lote) para a extração.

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

/// Plano de um job no grafo do frame (estágio, posição global, lote) e o nome exibido (o mesmo
/// do [`PrismTimings`](crate::PrismTimings) e do label `prism_kernel_*`). Só leitura: o
/// `prism_compute` reescreve todo frame (o inspector lê daqui).
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct JobSchedule {
    /// Estágio (explícito ou inferido).
    pub stage: GpuStage,
    /// Posição na ordem global de execução.
    pub rank: u32,
    /// Lote (compute pass) dentro do estágio.
    pub batch: u32,
    /// Nome exibido: o `GpuLabel` ou `<kernel>#<entidade>`.
    pub name: String,
    /// O nó entrou no grafo deste frame (um job pausado ou inválido fica com `false`).
    pub scheduled: bool,
}

/// Plano dos sistemas de render do usuário (índice = ordem de registro), extraído para o
/// render world.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct RenderSystemSchedule(pub Vec<Option<PlannedSystem>>);

/// Plano de um sistema de render: `(estágio, rank, lote, nome, roda nas views de sombra)`.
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

/// Nome exibido de um job: o `GpuLabel` ou `<kernel>#<entidade>`.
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

    // O grafo só muda quando a entrada muda: com os mesmos nós (e as mesmas configurações) do
    // frame anterior, reaproveita o `PrismGraph` (custo fixo de CPU por frame, ver
    // docs/perf/overhead.md). Comandos gravados todo frame mudam a entrada (seq novo).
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

    // Plano dos jobs.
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
    // Plano dos sistemas.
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
    // Plano dos comandos.
    for (k, c) in commands.cmds.iter_mut().enumerate() {
        let p = g.plan(n_before_cmds + k);
        c.schedule = Some((p.stage, p.rank, p.batch));
    }
    if reuse {
        // Devolve sem marcar mudança.
        *graph.bypass_change_detection() = g;
    } else {
        *graph = g;
    }
}
