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
use prism_inspector_core::{InspectorCommand, UndoScope};

use super::geom::{self, Fold, Hit};
use super::hover::{self, MenuTarget};
use super::keymap::{self, Action, Chord};
use super::minimap::MinimapMode;
use super::palette::{Palette, PaletteRequest};
use super::{Gesture, Hover, NodeCanvas, Press, RenameTarget};
use crate::theme::PrismTheme;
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

fn ctrl_or_cmd(keys: &Option<Res<ButtonInput<KeyCode>>>) -> bool {
    command_down(keys)
        || keys
            .as_ref()
            .is_some_and(|k| k.pressed(KeyCode::ControlLeft) || k.pressed(KeyCode::ControlRight))
}

fn reduced(theme: &Option<Res<PrismTheme>>) -> bool {
    theme.as_ref().is_some_and(|t| t.reduce_motion)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_press(
    ev: On<PointerPress>,
    mut canvases: Query<&mut NodeCanvas>,
    editor: Res<GraphEditor>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut focus: Option<ResMut<InputFocus>>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut picked_out: MessageWriter<super::ReadOnlyPicked>,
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
    if c.read_only {
        // A read-only canvas does not edit: a press picks a node (or nothing) and the page
        // that owns the graph decides what that means. The press goes on as a pan.
        let view = view_pos(&c, &ev.hit);
        c.pointer = view;
        c.dragged = false;
        c.motion.stop();
        c.press = Some(Press {
            view,
            pick: Picked::Empty,
            extend: false,
            was_selected: false,
        });
        if ev.button == PointerButton::Primary {
            let pick = picked(&c, &hit_at(&c, view));
            picked_out.write(super::ReadOnlyPicked {
                node: match pick {
                    Picked::Node(id) => Some(id),
                    _ => None,
                },
                activate: false,
            });
        }
        return;
    }
    for mut p in &mut palettes {
        p.open = false;
    }
    let view = view_pos(&c, &ev.hit);
    c.pointer = view;
    c.dragged = false;
    c.press = None;
    // A new press stops a glide (and an ease) in its tracks.
    c.motion.stop();
    if ev.button != PointerButton::Primary {
        // A right press with Cmd or Ctrl starts the cut stroke when it is dragged.
        c.press = Some(Press {
            view,
            pick: Picked::Empty,
            extend: ctrl_or_cmd(&keys),
            was_selected: false,
        });
        return;
    }
    // The minimap takes the press before the canvas under it: a click recenters the view on that
    // point, and the press goes on as a drag that carries the viewport rectangle.
    if let Some(r) = c.minimap_rect()
        && r.contains(view)
        && let Some(p) = c.minimap_to_canvas(view)
    {
        let center = c.to_canvas(c.size * 0.5);
        let vis = geom::visible(c.size, c.zoom, c.offset);
        let grab = if vis.contains(p) {
            center - p
        } else {
            Vec2::ZERO
        };
        c.center_on(p + grab);
        c.press = Some(Press {
            view,
            pick: Picked::Minimap(grab),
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
        | Picked::Collapse(_)
        | Picked::Minimap(_)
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
    mut out: MessageWriter<NodesPanelCommand>,
    editor: Res<GraphEditor>,
    previews: Option<Res<GraphPreviews>>,
    mut preview_out: MessageWriter<PreviewCommand>,
    scale: Option<Res<UiScale>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut commands: Commands,
    mut picked_out: MessageWriter<super::ReadOnlyPicked>,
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
    if c.read_only {
        // A double click on a node opens it (the page decides what that is).
        if ev.button == PointerButton::Primary && ev.count >= 2 {
            let view = view_pos(&c, &ev.hit);
            if let Picked::Node(id) = picked(&c, &hit_at(&c, view)) {
                picked_out.write(super::ReadOnlyPicked {
                    node: Some(id),
                    activate: true,
                });
            }
        }
        return;
    }
    let view = view_pos(&c, &ev.hit);
    match ev.button {
        PointerButton::Primary => {
            // A double click on the empty minimap frames the whole graph.
            if ev.count >= 2
                && let Some(r) = c.minimap_rect()
                && r.contains(view)
            {
                c.request_frame_all();
                c.press = None;
                return;
            }
            // A click (no drag) on the minimap, inside the viewport rectangle: recenters there
            // (a press outside it did already; inside it, a drag carries the rectangle).
            if let Some(p) = c.press.clone()
                && let Picked::Minimap(grab) = p.pick
                && grab != Vec2::ZERO
                && let Some(at) = c.minimap_to_canvas(view)
            {
                c.center_on(at);
                c.press = None;
                return;
            }
            // A click on the Surface Output's "+ N more ports" row opens the advanced ports.
            if let Hit::Node(n) = hit_at(&c, view)
                && let Some(my) = c.boxes[n].more_y
            {
                let local = c.to_canvas(view).y - c.boxes[n].pos.y;
                if local >= my && local < my + geom::ROW_H {
                    let id = c.boxes[n].id.clone();
                    c.more.insert(id);
                    c.press = None;
                    return;
                }
            }
            // A double click edits where it lands: a node's title is renamed (a subgraph node is
            // entered), a group's title and a note's text are edited in place.
            if ev.count >= 2 {
                let at = c.to_canvas(view);
                match hit_at(&c, view) {
                    Hit::Node(n) => {
                        let b = &c.boxes[n];
                        let id = b.id.clone();
                        let sub = editor.current().and_then(|s| match &s.graph.node(&id)?.op {
                            prism_nodes::Op::Subgraph(p) => Some(p.clone()),
                            _ => None,
                        });
                        if let Some(path) = sub {
                            c.enter_request = Some(path);
                            c.press = None;
                            return;
                        }
                        if at.y - b.pos.y <= geom::HEADER_H && !b.reroute {
                            c.rename_request = Some(RenameTarget::Node(id));
                            c.press = None;
                            return;
                        }
                    }
                    Hit::Group(i) => {
                        let index = c.groups[i].index;
                        c.rename_request = Some(RenameTarget::Group(index));
                        c.press = None;
                        return;
                    }
                    Hit::Comment(i) => {
                        c.rename_request = Some(RenameTarget::Note(i));
                        c.press = None;
                        return;
                    }
                    _ => {}
                }
            }
            // A click on a color dot of the selected group's title bar sets its color.
            if let Some(session) = editor.current()
                && let Some(sel) = session.selection.group
                && let Some(f) = c.groups.iter().find(|f| f.index == sel)
            {
                let at = c.to_canvas(view);
                if let Some(k) = geom::group_dot_rects(f.rect)
                    .iter()
                    .position(|r| r.contains(at))
                {
                    out.write(NodesPanelCommand::SetGroup {
                        index: sel,
                        title: None,
                        color: Some(Some(
                            prism_inspector_core::graph::GROUP_COLORS[k].1.to_string(),
                        )),
                    });
                    c.press = None;
                    return;
                }
            }
            // `Alt` + click on a port detaches its wires (one undo step).
            if alt(&keys)
                && let Some(p) = c.press.clone()
            {
                let wires: Vec<Target> = match &p.pick {
                    Picked::Input(to) => c
                        .wire_list
                        .iter()
                        .filter(|w| w.to == *to)
                        .map(|w| w.to.clone())
                        .collect(),
                    Picked::Output(from, _) => c
                        .wire_list
                        .iter()
                        .filter(|w| w.from == *from)
                        .map(|w| w.to.clone())
                        .collect(),
                    _ => Vec::new(),
                };
                if !wires.is_empty() {
                    out.write(NodesPanelCommand::Delete {
                        nodes: Vec::new(),
                        wires,
                    });
                    c.press = None;
                    return;
                }
            }
            // The chevron folds the node; with `Alt` it folds the whole selection.
            if let Some(p) = c.press.clone()
                && let Picked::Collapse(id) = &p.pick
            {
                let next = c.folds.get(id).copied().unwrap_or_default().next();
                let ids: Vec<String> = if alt(&keys)
                    && editor
                        .current()
                        .is_some_and(|s| s.selection.nodes.contains(id))
                {
                    editor
                        .current()
                        .map(|s| s.selection.nodes.iter().cloned().collect())
                        .unwrap_or_default()
                } else {
                    vec![id.clone()]
                };
                for n in ids {
                    if next == Fold::Full {
                        c.folds.remove(&n);
                    } else {
                        c.folds.insert(n, next);
                    }
                }
                c.press = None;
                return;
            }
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
            // A right click opens the context menu of what is under the pointer (§3.5); the
            // cut stroke (Cmd or Ctrl and a right drag) is not a click.
            let at = c.to_canvas(view);
            let target = match hit_at(&c, view) {
                Hit::Node(n)
                | Hit::Eye(n)
                | Hit::Collapse(n)
                | Hit::ThumbSize(n)
                | Hit::ThumbShape(n) => MenuTarget::Node(c.boxes[n].id.clone()),
                Hit::Input(n, i) => MenuTarget::Port {
                    node: c.boxes[n].id.clone(),
                    port: c.boxes[n].inputs[i].name.clone(),
                    input: true,
                },
                Hit::Output(n, i) => MenuTarget::Port {
                    node: c.boxes[n].id.clone(),
                    port: c.boxes[n].outputs[i].name.clone(),
                    input: false,
                },
                Hit::Wire(w) => MenuTarget::Wire(c.wire_list[w].to.clone(), at),
                Hit::Empty | Hit::Group(_) | Hit::Comment(_) | Hit::CommentResize(_) => {
                    MenuTarget::Empty { at, view }
                }
            };
            // A menu acts on what it was opened over: right-clicking an unselected node selects it.
            if let MenuTarget::Node(n) = &target
                && !editor
                    .current()
                    .is_some_and(|s| s.selection.nodes.contains(n))
            {
                out.write(NodesPanelCommand::Select {
                    nodes: vec![n.clone()],
                    extend: false,
                });
            }
            let viewport = ev.entity;
            let ui_pos = ev.pointer.position / ui_scale(&scale);
            commands.queue(move |w: &mut World| hover::open(w, viewport, target, ui_pos));
        }
        PointerButton::Middle => {}
    }
}

pub(super) fn on_drag_start(
    ev: On<PointerDragStart>,
    mut canvases: Query<&mut NodeCanvas>,
    editor: Res<GraphEditor>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Option<Res<Time<Real>>>,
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
    // The cut stroke: Cmd or Ctrl and a right drag (§4.3).
    if ev.button == PointerButton::Secondary && press.extend {
        c.cut = vec![press.view];
        c.cut_hits.clear();
        c.gesture = Gesture::Cut;
        return;
    }
    if let Picked::Minimap(grab) = press.pick {
        c.gesture = Gesture::Minimap { grab };
        return;
    }
    let pan_with_primary = space || c.read_only;
    if ev.button == PointerButton::Middle
        || (ev.button == PointerButton::Primary && pan_with_primary)
    {
        c.gesture = Gesture::Pan;
        c.motion.stop();
        let now = time.as_ref().map_or(0.0, |t| t.elapsed_secs());
        c.motion.record(now, Vec2::ZERO);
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
        // The preview's buttons and the chevron are clicks, not drags.
        Picked::Eye(_)
        | Picked::Collapse(_)
        | Picked::Minimap(_)
        | Picked::ThumbSize(_)
        | Picked::ThumbShape(_) => Gesture::Idle,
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
    /// The collapse chevron in a node's title bar.
    Collapse(String),
    /// The minimap, with the offset from the point pressed to the view's center (canvas units).
    Minimap(Vec2),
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
        Hit::Collapse(n) => Picked::Collapse(c.boxes[*n].id.clone()),
        Hit::ThumbSize(n) => Picked::ThumbSize(c.boxes[*n].id.clone()),
        Hit::ThumbShape(n) => Picked::ThumbShape(c.boxes[*n].id.clone()),
        Hit::Wire(w) => Picked::Wire(c.wire_list[*w].to.clone()),
        Hit::Group(i) => Picked::Group(*i),
        Hit::Comment(i) => Picked::Comment(*i),
        Hit::CommentResize(i) => Picked::CommentResize(*i),
    }
}

/// Where each moved node goes for a drag of `distance` (view px): the primary's snapped position
/// leads, the others keep their offset from it. With `snap` the moving box is also pulled onto the
/// edges and centers of the visible nodes within 6 screen px (smart guides, §4.1), which beats the
/// grid; the guides are returned for drawing.
fn moved(
    c: &NodeCanvas,
    primary: &str,
    start: &[(String, Vec2)],
    distance: Vec2,
    snap: bool,
) -> (Vec<(String, (f32, f32))>, Vec<geom::Guide>) {
    let delta = distance / c.zoom;
    let lead = start
        .iter()
        .find(|(id, _)| id == primary)
        .map_or(Vec2::ZERO, |(_, p)| *p);
    let mut d = geom::snap_pos(lead + delta, snap) - lead;
    let mut guides = Vec::new();
    if snap && !start.is_empty() {
        let collapsed = c.collapsed();
        let mut moving: Option<Rect> = None;
        for (id, p) in start {
            if let Some(b) = c.node_box(id) {
                let r = Rect::from_corners(*p + d, *p + d + b.rect(collapsed).size());
                moving = Some(moving.map_or(r, |m| m.union(r)));
            }
        }
        if let Some(moving) = moving {
            let vis = geom::visible(c.size, c.zoom, c.offset);
            let ids: std::collections::HashSet<&str> =
                start.iter().map(|(id, _)| id.as_str()).collect();
            let others = c
                .boxes
                .iter()
                .filter(|b| !ids.contains(b.id.as_str()))
                .map(|b| b.rect(collapsed))
                .filter(move |r| !r.intersect(vis).is_empty());
            let (gd, g) = geom::smart_guides(moving, others, 6.0 / c.zoom);
            d += gd;
            guides = g;
        }
    }
    let nodes = start
        .iter()
        .map(|(id, p)| {
            let q = *p + d;
            (id.clone(), (q.x, q.y))
        })
        .collect();
    (nodes, guides)
}

/// Adds the wires the stroke's segment `a` to `b` (view coordinates) crosses to the ones to cut.
fn cut_segment(c: &mut NodeCanvas, a: Vec2, b: Vec2) {
    let (p, q) = (c.to_canvas(a), c.to_canvas(b));
    let collapsed = c.collapsed();
    let hits: Vec<Target> = c
        .wire_list
        .iter()
        .filter(|w| {
            geom::stroke_crosses_wire(
                p,
                q,
                c.boxes[w.from_at.0].output_at(w.from_at.1, collapsed),
                c.boxes[w.to_at.0].input_at(w.to_at.1, collapsed),
            )
        })
        .map(|w| w.to.clone())
        .collect();
    c.cut_hits.extend(hits);
}

pub(super) fn on_drag(
    ev: On<PointerDrag>,
    mut canvases: Query<&mut NodeCanvas>,
    scale: Option<Res<UiScale>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Option<Res<Time<Real>>>,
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
        Gesture::Pan => {
            c.offset += ev.delta / s;
            let now = time.as_ref().map_or(0.0, |t| t.elapsed_secs());
            c.motion.record(now, ev.delta / s);
        }
        Gesture::Move { primary, start } => {
            let (nodes, guides) = moved(&c, &primary, &start, ev.distance / s, !alt(&keys));
            if c.guides != guides {
                c.guides = guides;
            }
            out.write(NodesPanelCommand::Move {
                nodes,
                is_final: false,
            });
        }
        Gesture::Cut => {
            // A point every 6 px, at most 64: the stroke is drawn from them and tested against
            // the wires as it grows.
            if let Some(last) = c.cut.last().copied()
                && last.distance(pointer) >= 6.0
                && c.cut.len() < 64
            {
                cut_segment(&mut c, last, pointer);
                c.cut.push(pointer);
            }
        }
        Gesture::Minimap { grab } => {
            if let Some(p) = c.minimap_to_canvas(pointer) {
                c.center_on(p + grab);
            }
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

#[allow(clippy::too_many_arguments)]
pub(super) fn on_drag_end(
    ev: On<PointerDragEnd>,
    mut canvases: Query<&mut NodeCanvas>,
    scale: Option<Res<UiScale>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    time: Option<Res<Time<Real>>>,
    theme: Option<Res<PrismTheme>>,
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
            let (nodes, _) = moved(&c, &primary, &start, ev.distance / s, !alt(&keys));
            c.guides.clear();
            let members = membership_changes(&c, &nodes);
            out.write(NodesPanelCommand::Move {
                nodes,
                is_final: true,
            });
            for m in members {
                out.write(m);
            }
        }
        Gesture::Pan => {
            // Released while moving: carry on for about 140 ms (the OS's own momentum is the only
            // glide on a trackpad's scroll; this is for the middle button and Space).
            let now = time.as_ref().map_or(0.0, |t| t.elapsed_secs());
            let v = c.motion.release(now);
            if !reduced(&theme) && v.length() > super::views::MIN_GLIDE {
                c.motion.velocity = v;
            }
        }
        Gesture::Cut => {
            // Every wire the stroke crossed goes, as one undo step.
            if let Some(last) = c.cut.last().copied() {
                cut_segment(&mut c, last, pointer);
            }
            let wires: Vec<Target> = std::mem::take(&mut c.cut_hits).into_iter().collect();
            c.cut.clear();
            if !wires.is_empty() {
                out.write(NodesPanelCommand::Delete {
                    nodes: Vec::new(),
                    wires,
                });
            }
        }
        Gesture::Minimap { .. } => {}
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
        Gesture::Marquee { .. } | Gesture::Idle => {}
    }
}

pub(super) fn on_scroll(
    mut ev: On<PointerScroll>,
    mut canvases: Query<&mut NodeCanvas>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    theme: Option<Res<PrismTheme>>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    // (The palette's list is a child: its own observer takes the wheel, and this one is skipped
    // above because the event started on the list.)
    ev.propagate(false);
    let view = view_pos(&c, &ev.hit);
    c.pointer = view;
    let over_map = c.minimap_rect().is_some_and(|r| r.contains(view));
    // A wheel zooms (a notch is a step of the eased zoom); a trackpad's two-finger scroll pans and
    // carries the OS's own momentum (so no second glide on top); with Cmd or Ctrl it zooms; over
    // the minimap the wheel zooms the canvas around its center.
    let zoom = ev.unit == MouseScrollUnit::Line || ctrl_or_cmd(&keys) || over_map;
    if !zoom {
        c.motion.stop();
        c.offset += Vec2::new(ev.x, ev.y);
        return;
    }
    let step = match ev.unit {
        MouseScrollUnit::Line => ev.y * 0.1,
        MouseScrollUnit::Pixel => ev.y * 0.002,
    };
    let pivot = if over_map { c.size * 0.5 } else { view };
    if reduced(&theme) {
        let (z, o) = geom::zoom_about(c.zoom, c.offset, 1.0 + step, pivot, c.max_zoom);
        c.zoom = z;
        c.offset = o;
        return;
    }
    // The wheel sets a target zoom (on top of the one it is already easing to) and the view
    // eases to it in `views::animate_view`.
    c.motion.velocity = Vec2::ZERO;
    let base = c.motion.zoom_to.map_or(c.zoom, |(t, _)| t);
    let target = (base * (1.0 + step)).clamp(geom::MIN_ZOOM, c.max_zoom);
    c.motion.zoom_to = Some((target, pivot));
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_move(
    ev: On<PointerMove>,
    mut canvases: Query<&mut NodeCanvas>,
    focus: Option<Res<InputFocus>>,
    controls: Query<(), With<super::controls::NodeControl>>,
    parents: Query<&ChildOf>,
) {
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    let p = view_pos(&c, &ev.hit);
    c.pointer = p;
    // The hover is frozen while a gesture is on; over the minimap there is none.
    if !matches!(c.gesture, Gesture::Idle) || c.press.is_some() {
        return;
    }
    let hover = if c.minimap_rect().is_some_and(|r| r.contains(p)) {
        Hover::None
    } else {
        hover::hover_at(&c, p)
    };
    if c.hover != hover {
        // A node whose control is being typed in keeps its live controls whatever the pointer
        // does.
        let editing = focus.as_ref().and_then(|f| f.get()).is_some_and(|e| {
            controls.contains(e) || parents.iter_ancestors(e).any(|a| controls.contains(a))
        });
        let want = hover.node().map(str::to_string);
        if !editing && c.hot_hover != want {
            c.hot_hover = want;
        }
        c.hover = hover;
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
            c.motion.stop();
            let (z, o) = geom::zoom_about(c.zoom, c.offset, 1.0 + total, c.pointer, c.max_zoom);
            c.zoom = z;
            c.offset = o;
        }
    }
}

/// The canvas's keys: `Delete`, `F`, `A`, `Home`, `H`, `P`, `N`, `+`, `-`, `0`, the arrows, Cmd + `Z`
/// (through [`InspectorCommand`]: the same path as every other scope), Cmd + Shift + `Z`, Cmd +
/// `A`, Ctrl + `M`, and Space or `Tab` (a tap opens the palette; Space held and a drag pans). Not
/// while a text field has the focus or the palette is open.
#[allow(clippy::too_many_arguments)]
pub(crate) fn canvas_keys(
    keys_res: Option<Res<ButtonInput<KeyCode>>>,
    editor: Res<GraphEditor>,
    focus: Option<Res<InputFocus>>,
    editable: Query<(), With<EditableText>>,
    previews: Option<Res<GraphPreviews>>,
    theme: Option<Res<PrismTheme>>,
    mut canvases: Query<&mut NodeCanvas>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut core_out: MessageWriter<InspectorCommand>,
    mut preview_out: MessageWriter<PreviewCommand>,
) {
    let (cmd, shift) = (command_down(&keys_res), shift_down(&keys_res));
    let Some(keys) = keys_res else { return };
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let typing = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|e| editable.contains(e));
    let palette_open = palettes.iter().any(|p| p.open);
    let reduce = theme.as_ref().is_some_and(|t| t.reduce_motion);
    for mut c in &mut canvases {
        if !c.active || typing || palette_open || c.read_only {
            continue;
        }
        if keys.just_pressed(KeyCode::Space) {
            c.space = Some(false);
        }
        let open_palette = |c: &NodeCanvas, palettes: &mut Query<&mut Palette>| {
            let view = c.pointer;
            let at = c.to_canvas(view);
            for mut p in palettes.iter_mut() {
                p.open_at(PaletteRequest {
                    at,
                    view,
                    from: None,
                    ty: None,
                });
            }
        };
        if keys.just_released(KeyCode::Space) {
            let tap = c.space == Some(false);
            c.space = None;
            if tap {
                open_palette(&c, &mut palettes);
            }
        }
        // The keys the key map names (Space is the palette's tap, above; it must not act on the
        // press, a Space held and dragged pans).
        let alt_down = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
        let map = c.key_map;
        let actions: Vec<Action> = keys
            .get_just_pressed()
            .filter(|k| **k != KeyCode::Space)
            .filter_map(|k| {
                keymap::action_for(
                    map,
                    Chord {
                        key: *k,
                        cmd,
                        shift,
                        alt: alt_down,
                    },
                )
            })
            .collect();
        if actions.contains(&Action::AddNode) {
            open_palette(&c, &mut palettes);
        }
        let Some(session) = editor.current() else {
            continue;
        };
        // Undo and redo go through `InspectorCommand`, the one path of every scope (the shell's
        // keys, the History tab, the toasts), prism-az1.71.
        let scope = UndoScope::Graph(session.path.clone());
        if cmd && keys.just_pressed(KeyCode::KeyZ) {
            core_out.write(if shift {
                InspectorCommand::Redo(scope.clone())
            } else {
                InspectorCommand::Undo(scope.clone())
            });
        }
        if cmd && keys.just_pressed(KeyCode::KeyY) {
            core_out.write(InspectorCommand::Redo(scope));
        }
        if cmd && keys.just_pressed(KeyCode::KeyA) {
            out.write(NodesPanelCommand::SelectAll);
        }
        // (Before the command keys below: Ctrl counts as the command modifier.)
        if ctrl && keys.just_pressed(KeyCode::KeyM) {
            c.minimap.mode = c.minimap.mode.next();
            continue;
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
            if keys.just_pressed(KeyCode::KeyS) && !shift {
                out.write(NodesPanelCommand::Save);
            }
            if !actions.is_empty() {
                run_actions(
                    &mut c,
                    session,
                    &actions,
                    &mut out,
                    &mut preview_out,
                    previews.as_deref(),
                );
            }
            continue;
        }
        if !actions.is_empty() {
            run_actions(
                &mut c,
                session,
                &actions,
                &mut out,
                &mut preview_out,
                previews.as_deref(),
            );
        }
        // `+`, `-` and `0` zoom around the center of the view; the arrows pan 64 px (`Shift`: 256).
        let center = c.size * 0.5;
        let zoom_by = |c: &mut NodeCanvas, factor: f32| {
            let base = c.motion.zoom_to.map_or(c.zoom, |(t, _)| t);
            let target = (base * factor).clamp(geom::MIN_ZOOM, c.max_zoom);
            if reduce {
                let (z, o) =
                    geom::zoom_about(c.zoom, c.offset, target / c.zoom, center, c.max_zoom);
                c.zoom = z;
                c.offset = o;
            } else {
                c.motion.zoom_to = Some((target, center));
            }
        };
        if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
            zoom_by(&mut c, 1.25);
        }
        if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
            zoom_by(&mut c, 0.8);
        }
        if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::Numpad0) {
            let z = c.zoom;
            zoom_by(&mut c, 1.0 / z);
        }
        let step = if shift { 256.0 } else { 64.0 };
        for (key, dir) in [
            (KeyCode::ArrowLeft, Vec2::X),
            (KeyCode::ArrowRight, -Vec2::X),
            (KeyCode::ArrowUp, Vec2::Y),
            (KeyCode::ArrowDown, -Vec2::Y),
        ] {
            if keys.just_pressed(key) {
                c.motion.stop();
                c.offset += dir * step;
            }
        }
    }
}

