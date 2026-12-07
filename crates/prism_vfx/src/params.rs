//! Named, typed parameters of a [`Vfx`](crate::Vfx) and where they live on the GPU.
//!
//! A parameter has a name and one of five types ([`ParamType`]: `f32`, `vec2`, `vec3`, `vec4`,
//! color). The value a [`VfxPlayer`](crate::VfxPlayer) plays with is its own
//! (`with_param("color", ..)`), or the Vfx's default. Every parameter is **packed into the four
//! per-instance `vec4`s** that V2 already had (`in.instance.params` in WESL), in declaration
//! order and without straddling a `vec4` (a `vec3` never splits across two). The packing is part of
//! the Vfx ([`Vfx::param_slots`](crate::Vfx::param_slots)), so a module's WESL reads a parameter by
//! its slot, and two players with different values are still one dispatch.
//!
//! Besides the slots, a parameter can be **bound** (see [`Vfx`](crate::Vfx)): to a module's
//! `#[param]` field of one emitter (set-level: the module asset is shared by every player of the
//! Vfx) or to a track's field (per player).

use std::fmt;

use bevy::color::LinearRgba;
use bevy::math::{Vec2, Vec3, Vec4};
use bevy::prelude::Color;
use bevy::prelude::Reflect;
use prism_material::fields::{MatType, MatValue};
use prism_particles::fields::FieldValue;

/// A plain struct of a [`Vfx`](crate::Vfx)'s parameters, written by the game instead of
/// `with_param(name, value)` strings. A system's parameter list is data, so there is no derive:
/// implement [`named`](Self::named) by hand and let the compiler check the fields.
///
/// ```
/// use bevy::color::LinearRgba;
/// use prism_vfx::{ParamValue, VfxParams};
///
/// #[derive(Clone, Default)]
/// struct ExplosionParams {
///     color: LinearRgba,
///     intensity: f32,
/// }
///
/// impl VfxParams for ExplosionParams {
///     fn named(&self) -> Vec<(&'static str, ParamValue)> {
///         vec![("color", self.color.into()), ("intensity", self.intensity.into())]
///     }
/// }
///
/// let p = ExplosionParams { color: LinearRgba::RED, intensity: 3.0 };
/// assert_eq!(p.named()[1], ("intensity", ParamValue::Float(3.0)));
/// ```
///
/// A [`VfxPlayer`](crate::VfxPlayer) holds one: [`with_params_of`](crate::VfxPlayer::with_params_of)
/// at spawn, [`params_mut`](crate::VfxPlayer::params_mut) afterwards
/// (`player.params_mut::<ExplosionParams>().intensity = 3.0`). Its values are written to the
/// player's named parameters every frame, so they win over `with_param` for the same name; a name
/// the Vfx does not have, or a value of another type, is reported once like a named one.
pub trait VfxParams: Clone + Send + Sync + 'static {
    /// The parameters' names and values, one entry per field.
    fn named(&self) -> Vec<(&'static str, ParamValue)>;
}

/// A [`VfxParams`] with its type erased, held by a player.
pub(crate) trait ErasedParams: Send + Sync + 'static {
    fn clone_box(&self) -> Box<dyn ErasedParams>;
    fn named(&self) -> Vec<(&'static str, ParamValue)>;
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

impl<T: VfxParams> ErasedParams for T {
    fn clone_box(&self) -> Box<dyn ErasedParams> {
        Box::new(self.clone())
    }
    fn named(&self) -> Vec<(&'static str, ParamValue)> {
        VfxParams::named(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl Clone for Box<dyn ErasedParams> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

impl fmt::Debug for dyn ErasedParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.named()).finish()
    }
}

/// How many floats the per-instance parameters hold (four `vec4`s).
pub const PARAM_FLOATS: usize = 16;

/// The type of a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamType {
    /// `f32`.
    Float,
    /// `vec2<f32>`.
    Vec2,
    /// `vec3<f32>`.
    Vec3,
    /// `vec4<f32>`.
    Vec4,
    /// A linear color (`vec4<f32>` in WESL: `r, g, b, a`).
    Color,
}

