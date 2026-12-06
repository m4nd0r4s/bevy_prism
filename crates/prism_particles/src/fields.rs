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
//! | `#[param] x: f32` (`u32`, `i32`, `bool`, `Vec2/3/4`, `LinearRgba`, `Mat4`) | `Param(MatType::F32 ..)` | `Param(MatValue::F32 ..)` |
//! | `#[param] s: Settings` (a `#[derive(GpuType)]` struct) | `Struct { members, .. }` | `Struct([(member, MatValue)])` |
//! | `#[texture] t: Handle<Image>` | `Param(MatType::Texture { .. })` | `Param(MatValue::Texture(Some(..)))` |
//! | `#[curve] c: ParticleCurve<f32>` | `Curve` | `Curve(ParticleCurve<f32>)` |
//! | `#[curve] c: ParticleCurve<Vec2>` / `<Vec3>` | `CurveVec2` / `CurveVec3` | `CurveVec2(..)` / `CurveVec3(..)` |
//! | `#[gradient] g: ParticleGradient` | `Gradient` | `Gradient(ParticleGradient)` |
//!
//! A `bool` is a `u32` in the params uniform (0 or 1) and a `bool` here. A struct is read and
//! written **member by member** (the members whose type is a scalar, a vector or a matrix; an
//! array or a nested struct member keeps the value the module was built with, as does a
//! `#[param]` of a type with no schema at all, like `[f32; 3]`). A [`FieldInfo`] has the field's
//! doc comment ([`FieldInfo::doc`]) and a serde description ([`FieldInfo::serde_description`],
//! [`ModuleEntry::ron_template`]) for the inspector's "add field" and for `.vfx.ron` templates.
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
use std::marker::PhantomData;

use bevy::asset::{LoadContext, UntypedAssetId};
use bevy::prelude::*;
use prism_material::fields::{Changed, MatSetError, MatType, MatValue};

use crate::curve::{ParticleCurve, ParticleGradient};
use crate::emitter::Emitter;
use crate::module::{ParticleInfo, ParticleModule};

/// Type of a field editable by name.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldType {
    /// A `#[param]`: a small value in the params uniform.
    Param(MatType),
    /// A `#[curve]`: a `ParticleCurve<f32>` baked to a table ([`FieldInfo::samples`] samples).
    Curve,
    /// A `#[curve]` of `ParticleCurve<Vec2>`.
    CurveVec2,
    /// A `#[curve]` of `ParticleCurve<Vec3>`.
    CurveVec3,
    /// A `#[gradient]`: a `ParticleGradient` baked to a table ([`FieldInfo::samples`] samples).
    Gradient,
    /// A `#[param]` of a `#[derive(GpuType)]` struct, read and written by member.
    Struct {
        /// The struct's name.
        name: &'static str,
        /// The members that can be edited (scalars, vectors and matrices), in declaration order.
        members: Vec<StructMember>,
    },
}

/// A member of a [`FieldType::Struct`].
#[derive(Clone, Debug, PartialEq)]
pub struct StructMember {
    /// The member's name.
    pub name: &'static str,
    /// Its type.
    pub ty: MatType,
}

impl FieldType {
    /// A short description for messages (`f32`, `curve`, `gradient`).
    pub fn describe(&self) -> &'static str {
        match self {
            Self::Param(t) => t.describe(),
            Self::Curve => "curve",
            Self::CurveVec2 => "vec2 curve",
            Self::CurveVec3 => "vec3 curve",
            Self::Gradient => "gradient",
            Self::Struct { .. } => "struct",
        }
    }
}

impl FieldType {
    /// How a value of this type is written in a `.vfx.ron` (`params: (speed: 14.0, ..)`): a
    /// template for messages and for the inspector's "add field".
    pub fn ron_syntax(&self) -> &'static str {
        match self {
            Self::Param(t) => match t {
                MatType::F32 => "1.0",
                MatType::U32 | MatType::I32 => "1",
                MatType::Vec2 => "(x, y)",
                MatType::Vec3 => "(x, y, z)",
                MatType::Vec4 => "(x, y, z, w)",
                MatType::Color => "Rgba(r, g, b, a)",
                MatType::Mat4 => "(16 numbers, column-major)",
                MatType::Bool => "true",
                MatType::Texture { .. } => "\"textures/noise.png\"",
                _ => "a value",
            },
            Self::Curve => "Keys([(0.0, 1.0), (1.0, 0.0)])",
            Self::CurveVec2 => "Keys([(0.0, (1.0, 1.0)), (1.0, (0.0, 0.0))])",
            Self::CurveVec3 => "Keys([(0.0, (1.0, 1.0, 1.0)), (1.0, (0.0, 0.0, 0.0))])",
            Self::Struct { .. } => "(member: value, ..)",
            Self::Gradient => {
                "Keys([(0.0, Rgba(1.0, 1.0, 1.0, 1.0)), (1.0, Rgba(0.0, 0.0, 0.0, 0.0))])"
            }
        }
    }
}

