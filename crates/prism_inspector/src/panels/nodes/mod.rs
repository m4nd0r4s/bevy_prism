//! Nodes panel (session G5, proposal §4.1): the shader graph editor's tab. It lists the `.pgraph`
//! assets and opens one, shows the open graph's properties and defaults, and has the button that
//! opens the **canvas** as an overlay over the rest of the window (the inspector column stays
//! visible at its right; `Esc` closes it, and a button toggles it between an inset and the whole
//! area). The tab is called Nodes because "Graph" is the GPU dependency DAG.
//!
//! The model is `prism_inspector_core::graph::GraphEditor`; everything here sends
//! [`NodesPanelCommand`]s and draws what the model says, so a script drives the tab the same way.
//!
//! **Seams for G6 and G7.** [`NodesSections`] holds an empty container for each thing the next
//! sessions put in the tab (the selected node's controls, Problems, Code, the material preview,
//! Save), and the overlay's header has a slot for its buttons ([`NodesOverlay::tools`]).

mod preview;
mod tools;

use bevy::feathers::theme::ThemeBorderColor;
use bevy::feathers::tokens;
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_inspector_core::graph::{
    GraphEditor, GraphPreviews, NodesPanelCommand, PgraphIndex, PreviewCommand, RescanPgraph,
    Session,
};
use prism_nodes::Graph;

pub use self::preview::{
    PreviewStatusText, SPHERE_PX, SizeButtonText, SphereText, SphereViewport, ThumbsCheckbox,
};
pub use self::tools::{
    CodeLineText, CodeTable, NodesTools, ProblemDetail, ProblemTable, SaveStatusText,
    ToolsStatusText,
};
use super::save_as::{self, SaveKind};
use super::{InspectorUi, Panel, fill_list};
use crate::theme::token;
use crate::widgets::controls::{button, checkbox};
use crate::widgets::editing::command_down;
use crate::widgets::node_canvas::{NodeCanvas, NodeCanvasIds, Palette, spawn_node_canvas};
use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};
use crate::widgets::{VirtualTable, VirtualTableData};

/// Gap between the overlay and the window's edge when it is not maximized (px).
const INSET: f32 = 36.0;

/// Requests to the overlay (a script, a shortcut).
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum NodesUiCommand {
    /// Opens the canvas.
    OpenCanvas,
    /// Closes it.
    CloseCanvas,
    /// Opens it, or closes it if it is open.
    ToggleCanvas,
    /// Switches between the inset overlay and the whole area left of the inspector.
    ToggleMaximize,
    /// Expands the Code view of the Nodes tab and marks the lines of `node` (the selection when
    /// `None`): the "Show code" action.
    ShowCode {
        /// The node to mark.
        node: Option<String>,
    },
    /// Shows or hides the Code view.
    ToggleCode,
    /// Opens the canvas and frames `node`.
    Frame {
        /// The node.
        node: String,
    },
    /// Opens the "Save as" dialog for the open graph.
    SaveAsDialog,
    /// Opens the "New graph" dialog.
    NewDialog,
}

/// The overlay's UI state.
#[derive(Resource, Default, Debug)]
pub struct NodesUi {
    /// The canvas overlay is open.
    pub canvas_open: bool,
    /// It fills the whole area left of the inspector.
    pub maximized: bool,
    /// The paths of the rows of the list.
    pub rows: Vec<String>,
    /// The overlay's entities (built on first use).
    pub overlay: Option<NodesOverlay>,
}

/// The overlay's entities.
#[derive(Clone, Copy, Debug)]
pub struct NodesOverlay {
    /// The overlay's root node.
    pub root: Entity,
    /// The canvas.
    pub canvas: NodeCanvasIds,
    /// The header row where the buttons are: G6 adds Save and the Problems toggle.
    pub tools: Entity,
    title: Entity,
    status: Entity,
}

