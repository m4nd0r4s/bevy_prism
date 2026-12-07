//! The workspace root (§4.6): a window left of the shell's zone with a toolbar, the blackboard,
//! the canvas and the drawer, each zone resizable by a split handle (`kit::split`), plus **Overlay**
//! mode and the **peek**.
//!
//! The root is built on first use and freed when the inspector closes. A closed workspace is
//! `Display::None` and its canvas is inactive (a closed canvas has no entities); the zones that are
//! hidden (the blackboard, the drawer) are `Display::None` too, and their content systems skip
//! them.
//!
//! **Overlay** is the inset canvas of the U6 overlay, translucent over the scene, with no blackboard
//! and no drawer. The **peek** (`\` held) hides the whole workspace so the object it feeds shows;
//! releasing restores it. (The UI of Bevy 0.20 has no group opacity, so the peek is all or nothing
//! instead of the 15% fade of §4.1: prism-az1.82.)

use std::sync::Arc;

use bevy::feathers::theme::ThemeBackgroundColor;
use bevy::input::keyboard::KeyCode;
use bevy::input_focus::InputFocus;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use prism_inspector_core::graph::{GraphEditor, GraphPreviews, NodesPanelCommand, PreviewCommand};

use super::{NodesUi, NodesUiCommand, graph_title};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::panels::InspectorUi;
use crate::shell::{STATUS_H, ShellMetrics};
use crate::theme::{Elevation, PrismTheme, TextRole, UiPrefs, box_shadow, layer, token};
use crate::widgets::kit::common::{focusable, inert, set, tid};
use crate::widgets::kit::menu::{self, MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec};
use crate::widgets::kit::split::{Axis, SplitChanged, SplitHandle, spawn_split_handle};
use crate::widgets::kit::tooltip::screen_rect;
use crate::widgets::kit::{ButtonKind, KitButton, Tooltip, spawn_button};
use crate::widgets::node_canvas::{MinimapMode, NodeCanvas, NodeCanvasIds, spawn_node_canvas};

/// The blackboard's limits and default width (min, max, default), logical px.
pub const BLACKBOARD_W: (f32, f32, f32) = (200.0, 420.0, 260.0);
/// The drawer's limits and default height, logical px.
pub const DRAWER_H: (f32, f32, f32) = (96.0, 480.0, 180.0);
/// The toolbar's height (§4.6).
pub const TOOLBAR_H: f32 = 40.0;
/// Gap between the window and the edge when it is not maximized, logical px.
pub const INSET: f32 = 36.0;

/// Workspace (the zones) or Overlay (the canvas alone, translucent over the scene).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceMode {
    /// Blackboard, canvas and drawer.
    #[default]
    Workspace,
    /// The canvas alone, inset and translucent.
    Overlay,
}

/// The tabs of the drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WsDrawerTab {
    /// The graph's problems.
    #[default]
    Problems,
    /// The generated WESL.
    Code,
    /// The undo history of the graph.
    History,
}

impl WsDrawerTab {
    /// All, in the order of the bar.
    pub const ALL: [WsDrawerTab; 3] = [Self::Problems, Self::Code, Self::History];

    /// The title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Problems => "Problems",
            Self::Code => "Code",
            Self::History => "History",
        }
    }

    /// The id in the prefs and the `TestId`s.
    pub fn id(self) -> &'static str {
        match self {
            Self::Problems => "problems",
            Self::Code => "code",
            Self::History => "history",
        }
    }

    fn from_id(s: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|t| t.id() == s)
            .unwrap_or_default()
    }
}

/// The tabs of the selection inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InspectorTab {
    /// What the selection is.
    #[default]
    Node,
    /// The graph's settings.
    Graph,
}

/// The workspace's entities.
#[derive(Clone, Copy, Debug)]
pub struct NodesOverlay {
    /// The root.
    pub root: Entity,
    /// The canvas.
    pub canvas: NodeCanvasIds,
    /// The toolbar.
    pub tools: Entity,
    /// The blackboard zone.
    pub blackboard: Entity,
    /// The blackboard's resize handle.
    pub blackboard_handle: Entity,
    /// The column that holds the canvas and the drawer.
    pub center: Entity,
    /// The drawer zone.
    pub drawer: Entity,
    /// The drawer's resize handle.
    pub drawer_handle: Entity,
    /// The drawer's content area (under its tab bar).
    pub drawer_body: Entity,
}

/// Marks the peek: the workspace is hidden while it is on.
#[derive(Component)]
pub struct WorkspacePeek;

/// What a toolbar button does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum WsAction {
    /// Save the graph.
    Save,
    /// Undo.
    Undo,
    /// Redo.
    Redo,
    /// Tidy the layout (U8).
    Tidy,
    /// The minimap's mode.
    Minimap,
    /// The thumbnails on the nodes.
    Previews,
    /// Every wire flows.
    Flow,
    /// Pause the compile.
    Pause,
    /// The view menu.
    View,
    /// The blackboard.
    Blackboard,
    /// The drawer.
    Drawer,
    /// Maximize or inset the window.
    Maximize,
    /// Close the workspace.
    Close,
}

/// The pill with the graph's kind and size: it goes when the workspace is narrow (the name keeps
/// the room).
#[derive(Component)]
pub struct KindPill;

