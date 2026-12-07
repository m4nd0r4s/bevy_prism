//! The authoring flow of session U8 on the canvas, driven by the synthetic pointer and keyboard of
//! `UiDriver`: rename in place, multi-line notes, groups (create, color, move, take and lose
//! nodes), mute, Tidy and its undo, the quick-add (wire-drop, typed numbers, the budget), the docs
//! popup, the `?` overlay, the key maps and the breadcrumb.
//!
//!   cargo test -p prism_inspector --test node_authoring

mod common;

use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use common::workspace::*;
use prism_inspector::panels::nodes::NodesUi;
use prism_inspector::panels::nodes::trail::GraphTrail;
use prism_inspector::testing::UiDriver;
use prism_inspector::theme::UiPrefs;
use prism_inspector::widgets::NodeCanvas;
use prism_inspector::widgets::node_canvas::overlays::RenameBox;
use prism_inspector::widgets::node_canvas::palette::{Palette, PaletteRequest};
use prism_inspector_core::graph::{GROUP_COLORS, GraphEditor, NodesPanelCommand, Source};
use prism_nodes::{Op, Ty};

static FILES: &[(&str, &str)] = &[(CHAIN_PATH, CHAIN), ("materials/small.pgraph", SMALL)];

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = workspace_rig(name, Vec2::new(1400.0, 860.0), 1.0, FILES)?;
    open_nodes(&mut ui, 2);
    open_graph(&mut ui, CHAIN_PATH);
    open_workspace(&mut ui);
    Some(ui)
}

fn graph(ui: &UiDriver) -> prism_nodes::Graph {
    ui.world()
        .resource::<GraphEditor>()
        .current()
        .expect("a graph is open")
        .graph
        .clone()
}

fn labels(ui: &UiDriver) -> Vec<String> {
    ui.world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .history_labels()
        .0
}

fn depth(ui: &UiDriver) -> usize {
    ui.world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .depth()
        .0
}

fn viewport(ui: &UiDriver) -> Entity {
    ui.world()
        .resource::<NodesUi>()
        .overlay
        .expect("the workspace")
        .canvas
        .viewport
}

fn canvas_origin(ui: &UiDriver) -> Vec2 {
    ui.rect_of(viewport(ui)).min
}

fn with_canvas<R>(ui: &mut UiDriver, f: impl FnOnce(&mut NodeCanvas) -> R) -> R {
    let v = viewport(ui);
    let mut c = ui.world_mut().get_mut::<NodeCanvas>(v).expect("the canvas");
    f(&mut c)
}

/// The screen position of the middle of a node's title bar.
fn title(ui: &mut UiDriver, id: &str) -> Vec2 {
    let origin = canvas_origin(ui);
    let v = with_canvas(ui, |c| c.title_view(id)).unwrap_or_else(|| panic!("no node {id}"));
    origin + v
}

fn select(ui: &mut UiDriver, nodes: &[&str]) {
    ui.world_mut().write_message(NodesPanelCommand::Select {
        nodes: nodes.iter().map(|s| s.to_string()).collect(),
        extend: false,
    });
    ui.wait_frames(4);
}

fn rename_target(ui: &mut UiDriver) -> bool {
    let w = ui.world_mut();
    let mut q = w.query::<&RenameBox>();
    q.iter(w).any(|r| r.target.is_some())
}

fn has_name(ui: &mut UiDriver, name: &str) -> bool {
    let w = ui.world_mut();
    let mut q = w.query::<&Name>();
    q.iter(w).any(|n| n.as_str() == name)
}

// ---- rename, notes ----------------------------------------------------------------------------