/// The places the tab's views are built in.
#[derive(Component, Clone, Copy, Debug)]
pub struct NodesSections {
    /// The selected node's controls (or the selected group's or note's).
    pub node: Entity,
    /// The graph's properties, editable.
    pub properties: Entity,
    /// The graph's settings, editable.
    pub settings: Entity,
    /// The Problems list.
    pub problems: Entity,
    /// The generated code.
    pub code: Entity,
    /// The material preview (G7).
    pub preview: Entity,
    /// Save and its status.
    pub save: Entity,
}

/// The "compile paused" checkbox of the button bar.
#[derive(Component)]
pub struct PauseCheckbox;

/// The line with a graph's name and kind in the detail pane.
#[derive(Component)]
pub struct NodesHeaderText;

/// The compile status line.
#[derive(Component)]
pub struct NodesStatusText;

/// The pane's undo and redo hint.
#[derive(Component)]
pub struct NodesHistoryText;

fn graph_title(g: &Graph, path: &str) -> String {
    if g.name.is_empty() {
        prism_nodes::default_name(path)
    } else {
        g.name.clone()
    }
}

fn header_line(s: &Session) -> String {
    let g = &s.graph;
    format!(
        "{} · {}{}{}",
        s.path,
        g.kind.name(),
        g.host
            .as_ref()
            .map_or(String::new(), |h| format!(" · host {h}")),
        if s.dirty() { " · unsaved edits" } else { "" }
    )
}

fn status_line(s: &Session) -> String {
    let wires = s
        .graph
        .nodes
        .iter()
        .map(|n| {
            n.inputs
                .0
                .iter()
                .filter(|p| matches!(p.wire, prism_nodes::Wire::From(..)))
                .count()
        })
        .sum::<usize>();
    let head = format!(
        "{} nodes · {} wires · compiled in {:.1} ms",
        s.graph.nodes.len(),
        wires,
        s.compile_ms
    );
    match s.diagnostics.iter().find(|d| d.is_error()) {
        Some(d) => format!("{head}\nerror: {}", d.message),
        None => format!("{head} · no errors"),
    }
}

/// Builds the detail pane's seams (once, with the inspector's UI).
pub(crate) fn attach(world: &mut World) {
    let Some(detail) = world.resource::<InspectorUi>().details(Panel::Nodes) else {
        return;
    };
    let fonts = world.resource::<InspectorFonts>().clone();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let sections;
    {
        let mut c = Commands::new(&mut q, world);
        c.spawn((
            text(
                &fonts,
                "No graph open: pick one in the list.",
                TextStyle::Dim,
            ),
            NodesHeaderText,
            ChildOf(detail),
        ));
        c.spawn((
            text(&fonts, "", TextStyle::MonoDim),
            NodesStatusText,
            ChildOf(detail),
        ));
        let bar = c
            .spawn((
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    row_gap: Val::Px(4.0),
                    ..row(6.0)
                },
                ChildOf(detail),
            ))
            .id();
        button(&mut c, bar, "Open canvas", true).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesUiCommand>| {
                out.write(NodesUiCommand::OpenCanvas);
            },
        );
        button(&mut c, bar, "Save (Cmd+S)", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::Save);
            },
        );
        button(&mut c, bar, "Save as…", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesUiCommand>| {
                out.write(NodesUiCommand::SaveAsDialog);
            },
        );
        button(&mut c, bar, "Convert to code", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::ConvertToCode { name: None });
            },
        );
        button(&mut c, bar, "Publish as node", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::PublishAsNode { root: None });
            },
        );
        button(&mut c, bar, "New graph…", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesUiCommand>| {
                out.write(NodesUiCommand::NewDialog);
            },
        );
        button(&mut c, bar, "Undo", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::Undo);
            },
        );
        button(&mut c, bar, "Redo", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::Redo);
            },
        );
        button(&mut c, bar, "Rescan files", false).observe(
            |_: On<Activate>, mut out: MessageWriter<RescanPgraph>| {
                out.write(RescanPgraph);
            },
        );
        checkbox(&mut c, bar, "Pause compile", false)
            .insert(PauseCheckbox)
            .observe(
                |ev: On<ValueChange<bool>>, mut out: MessageWriter<NodesPanelCommand>| {
                    out.write(NodesPanelCommand::SetPaused { paused: ev.value });
                },
            );
        c.spawn((
            text(&fonts, "", TextStyle::MonoDim),
            NodesHistoryText,
            ChildOf(detail),
        ));
        c.spawn((
            text(&fonts, "", TextStyle::Mono),
            SaveStatusText,
            ChildOf(detail),
        ));
        let section = |c: &mut Commands, name: &str| {
            c.spawn((
                Node { ..column(4.0) },
                ChildOf(detail),
                Name::new(format!("prism_inspector: nodes {name}")),
            ))
            .id()
        };
        sections = NodesSections {
            node: section(&mut c, "node controls"),
            properties: section(&mut c, "properties"),
            settings: section(&mut c, "settings"),
            problems: section(&mut c, "problems"),
            code: section(&mut c, "code"),
            preview: section(&mut c, "preview"),
            save: section(&mut c, "save"),
        };
        c.entity(detail).insert(sections);
    }
    q.apply(world);
    preview::attach(world, sections);
}

