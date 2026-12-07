//! The **blackboard** (§4.6, the left zone): the graph's properties in sections (**Params**,
//! **Textures**, **Variants**, **Instance**, **Globals**, **Curves and gradients**), each a row with
//! the type's glyph in the type's color, the name, a dot that says whether a node uses it, and the
//! default's own control.
//!
//! | Gesture | What it does |
//! |---|---|
//! | click a row | selects the property: the inspector shows it |
//! | `Alt` + click | selects the nodes that use it ("select where used") |
//! | double click | selects it and puts the cursor in its name field in the inspector |
//! | drag a row onto the canvas | adds a **Property** node there |
//! | `+` | adds a property of a kind |
//! | the filter, **Unused** | narrow the list; Unused lists the properties no node reads |
//!
//! The values in the rows are the graph's `Prop` controls (`widgets::node_canvas::controls`), so
//! they follow the model and send the same commands as the inspector's; the rows are rebuilt only
//! when the list changes, never for a value.

use std::sync::Arc;

use bevy::input::keyboard::KeyCode;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::{PointerClick, PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{ScrollArea, ValueChange};
use bevy::window::SystemCursorIcon;
use prism_inspector_core::graph::{
    Control, ControlTarget, GraphEditor, NodesPanelCommand, PgraphIndex, Pickers, PropertyPart,
    Session, panel_control,
};
use prism_nodes::edit::{PROPERTY_KINDS, fresh_property_name, new_property};
use prism_nodes::{Op, Property, Ty};

use super::workspace::WorkspaceMode;
use super::{NodesUi, NodesUiCommand};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, layer, token};
use crate::widgets::kit::common::{focusable, inert, tid};
use crate::widgets::kit::menu::{self, MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec};
use crate::widgets::kit::tooltip::screen_rect;
use crate::widgets::kit::{
    ButtonKind, ChipButton, SearchChanged, Tooltip, spawn_button, spawn_category,
    spawn_chip_button, spawn_search_field,
};
use crate::widgets::node_canvas::controls::{NodeControl, spawn_control};
use crate::widgets::node_canvas::{NodeCanvas, geom, type_color};

/// A row of the blackboard.
#[derive(Component, Clone, Debug)]
pub struct BlackboardRow {
    /// The property.
    pub name: String,
}

/// The filter field.
#[derive(Component)]
pub struct BlackboardSearch;

/// The **Unused** chip.
#[derive(Component)]
pub struct BlackboardUnused;

/// The `+` button.
#[derive(Component)]
pub struct BlackboardAdd;

/// The count in the header.
#[derive(Component)]
pub struct BlackboardCount;

/// The scroll area the sections are built in.
#[derive(Component)]
pub struct BlackboardContent;

/// The floating label that follows a row being dragged.
#[derive(Component)]
pub struct DragGhost;

/// Where a drag started (UI px) and what it carries.
#[derive(Component, Clone, Debug)]
pub struct RowDrag {
    start: Vec2,
    name: String,
    ghost: Option<Entity>,
}

#[derive(Default)]
pub(crate) struct Parts {
    root: Option<Entity>,
    content: Option<Entity>,
    key: u64,
    unused_label: Option<Entity>,
}

/// The nodes that read property `name`: `Property`, `StaticSwitchEnum`, `Curve`, `Gradient`, and
/// a `StaticSwitch` on the variant's def.
pub fn used_by(graph: &prism_nodes::Graph, name: &str) -> Vec<String> {
    let upper = name.to_ascii_uppercase();
    graph
        .nodes
        .iter()
        .filter(|n| match &n.op {
            Op::Property(p) | Op::StaticSwitchEnum(p) | Op::Curve(p) | Op::Gradient(p) => p == name,
            Op::StaticSwitch(c) => c == name || *c == upper,
            _ => false,
        })
        .map(|n| n.id.clone())
        .collect()
}

