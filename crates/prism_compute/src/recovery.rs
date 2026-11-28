//! Ganchos de robustez do compute (Fase 2, leva 1 — ver `prism_gpu::recovery` e
//! `prism_gpu::capabilities`):
//!
//! - [`RerunOnRecovery`]: um job `RunOnce` já executado (que virou `Paused`) roda de novo depois de
//!   um recover do device (`GpuStateLost`), porque os buffers só-GPU que ele preencheu voltam
//!   zerados.
//! - `ComputeDisabled` (política `ComputeFallback::Disable`): pausa todos os jobs.
//! - [`init_kernel_render_resources`]: inicializa os recursos de render de um kernel registrado
//!   **depois** do `RenderStartup` (usado pelo `prism_test`, que registra kernels sob demanda).

use bevy::prelude::*;
use prism_bevy_compat::schedule::RenderApp;
use prism_gpu::{ComputeDisabled, GpuErrorLog, GpuStateLost};
use prism_graph::GpuAccesses;

use crate::job::{JobStatus, Paused, RunOnce};
use crate::kernel::Kernel;
use crate::plugin::PrismComputeSystems;
use crate::render::KernelPipelines;

/// Marca um job `RunOnce` para rodar de novo depois de um recover do device (`docs/proposal.md`
/// §6.4: `rerun_on_recovery`).
///
/// Quando chega um `GpuStateLost`, todo job com este componente que já rodou (está `Paused` sem
/// `RunOnce`) é re-armado: `Paused` sai e `RunOnce` entra. Use em jobs que inicializam buffers
/// só-GPU (`keep_cpu_copy = false`), que o recover devolve zerados.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_compute::RerunOnRecovery;
/// # #[derive(prism_compute::Kernel, Clone)]
/// # #[kernel(shader = "seed.wesl")]
/// # struct Seed { #[storage(write)] data: prism_gpu::GpuBuffer<u32> }
/// fn spawn_seed(mut commands: Commands, seed: Seed) {
///     commands.spawn((seed, Dispatch::threads(1024), RunOnce, RerunOnRecovery));
/// }
/// ```
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct RerunOnRecovery;

/// Jobs `RerunOnRecovery` que já rodaram (`RunOnce` consumido → `Paused`).
type RanRerunnable = (With<RerunOnRecovery>, With<Paused>, Without<RunOnce>);

/// Re-arma os jobs `RerunOnRecovery` já executados.
fn rerun_after_recovery(
    mut lost: MessageReader<GpuStateLost>,
    jobs: Query<Entity, RanRerunnable>,
    mut commands: Commands,
) {
    if lost.read().count() == 0 {
        return;
    }
    for e in &jobs {
        commands.entity(e).remove::<Paused>().insert(RunOnce);
    }
}

/// Marca os jobs pausados pela política de fallback (para não despausar os do usuário).
#[derive(Component)]
struct PausedByFallback;

/// `ComputeDisabled` presente → pausa todos os jobs; ausente → despausa os que pausou.
fn apply_compute_disabled(
    disabled: Option<Res<ComputeDisabled>>,
    active: Query<Entity, (With<JobStatus>, Without<Paused>)>,
    paused: Query<Entity, With<PausedByFallback>>,
    mut commands: Commands,
) {
    match disabled {
        Some(d) => {
            for e in &active {
                commands.entity(e).insert((
                    Paused,
                    PausedByFallback,
                    JobStatus::Error(format!("compute desligado: {}", d.reason)),
                ));
            }
        }
        None => {
            for e in &paused {
                commands
                    .entity(e)
                    .remove::<(Paused, PausedByFallback)>()
                    .insert(JobStatus::Pending);
            }
        }
    }
}

/// Job em **quarentena** (`docs/phase-4-design.md` §4.6): um erro de validação da GPU foi
/// atribuído ao pipeline dele (`prism_kernel_<nome>`) com a [`GpuErrorQuarantine`] ligada. O job
/// fica `Paused` com `JobStatus::Error("quarentena: ..")` até alguém tirar este componente e o
/// `Paused` (o inspector faz isso no "Resume").
///
/// [`GpuErrorQuarantine`]: prism_gpu::GpuErrorQuarantine
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Quarantined(pub String);

/// Põe em quarentena os jobs dos erros novos do [`GpuErrorLog`] marcados como `quarantined`.
fn quarantine_jobs(
    log: Option<Res<GpuErrorLog>>,
    jobs: Query<(Entity, &GpuAccesses, Option<&crate::graph::JobSchedule>), Without<Quarantined>>,
    mut seen: Local<u64>,
    mut commands: Commands,
) {
    let Some(log) = log else { return };
    if log.total == *seen {
        return;
    }
    let new = (log.total - *seen).min(log.entries.len() as u64) as usize;
    *seen = log.total;
    for rec in &log.entries[log.entries.len() - new..] {
        let Some(owner) = rec.owner.as_deref().filter(|_| rec.quarantined) else {
            continue;
        };
        // `prism_kernel_<tipo>`: todos os jobs do kernel; `prism_job_<nome>`: o job do nó.
        let (kind, job) = match (
            owner.strip_prefix("prism_kernel_"),
            owner.strip_prefix("prism_job_"),
        ) {
            (Some(k), _) => (Some(k), None),
            (_, Some(j)) => (None, Some(j)),
            _ => continue,
        };
        for (e, acc, schedule) in &jobs {
            let hit = kind.is_some_and(|k| acc.kind_name == k)
                || job.is_some_and(|j| schedule.is_some_and(|s| s.name == j));
            if hit {
                let name = owner;
                let why = format!("quarentena: {:?} na GPU: {}", rec.ty, rec.description);
                warn!("prism: job {e} (`{name}`) em quarentena");
                commands.entity(e).insert((
                    Paused,
                    Quarantined(why.clone()),
                    JobStatus::Error(why),
                ));
            }
        }
    }
}

/// Inicializa no render world os recursos do kernel `K` que normalmente nascem no
/// `RenderStartup` (pipelines e cache de bind groups). Necessário só quando `add_kernel::<K>()`
/// é chamado depois de o app ter começado a rodar (o `RenderStartup` já passou); idempotente.
#[doc(hidden)]
pub fn init_kernel_render_resources<K: Kernel>(app: &mut App) {
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        let world = render_app.world_mut();
        if !world.contains_resource::<KernelPipelines<K>>() {
            let res = KernelPipelines::<K>::from_world(world);
            world.insert_resource(res);
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (rerun_after_recovery, apply_compute_disabled)
            .after(PrismComputeSystems::ApplyFeedback)
            .run_if(crate::activity::compute_active),
    )
    .add_systems(
        PreUpdate,
        quarantine_jobs.after(PrismComputeSystems::ApplyFeedback),
    );
}
