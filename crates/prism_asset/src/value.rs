//! `.mat.ron` values (`docs/phase-4-design.md` §2.1, grammar table).
//!
//! The text of each value (the `RawValue` slice, spike S1) goes through a small parser
//! ([`Lit::parse`]) instead of `ron::Value`: `ron::Value` drops the name of tuple structs
//! (`Rgba(..)` and `Srgba(..)` would look the same) and collapses the keys of anonymous structs
//! (B15). The literal then becomes a [`MatValue`] of the expected type ([`to_typed`], typed
//! materials) or of the inferred type ([`infer`], `DynamicSurfaceMaterial`). [`write()`] does the
//! reverse for save-back.

use std::fmt;

use bevy::prelude::*;
pub use prism_material::fields::{
    Changed, FieldSchema, MatFields, MatSchema, MatSetError, MatType, MatValue, Section,
};
use prism_material::material::Blend;

/// RON literal (the subset used by `.mat.ron`).
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// Number (`int` = no point/exponent).
    Num {
        /// Value.
        value: f64,
        /// Written as an integer.
        int: bool,
    },
    /// `true`/`false`.
    Bool(bool),
    /// `"text"`.
    Str(String),
    /// Identifier (`None`, `High`, `Opaque`).
    Ident(String),
    /// `Name(args)` (`Rgba(..)`, `Masked(0.5)`, `U32(8)`, `Some(..)`).
    Call(String, Vec<Lit>),
    /// `(a, b, ..)`.
    Tuple(Vec<Lit>),
    /// `(name: value, ..)`: an anonymous struct (a `GpuType` struct param).
    Struct(Vec<(String, Lit)>),
}

/// Value error (the caller adds the position).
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
                _ => return err(format!("expected `,` or `{}`", close as char)),
            }
        }
    }

    /// After a `(`: is the next thing `identifier :` (an anonymous struct)?
    fn struct_ahead(&mut self) -> bool {
        let at = self.i;
        self.ws();
        let start = self.i;
        while self
            .peek()
            .is_some_and(|d| d.is_ascii_alphanumeric() || d == b'_')
        {
            self.i += 1;
        }
        let ident = self.i > start && !self.s[start].is_ascii_digit();
        self.ws();
        let yes = ident && self.peek() == Some(b':');
        self.i = at;
        yes
    }

    /// The `name: value, ..` entries of a struct after its `(`, up to the closing `)`.
    fn fields(&mut self) -> Result<Lit, ValueError> {
        let mut out = Vec::new();
        loop {
            self.ws();
            if self.peek() == Some(b')') {
                self.i += 1;
                return Ok(Lit::Struct(out));
            }
            let start = self.i;
            while self
                .peek()
                .is_some_and(|d| d.is_ascii_alphanumeric() || d == b'_')
            {
                self.i += 1;
            }
            if self.i == start {
                return err("expected a field name");
            }
            let name = String::from_utf8_lossy(&self.s[start..self.i]).into_owned();
            self.ws();
            if self.peek() != Some(b':') {
                return err(format!("expected `:` after `{name}`"));
            }
            self.i += 1;
            out.push((name, self.lit()?));
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b')') => {}
                _ => return err("expected `,` or `)`"),
            }
        }
    }

    fn lit(&mut self) -> Result<Lit, ValueError> {
        self.ws();
        let Some(c) = self.peek() else {
            return err("empty value");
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
                return err("string without a closing `\"`");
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
            if self.struct_ahead() {
                return self.fields();
            }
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
                .map_err(|_| ValueError(format!("invalid number `{t}`")))?;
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
        err(format!("unexpected value starting at `{}`", c as char))
    }
}

impl Lit {
    /// Parses a complete value.
    pub fn parse(text: &str) -> Result<Lit, ValueError> {
        let mut p = P {
            s: text.as_bytes(),
            i: 0,
        };
        let l = p.lit()?;
        p.ws();
        if p.i != p.s.len() {
            return err(format!("trailing text after the value: `{}`", &text[p.i..]));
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
            Lit::Num { int: true, .. } => "integer".into(),
            Lit::Num { .. } => "number".into(),
            Lit::Bool(_) => "bool".into(),
            Lit::Str(_) => "string".into(),
            Lit::Ident(i) => format!("`{i}`"),
            Lit::Call(n, _) => format!("`{n}(..)`"),
            Lit::Tuple(v) => format!("tuple of {}", v.len()),
            Lit::Struct(_) => "struct".into(),
        }
    }
}

