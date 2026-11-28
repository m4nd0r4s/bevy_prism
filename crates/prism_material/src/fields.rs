//! Campos de um surface material por nome (`docs/phase-4-design.md` §2.1-2.2): o que o
//! `.mat.ron`, o inspector e o save-back leem e escrevem.
//!
//! `#[derive(SurfaceMaterial)]` implementa [`MatFields`] para todo material: o esquema
//! ([`MatFields::mat_schema`]: nomes, tipos, faixa/ui de `#[param(range, ui)]`), a leitura
//! ([`MatFields::mat_read`]) e a escrita com comparação ([`MatFields::mat_set`], que devolve
//! [`Changed::No`] sem tocar no campo quando o valor é o mesmo). Entram:
//!
//! | Atributo | Tipos aceitos | [`MatType`] |
//! |---|---|---|
//! | `#[param]` | `f32`, `u32`, `i32`, `Vec2`, `Vec3`, `Vec4`, `LinearRgba`, `Mat4` | o do tipo |
//! | `#[texture]` | `Handle<Image>`, `Option<Handle<Image>>` | [`MatType::Texture`] |
//! | `#[variant]` | `bool`, `u32`, `i32`, enum `GpuType` | o do tipo / [`MatType::Enum`] |
//! | `#[blend]` | [`Blend`] | [`MatType::Blend`] |
//!
//! Campos com outros tipos (um `#[param]` struct `GpuType`, uma textura `GpuTexture`,
//! `#[storage]`, `#[instance]`) ficam fora do esquema: vêm do `Default` do tipo (desvio 6 da
//! §0.3).

use std::fmt;

use bevy::prelude::*;

use crate::material::Blend;

/// Tipo de um campo editável por nome.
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
    /// Cor linear (`LinearRgba`, `vec4<f32>` no shader).
    Color,
    /// `mat4x4<f32>` (por colunas).
    Mat4,
    /// Variante booleana.
    Bool,
    /// Enum `GpuType` (variante pelo nome).
    Enum(&'static [(&'static str, u32)]),
    /// Textura (`Option<Handle<Image>>` se `optional`).
    Texture {
        /// Aceita `None`.
        optional: bool,
    },
    /// [`Blend`].
    Blend,
}

impl MatType {
    /// Nome curto para mensagens de erro.
    pub fn describe(&self) -> &'static str {
        match self {
            Self::F32 => "f32",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::Vec2 => "vec2",
            Self::Vec3 => "vec3",
            Self::Vec4 => "vec4",
            Self::Color => "cor",
            Self::Mat4 => "mat4",
            Self::Bool => "bool",
            Self::Enum(_) => "enum",
            Self::Texture { .. } => "textura",
            Self::Blend => "blend",
        }
    }
}

/// Valor de um campo.
#[derive(Clone, Debug, PartialEq)]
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
    /// Cor linear.
    Color(LinearRgba),
    /// `mat4x4<f32>`.
    Mat4(Mat4),
    /// Variante booleana.
    Bool(bool),
    /// Variante de enum, pelo nome.
    Enum(String),
    /// Textura (`None` = sem textura, só em campos `Option`).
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
    /// O [`MatType`] natural deste valor (enums sem a lista de variantes).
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
            Self::Texture(_) => MatType::Texture { optional: true },
            Self::Blend(_) => MatType::Blend,
        }
    }

    /// Converte para o tipo `ty` quando a conversão não perde informação: inteiros literais para
    /// `f32`, `Vec4` ↔ cor, inteiro não negativo entre `u32` e `i32`.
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
            (MatType::Texture { optional }, Self::Texture(h)) if h.is_some() || *optional => {
                Self::Texture(h.clone())
            }
            (MatType::Blend, Self::Blend(b)) => Self::Blend(*b),
            _ => return None,
        })
    }
}

/// Seção do `.mat.ron` onde um campo mora.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// `params: ( .. )`.
    Params,
    /// `textures: ( .. )`.
    Textures,
    /// `variants: ( .. )`.
    Variants,
    /// Campos do topo (`blend: ..`).
    Root,
}

impl Section {
    /// Nome no arquivo (`params`, `textures`, `variants`; `Root` não tem).
    pub fn key(self) -> Option<&'static str> {
        match self {
            Self::Params => Some("params"),
            Self::Textures => Some("textures"),
            Self::Variants => Some("variants"),
            Self::Root => None,
        }
    }
}

