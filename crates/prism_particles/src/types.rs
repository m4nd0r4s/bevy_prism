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

/// A particle death or collision, for sub-emitters: the particle (as it was when the event
/// happened) and the child rows of its instance. A child's `SpawnInput` reads it as `in.parent`,
/// with `emit_position` = the particle's position and `emit_normal` = [`DeathEvent::normal`].
#[gpu_type(module = "bevy_prism::particles::types", auto_pad)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DeathEvent {
    /// The particle, as the standard particle (a layout with custom attributes forwards the ones
    /// marked `#[particle(forward)]` in `custom`).
    pub particle: Particle,
    /// [`ParticleInstance::children`] of the instance it belonged to.
    pub children: UVec4,
    /// The surface normal of a collision (zero for a death).
    pub normal: Vec3,
    /// [`event_kind`]: a death or a collision. The scene-depth collision (a per-camera kernel
    /// that has no hook of its own) also puts the particle's slot here for the `on_collide` pass
    /// of the next frame: `kind = COLLISION | ((slot + 1) << DEPTH_SLOT_SHIFT)`; an analytic
    /// collision or a death has no slot bits.
    pub kind: u32,
}

/// Where a depth collision event keeps its particle's slot (plus one) in [`DeathEvent::kind`].
pub const DEPTH_SLOT_SHIFT: u32 = 4;

/// Values of [`DeathEvent::kind`].
pub mod event_kind {
    /// The particle died (age, or a kill response).
    pub const DEATH: u32 = 0;
    /// The particle hit a collider or the scene depth.
    pub const COLLISION: u32 = 1;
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
    /// Bits of [`frame_flags`].
    pub flags: u32,
    /// The type's seed.
    pub seed: u32,
    /// `FrameCount` of the main world frame (what typed events are stamped with).
    pub main_frame: u32,
    /// Collider layers the type collides with.
    pub collide_mask: u32,
    /// Force-field layers the type is pushed by.
    pub field_mask: u32,
    /// Collision events the type's hit buffer holds.
    pub hit_capacity: u32,
    /// Fraction of the normal velocity returned by a collision.
    pub bounce: f32,
    /// Fraction of the tangential velocity lost in a collision.
    pub friction: f32,
    /// Collisions slower than this (m/s, along the normal) are resting contacts: they push the
    /// particle out but raise no hook, event or sub-emitter spawn.
    pub event_speed: f32,
    /// Particle radius (m): colliders are inflated by it.
    pub radius: f32,
    /// Typed events the ring holds.
    pub ring_capacity: u32,
    /// `u32`s per record of the typed-event ring.
    pub ring_words: u32,
    /// Neighbours grid: the cell size (m).
    pub grid_cell: f32,
    /// Neighbours grid: cells per axis (the grid wraps).
    pub grid_dim: u32,
    /// Neighbours grid: word offset of the sorted items in `dead`.
    pub grid_items: u32,
    /// Neighbours grid: word offset of the cell starts in `dead`.
    pub grid_starts: u32,
    /// Neighbours grid: the axes that select a cell (`NeighborPlane::code`).
    pub grid_plane: u32,
    /// The type's per-instance `#[param]` binds, one per bindable field of the module in
    /// declaration order: `x` = the first float of the instance's parameters the field reads, `y` =
    /// its components (`0` = not bound: the module's own value). Read by the generated
    /// `<field>_for(instance)` functions.
    pub binds: [UVec4; MAX_PARAM_BINDS],
}

/// Most `#[param]` fields of a module that can be bound per instance.
pub const MAX_PARAM_BINDS: usize = 8;

/// Bits of [`ParticleFrame::flags`].
pub mod frame_flags {
    /// Write death events (the type has `on_death_of` children).
    pub const DEATH_EVENTS: u32 = 1;
    /// Write collision events (the type has `on_collision_of` children).
    pub const HIT_EVENTS: u32 = 2;
    /// Kill the particle on a collision.
    pub const KILL: u32 = 4;
    /// Stop the particle on a collision.
    pub const STICK: u32 = 8;
    /// The module's typed events are on.
    pub const EVENTS_ON: u32 = 16;
    /// Analytic colliders are on.
    pub const COLLIDERS_ON: u32 = 32;
}