/// Row `row` of the list activated: opens that graph.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let path = world.resource::<NodesUi>().rows.get(row as usize).cloned();
    if let Some(path) = path {
        world.write_message(NodesPanelCommand::Open { path });
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    mut nodes_ui: ResMut<NodesUi>,
    editor: Res<GraphEditor>,
    index: Res<PgraphIndex>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    mut texts: ParamSet<(
        Query<&mut Text, With<NodesHeaderText>>,
        Query<&mut Text, With<NodesStatusText>>,
        Query<&mut Text, With<NodesHistoryText>>,
    )>,
    mut pause: Query<(Entity, Has<Checked>), With<PauseCheckbox>>,
) {
    for (e, checked) in &mut pause {
        if checked != editor.paused {
            if editor.paused {
                commands.entity(e).insert(Checked);
            } else {
                commands.entity(e).remove::<Checked>();
            }
        }
    }
    let Some(list) = ui.list(Panel::Nodes) else {
        return;
    };
    // The list: the files, then the graphs that are open and have no file yet.
    let mut paths: Vec<String> = index.files.iter().map(|f| f.path.clone()).collect();
    for s in editor.sessions() {
        if !paths.contains(&s.path) {
            paths.push(s.path.clone());
        }
    }
    let rows: Vec<Vec<String>> = paths
        .iter()
        .map(|p| {
            let s = editor.session(p);
            let g = s
                .map(|s| &s.graph)
                .or_else(|| index.get(p).and_then(|f| f.graph.as_deref()));
            let name = g.map_or_else(|| prism_nodes::default_name(p), |g| graph_title(g, p));
            let kind = g.map_or("error", |g| g.kind.name());
            vec![
                format!(
                    "{name}{}",
                    if s.is_some_and(Session::dirty) {
                        " *"
                    } else {
                        ""
                    }
                ),
                kind.to_string(),
                p.clone(),
            ]
        })
        .collect();
    if nodes_ui.rows != paths {
        nodes_ui.rows = paths;
    }
    fill_list(&mut tables, list, rows);
    let Some(s) = editor.current() else {
        if let Ok(mut t) = texts.p0().single_mut() {
            t.0 = if let Some(e) = &editor.error {
                format!("Could not open: {e}")
            } else {
                "No graph open: pick one in the list.".into()
            };
        }
        return;
    };
    let head = header_line(s);
    if let Ok(mut t) = texts.p0().single_mut()
        && t.0 != head
    {
        t.0 = head;
    }
    let status = status_line(s);
    if let Ok(mut t) = texts.p1().single_mut()
        && t.0 != status
    {
        t.0 = status;
    }
    let (u, r) = s.depth();
    let hist = format!("undo {u} · redo {r}");
    if let Ok(mut t) = texts.p2().single_mut()
        && t.0 != hist
    {
        t.0 = hist;
    }
}

