//! Valores do `.mat.ron` (`docs/phase-4-design.md` §2.1, tabela da gramática).
//!
//! O texto de cada valor (o trecho do `RawValue`, spike S1) passa por um parser pequeno
//! ([`Lit::parse`]) em vez do `ron::Value`: o `ron::Value` descarta o nome dos structs-tupla
//! (`Rgba(..)` e `Srgba(..)` ficariam iguais) e colapsa as chaves de structs anônimos (B15).
//! Depois o literal vira um [`MatValue`] do tipo esperado ([`to_typed`], materiais tipados) ou
//! do tipo inferido ([`infer`], `DynamicSurfaceMaterial`). [`write()`] faz o caminho inverso
//! para o save-back.

use std::fmt;

use bevy::prelude::*;
pub use prism_material::fields::{
    Changed, FieldSchema, MatFields, MatSchema, MatSetError, MatType, MatValue, Section,
};
use prism_material::material::Blend;

/// Literal RON (o subconjunto usado pelo `.mat.ron`).
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// Número (`int` = sem ponto/expoente).
    Num {
        /// Valor.
        value: f64,
        /// Escrito como inteiro.
        int: bool,
    },
    /// `true`/`false`.
    Bool(bool),
    /// `"texto"`.
    Str(String),
    /// Identificador (`None`, `High`, `Opaque`).
    Ident(String),
    /// `Nome(args)` (`Rgba(..)`, `Masked(0.5)`, `U32(8)`, `Some(..)`).
    Call(String, Vec<Lit>),
    /// `(a, b, ..)`.
    Tuple(Vec<Lit>),
}

/// Erro de valor (a posição é acrescentada por quem chama).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueError(pub String);

impl fmt::Display for ValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(msg: impl Into<String>) -> Result<T, ValueError> {
    Err(ValueError(msg.into()))
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                match self.s[self.i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(p) => self.i += p + 4,
                    None => self.i = self.s.len(),
                }
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn list(&mut self, close: u8) -> Result<Vec<Lit>, ValueError> {
        let mut out = Vec::new();
        loop {
            self.ws();
            if self.peek() == Some(close) {
                self.i += 1;
                return Ok(out);
            }
            out.push(self.lit()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(c) if c == close => {}
                _ => return err(format!("esperado `,` ou `{}`", close as char)),
            }
        }
    }

    fn lit(&mut self) -> Result<Lit, ValueError> {
        self.ws();
        let Some(c) = self.peek() else {
            return err("valor vazio");
        };
        if c == b'"' {
            let start = self.i + 1;
            let mut j = start;
            let mut out = String::new();
            while j < self.s.len() && self.s[j] != b'"' {
                if self.s[j] == b'\\' && j + 1 < self.s.len() {
                    j += 1;
                }
                j += 1;
            }
            if j >= self.s.len() {
                return err("string sem `\"` final");
            }
            let raw =
                std::str::from_utf8(&self.s[start..j]).map_err(|e| ValueError(e.to_string()))?;
            let mut chars = raw.chars();
            while let Some(ch) = chars.next() {
                if ch == '\\' {
                    match chars.next() {
                        Some('n') => out.push('\n'),
                        Some('t') => out.push('\t'),
                        Some(o) => out.push(o),
                        None => {}
                    }
                } else {
                    out.push(ch);
                }
            }
            self.i = j + 1;
            return Ok(Lit::Str(out));
        }
        if c == b'(' {
            self.i += 1;
            return Ok(Lit::Tuple(self.list(b')')?));
        }
        if c == b'-' || c == b'+' || c == b'.' || c.is_ascii_digit() {
            let start = self.i;
            self.i += 1;
            while let Some(d) = self.peek() {
                if d.is_ascii_alphanumeric()
                    || d == b'.'
                    || d == b'_'
                    || ((d == b'-' || d == b'+') && matches!(self.s[self.i - 1], b'e' | b'E'))
                {
                    self.i += 1;
                } else {
                    break;
                }
            }
            let t = std::str::from_utf8(&self.s[start..self.i])
                .unwrap_or_default()
                .replace('_', "");
            let int = !t.contains(['.', 'e', 'E']) && !t.contains("inf") && !t.contains("NaN");
            let value: f64 = t
                .parse()
                .map_err(|_| ValueError(format!("número inválido `{t}`")))?;
            return Ok(Lit::Num { value, int });
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = self.i;
            while self
                .peek()
                .is_some_and(|d| d.is_ascii_alphanumeric() || d == b'_')
            {
                self.i += 1;
            }
            let id = std::str::from_utf8(&self.s[start..self.i])
                .unwrap_or_default()
                .to_string();
            match id.as_str() {
                "true" => return Ok(Lit::Bool(true)),
                "false" => return Ok(Lit::Bool(false)),
                "inf" => {
                    return Ok(Lit::Num {
                        value: f64::INFINITY,
                        int: false,
                    });
                }
                "NaN" => {
                    return Ok(Lit::Num {
                        value: f64::NAN,
                        int: false,
                    });
                }
                _ => {}
            }
            self.ws();
            if self.peek() == Some(b'(') {
                self.i += 1;
                return Ok(Lit::Call(id, self.list(b')')?));
            }
            return Ok(Lit::Ident(id));
        }
        err(format!("valor inesperado começando em `{}`", c as char))
    }
}