/// Esquema de um campo.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldSchema {
    /// Nome (o do campo Rust).
    pub name: &'static str,
    /// Seção no `.mat.ron`.
    pub section: Section,
    /// Tipo.
    pub ty: MatType,
    /// `#[param(range = a..=b)]`.
    pub range: Option<(f64, f64)>,
    /// `#[param(ui = "..")]`.
    pub ui: Option<&'static str>,
}

/// Esquema de um material (os campos editáveis por nome).
#[derive(Clone, Debug, PartialEq)]
pub struct MatSchema {
    /// `prism_generated::<nome>` (o `#[material(name)]`).
    pub name: &'static str,
    /// `std::any::type_name` do tipo Rust (`game::Rock`).
    pub type_path: &'static str,
    /// Campos, na ordem de declaração.
    pub fields: Vec<FieldSchema>,
}

impl MatSchema {
    /// O campo `name`.
    pub fn field(&self, name: &str) -> Option<&FieldSchema> {
        self.fields.iter().find(|f| f.name == name)
    }

    /// Os campos de `section`.
    pub fn section(&self, section: Section) -> impl Iterator<Item = &FieldSchema> {
        self.fields.iter().filter(move |f| f.section == section)
    }
}

/// Resultado de uma escrita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changed {
    /// O valor mudou.
    Yes,
    /// O valor já era esse; nada foi escrito.
    No,
}

/// Erro de escrita por nome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MatSetError {
    /// Nenhum campo editável com esse nome (`known`: os nomes do esquema, para "você quis dizer").
    Unknown {
        /// Nome pedido.
        name: String,
        /// Nomes conhecidos.
        known: Vec<String>,
    },
    /// Tipo incompatível.
    Type {
        /// Campo.
        name: String,
        /// Tipo esperado.
        expected: String,
        /// Valor recebido.
        got: String,
    },
}

impl fmt::Display for MatSetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { name, known } => {
                write!(f, "campo desconhecido `{name}`")?;
                if let Some(s) = prism_shader::did_you_mean(name, known.iter().map(String::as_str))
                {
                    write!(f, " (você quis dizer `{s}`?)")?;
                }
                if !known.is_empty() {
                    write!(f, "; campos: {}", known.join(", "))?;
                }
                Ok(())
            }
            Self::Type {
                name,
                expected,
                got,
            } => write!(f, "campo `{name}`: esperado {expected}, recebido {got}"),
        }
    }
}

impl std::error::Error for MatSetError {}

/// Campos editáveis por nome. Implementado por `#[derive(SurfaceMaterial)]`.
pub trait MatFields {
    /// Esquema (nomes, tipos, faixa/ui).
    fn mat_schema() -> MatSchema;
    /// Valor atual de `name`.
    fn mat_get(&self, name: &str) -> Option<MatValue>;
    /// Escreve `value` em `name` se for diferente do atual.
    fn mat_set(&mut self, name: &str, value: &MatValue) -> Result<Changed, MatSetError>;
    /// Todos os valores atuais, na ordem do esquema.
    fn mat_read(&self) -> Vec<(&'static str, MatValue)> {
        Self::mat_schema()
            .fields
            .iter()
            .filter_map(|f| self.mat_get(f.name).map(|v| (f.name, v)))
            .collect()
    }
}

/// Funções usadas pelo código gerado (não é API pública).
#[doc(hidden)]
pub mod __private {
    use super::*;

    /// Campo desconhecido.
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

    /// Escreve `v` (convertido para `ty`) em `slot` se for diferente.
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
    /// `Handle<Image>` obrigatório.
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

    /// Enum `GpuType` → valor.
    pub fn enum_get<E: prism_gpu::GpuEnum>(e: E) -> MatValue {
        MatValue::Enum(e.variant_name().to_string())
    }

    /// Valor → enum `GpuType`.
    pub fn as_enum<E: prism_gpu::GpuEnum>(v: MatValue) -> Option<E> {
        match v {
            MatValue::Enum(n) => E::VARIANTS
                .iter()
                .find(|(name, _)| *name == n)
                .and_then(|(_, x)| E::from_gpu(*x)),
            _ => None,
        }
    }

    /// Tipo de um enum `GpuType`.
    pub fn enum_type<E: prism_gpu::GpuEnum>() -> MatType {
        MatType::Enum(E::VARIANTS)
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
        assert!(
            e.to_string().contains("você quis dizer `moss_amount`"),
            "{e}"
        );
    }
}
