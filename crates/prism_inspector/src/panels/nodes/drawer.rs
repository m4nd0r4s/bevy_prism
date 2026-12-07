//! The workspace's drawer (§4.6): **Problems** (each with *Select node* and a fix button),
//! **Code** (the generated WESL, the selected node's lines marked, a copy button) and **History**
//! (the graph's undo steps, a click jumps there).
//!
//! The data is `prism_inspector_core::graph` (`problems`, `code_view`, `view_in`); the body of the
//! shown tab is rebuilt when what it lists changes, never every frame, and not at all while the
//! drawer is hidden.

use std::collections::BTreeSet;

use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ScrollArea};
use bevy::window::SystemCursorIcon;
use prism_asset::{GraphDiagnostics, NodeLibrary};
use prism_inspector_core::graph::{
    Fix, GraphEditor, NodesPanelCommand, PgraphIndex, Problem, code_view, counts, problems,
};
use prism_inspector_core::{InspectorCommand, UndoScope, UndoStack, view_in};
use prism_nodes::Severity;

use super::workspace::{ProblemsBadge, WorkspaceMode, WsDrawerTab};
use super::{NodesUi, NodesUiCommand};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::{focusable, inert, tid};
use crate::widgets::kit::{ButtonKind, Tooltip, spawn_button, spawn_empty_state};
use crate::widgets::virtual_table::{
    VirtualTable, VirtualTableData, spawn_virtual_scrollbar, spawn_virtual_table,
};

/// The drawer's state.
#[derive(Resource, Default, Debug)]
pub struct NodesTools {
    /// The nodes the Code tab marks (`None`: the selection).
    pub code_focus: Option<BTreeSet<String>>,
    /// A Problems entry in another file was clicked: select this node once that file is open.
    pub pending: Option<(String, Option<String>)>,
    /// What the last click on a problem or a fix said (a refused fix says why).
    pub status: Option<String>,
    /// The problems listed now (the buttons of the rows read them).
    pub problems: Vec<Problem>,
}

/// The Code tab's virtual table (every line of the module, only the visible ones are spawned).
#[derive(Component)]
pub struct CodeTable;

/// The Problems tab's list (a scroll area of rows).
#[derive(Component)]
pub struct ProblemTable;

/// A row of the Problems tab.
#[derive(Component, Clone, Copy, Debug)]
pub struct ProblemRow(pub usize);

/// The *Select node* button of problem `.0`.
#[derive(Component, Clone, Copy, Debug)]
pub struct ProblemSelect(pub usize);

/// The fix button of problem `.0`.
#[derive(Component, Clone, Copy, Debug)]
pub struct ProblemFix(pub usize);

/// The *Copy* button of the Code tab.
#[derive(Component)]
pub struct CodeCopy;

/// A step of the History tab: `.0` is how many steps are applied after a jump there.
#[derive(Component, Clone, Copy, Debug)]
pub struct HistoryStep(pub usize);

/// What the drawer's body was last built for.
#[derive(Default)]
pub(crate) struct Built {
    key: u64,
    /// The rows of the Code table (the visible window is copied out of them every frame).
    code_rows: Vec<Vec<String>>,
    /// The first marked line of the Code view.
    first_marked: Option<usize>,
    code_scroll: String,
}

