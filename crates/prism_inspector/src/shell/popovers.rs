//! The two popovers of the status bar: **settings** (§3.8.5, §3.8.6; prism-az1.28) and the
//! **notification center** (§3.6).
//!
//! Settings are kit widgets (an enum field, a number field, toggles) on [`UiPrefs`] and
//! [`ShellLayout`]: density, UI scale, zone width, reduce motion, the viewport inset, do not
//! disturb, the theme and the key map (placeholders: one theme and one key map exist until
//! U8 and the light theme), a button that reloads the theme file, and the list of the shortcuts.
//! A change of density, scale or palette **rebuilds the panels** (the shell watches the theme).
//!
//! The notification center keeps the last 50 toasts, newest first, filterable by severity. U5
//! extends it (progress toasts, actions that stay).

use std::collections::VecDeque;

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::picking::events::PointerPress;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ScrollArea, ValueChange};

use super::build::{Transient, icon_text, label, spawn_kbd};
use super::{STATUS_H, ShellLayout, ShellMetrics};
use crate::fonts::Icon;
use crate::panels::InspectorUi;
use crate::theme::{
    Density, Elevation, PrismTheme, TextRole, UI_SCALE_RANGE, UiPrefs, box_shadow, layer, token,
};
use crate::widgets::controls::{button, plain_button};
use crate::widgets::kit::common::{inert, tid};
use crate::widgets::kit::{
    EnumField, EnumSpec, NumberField, NumberSpec, Severity, ShowToast, ToggleField,
    spawn_chip_button, spawn_enum_field, spawn_number_field, spawn_toggle_field,
};

/// How many notifications are kept.
pub const LOG_CAP: usize = 50;

/// One entry of the notification history.
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    /// The severity.
    pub severity: Severity,
    /// What happened.
    pub title: String,
    /// One line of detail.
    pub detail: String,
    /// Real time it appeared, seconds since start.
    pub at: f32,
    /// Days since the Unix epoch (UTC) when it appeared: the list groups by day.
    pub day: u64,
    /// What the toast was keyed by: the same one again is counted, not listed twice.
    pub key: String,
    /// How many times it happened.
    pub count: u32,
}

/// The day number (UTC) now.
pub fn today() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400)
}

/// The heading of a day group.
pub fn day_label(day: u64, today: u64) -> String {
    match today.saturating_sub(day) {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        n => format!("{n} days ago"),
    }
}

/// The toasts' history.
#[derive(Resource, Default, Debug)]
pub struct NotificationLog {
    /// Newest first.
    pub entries: VecDeque<Notification>,
    /// Entries added since the list was opened.
    pub unread: u32,
    /// Grows with every change (the list redraws when it changes).
    pub generation: u64,
}

impl NotificationLog {
    /// Forgets every entry.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.unread = 0;
        self.generation += 1;
    }
}

/// Records every toast in the history, whatever the do-not-disturb setting says.
pub(crate) fn record_toast(
    ev: On<ShowToast>,
    time: Res<Time<Real>>,
    mut log: ResMut<NotificationLog>,
) {
    let key = ev
        .key
        .clone()
        .unwrap_or_else(|| format!("{}\n{}", ev.title, ev.detail));
    let at = time.elapsed_secs();
    // The toast that is already the newest of its key (an error that repeats) is counted.
    if let Some(n) = log.entries.iter_mut().find(|n| n.key == key) {
        n.count += ev.repeats.max(1);
        n.at = at;
        n.detail.clone_from(&ev.detail);
        n.severity = ev.severity;
        let n = log.entries.iter().position(|n| n.key == key).unwrap_or(0);
        if let Some(e) = log.entries.remove(n) {
            log.entries.push_front(e);
        }
    } else {
        log.entries.push_front(Notification {
            severity: ev.severity,
            title: ev.title.clone(),
            detail: ev.detail.clone(),
            at,
            day: today(),
            key,
            count: ev.repeats.max(1),
        });
    }
    log.entries.truncate(LOG_CAP);
    log.unread += 1;
    log.generation += 1;
}

