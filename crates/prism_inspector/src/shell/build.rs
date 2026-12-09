//! The shell's tree: the zone (header, tab strip, sub-tabs, page host, drawer), the splitter and
//! the status bar; the systems that keep its layout in line with [`ShellLayout`], persist it, and
//! rebuild it when the density or the palette changes (prism-az1.28).

use bevy::ecs::world::CommandQueue;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::picking::cursor::EntityCursor;
use bevy::prelude::*;
use bevy::ui_widgets::{SelectedTab, TabList};
use bevy::window::SystemCursorIcon;
use prism_inspector_core::InspectorEnabled;

use super::{
    HEADER_H, PageRegistry, STATUS_H, SUBTABS_H, ShellAction, ShellButton, ShellEntities,
    ShellLayout, ShellMetrics, ShellState, TABS_H, strip,
};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::panels::InspectorUi;
use crate::theme::{
    Elevation, PrefsPath, PrismTheme, TextRole, UiPrefs, ZONE_WIDTH, box_shadow, layer, token,
};
use crate::widgets::kit::common::{focusable, inert, tid};
use crate::widgets::kit::split::{Axis, SplitChanged, SplitHandle, spawn_split_handle};
use crate::widgets::kit::{ToastAnchor, Tooltip};

/// A one-line text in a role and a color token, that never takes the pointer.
pub fn label(
    theme: &PrismTheme,
    s: impl Into<String>,
    role: TextRole,
    color: bevy::feathers::theme::ThemeToken,
) -> impl Bundle {
    (
        Text::new(s),
        theme.text(role),
        TextColor(theme.color(color)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
    )
}

/// An icon of the font at `px` (one of the four sizes), that never takes the pointer.
pub fn icon_text(theme: &PrismTheme, icon: Icon, px: f32, color: Color) -> impl Bundle {
    (
        Text::new(icon.glyph().to_string()),
        theme.icon(px),
        ICON_LINE_HEIGHT,
        TextColor(color),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
    )
}

/// The node of a `kbd` pill (a shortcut): the text, a 1 px border and a 2 px bottom border.
pub fn kbd_node() -> Node {
    Node {
        padding: UiRect::axes(Val::Px(5.0), Val::Px(0.0)),
        border: UiRect {
            left: Val::Px(1.0),
            right: Val::Px(1.0),
            top: Val::Px(1.0),
            bottom: Val::Px(2.0),
        },
        border_radius: BorderRadius::all(Val::Px(4.0)),
        flex_shrink: 0.0,
        ..default()
    }
}

/// A `kbd` pill under `parent`.
pub fn spawn_kbd(commands: &mut Commands, theme: &PrismTheme, parent: Entity, s: &str) -> Entity {
    commands
        .spawn((
            Text::new(s),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            kbd_node(),
            BackgroundColor(theme.color(token::KBD_BG)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            inert(),
            ChildOf(parent),
        ))
        .id()
}

/// The key that opens the palette, as written on the pill.
pub fn palette_key_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘K"
    } else {
        "Ctrl+K"
    }
}

/// Builds the shell and stores it in [`InspectorUi`]. Does nothing if it exists.
pub fn spawn_shell(world: &mut World) {
    if world.resource::<InspectorUi>().ui.is_some() {
        return;
    }
    let theme = world.resource::<PrismTheme>().clone();
    let layout = world.resource::<ShellLayout>().clone();
    let registry = world.resource::<PageRegistry>().clone();
    let mut queue = CommandQueue::default();
    let ents = {
        let mut c = Commands::new(&mut queue, world);
        build_tree(&mut c, &theme, &layout, &registry)
    };
    queue.apply(world);
    {
        let mut ui = world.resource_mut::<InspectorUi>();
        ui.ui = Some(ents);
    }
    world.resource_mut::<ShellState>().theme = Some(theme);
    world.resource_mut::<ShellState>().registry_stamp = registry.stamp();
    world.resource_mut::<ShellState>().pending = None;
    world.resource_mut::<ShellState>().skeleton = None;
}

