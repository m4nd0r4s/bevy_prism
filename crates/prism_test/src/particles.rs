//! [`ParticleSim`]: a headless harness to run one particle module (or emitter) for N fixed
//! steps and read the particles back, for unit-testing the `spawn()` and `update()` of your own
//! [`ParticleModule`]s (`docs/vfx-particles-proposal.md` §4.3,
//! `docs/guide/vfx.md` "Testing a module").
//!
//! The sim plays the **owner** of one instance of the module's emitter type, the way
//! `VfxPlayer` does: every step it tells the arena the instance's clock and
//! step, runs one frame of the headless app and checks that the arena processed it (a frame in
//! which the shaders were still compiling is repeated, so the number of steps the particles saw is
//! exactly the number you asked for). The clock is `step * dt` with `dt` fixed (default 1/60 s), so
//! the same seed and the same steps give the same **set** of particles, bit for bit, on the same
//! adapter. The slot a particle lands in is not stable (free slots are handed out by atomics), so
//! compare particles in a canonical order of your own, not by index.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::{Spawn, prelude::*};
//! use prism_test::{GpuTestContext, ParticleSim, prism_test};
//!
//! #[derive(ParticleModule, Asset, TypePath, Clone)]
//! #[particles(shader = "vfx/embers.wesl", capacity = 4096)]
//! struct Embers { #[param] rise: f32 }
//!
//! #[prism_test]
//! fn embers_rise_and_die(gpu: &mut GpuTestContext) {
//!     let mut sim = ParticleSim::new(gpu, Embers { rise: 2.0 })
//!         .seed(42)
//!         .spawn(Spawn::burst(1000))
//!         .max_lifetime(1.5);
//!     sim.run_seconds(0.5);                              // 30 fixed 1/60 s steps, headless
//!     let ps = sim.read();                               // every live particle, as the layout
//!     assert_eq!(ps.len(), 1000);
//!     assert!(ps.iter().all(|p| p.vel.y > 0.0));
//!     sim.run_seconds(2.0);
//!     assert_eq!(sim.stats().alive, 0);
//! }
//! ```
//!
//! Reading pauses the instance for the readback frames (nothing is simulated; the arena's frame
//! counter, which seeds the hashes of `update()`, still advances), so two runs match when they read
//! at the same steps.

use std::marker::PhantomData;
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::types::ParticleCore;
use prism_particles::{
    Emitter, EmitterType, InstanceId, InstanceInput, ParticleLayout, ParticleModule,
    ParticleModuleAppExt, ParticleTypes, PrismParticlesPlugin, Spawn,
};

use crate::GpuTestContext;

/// The emitter type of the sim (one per test app).
static SIM: EmitterType = EmitterType::new("particle_sim");

/// Frames a single step may wait for the arena (shaders compiling) before the sim gives up.
const STEP_FRAMES: u32 = 3000;

/// What [`ParticleSim::stats`] reports.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SimStats {
    /// Live particles (`life > 0`), counted from the particle buffer.
    pub alive: u32,
    /// Particles the spawners and [`ParticleSim::emit_now`] asked for since the start.
    pub spawned: u64,
    /// Fixed steps run.
    pub steps: u32,
    /// The clock, in seconds (`steps * dt`).
    pub time: f32,
}

/// A headless run of one module's emitter. See the [module](self).
pub struct ParticleSim<'g, M: ParticleModule> {
    gpu: &'g mut GpuTestContext,
    module: Handle<M>,
    emitter: Emitter,
    dt: f32,
    seed: u32,
    transform: Mat4,
    params: [Vec4; 4],
    extra: u32,
    started: Option<InstanceId>,
    steps: u32,
    _m: PhantomData<fn() -> M>,
}

impl<'g, M: ParticleModule> ParticleSim<'g, M> {
    /// A sim of `module`, with the emitter's defaults (the module's capacity, no spawner: add one
    /// with [`spawn`](Self::spawn)). Adds the Prism plugins the arena needs to the context's app
    /// (the ones already there are kept) and registers the module.
    ///
    /// The module's shader is loaded from the `assets/` folder of the crate under test, like any
    /// `prism_test` shader.
    pub fn new(gpu: &'g mut GpuTestContext, module: M) -> Self {
        {
            let app = gpu.app();
            if !app.is_plugin_added::<prism_std::PrismStdPlugin>() {
                app.add_plugins(prism_std::PrismStdPlugin);
            }
            if !app.is_plugin_added::<prism_instances::PrismInstancesPlugin>() {
                app.add_plugins(prism_instances::PrismInstancesPlugin);
            }
            if !app.is_plugin_added::<prism_material::PrismMaterialPlugin>() {
                app.add_plugins(prism_material::PrismMaterialPlugin);
            }
            if !app.is_plugin_added::<PrismParticlesPlugin>() {
                app.add_plugins(PrismParticlesPlugin);
            }
            app.add_particle_module::<M>();
        }
        gpu.set_frame_budget(STEP_FRAMES);
        let handle = gpu.world_mut().resource_mut::<Assets<M>>().add(module);
        let emitter = Emitter::new(handle.clone()).with_stats();
        Self {
            gpu,
            module: handle,
            emitter,
            dt: 1.0 / 60.0,
            seed: 0,
            transform: Mat4::IDENTITY,
            params: [Vec4::ZERO; 4],
            extra: 0,
            started: None,
            steps: 0,
            _m: PhantomData,
        }
    }

