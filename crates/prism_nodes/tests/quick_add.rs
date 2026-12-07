//! Quick-add v2 (proposal §4.5, M2): the ranking, the synonyms, the typed numbers, the recents and
//! the favorites, the chips, the wire-drop filter and the `default_input` of a library function.

mod common;

use common::lib;
use prism_nodes::edit::{PaletteItem, palette_items};
use prism_nodes::quick::{Filter, Usage, rank, typed_entry};
use prism_nodes::{Graph, GraphStore, Kind, Ty};

fn items() -> Vec<PaletteItem> {
    palette_items(&Graph::new("t", Kind::Surface), &lib(), &GraphStore::new())
}

fn top(items: &[PaletteItem], q: &str, usage: &Usage) -> String {
    let hits = rank(items, q, &Filter::default(), usage);
    items[hits
        .first()
        .unwrap_or_else(|| panic!("no hit for `{q}`"))
        .index]
        .key
        .clone()
}

#[test]
fn synonyms_find_the_node() {
    let v = items();
    let u = Usage::default();
    assert_eq!(top(&v, "lerp", &u), "op:Mix");
    assert_eq!(top(&v, "clamp01", &u), "op:Saturate");
    assert_eq!(top(&v, "sin", &u), "op:Sin");
    assert_eq!(top(&v, "multiply", &u), "op:Mul");
    // The row says which synonym matched, and says nothing when the name did.
    let hits = rank(&v, "lerp", &Filter::default(), &u);
    assert_eq!(hits[0].synonym.as_deref(), Some("lerp"));
    let hits = rank(&v, "mul", &Filter::default(), &u);
    assert_eq!(hits[0].synonym, None);
}

#[test]
fn an_exact_prefix_beats_recency_but_recency_breaks_ties() {
    let v = items();
    let mut u = Usage::default();
    // `Mix` used a lot does not beat the node named `Mul` for the query `mul`.
    for _ in 0..30 {
        u.record("op:Mix");
    }
    assert_eq!(top(&v, "mul", &u), "op:Mul");
    // Two nodes that match equally: the one used last wins.
    let hits = rank(&v, "sin", &Filter::default(), &Usage::default());
    let plain: Vec<&str> = hits.iter().map(|h| v[h.index].key.as_str()).collect();
    let second = plain[1].to_string();
    let mut u = Usage::default();
    u.record(&second);
    let hits = rank(&v, "sin", &Filter::default(), &u);
    assert_eq!(v[hits[0].index].key, "op:Sin", "the exact name still leads");
    let pos = |h: &[prism_nodes::quick::Hit], k: &str| h.iter().position(|x| v[x.index].key == k);
    let after = pos(&hits, &second).unwrap();
    assert!(after <= 1, "the recent one moved up: {after}");
}

#[test]
fn an_empty_query_opens_on_the_recents_and_is_never_empty() {
    let v = items();
    let mut u = Usage::default();
    let all = rank(&v, "", &Filter::default(), &u);
    assert_eq!(all.len(), v.len());
    u.record("op:Mul");
    u.record("op:Mix");
    let hits = rank(&v, "", &Filter::default(), &u);
    assert_eq!(v[hits[0].index].key, "op:Mix");
    assert_eq!(v[hits[1].index].key, "op:Mul");
    let recent = rank(
        &v,
        "",
        &Filter {
            chip: "Recent",
            ..Default::default()
        },
        &u,
    );
    assert_eq!(recent.len(), 2);
    // With nothing recent the chip is empty but `All` is not.
    let none = rank(
        &v,
        "",
        &Filter {
            chip: "Recent",
            ..Default::default()
        },
        &Usage::default(),
    );
    assert!(none.is_empty());
}

