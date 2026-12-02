//! Editing a `.vfx.ron` as text, for save-back: [`apply`] replaces the value at a path of the file
//! (a struct field or a key of a map) or inserts it where it is missing, leaving everything else
//! (comments, order, formatting, the other fields) byte for byte. [`write_value`] writes a module
//! field's value the way the files do (`Keys([(0.0, 1.0), ..])`, `Rgba(..)`).
//!
//! The spans come from [`doc`], the same reader the loader uses, so the editor sees
//! exactly the tree the loader builds from the file (before `inherits:` merges it).

use std::fmt::Write as _;

use prism_material::fields::MatValue;
use prism_particles::curve::CurveValue;
use prism_particles::fields::FieldValue;
use prism_particles::{Interpolation, ParticleCurve, ParticleGradient};

use super::doc::{self, Kind, Node};

/// One step of a path into a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seg {
    /// The field of a struct `( name: .. )`.
    Field(String),
    /// The entry of a map `{ "key": .. }`.
    Key(String),
}

impl Seg {
    /// `Seg::Field`.
    pub fn field(name: impl Into<String>) -> Self {
        Self::Field(name.into())
    }

    /// `Seg::Key`.
    pub fn key(name: impl Into<String>) -> Self {
        Self::Key(name.into())
    }
}

/// Sets the value at `path` to `value` (RON text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// Where.
    pub path: Vec<Seg>,
    /// The new value, as it is written in the file.
    pub value: String,
}

/// Why an edit could not be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    /// The file does not parse.
    Parse(String),
    /// A step of the path goes into something that is not a struct or a map (the text of the
    /// step).
    NotAContainer(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(m) => write!(f, "the file does not parse: {m}"),
            Self::NotAContainer(p) => write!(
                f,
                "cannot write `{p}`: the value there is not a struct or a map"
            ),
        }
    }
}

impl std::error::Error for EditError {}

fn child<'a>(node: &'a Node, seg: &Seg) -> Option<&'a Node> {
    match (&node.kind, seg) {
        (Kind::Struct(fields), Seg::Field(n)) => {
            fields.iter().find(|(k, _)| k.name == *n).map(|(_, v)| v)
        }
        (Kind::Map(entries), Seg::Key(k)) => entries
            .iter()
            .find(|(key, _)| matches!(&key.kind, Kind::Str(s) if s == k))
            .map(|(_, v)| v),
        (Kind::Named(_, inner), _) => child(inner, seg),
        _ => None,
    }
}

