//! The Nodes panel and the **graph workspace** (`docs/ux-overhaul-proposal.md` §4.6; session U7,
//! prism-az1.9): the shader graph editor.
//!
//! ```text
//! ┌ toolbar 40: Nodes > graph · Save Undo Redo · Minimap Previews Flow · compiled · Pause · zoom ┐
//! ├───────────┬───────────────────────────────────────────────┬───────────────────────────┤
//! │ Blackboard│                  canvas                       │ the zone's Nodes page:    │
//! │ 260       │                                               │  main preview (240)       │
//! │ params    │                                               │  selection inspector      │
//! │ textures  ├───────────────────────────────────────────────┤  (Node · Graph)           │
//! │ ...       │ drawer: Problems · Code · History             │                           │
//! └───────────┴───────────────────────────────────────────────┴───────────────────────────┘
//! ```
//!
//! | Part | Module |
//! |---|---|
//! | the root, the toolbar, the zones, the peek, overlay mode | [`workspace`] |
//! | the blackboard (params, textures, variants, ..) | [`blackboard`] |
//! | the selection inspector (node, graph, group, note, wire, property) | [`inspector`] |
//! | the main preview (orbit, mesh, light, background; saved state) | [`main_preview`] |
//! | the drawer (Problems, Code, History) | [`drawer`] |
//! | the **Graphs** list and the graph card | [`graphs`] |
//!
//! The model is `prism_inspector_core::graph::GraphEditor`; everything here sends
//! [`NodesPanelCommand`]s and draws what the model says, so a script drives the workspace the same
//! way. The workspace is a root of its own, left of the shell's zone: it opens over the scene
//! (`OpenCanvas`, a double click on a graph, `Enter`), `Esc` returns to the scene, and **Overlay**
//! (a mode of the view menu) is today's translucent canvas inset over the scene. The Nodes tab of
//! the zone is the **Graphs** list while the workspace is closed, and the main preview over the
//! selection inspector while it is open.

pub mod blackboard;
pub mod drawer;
pub mod graphs;
pub mod inspector;
pub mod main_preview;
pub mod trail;
pub mod workspace;

use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::ui::Checked;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand, PgraphIndex};
use prism_nodes::Graph;

pub use self::drawer::{CodeTable, NodesTools, ProblemTable};
pub use self::workspace::{InspectorTab, NodesOverlay, WorkspaceMode, WsDrawerTab, free_overlay};
use super::save_as::{self, SaveKind};
use super::{InspectorUi, Panel};
use crate::widgets::editing::command_down;
use crate::widgets::node_canvas::{NodeCanvas, Palette};
use crate::widgets::style::InspectorFonts;

/// Requests to the workspace (a script, a shortcut, a button).
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum NodesUiCommand {
    /// Opens the workspace.
    OpenCanvas,
    /// Closes it.
    CloseCanvas,
    /// Opens it, or closes it if it is open.
    ToggleCanvas,
    /// Switches between the inset window and the whole area left of the zone.
    ToggleMaximize,
    /// Opens the drawer on the Code tab and marks the lines of `node` (the selection when `None`):
    /// the "Show code" action.
    ShowCode {
        /// The node to mark.
        node: Option<String>,
    },
    /// Shows or hides the Code tab of the drawer.
    ToggleCode,
    /// Opens the workspace and frames `node`.
    Frame {
        /// The node.
        node: String,
    },
    /// Opens the "Save as" dialog for the open graph.
    SaveAsDialog,
    /// Opens the "New graph" dialog.
    NewDialog,
    /// Workspace or Overlay (the view menu).
    SetMode(WorkspaceMode),
    /// Shows or hides the blackboard.
    ToggleBlackboard,
    /// Shows or hides the drawer.
    ToggleDrawer,
    /// Opens the drawer on a tab.
    DrawerTab(WsDrawerTab),
    /// The tab of the selection inspector.
    InspectorTab(InspectorTab),
    /// Selects a property of the blackboard (the inspector shows it); `None` clears it.
    SelectProperty(Option<String>),
    /// Holds the peek (`\`): the workspace gets out of the way so the scene shows.
    Peek(bool),
}

/// The workspace's UI state.
#[derive(Resource, Debug)]
pub struct NodesUi {
    /// The workspace is open.
    pub canvas_open: bool,
    /// It fills the whole area left of the zone (else it is inset over the scene).
    pub maximized: bool,
    /// The paths of the rows of the Graphs list.
    pub rows: Vec<String>,
    /// The workspace's entities (built on first use).
    pub overlay: Option<NodesOverlay>,
    /// Workspace (blackboard, drawer) or Overlay (the canvas alone, translucent).
    pub mode: WorkspaceMode,
    /// The blackboard shows.
    pub blackboard_open: bool,
    /// The blackboard's width, logical px.
    pub blackboard_w: f32,
    /// The drawer shows.
    pub drawer_open: bool,
    /// The drawer's height, logical px.
    pub drawer_h: f32,
    /// The drawer's tab.
    pub drawer_tab: WsDrawerTab,
    /// `\` is held: the workspace is out of the way.
    pub peeking: bool,
    /// The tab of the selection inspector.
    pub inspector_tab: InspectorTab,
    /// The property selected in the blackboard.
    pub property: Option<String>,
    /// The blackboard's filter text.
    pub filter: String,
    /// A double click on a blackboard row asks for the cursor in the property's name field (the
    /// inspector puts it there once the field exists).
    pub rename: Option<String>,
    /// The blackboard lists only the properties no node uses.
    pub unused_only: bool,
    /// Categories the author closed or opened (by id), in the blackboard and the inspector.
    pub open: std::collections::BTreeMap<String, bool>,
    /// The sizes changed at this time (the prefs are written 300 ms later).
    pub(crate) layout_dirty_since: Option<f32>,
}