fn floats(items: &[Lit], n: usize, what: &str) -> Result<Vec<f32>, ValueError> {
    if items.len() != n {
        return err(format!("{what}: expected {n} numbers, got {}", items.len()));
    }
    items
        .iter()
        .map(|l| {
            l.num().map(|v| v as f32).ok_or_else(|| {
                ValueError(format!("{what}: expected a number, got {}", l.describe()))
            })
        })
        .collect()
}

fn hex_color(s: &str) -> Result<LinearRgba, ValueError> {
    Srgba::hex(s)
        .map(LinearRgba::from)
        .map_err(|e| ValueError(format!("Hex(\"{s}\"): {e}")))
}

/// Color: `Rgba(r, g, b, a)` (linear), `Srgba(r, g, b, a)`, `Srgb(r, g, b)`, `Hex("#rrggbb[aa]")`.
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
            _ => return err("Hex: expected Hex(\"#rrggbb\")"),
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
    let mut s = format!("unknown blend {got}");
    if let Some(m) = prism_shader::did_you_mean(got.trim_matches('`'), BLENDS.iter().copied()) {
        s.push_str(&format!(" (did you mean `{m}`?)"));
    }
    s.push_str(&format!("; expected: {}", BLENDS.join(", ")));
    s
}

/// A texture literal: the path (`"textures/a.png"`) or `None`.
pub fn texture_path(l: &Lit) -> Result<Option<String>, ValueError> {
    match l {
        Lit::Str(s) => Ok(Some(s.clone())),
        Lit::Ident(i) if i == "None" => Ok(None),
        Lit::Call(n, a) if n == "Some" && a.len() == 1 => texture_path(&a[0]),
        other => err(format!(
            "texture: expected \"path\" or None, got {}",
            other.describe()
        )),
    }
}

/// Converts `l` to the type `ty` of a typed field. Textures don't go through here (the loader
/// resolves the path; see [`texture_path`]).
pub fn to_typed(l: &Lit, ty: &MatType) -> Result<MatValue, ValueError> {
    let mismatch = || ValueError(format!("expected {}, got {}", ty.describe(), l.describe()));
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
                    return err(format!("{v} out of range for u32"));
                }
                MatValue::U32(v as u32)
            } else {
                if !(i32::MIN as f64..=i32::MAX as f64).contains(&v) {
                    return err(format!("{v} out of range for i32"));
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
                    let v = floats(items, 4, "color")?;
                    MatValue::Color(LinearRgba::new(v[0], v[1], v[2], v[3]))
                }
                _ => {
                    return err(format!(
                        "color: expected Rgba(r, g, b, a), Srgba(..), Srgb(r, g, b) or Hex(\"#rrggbb\"), got {}",
                        l.describe()
                    ));
                }
            },
        },
        MatType::Mat4 => {
            // `((x, y, z, w), (..), (..), (..))`, or `Mat4(c0, c1, c2, c3)` (a dynamic material).
            let cols = match l {
                Lit::Tuple(cols) => cols,
                Lit::Call(n, cols) if n == "Mat4" => cols,
                _ => return Err(mismatch()),
            };
            if cols.len() != 4 {
                return err("mat4: expected 4 columns");
            }
            let mut a = [0f32; 16];
            for (i, c) in cols.iter().enumerate() {
                let Lit::Tuple(items) = c else {
                    return err("mat4: each column is (x, y, z, w)");
                };
                a[i * 4..i * 4 + 4].copy_from_slice(&floats(items, 4, "mat4")?);
            }
            MatValue::Mat4(Mat4::from_cols_array(&a))
        }
        MatType::Struct { name, members } => {
            let Lit::Struct(entries) = l else {
                return Err(mismatch());
            };
            let mut out = Vec::new();
            for (k, v) in entries {
                let Some((_, mty)) = members.iter().find(|(m, _)| m == k) else {
                    let names = members.iter().map(|(m, _)| *m);
                    let mut s = format!("`{name}` has no member `{k}`");
                    if let Some(m) = prism_shader::did_you_mean(k, names.clone()) {
                        s.push_str(&format!(" (did you mean `{m}`?)"));
                    }
                    s.push_str(&format!(
                        "; members: {}",
                        names.collect::<Vec<_>>().join(", ")
                    ));
                    return err(s);
                };
                let v = to_typed(v, mty).map_err(|e| ValueError(format!("{name}.{k}: {e}")))?;
                out.push((k.clone(), v));
            }
            MatValue::Struct(out)
        }
        MatType::Bool => match l {
            Lit::Bool(b) => MatValue::Bool(*b),
            _ => return Err(mismatch()),
        },
        MatType::Enum(variants) => match l {
            Lit::Ident(i) if variants.iter().any(|(v, _)| v == i) => MatValue::Enum(i.clone()),
            Lit::Ident(i) => {
                let names = variants.iter().map(|(v, _)| *v);
                let mut s = format!("unknown variant `{i}`");
                if let Some(m) = prism_shader::did_you_mean(i, names.clone()) {
                    s.push_str(&format!(" (did you mean `{m}`?)"));
                }
                s.push_str(&format!(
                    "; expected: {}",
                    names.collect::<Vec<_>>().join(", ")
                ));
                return err(s);
            }
            _ => return Err(mismatch()),
        },
        MatType::Blend => MatValue::Blend(blend(l)?),
        MatType::Texture { .. } => return err("texture: use the `textures` section"),
    })
}

