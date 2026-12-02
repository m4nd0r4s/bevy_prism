//! A small RON reader that keeps **where every value came from**: the file and the byte span of each
//! node, so an error in a field names its file, line and column even after `inherits:` has merged
//! several files into one tree.
//!
//! It reads the subset a `.vfx.ron` uses: anonymous structs `(key: value, ..)`, tuples, lists, maps,
//! named variants `Name(..)`, bare names, numbers, strings, booleans, comments.

use std::fmt;
use std::ops::Range;

/// A text file the tree was read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// The asset path, as shown in errors.
    pub path: String,
    /// The text.
    pub text: String,
}

/// Line and column (1-based) of byte `offset` in `text`.
pub fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

/// A key of a struct.
#[derive(Clone, Debug)]
pub struct Key {
    /// The name.
    pub name: String,
    /// Where it is written.
    pub file: usize,
    /// Its span in that file.
    pub span: Range<usize>,
}

/// A value of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    /// Index of the file in the [`Source`] list.
    pub file: usize,
    /// The span of the value in that file.
    pub span: Range<usize>,
    /// What it is.
    pub kind: Kind,
}

/// What a [`Node`] is.
#[derive(Clone, Debug)]
pub enum Kind {
    /// A number; `true` if it was written without a point or an exponent.
    Num(f64, bool),
    /// `"text"`.
    Str(String),
    /// `true` or `false`.
    Bool(bool),
    /// A bare name (`None`, `Additive`).
    Ident(String),
    /// `( key: value, .. )`.
    Struct(Vec<(Key, Node)>),
    /// `( a, b, .. )`.
    Tuple(Vec<Node>),
    /// `[ a, b, .. ]`.
    List(Vec<Node>),
    /// `{ "key": value, .. }`.
    Map(Vec<(Node, Node)>),
    /// `Name( .. )`: the body is a `Struct` or a `Tuple`.
    Named(String, Box<Node>),
}

impl Node {
    /// A short description for messages (`a number`, `Burst(..)`, `a struct`).
    pub fn describe(&self) -> String {
        match &self.kind {
            Kind::Num(_, true) => "an integer".into(),
            Kind::Num(..) => "a number".into(),
            Kind::Str(_) => "a string".into(),
            Kind::Bool(_) => "a bool".into(),
            Kind::Ident(n) => format!("`{n}`"),
            Kind::Struct(_) => "a struct `( key: value, .. )`".into(),
            Kind::Tuple(v) => format!("a tuple of {}", v.len()),
            Kind::List(_) => "a list `[ .. ]`".into(),
            Kind::Map(_) => "a map `{ .. }`".into(),
            Kind::Named(n, _) => format!("`{n}(..)`"),
        }
    }

    /// The fields of a struct (an empty tuple `()` counts as an empty struct).
    pub fn fields(&self) -> Option<&[(Key, Node)]> {
        match &self.kind {
            Kind::Struct(f) => Some(f),
            Kind::Tuple(t) if t.is_empty() => Some(&[]),
            _ => None,
        }
    }

    /// The field `name` of a struct.
    pub fn field(&self, name: &str) -> Option<&Node> {
        self.fields()?
            .iter()
            .find(|(k, _)| k.name == name)
            .map(|(_, v)| v)
    }
}

/// A syntax error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// Index of the file.
    pub file: usize,
    /// Byte offset.
    pub offset: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

struct Parser<'a> {
    text: &'a str,
    s: &'a [u8],
    i: usize,
    file: usize,
}

type PResult<T> = Result<T, ParseError>;

impl<'a> Parser<'a> {
    fn err<T>(&self, at: usize, message: impl Into<String>) -> PResult<T> {
        Err(ParseError {
            file: self.file,
            offset: at,
            message: message.into(),
        })
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn ws(&mut self) {
        loop {
            while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"//") {
                while self.peek().is_some_and(|c| c != b'\n') {
                    self.i += 1;
                }
            } else if self.s[self.i..].starts_with(b"/*") {
                match self.text[self.i + 2..].find("*/") {
                    Some(p) => self.i += p + 4,
                    None => self.i = self.s.len(),
                }
            } else {
                return;
            }
        }
    }

