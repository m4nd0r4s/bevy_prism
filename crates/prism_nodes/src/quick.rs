//! The model behind quick-add v2 (proposal §4.5, session U8): the chips, the ranking with the
//! user's recents, favorites and frequency, the synonym that matched ("≈ lerp"), the entries a
//! typed number or operator makes (`0.5`, `1,0,0`, `#ff8800`, `*`), and the wire-drop filters.
//!
//! All of it is a pure function of the palette's entries ([`crate::edit::palette_items`]) and
//! what the caller knows of the user ([`Usage`]), so the list's behavior is tested with no UI.

use std::collections::BTreeMap;

use crate::edit::{PaletteItem, search_score};
use crate::fuzzy;
use crate::lit::Lit;
use crate::model::Op;
use crate::ty::Ty;

/// The chip row of the popup (`All`, `Recent` and `Favorites` come first).
pub const CHIPS: [&str; 6] = ["All", "Recent", "Favorites", "Math", "Color", "Texture"];

/// What the quick-add remembers of the user (the UI keeps it in `UiPrefs`, never in a `.pgraph`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// The keys of the entries added last, most recent first.
    pub recent: Vec<String>,
    /// The keys of the favorites.
    pub favorites: Vec<String>,
    /// How often each entry was added, as a decaying count.
    pub counts: BTreeMap<String, f32>,
}

/// How many recents are kept.
pub const RECENT_MAX: usize = 24;

impl Usage {
    /// Records that `key` was added: it becomes the most recent and its count grows after every
    /// count has decayed a little (a node used a month ago stops outranking one used today).
    pub fn record(&mut self, key: &str) {
        self.recent.retain(|k| k != key);
        self.recent.insert(0, key.to_string());
        self.recent.truncate(RECENT_MAX);
        for c in self.counts.values_mut() {
            *c *= 0.97;
        }
        *self.counts.entry(key.to_string()).or_insert(0.0) += 1.0;
        self.counts.retain(|_, c| *c > 0.05);
    }

    /// Adds or removes `key` from the favorites.
    pub fn toggle_favorite(&mut self, key: &str) {
        if self.favorites.iter().any(|k| k == key) {
            self.favorites.retain(|k| k != key);
        } else {
            self.favorites.push(key.to_string());
        }
    }

    /// Is `key` a favorite?
    pub fn is_favorite(&self, key: &str) -> bool {
        self.favorites.iter().any(|k| k == key)
    }

    /// The ranking bonus of an entry: its place among the recents and its count, small next to a
    /// match (a prefix of the name is worth thousands).
    fn bonus(&self, key: &str) -> i32 {
        let recent = self
            .recent
            .iter()
            .position(|k| k == key)
            .map_or(0, |i| (60 - 4 * i as i32).max(0));
        let count = self
            .counts
            .get(key)
            .map_or(0, |c| (c * 8.0).min(80.0) as i32);
        let star = if self.is_favorite(key) { 40 } else { 0 };
        recent + count + star
    }
}

/// The chip an entry belongs to (`Math`, `Color`, `Texture`) or `Other`: by the category the
/// palette files it under.
pub fn chip_of(item: &PaletteItem) -> &'static str {
    let c = item.category.to_ascii_lowercase();
    match c.as_str() {
        "arithmetic" | "rounding" | "interpolation" | "powers" | "trigonometry" | "vector"
        | "logic" | "matrix" | "math" | "shaping" | "constants" => "Math",
        "color" | "colour" | "blend" => "Color",
        "texture" | "uv" | "sampling" => "Texture",
        _ => "Other",
    }
}

/// What a typed query makes instead of a palette entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    /// The op of the new node.
    pub op: Op,
    /// Its label (a color is labeled `Color`).
    pub label: Option<String>,
    /// What the first row says (`Const 0.5`).
    pub title: String,
    /// The type of the value, for the wire-drop filter.
    pub ty: Ty,
}

fn num(s: &str) -> Option<f32> {
    let s = s.trim();
    if s.is_empty() || s.starts_with('+') && s.len() == 1 {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))
    {
        return None;
    }
    if !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn fmt_f(v: f32) -> String {
    let t = format!("{v}");
    if t.contains('.') || t.contains('e') {
        t
    } else {
        format!("{t}.0")
    }
}