impl Lit {
    /// Faz o parse de um valor completo.
    pub fn parse(text: &str) -> Result<Lit, ValueError> {
        let mut p = P {
            s: text.as_bytes(),
            i: 0,
        };
        let l = p.lit()?;
        p.ws();
        if p.i != p.s.len() {
            return err(format!(
                "texto sobrando depois do valor: `{}`",
                &text[p.i..]
            ));
        }
        Ok(l)
    }

    fn num(&self) -> Option<f64> {
        match self {
            Lit::Num { value, .. } => Some(*value),
            _ => None,
        }
    }

    fn describe(&self) -> String {
        match self {
            Lit::Num { int: true, .. } => "inteiro".into(),
            Lit::Num { .. } => "número".into(),
            Lit::Bool(_) => "bool".into(),
            Lit::Str(_) => "string".into(),
            Lit::Ident(i) => format!("`{i}`"),
            Lit::Call(n, _) => format!("`{n}(..)`"),
            Lit::Tuple(v) => format!("tupla de {}", v.len()),
        }
    }
}

fn floats(items: &[Lit], n: usize, what: &str) -> Result<Vec<f32>, ValueError> {
    if items.len() != n {
        return err(format!(
            "{what}: esperados {n} números, recebidos {}",
            items.len()
        ));
    }
    items
        .iter()
        .map(|l| {
            l.num().map(|v| v as f32).ok_or_else(|| {
                ValueError(format!(
                    "{what}: esperado número, recebido {}",
                    l.describe()
                ))
            })
        })
        .collect()
}

fn hex_color(s: &str) -> Result<LinearRgba, ValueError> {
    Srgba::hex(s)
        .map(LinearRgba::from)
        .map_err(|e| ValueError(format!("Hex(\"{s}\"): {e}")))
}

/// Cor: `Rgba(r, g, b, a)` (linear), `Srgba(r, g, b, a)`, `Srgb(r, g, b)`, `Hex("#rrggbb[aa]")`.
fn color(l: &Lit) -> Result<Option<LinearRgba>, ValueError> {
    let Lit::Call(name, args) = l else {
        return Ok(None);
    };
    Ok(Some(match name.as_str() {
        "Rgba" => {
            let v = floats(args, 4, "Rgba")?;
            LinearRgba::new(v[0], v[1], v[2], v[3])
        }
        "Srgba" => {
            let v = floats(args, 4, "Srgba")?;
            Srgba::new(v[0], v[1], v[2], v[3]).into()
        }
        "Srgb" => {
            let v = floats(args, 3, "Srgb")?;
            Srgba::rgb(v[0], v[1], v[2]).into()
        }
        "Hex" => match args.as_slice() {
            [Lit::Str(s)] => hex_color(s)?,
            _ => return err("Hex: esperado Hex(\"#rrggbb\")"),
        },
        _ => return Ok(None),
    }))
}

fn blend(l: &Lit) -> Result<Blend, ValueError> {
    Ok(match l {
        Lit::Ident(i) => match i.as_str() {
            "Opaque" => Blend::Opaque,
            "AlphaBlend" => Blend::AlphaBlend,
            "Premultiplied" => Blend::Premultiplied,
            "Additive" => Blend::Additive,
            "Multiply" => Blend::Multiply,
            "AlphaToCoverage" => Blend::AlphaToCoverage,
            "Masked" => Blend::Masked(0.5),
            other => return err(blend_help(other)),
        },
        Lit::Call(n, args) if n == "Masked" => Blend::Masked(floats(args, 1, "Masked")?[0]),
        other => return err(blend_help(&other.describe())),
    })
}