/// Which popover is open.
#[derive(Resource, Default, Debug)]
pub struct PopoverState {
    /// The settings popover's root.
    pub settings: Option<Entity>,
    /// The notification list's root.
    pub notifications: Option<Entity>,
    /// 0 all, 1 errors, 2 warnings, 3 info and success.
    filter: u8,
    /// What the list was last built from.
    built: Option<(u64, u8)>,
}

impl PopoverState {
    /// Whether a popover is open.
    pub fn any_open(&self) -> bool {
        self.settings.is_some() || self.notifications.is_some()
    }
}

/// What a settings field changes.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    /// Density (compact, comfortable, spacious).
    Density,
    /// UI scale, in percent.
    Scale,
    /// Zone width (420, 520, 720, maximize).
    Zone,
    /// Reduce motion.
    Motion,
    /// Inset the scene viewport.
    Inset,
    /// Do not disturb.
    Dnd,
    /// The theme.
    Theme,
    /// The key map.
    KeyMap,
}

/// A button of a popover.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverButton {
    /// Closes the popover.
    Close,
    /// Reloads the theme file.
    ReloadTheme,
    /// Clears the notification list.
    Clear,
}

/// A filter chip of the notification list.
#[derive(Component, Clone, Copy, Debug)]
struct NotifyChip(u8);

/// The list of rows in the notification popover.
#[derive(Component)]
pub struct NotifyList;

/// The scrim of a popover.
#[derive(Component)]
struct PopoverScrim;

// ---- setters (the settings fields and the palette use the same ones) ------------------------

/// Sets the density.
pub fn set_density(world: &mut World, d: Density) {
    let mut p = world.resource_mut::<UiPrefs>();
    if p.density != d {
        p.density = d;
    }
}

/// Sets the UI scale (clamped to 0.75 to 2.0).
pub fn set_ui_scale(world: &mut World, s: f32) {
    let s = s.clamp(UI_SCALE_RANGE.0, UI_SCALE_RANGE.1);
    let mut p = world.resource_mut::<UiPrefs>();
    if (p.ui_scale - s).abs() > 1e-4 {
        p.ui_scale = s;
    }
}

/// Toggles reduce motion.
pub fn toggle_reduce_motion(world: &mut World) {
    let mut p = world.resource_mut::<UiPrefs>();
    p.reduce_motion = !p.reduce_motion;
}

/// Toggles "inset the scene viewport".
pub fn toggle_inset(world: &mut World) {
    let mut l = world.resource_mut::<ShellLayout>();
    l.inset_viewport = !l.inset_viewport;
}

/// Clears the notification list.
pub fn clear_notifications(world: &mut World) {
    world.resource_mut::<NotificationLog>().clear();
}

// ---- open and close ----------------------------------------------------------------------

/// Closes the settings and the notification list.
pub fn close_popovers(world: &mut World) {
    let (s, n) = {
        let mut st = world.resource_mut::<PopoverState>();
        let out = (st.settings.take(), st.notifications.take());
        st.built = None;
        out
    };
    for e in [s, n].into_iter().flatten() {
        if let Ok(ec) = world.get_entity_mut(e) {
            ec.despawn();
        }
    }
}

fn spawn_scrim(c: &mut Commands) -> Entity {
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: vw(100),
            height: vh(100),
            ..default()
        },
        BackgroundColor(Color::NONE),
        GlobalZIndex(layer::POPOVER),
        PopoverScrim,
        Transient,
        tid("popover.scrim"),
        Name::new("popover scrim"),
    ))
    .id()
}

/// The card: anchored above the status bar, left of the zone.
fn spawn_card(
    c: &mut Commands,
    theme: &PrismTheme,
    scrim: Entity,
    right: f32,
    width: f32,
    id: &'static str,
) -> Entity {
    let mut shadow = BoxShadow::default();
    if let Some(s) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        shadow = s;
    }
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(right),
            bottom: Val::Px(STATUS_H + 8.0),
            width: Val::Px(width),
            max_width: Val::Percent(94.0),
            max_height: Val::Vh(78.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(8.0),
            padding: UiRect::all(Val::Px(12.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(10.0)),
            overflow: Overflow::scroll_y(),
            ..default()
        },
        BackgroundColor(theme.color(token::SURFACE_FLOAT)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        shadow,
        ScrollArea,
        TabGroup::modal(),
        tid(id),
        ChildOf(scrim),
        Name::new(id),
    ))
    .id()
}

