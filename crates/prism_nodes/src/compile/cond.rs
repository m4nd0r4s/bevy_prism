//! The `@if` condition of a `StaticSwitch`: an expression over shader defs with `!`, `&&`, `||`.

use std::fmt;

/// A parsed static condition.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cond {
    /// A shader def (`TRIPLANAR`).
    Def(String),
    /// `!c`.
    Not(Box<Cond>),
    /// `a && b`.
    And(Box<Cond>, Box<Cond>),
    /// `a || b`.
    Or(Box<Cond>, Box<Cond>),
}

impl Cond {
    /// `!self`, with `!!x` reduced to `x`.
    pub fn negated(&self) -> Cond {
        match self {
            Cond::Not(c) => (**c).clone(),
            c => Cond::Not(Box::new(c.clone())),
        }
    }

    /// Every def the condition names.
    pub fn defs(&self, out: &mut Vec<String>) {
        match self {
            Cond::Def(d) => out.push(d.clone()),
            Cond::Not(c) => c.defs(out),
            Cond::And(a, b) | Cond::Or(a, b) => {
                a.defs(out);
                b.defs(out);
            }
        }
    }

    /// Reads `s`.
    pub fn parse(s: &str) -> Result<Cond, String> {
        let toks = tokens(s)?;
        let mut p = Parser { toks: &toks, i: 0 };
        let c = p.or()?;
        if p.i != toks.len() {
            return Err(format!("unexpected `{}`", toks[p.i].text()));
        }
        Ok(c)
    }

    fn fmt_prec(&self, f: &mut fmt::Formatter<'_>, parent: u8) -> fmt::Result {
        match self {
            Cond::Def(d) => f.write_str(d),
            Cond::Not(c) => {
                f.write_str("!")?;
                c.fmt_prec(f, 3)
            }
            Cond::And(a, b) => {
                let paren = parent > 2;
                if paren {
                    f.write_str("(")?;
                }
                a.fmt_prec(f, 2)?;
                f.write_str(" && ")?;
                b.fmt_prec(f, 3)?;
                if paren {
                    f.write_str(")")?;
                }
                Ok(())
            }
            Cond::Or(a, b) => {
                let paren = parent > 1;
                if paren {
                    f.write_str("(")?;
                }
                a.fmt_prec(f, 1)?;
                f.write_str(" || ")?;
                b.fmt_prec(f, 2)?;
                if paren {
                    f.write_str(")")?;
                }
                Ok(())
            }
        }
    }
}

/// The canonical text (what goes inside `@if( )`).
impl fmt::Display for Cond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.fmt_prec(f, 0)
    }
}

#[derive(Debug)]
enum Tok {
    Id(String),
    Not,
    And,
    Or,
    Open,
    Close,
}

impl Tok {
    fn text(&self) -> String {
        match self {
            Tok::Id(s) => s.clone(),
            Tok::Not => "!".into(),
            Tok::And => "&&".into(),
            Tok::Or => "||".into(),
            Tok::Open => "(".into(),
            Tok::Close => ")".into(),
        }
    }
}

fn tokens(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        match b[i] {
            c if c.is_ascii_whitespace() => i += 1,
            b'!' => {
                out.push(Tok::Not);
                i += 1;
            }
            b'(' => {
                out.push(Tok::Open);
                i += 1;
            }
            b')' => {
                out.push(Tok::Close);
                i += 1;
            }
            b'&' if b.get(i + 1) == Some(&b'&') => {
                out.push(Tok::And);
                i += 2;
            }
            b'|' if b.get(i + 1) == Some(&b'|') => {
                out.push(Tok::Or);
                i += 2;
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                out.push(Tok::Id(s[start..i].to_string()));
            }
            other => return Err(format!("unexpected `{}`", other as char)),
        }
    }
    if out.is_empty() {
        return Err("the condition is empty".into());
    }
    Ok(out)
}

struct Parser<'a> {
    toks: &'a [Tok],
    i: usize,
}

impl Parser<'_> {
    fn or(&mut self) -> Result<Cond, String> {
        let mut a = self.and()?;
        while matches!(self.toks.get(self.i), Some(Tok::Or)) {
            self.i += 1;
            let b = self.and()?;
            a = Cond::Or(Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn and(&mut self) -> Result<Cond, String> {
        let mut a = self.unary()?;
        while matches!(self.toks.get(self.i), Some(Tok::And)) {
            self.i += 1;
            let b = self.unary()?;
            a = Cond::And(Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn unary(&mut self) -> Result<Cond, String> {
        match self.toks.get(self.i) {
            Some(Tok::Not) => {
                self.i += 1;
                Ok(self.unary()?.negated())
            }
            Some(Tok::Open) => {
                self.i += 1;
                let c = self.or()?;
                match self.toks.get(self.i) {
                    Some(Tok::Close) => {
                        self.i += 1;
                        Ok(c)
                    }
                    _ => Err("a `(` is never closed".into()),
                }
            }
            Some(Tok::Id(d)) => {
                self.i += 1;
                Ok(Cond::Def(d.clone()))
            }
            Some(t) => Err(format!("unexpected `{}`", t.text())),
            None => Err("the condition ends too soon".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints_canonically() {
        let c = Cond::parse("  TRIPLANAR&&!MOSSY ").unwrap();
        assert_eq!(c.to_string(), "TRIPLANAR && !MOSSY");
        assert_eq!(c.negated().to_string(), "!(TRIPLANAR && !MOSSY)");
        assert_eq!(Cond::parse("!!A").unwrap(), Cond::Def("A".into()));
        assert_eq!(
            Cond::parse("A || B && C").unwrap().to_string(),
            "A || B && C"
        );
        assert_eq!(
            Cond::parse("(A || B) && C").unwrap().to_string(),
            "(A || B) && C"
        );
        assert_eq!(Cond::parse("!(A || B)").unwrap().to_string(), "!(A || B)");
        let a = Cond::parse("TRIPLANAR").unwrap();
        assert_eq!(a.negated().to_string(), "!TRIPLANAR");
        assert_eq!(a.negated().negated(), a);
    }

    #[test]
    fn rejects_bad_conditions() {
        for bad in ["", "A &&", "A B", "(A", "A & B", "1A", "A ^ B"] {
            assert!(Cond::parse(bad).is_err(), "{bad:?}");
        }
    }
}