    fn not_started(&self, what: &str) {
        assert!(
            self.started.is_none(),
            "ParticleSim::{what} configures the emitter: call it before the first step"
        );
    }

    /// The instance's seed (what `spawn()`'s `in.seed` and the hashes derive from).
    pub fn seed(mut self, seed: u32) -> Self {
        self.not_started("seed");
        self.seed = seed;
        self
    }

    /// The fixed step in Hz (default 60).
    pub fn hz(mut self, hz: f32) -> Self {
        self.not_started("hz");
        self.dt = 1.0 / hz.max(1.0);
        self
    }

    /// Adds a spawner to the emitter (`Spawn::burst(1000)`, `Spawn::rate(200.0)`, ..).
    pub fn spawn(mut self, spawn: Spawn) -> Self {
        self.not_started("spawn");
        self.emitter = self.emitter.spawn(spawn);
        self
    }

    /// The emitter's slice capacity, in particles.
    pub fn capacity(mut self, particles: u32) -> Self {
        self.not_started("capacity");
        self.emitter = self.emitter.capacity(particles);
        self
    }

    /// The longest life of a particle (a hint the arena uses for bounds and the end of an effect).
    pub fn max_lifetime(mut self, seconds: f32) -> Self {
        self.not_started("max_lifetime");
        self.emitter = self.emitter.max_lifetime(seconds);
        self
    }

    /// Anything else of the emitter: `sim.emitter_with(|e| e.collision(..).bounds(Bounds::None))`.
    pub fn emitter_with(mut self, f: impl FnOnce(Emitter) -> Emitter) -> Self {
        self.not_started("emitter_with");
        self.emitter = f(self.emitter);
        self
    }

    /// Where the instance is (its `world_from_local`, what `spawn()` sees as the origin).
    pub fn at(mut self, position: Vec3) -> Self {
        self.transform = Mat4::from_translation(position);
        self
    }

    /// The instance's four `vec4` parameters (`in.instance.params`).
    pub fn params(mut self, params: [Vec4; 4]) -> Self {
        self.params = params;
        self
    }

    /// Edits the module asset between steps (a live edit: a parameter, a curve).
    pub fn edit(&mut self, f: impl FnOnce(&mut M)) -> &mut Self {
        let mut assets = self.gpu.world_mut().resource_mut::<Assets<M>>();
        if let Some(mut m) = assets.get_mut(&self.module) {
            f(&mut m);
        }
        self
    }

    /// Asks for `count` extra spawns on top of the spawners, in the next step.
    pub fn emit_now(&mut self, count: u32) -> &mut Self {
        self.extra += count;
        self
    }

    /// The fixed step, in seconds.
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// Steps run so far.
    pub fn step_count(&self) -> u32 {
        self.steps
    }

    /// The clock: `steps * dt`.
    pub fn time(&self) -> f32 {
        self.steps as f32 * self.dt
    }

    fn input(&self, paused: bool, extra: u32) -> InstanceInput {
        InstanceInput {
            world_from_local: self.transform,
            time: self.time() + if paused { 0.0 } else { self.dt },
            dt: self.dt,
            paused,
            spawning: true,
            visible: true,
            params: self.params,
            seed: self.seed,
            extra_spawns: extra,
            ..default()
        }
    }

    fn start(&mut self) -> InstanceId {
        if let Some(id) = self.started {
            return id;
        }
        let dt = Duration::from_secs_f32(self.dt);
        self.gpu
            .app()
            .insert_resource(TimeUpdateStrategy::ManualDuration(dt));
        self.gpu
            .world_mut()
            .resource_mut::<ParticleTypes>()
            .define(&SIM, self.emitter.clone())
            .unwrap_or_else(|e| panic!("ParticleSim: the emitter does not define: {e}"));
        self.gpu
            .update_until("the sim's arena", STEP_FRAMES, |w: &mut World| {
                w.resource::<ParticleTypes>().buffers(&SIM).is_some()
            });
        let first = self.input(true, 0);
        let id = self
            .gpu
            .world_mut()
            .resource_mut::<ParticleTypes>()
            .start(&SIM, first)
            .unwrap_or_else(|e| panic!("ParticleSim: the instance did not start: {e:?}"));
        self.started = Some(id);
        id
    }