/// The node a typed query makes: `0.5` a float `Const`, `1,0,0` a `vec3` (two to four numbers a
/// vector), `#ff8800` (or `#f80`, `#rrggbbaa`) a `Color`, `*` `+` `-` `/` `%` the arithmetic node.
/// `None` for anything else (it searches the palette).
pub fn typed_entry(query: &str) -> Option<Typed> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let op = match q {
        "*" => Some(Op::Mul),
        "+" => Some(Op::Add),
        "-" => Some(Op::Sub),
        "/" => Some(Op::Div),
        "%" => Some(Op::Mod),
        _ => None,
    };
    if let Some(op) = op {
        let name = op.name().to_string();
        return Some(Typed {
            op,
            label: None,
            title: name,
            ty: Ty::F32,
        });
    }
    if let Some(hex) = q.strip_prefix('#') {
        let digits: Option<Vec<u8>> = hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect();
        let d = digits?;
        let byte = |i: usize| (d[2 * i] * 16 + d[2 * i + 1]) as f32 / 255.0;
        let short = |i: usize| (d[i] * 17) as f32 / 255.0;
        let rgba = match d.len() {
            3 => [short(0), short(1), short(2), 1.0],
            4 => [short(0), short(1), short(2), short(3)],
            6 => [byte(0), byte(1), byte(2), 1.0],
            8 => [byte(0), byte(1), byte(2), byte(3)],
            _ => return None,
        };
        // The hex is sRGB; a `Const` color is linear.
        let lin = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let lit = Lit::Rgba([lin(rgba[0]), lin(rgba[1]), lin(rgba[2]), rgba[3]]);
        return Some(Typed {
            op: Op::Const(lit),
            label: Some("Color".into()),
            title: format!("Color #{}", hex.to_ascii_lowercase()),
            ty: Ty::VEC4,
        });
    }
    if q.contains(',') {
        let parts: Vec<Option<f32>> = q.split(',').map(num).collect();
        if (2..=4).contains(&parts.len()) && parts.iter().all(Option::is_some) {
            let v: Vec<f32> = parts.into_iter().flatten().collect();
            let title = format!(
                "Const vec{}({})",
                v.len(),
                v.iter().map(|x| fmt_f(*x)).collect::<Vec<_>>().join(", ")
            );
            let ty = Ty::Vec(v.len() as u8, crate::ty::Scalar::F32);
            return Some(Typed {
                op: Op::Const(Lit::Vec(v)),
                label: None,
                title,
                ty,
            });
        }
        return None;
    }
    let v = num(q)?;
    Some(Typed {
        op: Op::Const(Lit::F32(v)),
        label: None,
        title: format!("Const {}", fmt_f(v)),
        ty: Ty::F32,
    })
}

/// How a quick-add query is narrowed (the chips and the wire-drop).
#[derive(Clone, Debug, Default)]
pub struct Filter<'a> {
    /// The chip (`All` and `""` keep everything).
    pub chip: &'a str,
    /// A wire of this type was dropped from an output: keep the entries with an input it fits.
    pub accepts: Option<Ty>,
    /// A wire was dropped from an **input** that takes this type: keep the entries with an output
    /// of a type that converts to it.
    pub produces: Option<Ty>,
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// The entry (an index into the palette's items).
    pub index: usize,
    /// Its score (the match plus the user's bonus).
    pub score: i32,
    /// The synonym that matched when the name did not (`lerp` for `Mix`).
    pub synonym: Option<String>,
    /// The input a wire dropped here connects to (`t`), when the list is filtered by a wire.
    pub connects: Option<String>,
}

/// The synonym of `item` the query matched: a keyword that matches while the title does not.
pub fn matched_synonym(item: &PaletteItem, query: &str) -> Option<String> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return None;
    }
    let title = item.title.to_ascii_lowercase();
    let all_in_title = q
        .split_whitespace()
        .all(|w| fuzzy::field_score_lower(w, &title).is_some_and(|s| s >= 400));
    if all_in_title {
        return None;
    }
    item.keywords
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .filter(|k| {
            q.split_whitespace()
                .all(|w| fuzzy::field_score(w, k).is_some_and(|s| s >= 400))
        })
        .max_by_key(|k| fuzzy::field_score(q.split_whitespace().next().unwrap_or(""), k))
        .map(String::from)
}

