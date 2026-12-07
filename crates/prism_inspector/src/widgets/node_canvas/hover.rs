//! What the canvas says when the pointer rests on something and when it is right-clicked
//! (§3.4 and §3.5): tooltips on ports, title bars, the eye, the chevron, a wire and a preview that
//! could not be drawn, and a context menu on a node, a port, a wire and the empty canvas.
//!
//! Both are the kit's, not the canvas's own: the one shared [`Tooltip`] tree and the one
//! [`ContextMenu`](crate::widgets::kit::MenuSpec) machinery. The canvas hit-tests on the CPU and
//! nothing on it can be hovered as an entity, so a **proxy node** (one entity, invisible, placed
//! over what the pointer is on) carries the `Tooltip` component the kit's driver looks for.

use std::sync::Arc;

use bevy::picking::Pickable;
use bevy::prelude::*;
use prism_inspector_core::graph::{
    GraphEditor, GraphPreviews, NodesPanelCommand, PreviewCommand, Source, Target,
};
use prism_nodes::edit::{Accepts, short_ty};

use super::geom::{self, Fold, Hit};
use super::keymap::{self, Action};
use super::palette::{Palette, PaletteRequest};
use super::{Hover, NodeCanvas, RenameTarget};
use crate::fonts::Icon;
use crate::panels::nodes::NodesUiCommand;
use crate::widgets::kit::{
    MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec, Tooltip, open_menu,
};

/// What a context menu was opened over.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuTarget {
    /// The empty canvas, at this canvas point and view point.
    Empty {
        /// Where a node added from the menu goes (canvas units).
        at: Vec2,
        /// Where it was opened (view coordinates).
        view: Vec2,
    },
    /// A node.
    Node(String),
    /// A port.
    Port {
        /// The node.
        node: String,
        /// The port.
        port: String,
        /// An input (`false`: an output).
        input: bool,
    },
    /// A wire, by the input it ends at, and where it was clicked (canvas units).
    Wire(Target, Vec2),
}

/// The hover of a view point: what the pointer is over, from the layout.
pub(super) fn hover_at(c: &NodeCanvas, view: Vec2) -> Hover {
    let groups: Vec<Rect> = c.groups.iter().map(|g| g.rect).collect();
    let collapsed = c.collapsed();
    let ends: Vec<(Vec2, Vec2)> = c
        .wire_list
        .iter()
        .map(|w| {
            (
                c.boxes[w.from_at.0].output_at(w.from_at.1, collapsed),
                c.boxes[w.to_at.0].input_at(w.to_at.1, collapsed),
            )
        })
        .collect();
    match geom::hit_test_frames(
        c.to_canvas(view),
        &c.boxes,
        &ends,
        &groups,
        &c.comments,
        c.zoom,
        collapsed,
    ) {
        Hit::Output(n, i) => Hover::Port {
            node: c.boxes[n].id.clone(),
            port: c.boxes[n].outputs[i].name.clone(),
            input: false,
        },
        Hit::Input(n, i) => Hover::Port {
            node: c.boxes[n].id.clone(),
            port: c.boxes[n].inputs[i].name.clone(),
            input: true,
        },
        Hit::Eye(n) => Hover::Eye(c.boxes[n].id.clone()),
        Hit::Collapse(n) => Hover::Collapse(c.boxes[n].id.clone()),
        Hit::ThumbSize(n) | Hit::ThumbShape(n) => Hover::Thumb(c.boxes[n].id.clone()),
        Hit::Node(n) => {
            let b = &c.boxes[n];
            let p = c.to_canvas(view) - b.pos;
            match b.thumb {
                Some(t) if !collapsed && t.contains(p) => Hover::Thumb(b.id.clone()),
                _ => Hover::Node(b.id.clone()),
            }
        }
        Hit::Wire(w) => Hover::Wire(c.wire_list[w].to.clone()),
        _ => Hover::None,
    }
}

