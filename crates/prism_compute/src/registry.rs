//! Registro apagado dos sistemas por kernel tipado.
//!
//! Cada `add_kernel::<K>()` registrava os próprios sistemas (`mark_changed::<K>`,
//! `plan_jobs::<K>`, `extract_jobs::<K>`, `prepare_jobs::<K>`). Com os ~20 kernels do
//! `prism_std`, isso somava ~80 sistemas por frame, quase todos sem trabalho (kernels sem jobs), e
//! o custo do executor do Bevy por sistema dominava o custo fixo de CPU do Prism
//! (`docs/perf/overhead.md`).
//!
//! Agora cada fase tem **um** sistema exclusivo ([`run_phase`]) que percorre um registro
//! ([`KernelPhase`]) com os sistemas de cada kernel já inicializados (`BoxedSystem`) e um
//! portão (`fn`) que decide, sem tocar no executor, se o kernel tem trabalho neste frame. Um
//! kernel sem jobs custa uma leitura atômica (main world) ou a busca de um recurso (render world).

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::ecs::change_detection::CheckChangeTicks;
use bevy::ecs::lifecycle::{Add, Remove};
use bevy::ecs::system::{BoxedSystem, RunSystemError};
use bevy::prelude::*;

/// Fase do main world: `mark_changed::<K>` + `plan_jobs::<K>` (`PrismComputeSystems::Plan`).
pub(crate) struct PlanPhase;
/// Fase do render world: `extract_jobs::<K>` (`ExtractSchedule`).
pub(crate) struct ExtractPhase;
/// Fase do render world: `prepare_jobs::<K>` (`PrismRenderSystems::Prepare`).
pub(crate) struct PreparePhase;

/// Número de entidades vivas com o componente do job (mantido por observers no main world e lido
/// também pela extração).
#[derive(Clone, Default)]
pub(crate) struct LiveJobs(Arc<AtomicUsize>);

impl LiveJobs {
    /// Cria o contador de `C` e os observers que o mantêm.
    pub(crate) fn observe<C: Component>(app: &mut App) -> Self {
        let live = Self::default();
        let (a, r) = (live.clone(), live.clone());
        // Também a contagem de todos os jobs (atividade do compute, `crate::activity`).
        let total = app
            .world_mut()
            .get_resource_or_init::<crate::activity::ComputeActivity>()
            .clone();
        let total_r = total.clone();
        app.add_observer(move |_: On<Add<C>>| {
            a.0.fetch_add(1, Ordering::Relaxed);
            total.job_added();
        })
        .add_observer(move |_: On<Remove<C>>| {
            r.0.fetch_sub(1, Ordering::Relaxed);
            total_r.job_removed();
        });
        live
    }

    pub(crate) fn any(&self) -> bool {
        self.0.load(Ordering::Relaxed) > 0
    }
}

/// Decide se os sistemas do kernel rodam neste frame.
pub(crate) type Gate = fn(&World, &LiveJobs) -> bool;

/// Portão do main world: o kernel tem jobs.
pub(crate) fn has_live_jobs(_: &World, live: &LiveJobs) -> bool {
    live.any()
}

/// Os sistemas de um kernel numa fase.
pub(crate) struct KernelSystems {
    live: LiveJobs,
    gate: Gate,
    systems: Vec<BoxedSystem>,
    initialized: bool,
}

impl KernelSystems {
    pub(crate) fn new(live: LiveJobs, gate: Gate, systems: Vec<BoxedSystem>) -> Self {
        Self {
            live,
            gate,
            systems,
            initialized: false,
        }
    }

    fn run(&mut self, world: &mut World) {
        if !(self.gate)(world, &self.live) {
            return;
        }
        // Inicialização preguiçosa: os sistemas de extração precisam do `MainWorld`, que só
        // existe durante o `ExtractSchedule`.
        if !self.initialized {
            for s in &mut self.systems {
                s.initialize(world);
            }
            self.initialized = true;
        }
        for s in &mut self.systems {
            // `Skipped` = parâmetro ausente (ex.: recurso ainda não criado), como no executor.
            if let Err(RunSystemError::Failed(e)) = s.run((), world) {
                error!("{}: {e}", s.name());
            }
        }
    }
}

/// Registro de uma fase: os sistemas de cada kernel registrado.
#[derive(Resource)]
pub(crate) struct KernelPhase<P> {
    kernels: Vec<KernelSystems>,
    _m: PhantomData<fn() -> P>,
}

impl<P> Default for KernelPhase<P> {
    fn default() -> Self {
        Self {
            kernels: Vec::new(),
            _m: PhantomData,
        }
    }
}

/// Acrescenta os sistemas de um kernel à fase `P` do `world` (cria o registro e o observer de
/// ticks na primeira vez).
pub(crate) fn register<P: Send + Sync + 'static>(world: &mut World, k: KernelSystems) {
    if !world.contains_resource::<KernelPhase<P>>() {
        world.init_resource::<KernelPhase<P>>();
        // Os sistemas fora de um schedule não passam pelo `check_change_ticks` do Bevy.
        world.add_observer(|c: On<CheckChangeTicks>, mut reg: ResMut<KernelPhase<P>>| {
            let c = *c;
            for k in &mut reg.bypass_change_detection().kernels {
                for s in &mut k.systems {
                    s.check_change_tick(c);
                }
            }
        });
    }
    world
        .resource_mut::<KernelPhase<P>>()
        .bypass_change_detection()
        .kernels
        .push(k);
}

/// Sistema único da fase `P`: roda os sistemas de cada kernel cujo portão passa.
pub(crate) fn run_phase<P: Send + Sync + 'static>(world: &mut World) {
    let mut kernels = match world.get_resource_mut::<KernelPhase<P>>() {
        Some(mut reg) if !reg.kernels.is_empty() => {
            std::mem::take(&mut reg.bypass_change_detection().kernels)
        }
        _ => return,
    };
    for k in &mut kernels {
        k.run(world);
    }
    let mut reg = world.resource_mut::<KernelPhase<P>>();
    let reg = reg.bypass_change_detection();
    kernels.append(&mut reg.kernels);
    reg.kernels = kernels;
}
