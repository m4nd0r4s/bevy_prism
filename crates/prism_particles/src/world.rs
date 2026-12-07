//! The world particles interact with: analytic [`ParticleCollider`]s and [`ForceField`]s.
//!
//! Both are ordinary components on ordinary entities and follow their transforms. Once per frame
//! they are gathered into one uniform ([`ParticleWorld`]) that every
//! emitter type reads, so adding a collider costs nothing per type and nothing per particle that
//! does not collide:
//!
//! - **Colliders** ([`ParticleCollider`]: sphere, box, capsule, plane) are solved by the
//!   simulation's *world pass* for the types whose module says `collide = Colliders`. The test is
//!   continuous (the segment a particle travelled this frame against the shape), so a fast particle
//!   does not tunnel through a thin box. The response comes from the emitter
//!   ([`ParticleCollision`](crate::ParticleCollision): bounce, friction, kill, stick).
//! - **Force fields** ([`ForceField`]: point attract and repel, wind with gusts, vortex) are sampled
//!   by `update()` through the module's generated `wind(pos, vel, time)` for the types whose module
//!   says `fields`.
//!
//! Both have **layers**: a bit mask on the collider or the field and one on the emitter
//! ([`Emitter::collide_layers`](crate::Emitter::collide_layers),
//! [`Emitter::field_layers`](crate::Emitter::field_layers)); they interact when the masks share a
//! bit. The default is every layer.
//!
//! # Moving colliders
//!
//! A collider that moves (a door, a swarm's obstacle, a platform) answers particles with its own
//! velocity: the response is computed in the collider's frame, so a particle at rest that a sphere
//! sweeps into leaves at the sphere's speed (plus the bounce), and a particle riding a rising
//! platform is pushed up. The velocity is measured from the entity's transform between frames
//! (linear, and angular around the center), in real time; a jump of more than
//! [`TELEPORT_DISTANCE`] meters in one frame counts as a teleport and carries no velocity. The
//! test is continuous against the collider's own motion for a **translation** (a fast thin plate
//! cannot be tunneled through); a rotation inside a frame is only handled in the response.
//!
//! # Containers
//!
//! [`ParticleCollider::inverted`] keeps the particles inside the shape instead of outside: an
//! arena, a box a swarm lives in. The same response applies at the wall (bounce, friction, stick,
//! kill) and the contact normal points inward.
//!
//! # Limits
//!
//! [`MAX_COLLIDERS`] colliders and [`MAX_FIELDS`] force fields are uploaded per frame (the first
//! ones found; a `warn!` names the overflow once). Transforms are the ones of the previous frame's
//! propagation for entities with a parent, and the entity's own `Transform` for a root entity, so a
//! collider moves with at most one frame of lag.

use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;

use crate::pool::ParticleSystems;
use crate::types::{
    GpuCollider, GpuForceField, MAX_COLLIDERS, MAX_FIELDS, ParticleWorld, collider_kind,
    falloff_kind, field_kind,
};

/// A collider that moves more than this many meters in one frame has teleported: it carries no
/// velocity that frame (the particles are not thrown by a jump).
pub const TELEPORT_DISTANCE: f32 = 10.0;

/// A bit mask of layers (up to 32). A collider or force field and an emitter interact when their
/// masks share a bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Reflect)]
pub struct ParticleLayers(pub u32);

impl ParticleLayers {
    /// Every layer (the default).
    pub const ALL: Self = Self(u32::MAX);
    /// No layer.
    pub const NONE: Self = Self(0);

    /// Only layer `n` (`0..32`).
    pub const fn layer(n: u32) -> Self {
        Self(1 << (n & 31))
    }

    /// This mask with layer `n` added.
    pub const fn with(self, n: u32) -> Self {
        Self(self.0 | (1 << (n & 31)))
    }