/// Despawns everything of the shell: the zone, the status bar, the popups, the pages.
pub fn despawn_shell(world: &mut World) {
    let ents = world.resource_mut::<InspectorUi>().ui.take();
    // The pages hang from the host: they go with the zone.
    world.resource_mut::<InspectorUi>().pages.clear();
    if let Some(e) = ents {
        for root in [e.row, e.status] {
            if let Ok(ec) = world.get_entity_mut(root) {
                ec.despawn();
            }
        }
    }
    let transient: Vec<Entity> = world
        .query_filtered::<Entity, With<Transient>>()
        .iter(world)
        .collect();
    for e in transient {
        if let Ok(ec) = world.get_entity_mut(e) {
            ec.despawn();
        }
    }
    let mut st = world.resource_mut::<ShellState>();
    st.pending = None;
    st.skeleton = None;
    st.theme = None;
    world.resource_mut::<super::palette::PaletteState>().close();
    let mut pop = world.resource_mut::<super::popovers::PopoverState>();
    pop.settings = None;
    pop.notifications = None;
}

/// Marks what lives only while the inspector is open and is not part of the zone: the palette, the
/// settings and the notification popovers.
#[derive(Component)]
pub struct Transient;

/// Opens or closes the inspector's tree.
pub fn set_open(world: &mut World, open: bool) {
    if open {
        spawn_shell(world);
    }
    {
        let mut ui = world.resource_mut::<InspectorUi>();
        ui.open = open;
    }
    world.resource_mut::<InspectorEnabled>().0 = open;
    if open {
        world.resource_mut::<crate::widgets::kit::KitGate>().0 = true;
    } else {
        despawn_shell(world);
        restore_cameras(world);
        crate::panels::nodes::free_overlay(world);
        world.resource_mut::<ShellMetrics>().zone_width = 0.0;
        let mut anchor = world.resource_mut::<ToastAnchor>();
        *anchor = ToastAnchor::default();
    }
}

fn zone_node(theme: &PrismTheme, layout: &ShellLayout) -> Node {
    let _ = theme;
    Node {
        width: if layout.maximized {
            Val::Auto
        } else {
            Val::Px(layout.width)
        },
        flex_grow: if layout.maximized { 1.0 } else { 0.0 },
        flex_shrink: 0.0,
        min_width: Val::Px(0.0),
        max_width: Val::Vw(92.0),
        flex_direction: FlexDirection::Column,
        border: UiRect::left(Val::Px(1.0)),
        // `hidden`, not `clip`: only `hidden` constrains layout (docs/spikes/ux.md (c)).
        overflow: Overflow::hidden(),
        ..default()
    }
}

