//! The bottom drawer (§3.1): Problems, Code and History under the panel, resizable (its top
//! edge is a splitter) and collapsible. The content is a placeholder until the sessions that own
//! it (U5 History, U7 Code, U9 Problems); it is never blank: each tab shows an empty state that
//! says what will be there, and Problems already lists the error log.

use bevy::picking::cursor::EntityCursor;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::SystemCursorIcon;

use super::build::{icon_text, label};
use super::{DRAWER_BAR_H, DrawerTab, ShellAction, ShellButton, ShellLayout, ShellState};
use crate::fonts::Icon;
use crate::panels::InspectorUi;
use crate::theme::{PrismTheme, TextRole, token};
use crate::widgets::kit::common::{focusable, inert, set, tid};
use crate::widgets::kit::split::SplitChanged;
use crate::widgets::kit::{Tooltip, spawn_empty_state};
use prism_inspector_core::InspectorModel;

/// The drawer's content area.
#[derive(Component)]
pub struct DrawerBody;

/// A tab button of the drawer's bar.
#[derive(Component, Clone, Copy, Debug)]
pub struct DrawerTabButton(pub DrawerTab);

/// The underline of a drawer tab button.
#[derive(Component)]
pub struct DrawerUnderline(pub DrawerTab);

/// Spawns the bar and the body inside the drawer.
pub fn spawn_bar(c: &mut Commands, theme: &PrismTheme, drawer: Entity) {
    let bar = c
        .spawn((
            Node {
                height: Val::Px(DRAWER_BAR_H),
                flex_shrink: 0.0,
                align_items: AlignItems::Stretch,
                padding: UiRect::horizontal(Val::Px(8.0)),
                column_gap: Val::Px(2.0),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(drawer),
            Name::new("drawer bar"),
        ))
        .id();
    for t in DrawerTab::ALL {
        let b = c
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    padding: UiRect::horizontal(Val::Px(10.0)),
                    ..default()
                },
                ShellButton(ShellAction::DrawerTab(t)),
                DrawerTabButton(t),
                focusable(),
                EntityCursor::System(SystemCursorIcon::Pointer),
                tid(format!("shell.drawer.tab.{}", t.id())),
                ChildOf(bar),
            ))
            .id();
        c.spawn((
            label(
                theme,
                t.title(),
                TextRole::SmallStrong,
                token::TEXT_TERTIARY,
            ),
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
            DrawerUnderline(t),
            inert(),
            ChildOf(b),
        ));
    }
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(bar),
    ));
    let close = c
        .spawn((
            Node {
                width: Val::Px(DRAWER_BAR_H),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            ShellButton(ShellAction::ToggleDrawer),
            focusable(),
            EntityCursor::System(SystemCursorIcon::Pointer),
            Tooltip::new("Hide the drawer").kbd("Ctrl+J"),
            tid("shell.drawer.close"),
            ChildOf(bar),
        ))
        .id();
    c.spawn((
        icon_text(theme, Icon::Close, 14.0, theme.color(token::TEXT_SECONDARY)),
        ChildOf(close),
    ));
    c.spawn((
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            min_height: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            overflow: Overflow::hidden(),
            ..default()
        },
        DrawerBody,
        tid("shell.drawer.body"),
        ChildOf(drawer),
        Name::new("drawer body"),
    ));
}

/// The drawer was dragged: remember its height.
pub(crate) fn on_split(
    ev: On<SplitChanged>,
    ui: Res<InspectorUi>,
    time: Res<Time<Real>>,
    mut layout: ResMut<ShellLayout>,
    mut state: ResMut<ShellState>,
) {
    let Some(e) = ui.ui else { return };
    if ev.entity == e.drawer_handle && (layout.drawer_height - ev.size).abs() > 0.01 {
        layout.drawer_height = ev.size;
        state.layout_dirty_since = Some(time.elapsed_secs());
    }
}