    /// Do the two masks share a layer?
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl Default for ParticleLayers {
    fn default() -> Self {
        Self::ALL
    }
}

/// The shape of a [`ParticleCollider`], in the entity's local space (the entity's scale applies).
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
pub enum ColliderShape {
    /// A ball (the scale's largest component scales the radius).
    Sphere {
        /// Radius (m).
        radius: f32,
    },
    /// A box.
    Cuboid {
        /// Half the size along each local axis (m).
        half_extents: Vec3,
    },
    /// A capsule along the local Y axis.
    Capsule {
        /// Radius of the caps and the tube (m).
        radius: f32,
        /// Half the length of the segment between the cap centers (m).
        half_length: f32,
    },
    /// The half space below the local XZ plane: its surface faces local +Y. Infinite.
    Plane,
}

/// An analytic collider: particles of the emitter types that collide with colliders bounce off it,
/// slide, stick or die (the emitter's [`ParticleCollision`](crate::ParticleCollision)). Put it on
/// an entity with a `Transform`; it follows the entity.
///
/// ```
/// use bevy::prelude::*;
/// use prism_particles::ParticleCollider;
///
/// fn setup(mut commands: Commands) {
///     // A roof: a box 6 m by 0.2 m by 6 m.
///     commands.spawn((
///         ParticleCollider::cuboid(Vec3::new(3.0, 0.1, 3.0)),
///         Transform::from_xyz(0.0, 3.0, 0.0),
///     ));
///     // The ground.
///     commands.spawn((ParticleCollider::plane(), Transform::IDENTITY));
/// }
/// ```
#[derive(Component, Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(Component)]
#[require(Transform)]
pub struct ParticleCollider {
    /// The shape.
    pub shape: ColliderShape,
    /// The layers the collider is on.
    pub layers: ParticleLayers,
    /// A number of your own that an `on_collide` hook reads as `in.tag` (what kind of surface it
    /// is: wet ground, a roof, metal), `0` by default.
    pub tag: u32,
    /// A **container**: the particles are kept *inside* the shape instead of outside it (an arena
    /// wall, a jar, a force-field shell). For a plane it flips the solid side: particles stay
    /// below it.
    pub inverted: bool,
}

impl ParticleCollider {
    /// A ball of `radius`.
    pub fn sphere(radius: f32) -> Self {
        Self::new(ColliderShape::Sphere { radius })
    }

    /// A box of the given half extents.
    pub fn cuboid(half_extents: Vec3) -> Self {
        Self::new(ColliderShape::Cuboid { half_extents })
    }

    /// A capsule along local Y: `half_length` is half the length of the segment between the caps.
    pub fn capsule(radius: f32, half_length: f32) -> Self {
        Self::new(ColliderShape::Capsule {
            radius,
            half_length,
        })
    }

    /// The half space below the entity's XZ plane (its +Y is the normal).
    pub fn plane() -> Self {
        Self::new(ColliderShape::Plane)
    }

    /// The layers the collider is on.
    pub fn on_layers(mut self, layers: ParticleLayers) -> Self {
        self.layers = layers;
        self
    }

    /// A tag for the `on_collide` hook (`in.tag`): what kind of surface this is.
    pub fn with_tag(mut self, tag: u32) -> Self {
        self.tag = tag;
        self
    }

    /// Makes the collider a container: the particles are kept inside the shape (see
    /// [`inverted`](Self::inverted)).
    pub fn inverted(mut self) -> Self {
        self.inverted = true;
        self
    }