/// The text of a port's tooltip: its type and, when a wire arrives, what arrives.
fn port_tip(c: &NodeCanvas, node: &str, port: &str, input: bool) -> Option<Tooltip> {
    let b = c.node_box(node)?;
    if input {
        let p = b.inputs.iter().find(|p| p.name == port)?;
        let wire = c
            .wire_list
            .iter()
            .find(|w| w.to.node == node && w.to.port == port);
        let takes = match p.accepts {
            Accepts::Fixed(t) => short_ty(t),
            Accepts::Number => "number".to_string(),
            _ => p.ty.map_or_else(|| "any".to_string(), short_ty),
        };
        let mut tip = Tooltip::new(format!("{port}  ·  {takes}"));
        match (wire, wire.and_then(|w| w.ty)) {
            (Some(w), Some(arrives)) => {
                tip = tip.body(match &w.badge {
                    Some(badge) => format!("{badge}: a conversion is applied here."),
                    None => format!("Receives {}.", short_ty(arrives)),
                });
            }
            (Some(_), None) => tip = tip.body("Connected."),
            (None, _) if p.required => {
                tip = tip.body("Required: nothing arrives here, so the graph does not compile.");
            }
            (None, _) => tip = tip.body("Not connected: the value inside the node is used."),
        }
        Some(tip)
    } else {
        let p = b.outputs.iter().find(|p| p.name == port)?;
        let ty = p.ty.map_or_else(|| "unknown".to_string(), short_ty);
        let n = c
            .wire_list
            .iter()
            .filter(|w| w.from.node == node && w.from.port == port)
            .count();
        Some(Tooltip::new(format!("{port}  ·  {ty}")).body(match n {
            0 => "Drag to a port to connect it.".to_string(),
            1 => "Feeds 1 input. Drag to connect another.".to_string(),
            n => format!("Feeds {n} inputs. Drag to connect another."),
        }))
    }
}

