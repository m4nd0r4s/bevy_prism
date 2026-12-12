//! Problems page (the Errors panel, renamed; `docs/ux-overhaul-proposal.md` §5.7): everything that
//! is wrong, in one filterable list.
//!
//! The rows are the collected errors (shader, pipeline, GPU, job, asset) and the open graph's
//! problems ([`prism_inspector_core::problem_list`]). The list is the kit's [`ItemList`] (a filter
//! field, chips by severity and by source, the counts on the chips); a toolbar above it groups the
//! rows by source (a header row per group), clears the collected errors and says how many there
//! are. The selected row's card shows the owner, the location, the whole diagnostic, **Open** (the
//! editor command), **Select node**, **the fix** when the model offers one (the same command the
//! Nodes tab's drawer sends), **Restore** for a quarantined material, **Copy** and **Clear**.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_asset::{GraphDiagnostics, NodeLibrary};
use prism_inspector_core::graph::{PgraphIndex, Problem, problems};
use prism_inspector_core::problem_list::{self, Origin, Row, RowKey};
use prism_inspector_core::{
    ErrorSource, GraphEditor, InspectorCommand, InspectorModel, NodesPanelCommand,
};
use prism_nodes::Severity;

use super::nodes::drawer::{fix_command, fix_label};
use super::nodes::{NodesUiCommand, WorkspaceMode};
use super::{InspectorUi, InspectorUiCommand, Panel, clear};
use crate::fonts::Icon;
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::{
    ButtonKind, ChipTone, Ellipsis, HEADER, ItemChip, ItemList, ItemRow, KitClipboard,
    spawn_button, spawn_chip, spawn_chip_button,
};
use crate::widgets::style::{column, row};

/// Short name of the source.
pub fn source_name(s: ErrorSource) -> &'static str {
    Origin::of_error(s).label()
}

const PILLAR: Pillar = Pillar::Tools;

/// The chips of the list: `All`, the two severities and the six sources. A row's tags are its
/// severity's bit and its source's bit.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    let mut out = vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "errors",
            label: "Errors",
            tag: Some(SEV_ERROR),
        },
        ItemChip {
            id: "warnings",
            label: "Warnings",
            tag: Some(SEV_WARNING),
        },
    ];
    for o in Origin::ALL {
        out.push(ItemChip {
            id: match o {
                Origin::Shader => "shader",
                Origin::Pipeline => "pipeline",
                Origin::Gpu => "gpu",
                Origin::Job => "job",
                Origin::Graph => "graph",
                Origin::Asset => "asset",
            },
            label: match o {
                Origin::Shader => "Shader",
                Origin::Pipeline => "Pipeline",
                Origin::Gpu => "GPU",
                Origin::Job => "Job",
                Origin::Graph => "Graph",
                Origin::Asset => "Asset",
            },
            tag: Some(origin_bit(o)),
        });
    }
    out
}

const SEV_ERROR: u32 = 1 << 1;
const SEV_WARNING: u32 = 1 << 2;

fn origin_bit(o: Origin) -> u32 {
    1 << (3 + o as u32)
}

fn tags_of(r: &Row) -> u32 {
    origin_bit(r.origin) | if r.is_error() { SEV_ERROR } else { SEV_WARNING }
}

/// What the page keeps between frames.
#[derive(Resource, Debug)]
pub struct ProblemsPanel {
    /// One header row per source, above its rows.
    pub grouped: bool,
    /// The selected row.
    pub selected: Option<RowKey>,
    /// The rows of the last frame, in the model's order (the list's rows index into them).
    pub rows: Vec<Row>,
    /// For each row of the list, the index into [`rows`](Self::rows) (`None`: a group header).
    pub map: Vec<Option<usize>>,
    graph: Vec<Problem>,
    graph_key: Option<(u64, u64, u64)>,
    built: Option<CardKey>,
    list_key: Option<(Vec<Row>, bool, Option<RowKey>)>,
    epoch: u32,
    last_error: Option<usize>,
    toolbar: Option<Toolbar>,
}