/// Shapes of a [`GpuCollider`].
pub mod collider_kind {
    /// A ball: `size.x` is the radius.
    pub const SPHERE: u32 = 0;
    /// A box: `size` are the half extents.
    pub const BOX: u32 = 1;
    /// A capsule along the local Y axis: `size.x` is the radius, `size.y` the half length of the
    /// segment (without the caps).
    pub const CAPSULE: u32 = 2;
    /// The half space below the local XZ plane (the normal is +Y).
    pub const PLANE: u32 = 3;
}

/// An analytic collider as the simulation reads it (`ParticleWorld::colliders`).
#[gpu_type(module = "bevy_prism::particles::types", auto_pad, uniform)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuCollider {
    /// World position.
    pub center: Vec3,
    /// [`collider_kind`].
    pub kind: u32,
    /// Radius or half extents (see [`collider_kind`]), scaled by the entity's scale.
    pub size: Vec3,
    /// Layer bits.
    pub layers: u32,
    /// Row 0 of the world-to-local rotation (`local.x = dot(rx, p - center)`); the local-to-world
    /// rotation has these as its columns.
    pub rx: Vec3,
    /// The collider's index (what a hook reads as `in.collider`).
    pub id: u32,
    /// Row 1 of the world-to-local rotation.
    pub ry: Vec3,
    /// The collider's user tag (`ParticleCollider::with_tag`): what a hook reads as `in.tag`.
    pub tag: u32,
    /// Row 2 of the world-to-local rotation.
    pub rz: Vec3,
    /// 1: a container (`ParticleCollider::inverted`): the particles are kept inside the shape.
    pub inverted: u32,
    /// How far the collider moved since the previous frame (m): the particle's segment starts
    /// relative to where the collider was.
    pub shift: Vec3,
    /// Linear velocity of the collider (m/s).
    pub vel: Vec3,
    /// Angular velocity of the collider (rad/s, world axes).
    pub omega: Vec3,
}

/// Kinds of a [`GpuForceField`].
pub mod field_kind {
    /// Toward (positive strength) or away from the center, an acceleration.
    pub const POINT: u32 = 0;
    /// A wind: particles are pulled toward `dir * strength` (a velocity, m/s) at `coupling` per
    /// second, with gusts from noise.
    pub const WIND: u32 = 1;
    /// An acceleration around the line through the center along `dir`.
    pub const VORTEX: u32 = 2;
}

/// A force field as the simulation reads it (`ParticleWorld::fields`).
#[gpu_type(module = "bevy_prism::particles::types", auto_pad, uniform)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuForceField {
    /// World position (the center of a sphere shape, of a point field, of a vortex).
    pub center: Vec3,
    /// [`field_kind`].
    pub kind: u32,
    /// Wind direction (unit) or vortex axis (unit).
    pub dir: Vec3,
    /// Strength: acceleration (m/s²) for a point field and a vortex, speed (m/s) for a wind.
    pub strength: f32,
    /// Radius of the sphere shape; `0` means everywhere.
    pub radius: f32,
    /// Distance from the center up to which the strength is full (`falloff` fades it to zero at
    /// `radius`).
    pub inner: f32,
    /// Wind: gust amount in `[0, 1]` (the speed varies by this fraction); point: the softening
    /// distance.
    pub turbulence: f32,
    /// Layer bits.
    pub layers: u32,
    /// Wind: gust noise frequency (1/m and 1/s).
    pub frequency: f32,
    /// [`falloff_kind`].
    pub falloff: u32,
    /// Wind: how fast the particle's velocity relaxes to the wind (1/s).
    pub coupling: f32,
    /// Vortex: the pull toward the axis, as a fraction of the tangential strength.
    pub inward: f32,
}

/// Falloffs of a force field between its `inner` distance and its `radius`.
pub mod falloff_kind {
    /// Full strength up to the radius.
    pub const NONE: u32 = 0;
    /// Linear to zero.
    pub const LINEAR: u32 = 1;
    /// Smoothstep to zero.
    pub const SMOOTH: u32 = 2;
    /// Inverse square of the distance, from the center (a point field's gravity).
    pub const INVERSE_SQUARE: u32 = 3;
}