impl ParamType {
    /// Floats it occupies in the per-instance parameters.
    pub const fn components(self) -> usize {
        match self {
            Self::Float => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 | Self::Color => 4,
        }
    }

    /// The name as written in a `.vfx.ron` (`Float(..)`, `Vec3(..)`, `Color(..)`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Float => "Float",
            Self::Vec2 => "Vec2",
            Self::Vec3 => "Vec3",
            Self::Vec4 => "Vec4",
            Self::Color => "Color",
        }
    }

    /// Can a value of type `value` be bound to a module field of the type `field`?
    pub fn binds_to(self, field: &MatType) -> bool {
        matches!(
            (self, field),
            (Self::Float, MatType::F32)
                | (Self::Vec2, MatType::Vec2)
                | (Self::Vec3, MatType::Vec3)
                | (Self::Vec4, MatType::Vec4)
                | (Self::Color, MatType::Color | MatType::Vec4)
                | (Self::Vec4, MatType::Color)
        )
    }
}

/// The value of a parameter.
#[derive(Clone, Copy, Debug, PartialEq, Reflect)]
pub enum ParamValue {
    /// `f32`.
    Float(f32),
    /// `vec2`.
    Vec2(Vec2),
    /// `vec3`.
    Vec3(Vec3),
    /// `vec4`.
    Vec4(Vec4),
    /// A linear color.
    Color(LinearRgba),
}

impl ParamValue {
    /// The type.
    pub const fn ty(&self) -> ParamType {
        match self {
            Self::Float(_) => ParamType::Float,
            Self::Vec2(_) => ParamType::Vec2,
            Self::Vec3(_) => ParamType::Vec3,
            Self::Vec4(_) => ParamType::Vec4,
            Self::Color(_) => ParamType::Color,
        }
    }

    /// The components, padded with zeros.
    pub fn to_vec4(&self) -> Vec4 {
        match *self {
            Self::Float(v) => Vec4::new(v, 0.0, 0.0, 0.0),
            Self::Vec2(v) => Vec4::new(v.x, v.y, 0.0, 0.0),
            Self::Vec3(v) => v.extend(0.0),
            Self::Vec4(v) => v,
            Self::Color(c) => Vec4::new(c.red, c.green, c.blue, c.alpha),
        }
    }

    /// The `f32`, if it is one.
    pub fn as_f32(&self) -> Option<f32> {
        match *self {
            Self::Float(v) => Some(v),
            _ => None,
        }
    }

    /// The color: a color, or a `vec3` (opaque) or `vec4` read as linear RGBA.
    pub fn as_color(&self) -> Option<LinearRgba> {
        match *self {
            Self::Color(c) => Some(c),
            Self::Vec4(v) => Some(LinearRgba::new(v.x, v.y, v.z, v.w)),
            Self::Vec3(v) => Some(LinearRgba::new(v.x, v.y, v.z, 1.0)),
            _ => None,
        }
    }

    /// As the value of a module `#[param]` field of type `field`, if the types agree (a color
    /// fits a `vec4` field and the other way around).
    pub fn to_field(&self, field: &MatType) -> Option<FieldValue> {
        let v = match (*self, field) {
            (Self::Float(v), MatType::F32) => MatValue::F32(v),
            (Self::Vec2(v), MatType::Vec2) => MatValue::Vec2(v),
            (Self::Vec3(v), MatType::Vec3) => MatValue::Vec3(v),
            (Self::Vec4(v), MatType::Vec4) => MatValue::Vec4(v),
            (Self::Vec4(v), MatType::Color) => MatValue::Color(LinearRgba::new(v.x, v.y, v.z, v.w)),
            (Self::Color(c), MatType::Color) => MatValue::Color(c),
            (Self::Color(c), MatType::Vec4) => {
                MatValue::Vec4(Vec4::new(c.red, c.green, c.blue, c.alpha))
            }
            _ => return None,
        };
        Some(FieldValue::Param(v))
    }

