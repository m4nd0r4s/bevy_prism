//! **SPIKE** (b) of U0: `bevy_ui_widgets::popover` as a tooltip and as a context menu.
//!
//! What it found about `Popover` (0.20.1):
//!
//! - It positions a node relative to its **parent entity**, picking the first of
//!   [`Popover::positions`] with the least area outside the window. There is no shifting or
//!   clamping, only the choice among the listed placements, so "flip and clamp" is a list: bottom,
//!   top, then the `End` and `Center` alignments of both.
//! - A tooltip that is a child of its target would be clipped by any ancestor with `Overflow`
//!   clipping and scaled by the node canvas's `UiTransform`. So the **one shared tooltip** hangs
//!   under a root-level **anchor** node whose box is set to the hovered target's box (its
//!   `UiGlobalTransform` corners, so a target inside the scaled canvas works); the tooltip is the
//!   anchor's only child, never reparented.
//! - A context menu is the same thing with a 1 px anchor at the pointer, spawned on the secondary
//!   press and despawned on close.

use bevy::picking::events::{PointerClick, PointerPress};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerAction, PointerButton, PointerId, PointerInput};
use bevy::prelude::*;

use crate::theme::{default_color, token};
use bevy::ui_widgets::popover::{Popover, PopoverAlign, PopoverPlacement, PopoverSide};

use crate::testing::TestId;

/// Delay before the first tooltip, seconds.
pub const DELAY: f32 = 0.5;
/// Delay of the next tooltip within [`FOLLOW_WINDOW`] of the last one hiding, seconds.
pub const FOLLOW_UP: f32 = 0.15;
/// How long after a tooltip hides the short delay applies, seconds.
pub const FOLLOW_WINDOW: f32 = 1.0;
/// Widest a tooltip gets, logical px.
pub const MAX_WIDTH: f32 = 320.0;

/// The text of the tooltip a control (or anything under it) shows.
#[derive(Component, Clone, Debug)]
pub struct TooltipText(pub String);

/// A secondary click on the control (or anything under it) opens a menu with these entries.
#[derive(Component, Clone, Debug)]
pub struct ContextMenuSpec(pub Vec<String>);

/// The entry that was last chosen in a context menu, and how many menus have opened.
#[derive(Resource, Default, Debug)]
pub struct ContextMenuLog {
    /// `(target, entry index, entry text)` of the entries chosen so far.
    pub chosen: Vec<(Entity, usize, String)>,
    /// Menus opened.
    pub opened: u32,
}

/// Tooltips and context menus of the spike.
pub struct PopoverSpikePlugin;

impl Plugin for PopoverSpikePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TooltipState>()
            .init_resource::<ContextMenuLog>()
            .add_systems(Startup, spawn_tooltip)
            .add_systems(Update, (drive_tooltip, menu_escape));
    }
}

#[derive(Resource)]
struct TooltipState {
    /// The control under the pointer that has a tooltip.
    target: Option<Entity>,
    /// Real time at which the pointer arrived on it.
    since: f32,
    shown: bool,
    /// Real time at which a tooltip last hid.
    last_hidden: f32,
    /// A press, scroll or `Esc` hid the tooltip: it stays hidden until the pointer leaves.
    suppressed: Option<Entity>,
}

impl Default for TooltipState {
    fn default() -> Self {
        Self {
            target: None,
            since: 0.0,
            shown: false,
            last_hidden: f32::NEG_INFINITY,
            suppressed: None,
        }
    }
}

/// The root-level node that follows the hovered control's box.
#[derive(Component)]
pub struct TooltipAnchor;
/// The tooltip itself (a child of the anchor, positioned by `Popover`).
#[derive(Component)]
pub struct TooltipBubble;
#[derive(Component)]
struct TooltipLabel;

/// Placements tried in order: below and centered, above and centered, then aligned to the
/// control's start or end edge (what keeps a tooltip inside the window when the control is at an
/// edge).
fn tooltip_positions() -> Vec<PopoverPlacement> {
    let mut v = Vec::new();
    for align in [PopoverAlign::Center, PopoverAlign::Start, PopoverAlign::End] {
        for side in [PopoverSide::Bottom, PopoverSide::Top] {
            v.push(PopoverPlacement {
                side,
                align,
                gap: 6.0,
            });
        }
    }
    v
}

fn surface_float() -> Color {
    default_color(token::SURFACE_FLOAT)
}

fn border_default() -> Color {
    default_color(token::BORDER_DEFAULT)
}

fn elevation_2() -> BoxShadow {
    BoxShadow::new(
        default_color(token::SHADOW_POPOVER),
        Val::Px(0.0),
        Val::Px(8.0),
        Val::Px(0.0),
        Val::Px(24.0),
    )
}

