//! Parsing a `.mat.ron` with the position of each value (`docs/phase-4-design.md` §2.1, spike S1).
//!
//! The document is an anonymous struct `( key: value, .. )`. Read with `deserialize_struct`,
//! `ron 0.12.3` yields keys and values as `&RawValue` **borrowed from the input**: the offset of
//! each value is the pointer of `RawValue::trim()` minus the input's pointer. The `params`,
//! `textures`, `variants` and `ui` sections are re-read the same way (the slices still point into
//! the same string). Save-back ([`crate::ron_doc`]) replaces only those slices.

use std::fmt;
use std::ops::Range;

use ron::value::RawValue;
use serde::de::{Deserializer, MapAccess, Visitor};

use crate::value::{Lit, ValueError};

/// Keys accepted at the top level of a `.mat.ron`.
pub const ROOT_KEYS: &[&str] = &[
    "type",
    "parent",
    "shader",
    "graph",
    "name",
    "model",
    "blend",
    "cull",
    "reads_scene_color",
    "prepass",
    "shadows",
    "oit",
    "depth_bias",
    "double_sided",
    "fog",
    "depth_write",
    "depth_test",
    "render_method",
    "sort_bias",
    "features",
    "globals",
    "params",
    "textures",
    "variants",
    "instances",
    "ui",
];

/// Maximum depth of the `parent` chain (§2.3).
pub const MAX_DEPTH: usize = 16;

/// A `key: value` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Key.
    pub key: &'a str,
    /// Text of the value (trimmed).
    pub value: &'a str,
    /// Position of [`Self::value`] in the document.
    pub span: Range<usize>,
    /// Position of the key in the document.
    pub key_span: Range<usize>,
}

impl Entry<'_> {
    /// The value as a literal.
    pub fn lit(&self) -> Result<Lit, ValueError> {
        Lit::parse(self.value)
    }
}

/// A section (`params: ( .. )`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionDoc<'a> {
    /// The section's top-level entry.
    pub entry: Entry<'a>,
    /// The entries inside it.
    pub fields: Vec<Entry<'a>>,
}

/// A parsed `.mat.ron`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatDoc<'a> {
    /// The whole text.
    pub src: &'a str,
    /// Top-level entries, in file order.
    pub root: Vec<Entry<'a>>,
    /// `params`.
    pub params: Option<SectionDoc<'a>>,
    /// `textures`.
    pub textures: Option<SectionDoc<'a>>,
    /// `variants`.
    pub variants: Option<SectionDoc<'a>>,
    /// `instances`.
    pub instances: Option<SectionDoc<'a>>,
    /// `ui`.
    pub ui: Option<SectionDoc<'a>>,
}

/// Parse error with line and column (1-based).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocError {
    /// Message.
    pub message: String,
    /// Line.
    pub line: usize,
    /// Column.
    pub col: usize,
}

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.message)
    }
}

/// Line and column (1-based) of byte `offset` in `src`.
pub fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let before = &src[..offset.min(src.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

pub(crate) fn doc_err(src: &str, offset: usize, message: impl Into<String>) -> DocError {
    let (line, col) = line_col(src, offset);
    DocError {
        message: message.into(),
        line,
        col,
    }
}

/// `( key: value, .. )` with borrowed keys and `RawValue`s.
struct Fields<'a>(Vec<(&'a str, &'a RawValue)>);

impl<'de> serde::Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Fields<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an anonymous struct `( key: value, .. )`")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(k) = map.next_key::<&'de str>()? {
                    let v = map.next_value::<&'de RawValue>()?;
                    out.push((k, v));
                }
                Ok(Fields(out))
            }
        }
        d.deserialize_struct("Fields", &[], V)
    }
}

fn offset(src: &str, sub: &str) -> usize {
    sub.as_ptr() as usize - src.as_ptr() as usize
}

/// Reads `text` (a slice of `src`) as an anonymous struct.
pub(crate) fn fields<'a>(src: &'a str, text: &'a str) -> Result<Vec<Entry<'a>>, DocError> {
    let base = offset(src, text);
    let parsed: Fields<'a> = ron::Options::default().from_str(text).map_err(|e| {
        let pos = e.span.start;
        // ron's `Position` is 1-based (line, column) relative to `text`.
        let rel = text
            .split_inclusive('\n')
            .take(pos.line.saturating_sub(1))
            .map(str::len)
            .sum::<usize>()
            + pos.col.saturating_sub(1);
        doc_err(src, base + rel.min(text.len()), e.code.to_string())
    })?;
    let mut out = Vec::new();
    for (k, v) in parsed.0 {
        let value = v.trim().get_ron();
        let start = offset(src, value);
        let kstart = offset(src, k);
        if out.iter().any(|e: &Entry<'_>| e.key == k) {
            return Err(doc_err(src, kstart, format!("duplicate key `{k}`")));
        }
        out.push(Entry {
            key: k,
            value,
            span: start..start + value.len(),
            key_span: kstart..kstart + k.len(),
        });
    }
    Ok(out)
}

