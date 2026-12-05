//! A small RON reader that keeps the position of every value.
//!
//! The `.pgraph` format is RON, but the reader needs what `serde` hides: the **line of each
//! node and each wire** (for diagnostics), the name of `I32(4)` (a tuple struct), a keyed port map
//! and `Option` fields written without `Some(..)` (finding of spike G0, prism-c9z.24). So the file
//! is read into a tree of [`V`] values with byte spans, in the grammar of `.mat.ron` values
//! (`prism_asset::value::Lit`) extended with lists and anonymous structs, and
//! [`crate::read`] decodes the tree into the model.

use std::ops::Range;

use crate::diag::{FormatError, code};

/// A byte range of the source.
pub type Span = Range<usize>;

/// A value and where it sits.
#[derive(Clone, Debug, PartialEq)]
pub struct V {
    /// Bytes of the value in the source.
    pub span: Span,
    /// The value.
    pub kind: K,
}

/// `key: value` of a struct.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// The key.
    pub key: String,
    /// Bytes of the key.
    pub key_span: Span,
    /// The value.
    pub value: V,
}

/// A parsed value.
#[derive(Clone, Debug, PartialEq)]
pub enum K {
    /// A number (`int` when written without a point or exponent).
    Num {
        /// The value.
        value: f64,
        /// Written as an integer.
        int: bool,
    },
    /// `true` or `false`.
    Bool(bool),
    /// `"text"`.
    Str(String),
    /// `Name` (`Surface`, `None`).
    Ident(String),
    /// `(a, b, ..)`.
    Tuple(Vec<V>),
    /// `[a, b, ..]`.
    List(Vec<V>),
    /// `( key: value, .. )`.
    Struct(Vec<Field>),
    /// `Name(a, b, ..)`.
    Call {
        /// The name.
        name: String,
        /// Bytes of the name.
        name_span: Span,
        /// The arguments.
        args: Vec<V>,
    },
    /// `Name(key: value, ..)`.
    CallStruct {
        /// The name.
        name: String,
        /// Bytes of the name.
        name_span: Span,
        /// The fields.
        fields: Vec<Field>,
    },
}

/// Line starts of a text, to turn byte offsets into line and column.
pub struct Lines {
    starts: Vec<usize>,
}

impl Lines {
    /// Indexes `src`.
    pub fn new(src: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
        Self { starts }
    }

    /// 1-based `(line, column)` of byte `offset` (the column counts characters).
    pub fn line_col(&self, src: &str, offset: usize) -> (u32, u32) {
        let offset = offset.min(src.len());
        let line = self.starts.partition_point(|s| *s <= offset) - 1;
        let col = src[self.starts[line]..offset].chars().count();
        (line as u32 + 1, col as u32 + 1)
    }

    /// The error at `span`.
    pub fn error(&self, src: &str, span: &Span, message: impl Into<String>) -> FormatError {
        let (line, col) = self.line_col(src, span.start);
        let len = src
            .get(span.clone())
            .map_or(1, |t| t.lines().next().map_or(1, |l| l.chars().count()));
        FormatError {
            code: code::SYNTAX,
            message: message.into(),
            line,
            col,
            len: len.max(1) as u32,
            help: None,
        }
    }
}

struct P<'a> {
    src: &'a str,
    s: &'a [u8],
    i: usize,
    lines: Lines,
}

impl<'a> P<'a> {
    fn err(&self, at: usize, message: impl Into<String>) -> FormatError {
        self.lines.error(
            self.src,
            &(at..(at + 1).min(self.src.len().max(at))),
            message,
        )
    }

    fn ws(&mut self) -> Result<(), FormatError> {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                let start = self.i;
                let mut depth = 0usize;
                loop {
                    if self.s[self.i..].starts_with(b"/*") {
                        depth += 1;
                        self.i += 2;
                    } else if self.s[self.i..].starts_with(b"*/") {
                        depth -= 1;
                        self.i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else if self.i >= self.s.len() {
                        return Err(self.err(start, "unterminated `/*` comment"));
                    } else {
                        self.i += 1;
                    }
                }
            } else {
                return Ok(());
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ident(&mut self) -> Option<(String, Span)> {
        let start = self.i;
        if !self
            .peek()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        {
            return None;
        }
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.i += 1;
        }
        Some((self.src[start..self.i].to_string(), start..self.i))
    }

    /// `ident :` ahead (a struct body), without consuming anything.
    fn at_key(&self) -> bool {
        let mut j = self.i;
        if !self
            .s
            .get(j)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        {
            return false;
        }
        while self
            .s
            .get(j)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            j += 1;
        }
        while self.s.get(j).is_some_and(u8::is_ascii_whitespace) {
            j += 1;
        }
        self.s.get(j) == Some(&b':')
    }

