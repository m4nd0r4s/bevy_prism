//! Type-erased registry of the per-typed-kernel systems.
//!
//! Each `add_kernel::<K>()` used to register its own systems (`mark_changed::<K>`,
//! `plan_jobs::<K>`, `extract_jobs::<K>`, `prepare_jobs::<K>`). With the ~20 kernels of
//! `prism_std`, that added up to ~80 systems per frame, almost all with no work (kernels with no
//! jobs), and Bevy's per-system executor cost dominated Prism's fixed CPU cost
//! (`docs/perf/overhead.md`).
//!
//! Now each phase has **one** exclusive system ([`run_phase`]) that walks a registry
//! ([`KernelPhase`]) holding each kernel's already-initialized systems (`BoxedSystem`) and a
//! gate (`fn`) that decides, without touching the executor, whether the kernel has work this
//! frame. A kernel with no jobs costs one atomic load (main world) or one resource lookup (render
//! world).

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::ecs::change_detection::CheckChangeTicks;
use bevy::ecs::lifecycle::{Add, Remove};
use bevy::ecs::system::{BoxedSystem, RunSystemError};
use bevy::prelude::*;

/// Main-world phase: `mark_changed::<K>` + `plan_jobs::<K>` (`PrismComputeSystems::Plan`).
pub(crate) struct PlanPhase;
/// Render-world phase: `extract_jobs::<K>` (`ExtractSchedule`).
pub(crate) struct ExtractPhase;
/// Render-world phase: `prepare_jobs::<K>` (`PrismRenderSystems::Prepare`).
pub(crate) struct PreparePhase;

/// Number of live entities with the job component (maintained by observers in the main world and
/// also read by extraction).
#[derive(Clone, Default)]
pub(crate) struct LiveJobs(Arc<AtomicUsize>);

impl LiveJobs {
    /// Creates the counter for `C` and the observers that maintain it.
    pub(crate) fn observe<C: Component>(app: &mut App) -> Self {
        let live = Self::default();
        let (a, r) = (live.clone(), live.clone());
        // Also the count of all jobs (compute activity, `crate::activity`).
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

/// Decides whether the kernel's systems run this frame.
pub(crate) type Gate = fn(&World, &LiveJobs) -> bool;

/// Main-world gate: the kernel has jobs.
pub(crate) fn has_live_jobs(_: &World, live: &LiveJobs) -> bool {
    live.any()
}

/// The systems of one kernel in one phase.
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
        // Lazy initialization: the extraction systems need the `MainWorld`, which only
        // exists during `ExtractSchedule`.
        if !self.initialized {
            for s in &mut self.systems {
                s.initialize(world);
            }
            self.initialized = true;
        }
        for s in &mut self.systems {
            // `Skipped` = missing parameter (e.g. resource not created yet), as in the executor.
            if let Err(RunSystemError::Failed(e)) = s.run((), world) {
                error!("{}: {e}", s.name());
            }
        }
    }
}

/// Registry of one phase: the systems of each registered kernel.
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

/// Adds a kernel's systems to phase `P` of `world` (creates the registry and the tick observer
/// the first time).
pub(crate) fn register<P: Send + Sync + 'static>(world: &mut World, k: KernelSystems) {
    if !world.contains_resource::<KernelPhase<P>>() {
        world.init_resource::<KernelPhase<P>>();
        // Systems outside a schedule do not go through Bevy's `check_change_ticks`.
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

/// The single system of phase `P`: runs the systems of each kernel whose gate passes.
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