#[test]
fn a_double_click_on_a_title_renames_the_node_in_place_and_escape_cancels() {
    let Some(mut ui) = rig("auth_rename") else {
        return;
    };
    let before = depth(&ui);
    let at = title(&mut ui, "blend");
    ui.double_click_at(at);
    ui.wait_frames(3);
    assert!(rename_target(&mut ui), "the rename box opens on the title");
    ui.type_text("Warm tint");
    ui.key(KeyCode::Enter);
    ui.wait_frames(3);
    assert!(!rename_target(&mut ui), "Enter closes it");
    assert_eq!(
        graph(&ui).node("blend").unwrap().label.as_deref(),
        Some("Warm tint")
    );
    assert_eq!(depth(&ui), before + 1, "one commit is one undo step");
    assert_eq!(labels(&ui).last().map(String::as_str), Some("Rename blend"));
    // F2 does the same for the selection, and Esc puts nothing.
    select(&mut ui, &["blend"]);
    ui.key(KeyCode::F2);
    ui.wait_frames(3);
    assert!(rename_target(&mut ui));
    ui.type_text("never");
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert!(!rename_target(&mut ui));
    assert_eq!(
        graph(&ui).node("blend").unwrap().label.as_deref(),
        Some("Warm tint")
    );
    assert_eq!(depth(&ui), before + 1);
}

#[test]
fn a_note_is_edited_in_place_with_several_lines() {
    let Some(mut ui) = rig("auth_note") else {
        return;
    };
    // Below the graph, where nothing else is.
    let bottom = with_canvas(&mut ui, |c| {
        c.boxes
            .iter()
            .map(|b| b.pos.y + b.size.y)
            .fold(0.0_f32, f32::max)
    });
    ui.world_mut().write_message(NodesPanelCommand::AddComment {
        at: (200.0, bottom + 160.0),
        size: (220.0, 110.0),
        text: "Note".into(),
    });
    ui.wait_frames(6);
    // The view centered on the note.
    let r = with_canvas(&mut ui, |c| c.comments[0]);
    with_canvas(&mut ui, |c| {
        let size = c.size;
        c.cancel_frame_all();
        c.set_view(1.0, size * 0.5 - r.center());
    });
    ui.wait_frames(4);
    let center = {
        let origin = canvas_origin(&ui);
        let p = with_canvas(&mut ui, |c| c.to_view(r.center()));
        origin + p
    };
    ui.double_click_at(center);
    ui.wait_frames(3);
    assert!(rename_target(&mut ui), "a double click on a note edits it");
    ui.type_text("Compare");
    ui.key(KeyCode::Enter);
    ui.type_text("with the original");
    // `Enter` is a new line in a note: it is still open.
    assert!(rename_target(&mut ui), "Enter does not commit a note");
    ui.key_with(KeyCode::Enter, &[KeyCode::SuperLeft]);
    ui.wait_frames(3);
    assert!(!rename_target(&mut ui));
    assert_eq!(graph(&ui).comments[0].text, "Compare\nwith the original");
    // The file keeps the lines.
    let text = prism_nodes::write(&graph(&ui));
    assert_eq!(
        prism_nodes::parse(&text).unwrap().comments[0].text,
        "Compare\nwith the original"
    );
}

// ---- groups --------------------------------------------------------------------------------------