impl Default for ProblemsPanel {
    fn default() -> Self {
        Self {
            grouped: true,
            selected: None,
            rows: Vec::new(),
            map: Vec::new(),
            graph: Vec::new(),
            graph_key: None,
            built: None,
            list_key: None,
            epoch: 0,
            last_error: None,
            toolbar: None,
        }
    }
}

impl ProblemsPanel {
    /// The problems of the open graph, as the page last read them.
    pub fn graph_problems(&self) -> &[Problem] {
        &self.graph
    }
}

#[derive(Clone, Copy, Debug)]
struct Toolbar {
    group: Entity,
    counts: Entity,
}

#[derive(Clone, Debug, PartialEq)]
struct CardKey {
    row: Row,
    open_graph: Option<String>,
}

/// The toolbar's *Group by source* chip.

#[derive(Component)]
pub struct GroupChip;

/// The toolbar's counts text.
#[derive(Component)]
pub struct CountsText;

/// Builds the toolbar above the list (once, with the page).
pub(crate) fn attach(world: &mut World) {
    let Some(scroll) = world.resource::<InspectorUi>().scroll_area(Panel::Errors) else {
        return;
    };
    let theme = world.resource::<PrismTheme>().clone();
    let grouped = world.resource::<ProblemsPanel>().grouped;
    let mut q = bevy::ecs::world::CommandQueue::default();
    let toolbar = {
        let mut c = Commands::new(&mut q, world);
        let bar = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_shrink: 0.0,
                    padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(8.0), Val::Px(0.0)),
                    column_gap: Val::Px(8.0),
                    ..row(8.0)
                },
                ChildOf(scroll),
                Name::new("problems toolbar"),
            ))
            .id();
        c.entity(scroll).insert_children(0, &[bar]);
        let group = spawn_chip_button(
            &mut c,
            &theme,
            bar,
            "problems.group",
            "Group by source",
            Some(Icon::Layers),
            grouped,
        );
        c.entity(group).try_insert(GroupChip);
        c.entity(group).observe(
            |ev: On<ValueChange<bool>>, mut panel: ResMut<ProblemsPanel>| {
                panel.grouped = ev.value;
            },
        );
        let spacer = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
                ChildOf(bar),
            ))
            .id();
        let _ = spacer;
        let counts = c
            .spawn((
                Text::new(""),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                CountsText,
                crate::widgets::kit::common::tid("problems.counts"),
                ChildOf(bar),
            ))
            .id();
        let clear_all = spawn_button(
            &mut c,
            &theme,
            bar,
            "problems.clear",
            "Clear",
            Some(Icon::Trash),
            None,
            ButtonKind::Ghost,
            PILLAR,
        );
        c.entity(clear_all).observe(
            |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::ClearErrors);
            },
        );
        Toolbar { group, counts }
    };
    q.apply(world);
    world.resource_mut::<ProblemsPanel>().toolbar = Some(toolbar);
}

fn item_icon(r: &Row) -> Icon {
    if r.is_error() {
        Icon::Error
    } else {
        Icon::Warning
    }
}

fn second_line(r: &Row) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !r.owner.is_empty() {
        parts.push(r.owner.clone());
    }
    if let Some(l) = &r.location {
        parts.push(l.clone());
    }
    if r.count > 1 {
        parts.push(format!("×{}", r.count));
    }
    parts.join(" · ")
}

