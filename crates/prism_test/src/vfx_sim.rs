//! [`VfxSim`]: a headless harness to play a whole [`Vfx`] or [`EmitterSet`] (sub-emitters, bursts
//! over a duration, tracks, typed events, parameters) for N fixed steps and read the particles
//! back: [`ParticleSim`](crate::ParticleSim) for more than one module's emitter
//! (`docs/vfx-particles-proposal.md` §4.3, `docs/guide/vfx.md` "Testing a module").
//!
//! The sim plays one [`VfxPlayer`] the way a game does, one app frame per step with the clock fixed
//! at `dt` (default 1/60 s). What makes a step exact is the **warm-up**: the player starts paused
//! and the sim feeds frames until every emitter instance it owns has been processed by its arena
//! (the first frames of a type are skipped while its shaders compile, and a skipped frame is a lost
//! step), and only then lets the clock run. So the same seed and the same steps give the same
//! **set** of particles, bit for bit, on the same adapter: the slot a particle lands in is not
//! stable (free slots are handed out by atomics), so [`read`](VfxSim::read) returns them in a
//! **canonical order** (by their values), and two runs compare with `==`.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_vfx::prelude::*;
//! use prism_vfx::Spawn;
//! use prism_test::{GpuTestContext, VfxSim, prism_test};
//!
//! #[derive(ParticleModule, Asset, TypePath, Clone, Default)]
//! #[particles(shader = "vfx/embers.wesl", capacity = 256)]
//! struct Embers { #[param] rise: f32 }
//!
//! #[prism_test]
//! fn a_burst_and_its_light(gpu: &mut GpuTestContext) {
//!     let mut sim = VfxSim::new(gpu, |app| {
//!         app.add_vfx_module_data::<Embers>();
//!     });
//!     let module = sim.add_asset(Embers { rise: 2.0 });
//!     let vfx = sim.add_vfx(
//!         Vfx::new()
//!             .duration(2.0)
//!             .emitter("core", Emitter::new(module).capacity(256).spawn(Spawn::burst(100)).max_lifetime(3.0))
//!             .track(EventTrack::new("Boom").at(0.5)),
//!     );
//!     sim.collect::<VfxEvent>();
//!     sim.play(VfxPlayer::new(vfx).with_seed(7));
//!     sim.run_seconds(1.0);
//!     assert_eq!(sim.read::<Embers>().len(), 100);
//!     assert_eq!(sim.messages::<VfxEvent>().len(), 1);
//! }
//! ```
//!
//! Reading pauses the player for the readback frames (nothing is simulated; the arena's frame
//! counter, which seeds the hashes of `update()`, still advances), so two runs match when they read
//! at the same steps.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_particles::types::ParticleCore;
use prism_particles::{ParticleLayout, ParticleModule, ParticleTypes};
use prism_vfx::{EmitterSet, PrismVfxPlugin, Vfx, VfxPlayer, player_instances};

use crate::GpuTestContext;

/// Frames a single step (or the warm-up) may wait for the arenas before the sim gives up.
const STEP_FRAMES: u32 = 3000;

/// The hot and cold buffers of one type.
type Snapshot<M> = (
    Vec<ParticleCore>,
    Vec<<<M as ParticleModule>::Layout as ParticleLayout>::Cold>,
);

/// The messages of one type a sim collects.
#[derive(Resource)]
struct Collected<T>(Vec<T>);

impl<T> Default for Collected<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

/// A headless run of one [`VfxPlayer`]. See the [module](self).
pub struct VfxSim<'g> {
    gpu: &'g mut GpuTestContext,
    dt: f32,
    player: Option<Entity>,
    steps: u32,
}

