//! Fields of a surface material by name (`docs/phase-4-design.md` §2.1-2.2): what the
//! `.mat.ron`, the inspector and save-back read and write.
//!
//! `#[derive(SurfaceMaterial)]` implements [`MatFields`] for every material: the schema
//! ([`MatFields::mat_schema`]: names, types, range/ui from `#[param(range, ui)]`), reading
//! ([`MatFields::mat_read`]) and writing with comparison ([`MatFields::mat_set`], which returns
//! [`Changed::No`] without touching the field when the value is the same). Included:
//!
//! | Attribute | Accepted types | [`MatType`] |
//! |---|---|---|
//! | `#[param]` | `f32`, `u32`, `i32`, `Vec2`, `Vec3`, `Vec4`, `LinearRgba`, `Mat4` | the type's own |
//! | `#[texture]` | `Handle<Image>`, `Option<Handle<Image>>` | [`MatType::Texture`] |
//! | `#[variant]` | `bool`, `u32`, `i32`, enum `GpuType` | the type's own / [`MatType::Enum`] |
//! | `#[blend]` | [`Blend`] | [`MatType::Blend`] |
//!
//! Fields of other types (a `#[param]` `GpuType` struct, a `GpuTexture` texture,
//! `#[storage]`, `#[instance]`) are left out of the schema: they come from the type's `Default`
//! (deviation 6 of §0.3).

use std::fmt;

use bevy::prelude::*;

use crate::material::Blend;

/// Type of a field editable by name.
#[derive(Clone, Debug, PartialEq)]
pub enum MatType {
    /// `f32`.
    F32,
    /// `u32`.
    U32,
    /// `i32`.
    I32,
    /// `vec2<f32>`.
    Vec2,
    /// `vec3<f32>`.
    Vec3,
    /// `vec4<f32>`.
    Vec4,
    /// Linear color (`LinearRgba`, `vec4<f32>` in the shader).
    Color,
    /// `mat4x4<f32>` (column-major).
    Mat4,
    /// Boolean variant.
    Bool,
    /// `GpuType` enum (variant by name).
    Enum(&'static [(&'static str, u32)]),
    /// A `#[derive(GpuType)]` struct, read and written member by member (the members whose type
    /// is a scalar, a vector or a matrix).
    Struct {
        /// The struct's name.
        name: &'static str,
        /// The editable members, in declaration order.
        members: Vec<(&'static str, MatType)>,
    },
    /// Texture (`Option<Handle<Image>>` if `optional`).
    Texture {
        /// Accepts `None`.
        optional: bool,
    },
    /// [`Blend`].
    Blend,
}

impl MatType {
    /// Short name for error messages.
    pub fn describe(&self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::Vec2 => "vec2",
            Self::Vec3 => "vec3",
            Self::Vec4 => "vec4",
            Self::Color => "color",
            Self::Mat4 => "mat4",
            Self::Bool => "bool",
            Self::Enum(_) => "enum",
            Self::Struct { .. } => "struct",
            Self::Texture { .. } => "texture",
            Self::Blend => "blend",
        }
    }
}

/// Value of a field.
#[derive(Clone, Debug, PartialEq, Reflect)]
pub enum MatValue {
    /// `f32`.
    F32(f32),
    /// `u32`.
    U32(u32),
    /// `i32`.
    I32(i32),
    /// `vec2<f32>`.
    Vec2(Vec2),
    /// `vec3<f32>`.
    Vec3(Vec3),
    /// `vec4<f32>`.
    Vec4(Vec4),
    /// Linear color.
    Color(LinearRgba),
    /// `mat4x4<f32>`.
    Mat4(Mat4),
    /// Boolean variant.
    Bool(bool),
    /// Enum variant, by name.
    Enum(String),
    /// The members of a struct param, by name (writing it changes the members it lists and
    /// leaves the others; reading it lists every editable member).
    Struct(Vec<(String, MatValue)>),
    /// Texture (`None` = no texture, only in `Option` fields).
    Texture(Option<Handle<Image>>),
    /// Blend.
    Blend(Blend),
}

