//! What the pointer and the keyboard do on the canvas. Every gesture ends as a
//! [`NodesPanelCommand`]; the canvas never edits the graph itself.
//!
//! All the observers are on the viewport. The node and wire entities are `Pickable::IGNORE`, so the
//! pointer always hits the viewport (or a real widget, like the palette, which these observers
//! skip), and what a press landed on is answered by [`geom::hit_test`] from the layout. A press
//! gives the position as `hit.position`, normalized to the viewport; a drag gives its distance from
//! the press (window logical px, so it is divided by `UiScale`).

use std::collections::BTreeSet;

use bevy::input::gestures::PinchGesture;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseScrollUnit;
use bevy::input_focus::InputFocus;
use bevy::picking::backend::HitData;
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerMove, PointerPress,
    PointerScroll,
};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::EditableText;
use prism_inspector_core::graph::{
    GraphEditor, GraphPreviews, NodesPanelCommand, PreviewCommand, Source, Target,
};

use super::geom::{self, Hit};
use super::palette::{Palette, PaletteRequest};
use super::{Gesture, NodeCanvas, Press};
use crate::widgets::editing::{command_down, shift_down};

/// The pointer's position in the viewport (logical px): `hit.position` is normalized to the node
/// that was hit, with (-0.5, -0.5) at the top left.
fn view_pos(c: &NodeCanvas, hit: &HitData) -> Vec2 {
    match hit.position {
        Some(p) => (p.truncate() + Vec2::splat(0.5)) * c.size,
        None => c.pointer,
    }
}

fn ui_scale(scale: &Option<Res<UiScale>>) -> f32 {
    scale.as_ref().map_or(1.0, |s| s.0).max(0.01)
}

fn wire_ends(c: &NodeCanvas) -> Vec<(Vec2, Vec2)> {
    let collapsed = c.collapsed();
    c.wire_list
        .iter()
        .map(|w| {
            (
                c.boxes[w.from_at.0].output_at(w.from_at.1, collapsed),
                c.boxes[w.to_at.0].input_at(w.to_at.1, collapsed),
            )
        })
        .collect()
}

fn hit_at(c: &NodeCanvas, view: Vec2) -> Hit {
    let groups: Vec<Rect> = c.groups.iter().map(|g| g.rect).collect();
    match geom::hit_test_frames(
        c.to_canvas(view),
        &c.boxes,
        &wire_ends(c),
        &groups,
        &c.comments,
        c.zoom,
        c.collapsed(),
    ) {
        // A group's index in the hit list is its place on the canvas; the graph's is its own.
        Hit::Group(i) => Hit::Group(c.groups[i].index),
        h => h,
    }
}

fn alt(keys: &Option<Res<ButtonInput<KeyCode>>>) -> bool {
    keys.as_ref()
        .is_some_and(|k| k.pressed(KeyCode::AltLeft) || k.pressed(KeyCode::AltRight))
}

