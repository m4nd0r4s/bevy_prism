//! The Nodes tab's tools (session G6, proposal §4.1): the selected node's controls (and the
//! selected group's or note's), the graph's properties and settings, the Problems list, the Code
//! view and the Save line. Everything here is data from `prism_inspector_core::graph`
//! ([`node_controls`], [`panel_control`], [`problems`], [`code_view`]) drawn with Feathers
//! controls (`widgets::node_canvas::controls`), and every edit is a [`NodesPanelCommand`].
//!
//! A section is rebuilt only when its **shape** changes (which controls exist, a choice's
//! selection, the list of problems): a number being dragged is never rebuilt under the pointer,
//! because its value is not part of the shape and the widget syncs to the model on its own.

use std::collections::BTreeSet;

use bevy::feathers::controls::OptionIndex;
use bevy::feathers::theme::ThemeBorderColor;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_asset::{GraphDiagnostics, NodeLibrary};
use prism_inspector_core::InspectorCommand;
use prism_inspector_core::graph::{
    Control, ControlKind, ControlTarget, Fix, GraphEditor, NodesPanelCommand, PgraphIndex, Pickers,
    PortList, Problem, PropertyPart, Session, SettingsPart, code_view, counts, edit_env,
    node_controls, panel_control, problems,
};
use prism_nodes::edit::{PROPERTY_KINDS, fresh_property_name, new_property};
use prism_nodes::{Property, Severity, Ty};

use super::{NodesSections, NodesUiCommand};
use crate::panels::{InspectorUi, Panel, clear};
use crate::theme::token;
use crate::widgets::controls::{button, select, selected_index};
use crate::widgets::node_canvas::controls::{shape, spawn_control};
use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};
use crate::widgets::virtual_table::{RowActivated, spawn_virtual_table};
use crate::widgets::{VirtualTable, VirtualTableData};

/// The tools' UI state.
#[derive(Resource, Default, Debug)]
pub struct NodesTools {
    /// The Code view is expanded.
    pub code_open: bool,
    /// The nodes the Code view highlights (`None`: the selection).
    pub code_focus: Option<BTreeSet<String>>,
    /// A Problems entry in another file was clicked: select this node once that file is open.
    pub pending: Option<(String, Option<String>)>,
    /// The kind of property the "Add property" row will add (an index into `PROPERTY_KINDS`).
    pub new_kind: usize,
    /// What the last click on a problem or a fix said (a refused fix says why).
    pub status: Option<String>,
    /// The sections folded away (`"properties"`, `"settings"`, `"problems"`, `"preview"`): a long
    /// Properties list no longer pushes Problems and Code out of the column (prism-c9z.66).
    pub collapsed: BTreeSet<String>,
    /// The Problems row that was clicked (its detail is shown under the list).
    pub problem_sel: Option<usize>,
}

/// The Code view's virtual table (every line of the module, only the visible ones are spawned).
#[derive(Component)]
pub struct CodeTable;

/// The Problems list's virtual table.
#[derive(Component)]
pub struct ProblemTable;

/// The detail card of the selected problem.
#[derive(Component)]
pub struct ProblemDetail;

/// Rows the Code view shows at once.
const CODE_ROWS: usize = 18;
/// Rows the Problems list shows at once.
const PROBLEM_ROWS: usize = 6;

/// The one-line status under the buttons ("unsaved", what the last save did).
#[derive(Component)]
pub struct SaveStatusText;

/// The line a click on a problem or a fix writes to.
#[derive(Component)]
pub struct ToolsStatusText;

/// A line of the Code view (`.0` is its 0-based index).
#[derive(Component, Clone, Copy, Debug)]
pub struct CodeLineText(pub usize);

const LABEL_W: f32 = 112.0;

/// A labeled row with a control.
fn field(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, c: &Control) -> Entity {
    let r = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Node {
            width: Val::Px(LABEL_W),
            overflow: Overflow::clip(),
            ..default()
        },
        text(
            fonts,
            c.label.clone(),
            if c.dimmed {
                TextStyle::Dim
            } else {
                TextStyle::Normal
            },
        ),
        ChildOf(r),
    ));
    let holder = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                ..row(4.0)
            },
            ChildOf(r),
        ))
        .id();
    spawn_control(commands, holder, c);
    r
}

fn header(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, s: impl Into<String>) {
    commands.spawn((text(fonts, s, TextStyle::Header), ChildOf(parent)));
}

