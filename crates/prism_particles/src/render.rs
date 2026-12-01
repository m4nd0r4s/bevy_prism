//! How a pool's live particles are drawn: [`ParticleRender`] and the [`ParticleMaterial`] trait.
//!
//! Renderers are **not** a new contract (decision D8): a particle renderer reuses
//! `SurfaceMaterial`. The material's `vertex()` hook places each particle's quad from the
//! instance buffer (`bevy_prism::particles::draw::billboard`) and `surface()` shades it. The
//! [`ParticleMaterial`] trait only says how the material receives the buffers the pool fills.

use std::sync::Arc;

use bevy::math::Vec4;
use bevy::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::{InstanceTransform, InstancedMaterial};
use prism_material::SurfaceMaterial;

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
/// `(rotation, life01, age, id as bits)` per instance (see `StdParticleMaterial`).
pub trait ParticleMaterial: SurfaceMaterial {
    /// Does the material read the per-particle extras? Off by default: the pool does not write
    /// them (and the draw costs what it cost in v1).
    const EXTRAS: bool = false;

    /// Binds the pool's instance buffer (called once, when the pool is created).
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>);

    /// Binds the pool's extras buffer (only called when [`Self::EXTRAS`]).
    fn set_extras(&mut self, _extras: GpuBuffer<Vec4>) {}
}

/// The v1 name of [`ParticleMaterial`], for one release. Implementing it still works (every
/// `VfxMaterial` is a `ParticleMaterial` without extras).
#[deprecated(note = "renamed to `ParticleMaterial`")]
pub trait VfxMaterial: SurfaceMaterial {
    /// Binds the effect's instance buffer (called once, when the effect is created).
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>);
}

#[allow(deprecated)]
impl<T: VfxMaterial> ParticleMaterial for T {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        VfxMaterial::set_instances(self, instances);
    }
}

type Install = dyn Fn(&mut World, &GpuBuffer<InstanceTransform>, &GpuBuffer<Vec4>) -> InstancedMaterial
    + Send
    + Sync;

/// How to draw a pool's particles.
#[derive(Clone)]
pub struct ParticleRender {
    pub(crate) install: Arc<Install>,
    pub(crate) extras: bool,
}

impl ParticleRender {
    /// Billboards (the 1×1 quad facing the camera) with the material `material`, one asset **per
    /// pool** (the pool binds its own instance buffer into it).
    pub fn billboard<M: ParticleMaterial>(material: Handle<M>) -> Self {
        Self {
            install: Arc::new(move |world, draw, extras| {
                if let Some(mut m) = world.resource_mut::<Assets<M>>().get_mut(&material) {
                    m.set_instances(draw.clone());
                    if M::EXTRAS {
                        m.set_extras(extras.clone());
                    }
                }
                InstancedMaterial::new(material.clone())
            }),
            extras: M::EXTRAS,
        }
    }
}

impl std::fmt::Debug for ParticleRender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParticleRender")
            .field("extras", &self.extras)
            .finish()
    }
}