impl FieldType {
    /// Like [`ron_syntax`](Self::ron_syntax), and a struct lists its members
    /// (`(speed: 1.0, dir: (x, y, z))`).
    pub fn ron_template(&self) -> String {
        match self {
            Self::Struct { members, .. } if !members.is_empty() => {
                let inner: Vec<String> = members
                    .iter()
                    .map(|m| {
                        format!(
                            "{}: {}",
                            m.name,
                            FieldType::Param(m.ty.clone()).ron_syntax()
                        )
                    })
                    .collect();
                format!("({})", inner.join(", "))
            }
            other => other.ron_syntax().to_string(),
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
    /// A curve of `vec2` values.
    CurveVec2(ParticleCurve<Vec2>),
    /// A curve of `vec3` values.
    CurveVec3(ParticleCurve<Vec3>),
    /// A gradient.
    Gradient(ParticleGradient),
    /// The members of a struct `#[param]`, by name. Writing it changes the members it lists and
    /// leaves the others; reading it lists every editable member.
    Struct(Vec<(String, MatValue)>),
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

impl From<ParticleCurve<Vec2>> for FieldValue {
    fn from(c: ParticleCurve<Vec2>) -> Self {
        Self::CurveVec2(c)
    }
}

impl From<ParticleCurve<Vec3>> for FieldValue {
    fn from(c: ParticleCurve<Vec3>) -> Self {
        Self::CurveVec3(c)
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
    /// The field's doc comment (`///` lines joined by a space, paragraphs by a blank line); empty
    /// without one.
    pub doc: &'static str,
    /// `#[param(group = "Motion")]` (also on `#[curve]`, `#[gradient]` and `#[texture]`): the
    /// category of the Details panel; `None` groups by type.
    pub group: Option<&'static str>,
    /// Samples of the baked table of a `#[curve]` or `#[gradient]` (`#[curve(samples = N)]`, 64
    /// by default); 0 for a `#[param]`.
    pub samples: u32,
}

impl FieldInfo {
    /// How a `.vfx.ron` writes this field's value, for the inspector's "add field" and for
    /// generated templates: the type, the range, a sample value and the doc comment.
    ///
    /// ```
    /// # use prism_particles::fields::{FieldInfo, FieldType};
    /// # use prism_material::fields::MatType;
    /// let f = FieldInfo {
    ///     name: "lift", ty: FieldType::Param(MatType::F32), range: Some((0.0, 5.0)), ui: None,
    ///     doc: "How fast it rises.", group: None, samples: 0,
    /// };
    /// assert_eq!(f.serde_description(), "lift: f32 in 0..=5, written `1.0`: How fast it rises.");
    /// assert_eq!(f.ron_line(), "lift: 1.0,");
    /// ```
    pub fn serde_description(&self) -> String {
        let mut s = format!("{}: {}", self.name, self.ty.describe());
        if let Some((a, b)) = self.range {
            s.push_str(&format!(" in {a}..={b}"));
        }
        if self.samples > 0 {
            s.push_str(&format!(" ({} samples)", self.samples));
        }
        s.push_str(&format!(", written `{}`", self.ty.ron_template()));
        if !self.doc.is_empty() {
            s.push_str(": ");
            s.push_str(self.doc);
        }
        s
    }

    /// The line a `.vfx.ron` `params: (..)` would have for this field, with a sample value
    /// (`lift: 1.0,`).
    pub fn ron_line(&self) -> String {
        format!("{}: {},", self.name, self.ty.ron_template())
    }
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

/// Why [`ModuleEntry::construct`] failed: the field that did not take its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstructError {
    /// The field.
    pub field: String,
    /// Why (unknown name, wrong type).
    pub error: MatSetError,
}

impl fmt::Display for ConstructError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "field `{}`: {}", self.field, self.error)
    }
}

impl std::error::Error for ConstructError {}

/// Builds a module asset (`M::default()` with the fields set), adds it to a loader's context as
/// the labeled asset `label` and returns an [`Emitter`] of it.
type Construct =
    fn(&mut LoadContext<'_>, &str, &[(String, FieldValue)]) -> Result<Emitter, ConstructError>;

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
    /// The module's particle layout (the struct a shader graph's `spawn()` and `update()` return
    /// and the attributes it lists, `LayoutDesc::attributes()`).
    pub layout: crate::layout::LayoutDesc,
    /// The `#[param]` fields a `Vfx` can bind per instance (`ParticleModule::bindable_params`).
    pub bindable: Vec<(&'static str, u32)>,
    assets: fn(&World) -> Vec<UntypedAssetId>,
    get: fn(&World, UntypedAssetId, &str) -> Option<FieldValue>,
    set: fn(&mut World, UntypedAssetId, &str, &FieldValue) -> Result<Changed, FieldError>,
    construct: Option<Construct>,
    default_field: Option<fn(&str) -> Option<FieldValue>>,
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
            layout: <M::Layout as crate::layout::ParticleLayout>::desc(),
            bindable: M::bindable_params(),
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
            construct: None,
            default_field: None,
        }
    }