/// The tooltip of what the pointer is over, with the view-space rectangle it describes.
fn tooltip_of(
    c: &NodeCanvas,
    editor: &GraphEditor,
    previews: Option<&GraphPreviews>,
) -> Option<(Tooltip, Rect)> {
    let around = |p: Vec2, r: f32| Rect::from_corners(p - Vec2::splat(r), p + Vec2::splat(r));
    let session = editor.current()?;
    match &c.hover {
        Hover::Port { node, port, input } => {
            let b = c.node_box(node)?;
            let at = if *input {
                c.input_view(node, port)?
            } else {
                c.output_view(node, port)?
            };
            let _ = b;
            Some((
                port_tip(c, node, port, *input)?,
                around(at, 7.0 * c.zoom.max(0.8)),
            ))
        }
        Hover::Node(id) => {
            // Only the title bar speaks: the body is for working in.
            let b = c.node_box(id)?;
            let local = c.to_canvas(c.pointer) - b.pos;
            if local.y > geom::HEADER_H {
                return None;
            }
            let info = c.sync.title_of(id)?;
            let category = c.sync.category_name(id).unwrap_or_default();
            let desc = c.sync.description(id);
            let problem = session
                .diagnostics
                .iter()
                .find(|d| d.node.as_deref() == Some(id.as_str()))
                .map(|d| d.message.clone());
            let mut tip = Tooltip::new(info);
            tip = match (problem, desc) {
                (Some(p), _) => tip.body(p),
                (None, Some(d)) => tip.body(d),
                (None, None) if !category.is_empty() => tip.body(category),
                _ => tip,
            };
            let r = Rect::from_corners(
                c.to_view(b.pos),
                c.to_view(b.pos + Vec2::new(b.size.x, geom::HEADER_H)),
            );
            Some((tip, r))
        }
        Hover::Eye(id) => {
            let b = c.node_box(id)?;
            let open = previews
                .zip(session.graph.node(id))
                .is_some_and(|(p, n)| p.eye(&session.path, &session.graph, n));
            Some((
                Tooltip::new(if open {
                    "Hide the picture"
                } else {
                    "Show the picture"
                })
                .body("A small picture of this node's value, drawn on the material's mesh.")
                .kbd("P"),
                around(c.to_view(b.pos + b.eye?), 10.0 * c.zoom.max(0.8)),
            ))
        }
        Hover::Collapse(id) => {
            let b = c.node_box(id)?;
            let (title, body) = match b.fold {
                Fold::Full => ("Fold", "Show only the ports that have a wire."),
                Fold::Connected => ("Fold more", "Show only the title bar."),
                Fold::Title => ("Unfold", "Show every port again."),
            };
            Some((
                Tooltip::new(title).body(body).kbd("H"),
                around(c.to_view(b.pos + b.chevron?), 10.0 * c.zoom.max(0.8)),
            ))
        }
        Hover::Thumb(id) => {
            let b = c.node_box(id)?;
            let n = session.graph.node(id)?;
            let look = previews?.look(&session.path, &session.graph, n);
            match look.slot {
                prism_inspector_core::graph::NodeSlot::Unavailable(why) => {
                    let t = b.thumb?;
                    // By design (the compiler cannot draw it) or only for now (a budget).
                    let title = match prism_inspector_core::graph::WhyKind::of(&why) {
                        prism_inspector_core::graph::WhyKind::ByDesign => "No picture, by design",
                        prism_inspector_core::graph::WhyKind::Budget => "No picture for now",
                    };
                    Some((
                        Tooltip::new(title).body(why),
                        Rect::from_corners(c.to_view(b.pos + t.min), c.to_view(b.pos + t.max)),
                    ))
                }
                _ => None,
            }
        }
        Hover::Wire(to) => {
            let w = c.wire_list.iter().find(|w| w.to == *to)?;
            let ty = w.ty.map_or_else(|| "unknown".to_string(), short_ty);
            let mut tip = Tooltip::new(format!("{ty} wire")).body(format!(
                "{}.{} to {}.{}",
                w.from.node, w.from.port, w.to.node, w.to.port
            ));
            if let Some(b) = &w.badge {
                tip = tip.body(format!(
                    "{}.{} to {}.{}  ·  {b}",
                    w.from.node, w.from.port, w.to.node, w.to.port
                ));
            }
            Some((tip, around(c.pointer, 8.0)))
        }
        Hover::None => None,
    }
}

/// The proxy: an invisible node over what the pointer is on, with the `Tooltip` the kit's driver
/// shows. It is hoverable but never blocks the canvas under it.
#[derive(Component)]
pub struct TooltipProxy;