/// A section's title with its fold button: "Hide" while it is open, "Show" while it is folded.
pub(crate) fn section_head(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    key: &'static str,
    title: impl Into<String>,
    collapsed: bool,
) -> Entity {
    let head = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                ..row(8.0)
            },
            ChildOf(parent),
        ))
        .id();
    commands.spawn((text(fonts, title, TextStyle::Header), ChildOf(head)));
    button(
        commands,
        head,
        if collapsed { "Show" } else { "Hide" },
        false,
    )
    .observe(move |_: On<Activate>, mut tools: ResMut<NodesTools>| {
        if !tools.collapsed.remove(key) {
            tools.collapsed.insert(key.to_string());
        }
    });
    head
}

fn send(cmd: NodesPanelCommand) -> impl Fn(On<Activate>, MessageWriter<NodesPanelCommand>) {
    move |_: On<Activate>, mut out: MessageWriter<NodesPanelCommand>| {
        out.write(cmd.clone());
    }
}

// ---------------------------------------------------------------------------------------------
// Section data: the targets each section lists, and their shapes
// ---------------------------------------------------------------------------------------------

/// The controls of the selection's section.
fn selected_controls(s: &Session, env: &prism_inspector_core::graph::EditEnv) -> Vec<Control> {
    let pickers = Pickers::default();
    if let Some(i) = s.selection.comment {
        return ["text"]
            .iter()
            .filter_map(|_| panel_control(s, &ControlTarget::CommentText { index: i }, &pickers))
            .collect();
    }
    if let Some(i) = s.selection.group {
        return [
            ControlTarget::GroupTitle { index: i },
            ControlTarget::GroupColor { index: i },
        ]
        .iter()
        .filter_map(|t| panel_control(s, t, &pickers))
        .collect();
    }
    if s.selection.nodes.len() == 1
        && let Some(id) = s.selection.nodes.iter().next()
    {
        let store = s.store(env);
        let ins = s.inputs_in(id, env, &store);
        return node_controls(s, id, &ins);
    }
    Vec::new()
}

/// The targets of one property's controls.
fn property_targets(p: &Property) -> Vec<ControlTarget> {
    let n = || p.name().to_string();
    let part = |part| ControlTarget::Prop { name: n(), part };
    let mut v = vec![ControlTarget::PropName { name: n() }];
    match p {
        Property::Param { ty, .. } => {
            v.push(part(PropertyPart::Type));
            v.push(part(PropertyPart::Default));
            if *ty == Ty::F32 {
                v.push(part(PropertyPart::Min));
                v.push(part(PropertyPart::Max));
            }
        }
        Property::Instance { .. } => {
            v.push(part(PropertyPart::Type));
            v.push(part(PropertyPart::Default));
        }
        Property::Texture { .. } => {
            v.push(part(PropertyPart::Dim));
            v.push(part(PropertyPart::Optional));
        }
        Property::Variant { .. } => {
            v.push(part(PropertyPart::Type));
            v.push(part(PropertyPart::Values));
            v.push(part(PropertyPart::Default));
        }
        Property::Global { .. } => v.push(part(PropertyPart::Members)),
        // The tables of a particle module are the host's: only the name and the type of a curve.
        Property::Curve { .. } | Property::Gradient { .. } => {}
    }
    v
}

/// The settings the section lists.
fn setting_targets() -> Vec<ControlTarget> {
    use SettingsPart as P;
    [
        P::Model,
        P::LightGraph,
        P::LightModule,
        P::Blend,
        P::Cutoff,
        P::Cull,
        P::DoubleSided,
        P::Prepass,
        P::Shadows,
        P::Oit,
        P::ReadsSceneColor,
        P::Fog,
        P::DepthWrite,
        P::DepthTest,
        P::RenderMethod,
        P::SortBias,
        P::Feature("clearcoat"),
        P::Feature("anisotropy"),
        P::Feature("transmission"),
        P::Feature("subsurface"),
        P::NormalSpace,
    ]
    .into_iter()
    .map(|part| ControlTarget::Setting { part })
    .collect()
}

fn shapes(list: &[Control]) -> String {
    list.iter()
        .map(|c| format!("{:?}{}", c.target, shape(c)))
        .collect::<Vec<_>>()
        .join(";")
}