fn hash_of<T: std::hash::Hash>(t: &T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

fn one_line(m: &str, max: usize) -> String {
    let line = m.lines().next().unwrap_or("");
    if line.chars().count() > max {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

/// The label of a fix button (the Problems list of the Nodes tab and the Problems page).
pub(crate) fn fix_label(f: &Fix) -> String {
    match f {
        Fix::RouteThroughCustom { .. } => "Fix: route through custom".into(),
        Fix::SetNormalSpaceWorld => "Fix: normal space World".into(),
        Fix::SetSwizzle { mask, .. } => format!("Fix: use {mask}"),
    }
}

/// The command a fix button sends: one path for the drawer and the Problems page.
pub(crate) fn fix_command(f: &Fix) -> NodesPanelCommand {
    match f {
        Fix::RouteThroughCustom { node } => {
            NodesPanelCommand::RouteThroughCustom { node: node.clone() }
        }
        Fix::SetNormalSpaceWorld => NodesPanelCommand::SetNormalSpace {
            space: prism_nodes::NormalSpace::World,
        },
        Fix::SetSwizzle { node, mask } => NodesPanelCommand::SetOp {
            node: node.clone(),
            op: prism_nodes::Op::Swizzle(mask.clone()),
        },
    }
}

fn text_node(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    s: impl Into<String>,
    role: TextRole,
    color: bevy::feathers::theme::ThemeToken,
) -> Entity {
    c.spawn((
        Text::new(s),
        theme.text(role),
        TextColor(theme.color(color)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(parent),
    ))
    .id()
}

fn spawn_problems(
    c: &mut Commands,
    theme: &PrismTheme,
    body: Entity,
    list: &[Problem],
    open: &str,
) {
    if list.is_empty() {
        spawn_empty_state(
            c,
            theme,
            body,
            "nodes.drawer.empty.problems",
            Icon::Success,
            "Everything compiled",
            "No errors and no warnings in this graph.",
            None,
        );
        return;
    }
    let scroll = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                row_gap: Val::Px(4.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ScrollArea,
            ProblemTable,
            tid("nodes.drawer.problems"),
            ChildOf(body),
        ))
        .id();
    for (i, p) in list.iter().enumerate().take(60) {
        let error = p.severity == Severity::Error;
        let tone = if error {
            token::STATUS_ERROR
        } else {
            token::STATUS_WARNING
        };
        let row = c
            .spawn((
                Node {
                    min_height: Val::Px(34.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                    border: UiRect::left(Val::Px(3.0)),
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    ..default()
                },
                BackgroundColor(theme.color_a(tone.clone(), 0.08)),
                BorderColor::all(theme.color(tone.clone())),
                ProblemRow(i),
                tid(format!("nodes.drawer.problem.{i}")),
                ChildOf(scroll),
            ))
            .id();
        c.spawn((
            Text::new(
                if error { Icon::Warning } else { Icon::Info }
                    .glyph()
                    .to_string(),
            ),
            theme.icon(14.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(tone)),
            inert(),
            ChildOf(row),
        ));
        let who = match (&p.node, &p.port) {
            (Some(n), Some(port)) => format!("{n}.{port}"),
            (Some(n), None) => n.clone(),
            _ => "file".to_string(),
        };
        text_node(
            c,
            theme,
            row,
            who,
            TextRole::SmallStrong,
            token::TEXT_PRIMARY,
        );
        let msg = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    overflow: Overflow::clip(),
                    ..default()
                },
                inert(),
                ChildOf(row),
            ))
            .id();
        text_node(
            c,
            theme,
            msg,
            one_line(&p.message, 160),
            TextRole::Small,
            token::TEXT_SECONDARY,
        );
        text_node(
            c,
            theme,
            row,
            p.location(),
            TextRole::MonoSmall,
            token::TEXT_TERTIARY,
        );
        if p.node.is_some() || p.file != open {
            let b = spawn_button(
                c,
                theme,
                row,
                format!("nodes.drawer.problem.{i}.select"),
                "Select node",
                None,
                None,
                ButtonKind::Secondary,
                Pillar::Graph,
            );
            c.entity(b).try_insert(ProblemSelect(i));
        }
        if let Some(f) = &p.fix {
            let b = spawn_button(
                c,
                theme,
                row,
                format!("nodes.drawer.problem.{i}.fix"),
                &fix_label(f),
                None,
                None,
                ButtonKind::Primary,
                Pillar::Graph,
            );
            c.entity(b).try_insert(ProblemFix(i));
        }
    }
    if list.len() > 60 {
        text_node(
            c,
            theme,
            scroll,
            format!("{} more", list.len() - 60),
            TextRole::Small,
            token::TEXT_TERTIARY,
        );
    }
}

fn spawn_code(
    c: &mut Commands,
    theme: &PrismTheme,
    body: Entity,
    lines: usize,
    note: &str,
    visible: usize,
) {
    let head = c
        .spawn((
            Node {
                height: Val::Px(30.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::horizontal(Val::Px(10.0)),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    text_node(
        c,
        theme,
        head,
        format!("{lines} lines"),
        TextRole::SmallStrong,
        token::TEXT_PRIMARY,
    );
    text_node(c, theme, head, note, TextRole::Small, token::TEXT_TERTIARY);
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(head),
    ));
    let b = spawn_button(
        c,
        theme,
        head,
        "nodes.drawer.code.copy",
        "Copy",
        Some(Icon::Copy),
        None,
        ButtonKind::Secondary,
        Pillar::Graph,
    );
    c.entity(b).try_insert((
        CodeCopy,
        Tooltip::new("Copy the code").body("The whole generated module."),
    ));
    let holder = c
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let table = spawn_virtual_table(
        c,
        theme,
        holder,
        &["", "#", "code"],
        &[14.0, 36.0],
        lines as u64,
        visible,
    );
    c.entity(table).insert(CodeTable);
    c.entity(table).try_insert(tid("nodes.drawer.code"));
    spawn_virtual_scrollbar(c, theme, table, true);
}

fn spawn_history(
    c: &mut Commands,
    theme: &PrismTheme,
    body: Entity,
    view: &prism_inspector_core::HistoryView,
) {
    if view.labels.is_empty() {
        spawn_empty_state(
            c,
            theme,
            body,
            "nodes.drawer.empty.history",
            Icon::History,
            "Nothing to undo yet",
            "Every edit is listed here with a label, and a click jumps back to it.",
            None,
        );
        return;
    }
    let list = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                row_gap: Val::Px(1.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ScrollArea,
            tid("nodes.drawer.history"),
            ChildOf(body),
        ))
        .id();
    let row_h = theme.metrics().row;
    let mut rows: Vec<(usize, String)> = view
        .labels
        .iter()
        .enumerate()
        .map(|(i, l)| (i + 1, l.clone()))
        .rev()
        .collect();
    rows.push((0, "Original".to_string()));
    for (applied, text) in rows.into_iter().take(80) {
        let current = applied == view.applied;
        let undone = applied > view.applied;
        let row = c
            .spawn((
                Node {
                    height: Val::Px(row_h),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    padding: UiRect::horizontal(Val::Px(8.0)),
                    border: UiRect::left(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                BorderColor::all(if current {
                    theme.color(token::ACCENT_GRAPH)
                } else {
                    Color::NONE
                }),
                HistoryStep(applied),
                EntityCursor::System(SystemCursorIcon::Pointer),
                focusable(),
                tid(format!("nodes.drawer.history.step.{applied}")),
                ChildOf(list),
            ))
            .id();
        text_node(
            c,
            theme,
            row,
            text,
            if current {
                TextRole::SmallStrong
            } else {
                TextRole::Small
            },
            if undone {
                token::TEXT_TERTIARY
            } else if current {
                token::TEXT_PRIMARY
            } else {
                token::TEXT_SECONDARY
            },
        );
        c.spawn((
            Node {
                flex_grow: 1.0,
                ..default()
            },
            inert(),
            ChildOf(row),
        ));
        if current {
            text_node(
                c,
                theme,
                row,
                "current",
                TextRole::Caption,
                token::ACCENT_GRAPH,
            );
        } else if undone {
            text_node(
                c,
                theme,
                row,
                "undone",
                TextRole::Caption,
                token::TEXT_TERTIARY,
            );
        }
    }
}

fn code_rows(view: &prism_inspector_core::graph::CodeView) -> Vec<Vec<String>> {
    view.lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            vec![
                if l.highlighted { "▌" } else { "" }.to_string(),
                format!("{}", i + 1),
                l.text.clone(),
            ]
        })
        .collect()
}

/// Copies the visible window of `rows` into a table.
fn fill_window(t: &mut VirtualTable, data: &mut VirtualTableData, rows: &[Vec<String>]) {
    let n = rows.len() as u64;
    if t.rows != n {
        t.rows = n;
    }
    if t.first > t.max_first() {
        t.first = t.max_first();
    }
    let w = t.window();
    let cells: Vec<Vec<String>> = rows[w.start as usize..w.end as usize].to_vec();
    if data.first != w.start || data.cells != cells {
        data.first = w.start;
        data.cells = cells;
    }
}

/// Builds the shown tab, and keeps the Problems badge and the Code window in step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    nodes_ui: Res<NodesUi>,
    editor: Res<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    diagnostics: Option<Res<GraphDiagnostics>>,
    stack: Res<UndoStack>,
    theme: Res<PrismTheme>,
    mut tools: ResMut<NodesTools>,
    children: Query<&Children>,
    mut badges: Query<(&mut Node, &Children), With<ProblemsBadge>>,
    mut badge_text: Query<&mut Text>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData), With<CodeTable>>,
    mut built: Local<Built>,
    mut quick: Local<u64>,
) {
    let Some(o) = nodes_ui.overlay else { return };
    let live =
        nodes_ui.canvas_open && nodes_ui.drawer_open && nodes_ui.mode == WorkspaceMode::Workspace;
    if !live {
        built.key = 0;
        return;
    }
    let Some(s) = editor.current() else {
        if built.key != 1 {
            built.key = 1;
            if let Ok(kids) = children.get(o.drawer_body) {
                for k in kids.iter() {
                    commands.entity(k).despawn();
                }
            }
            spawn_empty_state(
                &mut commands,
                &theme,
                o.drawer_body,
                "nodes.drawer.empty.graph",
                Icon::Nodes,
                "No graph open",
                "Open a graph from the Nodes tab.",
                None,
            );
            for (mut n, _) in &mut badges {
                n.display = Display::None;
            }
        }
        return;
    };
    let lib_gen = library.as_ref().map_or(0, |l| l.generation());
    let diag_gen = diagnostics.as_ref().map_or(0, |d| d.is_changed() as u64);
    // Idle frames cost a hash: the problems, the code and the history are recomputed only when
    // what they read moved (the revision and the compiled text of the graph, the selection, the
    // files and the library, the tab and the size).
    let q = hash_of(&(
        (&s.path, s.revision, s.key, &s.selection.nodes, s.depth()),
        (
            index.generation,
            lib_gen,
            diag_gen,
            nodes_ui.drawer_tab as u8,
        ),
        (
            (nodes_ui.drawer_h / 8.0) as u32,
            &tools.code_focus,
            editor.paused,
        ),
        built.key == 0,
    ));
    let first = built.key == 0;
    if *quick == q && !first && diag_gen == 0 {
        // Still the code window of a table that was scrolled (or has just been spawned).
        let marked = tools
            .code_focus
            .clone()
            .unwrap_or_else(|| s.selection.nodes.clone());
        let scroll_key = format!("{}|{marked:?}|{}", s.path, built.code_rows.len());
        code_window(&mut built, &mut tables, &scroll_key);
        return;
    }
    *quick = q;
    let problems_now: Vec<Problem> =
        problems(&editor, &index, diagnostics.as_deref(), library.as_deref());
    let (errors, warnings) = counts(&problems_now);
    for (mut n, kids) in &mut badges {
        let want = if problems_now.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if n.display != want {
            n.display = want;
        }
        for k in kids.iter() {
            if let Ok(mut t) = badge_text.get_mut(k) {
                let want = format!("{}", errors + warnings);
                if t.0 != want {
                    t.0 = want;
                }
            }
        }
    }
    let row_h = theme.metrics().row;
    let visible = (((nodes_ui.drawer_h - 30.0 - 30.0 - 6.0) / row_h)
        .floor()
        .max(2.0) as usize)
        / 2
        * 2;
    let focus = tools.code_focus.clone();
    let marked = focus.clone().unwrap_or_else(|| s.selection.nodes.clone());
    let history = view_in(
        Some(&stack),
        Some(&editor),
        &UndoScope::Graph(s.path.clone()),
    );
    let key = match nodes_ui.drawer_tab {
        WsDrawerTab::Problems => hash_of(&(0u8, &s.path, &problems_now.len(), errors, warnings, {
            let v: Vec<String> = problems_now
                .iter()
                .map(|p| format!("{}{}{:?}", p.code, p.message, p.node))
                .collect();
            v
        })),
        WsDrawerTab::Code => hash_of(&(
            1u8,
            &s.path,
            s.key,
            &marked,
            s.good.as_ref().map_or(0, |g| g.key),
            visible / 2,
        )),
        WsDrawerTab::History => hash_of(&(
            2u8,
            &s.path,
            history.applied,
            history.labels.len(),
            history.labels.last().cloned(),
        )),
    }
    .max(2);
    if built.key != key {
        built.key = key;
        tools.problems = problems_now.clone();
        if let Ok(kids) = children.get(o.drawer_body) {
            for k in kids.iter() {
                commands.entity(k).despawn();
            }
        }
        match nodes_ui.drawer_tab {
            WsDrawerTab::Problems => {
                spawn_problems(&mut commands, &theme, o.drawer_body, &problems_now, &s.path);
            }
            WsDrawerTab::Code => {
                let view = code_view(s, focus.as_ref());
                built.first_marked = view.first_highlight();
                built.code_rows = code_rows(&view);
                built.code_scroll.clear();
                if view.lines.is_empty() {
                    spawn_empty_state(
                        &mut commands,
                        &theme,
                        o.drawer_body,
                        "nodes.drawer.empty.code",
                        Icon::Code,
                        "Nothing compiled yet",
                        "The generated WESL appears here once the graph compiles.",
                        None,
                    );
                } else {
                    let note = if view.stale {
                        "the graph has errors: the last version that compiled"
                    } else if view.marked.is_empty() {
                        "select a node to mark its lines"
                    } else {
                        "the selected node's lines are marked"
                    };
                    spawn_code(
                        &mut commands,
                        &theme,
                        o.drawer_body,
                        view.lines.len(),
                        note,
                        visible.max(2).min(view.lines.len()),
                    );
                }
            }
            WsDrawerTab::History => {
                spawn_history(&mut commands, &theme, o.drawer_body, &history);
            }
        }
    }
    // The Code window: starts at the first marked line (once per graph, source and selection).
    let scroll_key = format!("{}|{marked:?}|{}", s.path, built.code_rows.len());
    code_window(&mut built, &mut tables, &scroll_key);
}