    /// The entry of `M`, which can also be **built by name** ([`construct`](Self::construct)): the
    /// module has a `Default`, so a `.vfx.ron` can name it with `type:`.
    pub fn of_default<M: ParticleModule + Default>() -> Self {
        let mut e = Self::of::<M>();
        e.construct = Some(|ctx, label, fields| {
            let mut m = M::default();
            for (name, value) in fields {
                m.set_field(name, value).map_err(|error| ConstructError {
                    field: name.clone(),
                    error,
                })?;
            }
            let handle = ctx.add_labeled_asset(label.to_string(), m);
            Ok(Emitter::new(handle))
        });
        e.default_field = Some(|name| M::default().get_field(name));
        e
    }

    /// The value `name` has in `M::default()`: what a `.vfx.ron` that does not write the field
    /// gets (for a module registered with a `Default`; save-back compares against it).
    pub fn default_field(&self, name: &str) -> Option<FieldValue> {
        self.default_field.and_then(|f| f(name))
    }

    /// Can [`construct`](Self::construct) build this module?
    pub fn can_construct(&self) -> bool {
        self.construct.is_some()
    }

    /// Builds a module of this type from `M::default()` and `fields` (by name), adds it to
    /// `ctx` as the labeled asset `label` (a loader's context: the asset lives and reloads with
    /// the file) and returns an [`Emitter`] of it. `None` if the entry was registered without a
    /// `Default` (see [`ParticleModuleRegistry::register_default`]).
    pub fn construct(
        &self,
        ctx: &mut LoadContext<'_>,
        label: &str,
        fields: &[(String, FieldValue)],
    ) -> Option<Result<Emitter, ConstructError>> {
        self.construct.map(|f| f(ctx, label, fields))
    }

    /// The module's name, its Rust type name without the path, and its full path: what a
    /// `.vfx.ron` `type:` may say.
    pub fn names(&self) -> [&str; 3] {
        let short = self.type_path.rsplit("::").next().unwrap_or(self.type_path);
        [self.name, short, self.type_path]
    }

    /// Does `type_name` (a `.vfx.ron` `type:`) name this module?
    pub fn matches(&self, type_name: &str) -> bool {
        self.names().contains(&type_name)
    }

