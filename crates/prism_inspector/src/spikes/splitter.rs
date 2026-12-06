//! **SPIKE** (c) of U0: a splitter built from `PointerDragStart`, `PointerDrag` and
//! `PointerDragEnd` that writes one `Node.width`, with a resize cursor (`EntityCursor`, kept for
//! the whole drag with `OverrideCursor`), and a column of about 1,500 entities to measure what a
//! resize costs per frame.

use bevy::picking::cursor::{EntityCursor, OverrideCursor};
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerOut, PointerOver,
};
use bevy::prelude::*;

use crate::theme::{default_color, token};
use bevy::window::SystemCursorIcon;

use crate::testing::TestId;

/// A splitter handle: which zone it resizes and within which limits.
#[derive(Component, Clone, Debug)]
pub struct Splitter {
    /// The zone whose `Node.width` is written.
    pub zone: Entity,
    /// Narrowest, logical px.
    pub min: f32,
    /// Widest, logical px.
    pub max: f32,
    /// The width a double click restores.
    pub default: f32,
    /// `1.0` when the handle is the zone's right edge (dragging right widens it), `-1.0` when it is
    /// its left edge (the inspector's right zone: dragging left widens it).
    pub grow: f32,
}

/// The width the zone had when the drag started.
#[derive(Component)]
struct DragOrigin(f32);

/// Handle thickness, logical px (the hit area; the visible line is 1 px).
pub const HANDLE_W: f32 = 4.0;

const IDLE: Color = Color::NONE;

fn hot() -> Color {
    default_color(token::ACCENT_GRAPH)
}

/// Spawns the handle as a child of `parent` (a row that holds the zone and the handle).
pub fn spawn_splitter(commands: &mut Commands, parent: Entity, splitter: Splitter) -> Entity {
    commands
        .spawn((
            Node {
                width: Val::Px(HANDLE_W),
                align_self: AlignSelf::Stretch,
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(IDLE),
            EntityCursor::System(SystemCursorIcon::ColResize),
            splitter,
            TestId::new("split.handle"),
            ChildOf(parent),
        ))
        .observe(drag_start)
        .observe(drag)
        .observe(drag_end)
        .observe(reset_on_double_click)
        .observe(
            |over: On<PointerOver>, mut bg: Query<&mut BackgroundColor>| {
                if let Ok(mut bg) = bg.get_mut(over.entity) {
                    bg.0 = hot().with_alpha(0.6);
                }
            },
        )
        .observe(
            |out: On<PointerOut>,
             mut bg: Query<&mut BackgroundColor>,
             drags: Query<&DragOrigin>| {
                if let Ok(mut bg) = bg.get_mut(out.entity)
                    && !drags.contains(out.entity)
                {
                    bg.0 = IDLE;
                }
            },
        )
        .id()
}

fn px(v: Val) -> f32 {
    match v {
        Val::Px(p) => p,
        _ => 0.0,
    }
}

fn drag_start(
    start: On<PointerDragStart>,
    handles: Query<&Splitter>,
    nodes: Query<&Node>,
    mut bg: Query<&mut BackgroundColor>,
    mut cursor: ResMut<OverrideCursor>,
    mut commands: Commands,
) {
    let Ok(s) = handles.get(start.entity) else {
        return;
    };
    let width = nodes.get(s.zone).map_or(s.default, |n| px(n.width));
    commands.entity(start.entity).insert(DragOrigin(width));
    cursor.0 = Some(EntityCursor::System(SystemCursorIcon::ColResize));
    if let Ok(mut bg) = bg.get_mut(start.entity) {
        bg.0 = hot();
    }
}

fn drag(
    drag: On<PointerDrag>,
    handles: Query<(&Splitter, &DragOrigin)>,
    mut nodes: Query<&mut Node>,
    ui_scale: Res<UiScale>,
) {
    let Ok((s, origin)) = handles.get(drag.entity) else {
        return;
    };
    // The distance is in the target's logical px; the layout's px are `UiScale` times smaller.
    let width = (origin.0 + s.grow * drag.distance.x / ui_scale.0).clamp(s.min, s.max);
    if let Ok(mut zone) = nodes.get_mut(s.zone) {
        // Written only when it changes: a held pointer does not re-layout the tree.
        if zone.width != Val::Px(width) {
            zone.width = Val::Px(width);
        }
    }
}

fn drag_end(
    end: On<PointerDragEnd>,
    mut bg: Query<&mut BackgroundColor>,
    mut cursor: ResMut<OverrideCursor>,
    mut commands: Commands,
) {
    cursor.0 = None;
    commands.entity(end.entity).remove::<DragOrigin>();
    if let Ok(mut bg) = bg.get_mut(end.entity) {
        bg.0 = IDLE;
    }
}

fn reset_on_double_click(
    click: On<PointerClick>,
    handles: Query<&Splitter>,
    mut nodes: Query<&mut Node>,
) {
    if click.count < 2 {
        return;
    }
    if let Ok(s) = handles.get(click.entity)
        && let Ok(mut zone) = nodes.get_mut(s.zone)
    {
        zone.width = Val::Px(s.default);
    }
}

/// A column of `rows` rows of five entities each (the row, a label, a value, an icon, a swatch):
/// the shape of a Details panel, to give the splitter something to re-layout. Returns the column.
pub fn spawn_heavy_column(
    commands: &mut Commands,
    parent: Entity,
    rows: usize,
    fonts: &crate::fonts::UiFonts,
) -> Entity {
    let column = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                overflow: Overflow::hidden(),
                ..default()
            },
            TestId::new("split.column"),
            ChildOf(parent),
        ))
        .id();
    let label = fonts.sans(13.0, 400);
    let value = fonts.mono(12.0, 400);
    let icon = fonts.icon(14.0);
    for i in 0..rows {
        commands
            .spawn((
                Node {
                    height: Val::Px(26.0),
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                    column_gap: Val::Px(6.0),
                    align_items: AlignItems::Center,
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(if i % 2 == 0 {
                    default_color(token::SURFACE_RAISED)
                } else {
                    default_color(token::SURFACE_BASE)
                }),
                ChildOf(column),
            ))
            .with_children(|row| {
                row.spawn((
                    Text::new(crate::fonts::Icon::ChevronRight.glyph().to_string()),
                    icon.clone(),
                    TextColor(default_color(token::TEXT_TERTIARY)),
                ));
                row.spawn((
                    Text::new(format!("parameter_{i:03}")),
                    label.clone(),
                    TextColor(default_color(token::TEXT_SECONDARY)),
                    Node {
                        flex_grow: 1.0,
                        ..default()
                    },
                ));
                row.spawn((
                    Text::new(format!("{:.3}", i as f32 * 0.137)),
                    value.clone(),
                    TextColor(default_color(token::TEXT_PRIMARY)),
                ));
                row.spawn((
                    Node {
                        width: Val::Px(14.0),
                        height: Val::Px(14.0),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(Color::hsl((i * 37 % 360) as f32, 0.6, 0.55)),
                ));
            });
    }
    column
}