#[allow(clippy::too_many_lines)]
fn build_tree(
    c: &mut Commands,
    theme: &PrismTheme,
    layout: &ShellLayout,
    registry: &PageRegistry,
) -> ShellEntities {
    // ---- the zone row: the handle, then the zone -------------------------------------------
    let row = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(STATUS_H),
                left: if layout.maximized {
                    Val::Px(0.0)
                } else {
                    Val::Auto
                },
                flex_direction: FlexDirection::Row,
                ..default()
            },
            GlobalZIndex(layer::SHELL),
            Name::new("prism_inspector: root"),
        ))
        .id();
    let zone = c.spawn_empty().id();
    let handle = spawn_split_handle(
        c,
        theme,
        row,
        "shell.handle",
        SplitHandle {
            zone,
            axis: Axis::Horizontal,
            min: ZONE_WIDTH.0,
            max: ZONE_WIDTH.1,
            default: ZONE_WIDTH.2,
            grow: -1.0,
        },
    );
    let mut shadow = BoxShadow::default();
    if let Some(s) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        shadow = s;
    }
    c.entity(zone).insert((
        zone_node(theme, layout),
        BackgroundColor(theme.color(token::SURFACE_BASE)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        shadow,
        TabGroup::new(0),
        ChildOf(row),
        Name::new("prism_inspector: zone"),
    ));

    // ---- accent stripe ----------------------------------------------------------------------
    let stripe = c
        .spawn((
            Node {
                height: Val::Px(3.0),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(
                theme.color(
                    registry
                        .group_at(0)
                        .map_or(crate::theme::Pillar::Materials, |g| {
                            registry.group_pillar(g)
                        })
                        .accent(),
                ),
            ),
            inert(),
            ChildOf(zone),
            Name::new("accent stripe"),
        ))
        .id();

    // ---- header: breadcrumb and the palette pill -------------------------------------------
    let header = c
        .spawn((
            Node {
                height: Val::Px(HEADER_H),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::horizontal(Val::Px(12.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(zone),
            Name::new("header"),
        ))
        .id();
    let crumbs = strip::spawn_crumbs(c, theme, header);
    let pill = c
        .spawn((
            Node {
                height: Val::Px(26.0),
                width: Val::Px(178.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect {
                    left: Val::Px(9.0),
                    right: Val::Px(8.0),
                    ..default()
                },
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(13.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_HIGH)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            ShellButton(ShellAction::Palette),
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            Tooltip::new("Command palette")
                .body("Search commands, panels and everything in them.")
                .kbd(palette_key_label()),
            tid("shell.palette"),
            strip::PalettePill,
            ChildOf(header),
            Name::new("palette pill"),
        ))
        .id();
    c.spawn((
        icon_text(theme, Icon::Search, 14.0, theme.color(token::TEXT_TERTIARY)),
        ChildOf(pill),
    ));
    c.spawn((
        label(
            theme,
            "Search or run…",
            TextRole::Small,
            token::TEXT_TERTIARY,
        ),
        strip::PillLabel,
        ChildOf(pill),
    ));
    let k = spawn_kbd(c, theme, pill, palette_key_label());
    c.entity(k).insert((
        Node {
            margin: UiRect::left(Val::Auto),
            ..kbd_node()
        },
        strip::PillKbd,
    ));

    // ---- the tab strip ---------------------------------------------------------------------
    // A row (the border and the padding) of the tab list, which clips what does not fit, and the
    // overflow button; `strip::fit_tabs` hides the tabs that do not fit and lists them there.
    let tabs_row = c
        .spawn((
            Node {
                height: Val::Px(TABS_H),
                flex_shrink: 0.0,
                align_items: AlignItems::Stretch,
                padding: UiRect::horizontal(Val::Px(4.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(zone),
            Name::new("tab strip row"),
        ))
        .id();
    let tabs = c
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Stretch,
                overflow: Overflow {
                    x: OverflowAxis::Clip,
                    y: OverflowAxis::Visible,
                },
                ..default()
            },
            TabList::default(),
            SelectedTab(None),
            tid("shell.tabs"),
            ChildOf(tabs_row),
            Name::new("tab strip"),
        ))
        .id();
    for g in registry.groups() {
        strip::spawn_group_tab(c, theme, registry, tabs, g);
    }
    let tabs_more = strip::spawn_overflow_button(c, theme, tabs_row);

    // ---- sub-tabs ---------------------------------------------------------------------------
    let sub_row = c
        .spawn((
            Node {
                height: Val::Px(SUBTABS_H),
                flex_shrink: 0.0,
                display: Display::None,
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(Val::Px(12.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(zone),
            Name::new("sub-tab row"),
        ))
        .id();
    let sub_tabs = c
        .spawn((
            Node {
                // Segments of 24 px (the hit target) in a 2 px frame.
                height: Val::Px(28.0),
                padding: UiRect::all(Val::Px(2.0)),
                column_gap: Val::Px(2.0),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                align_items: AlignItems::Stretch,
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            TabList::default(),
            SelectedTab(None),
            tid("shell.subtabs"),
            ChildOf(sub_row),
            Name::new("sub-tabs"),
        ))
        .id();
    // As many slots as the biggest group has pages (three: Jobs, Buffers, Dependencies).
    let slots = registry
        .groups()
        .map(|g| registry.pages_of(g).len())
        .max()
        .unwrap_or(0)
        .max(3);
    for slot in 0..slots {
        strip::spawn_sub_tab(c, theme, sub_tabs, slot);
    }

    // ---- the page host ----------------------------------------------------------------------
    let host = c
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_height: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                overflow: Overflow::hidden(),
                ..default()
            },
            ChildOf(zone),
            Name::new("page host"),
        ))
        .id();

    // ---- the drawer: its handle (the top edge) and its body ---------------------------------
    let drawer = c.spawn_empty().id();
    let drawer_handle = spawn_split_handle(
        c,
        theme,
        zone,
        "shell.drawer_handle",
        SplitHandle {
            zone: drawer,
            axis: Axis::Vertical,
            min: crate::theme::DRAWER_HEIGHT.0,
            max: crate::theme::DRAWER_HEIGHT.1,
            default: crate::theme::DRAWER_HEIGHT.2,
            grow: -1.0,
        },
    );
    c.entity(drawer).insert((
        Node {
            height: Val::Px(layout.drawer_height),
            display: if layout.drawer_open {
                Display::Flex
            } else {
                Display::None
            },
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            border: UiRect::top(Val::Px(1.0)),
            overflow: Overflow::hidden(),
            ..default()
        },
        BackgroundColor(theme.color(token::SURFACE_RAISED)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        ChildOf(zone),
        Name::new("drawer"),
    ));
    super::drawer::spawn_bar(c, theme, drawer);
    // ---- the status bar ---------------------------------------------------------------------
    let status = super::status::spawn(c, theme);

    ShellEntities {
        row,
        handle,
        zone,
        stripe,
        crumbs,
        pill,
        tabs,
        tabs_row,
        tabs_more,
        sub_row,
        sub_tabs,
        host,
        drawer_handle,
        drawer,
        status,
    }
}

/// The zone was dragged: remember its width.
pub(crate) fn on_zone_split(
    ev: On<SplitChanged>,
    ui: Res<InspectorUi>,
    time: Res<Time<Real>>,
    mut layout: ResMut<ShellLayout>,
    mut state: ResMut<ShellState>,
) {
    let Some(e) = ui.ui else { return };
    if ev.entity == e.handle && (layout.width - ev.size).abs() > 0.01 {
        layout.width = ev.size;
        state.layout_dirty_since = Some(time.elapsed_secs());
    }
}

/// Keeps the zone, the drawer, the accent stripe and the toast anchor in line with the layout and
/// reads the zone's real width back into [`ShellMetrics`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_layout(
    ui: Res<InspectorUi>,
    theme: Res<PrismTheme>,
    registry: Res<PageRegistry>,
    layout: Res<ShellLayout>,
    mut metrics: ResMut<ShellMetrics>,
    mut anchor: ResMut<ToastAnchor>,
    placement: Res<super::ToastPlacement>,
    computed: Query<&ComputedNode>,
    mut nodes: Query<&mut Node>,
    mut colors: Query<&mut BackgroundColor>,
    workspace: Option<Res<crate::panels::nodes::NodesUi>>,
) {
    let Some(e) = ui.ui else { return };
    let set = |n: &mut Node, f: &dyn Fn(&mut Node)| {
        let mut copy = n.clone();
        f(&mut copy);
        if copy != *n {
            *n = copy;
        }
    };
    if let Ok(mut n) = nodes.get_mut(e.zone) {
        set(&mut n, &|n| {
            n.width = if layout.maximized {
                Val::Auto
            } else {
                Val::Px(layout.width)
            };
            n.flex_grow = if layout.maximized { 1.0 } else { 0.0 };
            n.max_width = if layout.maximized {
                Val::Auto
            } else {
                Val::Vw(92.0)
            };
        });
    }
    if let Ok(mut n) = nodes.get_mut(e.row) {
        set(&mut n, &|n| {
            n.left = if layout.maximized {
                Val::Px(0.0)
            } else {
                Val::Auto
            };
        });
    }
    if let Ok(mut n) = nodes.get_mut(e.handle) {
        set(&mut n, &|n| {
            n.display = if layout.maximized {
                Display::None
            } else {
                Display::Flex
            };
        });
    }
    let drawer_display = if layout.drawer_open {
        Display::Flex
    } else {
        Display::None
    };
    if let Ok(mut n) = nodes.get_mut(e.drawer) {
        set(&mut n, &|n| {
            n.display = drawer_display;
            n.height = Val::Px(layout.drawer_height);
        });
    }
    if let Ok(mut n) = nodes.get_mut(e.drawer_handle) {
        set(&mut n, &|n| n.display = drawer_display);
    }
    // The stripe takes the accent of the group in use.
    let group = registry.group_of(ui.panel);
    if let Ok(mut bg) = colors.get_mut(e.stripe) {
        let want = theme.color(registry.group_pillar(group).accent());
        if bg.0 != want {
            bg.0 = want;
        }
    }
    // The real width of the zone.
    if let Ok(c) = computed.get(e.zone) {
        let w = c.size().x * c.inverse_scale_factor();
        if (metrics.zone_width - w).abs() > 0.5 {
            metrics.zone_width = w;
        }
    }
    let want = ToastAnchor {
        right: if layout.maximized || *placement == super::ToastPlacement::InsideZone {
            12.0
        } else {
            metrics.zone_width + 12.0
        },
        // Above the workspace's drawer when it is open: a toast over the drawer's buttons ("Select
        // node", a fix) would sit on them until it is dismissed.
        bottom: STATUS_H
            + 12.0
            + workspace.as_ref().map_or(0.0, |w| {
                if w.canvas_open
                    && w.drawer_open
                    && w.mode == crate::panels::nodes::WorkspaceMode::Workspace
                {
                    w.drawer_h + 4.0
                } else {
                    0.0
                }
            }),
    };
    if *anchor != want {
        *anchor = want;
    }
}

/// Writes the layout (and the panel in use) to [`UiPrefs`] 300 ms after the last change, so a drag
/// does not write the file on every frame.
pub(crate) fn persist_layout(
    ui: Res<InspectorUi>,
    time: Res<Time<Real>>,
    layout: Res<ShellLayout>,
    registry: Res<PageRegistry>,
    mut state: ResMut<ShellState>,
    mut prefs: ResMut<UiPrefs>,
    mut last: Local<Option<(crate::panels::Panel, ShellLayout)>>,
) {
    let now = time.elapsed_secs();
    let current = (ui.panel, layout.clone());
    if last.as_ref() != Some(&current) {
        if last.is_some() {
            state.layout_dirty_since = Some(now);
        }
        *last = Some(current);
    }
    if let Some(since) = state.layout_dirty_since
        && now - since >= 0.3
    {
        state.layout_dirty_since = None;
        layout.write_prefs(&mut prefs, ui.panel, &registry);
    }
}

/// Rebuilds the shell when the density, the motion setting or the palette changed (the panels
/// built before keep the old row heights otherwise, prism-az1.28), and reloads
/// `.prism/theme.ron` when the file changed on disk (checked once a second while open).
pub(crate) fn watch_theme(
    theme: Res<PrismTheme>,
    time: Res<Time<Real>>,
    path: Option<Res<PrefsPath>>,
    mut state: ResMut<ShellState>,
    mut commands: Commands,
) {
    let changed = state.theme.as_ref().is_some_and(|t| {
        t.density != theme.density
            || t.reduce_motion != theme.reduce_motion
            || !t.same_palette(&theme)
    });
    if changed {
        state.rebuild = true;
    }
    if state.rebuild {
        commands.queue(rebuild_shell);
    }
    // The theme file: only a project that persists its settings has one.
    if path.is_some_and(|p| p.0.is_some()) {
        let now = time.elapsed_secs();
        let due = state.theme_file.is_none_or(|(at, _)| now - at >= 1.0);
        if due {
            let file = crate::theme::ThemeFile::default_path();
            let mtime = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
            let known = state.theme_file.map(|(_, m)| m);
            state.theme_file = Some((now, mtime));
            // The first read only records the time.
            if let Some(known) = known
                && known != mtime
            {
                commands.queue(|w: &mut World| {
                    let _ = reload_theme_file(w);
                });
            }
        }
    }
}

/// Reads the theme file again and applies it (the palette of [`PrismTheme`] and Feathers'
/// `UiTheme`); the shell rebuilds on the next frame. Returns what to tell the user.
pub fn reload_theme_file(world: &mut World) -> Result<String, String> {
    let path = crate::theme::ThemeFile::default_path();
    let palette = match std::fs::read_to_string(&path) {
        Ok(text) => crate::theme::ThemeFile::from_ron(&text)?.palette()?,
        Err(_) => crate::theme::Palette::default(),
    };
    let props = crate::theme::theme_props(&palette);
    world.resource_mut::<PrismTheme>().set_palette(palette);
    world.insert_resource(bevy::feathers::theme::UiTheme(props));
    Ok(format!("Reloaded {}", path.display()))
}

fn rebuild_shell(world: &mut World) {
    world.resource_mut::<ShellState>().rebuild = false;
    if !world.resource::<InspectorUi>().open {
        return;
    }
    // The popovers that were open are open again, made with the new theme (the settings that
    // changed it are the ones to be looking at).
    let (settings, notifications) = {
        let p = world.resource::<super::popovers::PopoverState>();
        (p.settings.is_some(), p.notifications.is_some())
    };
    despawn_shell(world);
    spawn_shell(world);
    if settings {
        super::popovers::open_settings(world);
    } else if notifications {
        super::popovers::open_notifications(world);
    }
}

/// A camera whose viewport the shell inset: what it had before (`None`: the whole target).
#[derive(Component, Clone, Debug)]
pub struct InsetOriginal(pub Option<bevy::camera::Viewport>);

/// "Inset the scene viewport" (§3.1): while it is on, the cameras that draw the scene are cut to
/// the area the zone and the status bar leave free. It needs a **separate UI camera** (one with
/// `IsDefaultUiCamera`): a camera's viewport clips the UI that camera draws, so without one the
/// setting does nothing and says so once.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_inset(
    ui: Res<InspectorUi>,
    layout: Res<ShellLayout>,
    sizes: Query<&ComputedNode>,
    ui_cameras: Query<(), With<bevy::ui::IsDefaultUiCamera>>,
    mut cams: Query<
        (Entity, &mut Camera, Option<&InsetOriginal>),
        (
            Or<(With<Camera3d>, With<Camera2d>)>,
            Without<bevy::ui::IsDefaultUiCamera>,
        ),
    >,
    mut warned: Local<bool>,
    mut commands: Commands,
) {
    let Some(e) = ui.ui else { return };
    let want = layout.inset_viewport && !layout.maximized;
    if want && ui_cameras.is_empty() {
        if !*warned {
            *warned = true;
            commands.trigger(crate::widgets::kit::ShowToast::warning(
                "Can't inset the scene",
                "Mark a separate camera with IsDefaultUiCamera for the inspector first.",
            ));
        }
        return;
    }
    if !want {
        *warned = false;
    }
    let (Ok(zone), Ok(status)) = (sizes.get(e.row), sizes.get(e.status)) else {
        return;
    };
    for (cam_e, mut cam, original) in &mut cams {
        if want {
            let Some(target) = cam.physical_target_size() else {
                continue;
            };
            if original.is_none() {
                commands
                    .entity(cam_e)
                    .insert(InsetOriginal(cam.viewport.clone()));
            }
            let size = UVec2::new(
                target.x.saturating_sub(zone.size().x.round() as u32).max(1),
                target
                    .y
                    .saturating_sub(status.size().y.round() as u32)
                    .max(1),
            );
            let wanted = bevy::camera::Viewport {
                physical_position: UVec2::ZERO,
                physical_size: size,
                ..default()
            };
            let same = cam.viewport.as_ref().is_some_and(|v| {
                v.physical_position == wanted.physical_position
                    && v.physical_size == wanted.physical_size
            });
            if !same {
                cam.viewport = Some(wanted);
            }
        } else if let Some(o) = original {
            cam.viewport = o.0.clone();
            commands.entity(cam_e).remove::<InsetOriginal>();
        }
    }
}

/// Gives the cameras their viewports back (the inspector closed).
pub fn restore_cameras(world: &mut World) {
    let cams: Vec<(Entity, Option<bevy::camera::Viewport>)> = world
        .query::<(Entity, &InsetOriginal)>()
        .iter(world)
        .map(|(e, o)| (e, o.0.clone()))
        .collect();
    for (e, v) in cams {
        if let Some(mut cam) = world.get_mut::<Camera>(e) {
            cam.viewport = v;
        }
        world.entity_mut(e).remove::<InsetOriginal>();
    }
}