/// A text of the toolbar that follows the graph.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TbText {
    /// The graph's name.
    Name,
    /// `Surface · 13 nodes`.
    Kind,
    /// `compiled 0.6 ms`.
    Compile,
    /// `88%`.
    Zoom,
    /// The parents of a subgraph being shown (`rock_graph ›`), a click returns to the last one.
    Parent,
}

/// A colored dot of the toolbar.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TbDot {
    /// Unsaved edits.
    Dirty,
    /// The compile's state.
    Compile,
}

/// A tab of the drawer's bar.
#[derive(Component, Clone, Copy, Debug)]
pub struct DrawerTabButton(pub WsDrawerTab);

/// The underline of a drawer tab.
#[derive(Component, Clone, Copy, Debug)]
pub struct DrawerUnderline(pub WsDrawerTab);

/// The count beside the Problems tab.
#[derive(Component)]
pub struct ProblemsBadge;

fn spawn_pill(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    text: &str,
    marker: TbText,
) -> Entity {
    // The zoom's pill has a fixed width (a zoom of 5% and of 100% must not move the buttons).
    let width = if marker == TbText::Zoom {
        Val::Px(54.0)
    } else {
        Val::Auto
    };
    let pill = c
        .spawn((
            Node {
                width,
                justify_content: JustifyContent::Center,
                height: Val::Px(22.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(9.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(11.0)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_HIGH)),
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            inert(),
            ChildOf(parent),
        ))
        .id();
    c.spawn((
        Text::new(text),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        marker,
        inert(),
        ChildOf(pill),
    ));
    pill
}

fn spawn_dot(c: &mut Commands, theme: &PrismTheme, parent: Entity, marker: TbDot) -> Entity {
    c.spawn((
        Node {
            width: Val::Px(7.0),
            height: Val::Px(7.0),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(Val::Px(4.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(theme.color(token::STATUS_WARNING)),
        marker,
        inert(),
        ChildOf(parent),
    ))
    .id()
}

fn toolbar_button(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    action: WsAction,
    id: &'static str,
    icon: Icon,
    tip: Tooltip,
) -> Entity {
    let b = spawn_button(
        c,
        theme,
        parent,
        id,
        "",
        Some(icon),
        None,
        ButtonKind::Ghost,
        crate::theme::Pillar::Graph,
    );
    // A toolbar button is 28 px: eleven of them must fit beside the breadcrumb.
    c.entity(b).try_insert((
        action,
        tip,
        Node {
            width: Val::Px(28.0),
            height: Val::Px(28.0),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(5.0)),
            ..default()
        },
    ));
    b
}

fn sep(c: &mut Commands, theme: &PrismTheme, parent: Entity) {
    c.spawn((
        Node {
            width: Val::Px(1.0),
            height: Val::Px(18.0),
            margin: UiRect::horizontal(Val::Px(4.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BackgroundColor(theme.color(token::BORDER_DEFAULT)),
        inert(),
        ChildOf(parent),
    ));
}

/// The toolbar of §4.6 and the mockup: the breadcrumb and the graph's kind and size on the left,
/// the file and the view toggles in the middle, the compile chip, the zoom and the window buttons
/// on the right. (The command palette's pill is the shell header's: not repeated here.)
fn spawn_toolbar(c: &mut Commands, theme: &PrismTheme, parent: Entity) -> Entity {
    let bar = c
        .spawn((
            Node {
                height: Val::Px(TOOLBAR_H),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::horizontal(Val::Px(10.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_BASE)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            ChildOf(parent),
            Name::new("prism_inspector: nodes toolbar"),
        ))
        .id();
    // The breadcrumb.
    let crumb = c
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                min_width: Val::Px(0.0),
                flex_shrink: 1.0,
                overflow: Overflow::clip(),
                ..default()
            },
            inert(),
            ChildOf(bar),
        ))
        .id();
    c.spawn((
        Text::new(Icon::Nodes.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::ACCENT_GRAPH)),
        inert(),
        ChildOf(crumb),
    ));
    c.spawn((
        Text::new("Nodes"),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(crumb),
    ));
    c.spawn((
        Text::new(Icon::ChevronRight.glyph().to_string()),
        theme.icon(12.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(crumb),
    ));
    c.spawn((
        Text::new(""),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        TbText::Parent,
        Pickable::default(),
        tid("nodes.tb.parent"),
        ChildOf(crumb),
    ))
    .observe(super::trail::on_parent_click);
    c.spawn((
        Text::new(""),
        theme.text(TextRole::SmallStrong),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        TbText::Name,
        inert(),
        ChildOf(crumb),
    ));
    spawn_dot(c, theme, crumb, TbDot::Dirty);
    let kind = spawn_pill(c, theme, bar, "", TbText::Kind);
    c.entity(kind).try_insert(KindPill);
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(bar),
    ));
    // File and view.
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Save,
        "nodes.tb.save",
        Icon::Save,
        Tooltip::new("Save")
            .body("Writes the graph's file.")
            .kbd("⌘S"),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Undo,
        "nodes.tb.undo",
        Icon::Undo,
        Tooltip::new("Undo").kbd("⌘Z"),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Redo,
        "nodes.tb.redo",
        Icon::Redo,
        Tooltip::new("Redo").kbd("⇧⌘Z"),
    );
    sep(c, theme, bar);
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Tidy,
        "nodes.tb.tidy",
        Icon::Reroute,
        Tooltip::new("Tidy")
            .body("Lays the graph out in columns, sources at the left. With two or more nodes selected, only those.")
            .kbd("\u{21e7}T"),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Minimap,
        "nodes.tb.minimap",
        Icon::Minimap,
        Tooltip::new("Minimap")
            .body("Automatic, always, never.")
            .kbd("Ctrl+M"),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Previews,
        "nodes.tb.previews",
        Icon::Eye,
        Tooltip::new("Previews").body("The thumbnails on the nodes."),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Flow,
        "nodes.tb.flow",
        Icon::Activity,
        Tooltip::new("Show data flow")
            .body("Every wire flows, not only those that change in time."),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::View,
        "nodes.tb.view",
        Icon::Layers,
        Tooltip::new("View").body("Workspace or overlay; the blackboard and the drawer."),
    );
    sep(c, theme, bar);
    // Compile.
    let chip = c
        .spawn((
            Node {
                height: Val::Px(22.0),
                // A fixed width: the text changes ("compiled 0.6 ms", "applying…") and the
                // buttons beside it must not move under the pointer.
                width: Val::Px(158.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(9.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(11.0)),
                flex_shrink: 0.0,
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(token::STATUS_SUCCESS_DIM)),
            BorderColor::all(theme.color_a(token::STATUS_SUCCESS, 0.25)),
            CompileChip,
            Tooltip::new("Compile")
                .body("What the generated shader costs to build, and whether it is applying."),
            focusable(),
            tid("nodes.tb.compile"),
            ChildOf(bar),
        ))
        .id();
    spawn_dot(c, theme, chip, TbDot::Compile);
    c.spawn((
        Text::new(""),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::STATUS_SUCCESS)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        TbText::Compile,
        inert(),
        ChildOf(chip),
    ));
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Pause,
        "nodes.tb.pause",
        Icon::Pause,
        Tooltip::new("Pause compile").body("Edits wait until you resume."),
    );
    sep(c, theme, bar);
    spawn_pill(c, theme, bar, "100%", TbText::Zoom);
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Maximize,
        "nodes.tb.maximize",
        Icon::Maximize,
        Tooltip::new("Maximize").body("The whole window, or inset over the scene."),
    );
    toolbar_button(
        c,
        theme,
        bar,
        WsAction::Close,
        "nodes.tb.close",
        Icon::Close,
        Tooltip::new("Close").body("Back to the scene.").kbd("Esc"),
    );
    bar
}