/// Type inferred from the literal (`DynamicSurfaceMaterial`, §2.4): `2.0` → `f32`, tuple of 2–4
/// → `vecN<f32>`, `Rgba/Srgba/Srgb/Hex` → color, explicit `U32(..)`/`I32(..)` (a bare integer
/// is ambiguous and becomes an error), `true`/`false` → bool.
pub fn infer(l: &Lit) -> Result<MatValue, ValueError> {
    if let Some(c) = color(l)? {
        return Ok(MatValue::Color(c));
    }
    Ok(match l {
        Lit::Num { int: false, value } => MatValue::F32(*value as f32),
        Lit::Num { int: true, value } => {
            return err(format!(
                "bare integer `{value}` is ambiguous in a dynamic material: write `{value}.0` (f32), \
                 `U32({value})` or `I32({value})`"
            ));
        }
        Lit::Call(n, _) if n == "Mat4" => to_typed(l, &MatType::Mat4)?,
        Lit::Call(n, a) if n == "U32" => to_typed(&Lit::Call(n.clone(), a.clone()), &MatType::U32)?,
        Lit::Call(n, a) if n == "I32" => to_typed(&Lit::Call(n.clone(), a.clone()), &MatType::I32)?,
        Lit::Tuple(items) => match items.len() {
            2 => to_typed(l, &MatType::Vec2)?,
            3 => to_typed(l, &MatType::Vec3)?,
            4 => to_typed(l, &MatType::Vec4)?,
            n => {
                return err(format!(
                    "tuple of {n}: expected (x, y), (x, y, z) or (x, y, z, w)"
                ));
            }
        },
        Lit::Bool(b) => MatValue::Bool(*b),
        other => return err(format!("cannot infer the type of {}", other.describe())),
    })
}

/// `f32` in the shortest form that reads back identically, always with a point (`1.0`, not `1`).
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

/// Writes `v` as RON (save-back). `explicit_ints` writes `U32(..)`/`I32(..)` (dynamic material,
/// where the type comes from the literal). Textures use `path` (the handle's path).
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
            // A dynamic material infers the type from the literal: `Mat4(..)` says it is a matrix
            // (a bare tuple of tuples would be none of the vector forms).
            if explicit_ints {
                format!("Mat4({})", cols.join(", "))
            } else {
                format!("({})", cols.join(", "))
            }
        }
        MatValue::Struct(members) => {
            let parts: Vec<String> = members
                .iter()
                .map(|(k, v)| format!("{k}: {}", write(v, explicit_ints, None)))
                .collect();
            format!("({})", parts.join(", "))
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