    fn ident(&mut self) -> &'a str {
        let start = self.i;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            self.i += 1;
        }
        &self.text[start..self.i]
    }

    /// After an identifier at `self.i`: is the next token a `:` (not `::`)?
    fn colon_follows(&self) -> bool {
        let mut j = self.i;
        loop {
            while j < self.s.len() && self.s[j].is_ascii_whitespace() {
                j += 1;
            }
            if self.s[j..].starts_with(b"//") {
                while j < self.s.len() && self.s[j] != b'\n' {
                    j += 1;
                }
            } else if self.s[j..].starts_with(b"/*") {
                match self.text[j + 2..].find("*/") {
                    Some(p) => j += p + 4,
                    None => return false,
                }
            } else {
                break;
            }
        }
        self.s.get(j) == Some(&b':') && self.s.get(j + 1) != Some(&b':')
    }

    fn node(&mut self) -> PResult<Node> {
        self.ws();
        let start = self.i;
        let Some(c) = self.peek() else {
            return self.err(start, "expected a value, found the end of the file");
        };
        let kind = match c {
            b'"' => Kind::Str(self.string()?),
            b'(' => self.group()?,
            b'[' => {
                self.i += 1;
                Kind::List(self.items(b']')?)
            }
            b'{' => self.map()?,
            b'-' | b'+' | b'.' | b'0'..=b'9' => self.number()?,
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let id = self.ident();
                match id {
                    "true" => Kind::Bool(true),
                    "false" => Kind::Bool(false),
                    "inf" => Kind::Num(f64::INFINITY, false),
                    "NaN" => Kind::Num(f64::NAN, false),
                    _ => {
                        // `Name(..)`: the parenthesis follows directly (RON allows a space).
                        let save = self.i;
                        self.ws();
                        if self.peek() == Some(b'(') {
                            let inner_start = self.i;
                            let body = self.group()?;
                            let inner = Node {
                                file: self.file,
                                span: inner_start..self.i,
                                kind: body,
                            };
                            Kind::Named(id.to_string(), Box::new(inner))
                        } else {
                            self.i = save;
                            Kind::Ident(id.to_string())
                        }
                    }
                }
            }
            other => {
                return self.err(
                    start,
                    format!("unexpected `{}`: expected a value", other as char),
                );
            }
        };
        Ok(Node {
            file: self.file,
            span: start..self.i,
            kind,
        })
    }

    fn string(&mut self) -> PResult<String> {
        let start = self.i;
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.text[self.i..].chars().next() else {
                return self.err(start, "string without a closing `\"`");
            };
            self.i += c.len_utf8();
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(e) = self.text[self.i..].chars().next() else {
                        return self.err(start, "string without a closing `\"`");
                    };
                    self.i += e.len_utf8();
                    out.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    });
                }
                other => out.push(other),
            }
        }
    }

    fn number(&mut self) -> PResult<Kind> {
        let start = self.i;
        self.i += 1;
        while let Some(d) = self.peek() {
            let prev = self.s[self.i - 1];
            if d.is_ascii_alphanumeric()
                || d == b'.'
                || d == b'_'
                || ((d == b'-' || d == b'+') && matches!(prev, b'e' | b'E'))
            {
                self.i += 1;
            } else {
                break;
            }
        }
        let t = self.text[start..self.i].replace('_', "");
        let int = !t.contains(['.', 'e', 'E']);
        match t.parse::<f64>() {
            Ok(v) => Ok(Kind::Num(v, int)),
            Err(_) => self.err(start, format!("`{t}` is not a number")),
        }
    }

    /// `( .. )`: a struct if it starts with `key:`, a tuple otherwise.
    fn group(&mut self) -> PResult<Kind> {
        let open = self.i;
        self.i += 1;
        self.ws();
        if self.peek() == Some(b')') {
            self.i += 1;
            return Ok(Kind::Tuple(Vec::new()));
        }
        let is_struct = {
            let save = self.i;
            let c = self.peek();
            let r = c.is_some_and(|c| c.is_ascii_alphabetic() || c == b'_') && {
                self.ident();
                self.colon_follows()
            };
            self.i = save;
            r
        };
        if !is_struct {
            return Ok(Kind::Tuple(self.items(b')')?));
        }
        let mut fields: Vec<(Key, Node)> = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                Some(b')') => {
                    self.i += 1;
                    return Ok(Kind::Struct(fields));
                }
                None => return self.err(open, "`(` is never closed"),
                _ => {}
            }
            let kstart = self.i;
            if !self
                .peek()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
            {
                return self.err(kstart, "expected a field name `key: value`");
            }
            let name = self.ident().to_string();
            let key_end = self.i;
            self.ws();
            if self.peek() != Some(b':') {
                return self.err(self.i, format!("expected `:` after the field `{name}`"));
            }
            self.i += 1;
            if fields.iter().any(|(k, _)| k.name == name) {
                return self.err(kstart, format!("the field `{name}` is written twice"));
            }
            let value = self.node()?;
            fields.push((
                Key {
                    name,
                    file: self.file,
                    span: kstart..key_end,
                },
                value,
            ));
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b')') => {}
                _ => return self.err(self.i, "expected `,` or `)`"),
            }
        }
    }

    fn items(&mut self, close: u8) -> PResult<Vec<Node>> {
        let mut out = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                Some(c) if c == close => {
                    self.i += 1;
                    return Ok(out);
                }
                None => return self.err(self.i, format!("expected `{}`", close as char)),
                _ => {}
            }
            out.push(self.node()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(c) if c == close => {}
                _ => return self.err(self.i, format!("expected `,` or `{}`", close as char)),
            }
        }
    }

    fn map(&mut self) -> PResult<Kind> {
        let open = self.i;
        self.i += 1;
        let mut out = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Kind::Map(out));
                }
                None => return self.err(open, "`{` is never closed"),
                _ => {}
            }
            let key = self.node()?;
            self.ws();
            if self.peek() != Some(b':') {
                return self.err(self.i, "expected `:` after the key of the map");
            }
            self.i += 1;
            let value = self.node()?;
            out.push((key, value));
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {}
                _ => return self.err(self.i, "expected `,` or `}`"),
            }
        }
    }
}

