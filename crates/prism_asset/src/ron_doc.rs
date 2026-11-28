//! Edição de um `.mat.ron` preservando formatação (`docs/phase-4-design.md` §2.5, spike S1).
//!
//! [`MatDocEdit::set`] troca **só** o trecho do valor (o `RawValue::trim()` do spike S1). Se a
//! chave não existe, insere `nome: valor,` numa linha nova depois do último campo da seção, com a
//! indentação dele (ou `, nome: valor` numa seção de uma linha); se a seção não existe, insere
//! `seção: ( nome: valor ),` como entrada nova do topo. Depois de cada edição o texto é relido
//! ([`MatDoc::parse`]); se não passar, nada muda e a edição devolve erro.

use std::ops::Range;

use crate::doc::{Entry, MatDoc};
use crate::error::MatError;
use crate::value::Section;

/// Um `.mat.ron` em edição.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatDocEdit {
    src: String,
}

/// Fim da linha de `pos` (o índice do `\n`, ou o fim do texto).
fn line_end(s: &str, pos: usize) -> usize {
    s[pos..].find('\n').map_or(s.len(), |i| pos + i)
}

/// Início da linha de `pos`.
fn line_start(s: &str, pos: usize) -> usize {
    s[..pos].rfind('\n').map_or(0, |i| i + 1)
}

/// Pula espaços e comentários a partir de `pos` (sem atravessar `\n` se `same_line`).
fn skip_ws(s: &str, mut pos: usize, same_line: bool) -> usize {
    let b = s.as_bytes();
    loop {
        while pos < b.len() && b[pos].is_ascii_whitespace() && !(same_line && b[pos] == b'\n') {
            pos += 1;
        }
        if s[pos..].starts_with("/*") {
            pos = s[pos + 2..].find("*/").map_or(s.len(), |i| pos + 2 + i + 2);
        } else if !same_line && s[pos..].starts_with("//") {
            pos = line_end(s, pos);
        } else {
            return pos;
        }
    }
}

/// Posição do `(` do documento (o primeiro caractere fora de comentários).
fn root_open(s: &str) -> Option<usize> {
    let p = skip_ws(s, 0, false);
    (s.as_bytes().get(p) == Some(&b'(')).then_some(p)
}