fn spawn_tooltip(mut commands: Commands, fonts: Option<Res<crate::fonts::UiFonts>>) {
    let font = fonts.map(|f| f.sans(12.0, 400)).unwrap_or_default();
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Px(1.0),
                height: Val::Px(1.0),
                ..default()
            },
            GlobalZIndex(300),
            Pickable::IGNORE,
            TooltipAnchor,
            TestId::new("tooltip.anchor"),
        ))
        .with_children(|a| {
            a.spawn((
                Node {
                    display: Display::None,
                    max_width: Val::Px(MAX_WIDTH),
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(surface_float()),
                BorderColor::all(border_default()),
                elevation_2(),
                Popover {
                    positions: tooltip_positions(),
                    window_margin: 8.0,
                },
                Pickable::IGNORE,
                TooltipBubble,
                TestId::new("tooltip"),
            ))
            .with_children(|b| {
                b.spawn((
                    Text::new(""),
                    font,
                    TextColor(default_color(token::TEXT_PRIMARY)),
                    Pickable::IGNORE,
                    TooltipLabel,
                    TestId::new("tooltip.text"),
                ));
            });
        });
}

/// The control under the pointer that has a [`TooltipText`] (the pointer's hit or an ancestor).
fn hovered_tooltip_target(
    hover: &HoverMap,
    texts: &Query<&TooltipText>,
    parents: &Query<&ChildOf>,
) -> Option<Entity> {
    let hits = hover.get(&PointerId::Mouse)?;
    let mut best: Option<(Entity, f32)> = None;
    for (hit, data) in hits {
        let mut e = *hit;
        loop {
            if texts.contains(e) {
                // The nearest hit to the camera wins.
                if best.is_none_or(|(_, depth)| data.depth < depth) {
                    best = Some((e, data.depth));
                }
                break;
            }
            match parents.get(e) {
                Ok(p) => e = p.parent(),
                Err(_) => break,
            }
        }
    }
    best.map(|(e, _)| e)
}

#[allow(clippy::too_many_arguments)]
fn drive_tooltip(
    time: Res<Time<Real>>,
    hover: Res<HoverMap>,
    keys: Res<ButtonInput<KeyCode>>,
    mut inputs: MessageReader<PointerInput>,
    texts: Query<&TooltipText>,
    parents: Query<&ChildOf>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut state: ResMut<TooltipState>,
    mut anchor: Query<&mut Node, (With<TooltipAnchor>, Without<TooltipBubble>)>,
    mut bubble: Query<&mut Node, (With<TooltipBubble>, Without<TooltipAnchor>)>,
    mut label: Query<&mut Text, With<TooltipLabel>>,
) {
    let now = time.elapsed_secs();
    let target = hovered_tooltip_target(&hover, &texts, &parents);

    // A press, a scroll or Esc hides the tooltip until the pointer leaves the control.
    let mut dismissed = keys.just_pressed(KeyCode::Escape);
    for input in inputs.read() {
        dismissed |= matches!(
            input.action,
            PointerAction::Press(_) | PointerAction::Scroll { .. }
        );
    }

    let Ok(mut bubble_node) = bubble.single_mut() else {
        return;
    };
    let hide = |node: &mut Node, state: &mut TooltipState| {
        if state.shown {
            node.display = Display::None;
            state.shown = false;
            state.last_hidden = now;
        }
    };

    if target != state.target {
        hide(&mut bubble_node, &mut state);
        state.target = target;
        state.since = now;
        state.suppressed = None;
    }
    if dismissed && state.target.is_some() {
        hide(&mut bubble_node, &mut state);
        state.suppressed = state.target;
    }
    let Some(t) = state.target else {
        return;
    };
    if state.shown || state.suppressed == Some(t) {
        return;
    }
    let follow = now - state.last_hidden <= FOLLOW_WINDOW;
    let delay = if keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight) {
        0.0
    } else if follow {
        FOLLOW_UP
    } else {
        DELAY
    };
    if now - state.since < delay {
        return;
    }
    // Show: the anchor takes the control's box, the label its text.
    let (Ok(text), Ok((computed, transform))) = (texts.get(t), nodes.get(t)) else {
        return;
    };
    let rect = {
        let half = computed.size() * 0.5;
        let corners = [
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ]
        .map(|c| transform.affine().transform_point2(c) * computed.inverse_scale_factor());
        Rect {
            min: corners.iter().copied().reduce(Vec2::min).unwrap(),
            max: corners.iter().copied().reduce(Vec2::max).unwrap(),
        }
    };
    if let Ok(mut a) = anchor.single_mut() {
        a.left = Val::Px(rect.min.x);
        a.top = Val::Px(rect.min.y);
        a.width = Val::Px(rect.width());
        a.height = Val::Px(rect.height());
    }
    if let Ok(mut l) = label.single_mut() {
        l.0 = text.0.clone();
    }
    bubble_node.display = Display::Flex;
    state.shown = true;
}

/// Whether the shared tooltip is showing (for tests and examples).
pub fn tooltip_visible(world: &World) -> bool {
    world.resource::<TooltipState>().shown
}

