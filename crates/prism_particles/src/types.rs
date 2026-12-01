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

/// One live use of an emitter type: a row of the type's instance table (storage buffer, one row per
/// slice of the arena). Written by the CPU every frame; the simulation reads everything from it,
/// so instances with different transforms, times and parameters share one dispatch.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleInstance {
    /// The instance's `GlobalTransform` this frame (`SpawnInput.world_from_local`).
    pub world_from_local: Mat4,
    /// The same, one frame earlier (`Spawn::per_meter` interpolates between the two).
    pub prev_world_from_local: Mat4,
    /// Per-instance parameters: four free `vec4`s (two explosions with different colours still
    /// share one dispatch). `VfxPlayer::with_param` writes them.
    pub params: [Vec4; 4],
    /// Row of the child instance that receives the children of this instance's deaths, per
    /// sub-emitter slot (`u32::MAX` = none).
    pub children: UVec4,
    /// The instance's clock (s): what `SpawnInput.time` and `UpdateInput.time` read.
    pub time: f32,
    /// This frame's step of the instance (s), already scaled by its time scale.
    pub dt: f32,
    /// The instance's simulation frame (counts steps; seeds the hashes).
    pub frame: u32,
    /// The instance's seed.
    pub seed: u32,
    /// Bits of [`instance_flags`].
    pub flags: u32,
    /// A free `u32` for the game (`VfxPlayer::with_user`, `emit_user`'s value for emitted ones).
    pub user: u32,
    /// The row's own index (its slice is `index * stride ..`).
    pub index: u32,
    /// Reserved.
    pub reserved: u32,
    /// A sphere around everything the instance's particles can be (center, radius), for the
    /// per-view culling of the draw; a negative radius means "no bounds: always drawn".
    pub bounds: Vec4,
}

impl Default for ParticleInstance {
    fn default() -> Self {
        Self::new(
            Mat4::IDENTITY,
            Mat4::IDENTITY,
            [Vec4::ZERO; 4],
            UVec4::splat(u32::MAX),
            0.0,
            0.0,
            0,
            0,
            0,
            0,
            0,
            0,
            Vec4::new(0.0, 0.0, 0.0, -1.0),
        )
    }
}

/// Bits of [`ParticleInstance::flags`].
pub mod instance_flags {
    /// The row is a live instance (its slice takes part in the frame).
    pub const ACTIVE: u32 = 1;
    /// Clear the slice this frame: every slot becomes free (a new tenant, a stolen slice, an
    /// immediate stop).
    pub const RESET: u32 = 2;
    /// Do not simulate this frame (paused, or culled with `simulate_when_culled = false`): the
    /// particles stay where they are, and the free list is kept.
    pub const SKIP: u32 = 4;
    /// Draw the slice's particles (off for a hidden instance: prewarming, or culled).
    pub const VISIBLE: u32 = 8;
}

/// One spawn request of the frame: `count` particles of `instance` (a rate or burst of the
/// instance's spawners, or one `VfxCommands::emit`). The frame's requests are sorted by `first`
/// (the index of the request's first spawn thread), so one spawn dispatch of `sum(count)` threads
/// serves all of them.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpawnRequest {
    /// `SpawnInput.emit_position`: where the emit happened (the instance origin for a spawner).
    pub position: Vec3,
    /// First spawn thread of the request.
    pub first: u32,
    /// `SpawnInput.emit_normal`.
    pub normal: Vec3,
    /// Particles requested.
    pub count: u32,
    /// The instance that receives them (its row).
    pub instance: u32,
    /// `SpawnInput.emit_user`.
    pub user: u32,
    /// `SpawnInput.spawn_t` of the first particle of the request: spawns are spread over
    /// `[t0, t1]` (`Spawn::per_meter` uses it to lay them along the motion).
    pub t0: f32,
    /// `SpawnInput.spawn_t` of the last particle of the request.
    pub t1: f32,
    /// How many particles the instance had spawned before this request: the `ribbon_order` of the
    /// request's first particle.
    pub order: u32,
}

/// A particle death, for sub-emitters: the dying particle and the child rows of its instance.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeathEvent {
    /// The dying particle, as the standard particle.
    pub particle: Particle,
    /// [`ParticleInstance::children`] of the instance it belonged to.
    pub children: UVec4,
}

/// Per-dispatch uniform of a type's simulation (phase, spawns, slice geometry).
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleFrame {
    /// The type's frame (seeds nothing by itself; kept for debugging).
    pub frame: u32,
    /// 1 spawn, 2 update, 3 events.
    pub phase: u32,
    /// Spawn threads in this dispatch (phase 1): the sum of the requests' counts.
    pub n_spawn: u32,
    /// Spawn requests (phase 1).
    pub n_requests: u32,
    /// Slots the update covers: `rows in use * stride`.
    pub n_slots: u32,
    /// Slots per slice (a multiple of 256, or a power of two dividing it).
    pub stride: u32,
    /// Usable particles per slice (`capacity`; `stride - capacity` slots stay empty).
    pub cap: u32,
    /// Children per death event (phase 3).
    pub per_event: u32,
    /// Which of the parent instance's `children` this type's rows are (phase 3).
    pub link_slot: u32,
    /// Bits: 1 = write death events.
    pub flags: u32,
    /// The type's seed.
    pub seed: u32,
}

/// Uniform of the begin kernel: how many instance rows are in use.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleBeginSettings {
    /// Rows in use (`counters` has one more: row 0 is the type's).
    pub n_rows: u32,
}