const BLENDS: &[&str] = &[
    "Opaque",
    "Masked",
    "AlphaBlend",
    "Premultiplied",
    "Additive",
    "Multiply",
    "AlphaToCoverage",
];

fn blend_help(got: &str) -> String {
    let mut s = format!("blend desconhecido {got}");
    if let Some(m) = prism_shader::did_you_mean(got.trim_matches('`'), BLENDS.iter().copied()) {
        s.push_str(&format!(" (você quis dizer `{m}`?)"));
    }
    s.push_str(&format!("; esperado: {}", BLENDS.join(", ")));
    s
}

/// Um literal de textura: o caminho (`"textures/a.png"`) ou `None`.
pub fn texture_path(l: &Lit) -> Result<Option<String>, ValueError> {
    match l {
        Lit::Str(s) => Ok(Some(s.clone())),
        Lit::Ident(i) if i == "None" => Ok(None),
        Lit::Call(n, a) if n == "Some" && a.len() == 1 => texture_path(&a[0]),
        other => err(format!(
            "textura: esperado \"caminho\" ou None, recebido {}",
            other.describe()
        )),
    }
}

/// Converte `l` para o tipo `ty` de um campo tipado. Texturas não passam por aqui (o loader
/// resolve o caminho; ver [`texture_path`]).
pub fn to_typed(l: &Lit, ty: &MatType) -> Result<MatValue, ValueError> {
    let mismatch = || {
        ValueError(format!(
            "esperado {}, recebido {}",
            ty.describe(),
            l.describe()
        ))
    };
    Ok(match ty {
        MatType::F32 => MatValue::F32(l.num().ok_or_else(mismatch)? as f32),
        MatType::U32 | MatType::I32 => {
            let v = match l {
                Lit::Num { value, int: true } => *value,
                Lit::Call(n, a) if (n == "U32" || n == "I32") && a.len() == 1 => match &a[0] {
                    Lit::Num { value, int: true } => *value,
                    _ => return Err(mismatch()),
                },
                _ => return Err(mismatch()),
            };
            if *ty == MatType::U32 {
                if !(0.0..=u32::MAX as f64).contains(&v) {
                    return err(format!("{v} fora da faixa de u32"));
                }
                MatValue::U32(v as u32)
            } else {
                if !(i32::MIN as f64..=i32::MAX as f64).contains(&v) {
                    return err(format!("{v} fora da faixa de i32"));
                }
                MatValue::I32(v as i32)
            }
        }
        MatType::Vec2 | MatType::Vec3 | MatType::Vec4 => {
            if let (MatType::Vec4, Some(c)) = (ty, color(l)?) {
                return Ok(MatValue::Vec4(c.to_vec4()));
            }
            let Lit::Tuple(items) = l else {
                return Err(mismatch());
            };
            match ty {
                MatType::Vec2 => MatValue::Vec2(Vec2::from_slice(&floats(items, 2, "vec2")?)),
                MatType::Vec3 => MatValue::Vec3(Vec3::from_slice(&floats(items, 3, "vec3")?)),
                _ => MatValue::Vec4(Vec4::from_slice(&floats(items, 4, "vec4")?)),
            }
        }
        MatType::Color => match color(l)? {
            Some(c) => MatValue::Color(c),
            None => match l {
                Lit::Tuple(items) => {
                    let v = floats(items, 4, "cor")?;
                    MatValue::Color(LinearRgba::new(v[0], v[1], v[2], v[3]))
                }
                _ => {
                    return err(format!(
                        "cor: esperado Rgba(r, g, b, a), Srgba(..), Srgb(r, g, b) ou Hex(\"#rrggbb\"), recebido {}",
                        l.describe()
                    ));
                }
            },
        },
        MatType::Mat4 => {
            let Lit::Tuple(cols) = l else {
                return Err(mismatch());
            };
            if cols.len() != 4 {
                return err("mat4: esperadas 4 colunas");
            }
            let mut a = [0f32; 16];
            for (i, c) in cols.iter().enumerate() {
                let Lit::Tuple(items) = c else {
                    return err("mat4: cada coluna é (x, y, z, w)");
                };
                a[i * 4..i * 4 + 4].copy_from_slice(&floats(items, 4, "mat4")?);
            }
            MatValue::Mat4(Mat4::from_cols_array(&a))
        }
        MatType::Bool => match l {
            Lit::Bool(b) => MatValue::Bool(*b),
            _ => return Err(mismatch()),
        },
        MatType::Enum(variants) => match l {
            Lit::Ident(i) if variants.iter().any(|(v, _)| v == i) => MatValue::Enum(i.clone()),
            Lit::Ident(i) => {
                let names = variants.iter().map(|(v, _)| *v);
                let mut s = format!("variante desconhecida `{i}`");
                if let Some(m) = prism_shader::did_you_mean(i, names.clone()) {
                    s.push_str(&format!(" (você quis dizer `{m}`?)"));
                }
                s.push_str(&format!(
                    "; esperado: {}",
                    names.collect::<Vec<_>>().join(", ")
                ));
                return err(s);
            }
            _ => return Err(mismatch()),
        },
        MatType::Blend => MatValue::Blend(blend(l)?),
        MatType::Texture { .. } => return err("textura: use a seção `textures`"),
    })
}

