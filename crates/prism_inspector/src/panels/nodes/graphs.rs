//! The **Graphs** list of the Nodes tab (§4.6 "Opening"): an `ItemList` like Materials' (a filter
//! field, kind chips, a row per `.pgraph` with its file, its kind and a dot for unsaved edits), and
//! under it the card of the open graph with the buttons that used to be the tab's nine.
//!
//! A click opens the graph in the editor; a double click or `Enter` opens its workspace. While the
//! workspace is open the tab shows the main preview over the selection inspector instead
//! ([`super::main_preview`], [`super::inspector`]), and the list and the card are hidden.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use prism_inspector_core::graph::{
    GraphEditor, NodesPanelCommand, PgraphIndex, RescanPgraph, Session,
};

use super::{NodesUi, NodesUiCommand, graph_paths, graph_title};
use crate::fonts::Icon;
use crate::panels::{InspectorUi, Panel};
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::inert;
use crate::widgets::kit::{
    ButtonKind, ChipTone, ItemChip, ItemList, ItemRow, spawn_button, spawn_chip,
};

const TAG_SURFACE: u32 = 1;
const TAG_LIGHT: u32 = 2;
const TAG_SUBGRAPH: u32 = 4;
const TAG_OTHER: u32 = 8;
const TAG_MODIFIED: u32 = 16;

/// The chips of the list: All, Surface, Light, Subgraph, Modified.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "surface",
            label: "Surface",
            tag: Some(TAG_SURFACE),
        },
        ItemChip {
            id: "light",
            label: "Light",
            tag: Some(TAG_LIGHT),
        },
        ItemChip {
            id: "subgraph",
            label: "Subgraph",
            tag: Some(TAG_SUBGRAPH),
        },
        ItemChip {
            id: "modified",
            label: "Modified",
            tag: Some(TAG_MODIFIED),
        },
    ]
}

/// The containers the page is made of, on the details entity.
#[derive(Component, Clone, Copy, Debug)]
pub struct NodesPage {
    /// The graph card (shown while the workspace is closed).
    pub card: Entity,
    /// The main preview and the selection inspector (shown while the workspace is open).
    pub side: Entity,
}

/// What a button of the card does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAction {
    /// Opens the workspace.
    Open,
    /// Saves.
    Save,
    /// Save as.
    SaveAs,
    /// A new graph.
    New,
    /// Rescan the files.
    Rescan,
}

/// The status line of the card.
#[derive(Component)]
pub struct CardStatus;

/// What the card was last built for.
#[derive(Default)]
pub(crate) struct Built {
    path: Option<String>,
    kind: String,
    epoch: u32,
}

/// Builds the containers (once, with the page).
pub(crate) fn attach(world: &mut World) {
    let Some(detail) = world.resource::<InspectorUi>().details(Panel::Nodes) else {
        return;
    };
    let mut q = bevy::ecs::world::CommandQueue::default();
    {
        let mut c = Commands::new(&mut q, world);
        let card = c
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                    width: Val::Percent(100.0),
                    ..default()
                },
                ChildOf(detail),
                Name::new("prism_inspector: graph card"),
            ))
            .id();
        let side = c
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(100.0),
                    display: Display::None,
                    ..default()
                },
                ChildOf(detail),
                Name::new("prism_inspector: workspace side"),
            ))
            .id();
        c.entity(detail).insert(NodesPage { card, side });
    }
    q.apply(world);
}

fn kind_tags(kind: &str, dirty: bool) -> u32 {
    (match kind {
        "Surface" => TAG_SURFACE,
        "Light" => TAG_LIGHT,
        "Subgraph" => TAG_SUBGRAPH,
        _ => TAG_OTHER,
    }) | if dirty { TAG_MODIFIED } else { 0 }
}

fn status_line(s: &Session, error: Option<&str>) -> String {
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
    match (s.diagnostics.iter().find(|d| d.is_error()), error) {
        (Some(d), _) => format!("{head}\nerror: {}", d.message),
        (None, Some(e)) => format!("{head}\n{e}"),
        (None, None) => format!("{head} · no errors"),
    }
}