/// Most colliders in [`ParticleWorld`].
pub const MAX_COLLIDERS: usize = 32;
/// Most force fields in [`ParticleWorld`].
pub const MAX_FIELDS: usize = 16;

/// The world the simulation collides with and is pushed by: the frame's colliders and force
/// fields, one uniform for every type.
#[gpu_type(module = "bevy_prism::particles::types", auto_pad, uniform)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleWorld {
    /// Colliders in use, force fields in use.
    pub counts: UVec4,
    /// The colliders.
    pub colliders: [GpuCollider; MAX_COLLIDERS],
    /// The force fields.
    pub fields: [GpuForceField; MAX_FIELDS],
}

impl Default for ParticleWorld {
    fn default() -> Self {
        bytemuck::Zeroable::zeroed()
    }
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
    /// Which counter of the parent's type row holds the event count (`counters::EVENTS` for
    /// deaths, `counters::HITS` for collisions).
    pub count_index: u32,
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
    /// 1: collide with the depth (the emitter's `Depth` source is on).
    pub enabled: u32,
    /// Bits of [`frame_flags`] (`KILL`, `STICK`).
    pub flags: u32,
    /// Collision events the hit buffer holds (0: none are written).
    pub hit_capacity: u32,
    /// Collisions slower than this raise no event.
    pub event_speed: f32,
    /// Size of one cold element, in `vec4`s (to read the color and size of a particle).
    pub cold: u32,
}

/// Settings of the draw kernels (build, gather, the ribbon keys): how to read the cold buffer
/// whatever the layout, and what to write.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// 1: the per-view build skips the instances whose bounds are outside the view.
    pub cull: u32,
}

impl Default for ParticleGatherSettings {
    fn default() -> Self {
        Self::new(
            4, 0, 0, 16, 0, NO_ROLE, NO_ROLE, NO_ROLE, NO_ROLE, NO_ROLE, 0, 0,
        )
    }
}

/// "No such role" in the word offsets of [`ParticleGatherSettings`].
pub const NO_ROLE: u32 = u32::MAX;

/// Uniform of the finish kernel (after the per-slot append): writes the indirect dispatch
/// arguments and publishes the count.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ParticleFinishSettings {
    /// 1: the drawn count also goes to the type's counters (`Emitter::with_stats`).
    pub stats: u32,
    /// Workgroup size of the dispatch the arguments are for.
    pub workgroup: u32,
}

/// Uniform of the neighbours-grid kernels.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParticleGridSettings {
    /// Cells in the grid (`dim³`, or `dim²` for a plane); the count and scan buffers hold one more.
    pub cells: u32,
    /// Cells per axis (a power of two).
    pub dim: u32,
    /// Cell size (m).
    pub cell: f32,
    /// Slots covered (`rows in use * stride`).
    pub n_slots: u32,
    /// Slots per slice.
    pub stride: u32,
    /// Word offset of the sorted items in the `dead` buffer.
    pub items: u32,
    /// Word offset of the cell starts in the `dead` buffer.
    pub starts: u32,
    /// The axes that select a cell (`NeighborPlane::code`).
    pub plane: u32,
}

/// `u32`s per item of the neighbours grid: position (3), the particle's slot, velocity (3), spare.
pub const GRID_ITEM_WORDS: u32 = 8;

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
    /// Collision events waiting for the children (appended by the world pass and the depth
    /// collision, consumed and cleared by the children's events phase; capped by the hit buffer).
    pub const HITS: usize = 8;
    /// Collision events that did not fit the hit buffer, since the start (cumulative).
    pub const HITS_DROPPED: usize = 9;
    /// Collisions of the analytic colliders and the depth that were faster than the response's
    /// `event_speed`, since the start (cumulative).
    pub const COLLISIONS: usize = 11;

    // Instance row (added to [`row`]).
    /// Free slots of the instance's slice (rebuilt by the update every frame).
    pub const DEAD: usize = 0;
    /// Free slots handed out this frame (spawn cursor).
    pub const CURSOR: usize = 1;
    /// Spawns of this instance that found no free slot, since the start.
    pub const INSTANCE_DROPPED: usize = 2;
}
