//! The fuzzy matcher shared by the command palette, the node quick-add and the list filters
//! (`docs/ux-overhaul-proposal.md` §3.3).
//!
//! The implementation is `prism_nodes::fuzzy` (the quick-add palette lives in `prism_nodes`,
//! which is below this crate, so the code cannot live here); this module is the path the UI
//! uses. Ranking: an exact match, then a prefix, then a prefix of a word, then a substring, then
//! letters in order; every word of the query has to match; the title counts four times, the
//! keywords three, the category twice and the description only as a substring.

pub use prism_nodes::fuzzy::{
    Haystack, field_score, field_score_lower, match_ranges, rank, score, score_fields, score_lower,
};
