//! How a pool's live particles are drawn: [`ParticleRender`] and the [`ParticleMaterial`] trait.
//!
//! Renderers are **not** a new contract (decision D8): a particle renderer reuses
//! `SurfaceMaterial`. The material's `vertex()` hook places each particle's quad (or mesh, or
//! ribbon segment) from the buffers the pool fills, and `surface()` shades it. The hooks are
//! functions of `bevy_prism::particles::draw`: [`billboard`](ParticleRender::billboard),
//! [`stretched`](ParticleRender::stretched), [`oriented`](ParticleRender::oriented),
//! [`mesh`](ParticleRender::mesh) and [`ribbon`](ParticleRender::ribbon) say which one the pool
//! draws with, what it needs to write per particle, and which mesh it instances. The
//! [`ParticleMaterial`] trait only says how the material receives the buffers.
//!
//! | Renderer | Instances | Mesh | The vertex hook (`bevy_prism::particles::draw`) |
//! |---|---|---|---|
//! | `billboard` | one per particle | the 1x1 quad | `billboard(in, inst)`, `billboard_rotated(in, inst, rotation)` |
//! | `stretched` | one per particle | the 1x1 quad | `stretched(in, inst, vel, params)` |
//! | `oriented` | one per particle | the 1x1 quad | `oriented(in, inst, axis, rotation)` |
//! | `mesh` | one per particle | your mesh | `mesh(in, inst, axis, rotation)` |
//! | `ribbon` | one per particle **after the first of its ribbon** (the segment from the previous point) | the 1x1 quad | `ribbon(in, prev, cur, prev_group, cur_group, ...)` |

use std::sync::Arc;

use bevy::math::Vec4;
use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::{InstanceTransform, InstancedMaterial};
use prism_material::SurfaceMaterial;

/// How a renderer places a particle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ParticleShape {
    /// A quad facing the camera, turned by `rotation`.
    #[default]
    Billboard,
    /// A quad stretched along the particle's velocity (seen in the view).
    Stretched,
    /// A quad in the plane whose normal is the particle's `axis` (default `+Y`), turned by
    /// `rotation` inside the plane.
    Oriented,
    /// A mesh per particle, scaled by `size` and turned by `rotation` around `axis`.
    Mesh,
    /// A strip joining the particles that share a `ribbon_id`, in `ribbon_order`.
    Ribbon,
}

/// How a stretched particle's length follows its speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// Seconds of travel the quad shows: its length is `speed * velocity_scale` (then clamped).
    pub velocity_scale: f32,
    /// The shortest the quad gets (a slow or resting particle is a short dash, not a dot): at
    /// least the particle's `size`.
    pub min_length: f32,
    /// The longest it gets (a very fast particle does not become a needle across the screen).
    pub max_length: f32,
}

impl Default for Stretch {
    fn default() -> Self {
        Self {
            velocity_scale: 0.04,
            min_length: 0.0,
            max_length: 4.0,
        }
    }
}

/// What a renderer tells the material it draws with ([`ParticleMaterial::set_render`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderInfo {
    /// How the particles are placed.
    pub shape: ParticleShape,
    /// Stretch settings (for [`ParticleShape::Stretched`]).
    pub stretch: Stretch,
    /// Does the pool write the attributes (velocity, frame, axis, group) after the extras? Then
    /// the extras are three `vec4`s per particle: `extras[3 * i + n]`.
    pub attrs: bool,
    /// Does the particle layout have a `frame` role (the flipbook frame the particle shows)?
    pub frame_role: bool,
    /// The mesh is several meshes merged ([`ParticleRender::meshes`]): the vertex color's red
    /// channel is a piece's index, and the particle's `mesh_index` picks which one it draws.
    pub mesh_groups: bool,
    /// The ribbon's strips lie in the plane of each point's `axis` instead of facing the camera
    /// ([`ParticleRender::ribbon_flat`]).
    pub ribbon_flat: bool,
}

