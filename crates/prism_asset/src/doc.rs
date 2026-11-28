//! Parse de um `.mat.ron` com a posição de cada valor (`docs/phase-4-design.md` §2.1, spike S1).
//!
//! O documento é um struct anônimo `( chave: valor, .. )`. Lido com `deserialize_struct`, o
//! `ron 0.12.3` entrega as chaves e os valores como `&RawValue` **emprestados da entrada**: o
//! offset de cada valor é o ponteiro do `RawValue::trim()` menos o da entrada. As seções
//! `params`, `textures`, `variants` e `ui` são relidas do mesmo jeito (os trechos continuam
//! dentro da mesma string). O save-back ([`crate::ron_doc`]) troca só esses trechos.

use std::fmt;
use std::ops::Range;

use ron::value::RawValue;
use serde::de::{Deserializer, MapAccess, Visitor};

use crate::value::{Lit, ValueError};

/// Chaves aceitas no topo de um `.mat.ron`.
pub const ROOT_KEYS: &[&str] = &[
    "type", "parent", "shader", "name", "model", "blend", "cull", "params", "textures", "variants",
    "ui",
];

/// Profundidade máxima da cadeia `parent` (§2.3).
pub const MAX_DEPTH: usize = 16;

/// Uma entrada `chave: valor`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Chave.
    pub key: &'a str,
    /// Texto do valor (sem espaços nas pontas).
    pub value: &'a str,
    /// Posição de [`Self::value`] no documento.
    pub span: Range<usize>,
    /// Posição da chave no documento.
    pub key_span: Range<usize>,
}

impl Entry<'_> {
    /// O valor como literal.
    pub fn lit(&self) -> Result<Lit, ValueError> {
        Lit::parse(self.value)
    }
}

/// Uma seção (`params: ( .. )`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionDoc<'a> {
    /// A entrada da seção no topo.
    pub entry: Entry<'a>,
    /// As entradas de dentro.
    pub fields: Vec<Entry<'a>>,
}

/// Um `.mat.ron` lido.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatDoc<'a> {
    /// O texto inteiro.
    pub src: &'a str,
    /// Entradas do topo, na ordem do arquivo.
    pub root: Vec<Entry<'a>>,
    /// `params`.
    pub params: Option<SectionDoc<'a>>,
    /// `textures`.
    pub textures: Option<SectionDoc<'a>>,
    /// `variants`.
    pub variants: Option<SectionDoc<'a>>,
    /// `ui`.
    pub ui: Option<SectionDoc<'a>>,
}

/// Erro de parse com linha e coluna (1-based).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocError {
    /// Mensagem.
    pub message: String,
    /// Linha.
    pub line: usize,
    /// Coluna.
    pub col: usize,
}

impl fmt::Display for DocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.col, self.message)
    }
}

/// Linha e coluna (1-based) do byte `offset` de `src`.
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

/// `( chave: valor, .. )` com chaves e `RawValue` emprestados.
struct Fields<'a>(Vec<(&'a str, &'a RawValue)>);

impl<'de> serde::Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Fields<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("um struct anônimo `( chave: valor, .. )`")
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

/// Lê `text` (um trecho de `src`) como struct anônimo.
pub(crate) fn fields<'a>(src: &'a str, text: &'a str) -> Result<Vec<Entry<'a>>, DocError> {
    let base = offset(src, text);
    let parsed: Fields<'a> = ron::Options::default().from_str(text).map_err(|e| {
        let pos = e.span.start;
        // `Position` do ron é 1-based (linha, coluna) relativo a `text`.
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
            return Err(doc_err(src, kstart, format!("chave `{k}` repetida")));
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
    /// Faz o parse de `src`. Chaves desconhecidas no topo são erro com "você quis dizer".
    pub fn parse(src: &'a str) -> Result<Self, DocError> {
        let root = fields(src, src)?;
        let mut doc = MatDoc {
            src,
            root: Vec::new(),
            params: None,
            textures: None,
            variants: None,
            ui: None,
        };
        for e in &root {
            if !ROOT_KEYS.contains(&e.key) {
                let mut msg = format!("chave desconhecida `{}`", e.key);
                if let Some(s) = prism_shader::did_you_mean(e.key, ROOT_KEYS.iter().copied()) {
                    msg.push_str(&format!(" (você quis dizer `{s}`?)"));
                }
                msg.push_str(&format!("; chaves: {}", ROOT_KEYS.join(", ")));
                return Err(doc_err(src, e.key_span.start, msg));
            }
            let section = |e: &Entry<'a>| -> Result<SectionDoc<'a>, DocError> {
                if !e.value.starts_with('(') {
                    return Err(doc_err(
                        src,
                        e.span.start,
                        format!("`{}` deve ser `( nome: valor, .. )`", e.key),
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
                "ui" => doc.ui = Some(section(e)?),
                _ => {}
            }
        }
        doc.root = root;
        Ok(doc)
    }

    /// Entrada do topo `key`.
    pub fn get(&self, key: &str) -> Option<&Entry<'a>> {
        self.root.iter().find(|e| e.key == key)
    }

    /// Valor string do topo (`type`, `parent`, `shader`, `name`).
    pub fn string(&self, key: &str) -> Result<Option<String>, DocError> {
        let Some(e) = self.get(key) else {
            return Ok(None);
        };
        match e.lit() {
            Ok(Lit::Str(s)) => Ok(Some(s)),
            _ => Err(doc_err(
                self.src,
                e.span.start,
                format!("`{key}` deve ser uma string (\"..\")"),
            )),
        }
    }

    /// A seção `section` (`params`, `textures`, `variants`, `ui`).
    pub fn section(&self, key: &str) -> Option<&SectionDoc<'a>> {
        match key {
            "params" => self.params.as_ref(),
            "textures" => self.textures.as_ref(),
            "variants" => self.variants.as_ref(),
            "ui" => self.ui.as_ref(),
            _ => None,
        }
    }

    /// Erro posicionado em `offset`.
    pub fn error_at(&self, offset: usize, message: impl Into<String>) -> DocError {
        doc_err(self.src, offset, message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROCK: &str = r#"// assets/materials/rock.mat.ron
(
    type: "game::Rock",                     // TypePath ou o nome
    params: (
        tint: Rgba(0.6, 0.55, 0.5, 1.0),    // cor
        moss_amount: 0.3, /* musgo */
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
        assert!(e.message.contains("você quis dizer `parent`"), "{e}");
        assert_eq!((e.line, e.col), (1, 3));
    }

    #[test]
    fn syntax_error_has_position() {
        let e = MatDoc::parse("(\n  params: ( a: 1.0 ,, ),\n)").unwrap_err();
        assert_eq!(e.line, 2, "{e}");
    }
}