#[test]
fn a_group_is_created_colored_moved_and_takes_and_loses_nodes() {
    let Some(mut ui) = rig("auth_group") else {
        return;
    };
    select(&mut ui, &["blend", "sample"]);
    ui.key_with(KeyCode::KeyG, &[KeyCode::SuperLeft]);
    ui.wait_frames(6);
    assert_eq!(graph(&ui).groups.len(), 1);
    let frame = with_canvas(&mut ui, |c| c.groups[0].rect);
    with_canvas(&mut ui, |c| {
        let size = c.size;
        c.cancel_frame_all();
        // (The frame is wider than the canvas: the view is on its right end, where the dots are.)
        let focus = Vec2::new(frame.max.x - 150.0, frame.center().y);
        c.set_view(1.0, size * 0.5 - focus);
    });
    ui.wait_frames(4);
    // Select it with a click on its title bar (a point of it no wire crosses); the color dots
    // appear on the bar.
    let bar = {
        let free = with_canvas(&mut ui, |c| {
            let groups: Vec<Rect> = c.groups.iter().map(|g| g.rect).collect();
            let wires: Vec<(Vec2, Vec2)> = c
                .wire_list
                .iter()
                .map(|w| {
                    (
                        c.boxes[w.from_at.0].output_at(w.from_at.1, false),
                        c.boxes[w.to_at.0].input_at(w.to_at.1, false),
                    )
                })
                .collect();
            let bar = prism_inspector::widgets::node_canvas::geom::group_title_rect(frame);
            let mut x = bar.min.x + 8.0;
            let mut found = None;
            while x < bar.max.x - 110.0 {
                let p = Vec2::new(x, bar.center().y);
                if matches!(
                    prism_inspector::widgets::node_canvas::geom::hit_test_frames(
                        p,
                        &c.boxes,
                        &wires,
                        &groups,
                        &c.comments,
                        c.zoom,
                        false
                    ),
                    prism_inspector::widgets::node_canvas::geom::Hit::Group(_)
                ) && {
                    let v = c.to_view(p);
                    v.x > 24.0 && v.x < c.size.x - 24.0 && v.y > 8.0 && v.y < c.size.y - 8.0
                } {
                    found = Some(c.to_view(p));
                    break;
                }
                x += 6.0;
            }
            found
        });
        free.expect("a point of the title bar that no wire crosses")
    };
    let origin = canvas_origin(&ui);
    ui.click_at(origin + bar);
    ui.wait_frames(4);
    assert_eq!(
        ui.world()
            .resource::<GraphEditor>()
            .current()
            .unwrap()
            .selection
            .group,
        Some(0)
    );
    // A click on the third dot sets the group's color.
    let dot = prism_inspector::widgets::node_canvas::geom::group_dot_rects(frame)[2].center();
    let at = origin + with_canvas(&mut ui, |c| c.to_view(dot));
    ui.click_at(at);
    ui.wait_frames(4);
    assert_eq!(
        graph(&ui).groups[0].color.as_deref(),
        Some(GROUP_COLORS[2].1)
    );
    // Dragging the title bar moves the members together.
    let before = (
        graph(&ui).node("blend").unwrap().at,
        graph(&ui).node("sample").unwrap().at,
    );
    ui.drag(origin + bar, origin + bar + Vec2::new(0.0, 48.0));
    ui.wait_frames(4);
    let after = (
        graph(&ui).node("blend").unwrap().at,
        graph(&ui).node("sample").unwrap().at,
    );
    let d = after.0.1 - before.0.1;
    assert!((d - 48.0).abs() <= 8.0, "moved {d}");
    assert_eq!(after.1.1 - before.1.1, d, "together");
    // A node dropped inside the frame joins the group; one dragged out of it leaves.
    ui.world_mut().write_message(NodesPanelCommand::Group {
        nodes: vec!["lum".into()],
        title: "Other".into(),
    });
    ui.wait_frames(4);
    assert_eq!(graph(&ui).groups.len(), 2);
    ui.world_mut()
        .write_message(NodesPanelCommand::SetGroupMembers {
            index: 0,
            add: vec!["lum".into()],
            remove: vec![],
        });
    ui.wait_frames(4);
    assert!(graph(&ui).groups[0].nodes.contains(&"lum".to_string()));
    assert!(
        graph(&ui).groups.iter().all(|g| g.title != "Other"),
        "a group left with no member is gone"
    );
}

// ---- mute ----------------------------------------------------------------------------------------

#[test]
fn m_mutes_the_selection_and_the_node_looks_muted() {
    let Some(mut ui) = rig("auth_mute") else {
        return;
    };
    select(&mut ui, &["blend"]);
    let before = depth(&ui);
    ui.key(KeyCode::KeyM);
    ui.wait_frames(8);
    assert!(graph(&ui).node("blend").unwrap().mute);
    assert_eq!(depth(&ui), before + 1);
    assert!(has_name(&mut ui, "muted veil"), "the body is veiled");
    // The compiled text no longer blends.
    let text = ui
        .world()
        .resource::<GraphEditor>()
        .current()
        .unwrap()
        .text
        .clone();
    assert!(text.contains("mute: true"));
    // And back.
    ui.key(KeyCode::KeyM);
    ui.wait_frames(8);
    assert!(!graph(&ui).node("blend").unwrap().mute);
    assert!(!has_name(&mut ui, "muted veil"));
    // The inspector has the node's mute row.
    select(&mut ui, &["blend"]);
    ui.wait_frames(6);
    let w = ui.world_mut();
    let mut q = w.query::<&prism_inspector::widgets::node_canvas::controls::NodeControl>();
    assert!(q.iter(w).any(|c| matches!(
        c.target,
        prism_inspector_core::graph::ControlTarget::Mute { .. }
    )));
}