// ---------------------------------------------------------------------------------------------
// Builders
// ---------------------------------------------------------------------------------------------

fn build_selected(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    s: &Session,
    controls: &[Control],
) {
    if let Some(i) = s.selection.comment {
        header(commands, fonts, parent, format!("Note {}", i + 1));
        for c in controls {
            field(commands, fonts, parent, c);
        }
        let bar = commands.spawn((row(6.0), ChildOf(parent))).id();
        button(commands, bar, "Delete note", false)
            .observe(send(NodesPanelCommand::DeleteComment { index: i }));
        return;
    }
    if let Some(i) = s.selection.group {
        header(commands, fonts, parent, format!("Group {}", i + 1));
        for c in controls {
            field(commands, fonts, parent, c);
        }
        let bar = commands.spawn((row(6.0), ChildOf(parent))).id();
        button(commands, bar, "Ungroup", false)
            .observe(send(NodesPanelCommand::Ungroup { index: i }));
        return;
    }
    match s.selection.nodes.len() {
        0 => {
            commands.spawn((
                text(
                    fonts,
                    "Select a node to edit its controls (click a node, or a problem).",
                    TextStyle::Dim,
                ),
                ChildOf(parent),
            ));
        }
        1 => {
            let id = s.selection.nodes.iter().next().cloned().unwrap_or_default();
            let op = s.graph.node(&id).map_or("", |n| n.op.name());
            header(commands, fonts, parent, format!("Node `{id}` · {op}"));
            for c in controls {
                let r = field(commands, fonts, parent, c);
                // An inline constant can become a property of its own.
                if let ControlTarget::Input { node, port } = &c.target
                    && !c.dimmed
                    && !matches!(c.kind, ControlKind::Bool { .. })
                {
                    let (node, port) = (node.clone(), port.clone());
                    button(commands, r, "→ param", false).observe(send(
                        NodesPanelCommand::Promote {
                            node,
                            port: Some(port),
                        },
                    ));
                }
            }
            let bar = commands.spawn((row(6.0), ChildOf(parent))).id();
            if s.graph
                .node(&id)
                .is_some_and(|n| matches!(n.op, prism_nodes::Op::Const(_)))
            {
                button(commands, bar, "Promote to property", true).observe(send(
                    NodesPanelCommand::Promote {
                        node: id.clone(),
                        port: None,
                    },
                ));
            }
            let sel = id.clone();
            button(commands, bar, "Show code", false).observe(
                move |_: On<Activate>, mut ui: MessageWriter<NodesUiCommand>| {
                    ui.write(NodesUiCommand::ShowCode {
                        node: Some(sel.clone()),
                    });
                },
            );
            let sel = id;
            button(commands, bar, "Frame", false).observe(
                move |_: On<Activate>, mut ui: MessageWriter<NodesUiCommand>| {
                    ui.write(NodesUiCommand::Frame { node: sel.clone() });
                },
            );
        }
        n => {
            header(commands, fonts, parent, format!("{n} nodes selected"));
            let bar = commands.spawn((row(6.0), ChildOf(parent))).id();
            let nodes: Vec<String> = s.selection.nodes.iter().cloned().collect();
            button(commands, bar, "Group (Cmd+G)", false).observe(send(NodesPanelCommand::Group {
                nodes,
                title: "Group".into(),
            }));
            button(commands, bar, "Duplicate (Cmd+D)", false)
                .observe(send(NodesPanelCommand::Duplicate));
            button(commands, bar, "Copy", false).observe(send(NodesPanelCommand::Copy));
            button(commands, bar, "Cut", false).observe(send(NodesPanelCommand::Cut));
        }
    }
}