impl<'a> MatDoc<'a> {
    /// Parses `src`. Unknown top-level keys are an error with "did you mean".
    pub fn parse(src: &'a str) -> Result<Self, DocError> {
        let root = fields(src, src)?;
        let mut doc = MatDoc {
            src,
            root: Vec::new(),
            params: None,
            textures: None,
            variants: None,
            instances: None,
            ui: None,
        };
        for e in &root {
            if !ROOT_KEYS.contains(&e.key) {
                let mut msg = format!("unknown key `{}`", e.key);
                if let Some(s) = prism_shader::did_you_mean(e.key, ROOT_KEYS.iter().copied()) {
                    msg.push_str(&format!(" (did you mean `{s}`?)"));
                }
                msg.push_str(&format!("; keys: {}", ROOT_KEYS.join(", ")));
                return Err(doc_err(src, e.key_span.start, msg));
            }
            let section = |e: &Entry<'a>| -> Result<SectionDoc<'a>, DocError> {
                if !e.value.starts_with('(') {
                    return Err(doc_err(
                        src,
                        e.span.start,
                        format!("`{}` must be `( name: value, .. )`", e.key),
                    ));
                }
                Ok(SectionDoc {
                    entry: e.clone(),
                    fields: fields(src, e.value)?,
                })
            };
            match e.key {
                "params" => doc.params = Some(section(e)?),
                "textures" => doc.textures = Some(section(e)?),
                "variants" => doc.variants = Some(section(e)?),
                "instances" => doc.instances = Some(section(e)?),
                "ui" => doc.ui = Some(section(e)?),
                _ => {}
            }
        }
        doc.root = root;
        Ok(doc)
    }

    /// Top-level entry `key`.
    pub fn get(&self, key: &str) -> Option<&Entry<'a>> {
        self.root.iter().find(|e| e.key == key)
    }

    /// Top-level string value (`type`, `parent`, `shader`, `name`).
    pub fn string(&self, key: &str) -> Result<Option<String>, DocError> {
        let Some(e) = self.get(key) else {
            return Ok(None);
        };
        match e.lit() {
            Ok(Lit::Str(s)) => Ok(Some(s)),
            _ => Err(doc_err(
                self.src,
                e.span.start,
                format!("`{key}` must be a string (\"..\")"),
            )),
        }
    }

    /// The section `key` (`params`, `textures`, `variants`, `instances`, `ui`).
    pub fn section(&self, key: &str) -> Option<&SectionDoc<'a>> {
        match key {
            "params" => self.params.as_ref(),
            "textures" => self.textures.as_ref(),
            "variants" => self.variants.as_ref(),
            "instances" => self.instances.as_ref(),
            "ui" => self.ui.as_ref(),
            _ => None,
        }
    }

    /// Error positioned at `offset`.
    pub fn error_at(&self, offset: usize, message: impl Into<String>) -> DocError {
        doc_err(self.src, offset, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROCK: &str = r#"// assets/materials/rock.mat.ron
(
    type: "game::Rock",                     // TypePath or the name
    params: (
        tint: Rgba(0.6, 0.55, 0.5, 1.0),    // color
        moss_amount: 0.3, /* moss */
    ),
    textures: ( albedo: "textures/rock_a.png", moss: None ),
    variants: ( triplanar: true ),
    blend: Masked(0.5),
)
"#;

    #[test]
    fn spans_point_into_the_source() {
        let d = MatDoc::parse(ROCK).unwrap();
        assert_eq!(d.string("type").unwrap().as_deref(), Some("game::Rock"));
        let p = d.params.as_ref().unwrap();
        assert_eq!(p.fields.len(), 2);
        let moss = &p.fields[1];
        assert_eq!(moss.key, "moss_amount");
        assert_eq!(&ROCK[moss.span.clone()], "0.3");
        assert_eq!(&ROCK[p.fields[0].span.clone()], "Rgba(0.6, 0.55, 0.5, 1.0)");
        assert_eq!(&ROCK[d.get("blend").unwrap().span.clone()], "Masked(0.5)");
        assert_eq!(d.textures.as_ref().unwrap().fields[1].value, "None");
    }

    #[test]
    fn unknown_root_key_suggests() {
        let e = MatDoc::parse("( parnet: \"a.mat.ron\" )").unwrap_err();
        assert!(e.message.contains("did you mean `parent`"), "{e}");
        assert_eq!((e.line, e.col), (1, 3));
    }

    #[test]
    fn syntax_error_has_position() {
        let e = MatDoc::parse("(\n  params: ( a: 1.0 ,, ),\n)").unwrap_err();
        assert_eq!(e.line, 2, "{e}");
    }
}