/// Styles the tab buttons and builds the content of the shown tab (once per tab and per change of
/// what it lists).
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    ui: Res<InspectorUi>,
    layout: Res<ShellLayout>,
    theme: Res<PrismTheme>,
    model: Res<InspectorModel>,
    history: Res<super::history::HistoryState>,
    buttons: Query<(&DrawerTabButton, &Hovered, &Children)>,
    mut underlines: Query<(&DrawerUnderline, &mut BackgroundColor)>,
    mut ink: Query<&mut TextColor>,
    mut fills: Query<&mut BackgroundColor, Without<DrawerUnderline>>,
    bodies: Query<(Entity, Option<&Children>), With<DrawerBody>>,
    mut commands: Commands,
    mut built: Local<Option<(Entity, DrawerTab, usize, u64)>>,
) {
    if ui.ui.is_none() || !layout.drawer_open {
        *built = None;
        return;
    }
    for (b, hovered, kids) in &buttons {
        let active = b.0 == layout.drawer_tab;
        for k in kids.iter() {
            if let Ok(mut c) = ink.get_mut(k) {
                set(
                    &mut c.0,
                    theme.color(if active {
                        token::TEXT_PRIMARY
                    } else if hovered.get() {
                        token::TEXT_SECONDARY
                    } else {
                        token::TEXT_TERTIARY
                    }),
                );
            }
        }
    }
    for (u, mut bg) in &mut underlines {
        set(
            &mut bg.0,
            if u.0 == layout.drawer_tab {
                theme.color(token::ACCENT_TOOLS)
            } else {
                Color::NONE
            },
        );
    }
    let _ = &mut fills;
    let Ok((body, kids)) = bodies.single() else {
        return;
    };
    let key = (
        body,
        layout.drawer_tab,
        if layout.drawer_tab == DrawerTab::Problems {
            model.errors.len()
        } else {
            0
        },
        if layout.drawer_tab == DrawerTab::History {
            history_key(&history)
        } else {
            0
        },
    );
    if *built == Some(key) {
        return;
    }
    *built = Some(key);
    if let Some(kids) = kids {
        for k in kids.iter() {
            commands.entity(k).despawn();
        }
    }
    match layout.drawer_tab {
        DrawerTab::Problems if model.errors.is_empty() => {
            spawn_empty_state(
                &mut commands,
                &theme,
                body,
                "shell.drawer.empty.problems",
                Icon::Success,
                "No problems",
                "Shaders, pipelines, GPU and jobs are being watched.",
                None,
            );
        }
        DrawerTab::Problems => {
            let list = commands
                .spawn((
                    Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(Val::Px(6.0)),
                        row_gap: Val::Px(2.0),
                        ..default()
                    },
                    ChildOf(body),
                ))
                .id();
            for (i, e) in model.errors.iter().take(8).enumerate() {
                let msg = match e.location() {
                    Some(l) => format!("{} · {l}: {}", e.owner, e.message),
                    None => format!("{}: {}", e.owner, e.message),
                };
                let msg: String = if msg.chars().count() > 120 {
                    msg.chars().take(117).collect::<String>() + "…"
                } else {
                    msg
                };
                let row = commands
                    .spawn((
                        Node {
                            height: Val::Px(theme.metrics().row),
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(8.0),
                            padding: UiRect::horizontal(Val::Px(6.0)),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            overflow: Overflow::hidden(),
                            ..default()
                        },
                        ShellButton(ShellAction::Problems),
                        Hovered::default(),
                        EntityCursor::System(SystemCursorIcon::Pointer),
                        tid(format!("shell.drawer.error.{i}")),
                        ChildOf(list),
                    ))
                    .id();
                commands.spawn((
                    icon_text(&theme, Icon::Error, 12.0, theme.color(token::STATUS_ERROR)),
                    ChildOf(row),
                ));
                commands.spawn((
                    label(&theme, msg, TextRole::Small, token::TEXT_SECONDARY),
                    ChildOf(row),
                ));
            }
        }
        DrawerTab::Code => {
            spawn_empty_state(
                &mut commands,
                &theme,
                body,
                "shell.drawer.empty.code",
                Icon::Code,
                "No code to show",
                "Open a graph in Nodes: the WESL it generates will appear here.",
                None,
            );
        }
        DrawerTab::History if history.view.labels.is_empty() => {
            spawn_empty_state(
                &mut commands,
                &theme,
                body,
                "shell.drawer.empty.history",
                Icon::History,
                "Nothing to undo yet",
                "Every edit will be listed here with a label, and a click jumps back to it.",
                None,
            );
        }
        DrawerTab::History => spawn_history(&mut commands, &theme, body, &history),
    }
}