impl Default for NodesUi {
    fn default() -> Self {
        Self {
            canvas_open: false,
            // The workspace uses the whole window (§4.6); the inset window is the toolbar's
            // maximize button turned off.
            maximized: true,
            rows: Vec::new(),
            overlay: None,
            mode: WorkspaceMode::Workspace,
            blackboard_open: true,
            blackboard_w: workspace::BLACKBOARD_W.2,
            drawer_open: true,
            drawer_h: workspace::DRAWER_H.2,
            drawer_tab: WsDrawerTab::Problems,
            peeking: false,
            inspector_tab: InspectorTab::Node,
            property: None,
            filter: String::new(),
            rename: None,
            unused_only: false,
            open: std::collections::BTreeMap::new(),
            layout_dirty_since: None,
        }
    }
}

/// The line with a graph's name and kind in the detail pane.
#[derive(Component)]
pub struct NodesHeaderText;

/// The compile status line.
#[derive(Component)]
pub struct NodesStatusText;

/// The "compile paused" checkbox of the button bar.
#[derive(Component)]
pub struct PauseCheckbox;

/// The title of a graph: its name, else the name its file gives it.
pub(crate) fn graph_title(g: &Graph, path: &str) -> String {
    if g.name.is_empty() {
        prism_nodes::default_name(path)
    } else {
        g.name.clone()
    }
}

/// Builds the page's content (once, with the page): the Graphs list is already there; this adds
/// the graph card and the workspace's right side (main preview, selection inspector).
pub(crate) fn attach(world: &mut World) {
    graphs::attach(world);
    main_preview::attach(world);
    inspector::attach(world);
}

/// Row `row` of the list activated: opens that graph.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let path = world.resource::<NodesUi>().rows.get(row as usize).cloned();
    if let Some(path) = path {
        world.write_message(NodesPanelCommand::Open { path });
    }
}