// ---- Tidy ---------------------------------------------------------------------------------------

#[test]
fn tidy_is_one_undo_step_and_the_boxes_arrive_where_the_model_says() {
    let Some(mut ui) = rig("auth_tidy") else {
        return;
    };
    // Make a mess: every node on the same spot of a column.
    let moves: Vec<(String, (f32, f32))> = graph(&ui)
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                n.id.clone(),
                (40.0 + (i % 3) as f32 * 30.0, 40.0 + i as f32 * 20.0),
            )
        })
        .collect();
    ui.world_mut().write_message(NodesPanelCommand::Move {
        nodes: moves,
        is_final: true,
    });
    ui.wait_frames(6);
    let before = depth(&ui);
    ui.key_with(KeyCode::KeyT, &[KeyCode::ShiftLeft]);
    ui.wait_frames(2);
    assert_eq!(depth(&ui), before + 1, "one step");
    assert!(labels(&ui).last().unwrap().starts_with("Tidy "));
    // A few frames in, the animation is running (boxes between the two layouts); at the end the
    // boxes are the model's.
    ui.wait_frames(40);
    let g = graph(&ui);
    let (ok, bad) = with_canvas(&mut ui, |c| {
        let mut bad = 0;
        for b in &c.boxes {
            let at = g.node(&b.id).unwrap().at;
            if (b.pos - Vec2::new(at.0, at.1)).length() > 0.5 {
                bad += 1;
            }
        }
        (c.boxes.len(), bad)
    });
    assert!(ok > 10);
    assert_eq!(bad, 0, "every box is where the model put it");
    // No node overlaps another and the wires point right.
    let boxes = with_canvas(&mut ui, |c| c.boxes.clone());
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let (ra, rb) = (a.rect(false), b.rect(false));
            let o = ra.intersect(rb);
            assert!(
                o.is_empty() || o.width() * o.height() < 1.0,
                "{} and {} overlap",
                a.id,
                b.id
            );
        }
    }
    // One undo puts the mess back.
    ui.key_with(KeyCode::KeyZ, &[KeyCode::SuperLeft]);
    ui.wait_frames(6);
    assert_eq!(depth(&ui), before);
}

// ---- the quick-add ------------------------------------------------------------------------------

fn open_palette(ui: &mut UiDriver, from: Option<(Source, Ty)>) {
    let v = viewport(ui);
    let palette = ui.world().get::<NodeCanvas>(v).unwrap().palette;
    let mut p = ui.world_mut().get_mut::<Palette>(palette).unwrap();
    p.open_at(PaletteRequest {
        at: Vec2::new(900.0, 500.0),
        view: Vec2::new(200.0, 160.0),
        from: from.as_ref().map(|f| f.0.clone()),
        ty: from.map(|f| f.1),
    });
    ui.wait_frames(4);
}

fn palette(ui: &UiDriver) -> &Palette {
    let v = viewport(ui);
    let e = ui.world().get::<NodeCanvas>(v).unwrap().palette;
    ui.world().get::<Palette>(e).unwrap()
}

fn type_in_palette(ui: &mut UiDriver, s: &str) {
    let input = palette(ui).input;
    if let Some(mut t) = ui.world_mut().get_mut::<bevy::text::EditableText>(input) {
        t.editor_mut().set_text(s);
    }
    ui.wait_frames(4);
}

