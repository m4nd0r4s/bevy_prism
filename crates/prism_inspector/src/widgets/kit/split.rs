//! `SplitView`: two zones and a draggable edge between them (§3.1; prism-az1.18), from the U0
//! splitter spike (`docs/spikes/ux.md` (c)).
//!
//! The handle is 4 px, shows a resize cursor and keeps it for the whole drag
//! (`OverrideCursor`), writes **one** `Node` size and only when it changes, and never re-lays-out
//! on a click: nothing moves until the pointer is 3 px away. A double click, or `Enter` on the
//! focused handle, restores the default; the arrow keys resize by 8 px (`Shift` 32), `Home` and
//! `End` go to the limits.
//!
//! The rules the spike found (they are why the zones are built this way):
//!
//! - `Overflow::clip()` does **not** constrain layout, `Overflow::hidden()` does: a zone with
//!   `clip()` grows to its content and takes its handle with it.
//! - A root node's percentages resolve against nothing: size the root with `vw` and `vh`.
//! - `PointerDrag::distance` is in the target's logical px, UI px times `UiScale`.
//!
//! The size reaches the host as [`SplitChanged`] (U3 persists it).

use std::borrow::Cow;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::picking::cursor::{EntityCursor, OverrideCursor};
use bevy::picking::events::{PointerClick, PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::SystemCursorIcon;

use super::common::{Mods, focusable, set, tid};
use crate::theme::{PrismTheme, token};

/// Handle thickness, logical px.
pub const HANDLE: f32 = 4.0;
/// A press that moves less than this (UI px) is a click and changes nothing.
pub const SLOP: f32 = 3.0;

/// Which way the handle moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// A vertical edge: resizes a width.
    Horizontal,
    /// A horizontal edge: resizes a height.
    Vertical,
}

/// A split handle: which zone it resizes and within which limits.
#[derive(Component, Clone, Debug)]
pub struct SplitHandle {
    /// The zone whose `Node` size is written.
    pub zone: Entity,
    /// Which size.
    pub axis: Axis,
    /// Smallest, logical px.
    pub min: f32,
    /// Largest, logical px.
    pub max: f32,
    /// What a double click restores.
    pub default: f32,
    /// `1.0` when the handle is the zone's far edge (dragging toward the end widens it), `-1.0`
    /// when it is its near edge (the inspector's right zone: dragging left widens it).
    pub grow: f32,
}

/// The size the zone had when the drag started, and whether it passed the slop.
#[derive(Component)]
pub struct DragOrigin {
    size: f32,
    moved: bool,
}

/// The zone was resized.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct SplitChanged {
    /// The handle.
    #[event_target]
    pub entity: Entity,
    /// The zone's new size, logical px.
    pub size: f32,
}

/// The entities of a [`spawn_split_view`].
#[derive(Clone, Copy, Debug)]
pub struct SplitParts {
    /// The row (or column) that holds the zones.
    pub root: Entity,
    /// The zone with the size.
    pub first: Entity,
    /// The handle.
    pub handle: Entity,
    /// The zone that takes the rest.
    pub second: Entity,
}

/// Spawns two zones and the handle between them under `parent`: the first has `size` px along the
/// axis, the second takes the rest. `grow` is `1.0` for a first zone that a drag toward the end
/// widens.
#[allow(clippy::too_many_arguments)]
pub fn spawn_split_view(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    axis: Axis,
    size: f32,
    (min, max): (f32, f32),
) -> SplitParts {
    let id: Cow<'static, str> = id.into();
    let horizontal = axis == Axis::Horizontal;
    let root = commands
        .spawn((
            Node {
                flex_direction: if horizontal {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                },
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                min_height: Val::Px(0.0),
                ..default()
            },
            ChildOf(parent),
            Name::new("split view"),
        ))
        .id();
    // `hidden`, not `clip`: only `hidden` constrains layout.
    let mut zone = Node {
        flex_shrink: 0.0,
        overflow: Overflow::hidden(),
        ..default()
    };
    if horizontal {
        zone.width = Val::Px(size);
    } else {
        zone.height = Val::Px(size);
    }
    let first = commands
        .spawn((zone, tid(format!("{id}.first")), ChildOf(root)))
        .id();
    let handle = spawn_split_handle(
        commands,
        theme,
        root,
        format!("{id}.handle"),
        SplitHandle {
            zone: first,
            axis,
            min,
            max,
            default: size,
            grow: 1.0,
        },
    );
    let second = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                min_height: Val::Px(0.0),
                overflow: Overflow::hidden(),
                ..default()
            },
            tid(format!("{id}.second")),
            ChildOf(root),
        ))
        .id();
    SplitParts {
        root,
        first,
        handle,
        second,
    }
}

/// Spawns a handle as a child of `parent` (a row or column that holds the zone and the handle).
pub fn spawn_split_handle(
    commands: &mut Commands,
    _theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    handle: SplitHandle,
) -> Entity {
    let horizontal = handle.axis == Axis::Horizontal;
    let mut node = Node {
        align_self: AlignSelf::Stretch,
        flex_shrink: 0.0,
        ..default()
    };
    if horizontal {
        node.width = Val::Px(HANDLE);
    } else {
        node.height = Val::Px(HANDLE);
    }
    commands
        .spawn((
            node,
            BackgroundColor(Color::NONE),
            EntityCursor::System(if horizontal {
                SystemCursorIcon::ColResize
            } else {
                SystemCursorIcon::RowResize
            }),
            focusable(),
            handle,
            // A resize edge is 4 px by nature (and has a keyboard).
            #[cfg(any(test, feature = "testing"))]
            crate::testing::layout::HitExempt,
            tid(id.into()),
            ChildOf(parent),
            Name::new("split handle"),
        ))
        .id()
}

