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
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_asset::{GraphDiagnostics, NodeLibrary};
use prism_inspector_core::InspectorCommand;
use prism_inspector_core::graph::{
    Control, ControlKind, ControlTarget, Fix, GraphEditor, NodesPanelCommand, PgraphIndex, Pickers,
    Problem, PropertyPart, Session, SettingsPart, code_view, counts, edit_env, node_controls,
    panel_control, problems,
};
use prism_nodes::edit::{PROPERTY_KINDS, fresh_property_name, new_property};
use prism_nodes::{Property, Severity, Ty};

use super::{NodesSections, NodesUiCommand};
use crate::panels::{InspectorUi, Panel, clear};
use crate::widgets::controls::{button, select, selected_index};
use crate::widgets::node_canvas::controls::{shape, spawn_control};
use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};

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
}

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
        Property::Global { .. } => {}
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
) {
    header(commands, fonts, parent, "Properties");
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
        if let Property::Global { fields, .. } = p {
            let list = fields
                .iter()
                .map(|(n, t)| format!("{n}: {}", t.name()))
                .collect::<Vec<_>>()
                .join(", ");
            commands.spawn((
                text(fonts, format!("members: {list}"), TextStyle::MonoDim),
                ChildOf(card),
            ));
        }
    }
    let add = commands.spawn((row(6.0), ChildOf(parent))).id();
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
) {
    header(commands, fonts, parent, "Settings");
    for c in controls {
        field(commands, fonts, parent, c);
    }
}

fn build_problems(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    list: &[Problem],
    open: &str,
) {
    let (e, w) = counts(list);
    header(
        commands,
        fonts,
        parent,
        format!("Problems ({e} errors, {w} warnings)"),
    );
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        ToolsStatusText,
        ChildOf(parent),
    ));
    if list.is_empty() {
        commands.spawn((text(fonts, "no problems", TextStyle::Dim), ChildOf(parent)));
    }
    for p in list.iter().take(60) {
        let card = commands
            .spawn((
                Node {
                    padding: UiRect::all(Val::Px(4.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    border: UiRect::left(Val::Px(3.0)),
                    ..column(2.0)
                },
                bg(bevy::feathers::tokens::SUBPANE_BODY_BG),
                BorderColor::all(if p.is_error() {
                    Color::srgb(0.95, 0.3, 0.3)
                } else {
                    Color::srgb(0.95, 0.75, 0.3)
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
            .insert(wrapped.clone());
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
        let target = match (&p.node, &p.port) {
            (Some(n), Some(port)) => format!("node `{n}`, port `{port}`"),
            (Some(n), None) => format!("node `{n}`"),
            _ => "file".to_string(),
        };
        let (file, node, here) = (p.file.clone(), p.node.clone(), p.is_in(open));
        button(commands, bar, &format!("Select {target}"), p.node.is_some()).observe(
            move |_: On<Activate>,
                  mut out: MessageWriter<NodesPanelCommand>,
                  mut ui: MessageWriter<NodesUiCommand>,
                  mut tools: ResMut<NodesTools>| {
                match (&node, here) {
                    (Some(n), true) => {
                        out.write(NodesPanelCommand::Select {
                            nodes: vec![n.clone()],
                            extend: false,
                        });
                        ui.write(NodesUiCommand::Frame { node: n.clone() });
                    }
                    (n, _) => {
                        // Another file: open it, then select the node there.
                        out.write(NodesPanelCommand::Open { path: file.clone() });
                        tools.pending = Some((file.clone(), n.clone()));
                    }
                }
            },
        );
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
        if let Some(Fix::RouteThroughCustom { node }) = &p.fix {
            let node = node.clone();
            button(commands, bar, "Route through custom", true)
                .observe(send(NodesPanelCommand::RouteThroughCustom { node }));
        }
    }
    if list.len() > 60 {
        commands.spawn((
            text(
                fonts,
                format!("... and {} more", list.len() - 60),
                TextStyle::Dim,
            ),
            ChildOf(parent),
        ));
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
    let body = commands
        .spawn((
            Node {
                padding: UiRect::all(Val::Px(4.0)),
                ..column(0.0)
            },
            bg(bevy::feathers::tokens::SUBPANE_BODY_BG),
            ChildOf(parent),
        ))
        .id();
    for (i, l) in view.lines.iter().enumerate().take(500) {
        let line = commands
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(3.0), Val::Px(0.0)),
                    ..row(8.0)
                },
                BackgroundColor(if l.highlighted {
                    Color::srgba(0.35, 0.6, 1.0, 0.28)
                } else {
                    Color::NONE
                }),
                CodeLineText(i),
                ChildOf(body),
            ))
            .id();
        commands.spawn((
            Node {
                width: Val::Px(28.0),
                ..default()
            },
            text(fonts, format!("{}", i + 1), TextStyle::MonoDim),
            ChildOf(line),
        ));
        commands.spawn((
            text(
                fonts,
                if l.text.is_empty() {
                    " ".to_string()
                } else {
                    l.text.clone()
                },
                if l.highlighted {
                    TextStyle::Mono
                } else {
                    TextStyle::MonoDim
                },
            ),
            ChildOf(line),
        ));
    }
    if view.lines.len() > 500 {
        commands.spawn((
            text(
                fonts,
                format!("... {} more lines", view.lines.len() - 500),
                TextStyle::Dim,
            ),
            ChildOf(parent),
        ));
    }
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
    code: String,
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
    mut built: Local<Built>,
) {
    if ui.panel != Panel::Nodes || !ui.open {
        return;
    }
    let Some(detail) = ui.details(Panel::Nodes) else {
        return;
    };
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
        "{}|{}",
        s.path,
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
        build_properties(&mut commands, &fonts, sec.properties, s, &pickers);
    }
    let mut setting_controls: Vec<Control> = [ControlTarget::GraphName]
        .into_iter()
        .chain(setting_targets())
        .filter_map(|t| panel_control(s, &t, &pickers))
        .collect();
    setting_controls.sort_by_key(|c| !matches!(c.target, ControlTarget::GraphName));
    let set_key = format!("{}|{}", s.path, shapes(&setting_controls));
    if built.settings != set_key {
        built.settings = set_key;
        clear(&mut commands, &children, sec.settings);
        build_settings(&mut commands, &fonts, sec.settings, &setting_controls);
    }

    // The Problems list: recomputed when something it reads changed.
    let pkey = (editor.generation, index.generation, lib_gen);
    let gd_changed = diagnostics.as_ref().is_some_and(|d| d.is_changed());
    if built.problems_key != pkey || gd_changed || built.problems_for.as_deref() != Some(&s.path) {
        built.problems_key = pkey;
        let list = problems(&editor, &index, diagnostics.as_deref(), library.as_deref());
        if built.problems != list || built.problems_for.as_deref() != Some(&s.path) {
            built.problems = list;
            built.problems_for = Some(s.path.clone());
            clear(&mut commands, &children, sec.problems);
            build_problems(
                &mut commands,
                &fonts,
                sec.problems,
                &built.problems,
                &s.path,
            );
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