    /// Reads the components `v` (as stored in the instance slots) back as a value of type `ty`.
    pub fn from_slots(ty: ParamType, v: [f32; 4]) -> Self {
        match ty {
            ParamType::Float => Self::Float(v[0]),
            ParamType::Vec2 => Self::Vec2(Vec2::new(v[0], v[1])),
            ParamType::Vec3 => Self::Vec3(Vec3::new(v[0], v[1], v[2])),
            ParamType::Vec4 => Self::Vec4(Vec4::from_array(v)),
            ParamType::Color => Self::Color(LinearRgba::new(v[0], v[1], v[2], v[3])),
        }
    }
}

impl From<f32> for ParamValue {
    fn from(v: f32) -> Self {
        Self::Float(v)
    }
}
impl From<Vec2> for ParamValue {
    fn from(v: Vec2) -> Self {
        Self::Vec2(v)
    }
}
impl From<Vec3> for ParamValue {
    fn from(v: Vec3) -> Self {
        Self::Vec3(v)
    }
}
impl From<Vec4> for ParamValue {
    fn from(v: Vec4) -> Self {
        Self::Vec4(v)
    }
}
impl From<LinearRgba> for ParamValue {
    fn from(v: LinearRgba) -> Self {
        Self::Color(v)
    }
}
impl From<Color> for ParamValue {
    fn from(v: Color) -> Self {
        Self::Color(v.to_linear())
    }
}

/// Where a parameter sits in the per-instance `vec4`s: `in.instance.params[vec4][component]`
/// (`.x .y .z .w` in WESL), for as many components as its type has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParamSlot {
    /// Which of the four `vec4`s.
    pub vec4: usize,
    /// The first component inside it (`0` is `.x`).
    pub component: usize,
}

/// A declared parameter: its name, its default and where it lives.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDef {
    /// The name.
    pub name: String,
    /// The value a player gets unless it sets its own.
    pub default: ParamValue,
    /// Its place in the instance's four `vec4`s.
    pub slot: ParamSlot,
}

/// Why the parameters do not fit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamError {
    /// Two parameters with one name.
    Duplicate(String),
    /// More than 16 floats (four `vec4`s).
    TooMany {
        /// The parameter that did not fit.
        name: String,
        /// Floats used before it.
        used: usize,
    },
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate(n) => write!(f, "parameter `{n}` is declared twice"),
            Self::TooMany { name, used } => write!(
                f,
                "parameter `{name}` does not fit: a Vfx has {PARAM_FLOATS} floats of parameters \
                 (four vec4s) and {used} are used before it"
            ),
        }
    }
}

impl std::error::Error for ParamError {}

/// Packs `(name, default)` pairs into the four `vec4`s, in order, never splitting a value across
/// two `vec4`s.
pub fn pack(params: &[(String, ParamValue)]) -> Result<Vec<ParamDef>, ParamError> {
    let mut out: Vec<ParamDef> = Vec::with_capacity(params.len());
    let (mut vec4, mut comp) = (0usize, 0usize);
    for (name, default) in params {
        if out.iter().any(|d| &d.name == name) {
            return Err(ParamError::Duplicate(name.clone()));
        }
        let n = default.ty().components();
        if comp + n > 4 {
            vec4 += 1;
            comp = 0;
        }
        if vec4 >= 4 {
            return Err(ParamError::TooMany {
                name: name.clone(),
                used: vec4 * 4 + comp,
            });
        }
        out.push(ParamDef {
            name: name.clone(),
            default: *default,
            slot: ParamSlot {
                vec4,
                component: comp,
            },
        });
        comp += n;
        if comp >= 4 {
            vec4 += 1;
            comp = 0;
        }
    }
    Ok(out)
}

/// The current values of a Vfx's parameters for one player: the defaults with the player's own on
/// top.
#[derive(Clone, Debug, Default)]
pub struct ParamSet {
    values: Vec<(String, ParamValue)>,
}

impl ParamSet {
    /// Defaults overridden by `overrides` (a name the Vfx does not declare, or a value of another
    /// type, is ignored here; the player reports it).
    pub fn resolve(defs: &[ParamDef], overrides: &[(String, ParamValue)]) -> Self {
        let values = defs
            .iter()
            .map(|d| {
                let v = overrides
                    .iter()
                    .rev()
                    .find(|(n, v)| *n == d.name && v.ty() == d.default.ty())
                    .map_or(d.default, |(_, v)| *v);
                (d.name.clone(), v)
            })
            .collect();
        Self { values }
    }