/// Tipo inferido do literal (`DynamicSurfaceMaterial`, §2.4): `2.0` → `f32`, tupla de 2–4 →
/// `vecN<f32>`, `Rgba/Srgba/Srgb/Hex` → cor, `U32(..)`/`I32(..)` explícitos (um inteiro nu é
/// ambíguo e vira erro), `true`/`false` → bool.
pub fn infer(l: &Lit) -> Result<MatValue, ValueError> {
    if let Some(c) = color(l)? {
        return Ok(MatValue::Color(c));
    }
    Ok(match l {
        Lit::Num { int: false, value } => MatValue::F32(*value as f32),
        Lit::Num { int: true, value } => {
            return err(format!(
                "inteiro nu `{value}` é ambíguo num material dinâmico: escreva `{value}.0` (f32), \
                 `U32({value})` ou `I32({value})`"
            ));
        }
        Lit::Call(n, a) if n == "U32" => to_typed(&Lit::Call(n.clone(), a.clone()), &MatType::U32)?,
        Lit::Call(n, a) if n == "I32" => to_typed(&Lit::Call(n.clone(), a.clone()), &MatType::I32)?,
        Lit::Tuple(items) => match items.len() {
            2 => to_typed(l, &MatType::Vec2)?,
            3 => to_typed(l, &MatType::Vec3)?,
            4 => to_typed(l, &MatType::Vec4)?,
            n => {
                return err(format!(
                    "tupla de {n}: esperado (x, y), (x, y, z) ou (x, y, z, w)"
                ));
            }
        },
        Lit::Bool(b) => MatValue::Bool(*b),
        other => return err(format!("não sei inferir o tipo de {}", other.describe())),
    })
}

/// `f32` no formato mais curto que relê igual, sempre com ponto (`1.0`, não `1`).
pub fn write_f32(x: f32) -> String {
    let s = format!("{x}");
    if s.contains(['.', 'e', 'E']) || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{s}.0")
    }
}

fn tuple(xs: &[f32]) -> String {
    let parts: Vec<String> = xs.iter().map(|x| write_f32(*x)).collect();
    format!("({})", parts.join(", "))
}

