//! GPU types of `prism_particles` (WESL module `bevy_prism::particles::types`).

use bevy::prelude::*;
use prism_gpu::gpu_type;

/// The standard particle ([`StdParticle`](crate::StdParticle), the default layout) and the
/// canonical event particle: what a sub-emitter's child reads as `in.parent` whatever the
/// parent's layout. The effect's own attributes go in `custom`. `life <= 0` = dead slot.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Particle {
    /// World position.
    pub pos: Vec3,
    /// Age (s).
    pub age: f32,
    /// Velocity (m/s); `prism_vfx` integrates `pos += vel * dt` after `update()`.
    pub vel: Vec3,
    /// Total lifetime (s); dies when `age >= life`.
    pub life: f32,
    /// Linear RGBA color (goes to the drawn instance).
    pub color: Vec4,
    /// Billboard size (m).
    pub size: f32,
    /// Billboard rotation (radians, around the view axis).
    pub rotation: f32,
    /// Free for the effect to use.
    pub custom: Vec4,
}

/// The "hot" part of a particle, stored separately (structure of arrays in two buffers): what
/// collision and sorting read, with a 32-byte stride.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ParticleCore {
    /// World position.
    pub pos: Vec3,
    /// Age (s).
    pub age: f32,
    /// Velocity (m/s).
    pub vel: Vec3,
    /// Total lifetime (s); `<= 0` = dead slot.
    pub life: f32,
}

/// The "cold" part of a standard particle: appearance and effect attributes. `update` only writes
/// it when it changes. Every layout's cold struct starts with this header (`color`, `size`,
/// `rotation`), which is what the draw reads whatever the layout.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ParticleLook {
    /// Linear RGBA color.
    pub color: Vec4,
    /// Billboard size (m).
    pub size: f32,
    /// Billboard rotation (radians).
    pub rotation: f32,
    /// Free for the effect to use.
    pub custom: Vec4,
}

/// Sort key and particle index (compacted together).
#[gpu_type(module = "bevy_prism::particles::types")]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct KeyId {
    /// Key (`!bits(distance)`: back to front; dead = `u32::MAX`).
    pub key: u32,
    /// Particle index.
    pub id: u32,
}

/// Per-frame uniform of a pool (phase, spawns, emitter).
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleFrame {
    /// The emitter's `GlobalTransform`.
    pub world_from_local: Mat4,
    /// Time step (s).
    pub dt: f32,
    /// Time (s).
    pub time: f32,
    /// Simulation frame.
    pub frame: u32,
    /// 1 spawn, 2 update, 3 events.
    pub phase: u32,
    /// Spawns in this dispatch (phase 1).
    pub spawn_n: u32,
    /// Effect seed.
    pub seed: u32,
    /// Children per death event (phase 3).
    pub per_event: u32,
    /// Bits: 1 = write death events; 2 = there is a per-camera kernel (flags and keys come from
    /// it).
    pub flags: u32,
}

/// Per-camera collision uniform.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleCollideSettings {
    /// Time step (s), for the thickness.
    pub dt: f32,
    /// Fraction of the normal velocity returned.
    pub bounce: f32,
    /// Fraction of the tangential velocity lost.
    pub friction: f32,
    /// Floor height (only with `has_floor`).
    pub floor: f32,
    /// Minimum thickness (m) that still counts as "just passed through".
    pub thickness: f32,
    /// 1 if there is a floor.
    pub has_floor: u32,
}

/// Settings of the instance gather: how to read the cold buffer, whatever the layout.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleGatherSettings {
    /// Size of one cold element, in `vec4<f32>` units.
    pub stride: u32,
    /// 1: also write the per-particle extras (`ParticleMaterial::EXTRAS`).
    pub extras: u32,
}

/// Indices into `counters` (a pool's counter buffer).
pub mod counters {
    /// Dead slots in the `dead` list (rebuilt by `update`).
    pub const DEAD: usize = 0;
    /// Slots available for this frame's spawns.
    pub const AVAIL: usize = 1;
    /// Spawn cursor.
    pub const CURSOR: usize = 2;
    /// Death events written this frame.
    pub const EVENTS: usize = 3;
    /// Per-event spawn cursor (sub-emitter).
    pub const EVENT_CURSOR: usize = 4;
    /// Particles below the visible floor after collision (tunneled through).
    pub const TUNNEL: usize = 5;
    /// Alive (copy of the `Compact` count, with `with_stats`).
    pub const ALIVE: usize = 6;
    /// Inversions in the order of the drawn keys (with `with_stats`).
    pub const INVERSIONS: usize = 7;
    /// Spawns since the start (cumulative).
    pub const BORN: usize = 8;
    /// Deaths written as events since the start (cumulative; only with children).
    pub const DEATHS: usize = 9;
    /// Buffer size.
    pub const LEN: usize = 10;
}