/// The Code table's window: it starts at the first marked line once per graph, source and
/// selection, and shows the rows of the module it was scrolled to.
fn code_window(
    built: &mut Built,
    tables: &mut Query<(&mut VirtualTable, &mut VirtualTableData), With<CodeTable>>,
    scroll_key: &str,
) {
    let first_marked = built.first_marked;
    for (mut t, mut data) in tables.iter_mut() {
        if built.code_scroll != scroll_key
            && let Some(first) = first_marked
        {
            t.first = first.saturating_sub(3) as u64;
            built.code_scroll = scroll_key.to_string();
        }
        fill_window(&mut t, &mut data, &built.code_rows);
    }
}

/// A problem's buttons.
fn on_problem_button(
    ev: On<Activate>,
    selects: Query<&ProblemSelect>,
    fixes: Query<&ProblemFix>,
    editor: Res<GraphEditor>,
    mut tools: ResMut<NodesTools>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if let Ok(ProblemSelect(i)) = selects.get(ev.entity) {
        let (Some(p), Some(open)) = (
            tools.problems.get(*i).cloned(),
            editor.current().map(|s| s.path.clone()),
        ) else {
            return;
        };
        select_problem(&p, &open, &mut out, &mut ui, &mut tools);
    }
    if let Ok(ProblemFix(i)) = fixes.get(ev.entity)
        && let Some(p) = tools.problems.get(*i)
    {
        if let Some(f) = &p.fix {
            out.write(fix_command(f));
        }
    }
}

