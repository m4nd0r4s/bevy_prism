//! The **selection inspector** (§4.6, §5.1): one panel that follows the selection, in the Nodes page
//! of the zone under the main preview.
//!
//! | Selection | What it shows |
//! |---|---|
//! | nothing (or the **Graph** tab) | the graph's settings, in categories: Graph, Surface, Pipeline, Depth and fog, Features |
//! | a node | a header card (category icon, name, kind), **Pin preview**, **Show code**, **Promote**; categories **Node** (label, value, preview), **Inputs** (each port: its inline constant or its source, and the conversion), **Generated code**, **Used by**, **Graph settings** |
//! | several nodes | the shared actions: group, duplicate, copy, cut |
//! | a group, a note | title and color; the text |
//! | a wire | its type, its ends and the conversion |
//! | a property of the blackboard | its kind, name, type, default, range, who uses it, delete |
//!
//! The rows are the kit's `Category` and `PropertyRow`; the value controls are the graph's own
//! (`widgets::node_canvas::controls`, the ones the node boxes use), which follow the model and send
//! `NodesPanelCommand`s. The panel is rebuilt when the **shape** of what it shows changes (the
//! selection, which controls exist, a choice), never for a value: a number being dragged is not
//! rebuilt under the pointer.

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use bevy::window::SystemCursorIcon;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    Control, ControlKind, ControlTarget, GraphEditor, GraphPreviews, NodesPanelCommand,
    PgraphIndex, Pickers, PortList, PreviewCommand, PropertyPart, Session, SettingsPart,
    ThumbShape, ThumbSize, edit_env, node_controls, panel_control,
};
use prism_inspector_core::{InspectorModel, UndoScope};
use prism_nodes::{Property, Ty};

use super::blackboard::used_by;
use super::graphs::NodesPage;
use super::workspace::{InspectorTab, WsDrawerTab};
use super::{NodesUi, NodesUiCommand, graph_title};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::panels::{InspectorUi, Panel};
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::{focusable, inert, tid};
use crate::widgets::kit::row::{Builder, RowInit, spawn_property_row};
use crate::widgets::kit::{
    ButtonKind, CategoryToggled, ChipButton, ChipTone, Tooltip, spawn_button, spawn_category,
    spawn_chip, spawn_chip_button,
};
use crate::widgets::node_canvas::controls::{shape, spawn_control};
use crate::widgets::node_canvas::node::category_of;

/// A tab of the inspector.
#[derive(Component, Clone, Copy, Debug)]
pub struct InspectorTabButton(pub InspectorTab);

/// The underline of a tab.
#[derive(Component, Clone, Copy, Debug)]
pub struct InspectorUnderline(pub InspectorTab);

/// The area the shown selection is built in.
#[derive(Component)]
pub struct InspectorContent;

/// What an action button of the inspector does.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum InspectorAction {
    /// Pins (or unpins) the node on the main preview.
    Pin(String),
    /// Opens the Code tab on the node.
    ShowCode(String),
    /// Frames the node on the canvas.
    Frame(String),
    /// A constant node becomes a property.
    PromoteNode(String),
    /// An input's constant becomes a property.
    PromoteInput(String, String),
    /// Groups the nodes.
    Group(Vec<String>),
    /// Duplicate.
    Duplicate,
    /// Copy.
    Copy,
    /// Cut.
    Cut,
    /// Ungroup.
    Ungroup(usize),
    /// Delete a note.
    DeleteNote(usize),
    /// Selects the nodes that use the property.
    SelectUsers(String),
    /// Deletes the property.
    DeleteProperty(String),
    /// Deletes the selected wires.
    DeleteWire,
    /// Switches to the Graph tab.
    GraphTab,
    /// Opens the node's menu (rename, mute, documentation, promote).
    NodeMenu(String),
    /// The node's documentation.
    Docs(String),
}

/// What the reset arrow of an inspector row puts back (the row's control).
#[derive(Component, Clone, Debug)]
pub struct ResetTarget(pub ControlTarget);

/// The reset arrow of a row of the node inspector: the control's default is no label, not muted,
/// and no constant on the port (the port's own default then applies).
fn on_row_reset(
    ev: On<crate::widgets::kit::row::RowAction>,
    targets: Query<&ResetTarget>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    if ev.id.as_ref() != "reset" {
        return;
    }
    let Ok(ResetTarget(t)) = targets.get(ev.entity) else {
        return;
    };
    match t {
        ControlTarget::Label { node } => {
            out.write(NodesPanelCommand::SetLabel {
                node: node.clone(),
                label: None,
            });
        }
        ControlTarget::Mute { node } => {
            out.write(NodesPanelCommand::SetMute {
                nodes: vec![node.clone()],
                mute: false,
            });
        }
        ControlTarget::Input { node, port } => {
            out.write(NodesPanelCommand::Disconnect {
                to: prism_inspector_core::graph::Target::new(node, port),
            });
        }
        _ => {}
    }
}

/// A button of a node's preview row: eye, size or shape.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum PreviewChoice {
    /// The eye.
    Eye(String),
    /// Small or large.
    Size(String, ThumbSize),
    /// Quad or sphere.
    Shape(String, ThumbShape),
}

/// What the panel was built for.
#[derive(Default)]
pub(crate) struct Built {
    key: u64,
    epoch: u32,
    root: Option<Entity>,
}

/// Builds the tabs and the content area (once, with the page).
pub(crate) fn attach(world: &mut World) {
    let Some(detail) = world.resource::<InspectorUi>().details(Panel::Nodes) else {
        return;
    };
    let Some(page) = world.get::<NodesPage>(detail).copied() else {
        return;
    };
    let theme = world.resource::<PrismTheme>().clone();
    let mut q = bevy::ecs::world::CommandQueue::default();
    {
        let mut c = Commands::new(&mut q, world);
        let root = c
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(100.0),
                    border: UiRect::top(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(theme.color(token::BORDER_SUBTLE)),
                tid("nodes.inspector"),
                ChildOf(page.side),
                Name::new("prism_inspector: selection inspector"),
            ))
            .id();
        let bar = c
            .spawn((
                Node {
                    height: Val::Px(36.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Stretch,
                    padding: UiRect::horizontal(Val::Px(10.0)),
                    column_gap: Val::Px(4.0),
                    border: UiRect::bottom(Val::Px(1.0)),
                    ..default()
                },
                BorderColor::all(theme.color(token::BORDER_SUBTLE)),
                ChildOf(root),
            ))
            .id();
        for (t, label) in [(InspectorTab::Node, "Node"), (InspectorTab::Graph, "Graph")] {
            let b = c
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        padding: UiRect::horizontal(Val::Px(10.0)),
                        ..default()
                    },
                    InspectorTabButton(t),
                    focusable(),
                    EntityCursor::System(SystemCursorIcon::Pointer),
                    tid(format!(
                        "nodes.inspector.tab.{}",
                        label.to_ascii_lowercase()
                    )),
                    ChildOf(bar),
                ))
                .id();
            c.spawn((
                Text::new(label),
                theme.text(TextRole::SmallStrong),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                inert(),
                ChildOf(b),
            ));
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
                InspectorUnderline(t),
                inert(),
                ChildOf(b),
            ));
        }
        c.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                ..default()
            },
            InspectorContent,
            ChildOf(root),
        ));
    }
    q.apply(world);
}