fn card_right(world: &World) -> f32 {
    let layout = world.resource::<ShellLayout>();
    if layout.maximized {
        12.0
    } else {
        world.resource::<ShellMetrics>().zone_width + 12.0
    }
}

fn title_row(c: &mut Commands, theme: &PrismTheme, card: Entity, title: &str) -> Entity {
    let row = c
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    c.spawn((
        label(theme, title, TextRole::Title, token::TEXT_PRIMARY),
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
    let close = c
        .spawn((
            Node {
                width: Val::Px(24.0),
                height: Val::Px(24.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            PopoverButton::Close,
            bevy::picking::hover::Hovered::default(),
            bevy::picking::cursor::EntityCursor::System(bevy::window::SystemCursorIcon::Pointer),
            tid("popover.close"),
            ChildOf(row),
        ))
        .id();
    c.spawn((
        icon_text(theme, Icon::Close, 14.0, theme.color(token::TEXT_SECONDARY)),
        ChildOf(close),
    ));
    row
}

/// Opens the settings.
#[allow(clippy::too_many_lines)]
pub fn open_settings(world: &mut World) {
    if world.resource::<PopoverState>().settings.is_some() {
        return;
    }
    if !world.resource::<InspectorUi>().open {
        super::build::set_open(world, true);
    }
    super::palette::close(world);
    close_popovers(world);
    let theme = world.resource::<PrismTheme>().clone();
    let prefs = world.resource::<UiPrefs>().clone();
    let layout = world.resource::<ShellLayout>().clone();
    let right = card_right(world);
    let shortcuts: Vec<(String, String)> = world
        .resource::<super::commands::CommandRegistry>()
        .commands()
        .iter()
        .filter_map(|c| c.shortcut.clone().map(|s| (c.title.clone(), s)))
        .collect();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let scrim = {
        let mut c = Commands::new(&mut queue, world);
        let scrim = spawn_scrim(&mut c);
        let card = spawn_card(&mut c, &theme, scrim, right, 380.0, "settings");
        title_row(&mut c, &theme, card, "Settings");
        let row = |c: &mut Commands, name: &str| -> Entity {
            let r = c
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(10.0),
                        min_height: Val::Px(theme.metrics().field),
                        flex_shrink: 0.0,
                        ..default()
                    },
                    ChildOf(card),
                ))
                .id();
            c.spawn((
                Node {
                    width: Val::Px(104.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                label(&theme, name, TextRole::Small, token::TEXT_SECONDARY),
                ChildOf(r),
            ));
            c.spawn((
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    ..default()
                },
                ChildOf(r),
            ))
            .id()
        };
        let density = Density::ALL
            .iter()
            .position(|d| *d == prefs.density)
            .unwrap_or(1);
        let h = row(&mut c, "Density");
        let f = spawn_enum_field(
            &mut c,
            &theme,
            h,
            "settings.density",
            EnumSpec::new(Density::ALL.map(Density::label)).default_index(1),
            density,
        );
        c.entity(f).insert(Setting::Density);
        let h = row(&mut c, "UI scale");
        let f = spawn_number_field(
            &mut c,
            &theme,
            h,
            "settings.scale",
            NumberSpec::new()
                .bounded(75.0, 200.0)
                .step(5.0)
                .integer()
                .default_value(100.0),
            (prefs.ui_scale * 100.0).round(),
        );
        c.entity(f).insert(Setting::Scale);
        let zone = if layout.maximized {
            3
        } else {
            super::ZONE_PRESETS
                .iter()
                .position(|w| (*w - layout.width).abs() < 1.0)
                .unwrap_or(1)
        };
        let h = row(&mut c, "Zone width");
        let f = spawn_enum_field(
            &mut c,
            &theme,
            h,
            "settings.zone",
            EnumSpec::new(["420", "520", "720", "Max"]),
            zone,
        );
        c.entity(f).insert(Setting::Zone);
        for (name, id, setting, on) in [
            (
                "Reduce motion",
                "settings.motion",
                Setting::Motion,
                prefs.reduce_motion,
            ),
            (
                "Inset the scene",
                "settings.inset",
                Setting::Inset,
                layout.inset_viewport,
            ),
            (
                "Do not disturb",
                "settings.dnd",
                Setting::Dnd,
                prefs.do_not_disturb,
            ),
        ] {
            let h = row(&mut c, name);
            let f = spawn_toggle_field(
                &mut c,
                &theme,
                h,
                id,
                on,
                Some(false),
                crate::theme::Pillar::Graph,
            );
            c.entity(f).insert(setting);
        }
        let h = row(&mut c, "Theme");
        let f = spawn_enum_field(
            &mut c,
            &theme,
            h,
            "settings.theme",
            EnumSpec::new(["Dark"]),
            0,
        );
        c.entity(f).insert(Setting::Theme);
        let h = row(&mut c, "Key map");
        let f = spawn_enum_field(
            &mut c,
            &theme,
            h,
            "settings.keymap",
            EnumSpec::new(crate::widgets::node_canvas::keymap::KeyMap::ALL.map(|m| m.title())),
            crate::widgets::node_canvas::keymap::KeyMap::ALL
                .iter()
                .position(|m| {
                    *m == crate::widgets::node_canvas::keymap::KeyMap::parse(&prefs.key_map)
                })
                .unwrap_or(0),
        );
        c.entity(f).insert(Setting::KeyMap);
        let b = button(&mut c, card, "Reload theme file", false).id();
        c.entity(b)
            .insert((PopoverButton::ReloadTheme, tid("settings.reload_theme")));
        c.spawn((
            label(
                &theme,
                "KEYBOARD SHORTCUTS",
                TextRole::CaptionStrong,
                token::TEXT_TERTIARY,
            ),
            Node {
                margin: UiRect::top(Val::Px(4.0)),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(card),
        ));
        for (title, key) in shortcuts.iter().take(18) {
            let r = c
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        flex_shrink: 0.0,
                        height: Val::Px(22.0),
                        ..default()
                    },
                    ChildOf(card),
                ))
                .id();
            c.spawn((
                label(
                    &theme,
                    title.clone(),
                    TextRole::Small,
                    token::TEXT_SECONDARY,
                ),
                ChildOf(r),
            ));
            let k = spawn_kbd(&mut c, &theme, r, &super::commands::display_shortcut(key));
            c.entity(k).insert(Node {
                margin: UiRect::left(Val::Auto),
                ..super::build::kbd_node()
            });
        }
        scrim
    };
    queue.apply(world);
    world.resource_mut::<PopoverState>().settings = Some(scrim);
}