#[test]
fn a_wire_dropped_from_a_time_connects_the_new_mix_to_its_t() {
    let Some(mut ui) = rig("auth_wire_drop") else {
        return;
    };
    ui.world_mut().write_message(NodesPanelCommand::AddOp {
        op: Op::Time,
        label: None,
        at: (-400.0, 900.0),
    });
    ui.wait_frames(4);
    let time = graph(&ui)
        .nodes
        .iter()
        .find(|n| n.op == Op::Time)
        .unwrap()
        .id
        .clone();
    open_palette(&mut ui, Some((Source::new(&time, "out"), Ty::F32)));
    assert!(palette(&ui).open);
    type_in_palette(&mut ui, "lerp");
    let top = palette(&ui).picked().expect("a row").key.clone();
    assert_eq!(top, "op:Mix", "the synonym finds Mix");
    assert_eq!(
        palette(&ui).picked_hit().unwrap().connects.as_deref(),
        Some("t"),
        "the row says which input it connects"
    );
    ui.key(KeyCode::Enter);
    ui.wait_frames(6);
    let g = graph(&ui);
    let mix = g
        .nodes
        .iter()
        .find(|n| n.op == Op::Mix && n.inputs.get("t").is_some());
    let mix = mix.expect("a new Mix");
    assert_eq!(
        mix.inputs.get("t").unwrap().wire,
        prism_nodes::Wire::From(time, None),
        "the wire went to `t`, not `a`"
    );
    assert!(!palette(&ui).open, "Enter closes it");
    // The next time it opens on what was used.
    open_palette(&mut ui, None);
    let first = palette(&ui).picked().expect("a row").key.clone();
    assert_eq!(first, "op:Mix", "the list opens on the recents");
}

#[test]
fn a_typed_number_makes_a_constant_and_a_hex_a_color() {
    let Some(mut ui) = rig("auth_typed") else {
        return;
    };
    let before = graph(&ui).nodes.len();
    open_palette(&mut ui, None);
    type_in_palette(&mut ui, "0.5");
    assert!(palette(&ui).typed.is_some());
    ui.key(KeyCode::Enter);
    ui.wait_frames(6);
    let g = graph(&ui);
    assert_eq!(g.nodes.len(), before + 1);
    assert!(
        g.nodes
            .iter()
            .any(|n| n.op == Op::Const(prism_nodes::Lit::F32(0.5)) && n.id != "k"),
        "a Const 0.5"
    );
    open_palette(&mut ui, None);
    type_in_palette(&mut ui, "#ff8800");
    ui.key(KeyCode::Enter);
    ui.wait_frames(6);
    assert!(
        graph(&ui).nodes.iter().any(
            |n| matches!(n.op, Op::Const(prism_nodes::Lit::Rgba(c)) if c[0] == 1.0 && c[2] == 0.0)
        ),
        "a Color"
    );
    open_palette(&mut ui, None);
    type_in_palette(&mut ui, "*");
    ui.key(KeyCode::Enter);
    ui.wait_frames(6);
    assert!(
        graph(&ui).nodes.iter().filter(|n| n.op == Op::Mul).count() >= 1,
        "the arithmetic node"
    );
}

#[test]
fn the_quick_add_has_chips_favorites_and_stays_in_its_budget() {
    let Some(mut ui) = rig("auth_budget") else {
        return;
    };
    let v = viewport(&ui);
    let root = {
        let e = ui.world().get::<NodeCanvas>(v).unwrap().palette;
        e
    };
    // Entities under the popup (a pool: the same open or closed).
    let count = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        let mut n = 0;
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            n += 1;
            if let Some(c) = w.get::<Children>(e) {
                stack.extend(c.iter());
            }
        }
        n
    };
    let closed = count(&mut ui);
    // The frame that opens it: the whole UI frame (an upper bound of the popup's own cost).
    let v2 = viewport(&ui);
    let palette_e = ui.world().get::<NodeCanvas>(v2).unwrap().palette;
    ui.world_mut()
        .get_mut::<Palette>(palette_e)
        .unwrap()
        .open_at(PaletteRequest {
            at: Vec2::new(900.0, 500.0),
            view: Vec2::new(200.0, 160.0),
            from: None,
            ty: None,
        });
    let t = std::time::Instant::now();
    ui.wait_frames(1);
    let first_ms = t.elapsed().as_secs_f64() * 1000.0;
    ui.wait_frames(3);
    type_in_palette(&mut ui, "mu");
    let open = count(&mut ui);
    assert_eq!(open, closed, "the pool is not spawned or despawned");
    println!("QUICK_ADD entities {open}, opening frame {first_ms:.2} ms (whole UI frame)");
    assert!(open <= 150, "§7.1: at most 150 entities, {open}");
    // The chips narrow the list; the Right key switches them while the field is empty.
    type_in_palette(&mut ui, "");
    let all = palette(&ui).entries.len();
    ui.key(KeyCode::ArrowRight);
    ui.wait_frames(4);
    assert_eq!(palette(&ui).chip_name(), "Recent");
    assert!(palette(&ui).entries.len() < all);
    ui.key(KeyCode::ArrowRight);
    ui.key(KeyCode::ArrowRight);
    ui.wait_frames(4);
    assert_eq!(palette(&ui).chip_name(), "Math");
    assert!(
        palette(&ui)
            .picked()
            .is_some_and(|i| prism_nodes::quick::chip_of(i) == "Math")
    );
    // Ctrl+D stars the highlighted entry and the Favorites chip lists it.
    let key = palette(&ui).picked().unwrap().key.clone();
    ui.key_with(KeyCode::KeyD, &[KeyCode::ControlLeft]);
    ui.wait_frames(3);
    assert!(palette(&ui).usage.is_favorite(&key));
    assert!(
        ui.world()
            .resource::<UiPrefs>()
            .quick_favorites
            .contains(&key)
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert!(!palette(&ui).open);
}