/// Escreve `v` em RON (save-back). `explicit_ints` escreve `U32(..)`/`I32(..)` (material
/// dinâmico, onde o tipo vem do literal). Texturas usam `path` (o caminho do handle).
pub fn write(v: &MatValue, explicit_ints: bool, path: Option<&str>) -> String {
    match v {
        MatValue::F32(x) => write_f32(*x),
        MatValue::U32(x) if explicit_ints => format!("U32({x})"),
        MatValue::I32(x) if explicit_ints => format!("I32({x})"),
        MatValue::U32(x) => x.to_string(),
        MatValue::I32(x) => x.to_string(),
        MatValue::Vec2(v) => tuple(&v.to_array()),
        MatValue::Vec3(v) => tuple(&v.to_array()),
        MatValue::Vec4(v) => tuple(&v.to_array()),
        MatValue::Color(c) => format!("Rgba{}", tuple(&c.to_f32_array())),
        MatValue::Mat4(m) => {
            let cols: Vec<String> = (0..4).map(|i| tuple(&m.col(i).to_array())).collect();
            format!("({})", cols.join(", "))
        }
        MatValue::Bool(b) => b.to_string(),
        MatValue::Enum(n) => n.clone(),
        MatValue::Texture(None) => "None".into(),
        MatValue::Texture(Some(_)) => match path {
            Some(p) => format!("{p:?}"),
            None => "None".into(),
        },
        MatValue::Blend(b) => match b {
            Blend::Opaque => "Opaque".into(),
            Blend::Masked(c) => format!("Masked({})", write_f32(*c)),
            Blend::AlphaBlend => "AlphaBlend".into(),
            Blend::Premultiplied => "Premultiplied".into(),
            Blend::Additive => "Additive".into(),
            Blend::Multiply => "Multiply".into(),
            Blend::AlphaToCoverage => "AlphaToCoverage".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_grammar() {
        assert_eq!(
            Lit::parse("0.3").unwrap(),
            Lit::Num {
                value: 0.3,
                int: false
            }
        );
        assert_eq!(
            Lit::parse(" 3 ").unwrap(),
            Lit::Num {
                value: 3.0,
                int: true
            }
        );
        assert_eq!(
            to_typed(
                &Lit::parse("Rgba(0.6, 0.55, 0.5, 1.0)").unwrap(),
                &MatType::Color
            )
            .unwrap(),
            MatValue::Color(LinearRgba::new(0.6, 0.55, 0.5, 1.0))
        );
        let hex = to_typed(&Lit::parse("Hex(\"#ffffff\")").unwrap(), &MatType::Color).unwrap();
        assert_eq!(hex, MatValue::Color(LinearRgba::WHITE));
        assert_eq!(
            to_typed(&Lit::parse("(1, 2.5)").unwrap(), &MatType::Vec2).unwrap(),
            MatValue::Vec2(Vec2::new(1.0, 2.5))
        );
        assert_eq!(
            to_typed(&Lit::parse("Masked(0.25)").unwrap(), &MatType::Blend).unwrap(),
            MatValue::Blend(Blend::Masked(0.25))
        );
        assert_eq!(texture_path(&Lit::parse("None").unwrap()).unwrap(), None);
        assert_eq!(
            texture_path(&Lit::parse("\"textures/a.png\"").unwrap())
                .unwrap()
                .as_deref(),
            Some("textures/a.png")
        );
        assert!(to_typed(&Lit::parse("1.5").unwrap(), &MatType::U32).is_err());
        let e = to_typed(&Lit::parse("Masekd(0.5)").unwrap(), &MatType::Blend).unwrap_err();
        assert!(e.0.contains("Masked"), "{e}");
    }

    #[test]
    fn infers_dynamic_types() {
        assert_eq!(
            infer(&Lit::parse("2.0").unwrap()).unwrap(),
            MatValue::F32(2.0)
        );
        assert_eq!(
            infer(&Lit::parse("U32(8)").unwrap()).unwrap(),
            MatValue::U32(8)
        );
        assert_eq!(
            infer(&Lit::parse("(4.0, 4.0)").unwrap()).unwrap(),
            MatValue::Vec2(Vec2::splat(4.0))
        );
        assert!(infer(&Lit::parse("8").unwrap()).is_err());
    }

    #[test]
    fn writes_round_trip() {
        for v in [
            MatValue::F32(0.9),
            MatValue::F32(1.0),
            MatValue::Vec3(Vec3::new(0.1, 2.0, -3.5)),
            MatValue::Color(LinearRgba::new(0.123_456_7, 0.5, 1.0, 1.0)),
            MatValue::Blend(Blend::Masked(0.5)),
            MatValue::Bool(true),
        ] {
            let ty = v.natural_type();
            let text = write(&v, false, None);
            let back = to_typed(&Lit::parse(&text).unwrap(), &ty).unwrap();
            assert_eq!(back, v, "{text}");
        }
        assert_eq!(write(&MatValue::F32(1.0), false, None), "1.0");
        assert_eq!(write(&MatValue::U32(8), true, None), "U32(8)");
    }
}
