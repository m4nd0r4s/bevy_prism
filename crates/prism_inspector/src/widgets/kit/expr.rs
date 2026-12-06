//! The typed-expression language of a number field (`docs/ux-overhaul-proposal.md` §6.4, "Typed
//! expressions"): `2*pi`, `1/3`, `90deg`, `50%` (of the range), `0.5 + prev` (`prev` is the value
//! before the edit), and units that the field accepts (`0.18ms`, `4s`).
//!
//! The grammar is small and has no side effects: numbers, `+ - * / ^`, parentheses, the constants
//! `pi`, `tau`, `e` and `prev`, a few functions (`sqrt`, `abs`, `sin`, `cos`, `tan`, `floor`,
//! `ceil`, `round`) and a **unit suffix on a number literal** (`90deg`, `0.18 ms`, `50%`).
//!
//! Everything is evaluated in the field's **display units**; [`eval`] returns the *stored* value.
//! The two differ only for an angle field (stored in radians, shown in degrees: a bare `90` is 90
//! degrees and `pi` is half a turn, so `2*pi` is a full turn), and a unit suffix converts to the
//! display unit of the field (`ms` in a field shown in `s` is a thousandth).
//!
//! A refused expression is an [`ExprError`] whose text says what happened and what to type
//! instead (§6.3: what, why, what next), so a field can show it under itself.

use std::f64::consts::{PI, TAU};

/// What an expression is evaluated against: the field's value before the edit, its range and unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EvalContext<'a> {
    /// The value before the edit, as **stored** (`prev`).
    pub prev: f64,
    /// The meaningful range, for `50%` (stored units).
    pub range: Option<(f64, f64)>,
    /// The unit the field shows (`"s"`, `"ms"`, `"m"`, ...), if any.
    pub unit: Option<&'a str>,
    /// An angle field: stored in radians, shown (and typed) in degrees.
    pub angle: bool,
}

impl Default for EvalContext<'_> {
    fn default() -> Self {
        Self {
            prev: 0.0,
            range: None,
            unit: None,
            angle: false,
        }
    }
}

/// Why an expression was refused: a sentence for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprError(pub String);

impl std::fmt::Display for ExprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExprError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ExprError> {
    Err(ExprError(msg.into()))
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    LParen,
    RParen,
    Percent,
}