/// Selects (and frames) the node of the open graph, or opens the other file and selects it there.
fn select_problem(
    p: &Problem,
    open: &str,
    out: &mut MessageWriter<NodesPanelCommand>,
    ui: &mut MessageWriter<NodesUiCommand>,
    tools: &mut NodesTools,
) {
    match (&p.node, p.is_in(open)) {
        (Some(n), true) => {
            out.write(NodesPanelCommand::Select {
                nodes: vec![n.clone()],
                extend: false,
            });
            ui.write(NodesUiCommand::Frame { node: n.clone() });
        }
        (n, _) => {
            out.write(NodesPanelCommand::Open {
                path: p.file.clone(),
            });
            tools.pending = Some((p.file.clone(), n.clone()));
        }
    }
}

/// A click on a problem's row selects its node too.
fn on_problem_click(
    ev: On<PointerClick>,
    rows: Query<&ProblemRow>,
    editor: Res<GraphEditor>,
    mut tools: ResMut<NodesTools>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if ev.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    let Ok(ProblemRow(i)) = rows.get(ev.entity) else {
        return;
    };
    let (Some(p), Some(open)) = (
        tools.problems.get(*i).cloned(),
        editor.current().map(|s| s.path.clone()),
    ) else {
        return;
    };
    select_problem(&p, &open, &mut out, &mut ui, &mut tools);
}