/// Opens the notification list.
#[allow(clippy::too_many_lines)]
pub fn open_notifications(world: &mut World) {
    if world.resource::<PopoverState>().notifications.is_some() {
        return;
    }
    if !world.resource::<InspectorUi>().open {
        super::build::set_open(world, true);
    }
    super::palette::close(world);
    close_popovers(world);
    let theme = world.resource::<PrismTheme>().clone();
    let right = card_right(world);
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let scrim = {
        let mut c = Commands::new(&mut queue, world);
        let scrim = spawn_scrim(&mut c);
        let card = spawn_card(&mut c, &theme, scrim, right, 380.0, "notifications");
        let t = title_row(&mut c, &theme, card, "Notifications");
        let clear = plain_button(&mut c, t, "Clear").id();
        c.entity(clear)
            .insert((PopoverButton::Clear, tid("notifications.clear")));
        // Before the close button.
        c.entity(t).insert_children(2, &[clear]);
        let chips = c
            .spawn((
                Node {
                    column_gap: Val::Px(6.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                ChildOf(card),
            ))
            .id();
        for (i, name) in ["All", "Errors", "Warnings", "Info"]
            .into_iter()
            .enumerate()
        {
            let e = spawn_chip_button(
                &mut c,
                &theme,
                chips,
                format!("notifications.chip.{}", name.to_ascii_lowercase()),
                name,
                None,
                i == 0,
            );
            c.entity(e).insert(NotifyChip(i as u8));
        }
        // Do not disturb: info and success stay out of the way; warnings and errors still show.
        let dnd = c
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                ChildOf(card),
            ))
            .id();
        c.spawn((
            label(
                &theme,
                "Do not disturb",
                TextRole::Small,
                token::TEXT_SECONDARY,
            ),
            tid("notifications.dnd.label"),
            ChildOf(dnd),
        ));
        let prefs_on = world.resource::<UiPrefs>().do_not_disturb;
        let f = spawn_toggle_field(
            &mut c,
            &theme,
            dnd,
            "notifications.dnd",
            prefs_on,
            Some(false),
            crate::theme::Pillar::Graph,
        );
        c.entity(f).insert((
            Setting::Dnd,
            crate::widgets::kit::Tooltip::new("Do not disturb")
                .body("Silences info and success toasts. Warnings and errors still show."),
        ));
        c.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                flex_shrink: 0.0,
                ..default()
            },
            NotifyList,
            tid("notifications.list"),
            ChildOf(card),
        ));
        scrim
    };
    queue.apply(world);
    let mut st = world.resource_mut::<PopoverState>();
    st.notifications = Some(scrim);
    st.filter = 0;
    st.built = None;
    world.resource_mut::<NotificationLog>().unread = 0;
}