fn describe(path: &[Seg]) -> String {
    path.iter()
        .map(|s| match s {
            Seg::Field(n) | Seg::Key(n) => n.as_str(),
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// The leading whitespace of the line `offset` is on.
fn line_indent(text: &str, offset: usize) -> &str {
    let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..];
    let n = line.len() - line.trim_start_matches([' ', '\t']).len();
    &line[..n]
}

/// The new value for the missing steps `rest` of a path: `(a: (b: value))`.
fn nest(rest: &[Seg], value: &str) -> String {
    match rest.split_first() {
        None => value.to_string(),
        Some((Seg::Field(n), tail)) => format!("({n}: {})", nest(tail, value)),
        Some((Seg::Key(k), tail)) => format!("{{ {k:?}: {} }}", nest(tail, value)),
    }
}

/// `name: value` or `"key": value` for the first missing step.
fn entry_text(seg: &Seg, rest: &[Seg], value: &str) -> String {
    match seg {
        Seg::Field(n) => format!("{n}: {}", nest(rest, value)),
        Seg::Key(k) => format!("{k:?}: {}", nest(rest, value)),
    }
}

/// Where the last entry of a container ends and where its key starts (for the indentation).
fn last_entry(node: &Node) -> Option<(usize, usize)> {
    match &node.kind {
        Kind::Struct(f) => f.last().map(|(k, v)| (v.span.end, k.span.start)),
        Kind::Map(m) => m.last().map(|(k, v)| (v.span.end, k.span.start)),
        _ => None,
    }
}

/// The first non-blank byte at or after `from` that is not inside a comment.
fn skip_blank(text: &str, mut from: usize) -> usize {
    let b = text.as_bytes();
    loop {
        while from < b.len() && b[from].is_ascii_whitespace() {
            from += 1;
        }
        if text[from..].starts_with("//") {
            while from < b.len() && b[from] != b'\n' {
                from += 1;
            }
        } else if text[from..].starts_with("/*") {
            match text[from + 2..].find("*/") {
                Some(p) => from += p + 4,
                None => return b.len(),
            }
        } else {
            return from;
        }
    }
}

/// Inserts `entry` into the container `node` (a struct, a map or an empty `()`), after its last
/// entry, in the file's own style: one entry per line if the container is written that way.
fn insert_into(text: &str, node: &Node, entry: &str) -> String {
    let close = node.span.end - 1;
    let (open_ch, close_ch) = if text[node.span.start..].starts_with('{') {
        ('{', '}')
    } else {
        ('(', ')')
    };
    let mut out = String::with_capacity(text.len() + entry.len() + 16);
    match last_entry(node) {
        Some((end, key_start)) => {
            let multiline = text[node.span.start..close].contains('\n');
            let has_comma = text[skip_blank(text, end)..].starts_with(',');
            let at = if has_comma {
                skip_blank(text, end) + 1
            } else {
                end
            };
            out.push_str(&text[..at]);
            if multiline {
                let indent = line_indent(text, key_start);
                if !has_comma {
                    out.push(',');
                }
                let _ = write!(out, "\n{indent}{entry},");
            } else if has_comma {
                let _ = write!(out, " {entry},");
            } else {
                let _ = write!(out, ", {entry}");
            }
            out.push_str(&text[at..]);
        }
        None => {
            // Empty: `()`, `{}` or `( )`.
            let multiline = text[node.span.start..close].contains('\n');
            out.push_str(&text[..node.span.start]);
            if multiline {
                let outer = line_indent(text, node.span.start);
                let _ = write!(out, "{open_ch}\n{outer}    {entry},\n{outer}{close_ch}");
            } else {
                let _ = write!(out, "{open_ch}{entry}{close_ch}");
            }
            out.push_str(&text[node.span.end..]);
        }
    }
    out
}

fn apply_one(text: &str, edit: &Edit) -> Result<String, EditError> {
    let root = doc::parse(text, 0).map_err(|e| EditError::Parse(e.message))?;
    let mut node = &root;
    for (i, seg) in edit.path.iter().enumerate() {
        match child(node, seg) {
            Some(n) => node = n,
            None => {
                let is_container =
                    matches!(&node.kind, Kind::Struct(_) | Kind::Map(_) | Kind::Tuple(_))
                        && match &node.kind {
                            Kind::Tuple(t) => t.is_empty(),
                            _ => true,
                        };
                let wrong_kind = matches!(
                    (&node.kind, seg),
                    (Kind::Struct(_) | Kind::Tuple(_), Seg::Key(_)) | (Kind::Map(_), Seg::Field(_))
                );
                if !is_container || wrong_kind {
                    return Err(EditError::NotAContainer(describe(&edit.path[..=i])));
                }
                let entry = entry_text(seg, &edit.path[i + 1..], &edit.value);
                return Ok(insert_into(text, node, &entry));
            }
        }
    }
    let mut out = String::with_capacity(text.len() + edit.value.len());
    out.push_str(&text[..node.span.start]);
    out.push_str(&edit.value);
    out.push_str(&text[node.span.end..]);
    Ok(out)
}

/// The indentation of the line the value at `path` is (or would be) written on: what a value that
/// continues on the next lines (a long curve) indents them from.
pub fn indent_at(text: &str, path: &[Seg]) -> String {
    let Ok(root) = doc::parse(text, 0) else {
        return String::new();
    };
    let mut node = &root;
    for seg in path {
        match child(node, seg) {
            Some(n) => node = n,
            None => {
                let close = node.span.end.saturating_sub(1).max(node.span.start);
                let multi = text[node.span.start..close].contains('\n');
                return match last_entry(node) {
                    Some((_, key)) if multi => line_indent(text, key).to_string(),
                    None if multi => format!("{}    ", line_indent(text, node.span.start)),
                    _ => line_indent(text, node.span.start).to_string(),
                };
            }
        }
    }
    line_indent(text, node.span.start).to_string()
}

/// Applies `edits` in order to the text of a `.vfx.ron`. A value that is already there is replaced
/// in place; one that is missing is added to the deepest struct or map that exists on its path.
pub fn apply(text: &str, edits: &[Edit]) -> Result<String, EditError> {
    let mut out = text.to_string();
    for e in edits {
        out = apply_one(&out, e)?;
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------
// Values
// ------------------------------------------------------------------------------------------------

fn num(v: f32) -> String {
    if v.is_nan() {
        "NaN".into()
    } else if v.is_infinite() {
        if v > 0.0 { "inf" } else { "-inf" }.into()
    } else {
        format!("{v:?}")
    }
}

fn color(c: bevy::color::LinearRgba) -> String {
    format!(
        "Rgba({}, {}, {}, {})",
        num(c.red),
        num(c.green),
        num(c.blue),
        num(c.alpha)
    )
}

fn list(items: Vec<String>, indent: &str) -> String {
    if items.len() <= 3 {
        format!("[{}]", items.join(", "))
    } else {
        let inner = format!("{indent}    ");
        let mut s = String::from("[\n");
        for it in items {
            let _ = writeln!(s, "{inner}{it},");
        }
        let _ = write!(s, "{indent}]");
        s
    }
}

fn curve<T: CurveValue>(
    c: &ParticleCurve<T>,
    indent: &str,
    value: impl Fn(&T) -> String,
) -> String {
    let keys = c
        .key_list()
        .iter()
        .enumerate()
        .map(|(i, (t, v))| {
            // `(t, v)`, with the segment the key starts and its explicit tangents when it has any.
            let segment = c.segment_override(i);
            let tangents = c.explicit_tangents(i);
            let mut s = format!("({}, {}", num(*t), value(v));
            if segment.is_some() || tangents.is_some() {
                let _ = write!(s, ", {}", segment.map_or("Default", Interpolation::name));
            }
            if let Some((a, b)) = tangents {
                let _ = write!(s, ", ({}, {})", value(&a), value(&b));
            }
            s.push(')');
            s
        })
        .collect();
    let name = match c.interpolation() {
        Interpolation::Linear => "Keys",
        other => other.name(),
    };
    format!("{name}({})", list(keys, indent))
}

fn gradient(g: &ParticleGradient, indent: &str) -> String {
    let keys = g
        .key_list()
        .iter()
        .map(|(t, c)| format!("({}, {})", num(*t), color(*c)))
        .collect();
    format!("Keys({})", list(keys, indent))
}

/// An emitter's spawners as a `.vfx.ron` writes them: the `[Burst(..), Rate(..)]` list.
pub fn write_spawns(spawns: &[prism_particles::Spawn], indent: &str) -> String {
    use prism_particles::SpawnKind as K;
    let items: Vec<String> = spawns
        .iter()
        .map(|s| {
            let window = s
                .window_range()
                .map(|(a, b)| format!(", at: {}, until: {}", num(a), num(b)))
                .unwrap_or_default();
            match s.kind() {
                K::Rate(r) => format!("Rate(per_second: {}{window})", num(*r)),
                K::PerMeter(r) => format!("PerMeter(per_meter: {}{window})", num(*r)),
                K::Bursts(b) if b.len() == 1 => {
                    format!("Burst(at: {}, count: {})", num(b[0].0), b[0].1)
                }
                K::Bursts(b) => format!(
                    "Bursts([{}])",
                    b.iter()
                        .map(|(t, n)| format!("({}, {n})", num(*t)))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                K::OnDeathOf { parent, per_death } => {
                    format!("OnDeathOf(parent: {parent:?}, count: {per_death})")
                }
                K::OnCollisionOf { parent, per_hit } => {
                    format!("OnCollisionOf(parent: {parent:?}, count: {per_hit})")
                }
            }
        })
        .collect();
    list(items, indent)
}

/// A parameter's default as the `params: { .. }` map of a `.vfx.ron` writes it.
pub fn write_param(v: &crate::params::ParamValue) -> String {
    use crate::params::ParamValue as P;
    match v {
        P::Float(x) => format!("Float({})", num(*x)),
        P::Vec2(v) => format!("Vec2({}, {})", num(v.x), num(v.y)),
        P::Vec3(v) => format!("Vec3({}, {}, {})", num(v.x), num(v.y), num(v.z)),
        P::Vec4(v) => format!(
            "Vec4({}, {}, {}, {})",
            num(v.x),
            num(v.y),
            num(v.z),
            num(v.w)
        ),
        P::Color(c) => format!("Color({})", color(*c)),
    }
}

/// A module field's value as a `.vfx.ron` writes it. `indent` is the indentation of the line the
/// field is written on (a long curve or gradient continues on the lines below it). `None` for a
/// value a `.vfx.ron` cannot write (a texture or an enum).
pub fn write_value(value: &FieldValue, indent: &str) -> Option<String> {
    Some(match value {
        FieldValue::Curve(c) => curve(c, indent, |v| num(*v)),
        FieldValue::CurveVec2(c) => curve(c, indent, |v| format!("({}, {})", num(v.x), num(v.y))),
        FieldValue::CurveVec3(c) => curve(c, indent, |v| {
            format!("({}, {}, {})", num(v.x), num(v.y), num(v.z))
        }),
        FieldValue::Gradient(g) => gradient(g, indent),
        FieldValue::Param(v) => mat_value(v)?,
        FieldValue::Struct(members) => {
            let inner = members
                .iter()
                .map(|(name, v)| Some(format!("{name}: {}", mat_value(v)?)))
                .collect::<Option<Vec<_>>>()?;
            format!("({})", inner.join(", "))
        }
    })
}

/// A scalar, vector, color or bool as a `.vfx.ron` writes it.
fn mat_value(v: &MatValue) -> Option<String> {
    Some(match v {
        MatValue::F32(x) => num(*x),
        MatValue::U32(x) => x.to_string(),
        MatValue::I32(x) => x.to_string(),
        MatValue::Bool(b) => b.to_string(),
        MatValue::Vec2(v) => format!("({}, {})", num(v.x), num(v.y)),
        MatValue::Vec3(v) => format!("({}, {}, {})", num(v.x), num(v.y), num(v.z)),
        MatValue::Vec4(v) => {
            format!("({}, {}, {}, {})", num(v.x), num(v.y), num(v.z), num(v.w))
        }
        MatValue::Color(c) => color(*c),
        MatValue::Mat4(m) => {
            let cols: Vec<String> = m.to_cols_array().iter().map(|x| num(*x)).collect();
            format!("({})", cols.join(", "))
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(path: &[Seg], value: &str) -> Edit {
        Edit {
            path: path.to_vec(),
            value: value.to_string(),
        }
    }

    const FILE: &str = r#"// An effect.
(
    duration: 2.0, // seconds
    emitters: {
        // The fire.
        "fire": (
            module: (
                type: "fire",
                params: (
                    speed: 3.2, // m/s
                    life: 1.3,
                ),
            ),
            capacity: 512,
        ),
        "smoke": (module: (type: "smoke")),
    },
)
"#;

    fn path(parts: &[&str]) -> Vec<Seg> {
        // "name" = a field, "\"name\"" = a map key.
        parts
            .iter()
            .map(|p| match p.strip_prefix('"') {
                Some(k) => Seg::key(k.trim_end_matches('"')),
                None => Seg::field(*p),
            })
            .collect()
    }

    #[test]
    fn replaces_a_value_in_place_and_keeps_everything_else() {
        let p = path(&["emitters", "\"fire", "module", "params", "speed"]);
        let out = apply(FILE, &[edit(&p, "4.5")]).unwrap();
        assert_eq!(out, FILE.replace("speed: 3.2,", "speed: 4.5,"));
        assert!(out.contains("// m/s") && out.contains("// The fire."));
    }

    #[test]
    fn inserts_a_missing_field_in_the_style_of_its_neighbours() {
        let p = path(&["emitters", "\"fire", "module", "params", "drag"]);
        let out = apply(FILE, &[edit(&p, "0.5")]).unwrap();
        assert_eq!(
            out,
            FILE.replace(
                "life: 1.3,\n",
                "life: 1.3,\n                    drag: 0.5,\n"
            )
        );
    }

    #[test]
    fn inserts_a_whole_missing_branch_on_one_line() {
        // `smoke` has a module with no `params`.
        let p = path(&["emitters", "\"smoke", "module", "params", "rise"]);
        let out = apply(FILE, &[edit(&p, "1.4")]).unwrap();
        assert!(
            out.contains(r#""smoke": (module: (type: "smoke", params: (rise: 1.4)))"#),
            "{out}"
        );
        // A map key that does not exist yet.
        let p = path(&["emitters", "\"sparks", "module", "params", "speed"]);
        let out = apply(FILE, &[edit(&p, "9.0")]).unwrap();
        assert!(
            out.contains(r#""sparks": (module: (params: (speed: 9.0)))"#),
            "{out}"
        );
        // Both parse, and the edits keep the rest.
        assert!(doc::parse(&out, 0).is_ok());
        assert!(out.contains("// The fire."));
    }

    #[test]
    fn inserts_into_an_empty_struct_and_the_root() {
        let out = apply("(\n)\n", &[edit(&path(&["duration"]), "1.5")]).unwrap();
        assert_eq!(out, "(\n    duration: 1.5,\n)\n");
        let out = apply("()", &[edit(&path(&["a"]), "1")]).unwrap();
        assert_eq!(out, "(a: 1)");
        let out = apply("(a: 1,)", &[edit(&path(&["b"]), "2")]).unwrap();
        assert_eq!(out, "(a: 1, b: 2,)");
        // A named root.
        let out = apply("Vfx(\n    a: 1,\n)", &[edit(&path(&["b"]), "2")]).unwrap();
        assert_eq!(out, "Vfx(\n    a: 1,\n    b: 2,\n)");
    }

    #[test]
    fn several_edits_apply_in_order_and_paths_through_values_fail() {
        let edits = [
            edit(&path(&["duration"]), "3.0"),
            edit(&path(&["emitters", "\"fire", "capacity"]), "1024"),
        ];
        let out = apply(FILE, &edits).unwrap();
        assert!(out.contains("duration: 3.0, // seconds") && out.contains("capacity: 1024,"));
        let e = apply(FILE, &[edit(&path(&["duration", "x"]), "1")]).unwrap_err();
        assert!(matches!(e, EditError::NotAContainer(_)), "{e}");
        assert!(apply("(a:", &[]).is_ok(), "no edits: nothing parsed");
        assert!(matches!(
            apply("(a:", &[edit(&path(&["a"]), "1")]),
            Err(EditError::Parse(_))
        ));
    }

    #[test]
    fn values_are_written_the_way_files_do_and_read_back() {
        use bevy::color::LinearRgba;
        let c = ParticleCurve::keys([(0.0, 0.5), (0.25, 2.1), (1.0, 2.9)]).smooth();
        let t = write_value(&FieldValue::Curve(c.clone()), "").unwrap();
        assert_eq!(t, "Smooth([(0.0, 0.5), (0.25, 2.1), (1.0, 2.9)])");
        let g = ParticleGradient::keys([
            (0.0, LinearRgba::new(4.0, 3.6, 2.8, 1.0)),
            (0.12, LinearRgba::new(3.0, 2.2, 1.2, 1.0)),
            (0.4, LinearRgba::new(1.1, 0.8, 0.55, 0.8)),
            (1.0, LinearRgba::new(0.1, 0.07, 0.06, 0.0)),
        ]);
        let t = write_value(&FieldValue::Gradient(g), "        ").unwrap();
        assert!(
            t.starts_with("Keys([\n            (0.0, Rgba(4.0, 3.6, 2.8, 1.0)),"),
            "{t}"
        );
        assert!(t.ends_with("\n        ])"), "{t}");
        assert!(doc::parse(&t, 0).is_ok());
        assert_eq!(
            write_value(&FieldValue::param(Vec3::new(1.0, -2.5, 0.0)), ""),
            Some("(1.0, -2.5, 0.0)".into())
        );
        assert_eq!(write_value(&FieldValue::param(7u32), ""), Some("7".into()));
        assert_eq!(
            write_value(&FieldValue::param(f32::NAN), ""),
            Some("NaN".into())
        );
        assert_eq!(
            write_value(&FieldValue::param(true), ""),
            Some("true".into())
        );
    }

    use bevy::math::Vec3;
}
