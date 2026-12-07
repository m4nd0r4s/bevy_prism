//! The key maps of §4.9 as a table (session U8): every row of the proposal's table, no chord bound
//! to two actions in one map, and no map removes a default.

use bevy::input::keyboard::KeyCode as K;
use prism_inspector::widgets::node_canvas::keymap::{
    ACTIONS, Action, Chord, KeyMap, action_for, chords, hint, prism_chords,
};

fn has(map: KeyMap, a: Action, c: Chord) -> bool {
    chords(map, a).contains(&c)
}

#[test]
fn the_rows_of_the_proposals_table() {
    use Action::*;
    use KeyMap::*;
    // Prism (default).
    for (a, c) in [
        (AddNode, Chord::key(K::Tab)),
        (Delete, Chord::key(K::Delete)),
        (Delete, Chord::key(K::Backspace)),
        (Duplicate, Chord::cmd(K::KeyD)),
        (Mute, Chord::key(K::KeyM)),
        (Fold, Chord::key(K::KeyH)),
        (TogglePreview, Chord::key(K::KeyP)),
        (Group, Chord::cmd(K::KeyG)),
        (Ungroup, Chord::cmd_shift(K::KeyG)),
        (FrameSelection, Chord::key(K::KeyF)),
        (FrameAll, Chord::key(K::KeyA)),
        (FrameAll, Chord::key(K::Home)),
        (Tidy, Chord::shift(K::KeyT)),
        (Rename, Chord::key(K::F2)),
        (Docs, Chord::key(K::F1)),
        (Shortcuts, Chord::shift(K::Slash)),
    ] {
        assert!(has(Prism, a, c), "Prism: {a:?} {c:?}");
    }
    // Blender.
    for (a, c) in [
        (AddNode, Chord::shift(K::KeyA)),
        (Delete, Chord::key(K::KeyX)),
        (Delete, Chord::key(K::Delete)),
        (Duplicate, Chord::shift(K::KeyD)),
        (Mute, Chord::key(K::KeyM)),
        (Fold, Chord::cmd(K::KeyH)),
        (TogglePreview, Chord::shift(K::KeyH)),
        (Group, Chord::cmd(K::KeyJ)),
        (Ungroup, Chord::alt(K::KeyP)),
        (FrameSelection, Chord::key(K::NumpadDecimal)),
        (FrameAll, Chord::key(K::Home)),
    ] {
        assert!(has(Blender, a, c), "Blender: {a:?} {c:?}");
    }
    // Unity Shader Graph.
    for (a, c) in [
        (AddNode, Chord::key(K::Space)),
        (Delete, Chord::key(K::Delete)),
        (Duplicate, Chord::cmd(K::KeyD)),
        (Mute, Chord::key(K::KeyM)),
        (TogglePreview, Chord::cmd(K::KeyT)),
        (Group, Chord::cmd(K::KeyG)),
        (Ungroup, Chord::cmd(K::KeyU)),
        (FrameSelection, Chord::key(K::KeyF)),
        (FrameAll, Chord::key(K::KeyA)),
    ] {
        assert!(has(Unity, a, c), "Unity: {a:?} {c:?}");
    }
}

#[test]
fn a_map_never_removes_a_default() {
    for map in KeyMap::ALL {
        for a in ACTIONS {
            for c in prism_chords(a) {
                assert!(has(map, a, c), "{map:?} lost {a:?} {c:?}");
            }
        }
    }
}

#[test]
fn no_chord_is_bound_to_two_actions_in_a_map() {
    for map in KeyMap::ALL {
        let mut seen: Vec<(Chord, Action)> = Vec::new();
        for a in ACTIONS {
            for c in chords(map, a) {
                if let Some((_, other)) = seen.iter().find(|(x, _)| *x == c) {
                    panic!("{map:?}: {c:?} is {other:?} and {a:?}");
                }
                seen.push((c, a));
            }
        }
    }
}

#[test]
fn every_action_has_a_key_and_a_hint_in_every_map() {
    for map in KeyMap::ALL {
        for a in ACTIONS {
            assert!(!chords(map, a).is_empty(), "{map:?} {a:?}");
            assert!(!hint(map, a).is_empty());
        }
    }
    // The first hint of an action is the map's own key.
    assert_eq!(hint(KeyMap::Blender, Action::AddNode), "Shift+A");
    assert_eq!(hint(KeyMap::Prism, Action::AddNode), "Tab");
}

#[test]
fn a_chord_finds_its_action_and_the_maps_parse_by_name() {
    assert_eq!(
        action_for(KeyMap::Blender, Chord::key(K::KeyX)),
        Some(Action::Delete)
    );
    assert_eq!(action_for(KeyMap::Prism, Chord::key(K::KeyX)), None);
    assert_eq!(
        action_for(KeyMap::Blender, Chord::key(K::Tab)),
        Some(Action::AddNode),
        "Tab still works in the Blender map"
    );
    assert_eq!(KeyMap::parse("blender"), KeyMap::Blender);
    assert_eq!(KeyMap::parse("Unity"), KeyMap::Unity);
    assert_eq!(KeyMap::parse("default"), KeyMap::Prism);
    assert_eq!(KeyMap::parse("nonsense"), KeyMap::Prism);
    for m in KeyMap::ALL {
        assert_eq!(KeyMap::parse(m.id()), m);
    }
}