/// The rows for `query`, best first. An empty query lists the recents first (so the list is
/// never empty), then the rest by name; the `Recent` chip lists only the recents, `Favorites`
/// only the starred. A match ranks by its score plus the user's bonus (recents, count, a star),
/// the name's alphabet breaks a tie.
pub fn rank(items: &[PaletteItem], query: &str, filter: &Filter<'_>, usage: &Usage) -> Vec<Hit> {
    let q = query.trim();
    let mut hits: Vec<Hit> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        match filter.chip {
            "Recent" if !usage.recent.contains(&it.key) => continue,
            "Favorites" if !usage.is_favorite(&it.key) => continue,
            "Math" | "Color" | "Texture" if chip_of(it) != filter.chip => continue,
            _ => {}
        }
        let mut connects = None;
        if let Some(t) = filter.accepts {
            let Some(p) = it.first_input_for(t) else {
                continue;
            };
            connects = Some(it.inputs[p].0.clone());
        }
        if let Some(t) = filter.produces {
            let fits = it
                .outs
                .iter()
                .any(|(_, o)| o.is_none_or(|o| crate::ty::convert(o, t).is_ok()));
            if !fits {
                continue;
            }
        }
        let Some(m) = search_score(it, q) else {
            continue;
        };
        let bonus = usage.bonus(&it.key);
        hits.push(Hit {
            index: i,
            score: m + bonus,
            synonym: matched_synonym(it, q),
            connects,
        });
    }
    if q.is_empty() {
        // Recents first (in the order they were used), then the rest by name.
        hits.sort_by(|a, b| {
            let ra = usage.recent.iter().position(|k| *k == items[a.index].key);
            let rb = usage.recent.iter().position(|k| *k == items[b.index].key);
            match (ra, rb) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => {
                    let (fa, fb) = (
                        usage.is_favorite(&items[a.index].key),
                        usage.is_favorite(&items[b.index].key),
                    );
                    fb.cmp(&fa)
                        .then_with(|| items[a.index].title.cmp(&items[b.index].title))
                }
            }
        });
    } else {
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| items[a.index].title.cmp(&items[b.index].title))
        });
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_numbers_make_constants() {
        let t = typed_entry("0.5").unwrap();
        assert_eq!(t.op, Op::Const(Lit::F32(0.5)));
        assert_eq!(t.title, "Const 0.5");
        assert_eq!(typed_entry("-2").unwrap().op, Op::Const(Lit::F32(-2.0)));
        assert_eq!(typed_entry(".25").unwrap().op, Op::Const(Lit::F32(0.25)));
        let v = typed_entry("1, 0, 0").unwrap();
        assert_eq!(v.op, Op::Const(Lit::Vec(vec![1.0, 0.0, 0.0])));
        assert_eq!(v.ty, Ty::VEC3);
        assert!(typed_entry("1,2,3,4,5").is_none());
        assert!(typed_entry("1,a").is_none());
        assert!(typed_entry("mul").is_none());
        assert!(typed_entry("1e").is_none());
        assert!(typed_entry("-").is_some(), "`-` is Sub, not a number");
        assert_eq!(typed_entry("-").unwrap().op, Op::Sub);
        assert_eq!(typed_entry("*").unwrap().op, Op::Mul);
        assert_eq!(typed_entry("/").unwrap().op, Op::Div);
    }

    #[test]
    fn a_hex_color_is_a_linear_color_constant() {
        let t = typed_entry("#ff8800").unwrap();
        assert_eq!(t.label.as_deref(), Some("Color"));
        let Op::Const(Lit::Rgba(c)) = t.op else {
            panic!("not a color")
        };
        assert!((c[0] - 1.0).abs() < 1e-4 && c[3] == 1.0);
        assert!((c[1] - 0.2462).abs() < 1e-3, "{c:?}");
        assert_eq!(c[2], 0.0);
        assert!(typed_entry("#f80").is_some());
        assert!(typed_entry("#ff88").is_some());
        assert!(typed_entry("#ff880").is_none());
        assert!(typed_entry("#xyz").is_none());
    }

    #[test]
    fn usage_keeps_recents_in_order_and_decays_counts() {
        let mut u = Usage::default();
        u.record("op:Mul");
        u.record("op:Add");
        u.record("op:Mul");
        assert_eq!(u.recent, ["op:Mul", "op:Add"]);
        assert!(u.counts["op:Mul"] > u.counts["op:Add"]);
        for i in 0..40 {
            u.record(&format!("k{i}"));
        }
        assert_eq!(u.recent.len(), RECENT_MAX);
        u.toggle_favorite("op:Mul");
        assert!(u.is_favorite("op:Mul"));
        u.toggle_favorite("op:Mul");
        assert!(!u.is_favorite("op:Mul"));
    }
}