// ---- the selection -----------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Sel {
    /// The graph's settings.
    Graph,
    /// A property of the blackboard.
    Property(String),
    /// One node.
    Node(String),
    /// Several.
    Nodes(Vec<String>),
    /// A group.
    Group(usize),
    /// A note.
    Note(usize),
    /// Wires.
    Wire(Vec<prism_inspector_core::graph::Target>),
}

fn selection_of(s: &Session, ui: &NodesUi) -> Sel {
    if ui.inspector_tab == InspectorTab::Graph {
        return Sel::Graph;
    }
    if let Some(i) = s.selection.comment {
        return Sel::Note(i);
    }
    if let Some(i) = s.selection.group {
        return Sel::Group(i);
    }
    match s.selection.nodes.len() {
        0 => {}
        1 => {
            if let Some(id) = s.selection.nodes.iter().next() {
                return Sel::Node(id.clone());
            }
        }
        _ => return Sel::Nodes(s.selection.nodes.iter().cloned().collect()),
    }
    if !s.selection.wires.is_empty() {
        return Sel::Wire(s.selection.wires.iter().cloned().collect());
    }
    if let Some(p) = &ui.property
        && s.graph.property(p).is_some()
    {
        return Sel::Property(p.clone());
    }
    Sel::Graph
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
        Property::Curve { .. } | Property::Gradient { .. } => {}
    }
    v
}

/// The categories of the graph's settings: `(id, title, parts)`.
fn settings_groups() -> Vec<(&'static str, &'static str, Vec<SettingsPart>)> {
    use SettingsPart as P;
    vec![
        (
            "surface",
            "Surface",
            vec![
                P::Model,
                P::LightGraph,
                P::LightModule,
                P::Blend,
                P::Cutoff,
                P::Cull,
                P::DoubleSided,
            ],
        ),
        (
            "pipeline",
            "Pipeline",
            vec![
                P::Prepass,
                P::Shadows,
                P::Oit,
                P::RenderMethod,
                P::SortBias,
                P::ReadsSceneColor,
            ],
        ),
        (
            "depth",
            "Depth and fog",
            vec![P::Fog, P::DepthWrite, P::DepthTest],
        ),
        (
            "features",
            "Features",
            vec![
                P::Feature("clearcoat"),
                P::Feature("anisotropy"),
                P::Feature("transmission"),
                P::Feature("subsurface"),
                P::NormalSpace,
            ],
        ),
    ]
}

fn hash_of<T: std::hash::Hash>(t: &T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

// ---- rows --------------------------------------------------------------------------------------

fn control_row(c: &mut Commands, theme: &PrismTheme, parent: Entity, id: &str, ctl: &Control) {
    // A value that is not the default has the modified dot and a reset arrow (prism-az1.83).
    let (row, slot) = spawn_property_row(
        c,
        theme,
        parent,
        id.to_string(),
        &ctl.label,
        Pillar::Graph,
        None,
        RowInit {
            modified: Some(!ctl.dimmed),
            ..default()
        },
    );
    c.entity(row).try_insert(ResetTarget(ctl.target.clone()));
    c.entity(slot).try_insert(Node {
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        min_width: Val::Px(0.0),
        column_gap: Val::Px(6.0),
        align_items: AlignItems::Center,
        ..default()
    });
    spawn_control(c, slot, ctl);
}

fn text_row(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: &str,
    label: &str,
    value: &str,
) -> Entity {
    let (_, slot) = spawn_property_row(
        c,
        theme,
        parent,
        id.to_string(),
        label,
        Pillar::Graph,
        None,
        RowInit::default(),
    );
    c.spawn((
        Text::new(value),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(slot),
    ));
    slot
}

#[allow(clippy::too_many_arguments)]
fn action_button(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: String,
    label: &str,
    icon: Option<Icon>,
    action: InspectorAction,
    kind: ButtonKind,
    tip: Option<Tooltip>,
) -> Entity {
    let b = spawn_button(c, theme, parent, id, label, icon, None, kind, Pillar::Graph);
    c.entity(b).try_insert(action);
    if let Some(t) = tip {
        c.entity(b).try_insert(t);
    }
    b
}

fn button_row(c: &mut Commands, parent: Entity) -> Entity {
    c.spawn((
        Node {
            flex_wrap: FlexWrap::Wrap,
            column_gap: Val::Px(6.0),
            row_gap: Val::Px(6.0),
            align_items: AlignItems::Center,
            padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
            ..default()
        },
        ChildOf(parent),
    ))
    .id()
}

fn caption(c: &mut Commands, theme: &PrismTheme, parent: Entity, s: &str) {
    c.spawn((
        Text::new(s),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
        Node {
            margin: UiRect::axes(Val::Px(12.0), Val::Px(6.0)),
            ..default()
        },
        inert(),
        ChildOf(parent),
    ));
}

#[allow(clippy::too_many_arguments)]
fn header_card(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    icon: Icon,
    tone: bevy::feathers::theme::ThemeToken,
    title: &str,
    subtitle: &str,
    node: Option<&str>,
) {
    let card = c
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(10.0)),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    let sq = c
        .spawn((
            Node {
                width: Val::Px(34.0),
                height: Val::Px(34.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(theme.color_a(tone.clone(), 0.22)),
            inert(),
            ChildOf(card),
        ))
        .id();
    c.spawn((
        Text::new(icon.glyph().to_string()),
        theme.icon(16.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(tone)),
        inert(),
        ChildOf(sq),
    ));
    let col = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            inert(),
            ChildOf(card),
        ))
        .id();
    c.spawn((
        Text::new(title),
        theme.text(TextRole::Title),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        tid("nodes.inspector.title"),
        ChildOf(col),
    ));
    let sub = c
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                ..default()
            },
            inert(),
            ChildOf(col),
        ))
        .id();
    c.spawn((
        Text::new(subtitle),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(sub),
    ));
    if let Some(id) = node {
        // The docs link next to the kind, and the `...` menu at the card's right (§4.6 header).
        let docs = action_button(
            c,
            theme,
            sub,
            "nodes.inspector.docs".into(),
            "docs",
            Some(Icon::Book),
            InspectorAction::Docs(id.to_string()),
            ButtonKind::Ghost,
            Some(
                Tooltip::new("Documentation")
                    .body("What the node does and what it takes.")
                    .kbd("F1"),
            ),
        );
        let _ = docs;
        action_button(
            c,
            theme,
            card,
            "nodes.inspector.menu".into(),
            "",
            Some(Icon::More),
            InspectorAction::NodeMenu(id.to_string()),
            ButtonKind::Ghost,
            Some(Tooltip::new("More").body("Rename, mute, documentation, promote constants.")),
        );
    }
}