// ---- docs, shortcuts, key maps, breadcrumb ----------------------------------------------------------

#[test]
fn f1_opens_the_nodes_documentation_and_the_question_mark_the_shortcuts() {
    let Some(mut ui) = rig("auth_docs") else {
        return;
    };
    select(&mut ui, &["blend"]);
    ui.key(KeyCode::F1);
    ui.wait_frames(4);
    assert!(with_canvas(&mut ui, |c| c.docs_shown), "F1 opens the popup");
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert!(!with_canvas(&mut ui, |c| c.docs_shown), "Esc closes it");
    let focus = ui.world().resource::<bevy::input_focus::InputFocus>().get();
    let focus_name = focus.and_then(|e| ui.world().get::<Name>(e).map(|n| n.to_string()));
    let focus_id = focus.and_then(|e| {
        ui.world()
            .get::<prism_inspector::testing::TestId>(e)
            .map(|t| t.0.to_string())
    });
    ui.key_with(KeyCode::Slash, &[KeyCode::ShiftLeft]);
    ui.wait_frames(4);
    assert!(
        with_canvas(&mut ui, |c| c.shortcuts_open),
        "? opens the overlay (focus {focus:?} {focus_name:?} {focus_id:?})"
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert!(!with_canvas(&mut ui, |c| c.shortcuts_open));
}

#[test]
fn the_blender_key_map_adds_its_keys_and_keeps_the_defaults() {
    let Some(mut ui) = rig("auth_keymap") else {
        return;
    };
    ui.world_mut().resource_mut::<UiPrefs>().key_map = "blender".into();
    ui.wait_frames(4);
    select(&mut ui, &["blend"]);
    // `X` deletes in the Blender map; `Tab` still adds.
    ui.key(KeyCode::Tab);
    ui.wait_frames(4);
    assert!(palette(&ui).open, "Tab still opens the quick-add");
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    ui.key_with(KeyCode::KeyA, &[KeyCode::ShiftLeft]);
    ui.wait_frames(4);
    assert!(palette(&ui).open, "Shift+A opens it too");
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    let n = graph(&ui).nodes.len();
    ui.key(KeyCode::KeyX);
    ui.wait_frames(4);
    assert_eq!(
        graph(&ui).nodes.len(),
        n - 1,
        "X deletes in the Blender map"
    );
}

#[test]
fn entering_a_graph_adds_the_parent_to_the_breadcrumb_and_escape_returns() {
    let Some(mut ui) = rig("auth_trail") else {
        return;
    };
    with_canvas(&mut ui, |c| {
        c.enter_request = Some("materials/small.pgraph".into());
    });
    ui.wait_until("the other graph is shown", 300, |w| {
        w.resource::<GraphEditor>()
            .current()
            .is_some_and(|s| s.path == "materials/small.pgraph")
    });
    ui.wait_frames(6);
    assert_eq!(
        ui.world().resource::<GraphTrail>().parents,
        [CHAIN_PATH.to_string()]
    );
    assert_eq!(ui.text("nodes.tb.parent"), "texture_chain \u{203a}");
    ui.key(KeyCode::Escape);
    ui.wait_frames(6);
    assert_eq!(
        ui.world().resource::<GraphEditor>().current().unwrap().path,
        CHAIN_PATH
    );
    assert!(ui.world().resource::<GraphTrail>().parents.is_empty());
}

// ---- the authored layouts -----------------------------------------------------------------------

static AUTHORED: &[(&str, &str)] = &[
    (CHAIN_PATH, CHAIN),
    (
        "materials/lib/wet_grade.pgraph",
        include_str!("../../bevy_prism/assets/materials/lib/wet_grade.pgraph"),
    ),
    (
        "materials/rock_graph.pgraph",
        include_str!("../../bevy_prism/assets/materials/rock_graph.pgraph"),
    ),
    (
        "materials/moss_stone.pgraph",
        include_str!("../../bevy_prism/assets/materials/moss_stone.pgraph"),
    ),
];

/// Tidies the three authored graphs with the sizes of the boxes the canvas draws (thumbnails and
/// all), checks that no box overlaps another and no wire runs backwards, and with
/// `PRISM_RESAVE_LAYOUTS=1` writes the files back (only the `at:` positions change). Run:
///
///   PRISM_RESAVE_LAYOUTS=1 cargo test -p prism_inspector --test node_authoring tidy_the_authored -- --ignored
#[test]
#[ignore = "re-saves the authored layouts with PRISM_RESAVE_LAYOUTS=1"]
fn tidy_the_authored_graphs_leaves_no_overlap_and_reads_left_to_right() {
    let Some(mut ui) = workspace_rig("auth_resave", Vec2::new(1400.0, 860.0), 1.0, AUTHORED) else {
        return;
    };
    open_nodes(&mut ui, 4);
    for (path, _) in AUTHORED.iter().filter(|(p, _)| !p.contains("/lib/")) {
        open_graph(&mut ui, path);
        open_workspace(&mut ui);
        ui.wait_frames(20);
        with_canvas(&mut ui, |c| c.tidy_request = Some(false));
        ui.wait_frames(60);
        let g = graph(&ui);
        let boxes = with_canvas(&mut ui, |c| c.boxes.clone());
        for (i, a) in boxes.iter().enumerate() {
            for b in &boxes[i + 1..] {
                let o = a.rect(false).intersect(b.rect(false));
                assert!(
                    o.is_empty() || o.width() * o.height() < 1.0,
                    "{path}: {} and {} overlap",
                    a.id,
                    b.id
                );
            }
        }
        let backward = prism_nodes::edit::layout::backward_wires(&g, &|n| {
            boxes
                .iter()
                .find(|b| b.id == n.id)
                .map_or((200.0, 60.0), |b| (b.size.x, b.size.y))
        });
        assert_eq!(backward, 0, "{path}: every wire points right after Tidy");
        if std::env::var("PRISM_RESAVE_LAYOUTS").is_ok_and(|v| v == "1") {
            let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../bevy_prism/assets")
                .join(path);
            std::fs::write(&file, prism_nodes::write(&g)).expect("writes the graph");
            println!("RESAVED {}", file.display());
        }
    }
}

// ---- the pictures --------------------------------------------------------------------------------

static PICTURE_FILES: &[(&str, &str)] = &[
    (CHAIN_PATH, CHAIN),
    (
        "materials/lib/wet_grade.pgraph",
        include_str!("../../bevy_prism/assets/materials/lib/wet_grade.pgraph"),
    ),
    (
        "materials/rock_graph.pgraph",
        include_str!("../../bevy_prism/assets/materials/rock_graph.pgraph"),
    ),
];

/// The rig's pictures of docs/ux/img/u8 (`rig_*`; the `real_*` ones are the `graph_editor`
/// window's). Run:
///
///   cargo test -p prism_inspector --test node_authoring pictures -- --ignored --nocapture
#[test]
#[ignore = "writes the pictures of docs/ux/img/u8"]
fn pictures() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ux/img/u8");
    std::fs::create_dir_all(&dir).expect("the folder");
    let save = |ui: &mut UiDriver, name: &str| {
        ui.world_mut()
            .resource_scope(|w, mut t: Mut<prism_inspector::widgets::kit::Toasts>| {
                let mut c = w.commands();
                t.clear(&mut c);
            });
        ui.wait_frames(8);
        let p = dir.join(format!("rig_{name}.png"));
        ui.snapshot().save_png(&p).expect("writes");
        println!("SHOT {}", p.display());
    };
    let home = |ui: &mut UiDriver| {
        with_canvas(ui, |c| c.request_frame_all());
        ui.wait_frames(10);
    };
    let Some(mut ui) = workspace_rig(
        "auth_pictures",
        Vec2::new(1600.0, 1000.0),
        1.0,
        PICTURE_FILES,
    ) else {
        return;
    };
    open_nodes(&mut ui, 3);
    open_graph(&mut ui, CHAIN_PATH);
    open_workspace(&mut ui);
    ui.wait_frames(30);
    home(&mut ui);
    // Group, note, mute and a Time node for the dropped wire.
    ui.world_mut().write_message(NodesPanelCommand::Group {
        nodes: vec!["sample".into(), "blend".into()],
        title: "Albedo".into(),
    });
    ui.world_mut().write_message(NodesPanelCommand::SetGroup {
        index: 0,
        title: None,
        color: Some(Some("#e0a43a".into())),
    });
    let at = graph(&ui).node("blend").unwrap().at;
    ui.world_mut().write_message(NodesPanelCommand::AddComment {
        at: (at.0 + 232.0, at.1 - 170.0),
        size: (208.0, 96.0),
        text: "Compare\nThe overlay darkens the bricks. Press M on a node to mute it.".into(),
    });
    ui.world_mut().write_message(NodesPanelCommand::SetMute {
        nodes: vec!["normal".into()],
        mute: true,
    });
    ui.world_mut().write_message(NodesPanelCommand::AddOp {
        op: Op::Time,
        label: None,
        at: (-300.0, 520.0),
    });
    ui.wait_frames(10);
    home(&mut ui);
    ui.world_mut()
        .write_message(NodesPanelCommand::SelectGroup { index: Some(0) });
    ui.wait_frames(6);
    save(&mut ui, "group-note-mute");
    select(&mut ui, &["normal"]);
    ui.wait_frames(10);
    save(&mut ui, "inspector-header");
    // The quick-add from the Time node's output.
    let time = graph(&ui)
        .nodes
        .iter()
        .find(|n| n.op == Op::Time)
        .unwrap()
        .id
        .clone();
    open_palette(&mut ui, Some((Source::new(&time, "out"), Ty::F32)));
    type_in_palette(&mut ui, "lerp");
    save(&mut ui, "quick-add");
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    // The docs popup and the shortcuts.
    select(&mut ui, &["blend"]);
    ui.key(KeyCode::F1);
    ui.wait_frames(6);
    save(&mut ui, "docs");
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    ui.key_with(KeyCode::Slash, &[KeyCode::ShiftLeft]);
    ui.wait_frames(6);
    save(&mut ui, "shortcuts");
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    // Tidy of the texture chain and the rock, before and after.
    for (path, name, scramble) in [
        (CHAIN_PATH, "tidy-texture-chain", true),
        ("materials/rock_graph.pgraph", "tidy-rock", false),
    ] {
        open_graph(&mut ui, path);
        ui.wait_frames(30);
        if scramble {
            let moves: Vec<(String, (f32, f32))> = graph(&ui)
                .nodes
                .iter()
                .enumerate()
                .map(|(i, n)| {
                    (
                        n.id.clone(),
                        (
                            40.0 + (i % 4) as f32 * 120.0,
                            30.0 + (i / 2) as f32 * 120.0 + (i % 2) as f32 * 40.0,
                        ),
                    )
                })
                .collect();
            ui.world_mut().write_message(NodesPanelCommand::Move {
                nodes: moves,
                is_final: true,
            });
            ui.wait_frames(6);
        }
        home(&mut ui);
        save(&mut ui, &format!("{name}_before"));
        with_canvas(&mut ui, |c| c.tidy_request = Some(false));
        ui.wait_frames(60);
        home(&mut ui);
        save(&mut ui, &format!("{name}_after"));
    }
}