macro_rules! from_value {
    ($($t:ty => $v:ident),* $(,)?) => {$(
        impl From<$t> for MatValue {
            fn from(x: $t) -> Self {
                MatValue::$v(x)
            }
        }
    )*};
}
from_value!(
    f32 => F32, u32 => U32, i32 => I32, Vec2 => Vec2, Vec3 => Vec3, Vec4 => Vec4,
    LinearRgba => Color, Mat4 => Mat4, bool => Bool, Blend => Blend,
);

impl From<Handle<Image>> for MatValue {
    fn from(h: Handle<Image>) -> Self {
        MatValue::Texture(Some(h))
    }
}

impl From<Option<Handle<Image>>> for MatValue {
    fn from(h: Option<Handle<Image>>) -> Self {
        MatValue::Texture(h)
    }
}

impl From<&str> for MatValue {
    fn from(s: &str) -> Self {
        MatValue::Enum(s.to_string())
    }
}

impl MatValue {
    /// The natural [`MatType`] of this value (enums without the variant list).
    pub fn natural_type(&self) -> MatType {
        match self {
            Self::F32(_) => MatType::F32,
            Self::U32(_) => MatType::U32,
            Self::I32(_) => MatType::I32,
            Self::Vec2(_) => MatType::Vec2,
            Self::Vec3(_) => MatType::Vec3,
            Self::Vec4(_) => MatType::Vec4,
            Self::Color(_) => MatType::Color,
            Self::Mat4(_) => MatType::Mat4,
            Self::Bool(_) => MatType::Bool,
            Self::Enum(_) => MatType::Enum(&[]),
            Self::Struct(_) => MatType::Struct {
                name: "",
                members: Vec::new(),
            },
            Self::Texture(_) => MatType::Texture { optional: true },
            Self::Blend(_) => MatType::Blend,
        }
    }

    /// Converts to type `ty` when the conversion loses no information: integer literals to
    /// `f32`, `Vec4` ↔ color, non-negative integers between `u32` and `i32`.
    pub fn coerce(&self, ty: &MatType) -> Option<MatValue> {
        Some(match (ty, self) {
            (MatType::F32, Self::F32(x)) => Self::F32(*x),
            (MatType::F32, Self::U32(x)) => Self::F32(*x as f32),
            (MatType::F32, Self::I32(x)) => Self::F32(*x as f32),
            (MatType::U32, Self::U32(x)) => Self::U32(*x),
            (MatType::U32, Self::I32(x)) => Self::U32(u32::try_from(*x).ok()?),
            (MatType::I32, Self::I32(x)) => Self::I32(*x),
            (MatType::I32, Self::U32(x)) => Self::I32(i32::try_from(*x).ok()?),
            (MatType::Vec2, Self::Vec2(v)) => Self::Vec2(*v),
            (MatType::Vec3, Self::Vec3(v)) => Self::Vec3(*v),
            (MatType::Vec4, Self::Vec4(v)) => Self::Vec4(*v),
            (MatType::Vec4, Self::Color(c)) => Self::Vec4(c.to_vec4()),
            (MatType::Color, Self::Color(c)) => Self::Color(*c),
            (MatType::Color, Self::Vec4(v)) => Self::Color(LinearRgba::from_vec4(*v)),
            (MatType::Mat4, Self::Mat4(m)) => Self::Mat4(*m),
            (MatType::Bool, Self::Bool(b)) => Self::Bool(*b),
            (MatType::Enum(vs), Self::Enum(n))
                if vs.is_empty() || vs.iter().any(|(v, _)| v == n) =>
            {
                Self::Enum(n.clone())
            }
            (MatType::Struct { .. }, Self::Struct(m)) => Self::Struct(m.clone()),
            (MatType::Texture { optional }, Self::Texture(h)) if h.is_some() || *optional => {
                Self::Texture(h.clone())
            }
            (MatType::Blend, Self::Blend(b)) => Self::Blend(*b),
            _ => return None,
        })
    }
}