/// The compile chip.
#[derive(Component)]
pub struct CompileChip;

/// The tab bar of the drawer; returns the content area under it.
fn spawn_drawer(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    zone: Entity,
) -> (Entity, Entity) {
    c.entity(zone).insert((
        Node {
            height: Val::Px(DRAWER_H.2),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            overflow: Overflow::hidden(),
            border: UiRect::top(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(theme.color(token::SURFACE_BASE)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        tid("nodes.drawer"),
        ChildOf(parent),
        Name::new("prism_inspector: nodes drawer"),
    ));
    let bar = c
        .spawn((
            Node {
                height: Val::Px(30.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Stretch,
                padding: UiRect::horizontal(Val::Px(10.0)),
                column_gap: Val::Px(4.0),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(zone),
        ))
        .id();
    for t in WsDrawerTab::ALL {
        let b = c
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    padding: UiRect::horizontal(Val::Px(10.0)),
                    ..default()
                },
                DrawerTabButton(t),
                focusable(),
                bevy::picking::cursor::EntityCursor::System(
                    bevy::window::SystemCursorIcon::Pointer,
                ),
                tid(format!("nodes.drawer.tab.{}", t.id())),
                ChildOf(bar),
            ))
            .id();
        let icon = match t {
            WsDrawerTab::Problems => Icon::Warning,
            WsDrawerTab::Code => Icon::Code,
            WsDrawerTab::History => Icon::History,
        };
        c.spawn((
            Text::new(icon.glyph().to_string()),
            theme.icon(14.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            ChildOf(b),
        ));
        c.spawn((
            Text::new(t.title()),
            theme.text(TextRole::SmallStrong),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            ChildOf(b),
        ));
        if t == WsDrawerTab::Problems {
            c.spawn((
                Node {
                    min_width: Val::Px(16.0),
                    height: Val::Px(16.0),
                    padding: UiRect::horizontal(Val::Px(4.0)),
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(theme.color(token::STATUS_ERROR_DIM)),
                ProblemsBadge,
                inert(),
                ChildOf(b),
            ))
            .with_child((
                Text::new("0"),
                theme.text(TextRole::Caption),
                TextColor(theme.color(token::STATUS_ERROR)),
                inert(),
            ));
        }
        c.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(8.0),
                right: Val::Px(8.0),
                bottom: Val::Px(-1.0),
                height: Val::Px(2.0),
                ..default()
            },
            BackgroundColor(Color::NONE),
            DrawerUnderline(t),
            inert(),
            ChildOf(b),
        ));
    }
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(bar),
    ));
    let close = toolbar_button_in(
        c,
        theme,
        bar,
        WsAction::Drawer,
        "nodes.drawer.close",
        Icon::ChevronDown,
        Tooltip::new("Hide the drawer").kbd("⌘J"),
    );
    let _ = close;
    let body = c
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::hidden(),
                ..default()
            },
            tid("nodes.drawer.body"),
            ChildOf(zone),
            Name::new("drawer body"),
        ))
        .id();
    (zone, body)
}