// ---- reactions ------------------------------------------------------------------------------

/// `Esc` closes a popover.
pub(crate) fn close_on_escape(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    state: Res<PopoverState>,
    palette: Res<super::palette::PaletteState>,
    mut commands: Commands,
) {
    if state.any_open()
        && !palette.is_open()
        && keys.is_some_and(|k| k.just_pressed(KeyCode::Escape))
    {
        commands.queue(close_popovers);
    }
}

/// A press on the scrim, outside the card, closes the popover; the buttons act on a click.
pub(crate) fn on_settings_button(
    ev: On<Activate>,
    buttons: Query<&PopoverButton>,
    mut commands: Commands,
) {
    if let Ok(b) = buttons.get(ev.entity) {
        let b = *b;
        commands.queue(move |w: &mut World| match b {
            PopoverButton::Close => close_popovers(w),
            PopoverButton::ReloadTheme => {
                let toast = match super::build::reload_theme_file(w) {
                    Ok(m) => ShowToast::success("Theme reloaded", m),
                    Err(e) => ShowToast::error("Theme file not applied", e),
                };
                w.trigger(toast);
            }
            PopoverButton::Clear => clear_notifications(w),
        });
    }
}

/// An enum field of the settings changed.
pub(crate) fn on_setting_changed(
    ev: On<ValueChange<usize>>,
    fields: Query<&Setting>,
    mut commands: Commands,
) {
    let Ok(setting) = fields.get(ev.source) else {
        return;
    };
    let (setting, i) = (*setting, ev.value);
    commands.queue(move |w: &mut World| match setting {
        Setting::Density => {
            if let Some(d) = Density::ALL.get(i) {
                set_density(w, *d);
            }
        }
        Setting::KeyMap => {
            if let Some(m) = crate::widgets::node_canvas::keymap::KeyMap::ALL.get(i) {
                w.resource_mut::<UiPrefs>().key_map = m.id().into();
            }
        }
        Setting::Zone => {
            if i == 3 {
                w.write_message(crate::panels::InspectorUiCommand::ToggleMaximize);
            } else if let Some(width) = super::ZONE_PRESETS.get(i) {
                w.write_message(crate::panels::InspectorUiCommand::ZoneWidth(*width));
            }
        }
        _ => {}
    });
}

/// The number field of the settings (the UI scale) changed.
pub(crate) fn on_setting_number(
    ev: On<ValueChange<f32>>,
    fields: Query<&Setting>,
    mut commands: Commands,
) {
    if fields.get(ev.source) == Ok(&Setting::Scale) {
        let pct = ev.value;
        // Only the end of a drag (or a typed value) rebuilds the UI.
        if ev.is_final {
            commands.queue(move |w: &mut World| set_ui_scale(w, pct / 100.0));
        }
    }
}