fn build_properties(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    s: &Session,
    pickers: &Pickers,
    collapsed: bool,
) {
    section_head(
        commands,
        fonts,
        parent,
        "properties",
        "Properties",
        collapsed,
    );
    if collapsed {
        return;
    }
    if s.graph.properties.is_empty() {
        commands.spawn((text(fonts, "(none)", TextStyle::Dim), ChildOf(parent)));
    }
    for p in &s.graph.properties {
        let card = commands
            .spawn((
                Node {
                    padding: UiRect::all(Val::Px(5.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..column(2.0)
                },
                bg(bevy::feathers::tokens::SUBPANE_BODY_BG),
                ChildOf(parent),
            ))
            .id();
        for (i, t) in property_targets(p).iter().enumerate() {
            let Some(c) = panel_control(s, t, pickers) else {
                continue;
            };
            let r = field(commands, fonts, card, &c);
            if i == 0 {
                // The row of the name: its kind and the delete button.
                commands.spawn((text(fonts, p.kind_name(), TextStyle::MonoDim), ChildOf(r)));
                let name = p.name().to_string();
                button(commands, r, "×", false)
                    .observe(send(NodesPanelCommand::RemoveProperty { name }));
            }
        }
    }
    let add = commands.spawn((row(6.0), ChildOf(parent))).id();
    if s.graph.host.is_some() {
        button(commands, add, "Fill from host", false)
            .observe(send(NodesPanelCommand::FillFromHost));
    }
    let kinds: Vec<String> = PROPERTY_KINDS.iter().map(|k| k.to_string()).collect();
    select(commands, add, &kinds, 0).observe(
        |ev: On<ValueChange<Entity>>, rows: Query<&OptionIndex>, mut tools: ResMut<NodesTools>| {
            if let Some(i) = selected_index(&rows, ev.value) {
                tools.new_kind = i;
            }
        },
    );
    button(commands, add, "Add property", true).observe(
        |_: On<Activate>,
         tools: Res<NodesTools>,
         editor: Res<GraphEditor>,
         mut out: MessageWriter<NodesPanelCommand>| {
            let (Some(s), Some(kind)) = (editor.current(), PROPERTY_KINDS.get(tools.new_kind))
            else {
                return;
            };
            let name = fresh_property_name(&s.graph, &kind.to_ascii_lowercase());
            if let Some(property) = new_property(kind, &name, Ty::F32) {
                out.write(NodesPanelCommand::AddProperty {
                    property: Box::new(property),
                });
            }
        },
    );
}

fn build_settings(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    controls: &[Control],
    collapsed: bool,
) {
    section_head(commands, fonts, parent, "settings", "Settings", collapsed);
    if collapsed {
        return;
    }
    for c in controls {
        field(commands, fonts, parent, c);
    }
}

/// The one-line text of a problem's message (a table cell).
fn one_line(m: &str, max: usize) -> String {
    let line = m.lines().next().unwrap_or("");
    if line.chars().count() > max {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        line.to_string()
    }
}

fn problem_rows(list: &[Problem]) -> Vec<Vec<String>> {
    list.iter()
        .map(|p| {
            vec![
                if p.severity == Severity::Error {
                    "error"
                } else {
                    "warn"
                }
                .to_string(),
                p.code.clone(),
                match (&p.node, &p.port) {
                    (Some(n), Some(port)) => format!("{n}.{port}"),
                    (Some(n), None) => n.clone(),
                    _ => "file".to_string(),
                },
                one_line(&p.message, 120),
            ]
        })
        .collect()
}

/// Does what the old "Select ..." button did for a Problems row: selects (and frames) the node of
/// the open graph, or opens the other file and selects it there.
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

fn build_problems(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    list: &[Problem],
    open: &str,
    collapsed: bool,
) {
    let (e, w) = counts(list);
    section_head(
        commands,
        fonts,
        parent,
        "problems",
        format!("Problems ({e} errors, {w} warnings)"),
        collapsed,
    );
    if collapsed {
        return;
    }
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        ToolsStatusText,
        ChildOf(parent),
    ));
    if list.is_empty() {
        commands.spawn((text(fonts, "no problems", TextStyle::Dim), ChildOf(parent)));
        return;
    }
    // A virtual list: every problem is a row, only the visible ones exist (prism-c9z.66). A click
    // selects the node; the selected problem's detail is under the list.
    let table = spawn_virtual_table(
        commands,
        fonts,
        parent,
        &["", "code", "at", "message"],
        &[44.0, 96.0, 130.0],
        list.len() as u64,
        list.len().min(PROBLEM_ROWS),
    );
    let (items, here) = (list.to_vec(), open.to_string());
    commands.entity(table).insert(ProblemTable).observe(
        move |ev: On<RowActivated>,
              mut out: MessageWriter<NodesPanelCommand>,
              mut ui: MessageWriter<NodesUiCommand>,
              mut tools: ResMut<NodesTools>| {
            if let Some(p) = items.get(ev.row as usize) {
                select_problem(p, &here, &mut out, &mut ui, &mut tools);
                tools.problem_sel = Some(ev.row as usize);
            }
        },
    );
    commands.spawn((
        Node {
            padding: UiRect::all(Val::Px(4.0)),
            ..column(3.0)
        },
        ProblemDetail,
        ChildOf(parent),
    ));
}

