//! The fuzzy matcher the quick-add palette, the command palette and the list filters share
//! (`docs/ux-overhaul-proposal.md` §3.3; prism-az1.5).
//!
//! It lives here, under [`prism_nodes`](crate), because the quick-add palette (`edit`) is below the
//! inspector in the dependency order; `prism_inspector_core::fuzzy` re-exports it, which is the
//! path the UI code uses.
//!
//! The score of a word against one field: an exact match beats a prefix of the field, which beats
//! a prefix of a word inside it, which beats a substring, which beats letters in order with a
//! penalty per gap. A query is a list of whitespace-separated words and **every** word has to
//! match: the title counts four times, the keywords three, the category twice, and the
//! description only as a substring (letters in order would match everything).
//!
//! ```
//! use prism_nodes::fuzzy::{Haystack, match_ranges, score};
//!
//! let hay = Haystack::new("Save material", "Materials", "write,store", "");
//! assert!(score(&hay, "sav mat").is_some());
//! assert!(score(&hay, "zzzz").is_none());
//! assert_eq!(match_ranges("mat", "Save material"), vec![5..8]);
//! ```

use std::ops::Range;

/// Fuzzy score of `query` (already trimmed and lower-cased, one word) against one field: higher
/// is better, `None` if it does not match.
pub fn field_score(query: &str, field: &str) -> Option<i32> {
    field_score_lower(query, &field.to_ascii_lowercase())
}

/// [`field_score`] for a field that is already lower-cased (no allocation).
pub fn field_score_lower(query: &str, f: &str) -> Option<i32> {
    if f == query {
        return Some(1000);
    }
    if f.starts_with(query) {
        return Some(800 - f.len() as i32);
    }
    if f.split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(query))
    {
        return Some(600 - f.len() as i32);
    }
    if let Some(i) = f.find(query) {
        return Some(400 - i as i32);
    }
    // Letters in order, with a penalty per gap.
    let mut it = f.chars().enumerate();
    let mut last: Option<usize> = None;
    let mut gaps = 0;
    for q in query.chars() {
        let (i, _) = it.find(|(_, c)| *c == q)?;
        if let Some(l) = last
            && i > l + 1
        {
            gaps += 1;
        }
        last = Some(i);
    }
    Some(200 - 20 * gaps)
}

/// An entry prepared for matching: its fields lower-cased once, so a search over thousands of
/// entries allocates nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Haystack {
    title: String,
    category: String,
    keywords: Vec<String>,
    description: String,
}

impl Haystack {
    /// An entry. `keywords` is a comma-separated list.
    pub fn new(title: &str, category: &str, keywords: &str, description: &str) -> Self {
        Self {
            title: title.to_ascii_lowercase(),
            category: category.to_ascii_lowercase(),
            keywords: keywords
                .split(',')
                .map(|k| k.trim().to_ascii_lowercase())
                .filter(|k| !k.is_empty())
                .collect(),
            description: description.to_ascii_lowercase(),
        }
    }
}

/// The score of one query word against an entry (`None` if it matches no field).
fn word_score(word: &str, h: &Haystack) -> Option<i32> {
    [
        field_score_lower(word, &h.title).map(|s| s * 4),
        field_score_lower(word, &h.category).map(|s| s * 2),
        h.keywords
            .iter()
            .filter_map(|k| field_score_lower(word, k))
            .max()
            .map(|s| s * 3),
        // The description only by substring: letters in order would match everything.
        h.description.contains(word).then_some(100),
    ]
    .into_iter()
    .flatten()
    .max()
}

/// The score of `hay` for `query`: every whitespace-separated word must match. `Some(0)` for an
/// empty query.
pub fn score(hay: &Haystack, query: &str) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    score_lower(hay, &q)
}

/// [`score`] for a query that is already trimmed and lower-cased.
pub fn score_lower(hay: &Haystack, query: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let mut total = 0;
    for word in query.split_whitespace() {
        total += word_score(word, hay)?;
    }
    Some(total)
}

/// The score of an entry given as plain strings (for callers that do not keep a [`Haystack`]).
pub fn score_fields(
    title: &str,
    category: &str,
    keywords: &str,
    description: &str,
    query: &str,
) -> Option<i32> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let mut total = 0;
    for word in q.split_whitespace() {
        let best = [
            field_score(word, title).map(|s| s * 4),
            field_score(word, category).map(|s| s * 2),
            keywords
                .split(',')
                .filter_map(|k| field_score(word, k.trim()))
                .max()
                .map(|s| s * 3),
            description
                .to_ascii_lowercase()
                .contains(word)
                .then_some(100),
        ]
        .into_iter()
        .flatten()
        .max()?;
        total += best;
    }
    Some(total)
}

/// The indices of `entries` that match `query`, best first; a tie keeps the entries' order. An
/// empty query keeps all of them in order. At most `limit` are returned.
pub fn rank(entries: &[Haystack], query: &str, limit: usize) -> Vec<(usize, i32)> {
    let q = query.trim().to_ascii_lowercase();
    let mut hits: Vec<(usize, i32)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, h)| score_lower(h, &q).map(|s| (i, s)))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.truncate(limit);
    hits
}

