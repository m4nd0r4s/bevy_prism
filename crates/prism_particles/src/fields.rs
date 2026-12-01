//! Type-erased access to the fields of a [`ParticleModule`]: the schema (which `#[param]`,
//! `#[curve]` and `#[gradient]` fields a module has, with their types and ranges), reading and
//! writing a field **by name**, and a registry of every registered module type that does the same
//! on an asset in the [`World`].
//!
//! It is what the inspector's Particles panel is built on, and what the `.vfx.ron` loader and the
//! VFX panel (V4, V6) are meant to reuse; it is `MatFields` (`prism_material::fields`) for particle
//! modules, and it shares the value types:
//!
//! | Field | [`FieldType`] | [`FieldValue`] |
//! |---|---|---|
//! | `#[param] x: f32` (`u32`, `i32`, `Vec2/3/4`, `LinearRgba`, `Mat4`) | `Param(MatType::F32 ..)` | `Param(MatValue::F32 ..)` |
//! | `#[curve] c: ParticleCurve<f32>` | `Curve` | `Curve(ParticleCurve<f32>)` |
//! | `#[gradient] g: ParticleGradient` | `Gradient` | `Gradient(ParticleGradient)` |
//!
//! A `#[param]` of another type (a `bool`, a custom `GpuType`) is left out of the schema, as in
//! `MatFields`: it keeps the value the module was built with.
//!
//! # The hook
//!
//! `#[derive(ParticleModule)]` generates three defaulted methods of the trait,
//! [`ParticleModule::fields`], [`ParticleModule::get_field`] and [`ParticleModule::set_field`]:
//! everything the derive knows about the struct, with no new derive (decision D8) and no extra
//! trait to implement. [`ParticleModuleAppExt::add_particle_module`](crate::ParticleModuleAppExt)
//! registers the type in the [`ParticleModuleRegistry`], which erases the type `M`:
//!
//! ```
//! use bevy::prelude::*;
//! use prism_particles::fields::{FieldType, FieldValue};
//! use prism_particles::prelude::*;
//!
//! #[derive(ParticleModule, Asset, TypePath, Clone)]
//! #[particles(shader = "vfx/embers.wesl", capacity = 64)]
//! struct Embers {
//!     #[param(range = 0.0..=5.0)] lift: f32,
//!     #[curve] size_over_life: ParticleCurve<f32>,
//! }
//!
//! let fields = Embers::fields();
//! assert_eq!(fields.iter().map(|f| f.name).collect::<Vec<_>>(), ["lift", "size_over_life"]);
//! assert_eq!(fields[0].range, Some((0.0, 5.0)));
//! assert_eq!(fields[1].ty, FieldType::Curve);
//!
//! let mut e = Embers { lift: 1.0, size_over_life: ParticleCurve::linear(1.0, 0.0) };
//! e.set_field("lift", &FieldValue::param(2.5f32)).unwrap();
//! assert_eq!(e.get_field("lift"), Some(FieldValue::param(2.5f32)));
//! assert!(e.set_field("lift", &FieldValue::from(ParticleCurve::constant(1.0))).is_err()); // wrong type
//! ```
//!
//! Writing goes through `Assets<M>::get_mut`, so the next frame's `params()` bakes the new curve
//! into the uniform: an edit is a uniform write, never a pipeline rebuild.

use std::fmt;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use prism_material::fields::{Changed, MatSetError, MatType, MatValue};

use crate::curve::{ParticleCurve, ParticleGradient};
use crate::module::{ParticleInfo, ParticleModule};

/// Type of a field editable by name.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldType {
    /// A `#[param]`: a small value in the params uniform.
    Param(MatType),
    /// A `#[curve]`: a `ParticleCurve<f32>` baked to a 64-sample table.
    Curve,
    /// A `#[gradient]`: a `ParticleGradient` baked to a 64-sample table.
    Gradient,
}

impl FieldType {
    /// A short description for messages (`f32`, `curve`, `gradient`).
    pub fn describe(&self) -> &'static str {
        match self {
            Self::Param(t) => t.describe(),
            Self::Curve => "curve",
            Self::Gradient => "gradient",
        }
    }
}