    /// A `.vfx.ron` `module:` template for this module: `type:` and every field with a sample
    /// value, the doc comment and the type above it (what the inspector's "add field" would
    /// insert, and what a generated starting file is made of).
    ///
    /// ```text
    /// module: (
    ///     type: "embers",
    ///     params: (
    ///         // lift: f32 in 0..=5, written `1.0`: How fast it rises.
    ///         lift: 1.0,
    ///     ),
    /// ),
    /// ```
    pub fn ron_template(&self) -> String {
        let mut s = format!("module: (\n    type: \"{}\",\n    params: (\n", self.name);
        for f in &self.fields {
            s.push_str(&format!("        // {}\n", f.serde_description()));
            s.push_str(&format!("        {}\n", f.ron_line()));
        }
        s.push_str("    ),\n),");
        s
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

    /// Registers `M` so it can also be built by name (`.vfx.ron` `type:`); upgrades an entry
    /// registered without a `Default`. Idempotent.
    pub fn register_default<M: ParticleModule + Default>(&mut self) {
        match self.entries.iter_mut().find(|e| e.name == M::NAME) {
            Some(e) if e.construct.is_some() => {}
            Some(e) => *e = ModuleEntry::of_default::<M>(),
            None => self.entries.push(ModuleEntry::of_default::<M>()),
        }
    }

    /// The entry a `.vfx.ron` `type:` names: the module's name, its Rust type name or its path.
    pub fn find_type(&self, type_name: &str) -> Option<&ModuleEntry> {
        self.entries.iter().find(|e| e.matches(type_name))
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

    /// Writes a `#[texture]` value (a handle; `None` is refused: the module needs its texture).
    pub fn set_texture(
        slot: &mut Handle<Image>,
        name: &str,
        value: &FieldValue,
    ) -> Result<Changed, MatSetError> {
        match value {
            FieldValue::Param(MatValue::Texture(Some(h))) if slot == h => Ok(Changed::No),
            FieldValue::Param(MatValue::Texture(Some(h))) => {
                *slot = h.clone();
                Ok(Changed::Yes)
            }
            other => Err(type_error(
                name,
                &FieldType::Param(MatType::Texture { optional: false }),
                other,
            )),
        }
    }

    /// Writes a `#[curve]` value of `vec2`s.
    pub fn set_curve_vec2(
        slot: &mut ParticleCurve<Vec2>,
        name: &str,
        value: &FieldValue,
    ) -> Result<Changed, MatSetError> {
        match value {
            FieldValue::CurveVec2(c) if slot == c => Ok(Changed::No),
            FieldValue::CurveVec2(c) => {
                *slot = c.clone();
                Ok(Changed::Yes)
            }
            other => Err(type_error(name, &FieldType::CurveVec2, other)),
        }
    }

    /// Writes a `#[curve]` value of `vec3`s.
    pub fn set_curve_vec3(
        slot: &mut ParticleCurve<Vec3>,
        name: &str,
        value: &FieldValue,
    ) -> Result<Changed, MatSetError> {
        match value {
            FieldValue::CurveVec3(c) if slot == c => Ok(Changed::No),
            FieldValue::CurveVec3(c) => {
                *slot = c.clone();
                Ok(Changed::Yes)
            }
            other => Err(type_error(name, &FieldType::CurveVec3, other)),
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

    // ---- struct `#[param]`s ----------------------------------------------------------------

    /// What the generated code asks about a `#[param]` of a custom type, by autoref
    /// specialization: a `#[derive(GpuType)]` struct answers with its members, any other type
    /// with nothing.
    pub struct Probe<T>(PhantomData<fn() -> T>);

    impl<T> Probe<T> {
        /// The probe of `T`.
        pub fn new() -> Self {
            Self(PhantomData)
        }
    }

    impl<T> Default for Probe<T> {
        fn default() -> Self {
            Self::new()
        }
    }

    /// The answer for a type with no members to edit (found second).
    pub trait NotAStruct<T> {
        /// The schema, if the type is a struct.
        fn schema(&self) -> Option<FieldType> {
            None
        }
        /// The value, if the type is a struct.
        fn get(&self, _: &T) -> Option<FieldValue> {
            None
        }
        /// Writes the value (not a struct: the field is not in the schema, so this is not reached).
        fn set(&self, _: &mut T, name: &str, _: &FieldValue) -> Result<Changed, MatSetError> {
            Err(MatSetError::Unknown {
                name: name.to_string(),
                known: Vec::new(),
            })
        }
    }

    impl<T> NotAStruct<T> for Probe<T> {}

    /// The answer for a `#[derive(GpuType)]` struct (found first).
    pub trait StructProbe<T> {
        /// The schema.
        fn schema(&self) -> Option<FieldType>;
        /// Every editable member.
        fn get(&self, v: &T) -> Option<FieldValue>;
        /// Writes the members the value lists.
        fn set(&self, slot: &mut T, name: &str, value: &FieldValue)
        -> Result<Changed, MatSetError>;
    }

    /// A member's `MatType`, from its WGSL type and size.
    fn member_type(wgsl: &str, size: usize) -> Option<MatType> {
        Some(match (wgsl, size) {
            ("f32", 4) => MatType::F32,
            ("u32", 4) => MatType::U32,
            ("i32", 4) => MatType::I32,
            ("vec2<f32>", 8) => MatType::Vec2,
            ("vec3<f32>", 12 | 16) => MatType::Vec3,
            ("vec4<f32>", 16) => MatType::Vec4,
            ("mat4x4<f32>", 64) => MatType::Mat4,
            _ => return None,
        })
    }

    fn read_member(bytes: &[u8], ty: &MatType) -> MatValue {
        let f = |i: usize| f32::from_ne_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        match ty {
            MatType::F32 => MatValue::F32(f(0)),
            MatType::U32 => MatValue::U32(u32::from_ne_bytes(bytes[..4].try_into().unwrap())),
            MatType::I32 => MatValue::I32(i32::from_ne_bytes(bytes[..4].try_into().unwrap())),
            MatType::Vec2 => MatValue::Vec2(Vec2::new(f(0), f(1))),
            MatType::Vec3 => MatValue::Vec3(Vec3::new(f(0), f(1), f(2))),
            MatType::Vec4 => MatValue::Vec4(Vec4::new(f(0), f(1), f(2), f(3))),
            _ => {
                let mut m = [0.0f32; 16];
                for (i, v) in m.iter_mut().enumerate() {
                    *v = f(i);
                }
                MatValue::Mat4(Mat4::from_cols_array(&m))
            }
        }
    }

    /// Writes `value` into `out` (the member's bytes) if it has the member's type.
    fn write_member(out: &mut [u8], ty: &MatType, value: &MatValue) -> bool {
        let mut put = |floats: &[f32]| {
            for (i, v) in floats.iter().enumerate() {
                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_ne_bytes());
            }
        };
        match (ty, value) {
            (MatType::F32, MatValue::F32(v)) => put(&[*v]),
            (MatType::U32, MatValue::U32(v)) => out[..4].copy_from_slice(&v.to_ne_bytes()),
            (MatType::I32, MatValue::I32(v)) => out[..4].copy_from_slice(&v.to_ne_bytes()),
            (MatType::Vec2, MatValue::Vec2(v)) => put(&v.to_array()),
            (MatType::Vec3, MatValue::Vec3(v)) => put(&v.to_array()),
            (MatType::Vec4, MatValue::Vec4(v)) => put(&v.to_array()),
            (MatType::Vec4, MatValue::Color(c)) => put(&[c.red, c.green, c.blue, c.alpha]),
            (MatType::Mat4, MatValue::Mat4(m)) => put(&m.to_cols_array()),
            _ => return false,
        }
        true
    }

    fn editable<T: prism_gpu::GpuStruct>() -> Vec<(prism_gpu::GpuMember, MatType)> {
        T::members()
            .into_iter()
            .filter_map(|m| member_type(&m.wgsl, m.size).map(|t| (m, t)))
            .collect()
    }

    impl<T: prism_gpu::GpuStruct> StructProbe<T> for &Probe<T> {
        fn schema(&self) -> Option<FieldType> {
            let members: Vec<StructMember> = editable::<T>()
                .into_iter()
                .map(|(m, ty)| StructMember { name: m.name, ty })
                .collect();
            Some(FieldType::Struct {
                name: std::any::type_name::<T>()
                    .rsplit("::")
                    .next()
                    .unwrap_or("struct"),
                members,
            })
        }

        fn get(&self, v: &T) -> Option<FieldValue> {
            let bytes = bytemuck::bytes_of(v);
            Some(FieldValue::Struct(
                editable::<T>()
                    .into_iter()
                    .map(|(m, ty)| {
                        (
                            m.name.to_string(),
                            read_member(&bytes[m.offset..m.offset + m.size], &ty),
                        )
                    })
                    .collect(),
            ))
        }

        fn set(
            &self,
            slot: &mut T,
            name: &str,
            value: &FieldValue,
        ) -> Result<Changed, MatSetError> {
            let FieldValue::Struct(values) = value else {
                return Err(type_error(
                    name,
                    &FieldType::Struct {
                        name: "struct",
                        members: Vec::new(),
                    },
                    value,
                ));
            };
            let members = editable::<T>();
            let mut next = *slot;
            let bytes = bytemuck::bytes_of_mut(&mut next);
            for (member, v) in values {
                let Some((m, ty)) = members.iter().find(|(m, _)| m.name == member) else {
                    return Err(MatSetError::Unknown {
                        name: format!("{name}.{member}"),
                        known: members.iter().map(|(m, _)| m.name.to_string()).collect(),
                    });
                };
                if !write_member(&mut bytes[m.offset..m.offset + m.size], ty, v) {
                    return Err(MatSetError::Type {
                        name: format!("{name}.{member}"),
                        expected: ty.describe().to_string(),
                        got: format!("{v:?}"),
                    });
                }
            }
            if bytemuck::bytes_of(&next) == bytemuck::bytes_of(slot) {
                return Ok(Changed::No);
            }
            *slot = next;
            Ok(Changed::Yes)
        }
    }
}