/// A `SurfaceMaterial` that draws a pool's particles: reads the instances
/// (`InstanceTransform`: position + size, color) from a `#[storage(read)]` that the pool binds.
///
/// ```ignore
/// #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
/// #[material(shader = "materials/spark.wesl", blend = Additive, prepass = false, shadows = false)]
/// struct Spark { #[storage(read)] instances: GpuBuffer<InstanceTransform> }
/// impl ParticleMaterial for Spark {
///     fn set_instances(&mut self, b: GpuBuffer<InstanceTransform>) { self.instances = b; }
/// }
/// ```
///
/// In WESL, `bevy_prism::particles::draw::billboard(in, spark::instances[in.instance_index])`
/// does the `vertex()`. A material that also needs the particle's rotation, life or id sets
/// [`ParticleMaterial::EXTRAS`] and binds a second `#[storage(read)]` buffer of `vec4<f32>`:
/// `(rotation, life01, age, id as bits)` per instance (see `StdParticleMaterial`). The other
/// renderers also need the **attributes** ([`ParticleMaterial::ATTRS`]): the extras are then three
/// `vec4`s per particle, `extras[3 * i + 0..3]`: the first as above, then `(velocity, frame)` and
/// `(axis, group as bits)`.
pub trait ParticleMaterial: SurfaceMaterial {
    /// Does the material read the per-particle extras? Off by default: the pool does not write
    /// them (and the draw costs what it cost in v1).
    const EXTRAS: bool = false;

    /// Does the material read the attributes (velocity, frame, axis, group) after the extras?
    /// Needed by every renderer but the billboard (and by a billboard that shows the layout's
    /// `frame` role). Implies [`Self::EXTRAS`].
    const ATTRS: bool = false;

    /// Binds the pool's instance buffer (called once, when the pool is created).
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>);

    /// Binds the pool's extras buffer (only called when [`Self::EXTRAS`] or [`Self::ATTRS`]).
    fn set_extras(&mut self, _extras: GpuBuffer<Vec4>) {}

    /// Tells the material how it is drawn (called once, when the pool is created, after the
    /// buffers are bound): a material with variants per shape (`StdParticleMaterial`) picks its
    /// one here. A material that only serves one renderer ignores it.
    fn set_render(&mut self, _info: &RenderInfo) {}
}

/// The material asset each live pool draws with, by the asset's id: the pool's draw buffer. A
/// `ParticleMaterial` asset holds **one** pool's buffers, so a handle given to two pools would have
/// the second pool's buffers under both draws (prism-3xc.25: only one of them was drawn).
#[derive(Resource, Default)]
struct MaterialOwners(
    std::collections::HashMap<bevy::asset::UntypedAssetId, bevy::asset::UntypedAssetId>,
);

/// The asset a pool binds its buffers into: the handle it was given, unless another live pool
/// already owns that asset, in which case the pool gets its own copy (and a warning says so: a
/// later change to the shared asset reaches only its first pool).
fn own_material<M: ParticleMaterial>(
    world: &mut World,
    given: &Handle<M>,
    buffers: &DrawBuffers,
) -> Handle<M> {
    let key = given.id().untyped();
    let taken = world
        .get_resource_or_init::<MaterialOwners>()
        .0
        .get(&key)
        .copied()
        .is_some_and(|b| b != buffers.draw.id().untyped() && prism_gpu::buffer_alive(world, b));
    if !taken {
        world
            .resource_mut::<MaterialOwners>()
            .0
            .insert(key, buffers.draw.id().untyped());
        return given.clone();
    }
    let copy = world.resource::<Assets<M>>().get(given).cloned();
    match copy {
        Some(c) => {
            warn!(
                "two particle pools were given the same material asset ({}): each pool binds \
                 its own buffers into its material, so the second draws with a copy (a later \
                 change to the shared asset reaches only the first); give each pool its own asset",
                std::any::type_name::<M>()
            );
            world.resource_mut::<Assets<M>>().add(c)
        }
        None => given.clone(),
    }
}

/// What the pool hands to a renderer when it installs the material.
pub(crate) struct DrawBuffers {
    pub draw: GpuBuffer<InstanceTransform>,
    pub extras: GpuBuffer<Vec4>,
}