/// The section a property is listed in: `(id, title)`.
fn section_of(p: &Property) -> (&'static str, &'static str) {
    match p {
        Property::Param { .. } => ("params", "Params"),
        Property::Texture { .. } => ("textures", "Textures"),
        Property::Variant { .. } => ("variants", "Variants"),
        Property::Instance { .. } => ("instance", "Instance"),
        Property::Global { .. } => ("globals", "Globals"),
        Property::Curve { .. } | Property::Gradient { .. } => ("curves", "Curves and gradients"),
    }
}

const SECTIONS: [(&str, &str); 6] = [
    ("params", "Params"),
    ("textures", "Textures"),
    ("variants", "Variants"),
    ("instance", "Instance"),
    ("globals", "Globals"),
    ("curves", "Curves and gradients"),
];

fn type_of(p: &Property) -> Option<Ty> {
    match p {
        Property::Param { ty, .. }
        | Property::Variant { ty, .. }
        | Property::Instance { ty, .. }
        | Property::Curve { ty, .. } => Some(*ty),
        Property::Texture { dim, .. } => Some(Ty::Texture(*dim)),
        Property::Gradient { .. } => Some(Ty::Color),
        Property::Global { .. } => None,
    }
}

/// One row's data, captured when its section is built.
#[derive(Clone)]
struct RowData {
    name: String,
    ty: Option<Ty>,
    used: bool,
    control: Option<Control>,
    caption: String,
}