/// A toggle of the settings changed.
pub(crate) fn on_setting_bool(
    ev: On<ValueChange<bool>>,
    fields: Query<&Setting>,
    mut commands: Commands,
) {
    let Ok(setting) = fields.get(ev.source) else {
        return;
    };
    let (setting, on) = (*setting, ev.value);
    commands.queue(move |w: &mut World| match setting {
        Setting::Motion => {
            let mut p = w.resource_mut::<UiPrefs>();
            if p.reduce_motion != on {
                p.reduce_motion = on;
            }
        }
        Setting::Inset => {
            let mut l = w.resource_mut::<ShellLayout>();
            if l.inset_viewport != on {
                l.inset_viewport = on;
            }
        }
        Setting::Dnd => {
            let mut p = w.resource_mut::<UiPrefs>();
            if p.do_not_disturb != on {
                p.do_not_disturb = on;
            }
        }
        _ => {}
    });
}

/// A notification chip was clicked: the list shows that severity.
fn on_notify_chip(
    ev: On<ValueChange<bool>>,
    chips: Query<&NotifyChip>,
    mut state: ResMut<PopoverState>,
) {
    if let Ok(c) = chips.get(ev.source) {
        let want = if ev.value { c.0 } else { 0 };
        if state.filter != want {
            state.filter = want;
        }
    }
}

fn on_scrim_press(
    mut ev: On<PointerPress>,
    scrims: Query<(), With<PopoverScrim>>,
    mut commands: Commands,
) {
    if ev.button == PointerButton::Primary
        && scrims.contains(ev.entity)
        && ev.original_event_target() == ev.entity
    {
        ev.propagate(false);
        commands.queue(close_popovers);
    }
}

/// A click on a close button.
fn on_close_click(
    mut ev: On<bevy::picking::events::PointerClick>,
    buttons: Query<&PopoverButton>,
    mut commands: Commands,
) {
    if ev.button == PointerButton::Primary
        && let Ok(PopoverButton::Close) = buttons.get(ev.entity)
    {
        ev.propagate(false);
        commands.queue(close_popovers);
    }
}

fn severity_matches(filter: u8, s: Severity) -> bool {
    match filter {
        1 => s == Severity::Error,
        2 => s == Severity::Warning,
        3 => matches!(s, Severity::Info | Severity::Success),
        _ => true,
    }
}

fn age(secs: f32) -> String {
    if secs < 60.0 {
        format!("{secs:.0} s ago")
    } else if secs < 3600.0 {
        format!("{:.0} min ago", secs / 60.0)
    } else {
        format!("{:.0} h ago", secs / 3600.0)
    }
}