    fn string(&mut self) -> Result<V, FormatError> {
        let start = self.i;
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.src[self.i..].chars().next() else {
                return Err(self.err(start, "string without a closing `\"`"));
            };
            self.i += c.len_utf8();
            match c {
                '"' => break,
                '\\' => {
                    let Some(e) = self.src[self.i..].chars().next() else {
                        return Err(self.err(start, "string without a closing `\"`"));
                    };
                    self.i += e.len_utf8();
                    match e {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        '0' => out.push('\0'),
                        '"' | '\\' | '\'' => out.push(e),
                        'u' => {
                            let rest = &self.src[self.i..];
                            let close = rest
                                .strip_prefix('{')
                                .and_then(|r| r.find('}').map(|k| (k, r)));
                            let Some((k, r)) = close else {
                                return Err(self.err(self.i, "expected `\\u{..}`"));
                            };
                            let ch = u32::from_str_radix(&r[..k], 16)
                                .ok()
                                .and_then(char::from_u32)
                                .ok_or_else(|| self.err(self.i, "invalid `\\u{..}` escape"))?;
                            out.push(ch);
                            self.i += k + 2;
                        }
                        other => {
                            return Err(self.err(
                                self.i - other.len_utf8(),
                                format!("unknown escape `\\{other}`"),
                            ));
                        }
                    }
                }
                c => out.push(c),
            }
        }
        Ok(V {
            span: start..self.i,
            kind: K::Str(out),
        })
    }

    fn number(&mut self) -> Result<V, FormatError> {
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
        let t = self.src[start..self.i].replace('_', "");
        let (neg, body) = match t.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, t.strip_prefix('+').unwrap_or(&t)),
        };
        let (value, int) = match body {
            "inf" => (f64::INFINITY, false),
            "NaN" => (f64::NAN, false),
            _ => {
                let int = !body.contains(['.', 'e', 'E']);
                let v: f64 = body.parse().map_err(|_| {
                    self.lines
                        .error(self.src, &(start..self.i), format!("invalid number `{t}`"))
                })?;
                (v, int)
            }
        };
        Ok(V {
            span: start..self.i,
            kind: K::Num {
                value: if neg { -value } else { value },
                int,
            },
        })
    }

    /// `key: value, ..` up to the closing `)`.
    fn fields(&mut self, open: usize) -> Result<Vec<Field>, FormatError> {
        let mut out: Vec<Field> = Vec::new();
        loop {
            self.ws()?;
            match self.peek() {
                Some(b')') => {
                    self.i += 1;
                    return Ok(out);
                }
                None => return Err(self.err(open, "`(` is never closed")),
                _ => {}
            }
            let Some((key, key_span)) = self.ident() else {
                return Err(self.err(self.i, "expected a field name (`name: value`)"));
            };
            self.ws()?;
            if self.peek() != Some(b':') {
                return Err(self.err(self.i, format!("expected `:` after `{key}`")));
            }
            self.i += 1;
            self.ws()?;
            let value = self.value()?;
            if out.iter().any(|f| f.key == key) {
                return Err(self.lines.error(
                    self.src,
                    &key_span,
                    format!("duplicate field `{key}`"),
                ));
            }
            out.push(Field {
                key,
                key_span,
                value,
            });
            self.ws()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b')') => {}
                _ => return Err(self.err(self.i, "expected `,` or `)`")),
            }
        }
    }

    /// `a, b, ..` up to `close`.
    fn items(&mut self, open: usize, close: u8) -> Result<Vec<V>, FormatError> {
        let mut out = Vec::new();
        loop {
            self.ws()?;
            match self.peek() {
                Some(c) if c == close => {
                    self.i += 1;
                    return Ok(out);
                }
                None | Some(b')' | b']' | b'}') => {
                    return Err(self.err(
                        open,
                        format!(
                            "`{}` is never closed",
                            if close == b']' { '[' } else { '(' }
                        ),
                    ));
                }
                _ => {}
            }
            out.push(self.value()?);
            self.ws()?;
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(c) if c == close => {}
                _ => {
                    return Err(self.err(self.i, format!("expected `,` or `{}`", close as char)));
                }
            }
        }
    }

    fn value(&mut self) -> Result<V, FormatError> {
        self.ws()?;
        let start = self.i;
        let Some(c) = self.peek() else {
            return Err(self.err(start, "expected a value, found the end of the file"));
        };
        match c {
            b'"' => self.string(),
            b'(' => {
                self.i += 1;
                self.ws()?;
                let kind = if self.at_key() {
                    K::Struct(self.fields(start)?)
                } else {
                    K::Tuple(self.items(start, b')')?)
                };
                Ok(V {
                    span: start..self.i,
                    kind,
                })
            }
            b'[' => {
                self.i += 1;
                let items = self.items(start, b']')?;
                Ok(V {
                    span: start..self.i,
                    kind: K::List(items),
                })
            }
            b'-' | b'+' | b'.' | b'0'..=b'9' => self.number(),
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let (name, name_span) = self.ident().expect("alphabetic");
                match name.as_str() {
                    "true" | "false" => {
                        return Ok(V {
                            span: start..self.i,
                            kind: K::Bool(name == "true"),
                        });
                    }
                    "inf" | "NaN" => {
                        return Ok(V {
                            span: start..self.i,
                            kind: K::Num {
                                value: if name == "inf" {
                                    f64::INFINITY
                                } else {
                                    f64::NAN
                                },
                                int: false,
                            },
                        });
                    }
                    _ => {}
                }
                let after_name = self.i;
                self.ws()?;
                if self.peek() == Some(b'(') {
                    let open = self.i;
                    self.i += 1;
                    self.ws()?;
                    let kind = if self.at_key() {
                        K::CallStruct {
                            name,
                            name_span,
                            fields: self.fields(open)?,
                        }
                    } else {
                        K::Call {
                            name,
                            name_span,
                            args: self.items(open, b')')?,
                        }
                    };
                    return Ok(V {
                        span: start..self.i,
                        kind,
                    });
                }
                self.i = after_name;
                Ok(V {
                    span: start..after_name,
                    kind: K::Ident(name),
                })
            }
            other => Err(self.err(
                start,
                format!("unexpected `{}`; expected a value", other as char),
            )),
        }
    }
}