fn spawn_row(c: &mut Commands, theme: &PrismTheme, parent: Entity, r: &RowData) {
    let row = c
        .spawn((
            Node {
                height: Val::Px(30.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(0.0)),
                border: UiRect::left(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            BlackboardRow {
                name: r.name.clone(),
            },
            EntityCursor::System(SystemCursorIcon::Grab),
            focusable(),
            Tooltip::new(r.name.clone()).body(if r.used {
                "Used by the graph. Drag onto the canvas for a Property node."
            } else {
                "No node uses it yet. Drag onto the canvas for a Property node."
            }),
            tid(format!("nodes.blackboard.row.{}", r.name)),
            ChildOf(parent),
            Name::new("blackboard row"),
        ))
        .id();
    c.spawn((
        Node {
            width: Val::Px(12.0),
            height: Val::Px(12.0),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(Val::Px(6.0)),
            ..default()
        },
        BackgroundColor(type_color(theme, r.ty)),
        inert(),
        ChildOf(row),
    ));
    c.spawn((
        Text::new(r.name.clone()),
        theme.text(TextRole::Body),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            min_width: Val::Px(0.0),
            overflow: Overflow::clip(),
            ..default()
        },
        inert(),
        ChildOf(row),
    ));
    c.spawn((
        Node {
            width: Val::Px(7.0),
            height: Val::Px(7.0),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(if r.used {
            theme.color(token::STATUS_SUCCESS)
        } else {
            theme.color(token::TEXT_DISABLED)
        }),
        inert(),
        ChildOf(row),
    ));
    let holder = c
        .spawn((
            Node {
                width: Val::Px(92.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::FlexEnd,
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(row),
        ))
        .id();
    match &r.control {
        Some(ctl) => {
            spawn_control(c, holder, ctl);
        }
        None => {
            c.spawn((
                Text::new(r.caption.clone()),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                inert(),
                ChildOf(holder),
            ));
        }
    }
}

fn collect_rows(
    s: &Session,
    pickers: &Pickers,
    filter: &str,
    unused_only: bool,
) -> Vec<(&'static str, &'static str, Vec<RowData>)> {
    let mut out: Vec<(&'static str, &'static str, Vec<RowData>)> = SECTIONS
        .iter()
        .map(|(id, title)| (*id, *title, Vec::new()))
        .collect();
    for p in &s.graph.properties {
        let used = !used_by(&s.graph, p.name()).is_empty();
        if unused_only && used {
            continue;
        }
        if !filter.trim().is_empty()
            && !crate::widgets::kit::details::fuzzy(filter.trim(), p.name())
        {
            continue;
        }
        let control = panel_control(
            s,
            &ControlTarget::Prop {
                name: p.name().to_string(),
                part: PropertyPart::Default,
            },
            pickers,
        );
        let caption = match p {
            Property::Texture { dim, .. } => format!("{dim:?}"),
            Property::Global { fields, .. } => format!("{} fields", fields.len()),
            Property::Curve { .. } => "curve".into(),
            Property::Gradient { .. } => "gradient".into(),
            _ => String::new(),
        };
        let (id, _) = section_of(p);
        if let Some((_, _, rows)) = out.iter_mut().find(|(i, _, _)| *i == id) {
            rows.push(RowData {
                name: p.name().to_string(),
                ty: type_of(p),
                used,
                control,
                caption,
            });
        }
    }
    out
}

fn hash_of<T: std::hash::Hash>(t: &T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// Builds the zone's header and search once, and the sections whenever the list changes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    nodes_ui: Res<NodesUi>,
    editor: Res<GraphEditor>,
    index: Res<PgraphIndex>,
    theme: Res<PrismTheme>,
    kids: Query<&Children>,
    mut texts: Query<&mut Text>,
    mut chips: Query<&mut ChipButton, With<BlackboardUnused>>,
    mut rows: Query<(
        &BlackboardRow,
        &Hovered,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
    counts: Query<Entity, With<BlackboardCount>>,
    mut parts: Local<Parts>,
    mut quick: Local<u64>,
) {
    let Some(o) = nodes_ui.overlay else { return };
    let live = nodes_ui.canvas_open
        && nodes_ui.blackboard_open
        && nodes_ui.mode == WorkspaceMode::Workspace;
    if !live {
        return;
    }
    if parts.root != Some(o.root) {
        *parts = Parts::default();
        parts.root = Some(o.root);
        build_shell(&mut commands, &theme, o.blackboard, &mut parts);
        return;
    }
    let Some(content) = parts.content else { return };
    let Some(s) = editor.current() else {
        if parts.key != 1 {
            parts.key = 1;
            clear(&mut commands, &kids, content);
        }
        return;
    };
    // Idle frames cost a hash: the list, the counts and the chip are worked out when the revision of
    // the graph, the filter or the files changed; the rows' look (hover, selection) every frame.
    let q = hash_of(&(
        &s.path,
        s.revision,
        &nodes_ui.filter,
        nodes_ui.unused_only,
        index.generation,
        parts.key == 0,
    ));
    let moved = *quick != q;
    *quick = q;
    if !moved {
        style_rows(&nodes_ui, &theme, &mut rows);
        return;
    }
    let pickers = Pickers::of(&index);
    let key = hash_of(&(
        &s.path,
        s.graph
            .properties
            .iter()
            .map(|p| format!("{:?}", (p.kind_name(), p.name(), type_of(p))))
            .collect::<Vec<_>>(),
        used_names(s),
        &nodes_ui.filter,
        nodes_ui.unused_only,
    ))
    .max(2);
    let list_changed = parts.key != key;
    if list_changed {
        parts.key = key;
        clear(&mut commands, &kids, content);
        let sections = collect_rows(s, &pickers, &nodes_ui.filter, nodes_ui.unused_only);
        let total: usize = sections.iter().map(|(_, _, r)| r.len()).sum();
        if total == 0 {
            let msg = if s.graph.properties.is_empty() {
                "No properties yet. Add one with +, or promote a constant from the inspector."
            } else {
                "No property matches."
            };
            commands.spawn((
                Text::new(msg),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                TextLayout {
                    linebreak: LineBreak::WordBoundary,
                    ..default()
                },
                Node {
                    margin: UiRect::all(Val::Px(14.0)),
                    ..default()
                },
                ChildOf(content),
            ));
        }
        for (id, title, rows) in sections {
            if rows.is_empty() && nodes_ui.unused_only {
                continue;
            }
            let expanded = nodes_ui
                .open
                .get(&format!("bb.{id}"))
                .copied()
                .unwrap_or(matches!(id, "params" | "textures"));
            let th = theme.clone();
            let data = Arc::new(rows.clone());
            let builder: crate::widgets::kit::row::Builder =
                Arc::new(move |c: &mut Commands, parent: Entity| {
                    for r in data.iter() {
                        spawn_row(c, &th, parent, r);
                    }
                });
            spawn_category(
                &mut commands,
                &theme,
                content,
                format!("nodes.blackboard.{id}"),
                title,
                rows.len(),
                expanded,
                builder,
            );
        }
    }
    // The count and the Unused chip follow the graph.
    let unused = s
        .graph
        .properties
        .iter()
        .filter(|p| used_by(&s.graph, p.name()).is_empty())
        .count();
    for e in &counts {
        if let Ok(mut t) = texts.get_mut(e) {
            let want = format!("{}", s.graph.properties.len());
            if t.0 != want {
                t.0 = want;
            }
        }
    }
    for mut c in &mut chips {
        if c.on != nodes_ui.unused_only {
            c.on = nodes_ui.unused_only;
        }
        if let Ok(mut t) = texts.get_mut(c.label) {
            let want = format!("Unused {unused}");
            if t.0 != want {
                t.0 = want;
            }
        }
    }
    let _ = parts.unused_label;
    style_rows(&nodes_ui, &theme, &mut rows);
}

/// The look of the rows: the selected property's, the one under the pointer.
fn style_rows(
    nodes_ui: &NodesUi,
    theme: &PrismTheme,
    rows: &mut Query<(
        &BlackboardRow,
        &Hovered,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
) {
    for (r, hovered, mut bg, mut border) in rows.iter_mut() {
        let sel = nodes_ui.property.as_deref() == Some(r.name.as_str());
        let (b, bc) = if sel {
            (
                theme.color(token::SELECTION_FILL),
                theme.color(token::ACCENT_GRAPH),
            )
        } else if hovered.get() {
            (theme.color(token::SURFACE_HIGH), Color::NONE)
        } else {
            (Color::NONE, Color::NONE)
        };
        if bg.0 != b {
            bg.0 = b;
        }
        let want = BorderColor::all(bc);
        if *border != want {
            *border = want;
        }
    }
}

fn used_names(s: &Session) -> Vec<String> {
    s.graph
        .properties
        .iter()
        .filter(|p| used_by(&s.graph, p.name()).is_empty())
        .map(|p| p.name().to_string())
        .collect()
}

fn clear(commands: &mut Commands, kids: &Query<&Children>, e: Entity) {
    if let Ok(k) = kids.get(e) {
        for c in k.iter() {
            commands.entity(c).despawn();
        }
    }
}

fn build_shell(c: &mut Commands, theme: &PrismTheme, zone: Entity, parts: &mut Parts) {
    // The header.
    let head = c
        .spawn((
            Node {
                height: Val::Px(36.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::horizontal(Val::Px(12.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(zone),
        ))
        .id();
    c.spawn((
        Text::new(Icon::Layers.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_SECONDARY)),
        inert(),
        ChildOf(head),
    ));
    c.spawn((
        Text::new("Blackboard"),
        theme.text(TextRole::SmallStrong),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        inert(),
        ChildOf(head),
    ));
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(head),
    ));
    c.spawn((
        Text::new("0"),
        theme.text(TextRole::Caption),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        BlackboardCount,
        inert(),
        ChildOf(head),
    ));
    let add = spawn_button(
        c,
        theme,
        head,
        "nodes.blackboard.add",
        "",
        Some(Icon::Plus),
        None,
        ButtonKind::Ghost,
        Pillar::Graph,
    );
    c.entity(add).try_insert((
        BlackboardAdd,
        Tooltip::new("Add a property").body("A param, a texture, a variant, an instance value."),
    ));
    // The filter and the Unused chip.
    let row = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(10.0), Val::Px(6.0)),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(zone),
        ))
        .id();
    let search = spawn_search_field(
        c,
        theme,
        row,
        "nodes.blackboard.search",
        "Filter properties",
    );
    c.entity(search).try_insert(BlackboardSearch);
    let chip = spawn_chip_button(
        c,
        theme,
        row,
        "nodes.blackboard.unused",
        "Unused 0",
        Some(Icon::EyeOff),
        false,
    );
    c.entity(chip).try_insert((
        BlackboardUnused,
        Node {
            align_self: AlignSelf::FlexStart,
            ..default()
        },
    ));
    // The sections.
    let content = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ScrollArea,
            BlackboardContent,
            tid("nodes.blackboard.content"),
            ChildOf(zone),
        ))
        .id();
    parts.content = Some(content);
    // The hint.
    c.spawn((
        Node {
            margin: UiRect::all(Val::Px(10.0)),
            padding: UiRect::all(Val::Px(10.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(6.0)),
            flex_shrink: 0.0,
            ..default()
        },
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        inert(),
        ChildOf(zone),
    ))
    .with_child((
        Text::new(
            "Drag a row onto the canvas to add a Property node. Alt-click a row to select where it is used.",
        ),
        theme.text(TextRole::Caption),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
    ));
}

// ---- observers ---------------------------------------------------------------------------------

fn on_search(
    ev: On<SearchChanged>,
    fields: Query<(), With<BlackboardSearch>>,
    mut ui: ResMut<NodesUi>,
) {
    if fields.contains(ev.entity) && ui.filter != ev.text {
        ui.filter.clone_from(&ev.text);
    }
}

fn on_unused(
    ev: On<ValueChange<bool>>,
    chips: Query<(), With<BlackboardUnused>>,
    mut ui: ResMut<NodesUi>,
) {
    if chips.contains(ev.source) {
        ui.unused_only = ev.value;
    }
}

/// A click on a row; `Alt` selects the nodes that use it; a double click edits the name.
#[allow(clippy::too_many_arguments)]
fn on_row_click(
    ev: On<PointerClick>,
    rows: Query<&BlackboardRow>,
    parents: Query<&ChildOf>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    editor: Res<GraphEditor>,
    mut nodes_ui: ResMut<NodesUi>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if ev.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    // The row itself, or what is inside it (a control's own click is the control's).
    let Some(row) = std::iter::once(ev.entity)
        .chain(parents.iter_ancestors(ev.entity))
        .find_map(|e| rows.get(e).ok())
    else {
        return;
    };
    let alt = keys
        .as_ref()
        .is_some_and(|k| k.pressed(KeyCode::AltLeft) || k.pressed(KeyCode::AltRight));
    if alt {
        if let Some(s) = editor.current() {
            // The nodes are the selection (a property and a node are not selected together).
            out.write(NodesPanelCommand::Select {
                nodes: used_by(&s.graph, &row.name),
                extend: false,
            });
        }
        return;
    }
    ui.write(NodesUiCommand::SelectProperty(Some(row.name.clone())));
    // A double click renames: the cursor goes to the name field of the inspector.
    if ev.count >= 2 {
        nodes_ui.rename = Some(row.name.clone());
    }
}

/// `+`: the kinds.
fn on_add_click(
    ev: On<bevy::ui_widgets::Activate>,
    adds: Query<(), With<BlackboardAdd>>,
    mut commands: Commands,
) {
    if !adds.contains(ev.entity) {
        return;
    }
    let e = ev.entity;
    commands.queue(move |w: &mut World| {
        let items: Vec<MenuItem> = PROPERTY_KINDS
            .iter()
            .map(|k| {
                MenuEntry::new(
                    format!("add.{k}"),
                    format!("Add {}", k.to_ascii_lowercase()),
                )
                .into()
            })
            .collect();
        let rect = {
            let (Some(c), Some(t)) = (w.get::<ComputedNode>(e), w.get::<UiGlobalTransform>(e))
            else {
                return;
            };
            screen_rect(c, t)
        };
        menu::open_menu(
            w,
            e,
            MenuSpec {
                items: Arc::new(items),
                search: false,
            },
            MenuOrigin::Below(rect),
            None,
        );
    });
}

fn on_add_chosen(
    ev: On<MenuChosen>,
    adds: Query<(), With<BlackboardAdd>>,
    editor: Res<GraphEditor>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut ui: MessageWriter<NodesUiCommand>,
) {
    if !adds.contains(ev.entity) {
        return;
    }
    let (Some(kind), Some(s)) = (ev.id.strip_prefix("add."), editor.current()) else {
        return;
    };
    let name = fresh_property_name(&s.graph, &kind.to_ascii_lowercase());
    if let Some(property) = new_property(kind, &name, Ty::F32) {
        out.write(NodesPanelCommand::AddProperty {
            property: Box::new(property),
        });
        ui.write(NodesUiCommand::SelectProperty(Some(name)));
    }
}

fn on_drag_start(
    ev: On<PointerDragStart>,
    rows: Query<&BlackboardRow>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    theme: Res<PrismTheme>,
    mut commands: Commands,
) {
    let Ok(row) = rows.get(ev.entity) else { return };
    let Ok((c, t)) = nodes.get(ev.entity) else {
        return;
    };
    let r = screen_rect(c, t);
    let start = r.center();
    let ghost = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(start.x - 40.0),
                top: Val::Px(start.y - 12.0),
                height: Val::Px(24.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(0.0)),
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::ACCENT_GRAPH)),
            GlobalZIndex(layer::TOOLTIP),
            Pickable::IGNORE,
            DragGhost,
            Name::new("blackboard drag ghost"),
        ))
        .with_child((
            Text::new(format!("Property: {}", row.name)),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(ev.entity).insert(RowDrag {
        start,
        name: row.name.clone(),
        ghost: Some(ghost),
    });
}

fn on_drag(
    ev: On<PointerDrag>,
    drags: Query<&RowDrag>,
    scale: Res<UiScale>,
    mut nodes: Query<&mut Node>,
) {
    let Ok(d) = drags.get(ev.entity) else { return };
    let Some(g) = d.ghost else { return };
    let _ = d.start;
    // The pointer's position is in the target's logical px: UI px times the UI scale.
    let p = ev.pointer.position / scale.0.max(0.01);
    if let Ok(mut n) = nodes.get_mut(g) {
        n.left = Val::Px(p.x - 40.0);
        n.top = Val::Px(p.y - 12.0);
    }
}

/// Released over the canvas: a Property node is added there.
#[allow(clippy::too_many_arguments)]
fn on_drag_end(
    ev: On<PointerDragEnd>,
    drags: Query<&RowDrag>,
    scale: Res<UiScale>,
    nodes_ui: Res<NodesUi>,
    canvases: Query<(&NodeCanvas, &ComputedNode, &UiGlobalTransform)>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut commands: Commands,
) {
    let Ok(d) = drags.get(ev.entity) else { return };
    if let Some(g) = d.ghost {
        commands.entity(g).despawn();
    }
    commands.entity(ev.entity).remove::<RowDrag>();
    let drop = ev.pointer.position / scale.0.max(0.01);
    let Some(o) = nodes_ui.overlay else { return };
    let Ok((canvas, c, t)) = canvases.get(o.canvas.viewport) else {
        return;
    };
    let rect = screen_rect(c, t);
    if !rect.contains(drop) {
        return;
    }
    let at = canvas.to_canvas(drop - rect.min);
    out.write(NodesPanelCommand::AddNode {
        key: format!("prop:{}", d.name),
        at: (geom::snap(at.x - 100.0), geom::snap(at.y - 16.0)),
        from: None,
    });
}

pub(crate) fn build_observers(app: &mut App) {
    app.add_observer(on_search)
        .add_observer(on_unused)
        .add_observer(on_row_click)
        .add_observer(on_add_click)
        .add_observer(on_add_chosen)
        .add_observer(on_drag_start)
        .add_observer(on_drag)
        .add_observer(on_drag_end);
}

#[allow(unused)]
fn _uses(_: &NodeControl) {}