/// The rows of the list: the problems, with a header row per source when `grouped`.
fn list_rows(rows: &[Row], grouped: bool) -> (Vec<ItemRow>, Vec<Option<usize>>) {
    let mut out = Vec::with_capacity(rows.len() + 6);
    let mut map = Vec::with_capacity(rows.len() + 6);
    let item = |r: &Row| ItemRow {
        label: r.message.clone(),
        path: second_line(r),
        badge: r.origin.label().to_string(),
        dirty: r.quarantined,
        icon: item_icon(r),
        tags: tags_of(r),
    };
    if grouped {
        let all: Vec<usize> = (0..rows.len()).collect();
        for g in problem_list::group(rows, &all) {
            out.push(ItemRow {
                label: format!("{} · {}", g.origin.label().to_uppercase(), g.rows.len()),
                path: String::new(),
                badge: String::new(),
                dirty: false,
                icon: Icon::Layers,
                // A header: the list shows it with the rows of its group and does not count it.
                tags: HEADER,
            });
            map.push(None);
            for i in g.rows {
                out.push(item(&rows[i]));
                map.push(Some(i));
            }
        }
    } else {
        for (i, r) in rows.iter().enumerate() {
            out.push(item(r));
            map.push(Some(i));
        }
    }
    (out, map)
}

fn counts_text(rows: &[Row]) -> String {
    let c = problem_list::counts(rows);
    let plural = |n: usize, one: &str, many: &str| {
        if n == 1 {
            format!("{n} {one}")
        } else {
            format!("{n} {many}")
        }
    };
    match (c.errors, c.warnings) {
        (0, 0) => "No problems".into(),
        (e, 0) => plural(e, "error", "errors"),
        (0, w) => plural(w, "warning", "warnings"),
        (e, w) => format!(
            "{} · {}",
            plural(e, "error", "errors"),
            plural(w, "warning", "warnings")
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    mut panel: ResMut<ProblemsPanel>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    editor: Res<GraphEditor>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    diagnostics: Option<Res<GraphDiagnostics>>,
    mut lists: Query<&mut ItemList>,
    mut texts: Query<&mut Text, With<CountsText>>,
    mut chips: Query<&mut crate::widgets::kit::ChipButton>,
    children: Query<&Children>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Errors), ui.details(Panel::Errors)) else {
        return;
    };
    let mut epoch = panel.epoch;
    if ui.rebuilt(Panel::Errors, &mut epoch) {
        panel.epoch = epoch;
        panel.built = None;
        panel.list_key = None;
    }
    // The graph's problems, when something they depend on changed.
    let graph_key = (
        editor.generation,
        index.as_ref().map_or(0, |i| i.generation),
        library.as_ref().map_or(0, |l| l.generation()),
    );
    let diag_changed = diagnostics.as_ref().is_some_and(|d| d.is_changed());
    if panel.graph_key != Some(graph_key) || diag_changed {
        let default_index = PgraphIndex::default();
        let list = problems(
            &editor,
            index.as_deref().unwrap_or(&default_index),
            diagnostics.as_deref(),
            library.as_deref(),
        );
        if panel.graph != list {
            panel.graph = list;
        }
        panel.graph_key = Some(graph_key);
    }
    let rows =
        problem_list::rows_with_severity(&model.errors, &model.error_severities, &panel.graph);
    // A toast's *Open*, a palette entry or a script chose an error: that is the selection.
    if ui.error != panel.last_error {
        panel.last_error = ui.error;
        if let Some(i) = ui.error
            && i < model.errors.len()
        {
            panel.selected = Some(RowKey::Error(i));
        }
    }
    if panel
        .selected
        .is_none_or(|k| !rows.iter().any(|r| r.key == k))
    {
        panel.selected = rows.first().map(|r| r.key);
    }
    // The list, when what it shows changed.
    let key = (rows.clone(), panel.grouped, panel.selected);
    if panel.list_key.as_ref() != Some(&key) {
        let (items, map) = list_rows(&rows, panel.grouped);
        let selected = panel.selected.and_then(|k| {
            let r = rows.iter().position(|r| r.key == k)?;
            map.iter().position(|m| *m == Some(r))
        });
        if let Ok(mut l) = lists.get_mut(list) {
            l.pillar = PILLAR;
            l.set(&items, selected);
        }
        panel.map = map;
        panel.list_key = Some(key);
    }
    panel.rows = rows;
    if let Some(tb) = panel.toolbar
        && let Ok(mut c) = chips.get_mut(tb.group)
        && c.on != panel.grouped
    {
        c.on = panel.grouped;
    }
    if let Some(tb) = panel.toolbar
        && let Ok(mut t) = texts.get_mut(tb.counts)
    {
        let s = counts_text(&panel.rows);
        if t.0 != s {
            t.0 = s;
        }
    }
    // The card of the selected row.
    let selected = panel
        .selected
        .and_then(|k| panel.rows.iter().find(|r| r.key == k))
        .cloned();
    let card_key = selected.as_ref().map(|r| CardKey {
        row: r.clone(),
        open_graph: editor.current().map(|s| s.path.clone()),
    });
    if panel.built == card_key {
        return;
    }
    panel.built = card_key;
    clear(&mut commands, &children, detail);
    if let Some(r) = selected {
        let open = editor.current().map(|s| s.path.clone());
        build_card(&mut commands, &theme, detail, &r, open.as_deref());
    }
}