/// Does what the key map's actions ask for, on the selection of `session`.
fn run_actions(
    c: &mut NodeCanvas,
    session: &prism_inspector_core::graph::Session,
    actions: &[Action],
    out: &mut MessageWriter<NodesPanelCommand>,
    preview_out: &mut MessageWriter<PreviewCommand>,
    previews: Option<&GraphPreviews>,
) {
    let sel = &session.selection;
    for a in actions {
        match a {
            Action::AddNode => {}
            Action::Duplicate => {
                out.write(NodesPanelCommand::Duplicate);
            }
            Action::Group => {
                if !sel.nodes.is_empty() {
                    out.write(NodesPanelCommand::Group {
                        nodes: sel.nodes.iter().cloned().collect(),
                        title: "Group".into(),
                    });
                }
            }
            Action::Ungroup => {
                let index = sel.group.or_else(|| {
                    let first = sel.nodes.iter().next()?;
                    session
                        .graph
                        .groups
                        .iter()
                        .position(|g| g.nodes.contains(first))
                });
                if let Some(index) = index {
                    out.write(NodesPanelCommand::Ungroup { index });
                }
            }
            Action::Note => {
                // A sticky note at the pointer.
                let p = c.to_canvas(c.pointer);
                out.write(NodesPanelCommand::AddComment {
                    at: (geom::snap(p.x), geom::snap(p.y)),
                    size: (200.0, 96.0),
                    text: "Note".into(),
                });
            }
            Action::Delete => {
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
            Action::Mute => {
                if !sel.nodes.is_empty() {
                    let all_muted = sel
                        .nodes
                        .iter()
                        .all(|n| session.graph.node(n).is_some_and(|n| n.mute));
                    out.write(NodesPanelCommand::SetMute {
                        nodes: sel.nodes.iter().cloned().collect(),
                        mute: !all_muted,
                    });
                }
            }
            // `H` folds the selected nodes one step (to the connected ports, then the title bar,
            // then open again), by the first one's state.
            Action::Fold => {
                if let Some(first) = sel.nodes.iter().next().cloned() {
                    let next = c.folds.get(&first).copied().unwrap_or_default().next();
                    for n in sel.nodes.iter() {
                        if next == Fold::Full {
                            c.folds.remove(n);
                        } else {
                            c.folds.insert(n.clone(), next);
                        }
                    }
                }
            }
            // `P` shows or hides the pictures of the selected nodes.
            Action::TogglePreview => {
                if let Some(p) = previews {
                    for id in sel.nodes.iter() {
                        if let Some(n) = session.graph.node(id) {
                            preview_out.write(PreviewCommand::SetNodeVisible {
                                path: session.path.clone(),
                                node: id.clone(),
                                visible: !p.eye(&session.path, &session.graph, n),
                            });
                        }
                    }
                }
            }
            Action::FrameSelection => {
                let r = if sel.nodes.is_empty() {
                    geom::bounds_of(c.boxes.iter(), false)
                } else {
                    geom::bounds_of(c.boxes.iter().filter(|b| sel.nodes.contains(&b.id)), false)
                };
                if let Some(r) = r {
                    let (z, o) = geom::frame(r, c.size, 60.0, c.max_zoom);
                    c.set_view(z, o);
                    c.motion.stop();
                }
            }
            Action::FrameAll => {
                if let Some(r) = geom::bounds_of(c.boxes.iter(), false) {
                    let (z, o) = geom::frame(r, c.size, 40.0, c.max_zoom);
                    c.set_view(z, o);
                    c.motion.stop();
                }
            }
            Action::Tidy => c.tidy_request = Some(sel.nodes.len() >= 2),
            Action::Straighten => c.straighten_request = true,
            Action::Rename => {
                c.rename_request = sel
                    .comment
                    .map(RenameTarget::Note)
                    .or(sel.group.map(RenameTarget::Group))
                    .or_else(|| sel.nodes.iter().next().cloned().map(RenameTarget::Node));
            }
            Action::Docs => c.docs_request = sel.nodes.iter().next().cloned(),
            Action::Shortcuts => c.shortcuts_open = !c.shortcuts_open,
        }
    }
}

/// What dropping `moved` (the nodes of a drag, at their final places) does to the groups
/// (§4.7): a node dragged out of its group's frame leaves the group, one dropped inside another
/// group's frame joins it. A drag of a whole group (its title bar) changes nothing.
fn membership_changes(c: &NodeCanvas, moved: &[(String, (f32, f32))]) -> Vec<NodesPanelCommand> {
    let ids: Vec<&String> = moved.iter().map(|(id, _)| id).collect();
    // The frame a group would have without the nodes being dragged.
    let frame_without = |g: &super::GroupFrame| {
        let rest: Vec<String> = g
            .members
            .iter()
            .filter(|m| !ids.contains(m))
            .cloned()
            .collect();
        if rest.is_empty() {
            None
        } else {
            geom::group_rect(&c.boxes, &rest, false)
        }
    };
    if c.groups
        .iter()
        .any(|g| g.members.len() == ids.len() && g.members.iter().all(|m| ids.contains(&m)))
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (id, (x, y)) in moved {
        let Some(b) = c.node_box(id) else { continue };
        let center = Vec2::new(*x, *y) + b.size * 0.5;
        let own = c.groups.iter().find(|g| g.members.contains(id));
        let mut left = false;
        if let Some(g) = own
            && let Some(frame) = frame_without(g)
            && !frame.contains(center)
        {
            left = true;
            out.push(NodesPanelCommand::SetGroupMembers {
                index: g.index,
                add: Vec::new(),
                remove: vec![id.clone()],
            });
        }
        if own.is_none() || left {
            let target = c.groups.iter().find(|g| {
                !g.members.contains(id) && frame_without(g).is_some_and(|f| f.contains(center))
            });
            if let Some(g) = target {
                out.push(NodesPanelCommand::SetGroupMembers {
                    index: g.index,
                    add: vec![id.clone()],
                    remove: Vec::new(),
                });
            }
        }
    }
    out
}

/// Sends the Tidy and Straighten the keys, the menu, the toolbar or the palette asked for (the
/// canvas adds the sizes of its boxes and starts the animation).
pub(crate) fn canvas_requests(
    editor: Res<GraphEditor>,
    mut canvases: Query<&mut NodeCanvas>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    for mut c in &mut canvases {
        if c.read_only {
            continue;
        }
        let Some(session) = editor.current() else {
            c.tidy_request = None;
            c.straighten_request = false;
            continue;
        };
        if let Some(only) = c.tidy_request.take() {
            let rev = session.revision;
            out.write(c.tidy_command(only, rev));
        }
        if std::mem::take(&mut c.straighten_request) {
            let rev = session.revision;
            out.write(c.straighten_command(rev));
        }
    }
}

/// `MinimapMode` is used by the canvas's menu and keys.
#[allow(dead_code)]
fn _mode(m: MinimapMode) -> MinimapMode {
    m
}