/// What the History tab was built from.
fn history_key(h: &super::history::HistoryState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut s = std::collections::hash_map::DefaultHasher::new();
    h.scope.hash(&mut s);
    h.title.hash(&mut s);
    h.view.labels.len().hash(&mut s);
    h.view.applied.hash(&mut s);
    h.view.labels.last().hash(&mut s);
    s.finish()
}

/// A small icon button of the History tab's header.
#[allow(clippy::too_many_arguments)]
fn header_button(
    c: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: &'static str,
    icon: Icon,
    action: ShellAction,
    enabled: bool,
    tip: Tooltip,
) {
    let e = c
        .spawn((
            Node {
                width: Val::Px(24.0),
                height: Val::Px(22.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            ShellButton(action),
            focusable(),
            EntityCursor::System(SystemCursorIcon::Pointer),
            tip,
            tid(id),
            ChildOf(parent),
        ))
        .id();
    if !enabled {
        c.entity(e).insert(bevy::ui::InteractionDisabled);
    }
    c.spawn((
        icon_text(
            theme,
            icon,
            14.0,
            theme.color(if enabled {
                token::TEXT_PRIMARY
            } else {
                token::TEXT_TERTIARY
            }),
        ),
        ChildOf(e),
    ));
}

/// The History tab: a header (the scope, the step count, undo and redo) and the steps, newest
/// first, the current position marked. A click on a step jumps there.
fn spawn_history(
    c: &mut Commands,
    theme: &PrismTheme,
    body: Entity,
    h: &super::history::HistoryState,
) {
    use super::history::HistoryRow;
    let n = h.view.labels.len();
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
    c.spawn((
        label(
            theme,
            format!("{} · {}", h.scope.kind(), h.title),
            TextRole::SmallStrong,
            token::TEXT_PRIMARY,
        ),
        tid("shell.drawer.history.scope"),
        ChildOf(head),
    ));
    c.spawn((
        label(
            theme,
            if n == 1 {
                "1 step".to_string()
            } else {
                format!("{n} steps")
            },
            TextRole::Small,
            token::TEXT_TERTIARY,
        ),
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
    header_button(
        c,
        theme,
        head,
        "shell.drawer.history.undo",
        Icon::Undo,
        ShellAction::Undo,
        h.view.can_undo(),
        Tooltip::new("Undo")
            .body(h.view.undo_label().unwrap_or("Nothing to undo").to_string())
            .kbd("⌘Z"),
    );
    header_button(
        c,
        theme,
        head,
        "shell.drawer.history.redo",
        Icon::Redo,
        ShellAction::Redo,
        h.view.can_redo(),
        Tooltip::new("Redo")
            .body(h.view.redo_label().unwrap_or("Nothing to redo").to_string())
            .kbd("⇧⌘Z"),
    );
    let list = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                padding: UiRect::new(Val::Px(6.0), Val::Px(6.0), Val::Px(0.0), Val::Px(6.0)),
                row_gap: Val::Px(1.0),
                overflow: Overflow::scroll_y(),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            tid("shell.drawer.history.list"),
            ChildOf(body),
        ))
        .id();
    // Newest first; the last row is the state before the first step.
    let row_h = theme.metrics().row;
    let mut rows: Vec<(usize, String)> = h
        .view
        .labels
        .iter()
        .enumerate()
        .map(|(i, l)| (i + 1, l.clone()))
        .rev()
        .collect();
    rows.push((0, "Original".to_string()));
    for (applied, text) in rows {
        let current = applied == h.view.applied;
        let undone = applied > h.view.applied;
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
                    theme.color(token::ACCENT_TOOLS)
                } else {
                    Color::NONE
                }),
                ShellButton(ShellAction::HistoryJump(applied)),
                HistoryRow { applied, current },
                Hovered::default(),
                EntityCursor::System(SystemCursorIcon::Pointer),
                tid(format!("shell.drawer.history.step.{applied}")),
                ChildOf(list),
            ))
            .id();
        c.spawn((
            label(
                theme,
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
            ),
            ChildOf(row),
        ));
        c.spawn((
            Node {
                flex_grow: 1.0,
                ..default()
            },
            inert(),
            ChildOf(row),
        ));
        let tag = if current {
            Some(("current", token::ACCENT_TOOLS))
        } else if undone {
            Some(("undone", token::TEXT_TERTIARY))
        } else {
            None
        };
        if let Some((t, tone)) = tag {
            c.spawn((label(theme, t, TextRole::Caption, tone), ChildOf(row)));
        }
    }
}