fn toolbar_button_in(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    action: WsAction,
    id: &'static str,
    icon: Icon,
    tip: Tooltip,
) -> Entity {
    let b = toolbar_button(c, theme, parent, action, id, icon, tip);
    // A bar button is smaller than a toolbar's.
    c.entity(b).try_insert(Node {
        width: Val::Px(26.0),
        height: Val::Px(24.0),
        align_self: AlignSelf::Center,
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        flex_shrink: 0.0,
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(5.0)),
        ..default()
    });
    b
}

/// Builds the workspace on first use.
pub(crate) fn build_workspace(world: &mut World) {
    let theme = world.resource::<PrismTheme>().clone();
    let (w, h, open, tab, mode) = {
        let ui = world.resource::<NodesUi>();
        (
            ui.blackboard_w,
            ui.drawer_h,
            ui.drawer_open,
            ui.drawer_tab,
            ui.mode,
        )
    };
    let _ = (open, tab, mode);
    let mut q = bevy::ecs::world::CommandQueue::default();
    let overlay = {
        let mut c = Commands::new(&mut q, world);
        let mut shadow = BoxShadow::default();
        if let Some(s) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
            shadow = s;
        }
        let root = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    display: Display::None,
                    flex_direction: FlexDirection::Column,
                    border: UiRect::all(Val::Px(1.0)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                ThemeBackgroundColor(token::SURFACE_CANVAS),
                BorderColor::all(theme.color(token::OVERLAY_BORDER)),
                shadow,
                // Below the zone (1000): its column stays visible.
                GlobalZIndex(layer::NODES_OVERLAY),
                tid("nodes.workspace"),
                Name::new("prism_inspector: nodes workspace"),
            ))
            .id();
        let tools = spawn_toolbar(&mut c, &theme, root);
        let body = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    ..default()
                },
                ChildOf(root),
                Name::new("workspace body"),
            ))
            .id();
        let blackboard = c
            .spawn((
                Node {
                    width: Val::Px(w),
                    flex_shrink: 0.0,
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::hidden(),
                    border: UiRect::right(Val::Px(1.0)),
                    ..default()
                },
                BackgroundColor(theme.color(token::SURFACE_BASE)),
                BorderColor::all(theme.color(token::BORDER_DEFAULT)),
                tid("nodes.blackboard"),
                ChildOf(body),
                Name::new("prism_inspector: blackboard"),
            ))
            .id();
        let blackboard_handle = spawn_split_handle(
            &mut c,
            &theme,
            body,
            "nodes.blackboard.handle",
            SplitHandle {
                zone: blackboard,
                axis: Axis::Horizontal,
                min: BLACKBOARD_W.0,
                max: BLACKBOARD_W.1,
                default: BLACKBOARD_W.2,
                grow: 1.0,
            },
        );
        let center = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                ChildOf(body),
                Name::new("workspace center"),
            ))
            .id();
        let canvas = spawn_node_canvas(&mut c, &theme, center);
        // The drawer: its zone is the one with the height; its handle is the zone's near edge, so
        // it is spawned before the zone (it sits between the canvas and the drawer).
        let drawer = c.spawn_empty().id();
        let drawer_handle = spawn_split_handle(
            &mut c,
            &theme,
            center,
            "nodes.drawer.handle",
            SplitHandle {
                zone: drawer,
                axis: Axis::Vertical,
                min: DRAWER_H.0,
                max: DRAWER_H.1,
                default: DRAWER_H.2,
                grow: -1.0,
            },
        );
        let (_, drawer_body) = spawn_drawer(&mut c, &theme, center, drawer);
        c.entity(drawer).try_insert(Node {
            height: Val::Px(h),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            overflow: Overflow::hidden(),
            border: UiRect::top(Val::Px(1.0)),
            ..default()
        });
        NodesOverlay {
            root,
            canvas,
            tools,
            blackboard,
            blackboard_handle,
            center,
            drawer,
            drawer_handle,
            drawer_body,
        }
    };
    q.apply(world);
    world.resource_mut::<NodesUi>().overlay = Some(overlay);
}

/// Opens or closes the workspace (builds it on first use).
pub(crate) fn set_canvas(world: &mut World, open: bool) {
    if open && world.resource::<NodesUi>().overlay.is_none() {
        build_workspace(world);
    }
    world.resource_mut::<NodesUi>().canvas_open = open;
}

/// Despawns the workspace and its canvas (closing the inspector frees them; they are built again
/// when the workspace is next shown).
pub fn free_overlay(world: &mut World) {
    let overlay = world.resource_mut::<NodesUi>().overlay.take();
    if let Some(o) = overlay
        && let Ok(e) = world.get_entity_mut(o.root)
    {
        e.despawn();
    }
}