/// Builds the overlay on first use: a header, and the canvas filling the rest.
fn build_overlay(world: &mut World) {
    let fonts = world.resource::<InspectorFonts>().clone();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let overlay = {
        let mut c = Commands::new(&mut q, world);
        let root = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    display: Display::None,
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    overflow: Overflow::clip(),
                    ..column(0.0)
                },
                bg(tokens::WINDOW_BG),
                ThemeBorderColor(token::OVERLAY_BORDER),
                // Below the inspector (1000): its column stays visible.
                GlobalZIndex(crate::theme::layer::NODES_OVERLAY),
                Name::new("prism_inspector: nodes overlay"),
            ))
            .id();
        let header = c
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(6.0)),
                    ..row(10.0)
                },
                bg(tokens::PANE_HEADER_BG),
                ChildOf(root),
            ))
            .id();
        let title = c
            .spawn((text(&fonts, "Nodes", TextStyle::Header), ChildOf(header)))
            .id();
        let status = c
            .spawn((text(&fonts, "", TextStyle::MonoDim), ChildOf(header)))
            .id();
        c.spawn((
            Node {
                flex_grow: 1.0,
                ..default()
            },
            ChildOf(header),
        ));
        let tools = c.spawn((row(6.0), ChildOf(header))).id();
        button(&mut c, tools, "Save (Cmd+S)", true).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::Save);
            },
        );
        button(&mut c, tools, "Convert to code", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(NodesPanelCommand::ConvertToCode { name: None });
            },
        );
        button(&mut c, tools, "Note (N)", false).observe(
            |_: On<Activate>,
             canvases: Query<&NodeCanvas>,
             mut out: MessageWriter<NodesPanelCommand>| {
                if let Some(cv) = canvases.iter().find(|c| c.active) {
                    let p = cv.to_canvas(cv.size * 0.5);
                    let snap = crate::widgets::node_canvas::geom::snap;
                    out.write(NodesPanelCommand::AddComment {
                        at: (snap(p.x - 100.0), snap(p.y - 48.0)),
                        size: (200.0, 96.0),
                        text: "Note".into(),
                    });
                }
            },
        );
        button(&mut c, tools, "Previews", false).observe(
            |_: On<Activate>,
             previews: Res<GraphPreviews>,
             mut out: MessageWriter<PreviewCommand>| {
                out.write(PreviewCommand::SetEnabled(!previews.enabled));
            },
        );
        button(&mut c, tools, "Preview node", false).observe(
            |_: On<Activate>,
             editor: Res<GraphEditor>,
             previews: Res<GraphPreviews>,
             mut out: MessageWriter<PreviewCommand>| {
                // Start previewing the selected node on the material sphere, or stop.
                let node = editor.current().and_then(|s| {
                    (s.selection.nodes.len() == 1)
                        .then(|| s.selection.nodes.iter().next().cloned())
                        .flatten()
                });
                out.write(PreviewCommand::PreviewNode {
                    node: match (&previews.sphere_node, node) {
                        (Some(cur), Some(n)) if *cur == n => None,
                        (_, n) => n,
                    },
                });
            },
        );
        button(&mut c, tools, "Frame all (A)", false).observe(
            |_: On<Activate>, mut canvases: Query<&mut NodeCanvas>| {
                for mut cv in &mut canvases {
                    cv.request_frame_all();
                }
            },
        );
        button(&mut c, tools, "Maximize", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesUiCommand>| {
                out.write(NodesUiCommand::ToggleMaximize);
            },
        );
        button(&mut c, tools, "Close (Esc)", false).observe(
            |_: On<Activate>, mut out: MessageWriter<NodesUiCommand>| {
                out.write(NodesUiCommand::CloseCanvas);
            },
        );
        let canvas = spawn_node_canvas(&mut c, &fonts, root);
        NodesOverlay {
            root,
            canvas,
            tools,
            title,
            status,
        }
    };
    q.apply(world);
    world.resource_mut::<NodesUi>().overlay = Some(overlay);
}