    fn new(shape: ColliderShape) -> Self {
        Self {
            shape,
            layers: ParticleLayers::ALL,
            tag: 0,
            inverted: false,
        }
    }
}

/// The kinds of [`ForceField`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Reflect)]
pub enum ForceKind {
    /// Toward the center (positive strength) or away (negative), an acceleration in m/s².
    Point,
    /// A wind: particles are pulled toward `direction * strength` m/s.
    Wind,
    /// A swirl around the line through the center along the direction.
    Vortex,
}

/// How a field fades between its inner distance and its radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Reflect)]
#[reflect(Default)]
pub enum Falloff {
    /// Full strength up to the radius.
    None,
    /// Linear from the inner distance to zero at the radius.
    #[default]
    Linear,
    /// Smoothstep from the inner distance to zero at the radius.
    Smooth,
    /// Inverse square of the distance (a point field's gravity); needs a radius to be finite.
    InverseSquare,
}

/// A force field: every emitter type whose module reads the world force fields (`fields` in
/// `#[particles(..)]`, then `wind(pos, vel, time)` in `update()`) and whose
/// [`field_layers`](crate::Emitter::field_layers) share a layer with it is pushed by it.
///
/// A field is everywhere by default; [`within`](Self::within) gives it a sphere around the entity.
///
/// ```
/// use bevy::prelude::*;
/// use prism_particles::{Falloff, ForceField};
///
/// fn setup(mut commands: Commands) {
///     // A gusty wind from the west at 8 m/s, felt everywhere.
///     commands.spawn(ForceField::wind(Vec3::X, 8.0).turbulence(0.5, 0.2));
///     // A helicopter's downwash: a vortex under the entity, fading out over 12 m.
///     commands.spawn((
///         ForceField::vortex(Vec3::Y, 6.0).within(12.0).falloff(Falloff::Smooth),
///         Transform::from_xyz(0.0, 8.0, 0.0),
///     ));
/// }
/// ```
#[derive(Component, Clone, Copy, Debug, PartialEq, Reflect)]
#[reflect(Component)]
#[require(Transform)]
pub struct ForceField {
    /// What the field does.
    pub kind: ForceKind,
    /// m/s² for a point field and a vortex; m/s (the wind's speed) for a wind.
    pub strength: f32,
    /// Direction of a wind (in the entity's space) or axis of a vortex.
    pub direction: Vec3,
    /// Radius of the sphere around the entity the field acts in; `None`: everywhere.
    pub radius: Option<f32>,
    /// Distance from the center up to which the field has full strength.
    pub inner: f32,
    /// How the strength fades between `inner` and `radius`.
    pub falloff: Falloff,
    /// The layers the field is on.
    pub layers: ParticleLayers,
    /// Wind: how much the speed gusts (`0..=1` of the speed); point: softening distance.
    pub turbulence: f32,
    /// Wind: frequency of the gusts, per meter and per second.
    pub frequency: f32,
    /// Wind: how fast particles follow it, per second (a heavy particle: low).
    pub coupling: f32,
    /// Vortex: pull toward the axis, as a fraction of the swirl.
    pub inward: f32,
}

impl ForceField {
    /// A wind blowing along `direction` at `speed` m/s, everywhere.
    pub fn wind(direction: Vec3, speed: f32) -> Self {
        Self {
            kind: ForceKind::Wind,
            strength: speed,
            direction: direction.normalize_or_zero(),
            frequency: 0.3,
            coupling: 1.5,
            ..Self::base()
        }
    }

    /// An attractor: an acceleration of `strength` m/s² toward the entity. Give it a
    /// [`within`](Self::within) radius to bound it.
    pub fn attractor(strength: f32) -> Self {
        Self {
            kind: ForceKind::Point,
            strength,
            turbulence: 0.5,
            ..Self::base()
        }
    }

    /// A repeller: an acceleration of `strength` m/s² away from the entity.
    pub fn repeller(strength: f32) -> Self {
        Self::attractor(-strength)
    }

    /// A vortex around the line through the entity along `axis`: a tangential acceleration of
    /// `strength` m/s² at its edge.
    pub fn vortex(axis: Vec3, strength: f32) -> Self {
        Self {
            kind: ForceKind::Vortex,
            strength,
            direction: axis.normalize_or_zero(),
            ..Self::base()
        }
    }

    /// Restricts the field to a sphere of `radius` meters around the entity.
    pub fn within(mut self, radius: f32) -> Self {
        self.radius = Some(radius.max(0.0));
        self
    }