    fn processed(&self, id: InstanceId) -> u32 {
        self.gpu
            .world()
            .resource::<ParticleTypes>()
            .report(id)
            .map_or(0, |r| r.steps)
    }

    /// Runs `n` fixed steps.
    pub fn steps(&mut self, n: u32) -> &mut Self {
        let id = self.start();
        for _ in 0..n {
            let extra = std::mem::take(&mut self.extra);
            let before = self.processed(id);
            let mut waited = 0;
            // The same input is fed until the arena processes a frame with it (shaders compiling
            // and a still-queued earlier frame make it skip), so a step is never lost or doubled.
            loop {
                let input = self.input(false, extra);
                self.gpu
                    .world_mut()
                    .resource_mut::<ParticleTypes>()
                    .set_input(id, input);
                self.gpu.update();
                if self.processed(id) > before {
                    break;
                }
                waited += 1;
                assert!(
                    waited < STEP_FRAMES,
                    "ParticleSim: the arena did not process step {} in {STEP_FRAMES} frames (see the \
                     log for a shader error)",
                    self.steps + 1
                );
            }
            self.steps += 1;
        }
        self
    }

    /// Runs one fixed step.
    pub fn step(&mut self) -> &mut Self {
        self.steps(1)
    }

    /// Runs `seconds` of fixed steps (`round(seconds / dt)` of them).
    pub fn run_seconds(&mut self, seconds: f32) -> &mut Self {
        self.steps((seconds / self.dt).round().max(0.0) as u32)
    }

    /// Pauses the instance and reads the hot and cold buffers of every slot.
    fn snapshot(&mut self) -> (Vec<ParticleCore>, Vec<<M::Layout as ParticleLayout>::Cold>) {
        let id = self.start();
        let paused = self.input(true, 0);
        self.gpu
            .world_mut()
            .resource_mut::<ParticleTypes>()
            .set_input(id, paused);
        // The frame that applies the pause, then the readbacks (which run frames of their own).
        self.gpu.update_n(2);
        let b = self
            .gpu
            .world()
            .resource::<ParticleTypes>()
            .buffers(&SIM)
            .expect("the sim's arena")
            .clone();
        let hot = self.gpu.read(b.particles());
        let cold = self.gpu.read(&b.looks_as::<M::Layout>());
        (hot, cold)
    }

    /// Every live particle as the module's layout, in slot order.
    pub fn read(&mut self) -> Vec<M::Layout> {
        self.read_slots().into_iter().map(|(_, p)| p).collect()
    }

    /// Every live particle as the module's layout, in a **canonical order** (by position,
    /// velocity, age and lifetime, then the rest of the layout's bytes): the order does not depend
    /// on which slot a particle landed in, so two runs compare with `==`.
    pub fn read_canonical(&mut self) -> Vec<M::Layout> {
        let (hot, cold) = self.snapshot();
        let mut keyed: Vec<(Vec<u32>, M::Layout)> = hot
            .iter()
            .zip(&cold)
            .filter(|(h, _)| h.life > 0.0)
            .map(|(h, c)| {
                (
                    crate::vfx_sim::canonical_key(h, bytemuck::bytes_of(c)),
                    M::Layout::from_gpu(h, c),
                )
            })
            .collect();
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        keyed.into_iter().map(|(_, p)| p).collect()
    }

    /// Every live particle with its slot index in the arena.
    pub fn read_slots(&mut self) -> Vec<(u32, M::Layout)> {
        let (hot, cold) = self.snapshot();
        hot.iter()
            .zip(&cold)
            .enumerate()
            .filter(|(_, (h, _))| h.life > 0.0)
            .map(|(i, (h, c))| (i as u32, M::Layout::from_gpu(h, c)))
            .collect()
    }

    /// Live particles, spawns and steps so far.
    pub fn stats(&mut self) -> SimStats {
        let (hot, _) = self.snapshot();
        let id = self.start();
        let spawned = self
            .gpu
            .world()
            .resource::<ParticleTypes>()
            .report(id)
            .map_or(0, |r| r.spawned_total);
        SimStats {
            alive: hot.iter().filter(|h| h.life > 0.0).count() as u32,
            spawned,
            steps: self.steps,
            time: self.time(),
        }
    }

    /// The test context, for anything else (reading other buffers, adding systems).
    pub fn gpu(&mut self) -> &mut GpuTestContext {
        self.gpu
    }
}