/// The detail card of problem `p`: the whole message, the help and the buttons.
fn build_problem_detail(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    p: &Problem,
) {
    let card = commands
        .spawn((
            Node {
                padding: UiRect::all(Val::Px(4.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                border: UiRect::left(Val::Px(3.0)),
                ..column(2.0)
            },
            bg(bevy::feathers::tokens::SUBPANE_BODY_BG),
            ThemeBorderColor(if p.is_error() {
                token::STATUS_ERROR
            } else {
                token::STATUS_WARNING
            }),
            ChildOf(parent),
        ))
        .id();
    let head = format!(
        "{} {}",
        if p.severity == Severity::Error {
            "error"
        } else {
            "warning"
        },
        p.code
    );
    commands.spawn((text(fonts, head, TextStyle::MonoDim), ChildOf(card)));
    // (A width, so a long message wraps inside the card.)
    let wrap = Node {
        width: Val::Percent(100.0),
        ..default()
    };
    let wrapped = TextLayout {
        linebreak: LineBreak::WordBoundary,
        ..default()
    };
    commands
        .spawn((
            wrap.clone(),
            text(fonts, p.message.clone(), TextStyle::Normal),
            ChildOf(card),
        ))
        .insert(wrapped);
    if let Some(h) = &p.help {
        commands
            .spawn((
                wrap,
                text(fonts, format!("help: {h}"), TextStyle::Dim),
                ChildOf(card),
            ))
            .insert(wrapped);
    }
    let bar = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(3.0),
                ..row(5.0)
            },
            ChildOf(card),
        ))
        .id();
    let (file, line, col) = (p.file.clone(), p.line.max(1), p.col.max(1));
    button(commands, bar, &format!("Open {}", p.location()), false).observe(
        move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::OpenInEditor {
                file: file.clone().into(),
                line,
                col,
            });
        },
    );
    match &p.fix {
        Some(Fix::RouteThroughCustom { node }) => {
            let node = node.clone();
            button(commands, bar, "Route through custom", true)
                .observe(send(NodesPanelCommand::RouteThroughCustom { node }));
        }
        Some(Fix::SetNormalSpaceWorld) => {
            button(commands, bar, "Set normal space: World", true).observe(send(
                NodesPanelCommand::SetNormalSpace {
                    space: prism_nodes::NormalSpace::World,
                },
            ));
        }
        None => {}
    }
}

fn build_code(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    s: &Session,
    open: bool,
    focus: Option<&BTreeSet<String>>,
) {
    let head = commands.spawn((row(8.0), ChildOf(parent))).id();
    commands.spawn((text(fonts, "Code", TextStyle::Header), ChildOf(head)));
    button(
        commands,
        head,
        if open { "Hide" } else { "Show code" },
        false,
    )
    .observe(|_: On<Activate>, mut ui: MessageWriter<NodesUiCommand>| {
        ui.write(NodesUiCommand::ToggleCode);
    });
    if !open {
        return;
    }
    let view = code_view(s, focus);
    if view.lines.is_empty() {
        commands.spawn((
            text(fonts, "(nothing compiled yet)", TextStyle::Dim),
            ChildOf(parent),
        ));
        return;
    }
    let note = if view.stale {
        "the graph has errors: this is the last version that compiled"
    } else if view.marked.is_empty() {
        "the generated module (select a node to mark its lines)"
    } else {
        "lines of the selected node (and the nodes merged with it) are marked"
    };
    commands.spawn((text(fonts, note, TextStyle::Dim), ChildOf(parent)));
    // A virtual list of every line of the module (prism-c9z.66): only the visible rows exist, the
    // marked lines carry a bar in the first column, and `update_tools` scrolls to the first one.
    let table = spawn_virtual_table(
        commands,
        fonts,
        parent,
        &["", "#", "code"],
        &[14.0, 36.0],
        view.lines.len() as u64,
        CODE_ROWS.min(view.lines.len()),
    );
    commands.entity(table).insert(CodeTable);
}

/// The rows of the Code table: a bar for a marked line, the number, the text.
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

// ---------------------------------------------------------------------------------------------
// The system
// ---------------------------------------------------------------------------------------------