/// Keeps the proxy over the hovered thing, with its text. Runs every frame but does work only when
/// the hover changes.
pub(crate) fn sync_tooltip(
    mut commands: Commands,
    editor: Res<GraphEditor>,
    read_only_graph: Res<super::ReadOnlyGraph>,
    previews: Option<Res<GraphPreviews>>,
    mut canvases: Query<(Entity, &mut NodeCanvas)>,
    mut proxies: Query<(&mut Node, &mut Tooltip), With<TooltipProxy>>,
    mut last: Local<Option<(Hover, Vec2)>>,
) {
    for (viewport, mut c) in &mut canvases {
        if !c.active {
            continue;
        }
        let now = (c.hover.clone(), c.pointer);
        // A wire's tooltip follows the pointer a little; the others only when the hover changes.
        let moved = match (&*last, &now.0) {
            (Some((h, p)), Hover::Wire(_)) => *h != now.0 || p.distance(now.1) > 12.0,
            (Some((h, _)), _) => *h != now.0,
            (None, _) => true,
        };
        if !moved {
            continue;
        }
        *last = Some(now);
        let busy = !matches!(c.gesture, super::Gesture::Idle) || c.press.is_some();
        let want = if busy {
            None
        } else {
            if c.read_only {
                tooltip_of(&c, &read_only_graph.editor, None)
            } else {
                tooltip_of(&c, &editor, previews.as_deref())
            }
        };
        match (c.sync.tip_proxy, want) {
            (Some(e), Some((tip, rect))) => {
                if let Ok((mut n, mut t)) = proxies.get_mut(e) {
                    n.display = Display::Flex;
                    n.left = Val::Px(rect.min.x);
                    n.top = Val::Px(rect.min.y);
                    n.width = Val::Px(rect.width().max(4.0));
                    n.height = Val::Px(rect.height().max(4.0));
                    if *t != tip {
                        *t = tip;
                    }
                }
            }
            (Some(e), None) => {
                if let Ok((mut n, _)) = proxies.get_mut(e) {
                    n.display = Display::None;
                }
            }
            (None, Some((tip, rect))) => {
                let e = commands
                    .spawn((
                        TooltipProxy,
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(rect.min.x),
                            top: Val::Px(rect.min.y),
                            width: Val::Px(rect.width().max(4.0)),
                            height: Val::Px(rect.height().max(4.0)),
                            ..default()
                        },
                        tip,
                        Pickable {
                            should_block_lower: false,
                            is_hoverable: true,
                        },
                        ZIndex(3),
                        ChildOf(viewport),
                        Name::new("prism_inspector: canvas tooltip proxy"),
                    ))
                    .id();
                c.sync.tip_proxy = Some(e);
            }
            (None, None) => {}
        }
    }
}

fn entry(id: &'static str, label: &str) -> MenuEntry {
    MenuEntry::new(id, label)
}