/// The byte ranges of `text` the query's words matched, for highlighting: a prefix or substring
/// match is one range, a letters-in-order match is one range per letter. Sorted and merged; empty
/// for an empty query or no match.
pub fn match_ranges(query: &str, text: &str) -> Vec<Range<usize>> {
    let lower = text.to_ascii_lowercase();
    let q = query.trim().to_ascii_lowercase();
    let mut out: Vec<Range<usize>> = Vec::new();
    for word in q.split_whitespace() {
        // A prefix of a word first, then any substring.
        let mut found = None;
        let mut seg_start = None;
        for (i, c) in lower
            .char_indices()
            .chain(std::iter::once((lower.len(), ' ')))
        {
            if c.is_alphanumeric() {
                seg_start.get_or_insert(i);
            } else if let Some(s) = seg_start.take()
                && lower[s..i].starts_with(word)
            {
                found = Some(s..s + word.len());
                break;
            }
        }
        if found.is_none() {
            found = lower.find(word).map(|i| i..i + word.len());
        }
        match found {
            Some(r) => out.push(r),
            None => {
                // Letters in order.
                let mut from = 0;
                let mut letters = Vec::new();
                for ch in word.chars() {
                    match lower[from..].find(ch) {
                        Some(i) => {
                            let at = from + i;
                            letters.push(at..at + ch.len_utf8());
                            from = at + ch.len_utf8();
                        }
                        None => {
                            letters.clear();
                            break;
                        }
                    }
                }
                out.extend(letters);
            }
        }
    }
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Haystack> {
        [
            ("Mul", "Math", "multiply,times", ""),
            ("Clamp", "Math", "limit", ""),
            (
                "Material: Save",
                "Materials",
                "write,store",
                "writes the file",
            ),
            ("Open panel: Materials", "Navigate", "", ""),
        ]
        .iter()
        .map(|(t, c, k, d)| Haystack::new(t, c, k, d))
        .collect()
    }

    #[test]
    fn ranking_prefers_exact_then_prefix_then_word_prefix_then_substring_then_letters() {
        assert!(field_score("mul", "mul") > field_score("mul", "multiply"));
        assert!(field_score("mul", "multiply") > field_score("mul", "smooth mul"));
        assert!(field_score("mul", "smooth mul") > field_score("mul", "formula"));
        assert!(field_score("mul", "formula") > field_score("mul", "m u l"));
        assert!(
            field_score("mul", "m a u b l").is_some(),
            "letters in order"
        );
        assert!(field_score("mul", "lum").is_none());
    }

    #[test]
    fn every_word_has_to_match_and_titles_beat_keywords() {
        let e = entries();
        let top = |q: &str| rank(&e, q, 10).first().map(|h| h.0);
        assert_eq!(top("mul"), Some(0));
        assert_eq!(top("multiply"), Some(0), "a keyword");
        assert_eq!(top("clmp"), Some(1), "letters in order");
        assert_eq!(top("save mat"), Some(2));
        assert!(rank(&e, "mul zzzzqq", 10).is_empty());
        assert_eq!(rank(&e, "", 10).len(), e.len(), "an empty query keeps all");
        assert_eq!(rank(&e, "", 10)[1].0, 1, "in order");
        assert_eq!(rank(&e, "", 2).len(), 2, "limit");
    }

    #[test]
    fn the_description_matches_only_as_a_substring() {
        let e = entries();
        assert_eq!(top_of(&e, "file"), Some(2));
        assert!(rank(&e, "fle", 10).is_empty(), "not letters in order");
    }

    fn top_of(e: &[Haystack], q: &str) -> Option<usize> {
        rank(e, q, 10).first().map(|h| h.0)
    }

    #[test]
    fn highlights_are_byte_ranges_of_the_match() {
        assert_eq!(match_ranges("mat", "Save material"), vec![5..8]);
        assert_eq!(match_ranges("mat", "Material: Save"), vec![0..3]);
        assert_eq!(match_ranges("sa ma", "Save material"), vec![0..2, 5..7]);
        assert_eq!(match_ranges("clmp", "Clamp"), vec![0..2, 3..5]);
        assert!(match_ranges("", "x").is_empty());
        assert!(match_ranges("zz", "abc").is_empty());
    }

    /// The budget of §7.1: at most 1 ms for 2,000 entries (release); a debug build is slower, so
    /// the bound there only catches an accident (a quadratic loop).
    #[test]
    fn two_thousand_entries_rank_within_the_budget() {
        let words = [
            "mul", "add", "noise", "fbm", "voronoi", "gradient", "blend", "mix",
        ];
        let e: Vec<Haystack> = (0..2000)
            .map(|i| {
                let t = format!("{} {} {}", words[i % 8], words[(i / 8) % 8], i);
                Haystack::new(
                    &t,
                    words[(i / 3) % 8],
                    "keyword,other,third",
                    "a description",
                )
            })
            .collect();
        let t = std::time::Instant::now();
        let hits = rank(&e, "nse vor", 50);
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        assert!(!hits.is_empty());
        let budget = if cfg!(debug_assertions) { 25.0 } else { 1.0 };
        assert!(
            ms <= budget,
            "{ms:.2} ms for 2,000 entries (budget {budget} ms)"
        );
    }
}