/// `)` que fecha o `(` em `open` (pula strings e comentários).
fn matching_close(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if s[i..].starts_with("//") => {
                i = line_end(s, i);
                continue;
            }
            b'/' if s[i..].starts_with("/*") => {
                i = s[i + 2..].find("*/").map_or(s.len(), |j| i + 2 + j + 2);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Edição a aplicar: trocar `range` por `text`.
struct Splice {
    range: Range<usize>,
    text: String,
}

/// Onde e como inserir `key: value` num container `( .. )` (aberto em `open`, fechado em
/// `close`) cujas entradas são `entries`.
fn insert_entry(
    s: &str,
    open: usize,
    close: usize,
    entries: &[Entry<'_>],
    key: &str,
    value: &str,
) -> Splice {
    let Some(last) = entries.last() else {
        // Container vazio: `()` → `( key: value )`; com quebras de linha, uma linha indentada.
        let inner = &s[open + 1..close];
        if inner.contains('\n') {
            let ls = line_start(s, open);
            let base: String = s[ls..open]
                .chars()
                .take_while(|c| c.is_whitespace())
                .collect();
            return Splice {
                range: open + 1..open + 1,
                text: format!("\n{base}    {key}: {value},"),
            };
        }
        return Splice {
            range: open + 1..close,
            text: format!(" {key}: {value} "),
        };
    };
    let after_value = last.span.end;
    let p = skip_ws(s, after_value, true);
    let has_comma = s.as_bytes().get(p) == Some(&b',');
    let multiline = s[open..last.key_span.start].contains('\n');
    if multiline {
        // Indentação da linha da última chave; insere no fim da linha dela.
        let ls = line_start(s, last.key_span.start);
        let indent: String = s[ls..last.key_span.start]
            .chars()
            .take_while(|c| c.is_whitespace())
            .collect();
        let end = line_end(s, after_value).min(close);
        // Se o `)` está na mesma linha do último campo, quebra antes dele.
        if end == close && !s[after_value..close].contains('\n') {
            let comma = if has_comma { "" } else { "," };
            return Splice {
                range: after_value..after_value,
                text: format!("{comma}\n{indent}{key}: {value},"),
            };
        }
        let mut text = String::new();
        let mut range = end..end;
        if !has_comma {
            // Vírgula logo depois do valor, e a linha nova no fim da linha.
            text.push(',');
            range = after_value..after_value;
            let tail = &s[after_value..end];
            text.push_str(tail);
            range.end = end;
        }
        text.push_str(&format!("\n{indent}{key}: {value},"));
        Splice { range, text }
    } else if has_comma {
        Splice {
            range: p + 1..p + 1,
            text: format!(" {key}: {value},"),
        }
    } else {
        Splice {
            range: after_value..after_value,
            text: format!(", {key}: {value}"),
        }
    }
}

/// Trecho a remover para apagar `e` de um container.
fn remove_entry(s: &str, e: &Entry<'_>) -> Range<usize> {
    let ls = line_start(s, e.key_span.start);
    let own_line = s[ls..e.key_span.start].trim().is_empty();
    let p = skip_ws(s, e.span.end, true);
    let mut end = if s.as_bytes().get(p) == Some(&b',') {
        p + 1
    } else {
        e.span.end
    };
    if own_line {
        // A linha inteira (com o comentário do fim, se houver) se só sobra espaço/comentário.
        let le = line_end(s, end);
        let rest = s[end..le].trim();
        if rest.is_empty() || rest.starts_with("//") {
            end = (le + 1).min(s.len());
            return ls..end;
        }
    }
    end = skip_ws(s, end, true);
    e.key_span.start..end
}

impl MatDocEdit {
    /// Lê `src` (tem de ser um `.mat.ron` válido).
    pub fn parse(src: &str) -> Result<Self, MatError> {
        MatDoc::parse(src).map_err(|e| MatError::doc("<mat.ron>", e))?;
        Ok(Self {
            src: src.to_string(),
        })
    }

    /// O texto atual.
    pub fn text(&self) -> &str {
        &self.src
    }

    fn apply(&mut self, sp: Splice) -> Result<(), MatError> {
        let mut next = self.src.clone();
        next.replace_range(sp.range, &sp.text);
        MatDoc::parse(&next).map_err(|e| {
            MatError::Other(format!(
                "a edição geraria um .mat.ron inválido ({e}); nada foi alterado"
            ))
        })?;
        self.src = next;
        Ok(())
    }

    /// Valor atual (texto) de `name` em `section`.
    pub fn get(&self, section: Section, name: &str) -> Option<String> {
        let doc = MatDoc::parse(&self.src).ok()?;
        match section.key() {
            None => doc.get(name).map(|e| e.value.to_string()),
            Some(k) => doc
                .section(k)?
                .fields
                .iter()
                .find(|e| e.key == name)
                .map(|e| e.value.to_string()),
        }
    }

    /// Escreve `value_ron` em `name` (ver o [módulo](self)).
    pub fn set(&mut self, section: Section, name: &str, value_ron: &str) -> Result<(), MatError> {
        let doc = MatDoc::parse(&self.src).map_err(|e| MatError::doc("<mat.ron>", e))?;
        let s = self.src.as_str();
        let root_o = root_open(s).ok_or_else(|| MatError::Other("documento sem `(`".into()))?;
        let root_c =
            matching_close(s, root_o).ok_or_else(|| MatError::Other("documento sem `)`".into()))?;
        let sp = match section.key() {
            None => match doc.get(name) {
                Some(e) => Splice {
                    range: e.span.clone(),
                    text: value_ron.to_string(),
                },
                None => insert_entry(s, root_o, root_c, &doc.root, name, value_ron),
            },
            Some(k) => match doc.section(k) {
                Some(sec) => match sec.fields.iter().find(|e| e.key == name) {
                    Some(e) => Splice {
                        range: e.span.clone(),
                        text: value_ron.to_string(),
                    },
                    None => {
                        let open = sec.entry.span.start;
                        let close = sec.entry.span.end - 1;
                        insert_entry(s, open, close, &sec.fields, name, value_ron)
                    }
                },
                None => insert_entry(
                    s,
                    root_o,
                    root_c,
                    &doc.root,
                    k,
                    &format!("( {name}: {value_ron} )"),
                ),
            },
        };
        self.apply(sp)
    }

    /// Remove `name` de `section` ("voltar a herdar do pai"). Sem a chave, não faz nada.
    pub fn remove(&mut self, section: Section, name: &str) -> Result<(), MatError> {
        let doc = MatDoc::parse(&self.src).map_err(|e| MatError::doc("<mat.ron>", e))?;
        let e = match section.key() {
            None => doc.get(name).cloned(),
            Some(k) => doc
                .section(k)
                .and_then(|sec| sec.fields.iter().find(|e| e.key == name).cloned()),
        };
        let Some(e) = e else { return Ok(()) };
        let range = remove_entry(&self.src, &e);
        self.apply(Splice {
            range,
            text: String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"// rocha base
(
    type: "game::Rock",
    params: (
        tint: Rgba(0.6, 0.55, 0.5, 1.0),   // cor
        moss_amount: 0.3, /* musgo */
    ),
    textures: ( albedo: "textures/rock_a.png" ),
)
"#;

    fn changed_lines(a: &str, b: &str) -> usize {
        let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
        let n = la.len().max(lb.len());
        (0..n).filter(|i| la.get(*i) != lb.get(*i)).count()
    }

    #[test]
    fn ron_doc_round_trip_is_identical() {
        assert_eq!(MatDocEdit::parse(SRC).unwrap().text(), SRC);
    }

    #[test]
    fn ron_doc_edit_changes_one_line() {
        let mut d = MatDocEdit::parse(SRC).unwrap();
        d.set(Section::Params, "moss_amount", "0.9").unwrap();
        assert_eq!(changed_lines(SRC, d.text()), 1);
        assert!(d.text().contains("moss_amount: 0.9, /* musgo */"));
        assert!(d.text().contains("// cor") && d.text().starts_with("// rocha base"));
        // Reescrever o mesmo valor dá o mesmo texto.
        let before = d.text().to_string();
        d.set(Section::Params, "moss_amount", "0.9").unwrap();
        assert_eq!(d.text(), before);
    }

    #[test]
    fn ron_doc_insert_adds_one_line() {
        let mut d = MatDocEdit::parse(SRC).unwrap();
        d.set(Section::Params, "roughness", "0.7").unwrap();
        assert_eq!(d.text().lines().count(), SRC.lines().count() + 1);
        assert!(
            d.text().contains("        roughness: 0.7,\n"),
            "{}",
            d.text()
        );
        // Ordem preservada: o campo novo vem depois do último.
        let t = d.text();
        assert!(t.find("moss_amount").unwrap() < t.find("roughness").unwrap());
        // Seção de uma linha.
        d.set(Section::Textures, "moss", "None").unwrap();
        assert!(
            d.text()
                .contains(r#"textures: ( albedo: "textures/rock_a.png", moss: None ),"#),
            "{}",
            d.text()
        );
        // Seção nova e campo do topo.
        d.set(Section::Variants, "triplanar", "true").unwrap();
        assert!(
            d.text().contains("    variants: ( triplanar: true ),\n"),
            "{}",
            d.text()
        );
        d.set(Section::Root, "blend", "Masked(0.5)").unwrap();
        assert!(MatDoc::parse(d.text()).unwrap().get("blend").is_some());
    }

    #[test]
    fn ron_doc_remove_and_invalid_edit() {
        let mut d = MatDocEdit::parse(SRC).unwrap();
        d.remove(Section::Params, "tint").unwrap();
        assert!(!d.text().contains("tint"));
        assert!(!d.text().contains("// cor"));
        assert_eq!(d.text().lines().count(), SRC.lines().count() - 1);
        let before = d.text().to_string();
        assert!(d.set(Section::Params, "moss_amount", "(1, ").is_err());
        assert_eq!(d.text(), before);
    }

    #[test]
    fn ron_doc_last_field_without_comma() {
        let src = "(\n    params: (\n        a: 1.0\n    ),\n)\n";
        let mut d = MatDocEdit::parse(src).unwrap();
        d.set(Section::Params, "b", "2.0").unwrap();
        assert_eq!(
            d.text(),
            "(\n    params: (\n        a: 1.0,\n        b: 2.0,\n    ),\n)\n"
        );
        let src = "( parent: \"a.mat.ron\", params: ( a: 1.0 ) )";
        let mut d = MatDocEdit::parse(src).unwrap();
        d.set(Section::Params, "b", "2.0").unwrap();
        assert_eq!(
            d.text(),
            "( parent: \"a.mat.ron\", params: ( a: 1.0, b: 2.0 ) )"
        );
        d.set(Section::Variants, "v", "true").unwrap();
        assert!(
            MatDoc::parse(d.text()).unwrap().variants.is_some(),
            "{}",
            d.text()
        );
    }
}
