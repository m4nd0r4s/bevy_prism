//! Quantas vezes cada job roda no frame (bead E2_RUN): [`RunEvery`], [`RunOnChange`],
//! [`RunManual`] e [`RunOnce`]. A decisão é tomada no main world (`PostUpdate`,
//! [`PrismComputeSystems::Runs`](crate::PrismComputeSystems::Runs)) e guardada no componente
//! interno [`JobRuns`]; o render world só a executa.
//!
//! - **Por frame** (`Frame`, `FixedHz`, `Fixed`): um número de execuções deste frame. Se o
//!   pipeline não está pronto, elas se perdem (são por tempo).
//! - **Por pedido** (`RunOnChange`, `RunManual`): um contador monotônico de pedidos. O render world
//!   guarda, por entidade, até que pedido já executou (o mesmo canal do `RunOnce`), então um
//!   pedido nunca roda duas vezes nem se perde com o atraso do pipelined rendering.

use bevy::asset::AssetEvent;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_graph::{GpuAccesses, GpuResource};

use crate::commands::GpuCommandQueue;
use crate::job::{Paused, RunEvery, RunManual, RunOnChange, RunOnce};
use crate::plugin::{FeedbackInner, JobFeedback, RunOnceGen};

/// Máximo de execuções por frame de `RunEvery::FixedHz`/`Fixed` e de pedidos atendidos por frame.
pub(crate) const MAX_RUNS_PER_FRAME: u32 = 16;

/// Decisão de execução de um job (componente interno, obrigatório nos jobs).
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct JobRuns {
    /// Decisão deste frame.
    pub mode: RunMode,
    /// Pedidos (`RunManual`/`RunOnChange`) feitos até agora.
    pub requested: u64,
    /// Acumulador de tempo do `FixedHz` (segundos).
    pub acc: f64,
    /// O componente do job mudou desde o último plano (marcado pelo plano de cada tipo de job).
    pub changed: bool,
}

impl Default for JobRuns {
    fn default() -> Self {
        Self {
            mode: RunMode::PerFrame(1),
            requested: 0,
            acc: 0.0,
            changed: false,
        }
    }
}

/// Modo de execução decidido no main world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunMode {
    /// `n` execuções neste frame.
    PerFrame(u32),
    /// Executar até o pedido `n` (inclusive).
    Requested(u64),
    /// `RunOnce` (geração em `RunOnceGen`).
    Once,
}

/// Execuções pedidas, como vão para o render world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtractedRuns {
    /// `n` execuções neste frame.
    PerFrame(u32),
    /// Até o pedido `n` da entidade.
    Requested(Entity, u64),
    /// `RunOnce` com a geração dada.
    Once(Entity, u64),
}

impl ExtractedRuns {
    /// Quantas execuções fazer agora.
    pub fn count(self, fb: &FeedbackInner) -> u32 {
        match self {
            ExtractedRuns::PerFrame(n) => n,
            ExtractedRuns::Once(..) => 1,
            ExtractedRuns::Requested(e, n) => {
                let done = fb.executed.get(&e).copied().unwrap_or(0);
                u32::try_from(n.saturating_sub(done))
                    .unwrap_or(u32::MAX)
                    .min(MAX_RUNS_PER_FRAME)
            }
        }
    }

    /// O que registrar no canal quando a execução for gravada.
    pub fn completion(self, count: u32) -> Option<Completion> {
        match self {
            ExtractedRuns::PerFrame(_) => None,
            ExtractedRuns::Once(e, g) => Some(Completion::Once(e, g)),
            ExtractedRuns::Requested(e, n) => (n > 0).then_some(Completion::Requested(e, count)),
        }
    }
}

/// Registro de execução (render world → canal partilhado).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Completion {
    /// `RunOnce` executado (entidade, geração).
    Once(Entity, u64),
    /// `n` pedidos atendidos.
    Requested(Entity, u32),
}

impl Completion {
    pub fn apply(self, fb: &mut FeedbackInner) {
        match self {
            Completion::Once(e, g) => {
                fb.ledger.insert(g);
                fb.ran_once.insert(e);
            }
            Completion::Requested(e, n) => {
                *fb.executed.entry(e).or_insert(0) += u64::from(n);
            }
        }
    }
}

/// Execuções a extrair para um job (`None` = não extrair neste frame).
pub(crate) fn extract_runs(
    entity: Entity,
    runs: &JobRuns,
    run_once: bool,
    generation: Option<&RunOnceGen>,
    fb: &FeedbackInner,
) -> Option<ExtractedRuns> {
    if run_once || runs.mode == RunMode::Once {
        // Sem geração ainda (observer não aplicado): espera o próximo frame.
        let g = generation?;
        if fb.ledger.contains(&g.0) {
            return None;
        }
        return Some(ExtractedRuns::Once(entity, g.0));
    }
    Some(match runs.mode {
        RunMode::PerFrame(n) => ExtractedRuns::PerFrame(n),
        RunMode::Requested(n) => ExtractedRuns::Requested(entity, n),
        RunMode::Once => unreachable!(),
    })
}

/// Quantas vezes o `FixedMain` rodou neste frame.
#[derive(Resource, Default, Debug)]
pub(crate) struct FixedRunsThisFrame(pub u32);

/// Recursos modificados na CPU neste frame (`AssetEvent::Modified`).
#[derive(Resource, Default, Debug)]
pub(crate) struct ChangedAssets(pub HashSet<GpuResource>);

fn reset_fixed_runs(mut f: ResMut<FixedRunsThisFrame>) {
    f.0 = 0;
}