/// Reads `src` as one RON value. Comments (`//`, `/* */`) are skipped.
pub fn parse(src: &str) -> Result<V, FormatError> {
    let mut p = P {
        src,
        s: src.as_bytes(),
        i: 0,
        lines: Lines::new(src),
    };
    let v = p.value()?;
    p.ws()?;
    if p.i != p.s.len() {
        return Err(p.err(p.i, "unexpected text after the graph"));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_grammar() {
        let v = parse(
            r#"Graph(version: 1, // c
            nodes: [(id: "a", op: Const(I32(4)), in: (x: From("n", "p")), at: (0, -3.5))],
            name: "a\"b",)"#,
        )
        .unwrap();
        let K::CallStruct { name, fields, .. } = v.kind else {
            panic!("{v:?}")
        };
        assert_eq!(name, "Graph");
        assert_eq!(fields.len(), 3);
        let K::List(nodes) = &fields[1].value.kind else {
            panic!()
        };
        let K::Struct(n) = &nodes[0].kind else {
            panic!()
        };
        // `I32(4)` keeps its name; `in:` is a struct whose key is a port name.
        let K::Call { name, args, .. } = &n[1].value.kind else {
            panic!()
        };
        assert_eq!(name, "Const");
        assert!(matches!(&args[0].kind, K::Call { name, .. } if name == "I32"));
        assert!(matches!(&n[2].value.kind, K::Struct(f) if f[0].key == "x"));
        assert!(matches!(&n[3].value.kind, K::Struct(_) | K::Tuple(_)));
        assert!(matches!(&fields[2].value.kind, K::Str(s) if s == "a\"b"));
    }

    #[test]
    fn errors_have_a_position() {
        let e = parse("Graph(\n  version: 1,\n  name: ,\n)").unwrap_err();
        assert_eq!((e.line, e.col), (3, 9), "{e}");
        let e = parse("Graph(\n  a: [1, 2\n)").unwrap_err();
        assert_eq!(e.line, 3, "{e}");
        assert!(parse("Graph() x").is_err());
        assert!(parse("\"open").is_err());
    }

    #[test]
    fn block_comments_nest() {
        let v = parse("/* a /* b */ c */ ( 1 )").unwrap();
        assert!(matches!(v.kind, K::Tuple(_)));
    }
}