/// What each section was last built for.
#[derive(Default)]
pub(crate) struct Built {
    selected: String,
    properties: String,
    settings: String,
    problems: Vec<Problem>,
    problems_for: Option<String>,
    problems_key: (u64, u64, u64),
    problems_fold: bool,
    code: String,
    /// The rows of the tables (the visible window is copied out of them every frame).
    code_rows: Vec<Vec<String>>,
    problem_rows: Vec<Vec<String>>,
    /// Which graph, marks and source the Code table was last scrolled for.
    code_scroll: String,
    /// The first marked line of the Code view.
    first_marked: Option<usize>,
    /// What the problem detail was built for.
    detail: (Option<usize>, usize),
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

/// Rebuilds the sections whose shape changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_tools(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    editor: Res<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    diagnostics: Option<Res<GraphDiagnostics>>,
    fonts: Res<InspectorFonts>,
    tools: Res<NodesTools>,
    sections: Query<&NodesSections>,
    children: Query<&Children>,
    mut texts: ParamSet<(
        Query<&mut Text, With<SaveStatusText>>,
        Query<&mut Text, With<ToolsStatusText>>,
    )>,
    mut tables: Query<(
        &mut VirtualTable,
        &mut VirtualTableData,
        Has<CodeTable>,
        Has<ProblemTable>,
    )>,
    details: Query<Entity, With<ProblemDetail>>,
    mut built: Local<Built>,
    mut epoch: Local<u32>,
) {
    if ui.panel != Panel::Nodes || !ui.open {
        return;
    }
    let Some(detail) = ui.details(Panel::Nodes) else {
        return;
    };
    if ui.rebuilt(Panel::Nodes, &mut epoch) {
        *built = Built::default();
    }
    let Ok(sec) = sections.get(detail) else {
        return;
    };
    let Some(s) = editor.current() else {
        if !built.selected.is_empty() || built.problems_for.is_some() {
            for e in [
                sec.node,
                sec.properties,
                sec.settings,
                sec.problems,
                sec.code,
            ] {
                clear(&mut commands, &children, e);
            }
            *built = Built::default();
        }
        return;
    };
    let env = edit_env(&editor, &index, library.as_deref());
    let pickers = Pickers::of(&index);
    let lib_gen = library.as_ref().map_or(0, |l| l.generation());

    // The status lines.
    let save_line = {
        let mut line = String::new();
        line.push_str(&format!("{} ", s.path));
        line.push_str(if s.dirty() { "· unsaved" } else { "· saved" });
        if editor.paused {
            line.push_str(" · compile paused");
        } else if s.has_pending() {
            line.push_str(" · applying...");
        }
        if let Some(n) = &s.notice {
            line.push_str(&format!("\n{n}"));
        }
        line
    };
    if let Ok(mut t) = texts.p0().single_mut()
        && t.0 != save_line
    {
        t.0 = save_line;
    }
    if let Ok(mut t) = texts.p1().single_mut() {
        let want = tools.status.clone().unwrap_or_default();
        if t.0 != want {
            t.0 = want;
        }
    }

    // The selected node (or group, or note).
    let sel_controls = selected_controls(s, &env);
    let key = format!(
        "{}|{:?}|{:?}|{:?}|{}",
        s.path,
        s.selection.nodes,
        s.selection.comment,
        s.selection.group,
        shapes(&sel_controls)
    );
    if built.selected != key {
        built.selected = key;
        clear(&mut commands, &children, sec.node);
        build_selected(&mut commands, &fonts, sec.node, s, &sel_controls);
    }

    // The properties and the settings.
    let prop_key = format!(
        "{}|{}|{}",
        s.path,
        tools.collapsed.contains("properties"),
        s.graph
            .properties
            .iter()
            .flat_map(property_targets)
            .filter_map(|t| panel_control(s, &t, &pickers))
            .map(|c| format!("{:?}{}", c.target, shape(&c)))
            .collect::<Vec<_>>()
            .join(";")
            + &s.graph
                .properties
                .iter()
                .map(|p| p.name().to_string())
                .collect::<Vec<_>>()
                .join(",")
    );
    if built.properties != prop_key {
        built.properties = prop_key;
        clear(&mut commands, &children, sec.properties);
        build_properties(
            &mut commands,
            &fonts,
            sec.properties,
            s,
            &pickers,
            tools.collapsed.contains("properties"),
        );
    }
    // The ports of a subgraph and the attributes of a particle graph are text, next to the name.
    let kind_targets = PortList::of(&s.graph)
        .iter()
        .map(|&list| ControlTarget::Ports { list });
    let mut setting_controls: Vec<Control> = [ControlTarget::GraphName]
        .into_iter()
        .chain(kind_targets)
        .chain(setting_targets())
        .filter_map(|t| panel_control(s, &t, &pickers))
        .collect();
    setting_controls.sort_by_key(|c| {
        !matches!(
            c.target,
            ControlTarget::GraphName | ControlTarget::Ports { .. }
        )
    });
    let set_key = format!(
        "{}|{}|{}",
        s.path,
        tools.collapsed.contains("settings"),
        shapes(&setting_controls)
    );
    if built.settings != set_key {
        built.settings = set_key;
        clear(&mut commands, &children, sec.settings);
        build_settings(
            &mut commands,
            &fonts,
            sec.settings,
            &setting_controls,
            tools.collapsed.contains("settings"),
        );
    }

    // The Problems list: recomputed when something it reads changed.
    let fold = tools.collapsed.contains("problems");
    let pkey = (editor.generation, index.generation, lib_gen);
    let gd_changed = diagnostics.as_ref().is_some_and(|d| d.is_changed());
    let fold_changed = built.problems_fold != fold;
    if built.problems_key != pkey
        || gd_changed
        || fold_changed
        || built.problems_for.as_deref() != Some(&s.path)
    {
        built.problems_key = pkey;
        built.problems_fold = fold;
        let list = problems(&editor, &index, diagnostics.as_deref(), library.as_deref());
        if built.problems != list || fold_changed || built.problems_for.as_deref() != Some(&s.path)
        {
            built.problems = list;
            built.problem_rows = problem_rows(&built.problems);
            built.problems_for = Some(s.path.clone());
            built.detail = (None, usize::MAX);
            clear(&mut commands, &children, sec.problems);
            build_problems(
                &mut commands,
                &fonts,
                sec.problems,
                &built.problems,
                &s.path,
                fold,
            );
        }
    }
    // The detail of the selected problem (rebuilt alone: the list keeps its scroll).
    let sel = tools.problem_sel.filter(|i| *i < built.problems.len());
    let want = (sel, built.problems.len());
    if built.detail != want {
        built.detail = want;
        for d in &details {
            clear(&mut commands, &children, d);
            if let Some(p) = sel.and_then(|i| built.problems.get(i)) {
                build_problem_detail(&mut commands, &fonts, d, p);
            }
        }
    }

    // The Code view.
    let focus = tools.code_focus.clone();
    let marked = focus.clone().unwrap_or_else(|| s.selection.nodes.clone());
    let code_key = format!(
        "{}|{}|{:?}|{:?}|{}",
        s.path,
        tools.code_open,
        s.key,
        marked,
        s.good.as_ref().map_or(0, |g| g.key)
    );
    if built.code != code_key {
        built.code = code_key;
        let view = tools.code_open.then(|| code_view(s, focus.as_ref()));
        built.first_marked = view
            .as_ref()
            .and_then(|v| v.lines.iter().position(|l| l.highlighted));
        built.code_rows = view.as_ref().map(code_rows).unwrap_or_default();
        built.code_scroll.clear();
        clear(&mut commands, &children, sec.code);
        build_code(
            &mut commands,
            &fonts,
            sec.code,
            s,
            tools.code_open,
            focus.as_ref(),
        );
    }
    // The tables show the window the user scrolled to; the Code table starts at the first marked
    // line (once per graph, source and selection).
    let first_marked = built.first_marked;
    let scroll_key = format!("{}|{marked:?}|{}", s.path, built.code_rows.len());
    for (mut t, mut data, is_code, is_problems) in &mut tables {
        if is_code {
            if built.code_scroll != scroll_key
                && let Some(first) = first_marked
            {
                t.first = first.saturating_sub(3) as u64;
                built.code_scroll = scroll_key.clone();
            }
            fill_window(&mut t, &mut data, &built.code_rows);
        } else if is_problems {
            fill_window(&mut t, &mut data, &built.problem_rows);
        }
    }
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

/// Puts what a refused command said (a fix that cannot apply) on the Problems line.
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