fn line(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    text: &str,
    role: TextRole,
    color: bevy::feathers::theme::ThemeToken,
) -> Entity {
    commands
        .spawn((
            Text::new(text),
            theme.text(role),
            TextColor(theme.color(color)),
            Ellipsis::new(text),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                min_width: Val::Px(0.0),
                flex_shrink: 1.0,
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

fn build_card(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    r: &Row,
    open_graph: Option<&str>,
) {
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_shrink: 0.0,
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                ..column(8.0)
            },
            crate::widgets::kit::common::tid("problems.card"),
            ChildOf(parent),
            Name::new("problem card"),
        ))
        .id();
    // The header: severity, source, the owner and how many times.
    let head = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..row(8.0)
            },
            ChildOf(card),
        ))
        .id();
    spawn_chip(
        commands,
        theme,
        head,
        r.origin.label(),
        if r.is_error() {
            ChipTone::Err
        } else {
            ChipTone::Warn
        },
        Some(item_icon(r)),
    );
    line(
        commands,
        theme,
        head,
        &r.owner,
        TextRole::BodyStrong,
        token::TEXT_PRIMARY,
    );
    if r.count > 1 {
        spawn_chip(
            commands,
            theme,
            head,
            &format!("×{}", r.count),
            ChipTone::Neutral,
            None,
        );
    }
    if r.quarantined {
        spawn_chip(
            commands,
            theme,
            head,
            "quarantine",
            ChipTone::Err,
            Some(Icon::Lock),
        );
    }
    // The message, wrapped (the list's row keeps one line).
    commands.spawn((
        Text::new(r.message.clone()),
        theme.text(TextRole::Body),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
        Node {
            width: Val::Percent(100.0),
            ..default()
        },
        ChildOf(card),
    ));
    if let Some(l) = &r.location {
        line(
            commands,
            theme,
            card,
            l,
            TextRole::MonoSmall,
            token::TEXT_SECONDARY,
        );
    }
    if r.quarantined {
        line(
            commands,
            theme,
            card,
            "The owner is in quarantine; the app keeps running.",
            TextRole::Small,
            token::TEXT_SECONDARY,
        );
    }
    // The actions.
    let actions = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                width: Val::Percent(100.0),
                row_gap: Val::Px(6.0),
                ..row(6.0)
            },
            ChildOf(card),
        ))
        .id();
    if let Some(f) = &r.fix {
        let b = spawn_button(
            commands,
            theme,
            actions,
            "problems.fix",
            &fix_label(f),
            Some(Icon::Bolt),
            None,
            ButtonKind::Primary,
            PILLAR,
        );
        let cmd = fix_command(f);
        commands.entity(b).observe(
            move |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
                out.write(cmd.clone());
            },
        );
    }
    if let (Some(file), Some(line_no)) = (r.file.clone(), r.line)
        && r.origin != Origin::Graph
    {
        let col = r.column.unwrap_or(1);
        let b = spawn_button(
            commands,
            theme,
            actions,
            "problems.open",
            &format!("Open {file}:{line_no}"),
            Some(Icon::ExternalLink),
            None,
            if r.fix.is_some() {
                ButtonKind::Secondary
            } else {
                ButtonKind::Primary
            },
            PILLAR,
        );
        commands.entity(b).observe(
            move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::OpenInEditor {
                    file: file.clone().into(),
                    line: line_no,
                    col,
                });
            },
        );
    }
    if r.origin == Origin::Graph {
        let (node, file) = (r.node.clone(), r.file.clone());
        let here = open_graph.is_some() && file.as_deref() == open_graph;
        let label = match (&node, here) {
            (Some(_), true) => "Select node",
            _ => "Open graph",
        };
        let b = spawn_button(
            commands,
            theme,
            actions,
            "problems.select_node",
            label,
            Some(Icon::Nodes),
            None,
            ButtonKind::Secondary,
            PILLAR,
        );
        commands.entity(b).observe(
            move |_: On<Activate>,
                  mut out: MessageWriter<NodesPanelCommand>,
                  mut nodes: MessageWriter<NodesUiCommand>,
                  mut ui: MessageWriter<InspectorUiCommand>| {
                match (&node, here) {
                    (Some(n), true) => {
                        out.write(NodesPanelCommand::Select {
                            nodes: vec![n.clone()],
                            extend: false,
                        });
                        nodes.write(NodesUiCommand::Frame { node: n.clone() });
                    }
                    _ => {
                        if let Some(f) = &file {
                            out.write(NodesPanelCommand::Open { path: f.clone() });
                        }
                    }
                }
                ui.write(InspectorUiCommand::Show(Panel::Nodes));
            },
        );
    }
    // Material in quarantine (Phase 5 §5.6): go back to the original material.
    if r.quarantined
        && let Some(name) = r.owner.strip_prefix("material ")
    {
        let name = name.to_string();
        let b = spawn_button(
            commands,
            theme,
            actions,
            "problems.restore",
            "Restore",
            Some(Icon::Refresh),
            None,
            ButtonKind::Secondary,
            PILLAR,
        );
        commands.entity(b).observe(
            move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::RestoreMaterials(Some(name.clone())));
            },
        );
    }
    let detail = r.detail.clone();
    let b = spawn_button(
        commands,
        theme,
        actions,
        "problems.copy",
        "Copy",
        Some(Icon::Copy),
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    commands.entity(b).observe(
        move |_: On<Activate>,
              mut clip: ResMut<KitClipboard>,
              mut system: Option<ResMut<bevy::clipboard::Clipboard>>| {
            clip.copy(&detail, system.as_deref_mut());
        },
    );
    // The whole diagnostic.
    let body = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::all(Val::Px(8.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..column(0.0)
            },
            BackgroundColor(theme.color(token::SURFACE_BASE)),
            ChildOf(card),
        ))
        .id();
    for l in r.detail.lines().take(40) {
        commands.spawn((
            Text::new(l),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            ChildOf(body),
        ));
    }
}

/// A row of the list was activated: selects the problem it stands for (a group header does
/// nothing).
pub(crate) fn select_row(world: &mut World, row: u64) {
    let key = {
        let p = world.resource::<ProblemsPanel>();
        p.map
            .get(row as usize)
            .copied()
            .flatten()
            .and_then(|i| p.rows.get(i))
            .map(|r| r.key)
    };
    match key {
        Some(RowKey::Error(i)) => {
            world.write_message(InspectorUiCommand::SelectError(i));
            world.resource_mut::<ProblemsPanel>().selected = Some(RowKey::Error(i));
        }
        Some(k @ RowKey::Graph(_)) => world.resource_mut::<ProblemsPanel>().selected = Some(k),
        None => {}
    }
}

/// Unused by the page but kept for the palette: the severity of a row.
#[allow(dead_code)]
fn severity_word(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

/// `WorkspaceMode` is part of the Nodes page's state; the page opens a graph in the workspace.
#[allow(dead_code)]
fn _workspace(m: WorkspaceMode) -> WorkspaceMode {
    m
}