pub(super) fn on_press(
    ev: On<PointerPress>,
    mut canvases: Query<&mut NodeCanvas>,
    editor: Res<GraphEditor>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut focus: Option<ResMut<InputFocus>>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    if let Some(f) = focus.as_mut() {
        f.clear();
    }
    for mut p in &mut palettes {
        p.open = false;
    }
    let view = view_pos(&c, &ev.hit);
    c.pointer = view;
    c.dragged = false;
    c.press = None;
    if ev.button != PointerButton::Primary {
        c.press = Some(Press {
            view,
            pick: Picked::Empty,
            extend: false,
            was_selected: false,
        });
        return;
    }
    // What is under the pointer, by id: the selection that follows reorders the boxes.
    let pick = picked(&c, &hit_at(&c, view));
    let extend = shift_down(&keys) || command_down(&keys);
    let session = editor.current();
    let mut was_selected = false;
    match &pick {
        Picked::Node(id) => {
            was_selected = session.is_some_and(|s| s.selection.nodes.contains(id));
            if !was_selected {
                out.write(NodesPanelCommand::Select {
                    nodes: vec![id.clone()],
                    extend,
                });
            }
        }
        Picked::Wire(to) => {
            out.write(NodesPanelCommand::SelectWires {
                wires: vec![to.clone()],
                extend,
            });
        }
        Picked::Empty => {
            if !extend && session.is_some_and(|s| !s.selection.is_empty()) {
                out.write(NodesPanelCommand::ClearSelection);
            }
        }
        Picked::Group(i) => {
            out.write(NodesPanelCommand::SelectGroup { index: Some(*i) });
        }
        Picked::Comment(i) | Picked::CommentResize(i) => {
            out.write(NodesPanelCommand::SelectComment { index: Some(*i) });
        }
        Picked::Input(..)
        | Picked::Output(..)
        | Picked::Eye(_)
        | Picked::ThumbSize(_)
        | Picked::ThumbShape(_) => {}
    }
    c.press = Some(Press {
        view,
        pick,
        extend,
        was_selected,
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_click(
    ev: On<PointerClick>,
    mut canvases: Query<&mut NodeCanvas>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    editor: Res<GraphEditor>,
    previews: Option<Res<GraphPreviews>>,
    mut preview_out: MessageWriter<PreviewCommand>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    if c.dragged {
        return;
    }
    let view = view_pos(&c, &ev.hit);
    match ev.button {
        PointerButton::Primary => {
            // A double click on a wire inserts a `Reroute` there.
            if ev.count >= 2
                && let Hit::Wire(w) = hit_at(&c, view)
            {
                out.write(NodesPanelCommand::InsertReroute {
                    to: c.wire_list[w].to.clone(),
                    at: {
                        let p = c.to_canvas(view);
                        (geom::snap(p.x - 20.0), geom::snap(p.y - 12.0))
                    },
                });
                c.press = None;
                return;
            }
            // The preview's buttons: the eye, the size and the shape of a thumbnail.
            if let Some(p) = c.press.clone()
                && let Some(session) = editor.current()
                && let Some(previews) = previews.as_deref()
            {
                let path = session.path.clone();
                let node_of = |id: &str| session.graph.node(id);
                match &p.pick {
                    Picked::Eye(id) => {
                        if let Some(n) = node_of(id) {
                            preview_out.write(PreviewCommand::SetNodeVisible {
                                path,
                                node: id.clone(),
                                visible: !previews.eye(&session.path, &session.graph, n),
                            });
                        }
                        c.press = None;
                        return;
                    }
                    Picked::ThumbSize(id) => {
                        preview_out.write(PreviewCommand::SetNodeSize {
                            path,
                            node: id.clone(),
                            size: previews.size(&session.path, id).toggled(),
                        });
                        c.press = None;
                        return;
                    }
                    Picked::ThumbShape(id) => {
                        if let Some(n) = node_of(id) {
                            let look = previews.look(&session.path, &session.graph, n);
                            preview_out.write(PreviewCommand::SetNodeShape {
                                path,
                                node: id.clone(),
                                shape: look.shape.toggled(),
                            });
                        }
                        c.press = None;
                        return;
                    }
                    _ => {}
                }
            }
            // A click on a node that was selected already: just it (or off, with Shift).
            if let Some(p) = c.press.take()
                && let Picked::Node(id) = p.pick
                && p.was_selected
            {
                out.write(NodesPanelCommand::Select {
                    nodes: vec![id],
                    extend: p.extend,
                });
            }
        }
        PointerButton::Secondary => {
            if matches!(hit_at(&c, view), Hit::Empty) {
                let at = c.to_canvas(view);
                for mut p in &mut palettes {
                    p.open_at(PaletteRequest {
                        at,
                        view,
                        from: None,
                        ty: None,
                    });
                }
            }
        }
        PointerButton::Middle => {}
    }
}

pub(super) fn on_drag_start(
    ev: On<PointerDragStart>,
    mut canvases: Query<&mut NodeCanvas>,
    editor: Res<GraphEditor>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    c.dragged = true;
    let Some(press) = c.press.clone() else {
        return;
    };
    let space = keys.as_ref().is_some_and(|k| k.pressed(KeyCode::Space));
    if ev.button == PointerButton::Middle || (ev.button == PointerButton::Primary && space) {
        c.gesture = Gesture::Pan;
        // The Space that panned is not a tap that opens the palette.
        if space {
            c.space = Some(true);
        }
        return;
    }
    if ev.button != PointerButton::Primary {
        return;
    }
    let session = editor.current();
    let collapsed = c.collapsed();
    c.gesture = match press.pick {
        Picked::Output(from, ty) => Gesture::Wire {
            from,
            ty,
            moving: None,
            end: c.to_canvas(press.view),
        },
        Picked::Input(to) => match c.wire_list.iter().find(|w| w.to == to) {
            Some(w) if !collapsed => Gesture::Wire {
                from: w.from.clone(),
                ty: w.ty,
                moving: Some(to),
                end: c.to_canvas(press.view),
            },
            _ => Gesture::Idle,
        },
        Picked::Node(primary) => {
            let mut ids: BTreeSet<String> = session
                .map(|s| s.selection.nodes.clone())
                .unwrap_or_default();
            if !ids.contains(&primary) {
                if !press.extend {
                    ids.clear();
                }
                ids.insert(primary.clone());
            }
            let start = ids
                .into_iter()
                .filter_map(|id| c.node_box(&id).map(|b| (id.clone(), b.pos)))
                .collect();
            Gesture::Move { primary, start }
        }
        // A group's title bar moves its nodes (the frame follows: it is derived).
        Picked::Group(i) => match c.groups.iter().find(|g| g.index == i) {
            Some(g) => {
                let start: Vec<(String, Vec2)> = g
                    .members
                    .iter()
                    .filter_map(|id| c.node_box(id).map(|b| (id.clone(), b.pos)))
                    .collect();
                match start.first() {
                    Some((primary, _)) => Gesture::Move {
                        primary: primary.clone(),
                        start,
                    },
                    None => Gesture::Idle,
                }
            }
            None => Gesture::Idle,
        },
        Picked::Comment(i) => match c.comments.get(i) {
            Some(r) => Gesture::MoveComment {
                index: i,
                start: r.min,
            },
            None => Gesture::Idle,
        },
        Picked::CommentResize(i) => match c.comments.get(i) {
            Some(r) => Gesture::ResizeComment {
                index: i,
                start: r.size(),
            },
            None => Gesture::Idle,
        },
        // The preview's buttons are clicks, not drags.
        Picked::Eye(_) | Picked::ThumbSize(_) | Picked::ThumbShape(_) => Gesture::Idle,
        Picked::Wire(_) | Picked::Empty => Gesture::Marquee {
            from: press.view,
            extend: press.extend,
            base: if press.extend {
                session
                    .map(|s| s.selection.nodes.clone())
                    .unwrap_or_default()
            } else {
                BTreeSet::new()
            },
            last: None,
        },
    };
}

/// What a press landed on, by id (indices into the layout go stale when the selection reorders it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Picked {
    Empty,
    Output(Source, Option<prism_nodes::Ty>),
    Input(Target),
    Node(String),
    /// The eye in a node's title bar.
    Eye(String),
    /// The size button of a node's thumbnail.
    ThumbSize(String),
    /// The shape button of a node's thumbnail.
    ThumbShape(String),
    Wire(Target),
    Group(usize),
    Comment(usize),
    CommentResize(usize),
}

fn picked(c: &NodeCanvas, hit: &Hit) -> Picked {
    match hit {
        Hit::Empty => Picked::Empty,
        Hit::Output(n, i) => {
            let b = &c.boxes[*n];
            Picked::Output(Source::new(&b.id, &b.outputs[*i].name), b.outputs[*i].ty)
        }
        Hit::Input(n, i) => {
            Picked::Input(Target::new(&c.boxes[*n].id, &c.boxes[*n].inputs[*i].name))
        }
        Hit::Node(n) => Picked::Node(c.boxes[*n].id.clone()),
        Hit::Eye(n) => Picked::Eye(c.boxes[*n].id.clone()),
        Hit::ThumbSize(n) => Picked::ThumbSize(c.boxes[*n].id.clone()),
        Hit::ThumbShape(n) => Picked::ThumbShape(c.boxes[*n].id.clone()),
        Hit::Wire(w) => Picked::Wire(c.wire_list[*w].to.clone()),
        Hit::Group(i) => Picked::Group(*i),
        Hit::Comment(i) => Picked::Comment(*i),
        Hit::CommentResize(i) => Picked::CommentResize(*i),
    }
}

/// Where each moved node goes for a drag of `distance` (view px): the primary's snapped position
/// leads, the others keep their offset from it.
fn moved(
    c: &NodeCanvas,
    primary: &str,
    start: &[(String, Vec2)],
    distance: Vec2,
    snap: bool,
) -> Vec<(String, (f32, f32))> {
    let _ = c;
    let delta = distance / c.zoom;
    let lead = start
        .iter()
        .find(|(id, _)| id == primary)
        .map_or(Vec2::ZERO, |(_, p)| *p);
    let d = geom::snap_pos(lead + delta, snap) - lead;
    start
        .iter()
        .map(|(id, p)| {
            let q = *p + d;
            (id.clone(), (q.x, q.y))
        })
        .collect()
}

pub(super) fn on_drag(
    ev: On<PointerDrag>,
    mut canvases: Query<&mut NodeCanvas>,
    scale: Option<Res<UiScale>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    let s = ui_scale(&scale);
    let Some(press) = c.press.clone() else {
        return;
    };
    let pointer = press.view + ev.distance / s;
    c.pointer = pointer;
    match c.gesture.clone() {
        Gesture::Idle => {}
        Gesture::Pan => c.offset += ev.delta / s,
        Gesture::Move { primary, start } => {
            let nodes = moved(&c, &primary, &start, ev.distance / s, !alt(&keys));
            out.write(NodesPanelCommand::Move {
                nodes,
                is_final: false,
            });
        }
        Gesture::MoveComment { index, start } => {
            let at = geom::snap_pos(start + ev.distance / s / c.zoom, !alt(&keys));
            out.write(NodesPanelCommand::SetComment {
                index,
                text: None,
                at: Some((at.x, at.y)),
                size: None,
                is_final: false,
            });
        }
        Gesture::ResizeComment { index, start } => {
            let size = geom::snap_pos(start + ev.distance / s / c.zoom, !alt(&keys));
            out.write(NodesPanelCommand::SetComment {
                index,
                text: None,
                at: None,
                size: Some((size.x, size.y)),
                is_final: false,
            });
        }
        Gesture::Marquee {
            from,
            extend,
            base,
            last,
        } => {
            let (a, b) = (c.to_canvas(from), c.to_canvas(pointer));
            let rect = Rect::from_corners(a, b);
            let hits = geom::marquee_hits(rect, &c.boxes, c.collapsed());
            let mut ids: BTreeSet<String> = base.clone();
            ids.extend(hits.into_iter().map(|i| c.boxes[i].id.clone()));
            if last.as_ref() != Some(&ids) {
                out.write(NodesPanelCommand::Select {
                    nodes: ids.iter().cloned().collect(),
                    extend: false,
                });
            }
            c.gesture = Gesture::Marquee {
                from,
                extend,
                base,
                last: Some(ids),
            };
        }
        Gesture::Wire {
            from, ty, moving, ..
        } => {
            c.gesture = Gesture::Wire {
                from,
                ty,
                moving,
                end: c.to_canvas(pointer),
            };
        }
    }
}

pub(super) fn on_drag_end(
    ev: On<PointerDragEnd>,
    mut canvases: Query<&mut NodeCanvas>,
    scale: Option<Res<UiScale>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    let s = ui_scale(&scale);
    let gesture = std::mem::take(&mut c.gesture);
    let press = c.press.take();
    let Some(press) = press else { return };
    let pointer = press.view + ev.distance / s;
    c.pointer = pointer;
    match gesture {
        Gesture::Move { primary, start } => {
            let nodes = moved(&c, &primary, &start, ev.distance / s, !alt(&keys));
            out.write(NodesPanelCommand::Move {
                nodes,
                is_final: true,
            });
        }
        Gesture::MoveComment { index, start } => {
            let at = geom::snap_pos(start + ev.distance / s / c.zoom, !alt(&keys));
            out.write(NodesPanelCommand::SetComment {
                index,
                text: None,
                at: Some((at.x, at.y)),
                size: None,
                is_final: true,
            });
        }
        Gesture::ResizeComment { index, start } => {
            let size = geom::snap_pos(start + ev.distance / s / c.zoom, !alt(&keys));
            out.write(NodesPanelCommand::SetComment {
                index,
                text: None,
                at: None,
                size: Some((size.x, size.y)),
                is_final: true,
            });
        }
        Gesture::Wire {
            from, ty, moving, ..
        } => {
            let at = c.to_canvas(pointer);
            let collapsed = c.collapsed();
            // The input the wire was dropped on: a port, or the first input of the node under it
            // that the value fits (an unconnected one first).
            let target = match hit_at(&c, pointer) {
                Hit::Input(n, i) => Some(Target::new(&c.boxes[n].id, &c.boxes[n].inputs[i].name)),
                Hit::Node(n) if !collapsed => {
                    let b = &c.boxes[n];
                    let connected = |name: &str| {
                        c.wire_list
                            .iter()
                            .any(|w| w.to.node == b.id && w.to.port == name)
                    };
                    let fits = |p: &geom::PortView| ty.is_none_or(|t| p.accepts.conv(t).is_some());
                    b.inputs
                        .iter()
                        .find(|p| fits(p) && !connected(&p.name))
                        .or_else(|| b.inputs.iter().find(|p| fits(p)))
                        .map(|p| Target::new(&b.id, &p.name))
                }
                _ => None,
            };
            let on_output = matches!(hit_at(&c, pointer), Hit::Output(..));
            match (target, moving) {
                (Some(to), Some(old)) => {
                    if to != old {
                        out.write(NodesPanelCommand::Reconnect {
                            from,
                            old,
                            new: Some(to),
                        });
                    }
                }
                (Some(to), None) => {
                    out.write(NodesPanelCommand::Connect { from, to });
                }
                // Dropped on another output: nothing.
                (None, _) if on_output => {}
                // A picked-up wire dropped on empty canvas is deleted.
                (None, Some(old)) => {
                    out.write(NodesPanelCommand::Reconnect {
                        from,
                        old,
                        new: None,
                    });
                }
                // A new wire dropped on empty canvas: the palette, filtered by the type.
                (None, None) => {
                    for mut p in &mut palettes {
                        p.open_at(PaletteRequest {
                            at,
                            view: pointer,
                            from: Some(from.clone()),
                            ty,
                        });
                    }
                }
            }
        }
        Gesture::Marquee { .. } | Gesture::Pan | Gesture::Idle => {}
    }
}

pub(super) fn on_scroll(mut ev: On<PointerScroll>, mut canvases: Query<&mut NodeCanvas>) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    // (The palette's list is a child: its own observer takes the wheel, and this one is skipped
    // above because the event started on the list.)
    ev.propagate(false);
    let step = match ev.unit {
        MouseScrollUnit::Line => ev.y * 0.1,
        MouseScrollUnit::Pixel => ev.y * 0.002,
    };
    let pivot = view_pos(&c, &ev.hit);
    c.pointer = pivot;
    let (z, o) = geom::zoom_about(c.zoom, c.offset, 1.0 + step, pivot, c.max_zoom);
    c.zoom = z;
    c.offset = o;
}

pub(super) fn on_move(ev: On<PointerMove>, mut canvases: Query<&mut NodeCanvas>) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    if let Ok(mut c) = canvases.get_mut(ev.entity) {
        let p = view_pos(&c, &ev.hit);
        c.pointer = p;
    }
}