/// Section of the `.mat.ron` where a field lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// `params: ( .. )`.
    Params,
    /// `textures: ( .. )`.
    Textures,
    /// `variants: ( .. )`.
    Variants,
    /// `instances: ( .. )`: the defaults of a dynamic material's `#[instance]` values.
    Instances,
    /// Top-level fields (`blend: ..`).
    Root,
}

impl Section {
    /// Name in the file (`params`, `textures`, `variants`, `instances`; `Root` has none).
    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::Params => Some("params"),
            Self::Textures => Some("textures"),
            Self::Variants => Some("variants"),
            Self::Instances => Some("instances"),
            Self::Root => None,
        }
    }
}

/// Schema of a field.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldSchema {
    /// Name (the Rust field's).
    pub name: &'static str,
    /// Section in the `.mat.ron`.
    pub section: Section,
    /// Type.
    pub ty: MatType,
    /// `#[param(range = a..=b)]`.
    pub range: Option<(f64, f64)>,
    /// `#[param(ui = "..")]`.
    pub ui: Option<&'static str>,
    /// The field's doc comment (`///` lines joined by a space, paragraphs by a blank line); empty
    /// without one. The inspector shows it as the field's tooltip.
    pub doc: &'static str,
    /// `#[param(group = "Wind")]`: the category of the Details panel (`None`: by type).
    pub group: Option<&'static str>,
}

/// Schema of a material (the fields editable by name).
#[derive(Clone, Debug, PartialEq)]
pub struct MatSchema {
    /// `prism_generated::<name>` (the `#[material(name)]`).
    pub name: &'static str,
    /// `std::any::type_name` of the Rust type (`game::Rock`).
    pub type_path: &'static str,
    /// Fields, in declaration order.
    pub fields: Vec<FieldSchema>,
}

impl MatSchema {
    /// The field `name`.
    pub fn field(&self, name: &str) -> Option<&FieldSchema> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// The fields of `section`.
    pub fn section(&self, section: Section) -> impl Iterator<Item = &FieldSchema> {
        self.fields.iter().filter(move |f| f.section == section)
    }
}

/// Result of a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// The value changed.
    Yes,
    /// The value was already that; nothing was written.
    No,
}

/// Error writing by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatSetError {
    /// No editable field with that name (`known`: the schema's names, for "did you mean").
    Unknown {
        /// Requested name.
        name: String,
        /// Known names.
        known: Vec<String>,
    },
    /// Incompatible type.
    Type {
        /// Field.
        name: String,
        /// Expected type.
        expected: String,
        /// Received value.
        got: String,
    },
}

impl fmt::Display for MatSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { name, known } => {
                write!(f, "unknown field `{name}`")?;
                if let Some(s) = prism_shader::did_you_mean(name, known.iter().map(String::as_str))
                {
                    write!(f, " (did you mean `{s}`?)")?;
                }
                if !known.is_empty() {
                    write!(f, "; fields: {}", known.join(", "))?;
                }
                Ok(())
            }
            Self::Type {
                name,
                expected,
                got,
            } => write!(f, "field `{name}`: expected {expected}, got {got}"),
        }
    }
}

impl std::error::Error for MatSetError {}

/// Fields editable by name. Implemented by `#[derive(SurfaceMaterial)]`.
pub trait MatFields {
    /// Schema (names, types, range/ui).
    fn mat_schema() -> MatSchema;
    /// Current value of `name`.
    fn mat_get(&self, name: &str) -> Option<MatValue>;
    /// Writes `value` to `name` if it differs from the current one.
    fn mat_set(&mut self, name: &str, value: &MatValue) -> Result<Changed, MatSetError>;
    /// All current values, in schema order.
    fn mat_read(&self) -> Vec<(&'static str, MatValue)> {
        Self::mat_schema()
            .fields
            .iter()
            .filter_map(|f| self.mat_get(f.name).map(|v| (f.name, v)))
            .collect()
    }
}