/// The value of a field.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// A `#[param]` value.
    Param(MatValue),
    /// A curve.
    Curve(ParticleCurve<f32>),
    /// A gradient.
    Gradient(ParticleGradient),
}

impl FieldValue {
    /// A `#[param]` value: anything `MatValue` has a `From` for (`f32`, `Vec3`, `LinearRgba`, ..).
    pub fn param(v: impl Into<MatValue>) -> Self {
        Self::Param(v.into())
    }
}

impl From<MatValue> for FieldValue {
    fn from(v: MatValue) -> Self {
        Self::Param(v)
    }
}

impl From<ParticleCurve<f32>> for FieldValue {
    fn from(c: ParticleCurve<f32>) -> Self {
        Self::Curve(c)
    }
}

impl From<ParticleGradient> for FieldValue {
    fn from(g: ParticleGradient) -> Self {
        Self::Gradient(g)
    }
}

/// Schema of a field.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
    /// The Rust field's name (also its name in the WESL module).
    pub name: &'static str,
    /// Type.
    pub ty: FieldType,
    /// `#[param(range = a..=b)]`.
    pub range: Option<(f64, f64)>,
    /// `#[param(ui = "..")]` (`"color"` for a `vec4`, `"slider"`).
    pub ui: Option<&'static str>,
}

/// Why a write by name failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldError {
    /// The asset does not exist (any more) in `Assets<M>`.
    NoAsset,
    /// The module has no such field, or the value has the wrong type.
    Set(MatSetError),
}

impl fmt::Display for FieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAsset => f.write_str("the module asset does not exist"),
            Self::Set(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for FieldError {}

impl From<MatSetError> for FieldError {
    fn from(e: MatSetError) -> Self {
        Self::Set(e)
    }
}

/// One registered module type, with the type erased: list its assets, read and write a field of
/// one of them by name.
#[derive(Clone)]
pub struct ModuleEntry {
    /// `ParticleModule::NAME` (`embers`).
    pub name: &'static str,
    /// `std::any::type_name` of the Rust type (`game::Embers`).
    pub type_path: &'static str,
    /// `ParticleModule::info()`.
    pub info: ParticleInfo,
    /// The fields, in declaration order.
    pub fields: Vec<FieldInfo>,
    assets: fn(&World) -> Vec<UntypedAssetId>,
    get: fn(&World, UntypedAssetId, &str) -> Option<FieldValue>,
    set: fn(&mut World, UntypedAssetId, &str, &FieldValue) -> Result<Changed, FieldError>,
}

impl fmt::Debug for ModuleEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleEntry")
            .field("name", &self.name)
            .field("type_path", &self.type_path)
            .field("fields", &self.fields.len())
            .finish()
    }
}

impl ModuleEntry {
    /// The entry of the module type `M`.
    pub fn of<M: ParticleModule>() -> Self {
        Self {
            name: M::NAME,
            type_path: std::any::type_name::<M>(),
            info: M::info(),
            fields: M::fields(),
            assets: |world| {
                world
                    .get_resource::<Assets<M>>()
                    .map(|a| a.ids().map(Into::into).collect())
                    .unwrap_or_default()
            },
            get: |world, id, name| {
                let id = id.try_typed::<M>().ok()?;
                world.get_resource::<Assets<M>>()?.get(id)?.get_field(name)
            },
            set: |world, id, name, value| {
                let id = id.try_typed::<M>().map_err(|_| FieldError::NoAsset)?;
                let mut assets = world.resource_mut::<Assets<M>>();
                // Compare first: `get_mut` marks the asset modified even when nothing changes.
                let asset = assets.get(id).ok_or(FieldError::NoAsset)?;
                if asset.get_field(name).as_ref() == Some(value) {
                    return Ok(Changed::No);
                }
                let mut asset = assets.get_mut(id).ok_or(FieldError::NoAsset)?;
                Ok(asset.set_field(name, value)?)
            },
        }
    }