fn spawn_card(c: &mut Commands, theme: &PrismTheme, card: Entity, s: &Session, status: &str) {
    let title = c
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    c.spawn((
        Text::new(graph_title(&s.graph, &s.path)),
        theme.text(TextRole::Title),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        inert(),
        ChildOf(title),
    ));
    spawn_chip(
        c,
        theme,
        title,
        s.graph.kind.name(),
        ChipTone::Neutral,
        None,
    );
    if s.dirty() {
        spawn_chip(c, theme, title, "unsaved", ChipTone::Warn, None);
    }
    c.spawn((
        Text::new(s.path.clone()),
        theme.text(TextRole::MonoSmall),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(card),
    ));
    c.spawn((
        Text::new(status),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
        Node {
            width: Val::Percent(100.0),
            ..default()
        },
        CardStatus,
        inert(),
        ChildOf(card),
    ));
    let row = c
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    for (action, id, label, icon, kind, kbd) in [
        (
            CardAction::Open,
            "nodes.card.open",
            "Open workspace",
            Some(Icon::Nodes),
            ButtonKind::Primary,
            Some("Enter"),
        ),
        (
            CardAction::Save,
            "nodes.card.save",
            "Save",
            Some(Icon::Save),
            ButtonKind::Secondary,
            Some("⌘S"),
        ),
        (
            CardAction::SaveAs,
            "nodes.card.save_as",
            "Save as…",
            None,
            ButtonKind::Secondary,
            None,
        ),
        (
            CardAction::New,
            "nodes.card.new",
            "New graph…",
            Some(Icon::Plus),
            ButtonKind::Secondary,
            None,
        ),
        (
            CardAction::Rescan,
            "nodes.card.rescan",
            "Rescan files",
            Some(Icon::Refresh),
            ButtonKind::Ghost,
            None,
        ),
    ] {
        let b = spawn_button(c, theme, row, id, label, icon, kbd, kind, Pillar::Graph);
        c.entity(b).try_insert(action);
    }
}