type Install = dyn Fn(&mut World, &DrawBuffers, &RenderInfo) -> InstancedMaterial + Send + Sync;

/// How to draw a pool's particles. Build it with [`billboard`](Self::billboard),
/// [`stretched`](Self::stretched), [`oriented`](Self::oriented), [`mesh`](Self::mesh) or
/// [`ribbon`](Self::ribbon); each takes the material **per pool** (the pool binds its own buffers
/// into it).
#[derive(Clone)]
pub struct ParticleRender {
    pub(crate) install: Arc<Install>,
    pub(crate) shape: ParticleShape,
    pub(crate) stretch: Stretch,
    pub(crate) mesh: Option<Handle<Mesh>>,
    /// Several meshes merged into one (see [`ParticleRender::meshes`]): the sources.
    pub(crate) merged: Option<Vec<Handle<Mesh>>>,
    /// A ribbon whose strips lie in a plane ([`ParticleRender::ribbon_flat`]).
    pub(crate) flat: bool,
    /// The material reads the extras / the attributes.
    pub(crate) extras: bool,
    pub(crate) attrs: bool,
    /// Identity of the renderer for [`Emitter::structure_key`](crate::Emitter::structure_key): by
    /// default the closure that installs the material (clones of one renderer are the same), or a
    /// key the data path gives.
    pub(crate) key: Option<u64>,
}

/// Where a renderer's material comes from.
enum MaterialSource<M: Asset> {
    /// An asset the caller made (one **per pool**: the pool binds its buffers into it).
    Handle(Handle<M>),
    /// A value: the pool makes its own asset from it when it is created (what a `.vfx.ron` gives,
    /// where one emitter type is one pool).
    Value(M),
}

impl ParticleRender {
    fn new<M: ParticleMaterial>(
        material: MaterialSource<M>,
        shape: ParticleShape,
        stretch: Stretch,
        mesh: Option<Handle<Mesh>>,
    ) -> Self {
        Self {
            install: Arc::new(move |world, buffers, info| {
                let handle = match &material {
                    MaterialSource::Handle(h) => own_material(world, h, buffers),
                    MaterialSource::Value(v) => world.resource_mut::<Assets<M>>().add(v.clone()),
                };
                if let Some(mut m) = world.resource_mut::<Assets<M>>().get_mut(&handle) {
                    m.set_instances(buffers.draw.clone());
                    if M::EXTRAS || M::ATTRS {
                        m.set_extras(buffers.extras.clone());
                    }
                    m.set_render(info);
                }
                InstancedMaterial::new(handle)
            }),
            shape,
            stretch,
            mesh,
            merged: None,
            flat: false,
            extras: M::EXTRAS || M::ATTRS,
            attrs: M::ATTRS,
            key: None,
        }
    }

    /// Gives the renderer an identity for [`Emitter::structure_key`](crate::Emitter::structure_key):
    /// two renderers with the same key count as the same. A `.vfx.ron` loader keys a renderer by the
    /// text it was built from, so reloading an unchanged material does not restart the effect.
    pub fn with_key(mut self, key: u64) -> Self {
        self.key = Some(key);
        self
    }

    /// The renderer's identity (see [`with_key`](Self::with_key)).
    pub(crate) fn identity(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        match self.key {
            Some(k) => k.hash(&mut h),
            None => (Arc::as_ptr(&self.install) as *const () as usize).hash(&mut h),
        }
        (self.shape as u8).hash(&mut h);
        self.flat.hash(&mut h);
        self.stretch.velocity_scale.to_bits().hash(&mut h);
        self.stretch.min_length.to_bits().hash(&mut h);
        self.stretch.max_length.to_bits().hash(&mut h);
        if let Some(m) = &self.mesh {
            m.id().hash(&mut h);
        }
        for m in self.merged.iter().flatten() {
            m.id().hash(&mut h);
        }
        h.finish()
    }