/// Functions used by generated code (not public API).
#[doc(hidden)]
pub mod __private {
    use super::*;

    /// Unknown field.
    pub fn unknown<M: MatFields>(name: &str) -> MatSetError {
        MatSetError::Unknown {
            name: name.to_string(),
            known: M::mat_schema()
                .fields
                .iter()
                .map(|f| f.name.to_string())
                .collect(),
        }
    }

    fn type_error(name: &str, ty: &MatType, v: &MatValue) -> MatSetError {
        MatSetError::Type {
            name: name.to_string(),
            expected: ty.describe().to_string(),
            got: format!("{v:?}"),
        }
    }

    /// Writes `v` (converted to `ty`) into `slot` if it differs.
    pub fn set_plain<T>(
        slot: &mut T,
        name: &str,
        ty: MatType,
        v: &MatValue,
        conv: impl FnOnce(MatValue) -> Option<T>,
    ) -> Result<Changed, MatSetError>
    where
        T: PartialEq,
    {
        let c = v.coerce(&ty).ok_or_else(|| type_error(name, &ty, v))?;
        let new = conv(c).ok_or_else(|| type_error(name, &ty, v))?;
        if *slot == new {
            return Ok(Changed::No);
        }
        *slot = new;
        Ok(Changed::Yes)
    }

    /// `MatValue` → `f32`, `Vec*`, ...
    pub fn as_f32(v: MatValue) -> Option<f32> {
        match v {
            MatValue::F32(x) => Some(x),
            _ => None,
        }
    }
    /// `u32`.
    pub fn as_u32(v: MatValue) -> Option<u32> {
        match v {
            MatValue::U32(x) => Some(x),
            _ => None,
        }
    }
    /// `i32`.
    pub fn as_i32(v: MatValue) -> Option<i32> {
        match v {
            MatValue::I32(x) => Some(x),
            _ => None,
        }
    }
    /// `Vec2`.
    pub fn as_vec2(v: MatValue) -> Option<Vec2> {
        match v {
            MatValue::Vec2(x) => Some(x),
            _ => None,
        }
    }
    /// `Vec3`.
    pub fn as_vec3(v: MatValue) -> Option<Vec3> {
        match v {
            MatValue::Vec3(x) => Some(x),
            _ => None,
        }
    }
    /// `Vec4`.
    pub fn as_vec4(v: MatValue) -> Option<Vec4> {
        match v {
            MatValue::Vec4(x) => Some(x),
            _ => None,
        }
    }
    /// `LinearRgba`.
    pub fn as_color(v: MatValue) -> Option<LinearRgba> {
        match v {
            MatValue::Color(x) => Some(x),
            _ => None,
        }
    }
    /// `Mat4`.
    pub fn as_mat4(v: MatValue) -> Option<Mat4> {
        match v {
            MatValue::Mat4(x) => Some(x),
            _ => None,
        }
    }
    /// `bool`.
    pub fn as_bool(v: MatValue) -> Option<bool> {
        match v {
            MatValue::Bool(x) => Some(x),
            _ => None,
        }
    }
    /// `Blend`.
    pub fn as_blend(v: MatValue) -> Option<Blend> {
        match v {
            MatValue::Blend(x) => Some(x),
            _ => None,
        }
    }
    /// Required `Handle<Image>`.
    pub fn as_image(v: MatValue) -> Option<Handle<Image>> {
        match v {
            MatValue::Texture(h) => h,
            _ => None,
        }
    }
    /// `Option<Handle<Image>>`.
    pub fn as_opt_image(v: MatValue) -> Option<Option<Handle<Image>>> {
        match v {
            MatValue::Texture(h) => Some(h),
            _ => None,
        }
    }

    /// `GpuType` enum → value.
    pub fn enum_get<E: prism_gpu::GpuEnum>(e: E) -> MatValue {
        MatValue::Enum(e.variant_name().to_string())
    }