/// The prefs' words for the zones, read when the workspace first shows.
pub(crate) fn load_prefs(ui: &mut NodesUi, prefs: &UiPrefs) {
    ui.blackboard_w = prefs
        .graph_blackboard_w
        .clamp(BLACKBOARD_W.0, BLACKBOARD_W.1);
    ui.blackboard_open = prefs.graph_blackboard_open;
    ui.drawer_h = prefs.graph_drawer_h.clamp(DRAWER_H.0, DRAWER_H.1);
    ui.drawer_open = prefs.graph_drawer_open;
    ui.drawer_tab = WsDrawerTab::from_id(&prefs.graph_drawer_tab);
    ui.mode = if prefs.graph_overlay_mode {
        WorkspaceMode::Overlay
    } else {
        WorkspaceMode::Workspace
    };
}

/// Writes the zones to the prefs 300 ms after the last change (a drag is not a write per frame).
pub(crate) fn persist_layout(
    time: Res<Time<Real>>,
    mut ui: ResMut<NodesUi>,
    prefs: Option<ResMut<UiPrefs>>,
) {
    let Some(mut prefs) = prefs else { return };
    let Some(since) = ui.layout_dirty_since else {
        return;
    };
    let now = time.elapsed_secs();
    // `0.0` stands for "just now" (a command set it without the clock).
    if since == 0.0 {
        ui.layout_dirty_since = Some(now);
        return;
    }
    if now - since < 0.3 {
        return;
    }
    ui.layout_dirty_since = None;
    let want = (
        ui.blackboard_w,
        ui.blackboard_open,
        ui.drawer_h,
        ui.drawer_open,
        ui.drawer_tab.id().to_string(),
        ui.mode == WorkspaceMode::Overlay,
    );
    let have = (
        prefs.graph_blackboard_w,
        prefs.graph_blackboard_open,
        prefs.graph_drawer_h,
        prefs.graph_drawer_open,
        prefs.graph_drawer_tab.clone(),
        prefs.graph_overlay_mode,
    );
    if want != have {
        prefs.graph_blackboard_w = want.0;
        prefs.graph_blackboard_open = want.1;
        prefs.graph_drawer_h = want.2;
        prefs.graph_drawer_open = want.3;
        prefs.graph_drawer_tab = want.4;
        prefs.graph_overlay_mode = want.5;
    }
}

/// `\` held is the peek; `Shift+1` and `Shift+3`... toggle the zones (`Shift+1` the blackboard,
/// `Cmd+J` the drawer), while the workspace is open and no text is being edited.
pub(crate) fn workspace_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    nodes_ui: Res<NodesUi>,
    focus: Option<Res<InputFocus>>,
    editing: Query<(), With<EditableText>>,
    mut out: MessageWriter<NodesUiCommand>,
) {
    let Some(keys) = keys else { return };
    let typing = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|e| editing.contains(e));
    if keys.just_released(KeyCode::Backslash) && nodes_ui.peeking {
        out.write(NodesUiCommand::Peek(false));
    }
    if !nodes_ui.canvas_open || typing {
        // The peek ends with the workspace.
        if nodes_ui.peeking && !keys.pressed(KeyCode::Backslash) {
            out.write(NodesUiCommand::Peek(false));
        }
        return;
    }
    if keys.just_pressed(KeyCode::Backslash) {
        out.write(NodesUiCommand::Peek(true));
    }
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    let cmd = keys.pressed(KeyCode::SuperLeft)
        || keys.pressed(KeyCode::SuperRight)
        || keys.pressed(KeyCode::ControlLeft)
        || keys.pressed(KeyCode::ControlRight);
    if shift && !cmd && keys.just_pressed(KeyCode::Digit1) {
        out.write(NodesUiCommand::ToggleBlackboard);
    }
    if cmd && !shift && keys.just_pressed(KeyCode::KeyJ) {
        out.write(NodesUiCommand::ToggleDrawer);
    }
}

/// The state of the compile, for the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompileTone {
    Idle,
    Ok,
    Busy,
    Paused,
    Error,
}

impl CompileTone {
    /// `(ink, fill, border)`.
    fn colors(self, theme: &PrismTheme) -> (Color, Color, Color) {
        match self {
            CompileTone::Idle | CompileTone::Paused => (
                theme.color(token::TEXT_SECONDARY),
                theme.color(token::SURFACE_HIGH),
                theme.color(token::BORDER_SUBTLE),
            ),
            CompileTone::Ok => (
                theme.color(token::STATUS_SUCCESS),
                theme.color(token::STATUS_SUCCESS_DIM),
                theme.color_a(token::STATUS_SUCCESS, 0.25),
            ),
            CompileTone::Busy => (
                theme.color(token::STATUS_WARNING),
                theme.color(token::STATUS_WARNING_DIM),
                theme.color_a(token::STATUS_WARNING, 0.3),
            ),
            CompileTone::Error => (
                theme.color(token::STATUS_ERROR),
                theme.color(token::STATUS_ERROR_DIM),
                theme.color_a(token::STATUS_ERROR, 0.3),
            ),
        }
    }
}