fn apply_ui_commands(world: &mut World) {
    let cmds: Vec<NodesUiCommand> = world
        .resource_mut::<Messages<NodesUiCommand>>()
        .drain()
        .collect();
    for c in cmds {
        let open = world.resource::<NodesUi>().canvas_open;
        match c {
            NodesUiCommand::OpenCanvas => set_canvas(world, true),
            NodesUiCommand::CloseCanvas => set_canvas(world, false),
            NodesUiCommand::ToggleCanvas => set_canvas(world, !open),
            NodesUiCommand::ToggleMaximize => {
                let m = !world.resource::<NodesUi>().maximized;
                world.resource_mut::<NodesUi>().maximized = m;
            }
            NodesUiCommand::ShowCode { node } => {
                let mut t = world.resource_mut::<NodesTools>();
                t.code_open = true;
                t.code_focus = node.map(|n| [n].into());
            }
            NodesUiCommand::ToggleCode => {
                let mut t = world.resource_mut::<NodesTools>();
                t.code_open = !t.code_open;
            }
            NodesUiCommand::Frame { node } => {
                set_canvas(world, true);
                let viewport = world
                    .resource::<NodesUi>()
                    .overlay
                    .map(|o| o.canvas.viewport);
                if let Some(mut c) = viewport.and_then(|v| world.get_mut::<NodeCanvas>(v)) {
                    c.request_frame_nodes(vec![node]);
                }
            }
            NodesUiCommand::SaveAsDialog | NodesUiCommand::NewDialog => {
                let new = c == NodesUiCommand::NewDialog;
                let default = {
                    let editor = world.resource::<GraphEditor>();
                    match editor.current() {
                        Some(s) if !new => s.path.replace(".pgraph", "_copy.pgraph"),
                        _ => "materials/new_graph.pgraph".to_string(),
                    }
                };
                let fonts = world.resource::<InspectorFonts>().clone();
                let mut q = bevy::ecs::world::CommandQueue::default();
                {
                    let mut commands = Commands::new(&mut q, world);
                    let existing: Vec<Entity> = world
                        .try_query_filtered::<Entity, With<save_as::SaveAsDialog>>()
                        .map(|mut q| q.iter(world).collect())
                        .unwrap_or_default();
                    for e in existing {
                        commands.entity(e).despawn();
                    }
                    let barrier = save_as::spawn_dialog(
                        &mut commands,
                        &fonts,
                        bevy::asset::AssetId::<Image>::default().untyped(),
                        &default,
                        if new {
                            SaveKind::NewGraph
                        } else {
                            SaveKind::Graph
                        },
                    );
                    let _ = barrier;
                }
                q.apply(world);
            }
        }
    }
}

/// Despawns the overlay and its canvas (closing the inspector frees them; they are built again
/// when the canvas is next shown).
pub(crate) fn free_overlay(world: &mut World) {
    let overlay = world.resource_mut::<NodesUi>().overlay.take();
    if let Some(o) = overlay
        && let Ok(e) = world.get_entity_mut(o.root)
    {
        e.despawn();
    }
}

fn set_canvas(world: &mut World, open: bool) {
    if open && world.resource::<NodesUi>().overlay.is_none() {
        build_overlay(world);
    }
    world.resource_mut::<NodesUi>().canvas_open = open;
}