/// A click on a history step jumps to it (one compile).
fn on_history_click(
    ev: On<PointerClick>,
    steps: Query<&HistoryStep>,
    editor: Res<GraphEditor>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if ev.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    let (Ok(HistoryStep(applied)), Some(path)) = (steps.get(ev.entity), editor.current_path())
    else {
        return;
    };
    out.write(InspectorCommand::UndoTo {
        scope: UndoScope::Graph(path.to_string()),
        applied: *applied,
    });
}

/// *Copy* puts the generated module on the clipboard.
fn on_copy(
    ev: On<Activate>,
    buttons: Query<(), With<CodeCopy>>,
    editor: Res<GraphEditor>,
    mut clipboard: ResMut<crate::widgets::kit::KitClipboard>,
    system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut toasts: Commands,
) {
    if !buttons.contains(ev.entity) {
        return;
    }
    let Some(good) = editor.current().and_then(|s| s.good.as_ref()) else {
        return;
    };
    let text = good.wesl.clone();
    clipboard.copy(&text, system.map(|c| c.into_inner()));
    toasts.trigger(crate::widgets::kit::ShowToast::info(
        "Copied the generated code",
        format!("{} lines on the clipboard.", text.lines().count()),
    ));
}

/// A Problems entry in another file was clicked: once that file is open, select the node.
pub(crate) fn finish_pending(
    mut tools: ResMut<NodesTools>,
    editor: Res<GraphEditor>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    let Some((file, node)) = tools.pending.clone() else {
        return;
    };
    if editor.current().is_some_and(|s| s.path == file) {
        tools.pending = None;
        if let Some(n) = node
            && editor.current().is_some_and(|s| s.graph.node(&n).is_some())
        {
            out.write(NodesPanelCommand::Select {
                nodes: vec![n.clone()],
                extend: false,
            });
            ui.write(NodesUiCommand::Frame { node: n });
        }
    }
}

/// Puts what a refused command said (a fix that cannot apply) on the status line.
pub(crate) fn report_outcome(
    editor: Res<GraphEditor>,
    mut tools: ResMut<NodesTools>,
    mut seen: Local<u64>,
) {
    if *seen == editor.generation {
        return;
    }
    *seen = editor.generation;
    let msg = match &editor.last {
        Some(prism_inspector_core::graph::Outcome::Rejected(m)) => Some(m.clone()),
        _ => None,
    };
    if tools.status != msg {
        tools.status = msg;
    }
}

pub(crate) fn build_observers(app: &mut App) {
    app.add_observer(on_problem_button)
        .add_observer(on_problem_click)
        .add_observer(on_history_click)
        .add_observer(on_copy);
}