fn describe_compile(editor: &GraphEditor) -> (String, CompileTone) {
    let Some(s) = editor.current() else {
        return (String::new(), CompileTone::Idle);
    };
    if editor.paused {
        let n = s.has_pending() as usize;
        return (
            if n > 0 {
                "paused (changes waiting)".to_string()
            } else {
                "paused".to_string()
            },
            CompileTone::Paused,
        );
    }
    if s.has_pending() {
        return ("applying…".to_string(), CompileTone::Busy);
    }
    if s.diagnostics.iter().any(|d| d.is_error()) {
        return ("has errors".to_string(), CompileTone::Error);
    }
    (format!("compiled {:.1} ms", s.compile_ms), CompileTone::Ok)
}

/// The toolbar's and the drawer bar's queries (a system takes at most 16 parameters).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct ToolbarViews<'w, 's> {
    texts: Query<'w, 's, (&'static TbText, &'static mut Text)>,
    dots:
        Query<'w, 's, (Entity, &'static TbDot, &'static mut BackgroundColor), Without<CompileChip>>,
    chips:
        Query<'w, 's, (&'static mut BackgroundColor, &'static mut BorderColor), With<CompileChip>>,
    buttons: Query<'w, 's, (&'static WsAction, &'static mut KitButton)>,
    tab_ink: Query<
        'w,
        's,
        (
            &'static DrawerTabButton,
            &'static Hovered,
            &'static Children,
        ),
    >,
    underlines: Query<
        'w,
        's,
        (&'static DrawerUnderline, &'static mut BackgroundColor),
        (Without<CompileChip>, Without<TbDot>),
    >,
    inks: Query<'w, 's, &'static mut TextColor>,
}