fn is_open(ui: &NodesUi, id: &str, default: bool) -> bool {
    ui.open
        .get(&format!("insp.{id}"))
        .copied()
        .unwrap_or(default)
}

#[allow(clippy::too_many_arguments)]
fn category(
    c: &mut Commands,
    theme: &PrismTheme,
    ui: &NodesUi,
    parent: Entity,
    id: &str,
    title: &str,
    count: usize,
    default_open: bool,
    builder: Builder,
) {
    spawn_category(
        c,
        theme,
        parent,
        format!("nodes.inspector.cat.{id}"),
        title,
        count,
        is_open(ui, id, default_open),
        builder,
    );
}

fn settings_builder(theme: &PrismTheme, controls: Vec<Control>, id: String) -> Builder {
    let th = theme.clone();
    let controls = Arc::new(controls);
    Arc::new(move |c: &mut Commands, parent: Entity| {
        for ctl in controls.iter() {
            let key = match &ctl.target {
                ControlTarget::Setting { part } => format!("{part:?}"),
                other => format!("{other:?}"),
            };
            control_row(c, &th, parent, &format!("{id}.{key}"), ctl);
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn build_graph_tab(
    c: &mut Commands,
    theme: &PrismTheme,
    ui: &NodesUi,
    parent: Entity,
    s: &Session,
    pickers: &Pickers,
    nothing_selected: bool,
) {
    header_card(
        c,
        theme,
        parent,
        Icon::Nodes,
        token::ACCENT_GRAPH,
        &graph_title(&s.graph, &s.path),
        &format!(
            "{} · {}{}",
            s.graph.kind.name(),
            s.path,
            s.graph
                .host
                .as_ref()
                .map_or(String::new(), |h| format!(" · host {h}"))
        ),
        None,
    );
    if nothing_selected {
        caption(
            c,
            theme,
            parent,
            "Nothing is selected: these are the graph's settings. Click a node to edit it.",
        );
    }
    // The graph's own name and ports.
    let mut graph_controls: Vec<Control> = vec![ControlTarget::GraphName]
        .into_iter()
        .chain(
            PortList::of(&s.graph)
                .iter()
                .map(|&list| ControlTarget::Ports { list }),
        )
        .filter_map(|t| panel_control(s, &t, pickers))
        .collect();
    let n = graph_controls.len();
    category(
        c,
        theme,
        ui,
        parent,
        "graph",
        "Graph",
        n,
        true,
        settings_builder(
            theme,
            std::mem::take(&mut graph_controls),
            "nodes.inspector.graph".into(),
        ),
    );
    for (id, title, parts) in settings_groups() {
        let controls: Vec<Control> = parts
            .into_iter()
            .filter_map(|part| panel_control(s, &ControlTarget::Setting { part }, pickers))
            .collect();
        if controls.is_empty() {
            continue;
        }
        let n = controls.len();
        category(
            c,
            theme,
            ui,
            parent,
            id,
            title,
            n,
            id == "surface",
            settings_builder(theme, controls, format!("nodes.inspector.{id}")),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn build_node(
    c: &mut Commands,
    theme: &PrismTheme,
    ui: &NodesUi,
    parent: Entity,
    s: &Session,
    id: &str,
    controls: Vec<Control>,
    pickers: &Pickers,
    lib: &prism_nodes::NodeLibrary,
    models: &[String],
    description: Option<String>,
    title: String,
    pinned: bool,
    look: Option<prism_inspector_core::graph::NodeLook>,
    inputs: Vec<(String, Option<String>, Option<String>)>,
) {
    let Some(node) = s.graph.node(id) else { return };
    let cat = category_of(&node.op, lib);
    header_card(
        c,
        theme,
        parent,
        cat.icon,
        cat.token.clone(),
        &title,
        &format!("{} · {}", cat.name, node.op.name()),
        Some(id),
    );
    let bar = button_row(c, parent);
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.pin".into(),
        if pinned {
            "Unpin preview"
        } else {
            "Pin preview"
        },
        Some(Icon::Pin),
        InspectorAction::Pin(id.to_string()),
        ButtonKind::Secondary,
        Some(
            Tooltip::new("Pin preview")
                .body("Shows this node's value on the main preview instead of the material."),
        ),
    );
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.code".into(),
        "Show code",
        Some(Icon::Code),
        InspectorAction::ShowCode(id.to_string()),
        ButtonKind::Secondary,
        None,
    );
    if matches!(node.op, prism_nodes::Op::Const(_)) {
        action_button(
            c,
            theme,
            bar,
            "nodes.inspector.promote".into(),
            "Promote",
            Some(Icon::Plus),
            InspectorAction::PromoteNode(id.to_string()),
            ButtonKind::Primary,
            Some(
                Tooltip::new("Promote to property")
                    .body("Makes this constant a param of the graph."),
            ),
        );
    }
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.frame".into(),
        "Frame",
        Some(Icon::Focus),
        InspectorAction::Frame(id.to_string()),
        ButtonKind::Ghost,
        None,
    );
    if let Some(d) = description {
        caption(c, theme, parent, &d);
    }
    // NODE: the node's own controls and the preview row.
    let (inputs_c, own): (Vec<Control>, Vec<Control>) = controls
        .into_iter()
        .partition(|ctl| matches!(ctl.target, ControlTarget::Input { .. }));
    let th = theme.clone();
    let own = Arc::new(own);
    let node_id = id.to_string();
    let look2 = look.clone();
    let node_builder: Builder = Arc::new(move |c: &mut Commands, parent: Entity| {
        for ctl in own.iter() {
            control_row(
                c,
                &th,
                parent,
                &format!("nodes.inspector.node.{}", ctl.label),
                ctl,
            );
        }
        if let Some(l) = &look2
            && l.eye.is_some()
        {
            let (_, slot) = spawn_property_row(
                c,
                &th,
                parent,
                "nodes.inspector.node.preview".to_string(),
                "preview",
                Pillar::Graph,
                Some("The thumbnail on the node: the eye, its size and its shape."),
                RowInit::default(),
            );
            c.entity(slot).try_insert(Node {
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(4.0),
                row_gap: Val::Px(4.0),
                align_items: AlignItems::Center,
                ..default()
            });
            for (label, choice, on, tid_s) in [
                (
                    "Eye",
                    PreviewChoice::Eye(node_id.clone()),
                    l.eye.unwrap_or(false),
                    "eye",
                ),
                (
                    "S",
                    PreviewChoice::Size(node_id.clone(), ThumbSize::Small),
                    l.size == ThumbSize::Small,
                    "small",
                ),
                (
                    "L",
                    PreviewChoice::Size(node_id.clone(), ThumbSize::Large),
                    l.size == ThumbSize::Large,
                    "large",
                ),
                (
                    "Quad",
                    PreviewChoice::Shape(node_id.clone(), ThumbShape::Quad),
                    l.shape == ThumbShape::Quad,
                    "quad",
                ),
                (
                    "Sphere",
                    PreviewChoice::Shape(node_id.clone(), ThumbShape::Sphere),
                    l.shape == ThumbShape::Sphere,
                    "sphere",
                ),
            ] {
                let e = spawn_chip_button(
                    c,
                    &th,
                    slot,
                    format!("nodes.inspector.node.preview.{tid_s}"),
                    label,
                    None,
                    on,
                );
                c.entity(e).try_insert(choice);
            }
        }
    });
    let n_own = 1 + usize::from(look.as_ref().is_some_and(|l| l.eye.is_some()));
    category(
        c,
        theme,
        ui,
        parent,
        "node",
        "Node",
        n_own,
        true,
        node_builder,
    );
    // INPUTS.
    if !inputs.is_empty() {
        let th = theme.clone();
        let inputs_c = Arc::new(inputs_c);
        let sources = Arc::new(inputs.clone());
        let node_id = id.to_string();
        let n = sources.len();
        let builder: Builder = Arc::new(move |c: &mut Commands, parent: Entity| {
            for (port, source, conv) in sources.iter() {
                if let Some(src) = source {
                    let slot = text_row(
                        c,
                        &th,
                        parent,
                        &format!("nodes.inspector.input.{port}"),
                        port,
                        "",
                    );
                    spawn_chip(c, &th, slot, src, ChipTone::Neutral, None);
                    if let Some(cv) = conv {
                        spawn_chip(c, &th, slot, cv, ChipTone::Info, None);
                    }
                } else if let Some(ctl) = inputs_c.iter().find(
                    |x| matches!(&x.target, ControlTarget::Input { port: p, .. } if p == port),
                ) {
                    let (row, slot) = spawn_property_row(
                        c,
                        &th,
                        parent,
                        format!("nodes.inspector.input.{port}"),
                        port,
                        Pillar::Graph,
                        None,
                        RowInit {
                            modified: Some(!ctl.dimmed),
                            ..default()
                        },
                    );
                    c.entity(row).try_insert(ResetTarget(ctl.target.clone()));
                    c.entity(slot).try_insert(Node {
                        flex_grow: 1.0,
                        flex_basis: Val::Px(0.0),
                        min_width: Val::Px(0.0),
                        column_gap: Val::Px(6.0),
                        align_items: AlignItems::Center,
                        ..default()
                    });
                    spawn_control(c, slot, ctl);
                    if !ctl.dimmed && !matches!(ctl.kind, ControlKind::Bool { .. }) {
                        action_button(
                            c,
                            &th,
                            slot,
                            format!("nodes.inspector.input.{port}.promote"),
                            "→ param",
                            None,
                            InspectorAction::PromoteInput(node_id.clone(), port.clone()),
                            ButtonKind::Ghost,
                            Some(
                                Tooltip::new("Promote to property")
                                    .body("Makes this value a param of the graph."),
                            ),
                        );
                    }
                } else {
                    text_row(
                        c,
                        &th,
                        parent,
                        &format!("nodes.inspector.input.{port}"),
                        port,
                        "not connected",
                    );
                }
            }
        });
        category(c, theme, ui, parent, "inputs", "Inputs", n, true, builder);
    }
    // GENERATED CODE, USED BY, GRAPH SETTINGS.
    let lines = s.good.as_ref().map_or(0, |g| g.wesl.lines().count());
    {
        let th = theme.clone();
        let node_id = id.to_string();
        let builder: Builder = Arc::new(move |c: &mut Commands, parent: Entity| {
            text_row(
                c,
                &th,
                parent,
                "nodes.inspector.code.lines",
                "module",
                &format!("{lines} lines of WESL"),
            );
            let bar = button_row(c, parent);
            action_button(
                c,
                &th,
                bar,
                "nodes.inspector.code.show".into(),
                "Show code",
                Some(Icon::Code),
                InspectorAction::ShowCode(node_id.clone()),
                ButtonKind::Secondary,
                None,
            );
        });
        category(
            c,
            theme,
            ui,
            parent,
            "code",
            "Generated code",
            lines,
            false,
            builder,
        );
    }
    {
        let th = theme.clone();
        let names = Arc::new(models.to_vec());
        let n = names.len();
        let builder: Builder = Arc::new(move |c: &mut Commands, parent: Entity| {
            if names.is_empty() {
                text_row(
                    c,
                    &th,
                    parent,
                    "nodes.inspector.used.none",
                    "materials",
                    "none loaded",
                );
            }
            for (i, m) in names.iter().enumerate() {
                text_row(
                    c,
                    &th,
                    parent,
                    &format!("nodes.inspector.used.{i}"),
                    "material",
                    m,
                );
            }
        });
        category(c, theme, ui, parent, "used", "Used by", n, false, builder);
    }
    let controls: Vec<Control> = settings_groups()
        .into_iter()
        .flat_map(|(_, _, parts)| parts)
        .filter_map(|part| panel_control(s, &ControlTarget::Setting { part }, pickers))
        .collect();
    let n = controls.len();
    category(
        c,
        theme,
        ui,
        parent,
        "settings",
        "Graph settings",
        n,
        false,
        settings_builder(theme, controls, "nodes.inspector.settings".into()),
    );
}

fn build_property(
    c: &mut Commands,
    theme: &PrismTheme,
    ui: &NodesUi,
    parent: Entity,
    s: &Session,
    name: &str,
    pickers: &Pickers,
) {
    let Some(p) = s.graph.property(name) else {
        return;
    };
    let users = used_by(&s.graph, name);
    header_card(
        c,
        theme,
        parent,
        Icon::Sliders,
        token::CATEGORY_CONSTANT,
        name,
        &format!(
            "{} · used by {} node{}",
            p.kind_name(),
            users.len(),
            if users.len() == 1 { "" } else { "s" }
        ),
        None,
    );
    let bar = button_row(c, parent);
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.property.users".into(),
        "Select where used",
        Some(Icon::Focus),
        InspectorAction::SelectUsers(name.to_string()),
        ButtonKind::Secondary,
        Some(
            Tooltip::new("Select where used")
                .body("Selects the nodes that read this property.")
                .kbd("Alt+click"),
        ),
    );
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.property.delete".into(),
        "Delete",
        Some(Icon::Trash),
        InspectorAction::DeleteProperty(name.to_string()),
        ButtonKind::Ghost,
        None,
    );
    let controls: Vec<Control> = property_targets(p)
        .iter()
        .filter_map(|t| panel_control(s, t, pickers))
        .collect();
    let n = controls.len();
    let th = theme.clone();
    let controls = Arc::new(controls);
    let builder: Builder = Arc::new(move |c: &mut Commands, parent: Entity| {
        for ctl in controls.iter() {
            let key = match &ctl.target {
                ControlTarget::Prop { part, .. } => format!("{part:?}"),
                ControlTarget::PropName { .. } => "name".into(),
                other => format!("{other:?}"),
            };
            control_row(
                c,
                &th,
                parent,
                &format!("nodes.inspector.property.{key}"),
                ctl,
            );
        }
    });
    category(
        c, theme, ui, parent, "property", "Property", n, true, builder,
    );
}

fn build_multi(c: &mut Commands, theme: &PrismTheme, parent: Entity, nodes: &[String]) {
    header_card(
        c,
        theme,
        parent,
        Icon::Group,
        token::ACCENT_GRAPH,
        &format!("{} nodes selected", nodes.len()),
        "Shared actions",
        None,
    );
    let bar = button_row(c, parent);
    for (id, label, icon, action) in [
        (
            "group",
            "Group",
            Icon::Group,
            InspectorAction::Group(nodes.to_vec()),
        ),
        (
            "duplicate",
            "Duplicate",
            Icon::Copy,
            InspectorAction::Duplicate,
        ),
        ("copy", "Copy", Icon::Copy, InspectorAction::Copy),
        ("cut", "Cut", Icon::Cut, InspectorAction::Cut),
    ] {
        action_button(
            c,
            theme,
            bar,
            format!("nodes.inspector.multi.{id}"),
            label,
            Some(icon),
            action,
            ButtonKind::Secondary,
            None,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn build_group_or_note(
    c: &mut Commands,
    theme: &PrismTheme,
    ui: &NodesUi,
    parent: Entity,
    s: &Session,
    pickers: &Pickers,
    group: Option<usize>,
    note: Option<usize>,
) {
    let (title, targets, action): (String, Vec<ControlTarget>, (String, InspectorAction)) =
        if let Some(i) = note {
            (
                format!("Note {}", i + 1),
                vec![ControlTarget::CommentText { index: i }],
                ("Delete note".into(), InspectorAction::DeleteNote(i)),
            )
        } else {
            let i = group.unwrap_or(0);
            (
                s.graph
                    .groups
                    .get(i)
                    .map_or_else(|| format!("Group {}", i + 1), |g| g.title.clone()),
                vec![
                    ControlTarget::GroupTitle { index: i },
                    ControlTarget::GroupColor { index: i },
                ],
                ("Ungroup".into(), InspectorAction::Ungroup(i)),
            )
        };
    header_card(
        c,
        theme,
        parent,
        if note.is_some() {
            Icon::Note
        } else {
            Icon::Group
        },
        token::ACCENT_GRAPH,
        &title,
        if note.is_some() { "Note" } else { "Group" },
        None,
    );
    let controls: Vec<Control> = targets
        .iter()
        .filter_map(|t| panel_control(s, t, pickers))
        .collect();
    let n = controls.len();
    category(
        c,
        theme,
        ui,
        parent,
        "item",
        if note.is_some() { "Note" } else { "Group" },
        n,
        true,
        settings_builder(theme, controls, "nodes.inspector.item".into()),
    );
    let bar = button_row(c, parent);
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.item.action".into(),
        &action.0,
        None,
        action.1,
        ButtonKind::Secondary,
        None,
    );
}

fn build_wire(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    wires: &[prism_inspector_core::graph::Target],
    info: &[(String, String, String)],
) {
    header_card(
        c,
        theme,
        parent,
        Icon::Link,
        token::ACCENT_GRAPH,
        &if wires.len() == 1 {
            "Wire".to_string()
        } else {
            format!("{} wires", wires.len())
        },
        "Connection",
        None,
    );
    for (i, (ends, ty, conv)) in info.iter().enumerate() {
        text_row(
            c,
            theme,
            parent,
            &format!("nodes.inspector.wire.{i}.ends"),
            "from → to",
            ends,
        );
        text_row(
            c,
            theme,
            parent,
            &format!("nodes.inspector.wire.{i}.type"),
            "type",
            ty,
        );
        if !conv.is_empty() {
            text_row(
                c,
                theme,
                parent,
                &format!("nodes.inspector.wire.{i}.conversion"),
                "conversion",
                conv,
            );
        }
    }
    let bar = button_row(c, parent);
    action_button(
        c,
        theme,
        bar,
        "nodes.inspector.wire.delete".into(),
        "Delete wire",
        Some(Icon::Trash),
        InspectorAction::DeleteWire,
        ButtonKind::Secondary,
        None,
    );
}

/// A type in a chip: `vec4` is `v4` (the mockup's `v4→v3`).
fn tiny(ty: Option<Ty>) -> String {
    short(ty).replace("vec", "v")
}

fn short(ty: Option<Ty>) -> String {
    ty.map_or_else(|| "unknown".to_string(), prism_nodes::edit::short_ty)
}

/// The queries that style the tabs and the preview chips (a system takes at most 16 parameters).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct TabViews<'w, 's> {
    tabs: Query<
        'w,
        's,
        (
            &'static InspectorTabButton,
            &'static Hovered,
            &'static Children,
        ),
    >,
    underlines: Query<'w, 's, (&'static InspectorUnderline, &'static mut BackgroundColor)>,
    inks: Query<'w, 's, &'static mut TextColor>,
    choices: Query<'w, 's, (&'static PreviewChoice, &'static mut ChipButton)>,
}

/// Rebuilds the content when the shape of what it shows changed, and keeps the tabs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    nodes_ui: Res<NodesUi>,
    editor: Res<GraphEditor>,
    index: Res<PgraphIndex>,
    library: Option<Res<NodeLibrary>>,
    model: Res<InspectorModel>,
    previews: Res<GraphPreviews>,
    theme: Res<PrismTheme>,
    canvases: Query<&crate::widgets::node_canvas::NodeCanvas>,
    contents: Query<Entity, With<InspectorContent>>,
    kids: Query<&Children>,
    mut built: Local<Built>,
    mut quick: Local<u64>,
) {
    if !(ui.open && ui.panel == Panel::Nodes && nodes_ui.canvas_open) {
        return;
    }
    let Ok(content) = contents.single() else {
        return;
    };
    let epoch = ui.epoch(Panel::Nodes);
    if built.epoch != epoch || built.root != Some(content) {
        *built = Built {
            epoch,
            root: Some(content),
            key: 0,
        };
    }
    let Some(s) = editor.current() else {
        if built.key != 1 {
            built.key = 1;
            if let Ok(k) = kids.get(content) {
                for e in k.iter() {
                    commands.entity(e).despawn();
                }
            }
            commands.spawn((
                Text::new("No graph open."),
                theme.text(TextRole::Body),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                Node {
                    margin: UiRect::all(Val::Px(14.0)),
                    ..default()
                },
                ChildOf(content),
            ));
        }
        return;
    };
    // Idle frames cost a hash: the shape below is worked out only when something it reads moved
    // (the revision and the compiled text, the selection, the tab, the property, the previews'
    // choices, the library and the files, the models).
    let q = hash_of(&(
        (&s.path, s.revision, s.key, s.depth()),
        (
            &s.selection.nodes,
            &s.selection.wires,
            s.selection.group,
            s.selection.comment,
        ),
        (&nodes_ui.property, nodes_ui.inspector_tab as u8),
        (previews.generation, previews.sphere_node.as_ref()),
        (
            index.generation,
            library.as_ref().map_or(0, |l| l.generation()),
            model.materials.len(),
            built.key == 0,
        ),
    ));
    let moved = *quick != q;
    *quick = q;
    if !moved {
        return;
    }
    let idx = &*index;
    let env = edit_env(&editor, idx, library.as_deref());
    let pickers = Pickers::of(idx);
    let nothing = nodes_ui.inspector_tab == InspectorTab::Node
        && s.selection.is_empty()
        && !nodes_ui
            .property
            .as_ref()
            .is_some_and(|p| s.graph.property(p).is_some());
    let sel = selection_of(s, &nodes_ui);
    // The controls the selection shows, for the shape key.
    let store = s.store(&env);
    let mut controls: Vec<Control> = Vec::new();
    let mut inputs: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut wire_info: Vec<(String, String, String)> = Vec::new();
    let mut models: Vec<String> = Vec::new();
    let mut look = None;
    let mut description = None;
    let mut title = String::new();
    match &sel {
        Sel::Node(id) => {
            let ins = s.inputs_in(id, &env, &store);
            controls = node_controls(s, id, &ins);
            if let Some(n) = s.graph.node(id) {
                for p in ins.iter().filter(|p| !p.hidden) {
                    let wired = match n.inputs.get(&p.name).map(|x| &x.wire) {
                        Some(prism_nodes::Wire::From(src, port)) => {
                            let outs = s.outputs_in(src, &env, &store);
                            let ty = outs
                                .iter()
                                .find(|o| port.as_deref().is_none_or(|q| o.name == q))
                                .and_then(|o| o.ty);
                            let conv = ty.and_then(|t| {
                                let cv = p.accepts.conv(t)?;
                                if cv.is_none() {
                                    return None;
                                }
                                let to = match p.accepts {
                                    prism_nodes::edit::Accepts::Fixed(f) => short(Some(f)),
                                    _ => "f32".into(),
                                };
                                Some(format!(
                                    "{}\u{2192}{}",
                                    tiny(Some(t)),
                                    to.replace("vec", "v")
                                ))
                            });
                            let label = s.graph.node(src).map_or_else(
                                || src.clone(),
                                |sn| sn.label.clone().unwrap_or_else(|| sn.id.clone()),
                            );
                            Some((label, conv))
                        }
                        _ => None,
                    };
                    inputs.push((
                        p.name.clone(),
                        wired.as_ref().map(|w| w.0.clone()),
                        wired.and_then(|w| w.1),
                    ));
                }
            }
            look = previews.look_of(&s.path, &s.graph, id);
            description = canvases
                .iter()
                .find(|c| c.active)
                .and_then(|c| c.sync.description(id));
            title = canvases
                .iter()
                .find(|c| c.active)
                .and_then(|c| c.sync.title_of(id))
                .or_else(|| {
                    s.graph
                        .node(id)
                        .map(|n| n.label.clone().unwrap_or_else(|| n.op.name().to_string()))
                })
                .unwrap_or_else(|| id.clone());
            models = model
                .materials
                .iter()
                .filter(|m| {
                    m.shader == s.path
                        || m.path
                            .as_ref()
                            .is_some_and(|p| p.path().to_string_lossy() == s.path)
                })
                .map(|m| m.name.clone())
                .collect();
        }
        Sel::Wire(ws) => {
            for w in ws {
                let from = match s.graph.node(&w.node).and_then(|n| n.inputs.get(&w.port)) {
                    Some(p) => match &p.wire {
                        prism_nodes::Wire::From(src, port) => {
                            Some((src.clone(), port.clone().unwrap_or_default()))
                        }
                        _ => None,
                    },
                    None => None,
                };
                let Some((src, port)) = from else { continue };
                let outs = s.outputs_in(&src, &env, &store);
                let ty = outs
                    .iter()
                    .find(|o| port.is_empty() || o.name == port)
                    .and_then(|o| o.ty);
                let conv = canvases
                    .iter()
                    .find(|c| c.active)
                    .and_then(|c| {
                        c.wire_list
                            .iter()
                            .find(|x| x.to == *w)
                            .and_then(|x| x.badge.clone())
                    })
                    .unwrap_or_default();
                wire_info.push((format!("{src} → {}.{}", w.node, w.port), short(ty), conv));
            }
        }
        _ => {}
    }
    let shapes: Vec<String> = controls
        .iter()
        .map(|c| format!("{:?}{}", c.target, shape(c)))
        .collect();
    let prop_shape: Vec<String> = match &sel {
        Sel::Property(p) => s.graph.property(p).map_or_else(Vec::new, |p| {
            property_targets(p)
                .iter()
                .filter_map(|t| panel_control(s, t, &pickers))
                .map(|c| format!("{:?}{}", c.target, shape(&c)))
                .collect()
        }),
        _ => Vec::new(),
    };
    let graph_shape: Vec<String> = if matches!(sel, Sel::Graph | Sel::Node(_)) {
        settings_groups()
            .into_iter()
            .flat_map(|(_, _, parts)| parts)
            .filter_map(|part| panel_control(s, &ControlTarget::Setting { part }, &pickers))
            .map(|c| format!("{:?}{}", c.target, shape(&c)))
            .collect()
    } else {
        Vec::new()
    };
    let item_shape: Vec<String> = match &sel {
        Sel::Group(i) => [
            ControlTarget::GroupTitle { index: *i },
            ControlTarget::GroupColor { index: *i },
        ]
        .iter()
        .filter_map(|t| panel_control(s, t, &pickers))
        .map(|c| format!("{:?}{}", c.target, shape(&c)))
        .collect(),
        Sel::Note(i) => panel_control(s, &ControlTarget::CommentText { index: *i }, &pickers)
            .map(|c| vec![format!("{:?}{}", c.target, shape(&c))])
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let pinned =
        matches!(&sel, Sel::Node(id) if previews.sphere_node.as_deref() == Some(id.as_str()));
    let key = hash_of(&(
        (
            &s.path,
            format!("{sel:?}"),
            &shapes,
            &prop_shape,
            &graph_shape,
            &item_shape,
        ),
        (&inputs, &wire_info, &models, &title, pinned),
        (
            look.as_ref()
                .map(|l| format!("{:?}", (l.eye, l.size, l.shape))),
            s.good.as_ref().map_or(0, |g| g.wesl.lines().count()),
            s.graph.properties.len(),
            nothing,
        ),
    ))
    .max(2);
    if built.key != key {
        built.key = key;
        if let Ok(k) = kids.get(content) {
            for e in k.iter() {
                commands.entity(e).despawn();
            }
        }
        let lib = &env.library;
        match &sel {
            Sel::Graph => build_graph_tab(
                &mut commands,
                &theme,
                &nodes_ui,
                content,
                s,
                &pickers,
                nothing,
            ),
            Sel::Property(p) => {
                build_property(&mut commands, &theme, &nodes_ui, content, s, p, &pickers);
            }
            Sel::Node(id) => build_node(
                &mut commands,
                &theme,
                &nodes_ui,
                content,
                s,
                id,
                controls,
                &pickers,
                lib,
                &models,
                description,
                title.clone(),
                pinned,
                look,
                inputs,
            ),
            Sel::Nodes(ns) => build_multi(&mut commands, &theme, content, ns),
            Sel::Group(i) => {
                build_group_or_note(
                    &mut commands,
                    &theme,
                    &nodes_ui,
                    content,
                    s,
                    &pickers,
                    Some(*i),
                    None,
                );
            }
            Sel::Note(i) => {
                build_group_or_note(
                    &mut commands,
                    &theme,
                    &nodes_ui,
                    content,
                    s,
                    &pickers,
                    None,
                    Some(*i),
                );
            }
            Sel::Wire(ws) => build_wire(&mut commands, &theme, content, ws, &wire_info),
        }
    }
    let _ = (
        UndoScope::Global,
        WsDrawerTab::Code,
        BTreeSet::<String>::new(),
    );
}

/// Styles the tabs and puts the chips of a node's preview row where the model says (every frame:
/// these are writes to colors and flags, in a system of their own so the one that builds the
/// panel holds nothing the rest of the UI writes).
#[allow(clippy::too_many_arguments)]
pub(crate) fn style(
    ui: Res<InspectorUi>,
    nodes_ui: Res<NodesUi>,
    editor: Res<GraphEditor>,
    previews: Res<GraphPreviews>,
    theme: Res<PrismTheme>,
    mut views: TabViews,
) {
    if !(ui.open && ui.panel == Panel::Nodes && nodes_ui.canvas_open) {
        return;
    }
    let TabViews {
        tabs,
        underlines,
        inks,
        choices,
    } = &mut views;
    for (t, hovered, k) in tabs.iter() {
        let active = t.0 == nodes_ui.inspector_tab;
        for e in k.iter() {
            if let Ok(mut c) = inks.get_mut(e) {
                let want = theme.color(if active {
                    token::TEXT_PRIMARY
                } else if hovered.get() {
                    token::TEXT_SECONDARY
                } else {
                    token::TEXT_TERTIARY
                });
                if c.0 != want {
                    c.0 = want;
                }
            }
        }
    }
    for (u, mut bg) in underlines.iter_mut() {
        let want = if u.0 == nodes_ui.inspector_tab {
            theme.color(token::ACCENT_GRAPH)
        } else {
            Color::NONE
        };
        if bg.0 != want {
            bg.0 = want;
        }
    }
    let Some(s) = editor.current() else { return };
    if let Sel::Node(id) = selection_of(s, &nodes_ui)
        && let Some(l) = previews.look_of(&s.path, &s.graph, &id)
    {
        for (choice, mut chip) in choices.iter_mut() {
            let on = match choice {
                PreviewChoice::Eye(_) => l.eye.unwrap_or(false),
                PreviewChoice::Size(_, sz) => l.size == *sz,
                PreviewChoice::Shape(_, sh) => l.shape == *sh,
            };
            if chip.on != on {
                chip.on = on;
            }
        }
    }
}

/// A double click on a blackboard row asked for the cursor in the property's name: puts it there
/// as soon as the field exists (the inspector builds it a frame after the selection).
pub(crate) fn focus_rename(
    mut nodes_ui: ResMut<NodesUi>,
    controls: Query<(Entity, &crate::widgets::node_canvas::controls::NodeControl)>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
    mut waited: Local<u32>,
) {
    let Some(name) = nodes_ui.rename.clone() else {
        *waited = 0;
        return;
    };
    let found = controls.iter().find_map(|(e, c)| {
        matches!(&c.target, ControlTarget::PropName { name: n } if *n == name).then_some(e)
    });
    *waited += 1;
    match (found, focus) {
        (Some(e), Some(mut f)) => {
            f.set(e, bevy::input_focus::FocusCause::Navigated);
            nodes_ui.rename = None;
        }
        _ if *waited > 60 => nodes_ui.rename = None,
        _ => {}
    }
}

// ---- observers ---------------------------------------------------------------------------------

fn on_tab_click(
    ev: On<PointerClick>,
    tabs: Query<&InspectorTabButton>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if ev.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    if let Ok(t) = tabs.get(ev.entity) {
        ui.write(NodesUiCommand::InspectorTab(t.0));
    }
}

#[allow(clippy::too_many_arguments)]
fn on_action(
    ev: On<Activate>,
    actions: Query<&InspectorAction>,
    previews: Res<GraphPreviews>,
    editor: Res<GraphEditor>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
    mut pv: MessageWriter<PreviewCommand>,
    mut toasts: Commands,
    mut canvases: Query<(Entity, &mut crate::widgets::node_canvas::NodeCanvas)>,
    rects: Query<(&bevy::ui::ComputedNode, &bevy::ui::UiGlobalTransform)>,
) {
    let Ok(a) = actions.get(ev.entity) else {
        return;
    };
    match a.clone() {
        InspectorAction::Docs(id) => {
            for (_, mut c) in &mut canvases {
                c.docs_request = Some(id.clone());
            }
        }
        InspectorAction::NodeMenu(id) => {
            // The node's menu of the canvas, under the button.
            let Some((viewport, _)) = canvases.iter().next() else {
                return;
            };
            let at = rects.get(ev.entity).map_or(Vec2::ZERO, |(n, t)| {
                let k = n.inverse_scale_factor;
                let size = n.size() * k;
                t.translation * k + Vec2::new(-size.x * 0.5, size.y * 0.5)
            });
            toasts.queue(move |w: &mut World| {
                crate::widgets::node_canvas::hover::open(
                    w,
                    viewport,
                    crate::widgets::node_canvas::hover::MenuTarget::Node(id),
                    at,
                );
            });
        }
        InspectorAction::Pin(id) => {
            let now = previews.sphere_node.as_deref() == Some(id.as_str());
            pv.write(PreviewCommand::PreviewNode {
                node: if now { None } else { Some(id) },
            });
        }
        InspectorAction::ShowCode(id) => {
            ui.write(NodesUiCommand::ShowCode { node: Some(id) });
        }
        InspectorAction::Frame(id) => {
            ui.write(NodesUiCommand::Frame { node: id });
        }
        InspectorAction::PromoteNode(id) => {
            out.write(NodesPanelCommand::Promote {
                node: id,
                port: None,
            });
        }
        InspectorAction::PromoteInput(id, port) => {
            out.write(NodesPanelCommand::Promote {
                node: id,
                port: Some(port),
            });
        }
        InspectorAction::Group(nodes) => {
            out.write(NodesPanelCommand::Group {
                nodes,
                title: "Group".into(),
            });
        }
        InspectorAction::Duplicate => {
            out.write(NodesPanelCommand::Duplicate);
        }
        InspectorAction::Copy => {
            out.write(NodesPanelCommand::Copy);
        }
        InspectorAction::Cut => {
            out.write(NodesPanelCommand::Cut);
        }
        InspectorAction::Ungroup(index) => {
            out.write(NodesPanelCommand::Ungroup { index });
        }
        InspectorAction::DeleteNote(index) => {
            out.write(NodesPanelCommand::DeleteComment { index });
        }
        InspectorAction::SelectUsers(name) => {
            if let Some(s) = editor.current() {
                out.write(NodesPanelCommand::Select {
                    nodes: used_by(&s.graph, &name),
                    extend: false,
                });
                ui.write(NodesUiCommand::SelectProperty(Some(name)));
            }
        }
        InspectorAction::DeleteProperty(name) => {
            // Asks only when nodes use it: with the count, and Undo is one key away.
            let users = editor
                .current()
                .map_or(0, |s| used_by(&s.graph, &name).len());
            out.write(NodesPanelCommand::RemoveProperty { name: name.clone() });
            ui.write(NodesUiCommand::SelectProperty(None));
            if users > 0 {
                toasts.trigger(crate::widgets::kit::ShowToast::warning(
                    format!("Deleted `{name}`"),
                    format!(
                        "{users} node{} used it. Undo with ⌘Z.",
                        if users == 1 { "" } else { "s" }
                    ),
                ));
            }
        }
        InspectorAction::DeleteWire => {
            if let Some(s) = editor.current() {
                out.write(NodesPanelCommand::Delete {
                    nodes: Vec::new(),
                    wires: s.selection.wires.iter().cloned().collect(),
                });
            }
        }
        InspectorAction::GraphTab => {
            ui.write(NodesUiCommand::InspectorTab(InspectorTab::Graph));
        }
    }
}

/// The chips of a node's preview row.
fn on_preview_choice(
    ev: On<ValueChange<bool>>,
    choices: Query<&PreviewChoice>,
    editor: Res<GraphEditor>,
    previews: Res<GraphPreviews>,
    mut pv: MessageWriter<PreviewCommand>,
) {
    let (Ok(c), Some(path)) = (choices.get(ev.source), editor.current_path()) else {
        return;
    };
    let path = path.to_string();
    match c {
        PreviewChoice::Eye(node) => {
            let now = editor
                .current()
                .and_then(|s| {
                    s.graph
                        .node(node)
                        .map(|n| previews.eye(&s.path, &s.graph, n))
                })
                .unwrap_or(true);
            pv.write(PreviewCommand::SetNodeVisible {
                path,
                node: node.clone(),
                visible: !now,
            });
        }
        PreviewChoice::Size(node, size) => {
            pv.write(PreviewCommand::SetNodeSize {
                path,
                node: node.clone(),
                size: *size,
            });
        }
        PreviewChoice::Shape(node, shape) => {
            pv.write(PreviewCommand::SetNodeShape {
                path,
                node: node.clone(),
                shape: *shape,
            });
        }
    }
}

/// Records which categories the author opened or closed.
fn on_category(
    ev: On<CategoryToggled>,
    cats: Query<&crate::widgets::kit::Category>,
    mut ui: ResMut<NodesUi>,
) {
    let Ok(c) = cats.get(ev.entity) else { return };
    let id = match c.title.as_str() {
        "Node" => "node",
        "Inputs" => "inputs",
        "Generated code" => "code",
        "Used by" => "used",
        "Graph settings" => "settings",
        "Graph" => "graph",
        "Surface" => "surface",
        "Pipeline" => "pipeline",
        "Depth and fog" => "depth",
        "Features" => "features",
        "Property" => "property",
        "Group" | "Note" => "item",
        // The blackboard's.
        t => {
            if let Some((id, _)) = [
                ("params", "Params"),
                ("textures", "Textures"),
                ("variants", "Variants"),
                ("instance", "Instance"),
                ("globals", "Globals"),
                ("curves", "Curves and gradients"),
            ]
            .iter()
            .find(|(_, title)| *title == t)
            {
                ui.open.insert(format!("bb.{id}"), ev.expanded);
            }
            return;
        }
    };
    ui.open.insert(format!("insp.{id}"), ev.expanded);
}

pub(crate) fn build_observers(app: &mut App) {
    app.add_observer(on_tab_click)
        .add_observer(on_action)
        .add_observer(on_preview_choice)
        .add_observer(on_row_reset)
        .add_observer(on_category);
}