impl<'g> VfxSim<'g> {
    /// A sim on the context's app: adds the Prism plugins the arenas need (the ones already there
    /// are kept), runs `setup` on the app (register the modules and materials: `add_vfx_module_data`,
    /// `add_particle_module`, ..), and fixes the app's time step at 1/60 s.
    pub fn new(gpu: &'g mut GpuTestContext, setup: impl FnOnce(&mut App)) -> Self {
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
            if !app.is_plugin_added::<PrismVfxPlugin>() {
                app.add_plugins(PrismVfxPlugin);
            }
            setup(app);
        }
        gpu.set_frame_budget(STEP_FRAMES);
        let mut sim = Self {
            gpu,
            dt: 1.0 / 60.0,
            player: None,
            steps: 0,
        };
        sim.set_dt(1.0 / 60.0);
        sim
    }

    fn set_dt(&mut self, dt: f32) {
        self.dt = dt;
        self.gpu
            .app()
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
                dt,
            )));
    }

    /// The fixed step in Hz (default 60). Call it before [`play`](Self::play).
    pub fn hz(mut self, hz: f32) -> Self {
        assert!(
            self.player.is_none(),
            "VfxSim::hz sets the step: call it before play"
        );
        self.set_dt(1.0 / hz.max(1.0));
        self
    }

    /// Adds an asset (a module value, a material) to the app.
    pub fn add_asset<A: Asset>(&mut self, asset: A) -> Handle<A> {
        self.gpu.world_mut().resource_mut::<Assets<A>>().add(asset)
    }

    /// Adds a [`Vfx`] built in code.
    pub fn add_vfx(&mut self, vfx: Vfx) -> Handle<Vfx> {
        self.add_asset(vfx)
    }

    /// Adds an [`EmitterSet`] built in code.
    pub fn add_set(&mut self, set: EmitterSet) -> Handle<EmitterSet> {
        self.add_asset(set)
    }

    /// Loads a `.vfx.ron` from the crate under test's `assets/` and runs frames until it is there.
    pub fn load_vfx(&mut self, path: &'static str) -> Handle<Vfx> {
        let h: Handle<Vfx> = self.gpu.world().resource::<AssetServer>().load(path);
        let id = h.id();
        self.gpu
            .update_until("the Vfx to load", STEP_FRAMES, move |w: &mut World| {
                w.resource::<Assets<Vfx>>().contains(id)
            });
        h
    }

    /// Starts `player` at the origin (see [`play_at`](Self::play_at)).
    pub fn play(&mut self, player: VfxPlayer) -> Entity {
        self.play_at(player, Vec3::ZERO)
    }

    /// Starts `player` at `position` and **warms up**: the player is paused while the sim feeds
    /// frames until every instance it started has been processed by its arena (so no step is lost
    /// to a shader that was still compiling), then its clock is released. The clock is at 0 when
    /// this returns; [`steps`](Self::steps) runs it.
    pub fn play_at(&mut self, mut player: VfxPlayer, position: Vec3) -> Entity {
        assert!(self.player.is_none(), "VfxSim plays one player");
        player.pause();
        let world = self.gpu.world_mut();
        let e = world
            .spawn((player, Transform::from_translation(position)))
            .id();
        self.player = Some(e);
        self.gpu
            .update_until("the player's arenas", STEP_FRAMES, move |w: &mut World| {
                let ids = player_instances(w, e);
                let types = w.resource::<ParticleTypes>();
                !ids.is_empty()
                    && ids
                        .iter()
                        .all(|id| types.report(*id).is_some_and(|r| r.steps >= 2))
            });
        self.gpu
            .world_mut()
            .get_mut::<VfxPlayer>(e)
            .expect("the player")
            .resume();
        e
    }

    fn player(&self) -> Entity {
        self.player.expect("VfxSim::play first")
    }

    /// Runs `n` fixed steps.
    pub fn steps(&mut self, n: u32) -> &mut Self {
        let _ = self.player();
        for _ in 0..n {
            self.gpu.update();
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

    /// The fixed step, in seconds.
    pub fn dt(&self) -> f32 {
        self.dt
    }

    /// Steps run since the clock was released.
    pub fn step_count(&self) -> u32 {
        self.steps
    }

    /// The player (its state, clock, parameters): `sim.vfx_player().time()`.
    pub fn vfx_player(&self) -> &VfxPlayer {
        self.gpu
            .world()
            .get::<VfxPlayer>(self.player())
            .expect("the player (a finished one despawns itself with `despawn_when_finished`)")
    }

    /// Edits the player between steps (`set_named_param`, `mute`, ..).
    pub fn edit_player(&mut self, f: impl FnOnce(&mut VfxPlayer)) -> &mut Self {
        let e = self.player();
        if let Some(mut p) = self.gpu.world_mut().get_mut::<VfxPlayer>(e) {
            f(&mut p);
        }
        self
    }

    /// Starts collecting the messages of type `T` (a `VfxEvent`, a `ParticleEvent<MyEvent>`):
    /// every frame's are kept for [`messages`](Self::messages) (a message lives two frames in Bevy,
    /// so a sim that only looked now and then would miss them). Call it before [`play`](Self::play).
    pub fn collect<T: Message + Clone>(&mut self) -> &mut Self {
        if !self.gpu.world().contains_resource::<Collected<T>>() {
            self.gpu.app().init_resource::<Collected<T>>().add_systems(
                Last,
                |mut r: MessageReader<T>, mut out: ResMut<Collected<T>>| {
                    out.0.extend(r.read().cloned());
                },
            );
        }
        self
    }

    /// The messages of type `T` collected since the last call (see [`collect`](Self::collect)).
    ///
    /// # Panics
    ///
    /// If `T` is not being collected.
    pub fn messages<T: Message + Clone>(&mut self) -> Vec<T> {
        let mut c = self
            .gpu
            .world_mut()
            .get_resource_mut::<Collected<T>>()
            .unwrap_or_else(|| {
                panic!(
                    "VfxSim::messages::<{}>: call `collect::<{}>()` before `play`",
                    std::any::type_name::<T>(),
                    std::any::type_name::<T>()
                )
            });
        std::mem::take(&mut c.0)
    }

    /// Pauses the player and reads the hot and cold buffers of every type of module `M` the
    /// player's emitters use.
    fn snapshot<M: ParticleModule>(&mut self) -> Vec<Snapshot<M>> {
        let e = self.player();
        let was_paused = self.vfx_player().is_paused();
        self.gpu
            .world_mut()
            .get_mut::<VfxPlayer>(e)
            .expect("the player")
            .pause();
        // The frame that applies the pause, then the readbacks (which run frames of their own).
        self.gpu.update_n(2);
        let types: Vec<_> = self
            .gpu
            .world()
            .resource::<ParticleTypes>()
            .types_of_module(M::NAME);
        let mut out = Vec::new();
        for ty in types {
            let Some(b) = self
                .gpu
                .world()
                .resource::<ParticleTypes>()
                .buffers(&ty)
                .cloned()
            else {
                continue;
            };
            let hot = self.gpu.read(b.particles());
            let cold = self.gpu.read(&b.looks_as::<M::Layout>());
            out.push((hot, cold));
        }
        if !was_paused && let Some(mut p) = self.gpu.world_mut().get_mut::<VfxPlayer>(e) {
            p.resume();
        }
        out
    }

    /// Every live particle of every type of module `M` as the module's layout, in a **canonical
    /// order** (by position, velocity, age and lifetime, then the rest of the layout's bytes): the
    /// order does not depend on which slot a particle landed in.
    pub fn read<M: ParticleModule>(&mut self) -> Vec<M::Layout> {
        let mut keyed: Vec<(Vec<u32>, M::Layout)> = Vec::new();
        for (hot, cold) in self.snapshot::<M>() {
            for (h, c) in hot.iter().zip(&cold) {
                if h.life > 0.0 {
                    keyed.push((
                        canonical_key(h, bytemuck::bytes_of(c)),
                        M::Layout::from_gpu(h, c),
                    ));
                }
            }
        }
        keyed.sort_by(|a, b| a.0.cmp(&b.0));
        keyed.into_iter().map(|(_, p)| p).collect()
    }

    /// Live particles of module `M`.
    pub fn alive<M: ParticleModule>(&mut self) -> u32 {
        self.snapshot::<M>()
            .iter()
            .flat_map(|(hot, _)| hot.iter())
            .filter(|h| h.life > 0.0)
            .count() as u32
    }

    /// The test context, for anything else (other buffers, systems, assets).
    pub fn gpu(&mut self) -> &mut GpuTestContext {
        self.gpu
    }
}

/// The values a particle is ordered by: the core's words, then the cold struct's bytes.
pub(crate) fn canonical_key(core: &ParticleCore, cold: &[u8]) -> Vec<u32> {
    let mut k: Vec<u32> =
        bytemuck::cast_slice::<ParticleCore, u32>(std::slice::from_ref(core)).to_vec();
    k.extend(
        cold.chunks(4)
            .map(|c| u32::from_ne_bytes(c.try_into().unwrap_or([0; 4]))),
    );
    k
}