/// Keeps what the popovers show current: the settings' fields follow the prefs, the policy and the
/// do-not-disturb flag, the notification rows follow the log and the filter.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    prefs: Res<UiPrefs>,
    layout: Res<ShellLayout>,
    theme: Res<PrismTheme>,
    log: Res<NotificationLog>,
    time: Res<Time<Real>>,
    mut policy: ResMut<crate::widgets::kit::ToastPolicy>,
    mut state: ResMut<PopoverState>,
    mut enums: Query<(&Setting, &mut EnumField)>,
    mut toggles: Query<(&Setting, &mut ToggleField)>,
    mut numbers: Query<(&Setting, &mut NumberField)>,
    list: Query<(Entity, Option<&Children>), With<NotifyList>>,
    mut commands: Commands,
) {
    let want = crate::widgets::kit::ToastPolicy {
        do_not_disturb: prefs.do_not_disturb,
    };
    if *policy != want {
        *policy = want;
    }
    if state.settings.is_some() || state.notifications.is_some() {
        for (s, mut f) in &mut enums {
            let i = match s {
                Setting::Density => Density::ALL.iter().position(|d| *d == prefs.density),
                Setting::KeyMap => crate::widgets::node_canvas::keymap::KeyMap::ALL
                    .iter()
                    .position(|m| {
                        *m == crate::widgets::node_canvas::keymap::KeyMap::parse(&prefs.key_map)
                    }),
                Setting::Zone => Some(if layout.maximized {
                    3
                } else {
                    super::ZONE_PRESETS
                        .iter()
                        .position(|w| (*w - layout.width).abs() < 1.0)
                        .unwrap_or(1)
                }),
                _ => None,
            };
            if let Some(i) = i {
                f.sync(i);
            }
        }
        for (s, mut f) in &mut toggles {
            let v = match s {
                Setting::Motion => prefs.reduce_motion,
                Setting::Inset => layout.inset_viewport,
                Setting::Dnd => prefs.do_not_disturb,
                _ => continue,
            };
            f.sync(v);
        }
        for (s, mut f) in &mut numbers {
            if *s == Setting::Scale {
                f.sync((prefs.ui_scale * 100.0).round());
            }
        }
    }
    if state.notifications.is_some()
        && let Ok((e, kids)) = list.single()
    {
        let key = (log.generation, state.filter);
        if state.built != Some(key) {
            state.built = Some(key);
            if let Some(kids) = kids {
                for k in kids.iter() {
                    commands.entity(k).despawn();
                }
            }
            let now = time.elapsed_secs();
            let shown: Vec<&Notification> = log
                .entries
                .iter()
                .filter(|n| severity_matches(state.filter, n.severity))
                .collect();
            let today = today();
            let mut last_day = None;
            if shown.is_empty() {
                crate::widgets::kit::spawn_empty_state(
                    &mut commands,
                    &theme,
                    e,
                    "notifications.empty",
                    Icon::Bell,
                    "Nothing yet",
                    "Toasts show here after they fade, newest first.",
                    None,
                );
            }
            for (i, n) in shown.into_iter().enumerate() {
                if last_day != Some(n.day) {
                    last_day = Some(n.day);
                    commands.spawn((
                        label(
                            &theme,
                            day_label(n.day, today),
                            TextRole::CaptionStrong,
                            token::TEXT_TERTIARY,
                        ),
                        Node {
                            margin: UiRect::top(Val::Px(if i == 0 { 0.0 } else { 6.0 })),
                            padding: UiRect::horizontal(Val::Px(6.0)),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        tid(format!("notifications.day.{}", day_label(n.day, today))),
                        ChildOf(e),
                    ));
                }
                let (icon, tone) = match n.severity {
                    Severity::Error => (Icon::Error, token::STATUS_ERROR),
                    Severity::Warning => (Icon::Warning, token::STATUS_WARNING),
                    Severity::Success => (Icon::Success, token::STATUS_SUCCESS),
                    Severity::Info => (Icon::Info, token::STATUS_INFO),
                };
                let row = commands
                    .spawn((
                        Node {
                            align_items: AlignItems::FlexStart,
                            column_gap: Val::Px(8.0),
                            padding: UiRect::axes(Val::Px(6.0), Val::Px(4.0)),
                            flex_shrink: 0.0,
                            ..default()
                        },
                        tid(format!("notifications.row.{i}")),
                        ChildOf(e),
                    ))
                    .id();
                commands.spawn((
                    icon_text(&theme, icon, 14.0, theme.color(tone)),
                    ChildOf(row),
                ));
                let col = commands
                    .spawn((
                        Node {
                            flex_direction: FlexDirection::Column,
                            flex_grow: 1.0,
                            flex_basis: Val::Px(0.0),
                            min_width: Val::Px(0.0),
                            overflow: Overflow::clip(),
                            ..default()
                        },
                        ChildOf(row),
                    ))
                    .id();
                commands.spawn((
                    label(
                        &theme,
                        if n.count > 1 {
                            format!("{}  ×{}", n.title, n.count)
                        } else {
                            n.title.clone()
                        },
                        TextRole::SmallStrong,
                        token::TEXT_PRIMARY,
                    ),
                    ChildOf(col),
                ));
                if !n.detail.is_empty() {
                    commands.spawn((
                        label(
                            &theme,
                            n.detail.clone(),
                            TextRole::Caption,
                            token::TEXT_SECONDARY,
                        ),
                        ChildOf(col),
                    ));
                }
                commands.spawn((
                    label(
                        &theme,
                        age((now - n.at).max(0.0)),
                        TextRole::Caption,
                        token::TEXT_TERTIARY,
                    ),
                    ChildOf(row),
                ));
            }
        }
    }
}

/// Registers the observers of the popovers that are not named in the plugin's list.
pub(crate) fn build(app: &mut App) {
    app.init_resource::<PopoverState>()
        .add_observer(on_notify_chip)
        .add_observer(on_scrim_press)
        .add_observer(on_close_click);
}