/// Shows or hides the overlay, places it, and turns the canvas on and off (a closed canvas costs
/// nothing: its systems skip it).
#[allow(clippy::too_many_arguments)]
fn sync_overlay(
    ui: Res<InspectorUi>,
    nodes_ui: Res<NodesUi>,
    editor: Res<GraphEditor>,
    metrics: Res<crate::shell::ShellMetrics>,
    mut nodes: Query<&mut Node>,
    mut canvases: Query<&mut NodeCanvas>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    let Some(o) = nodes_ui.overlay else {
        // The canvas was open when the inspector closed (the overlay is freed with it): it comes
        // back when the inspector opens again.
        if nodes_ui.canvas_open && ui.open && ui.ui.is_some() {
            commands.queue(|w: &mut World| {
                if w.resource::<NodesUi>().overlay.is_none() {
                    build_overlay(w);
                }
            });
        }
        return;
    };
    let show = nodes_ui.canvas_open && ui.open;
    if let Ok(mut n) = nodes.get_mut(o.root) {
        // The zone's real width: the overlay fills what is left of it (and of the status bar).
        let zone = metrics.zone_width.max(0.0);
        let (inset, right) = if nodes_ui.maximized {
            (0.0, zone)
        } else {
            (INSET, zone + INSET * 0.5)
        };
        let bottom = inset + crate::shell::STATUS_H;
        let want = if show { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
        n.left = Val::Px(inset);
        n.top = Val::Px(inset);
        n.bottom = Val::Px(bottom);
        n.right = Val::Px(right);
    }
    if let Ok(mut c) = canvases.get_mut(o.canvas.viewport)
        && c.active != show
    {
        c.active = show;
    }
    if let Some(s) = editor.current() {
        let (t, st) = (
            format!(
                "Nodes: {}{}",
                graph_title(&s.graph, &s.path),
                if s.dirty() { " *" } else { "" }
            ),
            format!(
                "{} nodes · {} selected · zoom {:.0}%{}",
                s.graph.nodes.len(),
                s.selection.nodes.len(),
                canvases
                    .get(o.canvas.viewport)
                    .map_or(100.0, |c| c.zoom * 100.0),
                if canvases
                    .get(o.canvas.viewport)
                    .is_ok_and(NodeCanvas::collapsed)
                {
                    " · collapsed"
                } else {
                    ""
                }
            ),
        );
        if let Ok(mut x) = texts.get_mut(o.title)
            && x.0 != t
        {
            x.0 = t;
        }
        if let Ok(mut x) = texts.get_mut(o.status)
            && x.0 != st
        {
            x.0 = st;
        }
    } else if let Ok(mut x) = texts.get_mut(o.title) {
        x.0 = "Nodes: no graph open".into();
    }
}

/// `Esc` closes the overlay, unless the palette or a context menu is open (it closes first: the
/// menu closes in the same frame, so one that was open a frame ago counts).
fn overlay_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    nodes_ui: Res<NodesUi>,
    palettes: Query<&Palette>,
    menus: Query<(), With<crate::widgets::kit::menu::MenuRoot>>,
    mut menu_was_open: Local<bool>,
    mut out: MessageWriter<NodesUiCommand>,
) {
    let menu_open = !menus.is_empty();
    // (The replace first: `||` would skip it while a menu is open.)
    let was_open = std::mem::replace(&mut *menu_was_open, menu_open);
    let menu_counts = menu_open || was_open;
    let Some(keys) = keys else { return };
    if nodes_ui.canvas_open
        && keys.just_pressed(KeyCode::Escape)
        && !menu_counts
        && !palettes.iter().any(|p| p.open)
    {
        out.write(NodesUiCommand::CloseCanvas);
    }
}

/// Cmd + S saves the open graph while the Nodes tab is shown (the canvas has its own key).
fn tab_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    ui: Res<InspectorUi>,
    nodes_ui: Res<NodesUi>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    let cmd = command_down(&keys);
    let Some(keys) = keys else { return };
    if cmd
        && ui.open
        && ui.panel == Panel::Nodes
        && !nodes_ui.canvas_open
        && keys.just_pressed(KeyCode::KeyS)
    {
        out.write(NodesPanelCommand::Save);
    }
}

pub(crate) fn build(app: &mut App) {
    use crate::widgets::node_canvas::palette::palette_keys;
    app.init_resource::<NodesUi>()
        .init_resource::<NodesTools>()
        .add_message::<NodesUiCommand>()
        .add_systems(
            Update,
            (
                apply_ui_commands,
                tab_keys,
                overlay_keys.before(palette_keys),
                sync_overlay,
                tools::finish_pending,
                tools::report_outcome,
            )
                .chain(),
        )
        .add_systems(PostUpdate, (tools::update_tools, preview::update_preview));
}