/// Reads one file (`file` is its index in the source list). The root may be a struct `( .. )` or a
/// named one (`Vfx( .. )`), which is unwrapped.
pub fn parse(text: &str, file: usize) -> Result<Node, ParseError> {
    let mut p = Parser {
        text,
        s: text.as_bytes(),
        i: 0,
        file,
    };
    let node = p.node()?;
    p.ws();
    if p.i < p.s.len() {
        return p.err(p.i, "text after the end of the value");
    }
    match node.kind {
        Kind::Named(_, inner) => Ok(*inner),
        _ => Ok(node),
    }
}

/// Merges `over` on top of `base` (what `inherits:` means): structs merge field by field, maps key by
/// key, a named variant of the same name merges its body; anything else is replaced, lists
/// included.
pub fn merge(base: Node, over: Node) -> Node {
    match (base.kind, over.kind) {
        (Kind::Struct(mut b), Kind::Struct(o)) => {
            let (file, span) = (over.file, over.span);
            for (k, v) in o {
                match b.iter().position(|(bk, _)| bk.name == k.name) {
                    Some(i) => {
                        let old = b.remove(i);
                        b.insert(i, (k, merge(old.1, v)));
                    }
                    None => b.push((k, v)),
                }
            }
            Node {
                file,
                span,
                kind: Kind::Struct(b),
            }
        }
        (Kind::Map(mut b), Kind::Map(o)) => {
            let (file, span) = (over.file, over.span);
            for (k, v) in o {
                let name = match &k.kind {
                    Kind::Str(s) => Some(s.clone()),
                    _ => None,
                };
                let at = name.as_ref().and_then(|n| {
                    b.iter()
                        .position(|(bk, _)| matches!(&bk.kind, Kind::Str(s) if s == n))
                });
                match at {
                    Some(i) => {
                        let old = b.remove(i);
                        b.insert(i, (k, merge(old.1, v)));
                    }
                    None => b.push((k, v)),
                }
            }
            Node {
                file,
                span,
                kind: Kind::Map(b),
            }
        }
        (Kind::Named(bn, bi), Kind::Named(on, oi)) if bn == on => Node {
            file: over.file,
            span: over.span,
            kind: Kind::Named(on, Box::new(merge(*bi, *oi))),
        },
        (_, kind) => Node {
            file: over.file,
            span: over.span,
            kind,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_subset() {
        let n = parse(
            r#"// a comment
Vfx(
    duration: 2.5, looping: false,
    params: { "color": Color(Rgba(1.0, 0.5, 0.0, 1.0)), "n": Float(3) },
    emitters: { "a": (spawn: [Burst(at: 0.0, count: 10), Rate(per_second: 5.0)]) },
    /* block */ lod: (),
)"#,
            0,
        )
        .unwrap();
        assert_eq!(n.fields().unwrap().len(), 5);
        let Kind::Map(params) = &n.field("params").unwrap().kind else {
            panic!("a map")
        };
        assert_eq!(params.len(), 2);
        assert!(matches!(&params[1].1.kind, Kind::Named(name, _) if name == "Float"));
        let spawn = n.field("emitters").unwrap();
        let Kind::Map(em) = &spawn.kind else { panic!() };
        let Kind::List(items) = &em[0].1.field("spawn").unwrap().kind else {
            panic!("a list")
        };
        assert_eq!(items.len(), 2);
        assert!(
            matches!(&items[0].kind, Kind::Named(name, b) if name == "Burst" && b.field("count").is_some())
        );
    }

    #[test]
    fn spans_point_at_the_text() {
        let text = "(\n  a: 1.5,\n  b: Burst(at: 2),\n)";
        let n = parse(text, 0).unwrap();
        let b = n.field("b").unwrap();
        assert_eq!(&text[b.span.clone()], "Burst(at: 2)");
        let (line, col) = line_col(text, b.span.start);
        assert_eq!((line, col), (3, 6));
        assert_eq!(&text[n.field("a").unwrap().span.clone()], "1.5");
    }

    #[test]
    fn errors_have_positions() {
        let e = parse("(\n  a: 1,\n  b: ,\n)", 3).unwrap_err();
        assert_eq!(
            (e.file, line_col("(\n  a: 1,\n  b: ,\n)", e.offset)),
            (3, (3, 6))
        );
        assert!(
            parse("(a: 1, a: 2)", 0)
                .unwrap_err()
                .message
                .contains("twice")
        );
        assert!(
            parse("(a: \"x)", 0)
                .unwrap_err()
                .message
                .contains("closing")
        );
        assert!(parse("(a: 1) junk", 0).is_err());
    }

    #[test]
    fn merge_overrides_field_by_field() {
        let base = parse(r#"(a: 1, p: (x: 1, y: 2), m: { "k": (v: 1), "z": (v: 9) }, l: [1, 2], n: Burst(at: 0.0, count: 5))"#, 0).unwrap();
        let over = parse(
            r#"(a: 2, p: (y: 7), m: { "k": (w: 3) }, l: [3], n: Burst(count: 6), extra: 1)"#,
            1,
        )
        .unwrap();
        let m = merge(base, over);
        let num = |n: &Node| match n.kind {
            Kind::Num(v, _) => v,
            _ => f64::NAN,
        };
        assert_eq!(num(m.field("a").unwrap()), 2.0);
        assert_eq!(num(m.field("p").unwrap().field("x").unwrap()), 1.0);
        assert_eq!(num(m.field("p").unwrap().field("y").unwrap()), 7.0);
        let Kind::Map(map) = &m.field("m").unwrap().kind else {
            panic!()
        };
        assert_eq!(map.len(), 2);
        assert!(map[0].1.field("v").is_some() && map[0].1.field("w").is_some());
        let Kind::List(l) = &m.field("l").unwrap().kind else {
            panic!()
        };
        assert_eq!(l.len(), 1, "lists are replaced");
        let n = m.field("n").unwrap();
        let Kind::Named(_, body) = &n.kind else {
            panic!()
        };
        assert!(body.field("at").is_some(), "the parent's field is kept");
        assert_eq!(num(body.field("count").unwrap()), 6.0);
        assert_eq!(
            m.field("extra").unwrap().file,
            1,
            "positions keep their file"
        );
    }
}