fn tokenize(src: &str) -> Result<Vec<Tok>, ExprError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            c if c.is_whitespace() => i += 1,
            '0'..='9' | '.' => {
                let start = i;
                let mut seen_e = false;
                while i < chars.len() {
                    let d = chars[i];
                    if d.is_ascii_digit() || d == '.' {
                        i += 1;
                    } else if (d == 'e' || d == 'E')
                        && !seen_e
                        && chars.get(i + 1).is_some_and(|n| {
                            n.is_ascii_digit()
                                || ((*n == '-' || *n == '+')
                                    && chars.get(i + 2).is_some_and(char::is_ascii_digit))
                        })
                    {
                        // 1e-3: an exponent, not the constant `e`.
                        seen_e = true;
                        i += 2;
                    } else {
                        break;
                    }
                }
                let text: String = chars[start..i].iter().collect();
                match text.parse::<f64>() {
                    Ok(v) => out.push(Tok::Num(v)),
                    Err(_) => return err(format!("Can't read \"{text}\" as a number")),
                }
            }
            '+' | '-' | '*' | '/' | '^' | '×' | '÷' | '−' => {
                out.push(Tok::Op(match c {
                    '×' => '*',
                    '÷' => '/',
                    '−' => '-',
                    other => other,
                }));
                i += 1;
            }
            // A comma as a decimal separator ("0,5"): only when it sits between digits.
            ',' if i > 0
                && chars[i - 1].is_ascii_digit()
                && chars.get(i + 1).is_some_and(char::is_ascii_digit) =>
            {
                return err("Use a dot as the decimal separator (0.5, not 0,5)");
            }
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            '%' => {
                out.push(Tok::Percent);
                i += 1;
            }
            '°' => {
                out.push(Tok::Ident("deg".into()));
                i += 1;
            }
            c if c.is_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                out.push(Tok::Ident(chars[start..i].iter().collect()));
            }
            other => {
                return err(format!(
                    "Unexpected \"{other}\": type a number or an expression like 2*pi"
                ));
            }
        }
    }
    Ok(out)
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    ctx: EvalContext<'a>,
    src: &'a str,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    fn display_of(&self, stored: f64) -> f64 {
        if self.ctx.angle {
            stored.to_degrees()
        } else {
            stored
        }
    }

    fn expr(&mut self) -> Result<f64, ExprError> {
        let mut v = self.term()?;
        while let Some(Tok::Op(c @ ('+' | '-'))) = self.peek().cloned() {
            self.pos += 1;
            let r = self.term()?;
            v = if c == '+' { v + r } else { v - r };
        }
        Ok(v)
    }

    fn term(&mut self) -> Result<f64, ExprError> {
        let mut v = self.power()?;
        while let Some(Tok::Op(c @ ('*' | '/'))) = self.peek().cloned() {
            self.pos += 1;
            let r = self.power()?;
            if c == '/' {
                if r == 0.0 {
                    return err("Can't divide by zero");
                }
                v /= r;
            } else {
                v *= r;
            }
        }
        Ok(v)
    }

    fn power(&mut self) -> Result<f64, ExprError> {
        let base = self.unary()?;
        if let Some(Tok::Op('^')) = self.peek() {
            self.pos += 1;
            let exp = self.power()?;
            return Ok(base.powf(exp));
        }
        Ok(base)
    }

    fn unary(&mut self) -> Result<f64, ExprError> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.pos += 1;
                Ok(-self.unary()?)
            }
            Some(Tok::Op('+')) => {
                self.pos += 1;
                self.unary()
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<f64, ExprError> {
        match self.next() {
            Some(Tok::Num(v)) => self.suffix(v),
            Some(Tok::LParen) => {
                let v = self.expr()?;
                match self.next() {
                    Some(Tok::RParen) => Ok(v),
                    _ => err("A parenthesis is not closed: add a )"),
                }
            }
            Some(Tok::Ident(name)) => self.ident(&name),
            Some(Tok::Op(c)) => err(format!("Unexpected \"{c}\": a number is missing before it")),
            Some(Tok::RParen) => err("Unexpected ): there is no ( before it"),
            Some(Tok::Percent) => err("A % needs a number before it (50%)"),
            None => err("The expression ends early: add a number after the operator"),
        }
    }

    fn ident(&mut self, name: &str) -> Result<f64, ExprError> {
        match name.to_ascii_lowercase().as_str() {
            "pi" => Ok(self.display_of(PI)),
            "tau" => Ok(self.display_of(TAU)),
            "e" => Ok(std::f64::consts::E),
            "prev" => Ok(self.display_of(self.ctx.prev)),
            f @ ("sqrt" | "abs" | "sin" | "cos" | "tan" | "floor" | "ceil" | "round") => {
                if !matches!(self.next(), Some(Tok::LParen)) {
                    return err(format!("{f} needs an argument: {f}(2)"));
                }
                let arg = self.expr()?;
                if !matches!(self.next(), Some(Tok::RParen)) {
                    return err("A parenthesis is not closed: add a )");
                }
                let radians = |v: f64| if self.ctx.angle { v.to_radians() } else { v };
                Ok(match f {
                    "sqrt" => {
                        if arg < 0.0 {
                            return err("Can't take the square root of a negative number");
                        }
                        arg.sqrt()
                    }
                    "abs" => arg.abs(),
                    "sin" => radians(arg).sin(),
                    "cos" => radians(arg).cos(),
                    "tan" => radians(arg).tan(),
                    "floor" => arg.floor(),
                    "ceil" => arg.ceil(),
                    _ => arg.round(),
                })
            }
            _ => err(format!(
                "Can't read \"{}\": use a number or an expression like 2*pi",
                self.src.trim()
            )),
        }
    }

    /// A number literal followed by a unit (`ms`, `deg`, `%`), converted to display units.
    fn suffix(&mut self, v: f64) -> Result<f64, ExprError> {
        match self.peek().cloned() {
            Some(Tok::Percent) => {
                self.pos += 1;
                let Some((lo, hi)) = self.ctx.range else {
                    return err("A percent needs a field with a range: type a number instead");
                };
                Ok(self.display_of(lo + (hi - lo) * v / 100.0))
            }
            Some(Tok::Ident(unit)) if is_unit(&unit) => {
                self.pos += 1;
                match unit_factor(&unit, self.ctx) {
                    Some(f) => Ok(v * f),
                    None => err(format!(
                        "\"{v}{unit}\" doesn't fit this field{}: type a plain number",
                        self.ctx
                            .unit
                            .map_or(String::new(), |u| format!(" (it is in {u})"))
                    )),
                }
            }
            _ => Ok(v),
        }
    }
}