/// The items of the context menu of `target`.
fn menu_items(c: &NodeCanvas, editor: &GraphEditor, target: &MenuTarget) -> Vec<MenuItem> {
    let sep = MenuItem::Separator;
    let session = editor.current();
    let selection = session.map_or(0, |s| s.selection.nodes.len());
    match target {
        MenuTarget::Empty { .. } => vec![
            entry("add", "Add node\u{2026}")
                .icon(Icon::Plus)
                .shortcut("Space")
                .into(),
            entry("paste", "Paste")
                .icon(Icon::Paste)
                .shortcut("\u{2318}V")
                .into(),
            entry("note", "Add note")
                .icon(Icon::Note)
                .shortcut("N")
                .into(),
            entry("group", "Add group from selection")
                .icon(Icon::Group)
                .shortcut("\u{2318}G")
                .disabled_if(selection == 0)
                .into(),
            sep.clone(),
            entry("tidy", "Tidy")
                .icon(Icon::Grid)
                .shortcut(keymap::hint(c.key_map, Action::Tidy))
                .into(),
            entry("frame", "Frame all")
                .icon(Icon::Frame)
                .shortcut("A")
                .into(),
            entry(
                "minimap",
                match c.minimap.mode {
                    super::MinimapMode::Auto => "Show minimap: automatic",
                    super::MinimapMode::Always => "Show minimap: always",
                    super::MinimapMode::Never => "Show minimap: never",
                },
            )
            .icon(Icon::Minimap)
            .shortcut("Ctrl+M")
            .into(),
            entry("flow", "Show data flow")
                .icon(Icon::Activity)
                .checked(c.flow_all)
                .into(),
        ],
        MenuTarget::Node(id) => {
            let folded = c.node_box(id).map_or(Fold::Full, |b| b.fold);
            let map = c.key_map;
            let node = session.and_then(|s| s.graph.node(id));
            let muted = node.is_some_and(|n| n.mute);
            let consts = node.is_some_and(|n| {
                matches!(n.op, prism_nodes::Op::Const(_))
                    || n.inputs
                        .0
                        .iter()
                        .any(|p| matches!(p.wire, prism_nodes::Wire::Const(_)))
            });
            let mut v = vec![
                entry("rename", "Rename")
                    .icon(Icon::Edit)
                    .shortcut(keymap::hint(map, Action::Rename))
                    .into(),
                entry("mute", if muted { "Unmute" } else { "Mute" })
                    .icon(Icon::Mute)
                    .shortcut(keymap::hint(map, Action::Mute))
                    .into(),
                entry("docs", "Open documentation")
                    .icon(Icon::Book)
                    .shortcut(keymap::hint(map, Action::Docs))
                    .into(),
                entry("promote_consts", "Promote constants to parameters")
                    .icon(Icon::Pin)
                    .disabled_if(!consts)
                    .into(),
                sep.clone(),
                entry("duplicate", "Duplicate")
                    .icon(Icon::Copy)
                    .shortcut("\u{2318}D")
                    .into(),
                entry("delete", "Delete")
                    .icon(Icon::Trash)
                    .shortcut("\u{232b}")
                    .into(),
                sep.clone(),
                entry(
                    "fold",
                    match folded {
                        Fold::Full => "Fold to connected ports",
                        Fold::Connected => "Fold to the title bar",
                        Fold::Title => "Unfold",
                    },
                )
                .icon(Icon::ChevronsUpDown)
                .shortcut("H")
                .into(),
                entry("eye", "Show or hide the picture")
                    .icon(Icon::Eye)
                    .shortcut("P")
                    .into(),
                entry("main", "Preview on the material")
                    .icon(Icon::Sphere)
                    .into(),
                sep.clone(),
                entry("group", "Group")
                    .icon(Icon::Group)
                    .shortcut("\u{2318}G")
                    .into(),
                entry("tidy", "Tidy selection")
                    .icon(Icon::Grid)
                    .shortcut(keymap::hint(map, Action::Tidy))
                    .disabled_if(selection < 2)
                    .into(),
                entry("straighten", "Straighten")
                    .icon(Icon::Grid)
                    .shortcut(keymap::hint(map, Action::Straighten))
                    .into(),
                entry("code", "Show code").icon(Icon::Code).into(),
            ];
            // (The order of the first entries above is the author's: rename, mute, docs.)
            v.shrink_to_fit();
            v
        }
        MenuTarget::Port { node, port, input } => {
            let connected = c.wire_list.iter().any(|w| {
                if *input {
                    w.to.node == *node && w.to.port == *port
                } else {
                    w.from.node == *node && w.from.port == *port
                }
            });
            let mut v = vec![
                entry("disconnect", "Disconnect")
                    .icon(Icon::Unlink)
                    .shortcut("Alt+click")
                    .disabled_if(!connected)
                    .into(),
            ];
            if !*input {
                v.push(
                    entry("add_from", "Add node connected\u{2026}")
                        .icon(Icon::Plus)
                        .into(),
                );
            }
            v.push(
                entry("promote", "Promote to property")
                    .icon(Icon::Pin)
                    .disabled_if(!*input)
                    .into(),
            );
            v
        }
        MenuTarget::Wire(..) => vec![
            entry("reroute", "Insert reroute")
                .icon(Icon::Reroute)
                .into(),
            entry("delete_wire", "Delete").icon(Icon::Trash).into(),
        ],
    }
}

/// Small helper: `MenuEntry::disabled` only when a condition holds.
trait DisabledIf {
    fn disabled_if(self, cond: bool) -> Self;
}

impl DisabledIf for MenuEntry {
    fn disabled_if(self, cond: bool) -> Self {
        if cond { self.disabled() } else { self }
    }
}

/// Opens the context menu of `target` at `ui_pos` (UI px) for the canvas `viewport`.
pub(crate) fn open(world: &mut World, viewport: Entity, target: MenuTarget, ui_pos: Vec2) {
    let items = {
        let Some(c) = world.get::<NodeCanvas>(viewport) else {
            return;
        };
        menu_items(c, world.resource::<GraphEditor>(), &target)
    };
    if let Some(mut c) = world.get_mut::<NodeCanvas>(viewport) {
        c.menu_target = Some(target);
    }
    open_menu(
        world,
        viewport,
        MenuSpec {
            items: Arc::new(items),
            search: false,
        },
        MenuOrigin::Point(ui_pos),
        None,
    );
}