fn menu_escape(
    keys: Res<ButtonInput<KeyCode>>,
    menus: Query<Entity, Or<(With<MenuScrim>, With<MenuRoot>)>>,
    mut commands: Commands,
) {
    if keys.just_pressed(KeyCode::Escape) {
        for e in &menus {
            commands.entity(e).despawn();
        }
    }
}

// ---- context menu --------------------------------------------------------------------------

#[derive(Component)]
struct MenuScrim;

#[derive(Component)]
struct MenuRoot;

/// Makes a secondary press on `entity` (or anything under it) open its [`ContextMenuSpec`].
pub fn context_menu_on(commands: &mut EntityCommands, entries: &[&str]) {
    commands
        .insert(ContextMenuSpec(
            entries.iter().map(|s| s.to_string()).collect(),
        ))
        .observe(open_context_menu);
}

fn menu_positions() -> Vec<PopoverPlacement> {
    // At the pointer: below-right, below-left, above-right, above-left.
    let mut v = Vec::new();
    for side in [PopoverSide::Bottom, PopoverSide::Top] {
        for align in [PopoverAlign::Start, PopoverAlign::End] {
            v.push(PopoverPlacement {
                side,
                align,
                gap: 0.0,
            });
        }
    }
    v
}

#[allow(clippy::too_many_arguments)]
fn open_context_menu(
    mut press: On<PointerPress>,
    specs: Query<&ContextMenuSpec>,
    menus: Query<Entity, With<MenuScrim>>,
    roots: Query<Entity, With<MenuRoot>>,
    ui_scale: Res<UiScale>,
    fonts: Option<Res<crate::fonts::UiFonts>>,
    mut log: ResMut<ContextMenuLog>,
    mut commands: Commands,
) {
    if press.button != PointerButton::Secondary {
        return;
    }
    let Ok(spec) = specs.get(press.entity) else {
        return;
    };
    // The innermost control with a menu handles it (the press bubbles up otherwise).
    press.propagate(false);
    let target = press.entity;
    for m in &menus {
        commands.entity(m).despawn();
    }
    for m in &roots {
        commands.entity(m).despawn();
    }
    log.opened += 1;
    let at = press.pointer.position / ui_scale.0;
    let font = fonts.map(|f| f.sans(13.0, 400)).unwrap_or_default();
    // A scrim under the menu takes any press outside it and closes the menu.
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            GlobalZIndex(290),
            MenuScrim,
            TestId::new("menu.scrim"),
        ))
        .observe(
            |_: On<PointerPress>,
             menus: Query<Entity, Or<(With<MenuScrim>, With<MenuRoot>)>>,
             mut commands: Commands| {
                for e in &menus {
                    commands.entity(e).despawn();
                }
            },
        );
    let anchor = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(at.x),
                top: Val::Px(at.y),
                width: Val::Px(1.0),
                height: Val::Px(1.0),
                ..default()
            },
            GlobalZIndex(300),
            Pickable::IGNORE,
            MenuRoot,
        ))
        .id();
    commands.entity(anchor).with_children(|a| {
        a.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                min_width: Val::Px(168.0),
                padding: UiRect::all(Val::Px(4.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(surface_float()),
            BorderColor::all(border_default()),
            elevation_2(),
            Popover {
                positions: menu_positions(),
                window_margin: 6.0,
            },
            TestId::new("menu"),
        ))
        .with_children(|m| {
            for (i, entry) in spec.0.iter().enumerate() {
                m.spawn((
                    Node {
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    TestId::new(format!("menu.item.{i}")),
                ))
                .observe(
                    move |click: On<PointerClick>,
                          mut log: ResMut<ContextMenuLog>,
                          roots: Query<Entity, With<MenuRoot>>,
                          scrims: Query<Entity, With<MenuScrim>>,
                          texts: Query<&Text>,
                          children: Query<&Children>,
                          mut commands: Commands| {
                        let label = children
                            .get(click.entity)
                            .ok()
                            .and_then(|c| c.first().and_then(|e| texts.get(*e).ok()))
                            .map(|t| t.0.clone())
                            .unwrap_or_default();
                        log.chosen.push((target, i, label));
                        for e in roots.iter().chain(scrims.iter()) {
                            commands.entity(e).despawn();
                        }
                    },
                )
                .observe(
                    |over: On<bevy::picking::events::PointerOver>,
                     mut q: Query<&mut BackgroundColor>| {
                        if let Ok(mut bg) = q.get_mut(over.entity) {
                            bg.0 = default_color(token::BORDER_DEFAULT);
                        }
                    },
                )
                .observe(
                    |out: On<bevy::picking::events::PointerOut>,
                     mut q: Query<&mut BackgroundColor>| {
                        if let Ok(mut bg) = q.get_mut(out.entity) {
                            bg.0 = Color::NONE;
                        }
                    },
                )
                .with_children(|row| {
                    row.spawn((
                        Text::new(entry.clone()),
                        font.clone(),
                        TextColor(default_color(token::TEXT_PRIMARY)),
                        Pickable::IGNORE,
                    ));
                });
            }
        });
    });
}