/// Pinch zooms around the pointer.
pub(crate) fn pinch(
    mut gestures: MessageReader<PinchGesture>,
    mut canvases: Query<&mut NodeCanvas>,
) {
    let total: f32 = gestures.read().map(|g| g.0).sum();
    if total == 0.0 {
        return;
    }
    for mut c in &mut canvases {
        if c.active {
            let (z, o) = geom::zoom_about(c.zoom, c.offset, 1.0 + total, c.pointer, c.max_zoom);
            c.zoom = z;
            c.offset = o;
        }
    }
}

/// The canvas's keys: `Delete`, `F`, `A`, Cmd + `Z`, Cmd + Shift + `Z`, Cmd + `A`, and Space (a tap
/// opens the palette; Space held and a drag pans). Not while a text field has the focus or the
/// palette is open.
pub(crate) fn canvas_keys(
    keys_res: Option<Res<ButtonInput<KeyCode>>>,
    editor: Res<GraphEditor>,
    focus: Option<Res<InputFocus>>,
    editable: Query<(), With<EditableText>>,
    mut canvases: Query<&mut NodeCanvas>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    let (cmd, shift) = (command_down(&keys_res), shift_down(&keys_res));
    let Some(keys) = keys_res else { return };
    let typing = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|e| editable.contains(e));
    let palette_open = palettes.iter().any(|p| p.open);
    for mut c in &mut canvases {
        if !c.active || typing || palette_open {
            continue;
        }
        if keys.just_pressed(KeyCode::Space) {
            c.space = Some(false);
        }
        if keys.just_released(KeyCode::Space) {
            let tap = c.space == Some(false);
            c.space = None;
            if tap {
                let view = c.pointer;
                let at = c.to_canvas(view);
                for mut p in &mut palettes {
                    p.open_at(PaletteRequest {
                        at,
                        view,
                        from: None,
                        ty: None,
                    });
                }
            }
        }
        let Some(session) = editor.current() else {
            continue;
        };
        if cmd && keys.just_pressed(KeyCode::KeyZ) {
            out.write(if shift {
                NodesPanelCommand::Redo
            } else {
                NodesPanelCommand::Undo
            });
        }
        if cmd && keys.just_pressed(KeyCode::KeyY) {
            out.write(NodesPanelCommand::Redo);
        }
        if cmd && keys.just_pressed(KeyCode::KeyA) {
            out.write(NodesPanelCommand::SelectAll);
        }
        if cmd {
            // Copy, cut, paste (at the pointer), duplicate, group, save.
            if keys.just_pressed(KeyCode::KeyC) {
                out.write(NodesPanelCommand::Copy);
            }
            if keys.just_pressed(KeyCode::KeyX) {
                out.write(NodesPanelCommand::Cut);
            }
            if keys.just_pressed(KeyCode::KeyV) {
                let p = c.to_canvas(c.pointer);
                out.write(NodesPanelCommand::Paste {
                    text: None,
                    at: Some((geom::snap(p.x), geom::snap(p.y))),
                });
            }
            if keys.just_pressed(KeyCode::KeyD) {
                out.write(NodesPanelCommand::Duplicate);
            }
            if keys.just_pressed(KeyCode::KeyG) && !session.selection.nodes.is_empty() {
                out.write(NodesPanelCommand::Group {
                    nodes: session.selection.nodes.iter().cloned().collect(),
                    title: "Group".into(),
                });
            }
            if keys.just_pressed(KeyCode::KeyS) {
                out.write(NodesPanelCommand::Save);
            }
            continue;
        }
        if keys.just_pressed(KeyCode::KeyN) {
            // A sticky note at the pointer.
            let p = c.to_canvas(c.pointer);
            out.write(NodesPanelCommand::AddComment {
                at: (geom::snap(p.x), geom::snap(p.y)),
                size: (200.0, 96.0),
                text: "Note".into(),
            });
        }
        if keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace) {
            let sel = &session.selection;
            if let Some(i) = sel.comment {
                out.write(NodesPanelCommand::DeleteComment { index: i });
            } else if let Some(i) = sel.group {
                out.write(NodesPanelCommand::Ungroup { index: i });
            } else if !sel.is_empty() {
                out.write(NodesPanelCommand::Delete {
                    nodes: sel.nodes.iter().cloned().collect(),
                    wires: sel.wires.iter().cloned().collect(),
                });
            }
        }
        let collapsed = false;
        if keys.just_pressed(KeyCode::KeyF) {
            let selected = session.selection.nodes.clone();
            let r = if selected.is_empty() {
                geom::bounds_of(c.boxes.iter(), collapsed)
            } else {
                geom::bounds_of(
                    c.boxes.iter().filter(|b| selected.contains(&b.id)),
                    collapsed,
                )
            };
            if let Some(r) = r {
                let (z, o) = geom::frame(r, c.size, 60.0, c.max_zoom);
                c.set_view(z, o);
            }
        }
        if keys.just_pressed(KeyCode::KeyA)
            && let Some(r) = geom::bounds_of(c.boxes.iter(), collapsed)
        {
            let (z, o) = geom::frame(r, c.size, 40.0, c.max_zoom);
            c.set_view(z, o);
        }
    }
}