fn is_unit(s: &str) -> bool {
    matches!(
        s,
        "deg" | "rad" | "s" | "ms" | "min" | "m" | "cm" | "mm" | "km"
    )
}

/// The factor that turns a number of `unit` into the display unit of the field, if the unit
/// belongs to the field's family.
fn unit_factor(unit: &str, ctx: EvalContext) -> Option<f64> {
    // Angles: a field of angles shows degrees; any other field takes `deg` as a way to type radians.
    match unit {
        "deg" => return Some(if ctx.angle { 1.0 } else { PI / 180.0 }),
        "rad" => return Some(if ctx.angle { 180.0 / PI } else { 1.0 }),
        _ => {}
    }
    let field = ctx.unit?;
    let time = |u: &str| match u {
        "ms" => Some(0.001),
        "s" => Some(1.0),
        "min" => Some(60.0),
        _ => None,
    };
    let length = |u: &str| match u {
        "mm" => Some(0.001),
        "cm" => Some(0.01),
        "m" => Some(1.0),
        "km" => Some(1000.0),
        _ => None,
    };
    for family in [time, length] {
        if let (Some(from), Some(to)) = (family(unit), family(field)) {
            return Some(from / to);
        }
    }
    None
}

/// Evaluates `src` against `ctx` and returns the **stored** value.
///
/// # Errors
///
/// The text is empty, not an expression, divides by zero, or uses a unit the field does not take.
pub fn eval(src: &str, ctx: EvalContext) -> Result<f64, ExprError> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return err("Type a number or an expression like 2*pi");
    }
    let toks = tokenize(trimmed)?;
    let mut p = Parser {
        toks,
        pos: 0,
        ctx,
        src: trimmed,
    };
    let v = p.expr()?;
    if p.pos < p.toks.len() {
        return match &p.toks[p.pos] {
            Tok::Ident(name) => err(format!(
                "Can't read \"{name}\": use a number or an expression like 2*pi"
            )),
            Tok::RParen => err("Unexpected ): there is no ( before it"),
            _ => err("Can't read the rest of the expression: check the operators"),
        };
    }
    if !v.is_finite() {
        return err("The result is not a finite number");
    }
    Ok(if ctx.angle { v.to_radians() } else { v })
}

/// `value` as the text shown in a field: `precision` decimals, in display units (degrees for an
/// angle field).
pub fn format_display(value: f64, precision: usize, angle: bool) -> String {
    let v = if angle { value.to_degrees() } else { value };
    let s = format!("{v:.precision$}");
    // "-0.00" reads as a bug.
    if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        s[1..].to_string()
    } else {
        s
    }
}