    /// Distance from the center up to which the strength is full.
    pub fn inner(mut self, distance: f32) -> Self {
        self.inner = distance.max(0.0);
        self
    }

    /// How the strength fades out to the radius.
    pub fn falloff(mut self, falloff: Falloff) -> Self {
        self.falloff = falloff;
        self
    }

    /// The layers the field is on.
    pub fn on_layers(mut self, layers: ParticleLayers) -> Self {
        self.layers = layers;
        self
    }

    /// Wind gusts: the speed varies by `amount` (`0..=1`) at `frequency`; for a point field the
    /// softening distance (`amount`).
    pub fn turbulence(mut self, amount: f32, frequency: f32) -> Self {
        self.turbulence = amount;
        self.frequency = frequency;
        self
    }

    /// How fast particles follow a wind, per second.
    pub fn coupling(mut self, per_second: f32) -> Self {
        self.coupling = per_second.max(0.0);
        self
    }

    /// A vortex's pull toward its axis, as a fraction of the swirl.
    pub fn inward(mut self, fraction: f32) -> Self {
        self.inward = fraction;
        self
    }

    fn base() -> Self {
        Self {
            kind: ForceKind::Point,
            strength: 0.0,
            direction: Vec3::Y,
            radius: None,
            inner: 0.0,
            falloff: Falloff::Linear,
            layers: ParticleLayers::ALL,
            turbulence: 0.0,
            frequency: 0.3,
            coupling: 1.5,
            inward: 0.0,
        }
    }
}

/// The frame's colliders and fields as the GPU reads them, and how many were found.
#[derive(Resource, Default, Clone)]
pub struct ParticleWorldState {
    pub(crate) world: ParticleWorld,
    colliders_found: usize,
    fields_found: usize,
    warned: bool,
}

impl ParticleWorldState {
    /// Colliders uploaded this frame.
    pub fn colliders(&self) -> usize {
        (self.world.counts.x as usize).min(MAX_COLLIDERS)
    }

    /// Force fields uploaded this frame.
    pub fn fields(&self) -> usize {
        (self.world.counts.y as usize).min(MAX_FIELDS)
    }