fn count_fixed_run(mut f: ResMut<FixedRunsThisFrame>) {
    f.0 += 1;
}

pub(crate) fn collect_changed_assets(
    mut buffers: MessageReader<AssetEvent<ShaderBuffer>>,
    mut images: MessageReader<AssetEvent<Image>>,
    mut out: ResMut<ChangedAssets>,
) {
    out.0.clear();
    for ev in buffers.read() {
        if let AssetEvent::Modified { id } = ev {
            out.0.insert(GpuResource::Buffer(*id));
        }
    }
    for ev in images.read() {
        if let AssetEvent::Modified { id } = ev {
            out.0.insert(GpuResource::Image(*id));
        }
    }
}

type RunQuery<'a> = (
    Entity,
    &'a mut JobRuns,
    Option<&'a GpuAccesses>,
    Option<&'a RunEvery>,
    Has<RunOnce>,
    Has<RunManual>,
    Has<RunOnChange>,
);

/// Decide as execuções de cada job neste frame.
pub(crate) fn decide_runs(
    time: Res<Time>,
    fixed: Res<FixedRunsThisFrame>,
    changed: Res<ChangedAssets>,
    feedback: Res<JobFeedback>,
    mut queue: ResMut<GpuCommandQueue>,
    mut jobs: Query<RunQuery, Without<Paused>>,
    mut warned: Local<HashSet<Entity>>,
) {
    for e in std::mem::take(&mut queue.triggers) {
        match jobs.get_mut(e) {
            Ok((_, mut runs, .., true, _)) => runs.requested += 1,
            Ok(_) => {
                if warned.insert(e) {
                    warn!(
                        "GpuCommands::trigger({e}): o job não tem RunManual; o disparo foi \
                         ignorado"
                    );
                }
            }
            // Pausado ou não é um job: o disparo se perde.
            Err(_) => debug!("GpuCommands::trigger({e}): entidade não é um job ativo"),
        }
    }
    let executed = {
        let fb = feedback.lock();
        fb.executed.clone()
    };
    let dt = f64::from(time.delta_secs());
    for (e, mut runs, accesses, every, once, manual, on_change) in &mut jobs {
        let runs = &mut *runs;
        let changed_now = std::mem::take(&mut runs.changed);
        let mode = if once {
            RunMode::Once
        } else if manual {
            RunMode::Requested(runs.requested)
        } else if on_change {
            let assets =
                accesses.is_some_and(|a| a.accesses.iter().any(|(r, _)| changed.0.contains(r)));
            let done = executed.get(&e).copied().unwrap_or(0);
            // Coalesce: só um pedido pendente por vez.
            if (changed_now || assets) && runs.requested <= done {
                runs.requested = done + 1;
            }
            RunMode::Requested(runs.requested)
        } else {
            match every.copied().unwrap_or_default() {
                RunEvery::Frame => RunMode::PerFrame(1),
                RunEvery::Fixed => RunMode::PerFrame(fixed.0.min(MAX_RUNS_PER_FRAME)),
                RunEvery::FixedHz(hz) => {
                    let hz = f64::from(hz.max(0.0));
                    if hz == 0.0 {
                        RunMode::PerFrame(0)
                    } else {
                        runs.acc += dt;
                        let n = (runs.acc * hz).floor();
                        let n = n.min(f64::from(MAX_RUNS_PER_FRAME));
                        runs.acc = (runs.acc - n / hz).clamp(0.0, 1.0 / hz);
                        RunMode::PerFrame(n as u32)
                    }
                }
            }
        };
        if runs.mode != mode {
            runs.mode = mode;
        }
    }
}

/// Esquece o registro de execuções de jobs despawnados.
fn forget_job(ev: On<Remove<JobRuns>>, feedback: Res<JobFeedback>) {
    feedback.lock().executed.remove(&ev.entity);
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<FixedRunsThisFrame>()
        .init_resource::<ChangedAssets>()
        .add_systems(
            First,
            reset_fixed_runs.run_if(crate::activity::compute_active),
        )
        .add_systems(
            FixedFirst,
            count_fixed_run.run_if(crate::activity::compute_active),
        )
        .add_observer(forget_job);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_counts_and_completion() {
        let mut fb = FeedbackInner::default();
        let e = Entity::from_raw_u32(7).unwrap();
        let r = ExtractedRuns::Requested(e, 3);
        assert_eq!(r.count(&fb), 3);
        r.completion(3).unwrap().apply(&mut fb);
        assert_eq!(r.count(&fb), 0);
        assert_eq!(ExtractedRuns::Requested(e, 5).count(&fb), 2);
        assert_eq!(ExtractedRuns::Requested(e, 0).completion(0), None);
        let o = ExtractedRuns::Once(e, 9);
        o.completion(1).unwrap().apply(&mut fb);
        assert!(fb.ledger.contains(&9) && fb.ran_once.contains(&e));
    }

    #[test]
    fn extract_once_respects_ledger() {
        let mut fb = FeedbackInner::default();
        let e = Entity::from_raw_u32(1).unwrap();
        let runs = JobRuns::default();
        assert_eq!(extract_runs(e, &runs, true, None, &fb), None);
        let g = RunOnceGen(4);
        assert_eq!(
            extract_runs(e, &runs, true, Some(&g), &fb),
            Some(ExtractedRuns::Once(e, 4))
        );
        fb.ledger.insert(4);
        assert_eq!(extract_runs(e, &runs, true, Some(&g), &fb), None);
        assert_eq!(
            extract_runs(e, &runs, false, None, &fb),
            Some(ExtractedRuns::PerFrame(1))
        );
    }
}