    /// A renderer of `shape` that draws with `material`, a **value**: the pool makes its own
    /// asset from a copy when it is created. For the data path (a `.vfx.ron` names a material;
    /// the loader builds the value). `mesh` is the mesh a [`ParticleShape::Mesh`] renderer
    /// instances; `stretch` the settings of a [`ParticleShape::Stretched`] one.
    ///
    /// # Panics
    ///
    /// If `shape` is not a billboard and the material does not read the attributes.
    pub fn from_value<M: ParticleMaterial>(
        shape: ParticleShape,
        material: M,
        stretch: Stretch,
        mesh: Option<Handle<Mesh>>,
    ) -> Self {
        if shape != ParticleShape::Billboard {
            Self::attributed::<M>(match shape {
                ParticleShape::Stretched => "stretched",
                ParticleShape::Oriented => "oriented",
                ParticleShape::Mesh => "mesh",
                _ => "ribbon",
            });
        }
        Self::new(MaterialSource::Value(material), shape, stretch, mesh)
    }

    /// Billboards (the 1×1 quad facing the camera) with the material `material`, one asset **per
    /// pool**: a handle given to two pools is copied for the second, with a warning.
    pub fn billboard<M: ParticleMaterial>(material: Handle<M>) -> Self {
        Self::new(
            MaterialSource::Handle(material),
            ParticleShape::Billboard,
            Stretch::default(),
            None,
        )
    }

    /// Quads stretched along the particle's velocity (sparks, rain): the length is
    /// `speed * stretch.velocity_scale` clamped to `[min_length, max_length]`, the width is the
    /// particle's `size`. Needs a layout with a `velocity` and a material with
    /// [`ParticleMaterial::ATTRS`] (`StdParticleMaterial` is one).
    ///
    /// # Panics
    ///
    /// If the material does not read the attributes.
    pub fn stretched<M: ParticleMaterial>(material: Handle<M>, stretch: Stretch) -> Self {
        Self::attributed::<M>("stretched");
        Self::new(
            MaterialSource::Handle(material),
            ParticleShape::Stretched,
            stretch,
            None,
        )
    }

    /// Quads in the plane whose normal is the particle's `axis` role (`+Y` without one), turned
    /// by `rotation` inside the plane: shockwave rings, ground decals, sparks on a surface.
    ///
    /// # Panics
    ///
    /// If the material does not read the attributes.
    pub fn oriented<M: ParticleMaterial>(material: Handle<M>) -> Self {
        Self::attributed::<M>("oriented");
        Self::new(
            MaterialSource::Handle(material),
            ParticleShape::Oriented,
            Stretch::default(),
            None,
        )
    }

    /// One `mesh` per particle, scaled by `size` and turned by `rotation` around `axis` (debris,
    /// leaves, shell casings). The particle's `mesh_index` role reaches the vertex hook as the
    /// `group` of the attributes (to pick between meshes merged into one).
    ///
    /// # Panics
    ///
    /// If the material does not read the attributes.
    pub fn mesh<M: ParticleMaterial>(mesh: Handle<Mesh>, material: Handle<M>) -> Self {
        Self::attributed::<M>("mesh");
        Self::new(
            MaterialSource::Handle(material),
            ParticleShape::Mesh,
            Stretch::default(),
            Some(mesh),
        )
    }

    /// Several meshes in **one** draw (debris of three shapes, leaves of two): the meshes are
    /// merged into one, and each particle draws the piece its layout's `#[particle(mesh_index)]`
    /// names (`0` is the first mesh, `1` the second, ...; an index past the last draws nothing).
    /// `StdParticleMaterial` does the selection itself; a custom material's vertex hook calls
    /// `bevy_prism::particles::draw::mesh_group(in, inst, axis, rotation, group)` with the
    /// `group` of the attributes instead of `mesh(..)`.
    ///
    /// Every particle pays the vertex work of **all** the meshes (the ones it did not pick
    /// collapse to a point and rasterize to nothing), so this suits a few light meshes. The merged
    /// mesh is built once the sources are loaded; it keeps normals, UVs and tangents when every
    /// mesh has them (normals and UVs are otherwise filled in, tangents dropped) and replaces the
    /// vertex color.
    ///
    /// # Panics
    ///
    /// If `meshes` is empty, or the material does not read the attributes.
    pub fn meshes<M: ParticleMaterial>(
        meshes: impl IntoIterator<Item = Handle<Mesh>>,
        material: Handle<M>,
    ) -> Self {
        Self::attributed::<M>("meshes");
        let sources: Vec<Handle<Mesh>> = meshes.into_iter().collect();
        assert!(
            !sources.is_empty(),
            "ParticleRender::meshes needs at least one mesh"
        );
        let mut r = Self::new(
            MaterialSource::Handle(material),
            ParticleShape::Mesh,
            Stretch::default(),
            None,
        );
        r.merged = Some(sources);
        r
    }