#[test]
fn favorites_and_category_chips_narrow_the_list() {
    let v = items();
    let mut u = Usage::default();
    u.toggle_favorite("op:Dot");
    let fav = rank(
        &v,
        "",
        &Filter {
            chip: "Favorites",
            ..Default::default()
        },
        &u,
    );
    assert_eq!(fav.len(), 1);
    let math = rank(
        &v,
        "",
        &Filter {
            chip: "Math",
            ..Default::default()
        },
        &u,
    );
    assert!(math.iter().any(|h| v[h.index].key == "op:Mul"));
    assert!(
        math.iter()
            .all(|h| prism_nodes::quick::chip_of(&v[h.index]) == "Math")
    );
    let tex = rank(
        &v,
        "",
        &Filter {
            chip: "Texture",
            ..Default::default()
        },
        &u,
    );
    assert!(tex.iter().any(|h| v[h.index].key == "op:SampleTexture2d"));
    // A starred entry leads the unstarred in a list with no recents.
    let all = rank(&v, "", &Filter::default(), &u);
    assert_eq!(v[all[0].index].key, "op:Dot");
}

#[test]
fn a_wire_dropped_from_an_f32_lists_what_takes_it_and_names_the_input() {
    let v = items();
    let f = Filter {
        accepts: Some(Ty::F32),
        ..Default::default()
    };
    let hits = rank(&v, "mix", &f, &Usage::default());
    let mix = hits
        .iter()
        .find(|h| v[h.index].key == "op:Mix")
        .expect("Mix takes an f32");
    // M2: `Mix` takes a dropped wire as its `t`, not its `a`.
    assert_eq!(mix.connects.as_deref(), Some("t"));
    let hits = rank(&v, "smoothstep", &f, &Usage::default());
    assert_eq!(hits[0].connects.as_deref(), Some("x"));
    // Nodes without an input that fits are gone.
    let hits = rank(&v, "", &f, &Usage::default());
    assert!(hits.len() < v.len(), "the filter narrows the list");
    assert!(
        hits.iter().all(|h| h.connects.is_some()),
        "every row names its input"
    );
    // From an input: the entries that produce a vec3.
    let f = Filter {
        produces: Some(Ty::VEC3),
        ..Default::default()
    };
    let hits = rank(&v, "cross", &f, &Usage::default());
    assert_eq!(v[hits[0].index].key, "op:Cross");
}

#[test]
fn a_library_function_names_its_default_input() {
    use prism_nodes::NodeLibrary;
    let mut l = NodeLibrary::empty();
    let src = "/// Ramp.\n/// @node(category = \"Color\", default_input = \"t\")\nfn ramp(a: vec3<f32>, t: f32) -> vec3<f32> { return a * t; }\n";
    let report = l.scan_module("demo::ramp", src, None).expect("scans");
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    let sig = l.get("demo::ramp::ramp").expect("scanned");
    assert_eq!(sig.meta.default_input.as_deref(), Some("t"));
    let items = palette_items(&Graph::new("t", Kind::Surface), &l, &GraphStore::new());
    let it = items
        .iter()
        .find(|i| i.key == "call:demo::ramp::ramp")
        .unwrap();
    assert_eq!(it.first_input_for(Ty::F32), Some(1), "t, not a");
    // A wrong name is a note, not a silent default.
    let bad = src.replace("default_input = \"t\"", "default_input = \"zz\"");
    let mut l2 = NodeLibrary::empty();
    let report = l2.scan_module("demo::ramp", &bad, None).expect("scans");
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.message.contains("default_input")),
        "{:?}",
        report.notes
    );
}

#[test]
fn typed_entries_feed_the_first_row() {
    assert_eq!(typed_entry("0.5").unwrap().title, "Const 0.5");
    assert!(typed_entry("lerp").is_none());
}

#[test]
fn every_entry_has_a_signature_for_the_docs_pane() {
    let v = items();
    let mix = v.iter().find(|i| i.key == "op:Mix").unwrap();
    assert_eq!(
        mix.signature
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "t"]
    );
    assert!(mix.signature[2].default.is_some(), "t has a default");
    assert_eq!(mix.outs.len(), 1);
}

/// §7.1: matching the whole palette stays within a millisecond (release; a debug build only
/// catches an accident).
#[test]
fn ranking_the_palette_is_cheap() {
    let v = items();
    let u = Usage::default();
    let t = std::time::Instant::now();
    for _ in 0..20 {
        let _ = rank(&v, "nse", &Filter::default(), &u);
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0 / 20.0;
    let budget = if cfg!(debug_assertions) { 25.0 } else { 1.0 };
    assert!(ms <= budget, "{ms:.2} ms for {} entries", v.len());
}