    /// The field `name`'s schema.
    pub fn field(&self, name: &str) -> Option<&FieldInfo> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// The assets of this type, in no particular order.
    pub fn assets(&self, world: &World) -> Vec<UntypedAssetId> {
        (self.assets)(world)
    }

    /// The value of `name` in the asset `id`.
    pub fn get(&self, world: &World, id: UntypedAssetId, name: &str) -> Option<FieldValue> {
        (self.get)(world, id, name)
    }

    /// Writes `value` to `name` in the asset `id`. The next frame's simulation step bakes it into
    /// the params uniform. [`Changed::No`] when it already had that value (the asset is not
    /// marked modified).
    pub fn set(
        &self,
        world: &mut World,
        id: UntypedAssetId,
        name: &str,
        value: &FieldValue,
    ) -> Result<Changed, FieldError> {
        (self.set)(world, id, name, value)
    }
}

/// Every module type registered with `add_particle_module`, in registration order.
#[derive(Resource, Default, Debug, Clone)]
pub struct ParticleModuleRegistry {
    entries: Vec<ModuleEntry>,
}

impl ParticleModuleRegistry {
    /// The registered module types.
    pub fn entries(&self) -> &[ModuleEntry] {
        &self.entries
    }

    /// The entry named `name` (`ParticleModule::NAME`).
    pub fn find(&self, name: &str) -> Option<&ModuleEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Registers `M` (idempotent).
    pub fn register<M: ParticleModule>(&mut self) {
        if !self.entries.iter().any(|e| e.name == M::NAME) {
            self.entries.push(ModuleEntry::of::<M>());
        }
    }
}

/// Registers `M` in the app's registry, creating it if needed.
pub(crate) fn register<M: ParticleModule>(app: &mut App) {
    app.world_mut()
        .get_resource_or_init::<ParticleModuleRegistry>()
        .register::<M>();
}

/// Functions used by generated code (not public API).
#[doc(hidden)]
pub mod __private {
    use super::*;
    pub use prism_material::fields::__private::set_plain;

    fn type_error(name: &str, ty: &FieldType, v: &FieldValue) -> MatSetError {
        MatSetError::Type {
            name: name.to_string(),
            expected: ty.describe().to_string(),
            got: format!("{v:?}"),
        }
    }

    /// Unknown field.
    pub fn unknown<M: ParticleModule>(name: &str) -> MatSetError {
        MatSetError::Unknown {
            name: name.to_string(),
            known: M::fields().iter().map(|f| f.name.to_string()).collect(),
        }
    }

    /// Writes a `#[param]` value.
    pub fn set_param<T: PartialEq>(
        slot: &mut T,
        name: &str,
        ty: MatType,
        value: &FieldValue,
        conv: impl FnOnce(MatValue) -> Option<T>,
    ) -> Result<Changed, MatSetError> {
        match value {
            FieldValue::Param(v) => set_plain(slot, name, ty, v, conv),
            other => Err(type_error(name, &FieldType::Param(ty), other)),
        }
    }

    /// Writes a `#[curve]` value.
    pub fn set_curve(
        slot: &mut ParticleCurve<f32>,
        name: &str,
        value: &FieldValue,
    ) -> Result<Changed, MatSetError> {
        match value {
            FieldValue::Curve(c) if slot == c => Ok(Changed::No),
            FieldValue::Curve(c) => {
                *slot = c.clone();
                Ok(Changed::Yes)
            }
            other => Err(type_error(name, &FieldType::Curve, other)),
        }
    }

    /// Writes a `#[gradient]` value.
    pub fn set_gradient(
        slot: &mut ParticleGradient,
        name: &str,
        value: &FieldValue,
    ) -> Result<Changed, MatSetError> {
        match value {
            FieldValue::Gradient(g) if slot == g => Ok(Changed::No),
            FieldValue::Gradient(g) => {
                *slot = g.clone();
                Ok(Changed::Yes)
            }
            other => Err(type_error(name, &FieldType::Gradient, other)),
        }
    }
}