    /// Value → `GpuType` enum.
    pub fn as_enum<E: prism_gpu::GpuEnum>(v: MatValue) -> Option<E> {
        match v {
            MatValue::Enum(n) => E::VARIANTS
                .iter()
                .find(|(name, _)| *name == n)
                .and_then(|(_, x)| E::from_gpu(*x)),
            _ => None,
        }
    }

    /// Type of a `GpuType` enum.
    pub fn enum_type<E: prism_gpu::GpuEnum>() -> MatType {
        MatType::Enum(E::VARIANTS)
    }

    // ---- struct `#[param]`s ----------------------------------------------------------------

    /// What the generated code asks about a `#[param]` of a custom type, by autoref
    /// specialization: a `#[derive(GpuType)]` struct answers with its members, any other type with
    /// nothing (the field stays out of the schema).
    pub struct Probe<T>(core::marker::PhantomData<fn() -> T>);

    impl<T> Probe<T> {
        /// The probe of `T`.
        pub fn new() -> Self {
            Self(core::marker::PhantomData)
        }
    }

    impl<T> Default for Probe<T> {
        fn default() -> Self {
            Self::new()
        }
    }

    /// The answer for a type with no members to edit (found second).
    pub trait NotAStruct<T> {
        /// The type, if `T` is a struct.
        fn schema(&self) -> Option<MatType> {
            None
        }
        /// The value, if `T` is a struct.
        fn get(&self, _: &T) -> Option<MatValue> {
            None
        }
        /// Writes the value (not a struct: the field is not in the schema, so this is not reached).
        fn set(&self, _: &mut T, name: &str, _: &MatValue) -> Result<Changed, MatSetError> {
            Err(MatSetError::Unknown {
                name: name.to_string(),
                known: Vec::new(),
            })
        }
    }

    impl<T> NotAStruct<T> for Probe<T> {}

    /// The answer for a `#[derive(GpuType)]` struct (found first).
    pub trait StructProbe<T> {
        /// The type.
        fn schema(&self) -> Option<MatType>;
        /// Every editable member.
        fn get(&self, v: &T) -> Option<MatValue>;
        /// Writes the members the value lists.
        fn set(&self, slot: &mut T, name: &str, value: &MatValue) -> Result<Changed, MatSetError>;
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
        fn schema(&self) -> Option<MatType> {
            let name = std::any::type_name::<T>()
                .rsplit("::")
                .next()
                .unwrap_or("struct");
            Some(MatType::Struct {
                name,
                members: editable::<T>()
                    .into_iter()
                    .map(|(m, ty)| (m.name, ty))
                    .collect(),
            })
        }

        fn get(&self, v: &T) -> Option<MatValue> {
            let bytes = bytemuck::bytes_of(v);
            Some(MatValue::Struct(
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

        fn set(&self, slot: &mut T, name: &str, value: &MatValue) -> Result<Changed, MatSetError> {
            let MatValue::Struct(values) = value else {
                return Err(type_error(
                    name,
                    &MatType::Struct {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coercions() {
        assert_eq!(
            MatValue::U32(3).coerce(&MatType::F32),
            Some(MatValue::F32(3.0))
        );
        assert_eq!(MatValue::I32(-1).coerce(&MatType::U32), None);
        assert_eq!(
            MatValue::Vec4(Vec4::ONE).coerce(&MatType::Color),
            Some(MatValue::Color(LinearRgba::WHITE))
        );
        assert_eq!(MatValue::F32(1.0).coerce(&MatType::Vec2), None);
        assert_eq!(
            MatValue::Texture(None).coerce(&MatType::Texture { optional: false }),
            None
        );
    }

    #[test]
    fn unknown_suggests() {
        let e = MatSetError::Unknown {
            name: "mos_amount".into(),
            known: vec!["tint".into(), "moss_amount".into()],
        };
        assert!(e.to_string().contains("did you mean `moss_amount`"), "{e}");
    }
}