fn size_of(node: &Node, axis: Axis) -> Option<f32> {
    match if axis == Axis::Horizontal {
        node.width
    } else {
        node.height
    } {
        Val::Px(p) => Some(p),
        _ => None,
    }
}

fn write_size(node: &mut Node, axis: Axis, size: f32) -> bool {
    let slot = if axis == Axis::Horizontal {
        &mut node.width
    } else {
        &mut node.height
    };
    // Written only when it changes: a held pointer does not re-layout the tree.
    if *slot != Val::Px(size) {
        *slot = Val::Px(size);
        true
    } else {
        false
    }
}

pub(super) fn on_drag_start(
    ev: On<PointerDragStart>,
    handles: Query<&SplitHandle>,
    zones: Query<&Node>,
    mut cursor: ResMut<OverrideCursor>,
    mut commands: Commands,
) {
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    let size = zones
        .get(h.zone)
        .ok()
        .and_then(|n| size_of(n, h.axis))
        .unwrap_or(h.default);
    commands
        .entity(ev.entity)
        .try_insert(DragOrigin { size, moved: false });
    cursor.0 = Some(EntityCursor::System(if h.axis == Axis::Horizontal {
        SystemCursorIcon::ColResize
    } else {
        SystemCursorIcon::RowResize
    }));
}

pub(super) fn on_drag(
    ev: On<PointerDrag>,
    mut handles: Query<(&SplitHandle, &mut DragOrigin)>,
    mut zones: Query<&mut Node>,
    ui_scale: Res<UiScale>,
    mut commands: Commands,
) {
    let Ok((h, mut origin)) = handles.get_mut(ev.entity) else {
        return;
    };
    // The distance is in the target's logical px; the layout's px are `UiScale` times smaller.
    let d = if h.axis == Axis::Horizontal {
        ev.distance.x
    } else {
        ev.distance.y
    } / ui_scale.0;
    if !origin.moved && ev.distance.length() / ui_scale.0 <= SLOP {
        return;
    }
    origin.moved = true;
    let size = (origin.size + h.grow * d).clamp(h.min, h.max);
    if let Ok(mut zone) = zones.get_mut(h.zone)
        && write_size(&mut zone, h.axis, size)
    {
        commands.trigger(SplitChanged {
            entity: ev.entity,
            size,
        });
    }
}

pub(super) fn on_drag_end(
    ev: On<PointerDragEnd>,
    handles: Query<(), With<SplitHandle>>,
    mut cursor: ResMut<OverrideCursor>,
    mut commands: Commands,
) {
    if handles.contains(ev.entity) {
        cursor.0 = None;
        commands.entity(ev.entity).try_remove::<DragOrigin>();
    }
}

pub(super) fn on_double_click(
    ev: On<PointerClick>,
    handles: Query<&SplitHandle>,
    mut zones: Query<&mut Node>,
    mut commands: Commands,
) {
    if ev.count < 2 {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    if let Ok(mut zone) = zones.get_mut(h.zone)
        && write_size(&mut zone, h.axis, h.default)
    {
        commands.trigger(SplitChanged {
            entity: ev.entity,
            size: h.default,
        });
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    handles: Query<&SplitHandle>,
    mut zones: Query<&mut Node>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(h) = handles.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed || ev.original_event_target() != hop {
        return;
    }
    let Ok(mut zone) = zones.get_mut(h.zone) else {
        return;
    };
    let now = size_of(&zone, h.axis).unwrap_or(h.default);
    let step = if Mods::read(&keys).shift { 32.0 } else { 8.0 };
    let toward_end = match (h.axis, &ev.input.logical_key) {
        (Axis::Horizontal, Key::ArrowRight) | (Axis::Vertical, Key::ArrowDown) => Some(step),
        (Axis::Horizontal, Key::ArrowLeft) | (Axis::Vertical, Key::ArrowUp) => Some(-step),
        _ => None,
    };
    let next = match (&ev.input.logical_key, toward_end) {
        (_, Some(d)) => (now + h.grow * d).clamp(h.min, h.max),
        (Key::Home, _) => h.min,
        (Key::End, _) => h.max,
        (Key::Enter, _) => h.default,
        _ => return,
    };
    ev.propagate(false);
    if write_size(&mut zone, h.axis, next) {
        commands.trigger(SplitChanged {
            entity: hop,
            size: next,
        });
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    mut handles: Query<(&Hovered, Has<DragOrigin>, &mut BackgroundColor), With<SplitHandle>>,
) {
    for (hovered, dragging, mut bg) in &mut handles {
        let want = if dragging {
            theme.color(token::ACCENT_GRAPH)
        } else if hovered.get() {
            theme.color_a(token::ACCENT_GRAPH, 0.6)
        } else {
            Color::NONE
        };
        set(&mut bg.0, want);
    }
}