/// Places the workspace, turns its canvas on and off, and keeps the toolbar's texts and toggles in
/// step with the model.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_workspace(
    ui: Res<InspectorUi>,
    mut nodes_ui: ResMut<NodesUi>,
    editor: Res<GraphEditor>,
    previews: Res<GraphPreviews>,
    metrics: Res<ShellMetrics>,
    theme: Res<PrismTheme>,
    prefs: Option<Res<UiPrefs>>,
    trail: Res<super::trail::GraphTrail>,
    mut nodes: Query<&mut Node>,
    mut vis: Query<&mut Visibility>,
    mut canvases: Query<&mut NodeCanvas>,
    mut views: ToolbarViews,
    computed: Query<&ComputedNode>,
    pills: Query<Entity, With<KindPill>>,
    mut commands: Commands,
    mut loaded: Local<bool>,
) {
    let ToolbarViews {
        texts,
        dots,
        chips,
        buttons,
        tab_ink,
        underlines,
        inks,
    } = &mut views;
    let Some(o) = nodes_ui.overlay else {
        // The workspace was open when the inspector closed (it is freed with it): it comes back
        // when the inspector opens again.
        if nodes_ui.canvas_open && ui.open && ui.ui.is_some() {
            commands.queue(|w: &mut World| {
                if w.resource::<NodesUi>().overlay.is_none() {
                    build_workspace(w);
                }
            });
        }
        return;
    };
    if !*loaded {
        *loaded = true;
        if let Some(p) = prefs.as_deref() {
            let ui = &mut *nodes_ui;
            load_prefs(ui, p);
        }
    }
    let show = nodes_ui.canvas_open && ui.open;
    let overlay_mode = nodes_ui.mode == WorkspaceMode::Overlay;
    if let Ok(mut n) = nodes.get_mut(o.root) {
        // The zone's real width: the workspace fills what is left of it (and of the status bar).
        let zone = metrics.zone_width.max(0.0);
        let inset = if nodes_ui.maximized && !overlay_mode {
            0.0
        } else {
            INSET
        };
        let right = if inset == 0.0 {
            zone
        } else {
            zone + INSET * 0.5
        };
        let want = if show { Display::Flex } else { Display::None };
        set(&mut n.display, want);
        set(&mut n.left, Val::Px(inset));
        set(&mut n.top, Val::Px(inset));
        set(&mut n.bottom, Val::Px(inset + STATUS_H));
        set(&mut n.right, Val::Px(right));
        set(
            &mut n.border_radius,
            BorderRadius::all(Val::Px(if inset == 0.0 { 0.0 } else { 8.0 })),
        );
    }
    // The kind pill gives way to the name when the workspace is narrow.
    let width = computed
        .get(o.root)
        .map_or(f32::MAX, |c| c.size().x * c.inverse_scale_factor());
    for e in &pills {
        if let Ok(mut n) = nodes.get_mut(e) {
            set(
                &mut n.display,
                if width < 1000.0 {
                    Display::None
                } else {
                    Display::Flex
                },
            );
        }
    }
    // The peek: everything is hidden, the scene shows (the zone beside it stays).
    if let Ok(mut v) = vis.get_mut(o.root) {
        set(
            &mut *v,
            if nodes_ui.peeking {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            },
        );
    }
    // The zones.
    let (bb, dr) = (
        nodes_ui.blackboard_open && !overlay_mode,
        nodes_ui.drawer_open && !overlay_mode,
    );
    for (e, on) in [
        (o.blackboard, bb),
        (o.blackboard_handle, bb),
        (o.drawer, dr),
        (o.drawer_handle, dr),
    ] {
        if let Ok(mut n) = nodes.get_mut(e) {
            set(
                &mut n.display,
                if on { Display::Flex } else { Display::None },
            );
        }
    }
    if let Ok(mut n) = nodes.get_mut(o.blackboard) {
        set(&mut n.width, Val::Px(nodes_ui.blackboard_w));
    }
    if let Ok(mut n) = nodes.get_mut(o.drawer) {
        set(&mut n.height, Val::Px(nodes_ui.drawer_h));
    }
    // The toolbar is not part of the overlay mode's canvas-only look, but stays (it is the way
    // back to the workspace).
    if let Ok(mut c) = canvases.get_mut(o.canvas.viewport) {
        set(&mut c.active, show);
    }
    // The canvas's own tint: translucent in overlay mode.
    // (The workspace's background is a theme token; overlay mode is the inset window with the
    // scene showing through the margin and the shadow.)
    let (title, st, zoom) = match editor.current() {
        Some(s) => {
            let kind = s.graph.kind.name().to_string();
            let nodes_n = s.graph.nodes.len();
            let zoom = canvases
                .get(o.canvas.viewport)
                .map_or(100.0, |c| c.zoom * 100.0);
            (
                graph_title(&s.graph, &s.path),
                format!(
                    "{kind} · {nodes_n} node{}",
                    if nodes_n == 1 { "" } else { "s" }
                ),
                format!("{zoom:.0}%"),
            )
        }
        None => ("no graph open".into(), String::new(), "100%".into()),
    };
    let (compile_text, tone) = describe_compile(&editor);
    let parent_text = trail.text(|p| {
        editor.session(p).map_or_else(
            || prism_nodes::default_name(p),
            |s| super::graph_title(&s.graph, p),
        )
    });
    for (t, mut text) in texts.iter_mut() {
        let want = match t {
            TbText::Name => &title,
            TbText::Kind => &st,
            TbText::Compile => &compile_text,
            TbText::Zoom => &zoom,
            TbText::Parent => &parent_text,
        };
        if text.0 != *want {
            text.0.clone_from(want);
        }
    }
    let dirty = editor.current().is_some_and(|s| s.dirty());
    let (tone_ink, tone_fill, tone_border) = tone.colors(&theme);
    for (e, d, mut bg) in dots.iter_mut() {
        let Ok(mut n) = nodes.get_mut(e) else {
            continue;
        };
        match d {
            TbDot::Dirty => {
                set(
                    &mut n.display,
                    if dirty { Display::Flex } else { Display::None },
                );
            }
            TbDot::Compile => {
                set(&mut n.display, Display::Flex);
                set(&mut bg.0, tone_ink);
            }
        }
    }
    for (mut bg, mut border) in chips.iter_mut() {
        set(&mut bg.0, tone_fill);
        set(&mut *border, BorderColor::all(tone_border));
    }
    // Toggles: on is a raised button, off is a ghost.
    let minimap = canvases
        .get(o.canvas.viewport)
        .map_or(MinimapMode::Auto, |c| c.minimap.mode);
    let flow = canvases.get(o.canvas.viewport).is_ok_and(|c| c.flow_all);
    let (can_undo, can_redo) = editor.current().map_or((false, false), |s| {
        let (u, r) = s.depth();
        (u > 0, r > 0)
    });
    for (a, mut b) in buttons.iter_mut() {
        let on = match a {
            WsAction::Minimap => minimap != MinimapMode::Never,
            WsAction::Previews => previews.enabled,
            WsAction::Flow => flow,
            WsAction::Pause => editor.paused,
            WsAction::Maximize => nodes_ui.maximized,
            WsAction::View => overlay_mode,
            _ => false,
        };
        let kind = match a {
            WsAction::Minimap
            | WsAction::Previews
            | WsAction::Flow
            | WsAction::Pause
            | WsAction::Maximize
            | WsAction::View => {
                if on {
                    ButtonKind::Secondary
                } else {
                    ButtonKind::Ghost
                }
            }
            _ => ButtonKind::Ghost,
        };
        set(&mut b.kind, kind);
        let _ = (can_undo, can_redo);
    }
    // The drawer's tabs.
    for (b, hovered, kids) in tab_ink.iter() {
        let active = b.0 == nodes_ui.drawer_tab;
        for k in kids.iter() {
            if let Ok(mut c) = inks.get_mut(k) {
                set(
                    &mut c.0,
                    theme.color(if active {
                        token::TEXT_PRIMARY
                    } else if hovered.get() {
                        token::TEXT_SECONDARY
                    } else {
                        token::TEXT_TERTIARY
                    }),
                );
            }
        }
    }
    for (u, mut bg) in underlines.iter_mut() {
        set(
            &mut bg.0,
            if u.0 == nodes_ui.drawer_tab {
                theme.color(token::ACCENT_GRAPH)
            } else {
                Color::NONE
            },
        );
    }
}

// ---- observers ---------------------------------------------------------------------------------