fn apply_ui_commands(world: &mut World) {
    let cmds: Vec<NodesUiCommand> = world
        .resource_mut::<Messages<NodesUiCommand>>()
        .drain()
        .collect();
    for c in cmds {
        let open = world.resource::<NodesUi>().canvas_open;
        match c {
            NodesUiCommand::OpenCanvas => workspace::set_canvas(world, true),
            NodesUiCommand::CloseCanvas => workspace::set_canvas(world, false),
            NodesUiCommand::ToggleCanvas => workspace::set_canvas(world, !open),
            NodesUiCommand::ToggleMaximize => {
                let mut ui = world.resource_mut::<NodesUi>();
                ui.maximized = !ui.maximized;
            }
            NodesUiCommand::ShowCode { node } => {
                {
                    let mut t = world.resource_mut::<NodesTools>();
                    t.code_focus = node.map(|n| [n].into());
                }
                workspace::set_canvas(world, true);
                let mut ui = world.resource_mut::<NodesUi>();
                ui.drawer_open = true;
                ui.drawer_tab = WsDrawerTab::Code;
                ui.layout_dirty_since = Some(0.0);
            }
            NodesUiCommand::ToggleCode => {
                let mut ui = world.resource_mut::<NodesUi>();
                if ui.drawer_open && ui.drawer_tab == WsDrawerTab::Code {
                    ui.drawer_open = false;
                } else {
                    ui.drawer_open = true;
                    ui.drawer_tab = WsDrawerTab::Code;
                }
                ui.layout_dirty_since = Some(0.0);
            }
            NodesUiCommand::Frame { node } => {
                workspace::set_canvas(world, true);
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
            NodesUiCommand::SetMode(m) => {
                let mut ui = world.resource_mut::<NodesUi>();
                ui.mode = m;
                ui.layout_dirty_since = Some(0.0);
            }
            NodesUiCommand::ToggleBlackboard => {
                let mut ui = world.resource_mut::<NodesUi>();
                ui.blackboard_open = !ui.blackboard_open;
                ui.layout_dirty_since = Some(0.0);
            }
            NodesUiCommand::ToggleDrawer => {
                let mut ui = world.resource_mut::<NodesUi>();
                ui.drawer_open = !ui.drawer_open;
                ui.layout_dirty_since = Some(0.0);
            }
            NodesUiCommand::DrawerTab(t) => {
                let mut ui = world.resource_mut::<NodesUi>();
                ui.drawer_open = true;
                ui.drawer_tab = t;
                ui.layout_dirty_since = Some(0.0);
            }
            NodesUiCommand::InspectorTab(t) => {
                world.resource_mut::<NodesUi>().inspector_tab = t;
            }
            NodesUiCommand::SelectProperty(p) => {
                world.resource_mut::<NodesUi>().property = p;
                if world.resource::<NodesUi>().property.is_some() {
                    // A property and a node are not selected together.
                    world.write_message(NodesPanelCommand::Select {
                        nodes: Vec::new(),
                        extend: false,
                    });
                    world.resource_mut::<NodesUi>().inspector_tab = InspectorTab::Node;
                }
            }
            NodesUiCommand::Peek(p) => {
                world.resource_mut::<NodesUi>().peeking = p;
            }
        }
    }
}

/// `Esc` closes the workspace, unless the palette or a context menu is open (it closes first: the
/// menu closes in the same frame, so one that was open a frame ago counts).
#[allow(clippy::too_many_arguments)]
fn overlay_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    nodes_ui: Res<NodesUi>,
    palettes: Query<&Palette>,
    menus: Query<(), With<crate::widgets::kit::menu::MenuRoot>>,
    mut menu_was_open: Local<bool>,
    canvases: Query<&NodeCanvas>,
    renames: Query<&crate::widgets::node_canvas::overlays::RenameBox>,
    trail: Res<trail::GraphTrail>,
    mut card_was_open: Local<bool>,
    mut out: MessageWriter<NodesUiCommand>,
) {
    let menu_open = !menus.is_empty();
    // (The replace first: `||` would skip it while a menu is open.)
    let was_open = std::mem::replace(&mut *menu_was_open, menu_open);
    // A card (the docs, the shortcuts), a rename and a subgraph's breadcrumb take the `Esc` first:
    // it closes them, or goes back to the parent, and the workspace stays (a card closes in the
    // same frame, so last frame's state counts too).
    let card_open = canvases.iter().any(|c| c.docs_shown || c.shortcuts_open)
        || renames.iter().any(|r| r.target.is_some())
        || !trail.parents.is_empty();
    let card_was = std::mem::replace(&mut *card_was_open, card_open);
    let menu_counts = menu_open || was_open || card_open || card_was;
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

/// Keeps the "compile paused" checkboxes (the page's, and any a script finds) in step.
pub(crate) fn sync_pause(
    editor: Res<GraphEditor>,
    mut pause: Query<(Entity, Has<Checked>), With<PauseCheckbox>>,
    mut commands: Commands,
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
}

pub(crate) fn build(app: &mut App) {
    use crate::widgets::node_canvas::palette::palette_keys;
    app.init_resource::<NodesUi>()
        .init_resource::<NodesTools>()
        .init_resource::<main_preview::MainPreviewState>()
        .init_resource::<trail::GraphTrail>()
        .add_message::<NodesUiCommand>()
        .add_systems(
            Update,
            (
                apply_ui_commands,
                tab_keys,
                workspace::workspace_keys.before(palette_keys),
                overlay_keys.before(palette_keys),
                workspace::sync_workspace,
                trail::enter_subgraph,
                trail::trail_keys,
                drawer::finish_pending,
                drawer::report_outcome,
                sync_pause,
            ),
        )
        // In `Update`, after the page driver: what these systems despawn and rebuild (rows with
        // color inputs among them) is gone before Feathers' `update_swatch_color` (`PostUpdate`)
        // queries its swatches. Rebuilt in `PostUpdate` beside it, a swatch the rebuild despawned
        // would still be in that query and its command would hit a despawned entity.
        .add_systems(
            Update,
            (
                graphs::update_page,
                blackboard::update,
                inspector::update,
                main_preview::update,
                main_preview::wake_on_resize.after(main_preview::update),
                drawer::update,
                inspector::focus_rename.after(inspector::update),
                workspace::persist_layout,
            )
                .after(crate::shell::pages::drive)
                .after(workspace::sync_workspace),
        );
    // (Styling writes colors and flags: in `PostUpdate`, beside the kit's own style systems.)
    app.add_systems(
        PostUpdate,
        inspector::style.before(bevy::ui::UiSystems::Prepare),
    );
    workspace::build_observers(app);
    blackboard::build_observers(app);
    inspector::build_observers(app);
    main_preview::build_observers(app);
    drawer::build_observers(app);
    graphs::build_observers(app);
}

/// The graph list's rows: the files, then the graphs open and without a file yet.
pub(crate) fn graph_paths(index: &PgraphIndex, editor: &GraphEditor) -> Vec<String> {
    let mut paths: Vec<String> = index.files.iter().map(|f| f.path.clone()).collect();
    for s in editor.sessions() {
        if !paths.contains(&s.path) {
            paths.push(s.path.clone());
        }
    }
    paths
}