/// Uniform of the events kernel that turns the parent's event count into dispatch arguments.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleEventSettings {
    /// Capacity of the parent's event buffer.
    pub capacity: u32,
}

/// Per-camera collision uniform.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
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
    /// Slots per slice.
    pub stride: u32,
    /// Slots covered (`rows in use * stride`).
    pub n_slots: u32,
    /// 1: skip the particles of an instance whose bounds are outside this view.
    pub cull: u32,
    /// 1: also write the sort keys (a sorted type).
    pub sorted: u32,
}

/// Settings of the draw kernels (build, gather, the ribbon keys): how to read the cold buffer
/// whatever the layout, and what to write.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug)]
pub struct ParticleGatherSettings {
    /// Size of one cold element, in `vec4<f32>` units.
    pub stride: u32,
    /// What to write per drawn particle besides the instance: `0` nothing, `1` the extras
    /// `(rotation, life01, age, id bits)`, `3` also the attributes `(velocity, frame)` and
    /// `(axis, group)` (`ParticleMaterial::ATTRS`): `extras[k * extras + n]`.
    pub extras: u32,
    /// 1: count the inversions of the draw order into the type's counters
    /// (`Emitter::with_stats`).
    pub stats: u32,
    /// Slots per slice (to find a slot's instance).
    pub slot_stride: u32,
    /// Slots the kernel covers: `rows in use * slot_stride`.
    pub n_slots: u32,
    /// Word offset (in the cold element) of the `axis` role, or [`NO_ROLE`].
    pub axis: u32,
    /// Word offset of the `frame` role, or [`NO_ROLE`].
    pub frame: u32,
    /// Word offset of the role the draw record's `group` slot carries (`mesh_index`, or
    /// `ribbon_id` for ribbons), or [`NO_ROLE`].
    pub group: u32,
    /// Word offset of `ribbon_id`, or [`NO_ROLE`].
    pub ribbon_id: u32,
    /// Word offset of `ribbon_order`, or [`NO_ROLE`].
    pub ribbon_order: u32,
    /// Which `u32` of the `count` buffer holds the drawn count (0: the work cell the build
    /// appends to; 1: the final cell the finish kernel writes).
    pub count_index: u32,
}

impl Default for ParticleGatherSettings {
    fn default() -> Self {
        Self::new(
            4, 0, 0, 16, 0, NO_ROLE, NO_ROLE, NO_ROLE, NO_ROLE, NO_ROLE, 0,
        )
    }
}

/// "No such role" in the word offsets of [`ParticleGatherSettings`].
pub const NO_ROLE: u32 = u32::MAX;

/// Uniform of the finish kernel (after the per-slot append): pads the sort keys and writes the
/// indirect dispatch arguments.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleFinishSettings {
    /// 1: fill `keys[count..]` with the maximum key and `vals[count..]` with 0, so a sort over
    /// the whole buffer leaves the live ones first.
    pub pad: u32,
    /// 1: the drawn count also goes to the type's counters (`Emitter::with_stats`).
    pub stats: u32,
    /// Workgroup size of the dispatch the arguments are for.
    pub workgroup: u32,
}

/// Uniform of the per-camera key and collision kernels.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ParticleViewSettings {
    /// Slots per slice.
    pub stride: u32,
    /// Slots covered (`rows in use * stride`).
    pub n_slots: u32,
    /// 1: skip the particles of an instance whose bounds are outside this view.
    pub cull: u32,
    /// 1: also write the sort keys (a sorted type); 0: only the particle ids (the draw order is
    /// free).
    pub sorted: u32,
}

/// Indices into `counters` (a type's counter buffer). The buffer is rows of [`counters::STRIDE`]
/// `u32`s: **row 0** belongs to the type, **row `1 + r`** to the instance of table row `r`.
pub mod counters {
    /// `u32`s per row.
    pub const STRIDE: usize = 16;
    /// Buffer size of a type with `rows` instance rows.
    pub const fn len(rows: usize) -> usize {
        (rows + 1) * STRIDE
    }
    /// First index of instance row `r`.
    pub const fn row(r: usize) -> usize {
        (r + 1) * STRIDE
    }

    // Type row.
    /// Death events written this frame.
    pub const EVENTS: usize = 0;
    /// Particles below the visible floor after collision (tunneled through).
    pub const TUNNEL: usize = 1;
    /// Drawn (copy of the `Compact` count, with `with_stats`).
    pub const ALIVE: usize = 2;
    /// Inversions in the order of the drawn keys (with `with_stats`).
    pub const INVERSIONS: usize = 3;
    /// Spawns since the start (cumulative).
    pub const BORN: usize = 4;
    /// Deaths written as events since the start (cumulative; only with children).
    pub const DEATHS: usize = 5;
    /// Spawns that found no free slot, since the start (cumulative): the type's slices were full.
    pub const DROPPED: usize = 6;
    /// The parent's event count this frame (what a child type's events phase reads).
    pub const PARENT_EVENTS: usize = 7;

    // Instance row (added to [`row`]).
    /// Free slots of the instance's slice (rebuilt by the update every frame).
    pub const DEAD: usize = 0;
    /// Free slots handed out this frame (spawn cursor).
    pub const CURSOR: usize = 1;
    /// Spawns of this instance that found no free slot, since the start.
    pub const INSTANCE_DROPPED: usize = 2;
}