/// A toolbar button was activated.
#[allow(clippy::too_many_arguments)]
fn on_action(
    ev: On<Activate>,
    actions: Query<&WsAction>,
    editor: Res<GraphEditor>,
    previews: Res<GraphPreviews>,
    mut canvases: Query<&mut NodeCanvas>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
    mut pv: MessageWriter<PreviewCommand>,
    mut commands: Commands,
) {
    let Ok(a) = actions.get(ev.entity) else {
        return;
    };
    match a {
        WsAction::Save => {
            out.write(NodesPanelCommand::Save);
        }
        WsAction::Undo => {
            out.write(NodesPanelCommand::Undo);
        }
        WsAction::Redo => {
            out.write(NodesPanelCommand::Redo);
        }
        WsAction::Tidy => {
            // The whole graph, or the selection when it holds two nodes or more.
            let only = editor
                .current()
                .is_some_and(|s| s.selection.nodes.len() >= 2);
            for mut c in &mut canvases {
                if c.active {
                    c.tidy_request = Some(only);
                }
            }
        }
        WsAction::Minimap => {
            for mut c in &mut canvases {
                if c.active {
                    c.minimap.mode = c.minimap.mode.next();
                }
            }
        }
        WsAction::Previews => {
            pv.write(PreviewCommand::SetEnabled(!previews.enabled));
        }
        WsAction::Flow => {
            for mut c in &mut canvases {
                if c.active {
                    c.flow_all = !c.flow_all;
                }
            }
        }
        WsAction::Pause => {
            out.write(NodesPanelCommand::SetPaused {
                paused: !editor.paused,
            });
        }
        WsAction::View => {
            let e = ev.entity;
            commands.queue(move |w: &mut World| open_view_menu(w, e));
        }
        WsAction::Blackboard => {
            ui.write(NodesUiCommand::ToggleBlackboard);
        }
        WsAction::Drawer => {
            ui.write(NodesUiCommand::ToggleDrawer);
        }
        WsAction::Maximize => {
            ui.write(NodesUiCommand::ToggleMaximize);
        }
        WsAction::Close => {
            ui.write(NodesUiCommand::CloseCanvas);
        }
    }
}

fn open_view_menu(world: &mut World, button: Entity) {
    let (mode, bb, dr) = {
        let u = world.resource::<NodesUi>();
        (u.mode, u.blackboard_open, u.drawer_open)
    };
    let flow = world
        .resource::<NodesUi>()
        .overlay
        .and_then(|o| {
            world
                .get::<NodeCanvas>(o.canvas.viewport)
                .map(|c| c.flow_all)
        })
        .unwrap_or(false);
    let items: Vec<MenuItem> = vec![
        MenuEntry::new("mode.workspace", "Workspace")
            .icon(Icon::PanelLeft)
            .checked(mode == WorkspaceMode::Workspace)
            .into(),
        MenuEntry::new("mode.overlay", "Overlay over the scene")
            .icon(Icon::Layers)
            .checked(mode == WorkspaceMode::Overlay)
            .into(),
        MenuItem::Separator,
        MenuEntry::new("blackboard", "Blackboard")
            .icon(Icon::PanelLeft)
            .shortcut("⇧1")
            .checked(bb)
            .into(),
        MenuEntry::new("drawer", "Drawer")
            .icon(Icon::PanelBottom)
            .shortcut("⌘J")
            .checked(dr)
            .into(),
        MenuEntry::new("flow", "Show data flow")
            .icon(Icon::Activity)
            .checked(flow)
            .into(),
    ];
    let rect = {
        let (Some(c), Some(t)) = (
            world.get::<ComputedNode>(button),
            world.get::<UiGlobalTransform>(button),
        ) else {
            return;
        };
        screen_rect(c, t)
    };
    menu::open_menu(
        world,
        button,
        MenuSpec {
            items: Arc::new(items),
            search: false,
        },
        MenuOrigin::Below(rect),
        None,
    );
}

fn on_view_menu(
    ev: On<MenuChosen>,
    actions: Query<&WsAction>,
    mut canvases: Query<&mut NodeCanvas>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if !actions.get(ev.entity).is_ok_and(|a| *a == WsAction::View) {
        return;
    }
    match ev.id.as_ref() {
        "mode.workspace" => {
            ui.write(NodesUiCommand::SetMode(WorkspaceMode::Workspace));
        }
        "mode.overlay" => {
            ui.write(NodesUiCommand::SetMode(WorkspaceMode::Overlay));
        }
        "blackboard" => {
            ui.write(NodesUiCommand::ToggleBlackboard);
        }
        "drawer" => {
            ui.write(NodesUiCommand::ToggleDrawer);
        }
        "flow" => {
            for mut c in &mut canvases {
                if c.active {
                    c.flow_all = !c.flow_all;
                }
            }
        }
        _ => {}
    }
}

/// A click on a drawer tab.
fn on_tab_click(
    ev: On<PointerClick>,
    tabs: Query<&DrawerTabButton>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if ev.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    if let Ok(t) = tabs.get(ev.entity) {
        ui.write(NodesUiCommand::DrawerTab(t.0));
    }
}

/// A zone was resized.
fn on_split(ev: On<SplitChanged>, mut ui: ResMut<NodesUi>, time: Res<Time<Real>>) {
    let Some(o) = ui.overlay else { return };
    if ev.entity == o.blackboard_handle {
        ui.blackboard_w = ev.size;
    } else if ev.entity == o.drawer_handle {
        ui.drawer_h = ev.size;
    } else {
        return;
    }
    ui.layout_dirty_since = Some(time.elapsed_secs().max(0.001));
}

pub(crate) fn build_observers(app: &mut App) {
    app.add_observer(on_action)
        .add_observer(on_view_menu)
        .add_observer(on_tab_click)
        .add_observer(on_split);
}