    /// Ribbons: the particles that share a `ribbon_id` are sorted by `ribbon_order` and joined by
    /// strips (trails, sword swipes, lightning), the width is each point's `size`, and the UVs run
    /// along the length. The layout needs the `ribbon_id` and `ribbon_order` roles, and the type
    /// is ordered by them, not by depth: a ribbon type ignores `ParticleSort` and cannot collide.
    ///
    /// # Panics
    ///
    /// If the material does not read the attributes.
    pub fn ribbon<M: ParticleMaterial>(material: Handle<M>) -> Self {
        Self::attributed::<M>("ribbon");
        Self::new(
            MaterialSource::Handle(material),
            ParticleShape::Ribbon,
            Stretch::default(),
            None,
        )
    }

    /// Ribbons whose strips **lie in a plane** instead of facing the camera: the plane's normal is
    /// each point's `axis` role (`+Y` without one), so a sword swipe, a skid mark or a trail on
    /// the ground keeps its orientation however the camera moves (seen edge-on it is a line). Like
    /// [`ribbon`](Self::ribbon) in every other way: the layout needs `ribbon_id` and
    /// `ribbon_order`, the width is the point's `size`.
    ///
    /// # Panics
    ///
    /// If the material does not read the attributes.
    pub fn ribbon_flat<M: ParticleMaterial>(material: Handle<M>) -> Self {
        let mut r = Self::ribbon(material);
        r.flat = true;
        r
    }

    /// Makes a ribbon renderer's strips lie in a plane (see [`ribbon_flat`](Self::ribbon_flat));
    /// for a renderer built from a value (the data path). Ignored by the other shapes.
    pub fn flat(mut self) -> Self {
        self.flat = self.shape == ParticleShape::Ribbon;
        self
    }

    /// Makes a mesh renderer draw several meshes in one (see [`meshes`](Self::meshes)); for a
    /// renderer built from a value (the data path). Ignored by the other shapes.
    pub fn with_pieces(mut self, meshes: impl IntoIterator<Item = Handle<Mesh>>) -> Self {
        if self.shape == ParticleShape::Mesh {
            let pieces: Vec<Handle<Mesh>> = meshes.into_iter().collect();
            if !pieces.is_empty() {
                self.mesh = None;
                self.merged = Some(pieces);
            }
        }
        self
    }

    fn attributed<M: ParticleMaterial>(renderer: &str) {
        assert!(
            M::ATTRS,
            "ParticleRender::{renderer}: `{}` does not read the particle attributes (velocity, \
             frame, axis, group): set `const ATTRS: bool = true` in its `ParticleMaterial` impl \
             and bind a `#[storage(read)] extras: GpuBuffer<Vec4>`",
            std::any::type_name::<M>()
        );
    }

    /// How the particles are placed.
    pub fn shape(&self) -> ParticleShape {
        self.shape
    }

    /// What the pool writes per drawn particle besides the instance: `0` nothing, `1` the extras,
    /// `3` the extras and the attributes. A billboard only needs the attributes to show the
    /// layout's `frame` role.
    pub(crate) fn extras_mode(&self, frame_role: bool) -> u32 {
        match self.shape {
            ParticleShape::Billboard if self.attrs && frame_role => 3,
            ParticleShape::Billboard if self.extras => 1,
            ParticleShape::Billboard => 0,
            _ => 3,
        }
    }
}

impl std::fmt::Debug for ParticleRender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParticleRender")
            .field("shape", &self.shape)
            .field("extras", &self.extras)
            .finish()
    }
}