/// A context menu entry was chosen: do it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn on_menu_chosen(
    ev: On<MenuChosen>,
    mut canvases: Query<&mut NodeCanvas>,
    editor: Res<GraphEditor>,
    previews: Option<Res<GraphPreviews>>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut preview_out: MessageWriter<PreviewCommand>,
    mut commands: Commands,
) {
    let Ok(mut c) = canvases.get_mut(ev.entity) else {
        return;
    };
    let Some(target) = c.menu_target.take() else {
        return;
    };
    let Some(session) = editor.current() else {
        return;
    };
    let id = ev.id.as_ref();
    let snap = |p: Vec2| (geom::snap(p.x), geom::snap(p.y));
    match (&target, id) {
        (MenuTarget::Empty { at, view }, "add") => {
            for mut p in &mut palettes {
                p.open_at(PaletteRequest {
                    at: *at,
                    view: *view,
                    from: None,
                    ty: None,
                });
            }
        }
        (MenuTarget::Empty { at, .. }, "paste") => {
            out.write(NodesPanelCommand::Paste {
                text: None,
                at: Some(snap(*at)),
            });
        }
        (MenuTarget::Empty { at, .. }, "note") => {
            out.write(NodesPanelCommand::AddComment {
                at: snap(*at),
                size: (200.0, 96.0),
                text: "Note".into(),
            });
        }
        (MenuTarget::Empty { .. }, "group") | (MenuTarget::Node(_), "group") => {
            let mut nodes: Vec<String> = session.selection.nodes.iter().cloned().collect();
            if let MenuTarget::Node(n) = &target
                && !nodes.contains(n)
            {
                nodes = vec![n.clone()];
            }
            if !nodes.is_empty() {
                out.write(NodesPanelCommand::Group {
                    nodes,
                    title: "Group".into(),
                });
            }
        }
        (MenuTarget::Empty { .. }, "frame") => c.request_frame_all(),
        (MenuTarget::Empty { .. }, "tidy") => c.tidy_request = Some(false),
        (MenuTarget::Node(_), "tidy") => c.tidy_request = Some(true),
        (MenuTarget::Node(n), "straighten") => {
            select_only(&mut out, session, n);
            c.straighten_request = true;
        }
        (MenuTarget::Node(n), "rename") => c.rename_request = Some(RenameTarget::Node(n.clone())),
        (MenuTarget::Node(n), "docs") => c.docs_request = Some(n.clone()),
        (MenuTarget::Node(n), "mute") => {
            let nodes: Vec<String> = if session.selection.nodes.contains(n) {
                session.selection.nodes.iter().cloned().collect()
            } else {
                vec![n.clone()]
            };
            let all_muted = nodes
                .iter()
                .all(|id| session.graph.node(id).is_some_and(|n| n.mute));
            out.write(NodesPanelCommand::SetMute {
                nodes,
                mute: !all_muted,
            });
        }
        (MenuTarget::Node(n), "promote_consts") => {
            if let Some(node) = session.graph.node(n) {
                if matches!(node.op, prism_nodes::Op::Const(_)) {
                    out.write(NodesPanelCommand::Promote {
                        node: n.clone(),
                        port: None,
                    });
                } else {
                    for p in &node.inputs.0 {
                        if matches!(p.wire, prism_nodes::Wire::Const(_)) {
                            out.write(NodesPanelCommand::Promote {
                                node: n.clone(),
                                port: Some(p.name.clone()),
                            });
                        }
                    }
                }
            }
        }
        (MenuTarget::Empty { .. }, "minimap") => c.minimap.mode = c.minimap.mode.next(),
        (MenuTarget::Empty { .. }, "flow") => c.flow_all = !c.flow_all,
        (MenuTarget::Node(n), "duplicate") => {
            select_only(&mut out, session, n);
            out.write(NodesPanelCommand::Duplicate);
        }
        (MenuTarget::Node(n), "delete") => {
            let nodes: Vec<String> = if session.selection.nodes.contains(n) {
                session.selection.nodes.iter().cloned().collect()
            } else {
                vec![n.clone()]
            };
            out.write(NodesPanelCommand::Delete {
                nodes,
                wires: Vec::new(),
            });
        }
        (MenuTarget::Node(n), "fold") => {
            let next = c.folds.get(n).copied().unwrap_or_default().next();
            if next == Fold::Full {
                c.folds.remove(n);
            } else {
                c.folds.insert(n.clone(), next);
            }
        }
        (MenuTarget::Node(n), "eye") => {
            if let (Some(p), Some(node)) = (previews.as_deref(), session.graph.node(n)) {
                preview_out.write(PreviewCommand::SetNodeVisible {
                    path: session.path.clone(),
                    node: n.clone(),
                    visible: !p.eye(&session.path, &session.graph, node),
                });
            }
        }
        (MenuTarget::Node(n), "main") => {
            preview_out.write(PreviewCommand::PreviewNode {
                node: Some(n.clone()),
            });
        }
        (MenuTarget::Node(n), "code") => {
            // (The panel's message: a canvas on its own has no such messages.)
            let node = Some(n.clone());
            commands.queue(move |w: &mut World| {
                w.write_message(NodesUiCommand::ShowCode { node });
            });
        }
        (MenuTarget::Port { node, port, input }, "disconnect") => {
            let wires: Vec<Target> = if *input {
                vec![Target::new(node, port)]
            } else {
                c.wire_list
                    .iter()
                    .filter(|w| w.from.node == *node && w.from.port == *port)
                    .map(|w| w.to.clone())
                    .collect()
            };
            if !wires.is_empty() {
                out.write(NodesPanelCommand::Delete {
                    nodes: Vec::new(),
                    wires,
                });
            }
        }
        (MenuTarget::Port { node, port, .. }, "add_from") => {
            let from = Source::new(node, port);
            let ty = c
                .node_box(node)
                .and_then(|b| b.outputs.iter().find(|p| p.name == *port))
                .and_then(|p| p.ty);
            let (at, view) = c
                .output_view(node, port)
                .map_or((Vec2::ZERO, Vec2::ZERO), |v| {
                    (
                        c.to_canvas(v) + Vec2::new(60.0, 0.0),
                        v + Vec2::new(40.0, 0.0),
                    )
                });
            for mut p in &mut palettes {
                p.open_at(PaletteRequest {
                    at,
                    view,
                    from: Some(from.clone()),
                    ty,
                });
            }
        }
        (
            MenuTarget::Port {
                node,
                port,
                input: true,
            },
            "promote",
        ) => {
            out.write(NodesPanelCommand::Promote {
                node: node.clone(),
                port: Some(port.clone()),
            });
        }
        (MenuTarget::Wire(to, at), "reroute") => {
            out.write(NodesPanelCommand::InsertReroute {
                to: to.clone(),
                at: (geom::snap(at.x - 10.0), geom::snap(at.y - 10.0)),
            });
        }
        (MenuTarget::Wire(to, _), "delete_wire") => {
            out.write(NodesPanelCommand::Delete {
                nodes: Vec::new(),
                wires: vec![to.clone()],
            });
        }
        _ => {}
    }
}

/// Makes the node the whole selection (a menu acts on what it was opened over).
fn select_only(
    out: &mut MessageWriter<NodesPanelCommand>,
    session: &prism_inspector_core::graph::Session,
    node: &str,
) {
    if !session.selection.nodes.contains(node) {
        out.write(NodesPanelCommand::Select {
            nodes: vec![node.to_string()],
            extend: false,
        });
    }
}