/// `value` as the text of an edit: the shortest form that reads back (up to six decimals), in
/// display units.
pub fn format_edit(value: f64, angle: bool) -> String {
    let v = if angle { value.to_degrees() } else { value };
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-" || s == "-0" {
        "0".to_string()
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(src: &str) -> f64 {
        eval(src, EvalContext::default()).unwrap_or_else(|e| panic!("{src}: {e}"))
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9 * a.abs().max(b.abs()).max(1.0)
    }

    #[test]
    fn numbers_and_operators() {
        assert!(close(ev("2*pi"), TAU));
        assert!(close(ev("1/3"), 1.0 / 3.0));
        assert!(close(ev("1 + 2 * 3"), 7.0));
        assert!(close(ev("(1 + 2) * 3"), 9.0));
        assert!(close(ev("2^3^2"), 512.0), "power is right-associative");
        assert!(close(ev("-2 * -3"), 6.0));
        assert!(close(ev("1e-3"), 0.001));
        assert!(close(ev("2*e"), 2.0 * std::f64::consts::E));
        assert!(close(ev(".5"), 0.5));
        assert!(close(ev("sqrt(16) + abs(-1)"), 5.0));
        assert!(close(ev("2×3÷4"), 1.5));
    }

    #[test]
    fn prev_range_and_percent() {
        let ctx = EvalContext {
            prev: 0.25,
            range: Some((0.0, 2.0)),
            ..default_ctx()
        };
        assert!(close(eval("0.5 + prev", ctx).unwrap(), 0.75));
        assert!(close(eval("50%", ctx).unwrap(), 1.0));
        assert!(close(eval("25% * 2", ctx).unwrap(), 1.0));
        let e = eval("50%", default_ctx()).unwrap_err();
        assert!(e.0.contains("range"), "{e}");
    }

    fn default_ctx() -> EvalContext<'static> {
        EvalContext::default()
    }

    #[test]
    fn angles_are_typed_in_degrees_and_stored_in_radians() {
        let angle = EvalContext {
            angle: true,
            ..default_ctx()
        };
        assert!(close(eval("90", angle).unwrap(), PI / 2.0));
        assert!(close(eval("90deg", angle).unwrap(), PI / 2.0));
        assert!(close(
            eval("1.5707963267948966rad", angle).unwrap(),
            PI / 2.0
        ));
        assert!(
            close(eval("2*pi", angle).unwrap(), TAU),
            "pi is half a turn"
        );
        // A plain field takes `deg` as a way to type radians.
        assert!(close(ev("90deg"), PI / 2.0));
        assert!(close(ev("1rad"), 1.0));
    }

    #[test]
    fn units_convert_inside_a_family() {
        let secs = EvalContext {
            unit: Some("s"),
            ..default_ctx()
        };
        assert!(close(eval("0.18ms", secs).unwrap(), 0.00018));
        assert!(close(eval("4s", secs).unwrap(), 4.0));
        assert!(close(eval("1.5 s + 500ms", secs).unwrap(), 2.0));
        let ms = EvalContext {
            unit: Some("ms"),
            ..default_ctx()
        };
        assert!(close(eval("2s", ms).unwrap(), 2000.0));
        let e = eval("3m", secs).unwrap_err();
        assert!(e.0.contains("doesn't fit"), "{e}");
        let e = eval("3s", default_ctx()).unwrap_err();
        assert!(e.0.contains("doesn't fit"), "{e}");
    }

    #[test]
    fn errors_say_what_to_type() {
        for (src, needle) in [
            ("xg", "Can't read"),
            ("", "Type a number"),
            ("1/0", "divide by zero"),
            ("(1+2", "parenthesis"),
            ("1+", "ends early"),
            ("2 $ 3", "Unexpected"),
            ("0,5", "dot"),
            ("sqrt(-1)", "negative"),
        ] {
            let e = eval(src, default_ctx()).unwrap_err();
            assert!(e.0.contains(needle), "{src:?}: {e}");
        }
    }

    #[test]
    fn display_and_edit_formats() {
        assert_eq!(format_display(0.5, 2, false), "0.50");
        assert_eq!(format_display(-0.0001, 2, false), "0.00");
        assert_eq!(format_display(PI / 2.0, 1, true), "90.0");
        assert_eq!(format_edit(0.5, false), "0.5");
        assert_eq!(format_edit(3.0, false), "3");
        assert_eq!(format_edit(0.0, false), "0");
        assert_eq!(format_edit(PI, true), "180");
        assert!(close(
            eval(&format_edit(0.123_456, false), default_ctx()).unwrap(),
            0.123_456
        ));
    }
}