/// Fills the list, shows the card or the workspace's side, and keeps the card's status line.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_page(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    mut nodes_ui: ResMut<NodesUi>,
    editor: Res<GraphEditor>,
    index: Res<PgraphIndex>,
    theme: Res<PrismTheme>,
    pages: Query<&NodesPage>,
    children: Query<&Children>,
    mut lists: Query<&mut ItemList>,
    mut nodes: Query<&mut Node>,
    mut statuses: Query<&mut Text, With<CardStatus>>,
    mut built: Local<Built>,
    mut quick: Local<(u64, u64, Vec<String>)>,
) {
    if !ui.open {
        return;
    }
    // The paths follow the list even while the page is not shown (the palette reads them). An idle
    // frame costs a hash: the list is made again when the files or the sessions changed.
    let sk = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        index.generation.hash(&mut h);
        for s in editor.sessions() {
            (&s.path, s.revision, s.dirty()).hash(&mut h);
        }
        editor.current_path().hash(&mut h);
        ui.epoch(Panel::Nodes).hash(&mut h);
        nodes_ui.canvas_open.hash(&mut h);
        h.finish()
    };
    let list_moved = quick.0 != sk || quick.2.is_empty();
    if list_moved {
        quick.0 = sk;
        quick.2 = graph_paths(&index, &editor);
    }
    if nodes_ui.rows != quick.2 {
        nodes_ui.rows = quick.2.clone();
    }
    let paths = quick.2.clone();
    if ui.panel != Panel::Nodes {
        return;
    }
    let (Some(list), Some(detail)) = (ui.list(Panel::Nodes), ui.details(Panel::Nodes)) else {
        return;
    };
    let epoch = ui.epoch(Panel::Nodes);
    if built.epoch != epoch {
        *built = Built {
            epoch,
            ..Built::default()
        };
    }
    let Ok(page) = pages.get(detail) else { return };
    let open = editor.current().map(|s| s.path.clone());
    // The rows (only when the list moved).
    if list_moved {
        let rows: Vec<ItemRow> = paths
            .iter()
            .map(|p| {
                let s = editor.session(p);
                let g = s
                    .map(|s| &s.graph)
                    .or_else(|| index.get(p).and_then(|f| f.graph.as_deref()));
                let name = g.map_or_else(|| prism_nodes::default_name(p), |g| graph_title(g, p));
                let kind = g.map_or("error", |g| g.kind.name());
                let dirty = s.is_some_and(Session::dirty);
                ItemRow {
                    label: name,
                    path: p.clone(),
                    badge: kind.to_string(),
                    dirty,
                    icon: Icon::Nodes,
                    tags: kind_tags(kind, dirty),
                }
            })
            .collect();
        let selected = open
            .as_ref()
            .and_then(|o| paths.iter().position(|p| p == o));
        if let Ok(mut l) = lists.get_mut(list) {
            l.set(&rows, selected);
        }
    }
    // The list and the card, or the workspace's side.
    let workspace = nodes_ui.canvas_open;
    for (e, show) in [
        (list, !workspace),
        (page.card, !workspace),
        (page.side, workspace),
    ] {
        if let Ok(mut n) = nodes.get_mut(e) {
            let want = if show { Display::Flex } else { Display::None };
            if n.display != want {
                n.display = want;
            }
        }
    }
    // The card.
    let key = (open.clone(), editor.current().map(|s| s.dirty()));
    let kind = editor
        .current()
        .map(|s| format!("{}{}", s.graph.kind.name(), key.1.unwrap_or(false)))
        .unwrap_or_default();
    if built.path != open || built.kind != kind {
        built.path = open.clone();
        built.kind = kind;
        if let Ok(kids) = children.get(page.card) {
            for k in kids.iter() {
                commands.entity(k).despawn();
            }
        }
        match editor.current() {
            Some(s) => {
                let status = status_line(s, editor.error.as_deref());
                spawn_card(&mut commands, &theme, page.card, s, &status);
            }
            None => {
                commands.spawn((
                    Text::new(
                        editor
                            .error
                            .as_ref()
                            .map_or("No graph open: pick one in the list.".to_string(), |e| {
                                format!("Could not open: {e}")
                            }),
                    ),
                    theme.text(TextRole::Body),
                    TextColor(theme.color(token::TEXT_SECONDARY)),
                    ChildOf(page.card),
                ));
            }
        }
    }
    if let Some(s) = editor.current() {
        // The status line walks every node: only when its inputs moved.
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (
                &s.path,
                s.revision,
                s.compile_ms.to_bits(),
                s.diagnostics.len(),
                &editor.error,
                built.epoch,
            )
                .hash(&mut h);
            h.finish()
        };
        if quick.1 != key {
            quick.1 = key;
            let want = status_line(s, editor.error.as_deref());
            for mut t in &mut statuses {
                if t.0 != want {
                    t.0 = want.clone();
                }
            }
        }
    }
}

fn on_card_action(
    ev: On<Activate>,
    actions: Query<&CardAction>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
    mut rescan: MessageWriter<RescanPgraph>,
) {
    let Ok(a) = actions.get(ev.entity) else {
        return;
    };
    match a {
        CardAction::Open => {
            ui.write(NodesUiCommand::OpenCanvas);
        }
        CardAction::Save => {
            out.write(NodesPanelCommand::Save);
        }
        CardAction::SaveAs => {
            ui.write(NodesUiCommand::SaveAsDialog);
        }
        CardAction::New => {
            ui.write(NodesUiCommand::NewDialog);
        }
        CardAction::Rescan => {
            rescan.write(RescanPgraph);
        }
    }
}

pub(crate) fn build_observers(app: &mut App) {
    app.add_observer(on_card_action);
}