    /// The value of `name`.
    pub fn get(&self, name: &str) -> Option<ParamValue> {
        self.values.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    /// Writes every parameter into the four `vec4`s at its slot (the rest of `slots` is kept).
    pub fn write_slots(&self, defs: &[ParamDef], slots: &mut [Vec4; 4]) {
        for d in defs {
            let Some(v) = self.get(&d.name) else { continue };
            let src = v.to_vec4();
            let dst = &mut slots[d.slot.vec4];
            for i in 0..d.default.ty().components() {
                dst[d.slot.component + i] = src[i];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: &str, v: impl Into<ParamValue>) -> (String, ParamValue) {
        (n.to_string(), v.into())
    }

    #[test]
    fn packing_never_splits_a_value() {
        let defs = pack(&[
            p("a", 1.0f32),
            p("b", Vec3::ONE),
            p("c", 2.0f32),
            p("d", LinearRgba::WHITE),
        ])
        .unwrap();
        // a: x of vec4 0; b takes the three components left in it (yzw); c starts vec4 1;
        // d needs a whole vec4 and vec4 1 is partly used: it takes vec4 2.
        assert_eq!(
            defs[0].slot,
            ParamSlot {
                vec4: 0,
                component: 0
            }
        );
        assert_eq!(
            defs[1].slot,
            ParamSlot {
                vec4: 0,
                component: 1
            }
        );
        assert_eq!(
            defs[2].slot,
            ParamSlot {
                vec4: 1,
                component: 0
            }
        );
        assert_eq!(
            defs[3].slot,
            ParamSlot {
                vec4: 2,
                component: 0
            }
        );
    }

    #[test]
    fn a_vec3_that_does_not_fit_moves_to_the_next_vec4() {
        let defs = pack(&[p("a", Vec2::ONE), p("b", Vec3::ONE)]).unwrap();
        assert_eq!(
            defs[1].slot,
            ParamSlot {
                vec4: 1,
                component: 0
            }
        );
    }

    #[test]
    fn sixteen_floats_fit_and_the_next_does_not() {
        let mut v: Vec<_> = (0..4)
            .map(|i| p(&format!("c{i}"), LinearRgba::WHITE))
            .collect();
        assert!(pack(&v).is_ok());
        v.push(p("extra", 1.0f32));
        assert!(matches!(pack(&v), Err(ParamError::TooMany { .. })));
        assert!(matches!(
            pack(&[p("a", 1.0f32), p("a", 2.0f32)]),
            Err(ParamError::Duplicate(_))
        ));
    }

    #[test]
    fn overrides_win_and_write_their_slots() {
        let defs = pack(&[p("color", LinearRgba::RED), p("scale", 1.0f32)]).unwrap();
        let set = ParamSet::resolve(&defs, &[p("scale", 3.0f32), p("color", 1.0f32)]);
        // The wrong type of override is ignored.
        assert_eq!(set.get("color"), Some(ParamValue::Color(LinearRgba::RED)));
        assert_eq!(set.get("scale"), Some(ParamValue::Float(3.0)));
        let mut slots = [Vec4::splat(9.0); 4];
        set.write_slots(&defs, &mut slots);
        assert_eq!(slots[0], Vec4::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(slots[1].x, 3.0);
        assert_eq!(slots[1].y, 9.0, "components no parameter owns are kept");
    }

    #[test]
    fn values_convert_to_module_fields() {
        let v = ParamValue::Color(LinearRgba::BLUE);
        assert!(v.to_field(&MatType::Color).is_some());
        assert!(v.to_field(&MatType::Vec4).is_some());
        assert!(v.to_field(&MatType::F32).is_none());
        assert!(ParamType::Float.binds_to(&MatType::F32));
        assert!(!ParamType::Float.binds_to(&MatType::Vec2));
    }
}