    /// Colliders and fields found in the world, uploaded or not (more than the limits means some
    /// were left out).
    pub fn found(&self) -> (usize, usize) {
        (self.colliders_found, self.fields_found)
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ParticleWorldState>().add_systems(
        PreUpdate,
        gather
            .in_set(ParticleSystems::Tick)
            .after(crate::arena::tick),
    );
}

/// A root entity's `Transform` is current (the propagation runs at the end of the frame, so its
/// `GlobalTransform` is a frame old, and the identity on the entity's first frame); a child's
/// `GlobalTransform` is the best there is.
fn world_transform(g: &GlobalTransform, t: Option<&Transform>, child: bool) -> GlobalTransform {
    match (t, child) {
        (Some(t), false) => GlobalTransform::from(*t),
        _ => *g,
    }
}

/// What the gather reads of a collider entity.
type ColliderRow = (
    Entity,
    &'static ParticleCollider,
    &'static GlobalTransform,
    Option<&'static Transform>,
    Has<ChildOf>,
);

fn gather(
    colliders: Query<ColliderRow>,
    fields: Query<(
        &ForceField,
        &GlobalTransform,
        Option<&Transform>,
        Has<ChildOf>,
    )>,
    mut state: ResMut<ParticleWorldState>,
    time: Res<Time>,
    mut previous: Local<HashMap<Entity, (Vec3, Quat)>>,
) {
    let dt = time.delta_secs().max(1.0e-4);
    let mut seen: HashSet<Entity> = HashSet::default();
    let mut world = ParticleWorld::default();
    let mut nc = 0usize;
    let mut nf = 0usize;
    let mut found_c = 0usize;
    let mut found_f = 0usize;
    for (entity, c, g, t, child) in &colliders {
        found_c += 1;
        if nc >= MAX_COLLIDERS {
            continue;
        }
        let g = world_transform(g, t, child);
        let (scale, rot, pos) = g.to_scale_rotation_translation();
        // The rows of the world-to-local rotation.
        let m = Mat3::from_quat(rot.normalize()).transpose();
        let (kind, size) = match c.shape {
            ColliderShape::Sphere { radius } => (
                collider_kind::SPHERE,
                Vec3::new(radius * scale.abs().max_element(), 0.0, 0.0),
            ),
            ColliderShape::Cuboid { half_extents } => {
                (collider_kind::BOX, half_extents * scale.abs())
            }
            ColliderShape::Capsule {
                radius,
                half_length,
            } => (
                collider_kind::CAPSULE,
                Vec3::new(
                    radius * scale.x.abs().max(scale.z.abs()),
                    half_length * scale.y.abs(),
                    0.0,
                ),
            ),
            ColliderShape::Plane => (collider_kind::PLANE, Vec3::ZERO),
        };
        let mut gc = GpuCollider::default();
        gc.center = pos;
        gc.kind = kind;
        gc.size = size;
        gc.layers = c.layers.0;
        gc.rx = m.row(0);
        gc.id = nc as u32;
        gc.ry = m.row(1);
        gc.tag = c.tag;
        gc.rz = m.row(2);
        gc.inverted = u32::from(c.inverted);
        // Motion since the previous frame (a first sight, or a teleport, has none).
        seen.insert(entity);
        let q = rot.normalize();
        if let Some((prev_pos, prev_rot)) = previous.get(&entity) {
            let shift = pos - *prev_pos;
            if shift.length() <= TELEPORT_DISTANCE {
                gc.shift = shift;
                gc.vel = shift / dt;
                let (axis, angle) = (q * prev_rot.inverse()).normalize().to_axis_angle();
                let angle = if angle > std::f32::consts::PI {
                    angle - std::f32::consts::TAU
                } else {
                    angle
                };
                if axis.is_finite() {
                    gc.omega = axis * angle / dt;
                }
            }
        }
        previous.insert(entity, (pos, q));
        world.colliders[nc] = gc;
        nc += 1;
    }
    for (f, g, t, child) in &fields {
        found_f += 1;
        if nf >= MAX_FIELDS {
            continue;
        }
        let g = world_transform(g, t, child);
        let (_, rot, pos) = g.to_scale_rotation_translation();
        let mut gf = GpuForceField::default();
        gf.center = pos;
        gf.kind = match f.kind {
            ForceKind::Point => field_kind::POINT,
            ForceKind::Wind => field_kind::WIND,
            ForceKind::Vortex => field_kind::VORTEX,
        };
        gf.dir = (rot * f.direction).normalize_or_zero();
        gf.strength = f.strength;
        gf.radius = f.radius.unwrap_or(0.0);
        gf.inner = f.inner;
        gf.turbulence = f.turbulence;
        gf.layers = f.layers.0;
        gf.frequency = f.frequency;
        gf.falloff = match f.falloff {
            Falloff::None => falloff_kind::NONE,
            Falloff::Linear => falloff_kind::LINEAR,
            Falloff::Smooth => falloff_kind::SMOOTH,
            Falloff::InverseSquare => falloff_kind::INVERSE_SQUARE,
        };
        gf.coupling = f.coupling;
        gf.inward = f.inward;
        world.fields[nf] = gf;
        nf += 1;
    }
    previous.retain(|e, _| seen.contains(e));
    world.counts = UVec4::new(nc as u32, nf as u32, 0, 0);
    if (found_c > MAX_COLLIDERS || found_f > MAX_FIELDS) && !state.warned {
        state.warned = true;
        warn!(
            "prism_particles: {found_c} colliders and {found_f} force fields in the world; only \
             the first {MAX_COLLIDERS} and {MAX_FIELDS} are used"
        );
    }
    state.colliders_found = found_c;
    state.fields_found = found_f;
    state.world = world;
}
