//! The status bar (§3.7): 24 px, the window's full width, always there while the inspector is
//! open. It **replaces the Debug bar**: the view mode (a chip that opens a menu of the modes, `F5`
//! cycles), the selection, the pixel under the last click on the scene (the full report is its
//! tooltip), the NaN detector's count, the compile and save state, the GPU total, the errors, the
//! frame time, the drawer toggle, the notification bell and the settings gear.
//!
//! Each item is a button with a tooltip: the errors open Problems, the view-mode chip opens its
//! menu, the bell and the gear open their popovers.

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::SystemCursorIcon;
use prism_debug::DebugSettings;
use prism_inspector_core::Inspector;

use super::build::{icon_text, label};
use super::popovers::NotificationLog;
use super::strip::ShellData;
use super::{STATUS_H, ShellAction, ShellButton};
use crate::fonts::Icon;
use crate::panels::InspectorUi;
use crate::theme::{PrismTheme, TextRole, layer, token};
use crate::view::{CurrentView, ViewCommand, ViewSelection, cycle_list};
use crate::widgets::kit::common::{focusable, inert, set, tid};
use crate::widgets::kit::{
    MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec, Tooltip, open_menu,
};

/// The entities of the status bar that change.
#[derive(Component, Clone, Copy, Debug)]
pub struct StatusItems {
    mode_chip: Entity,
    mode_text: Entity,
    selection: Entity,
    selection_text: Entity,
    pixel: Entity,
    pixel_text: Entity,
    nan: Entity,
    nan_text: Entity,
    compile: Entity,
    compile_dot: Entity,
    compile_text: Entity,
    unsaved: Entity,
    unsaved_text: Entity,
    gpu: Entity,
    gpu_text: Entity,
    host_items: Entity,
    errors: Entity,
    errors_icon: Entity,
    errors_text: Entity,
    frame_text: Entity,
    drawer: Entity,
    bell: Entity,
    bell_dot: Entity,
    gear: Entity,
}

impl StatusItems {
    /// The container of the host's items (the middle zone).
    pub(crate) fn host_items(&self) -> Entity {
        self.host_items
    }
}

/// A status item: a row of an icon and a text, 24 px tall (the bar's height is the hit target).
fn item(c: &mut Commands, parent: Entity, name: &'static str) -> Entity {
    c.spawn((
        Node {
            height: Val::Px(STATUS_H),
            align_items: AlignItems::Center,
            column_gap: Val::Px(6.0),
            padding: UiRect::horizontal(Val::Px(5.0)),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(Color::NONE),
        ChildOf(parent),
        Name::new(name),
    ))
    .id()
}

/// Makes an item a button: hover, focus, cursor, tooltip.
fn button(c: &mut Commands, e: Entity, id: &'static str, action: ShellAction, tip: Tooltip) {
    c.entity(e).insert((
        ShellButton(action),
        focusable(),
        EntityCursor::System(SystemCursorIcon::Pointer),
        tip,
        tid(id),
    ));
}

/// Builds the bar. It is a root of its own (absolute, full width) so that it is above the scene
/// and below nothing but the popups.
#[allow(clippy::too_many_lines)]
pub fn spawn(c: &mut Commands, theme: &PrismTheme) -> Entity {
    let bar = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                bottom: Val::Px(0.0),
                height: Val::Px(STATUS_H),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::horizontal(Val::Px(8.0)),
                overflow: Overflow::hidden(),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_STATUS)),
            GlobalZIndex(layer::SHELL),
            TabGroup::new(1),
            Name::new("prism_inspector: status bar"),
        ))
        .id();
    // The 1 px line on its top edge: a node of its own, so the items are the bar's full 24 px (the
    // hit target) and not 23.
    c.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            top: Val::Px(0.0),
            height: Val::Px(1.0),
            ..default()
        },
        BackgroundColor(theme.color(token::BORDER_DEFAULT)),
        inert(),
        ChildOf(bar),
    ));
    let dim = theme.color(token::TEXT_SECONDARY);
    let faint = theme.color(token::TEXT_TERTIARY);

    // ---- left ------------------------------------------------------------------------------
    let mode_chip = item(c, bar, "view mode");
    c.entity(mode_chip).insert(Node {
        height: Val::Px(STATUS_H),
        align_items: AlignItems::Center,
        column_gap: Val::Px(5.0),
        padding: UiRect::horizontal(Val::Px(7.0)),
        flex_shrink: 0.0,
        border_radius: BorderRadius::all(Val::Px(4.0)),
        ..default()
    });
    button(
        c,
        mode_chip,
        "shell.status.mode",
        ShellAction::ViewModes,
        Tooltip::new("View mode")
            .body("Which channel the scene shows. Pick one, or cycle with the key.")
            .kbd("F5"),
    );
    c.spawn((icon_text(theme, Icon::Eye, 12.0, dim), ChildOf(mode_chip)));
    let mode_text = c
        .spawn((
            label(theme, "Lit", TextRole::CaptionStrong, token::TEXT_SECONDARY),
            ChildOf(mode_chip),
        ))
        .id();
    c.spawn((
        icon_text(theme, Icon::ChevronDown, 12.0, faint),
        ChildOf(mode_chip),
    ));

    let selection = item(c, bar, "selection");
    c.spawn((icon_text(theme, Icon::Focus, 12.0, dim), ChildOf(selection)));
    let selection_text = c
        .spawn((
            label(theme, "", TextRole::Caption, token::TEXT_SECONDARY),
            ChildOf(selection),
        ))
        .id();
    c.entity(selection)
        .insert(Tooltip::new("Selection").body("What the open panel has selected."));

    let pixel = item(c, bar, "pixel");
    let pixel_text = c
        .spawn((
            label(theme, "", TextRole::MonoSmall, token::TEXT_TERTIARY),
            ChildOf(pixel),
        ))
        .id();
    c.entity(pixel).insert((
        Tooltip::new("Pixel inspector").body("Click on the scene to inspect a pixel."),
        Node {
            display: Display::None,
            ..default()
        },
    ));

    let nan = item(c, bar, "nan");
    c.spawn((
        Node {
            width: Val::Px(7.0),
            height: Val::Px(7.0),
            border_radius: BorderRadius::all(Val::Px(3.5)),
            ..default()
        },
        BackgroundColor(theme.color(token::STATUS_ERROR)),
        inert(),
        ChildOf(nan),
    ));
    let nan_text = c
        .spawn((
            label(theme, "NaN", TextRole::Caption, token::STATUS_ERROR),
            ChildOf(nan),
        ))
        .id();
    c.entity(nan).insert((
        Node {
            display: Display::None,
            ..default()
        },
        Tooltip::new("NaN detector")
            .body("Fragments with NaN or Inf. F7 moves the pixel inspector to the first one.")
            .kbd("F6"),
    ));
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(bar),
    ));

    // ---- center ----------------------------------------------------------------------------
    let compile = item(c, bar, "compile");
    let compile_dot = c
        .spawn((
            Node {
                width: Val::Px(7.0),
                height: Val::Px(7.0),
                border_radius: BorderRadius::all(Val::Px(3.5)),
                ..default()
            },
            BackgroundColor(theme.color(token::STATUS_SUCCESS)),
            inert(),
            ChildOf(compile),
        ))
        .id();
    let compile_text = c
        .spawn((
            label(theme, "compiled", TextRole::Caption, token::TEXT_SECONDARY),
            ChildOf(compile),
        ))
        .id();
    button(
        c,
        compile,
        "shell.status.compile",
        ShellAction::DrawerTab(super::DrawerTab::Problems),
        Tooltip::new("Graph compile")
            .body("How long the open graph took to compile. Click for its problems."),
    );
    c.entity(compile).insert(Node {
        display: Display::None,
        height: Val::Px(STATUS_H),
        align_items: AlignItems::Center,
        column_gap: Val::Px(6.0),
        padding: UiRect::horizontal(Val::Px(5.0)),
        flex_shrink: 0.0,
        border_radius: BorderRadius::all(Val::Px(4.0)),
        ..default()
    });

    let unsaved = item(c, bar, "unsaved");
    c.spawn((
        Node {
            width: Val::Px(7.0),
            height: Val::Px(7.0),
            border_radius: BorderRadius::all(Val::Px(3.5)),
            ..default()
        },
        BackgroundColor(theme.color(token::ACCENT_MATERIALS)),
        inert(),
        ChildOf(unsaved),
    ));
    let unsaved_text = c
        .spawn((
            label(theme, "", TextRole::Caption, token::TEXT_SECONDARY),
            ChildOf(unsaved),
        ))
        .id();
    c.entity(unsaved).insert((
        Node {
            display: Display::None,
            ..default()
        },
        Tooltip::new("Unsaved changes")
            .body("Materials, graphs and particle modules that differ from their files."),
    ));

    let gpu = item(c, bar, "gpu");
    let gpu_text = c
        .spawn((
            label(theme, "", TextRole::MonoSmall, token::TEXT_SECONDARY),
            ChildOf(gpu),
        ))
        .id();
    c.entity(gpu).insert((
        Node {
            display: Display::None,
            ..default()
        },
        Tooltip::new("GPU time").body("The sum of the compute jobs' last GPU times."),
    ));
    // The host's items (session U8t): a row of its own, empty and hidden until a host sets one.
    let host_items = c
        .spawn((
            Node {
                display: Display::None,
                height: Val::Px(STATUS_H),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                flex_shrink: 0.0,
                ..default()
            },
            inert(),
            ChildOf(bar),
            Name::new("host status items"),
        ))
        .id();
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(bar),
    ));

    // ---- right -----------------------------------------------------------------------------
    let errors = item(c, bar, "errors");
    let errors_icon = c
        .spawn((icon_text(theme, Icon::Warning, 12.0, dim), ChildOf(errors)))
        .id();
    let errors_text = c
        .spawn((
            label(theme, "0", TextRole::Caption, token::TEXT_SECONDARY),
            ChildOf(errors),
        ))
        .id();
    button(
        c,
        errors,
        "shell.status.errors",
        ShellAction::Problems,
        Tooltip::new("Problems").body("Shader, pipeline, GPU and job errors."),
    );
    let frame_text = c
        .spawn((
            label(theme, "", TextRole::MonoSmall, token::TEXT_TERTIARY),
            Node {
                min_width: Val::Px(96.0),
                justify_content: JustifyContent::End,
                ..default()
            },
            tid("shell.status.frame"),
            Tooltip::new("Frame time · UI cost").body(
                "The mean frame time, and the time the inspector's own systems took in it (an upper bound).",
            ),
            ChildOf(bar),
        ))
        .id();
    let drawer = item(c, bar, "drawer");
    c.spawn((
        icon_text(theme, Icon::PanelBottom, 14.0, dim),
        ChildOf(drawer),
    ));
    button(
        c,
        drawer,
        "shell.status.drawer",
        ShellAction::ToggleDrawer,
        Tooltip::new("Drawer")
            .body("Problems, code and history under the panel.")
            .kbd("Ctrl+J"),
    );
    let bell = item(c, bar, "bell");
    c.spawn((icon_text(theme, Icon::Bell, 14.0, dim), ChildOf(bell)));
    let bell_dot = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(3.0),
                top: Val::Px(3.0),
                width: Val::Px(6.0),
                height: Val::Px(6.0),
                display: Display::None,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::ACCENT_GRAPH)),
            inert(),
            ChildOf(bell),
        ))
        .id();
    button(
        c,
        bell,
        "shell.status.bell",
        ShellAction::Notifications,
        Tooltip::new("Notifications").body("The last toasts, newest first."),
    );
    let gear = item(c, bar, "gear");
    c.spawn((icon_text(theme, Icon::Settings, 14.0, dim), ChildOf(gear)));
    button(
        c,
        gear,
        "shell.status.settings",
        ShellAction::Settings,
        Tooltip::new("Settings").body("Density, UI scale, motion and layout."),
    );
    c.entity(bar).insert(StatusItems {
        mode_chip,
        mode_text,
        selection,
        selection_text,
        pixel,
        pixel_text,
        nan,
        nan_text,
        compile,
        compile_dot,
        compile_text,
        unsaved,
        unsaved_text,
        gpu,
        gpu_text,
        host_items,
        errors,
        errors_icon,
        errors_text,
        frame_text,
        drawer,
        bell,
        bell_dot,
        gear,
    });
    bar
}

/// The pixel report as the tooltip of the pixel item: what the Debug bar printed in its second
/// line.
fn pixel_report(inspector: &Inspector) -> Option<(String, String)> {
    let p = inspector.pixel()?;
    let pos = format!("{}, {}", p.pos.x, p.pos.y);
    let mut s = match p.visible_record() {
        Some(r) => {
            // 2D fragments (`SurfaceMaterial2d`, `SpriteSurface`) have an alpha instead of a
            // roughness (prism-0cz.42).
            let (channel, value) = if r.pass.is_2d() {
                ("alpha", r.surface.alpha)
            } else {
                ("rough", r.surface.roughness)
            };
            format!(
                "{} fragment(s); visible {}{} (instance {}), base {:.3} {:.3} {:.3}, {} {:.3}{}",
                p.fragments,
                r.material_name.as_deref().unwrap_or("?"),
                if r.pass.is_2d() { " (2D)" } else { "" },
                r.input.instance_index,
                r.surface.base_color.x,
                r.surface.base_color.y,
                r.surface.base_color.z,
                channel,
                value,
                match r.lit {
                    Some(l) => format!(", lit {:.3} {:.3} {:.3}", l.x, l.y, l.z),
                    None => ", lit n/a".into(),
                }
            ) + &match r.surface.bad_fields() {
                b if b.is_empty() => String::new(),
                b => format!("\nNaN/Inf in Surface: {}", b.join(", ")),
            }
        }
        None => format!("{} Prism fragment(s)", p.fragments),
    };
    if let Some(n) = inspector.nan() {
        s.push_str(&format!(
            "\nNaN/Inf: {} fragment(s){}",
            n.count,
            n.first
                .map(|f| format!(", first at ({}, {})", f.x, f.y))
                .unwrap_or_default()
        ));
    }
    Some((pos, s))
}

/// Keeps the items current: text and visibility are written only when they change.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn sync(
    ui: Res<InspectorUi>,
    data: ShellData,
    theme: Res<PrismTheme>,
    current: Res<CurrentView>,
    settings: Res<DebugSettings>,
    inspector: Inspector,
    log: Res<NotificationLog>,
    time: Res<Time<Real>>,
    items: Query<&StatusItems>,
    hovers: Query<&Hovered>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut ink: Query<&mut TextColor>,
    mut fills: Query<&mut BackgroundColor>,
    mut tips: Query<&mut Tooltip>,
    mut cost: ResMut<super::UiCost>,
) {
    let Some(e) = ui.ui else { return };
    let Ok(it) = items.get(e.status) else { return };
    let refs = data.refs();
    let show = |on: bool| if on { Display::Flex } else { Display::None };
    let text = |texts: &mut Query<&mut Text>, e: Entity, s: String| {
        if let Ok(mut t) = texts.get_mut(e) {
            set(&mut t.0, s);
        }
    };

    // View mode.
    text(&mut texts, it.mode_text, view_title(current.0));
    // Selection.
    let sel = refs.selection_label().map(|name| {
        if ui.panel == crate::panels::Panel::Materials
            && let Some(m) = ui
                .material
                .and_then(|id| data.refs().model.materials.iter().find(|m| m.id == id))
        {
            let ty = m.type_name.rsplit("::").next().unwrap_or(m.type_name);
            format!("{name} · {ty}")
        } else {
            name
        }
    });
    if let Ok(mut n) = nodes.get_mut(it.selection) {
        set(&mut n.display, show(sel.is_some()));
    }
    text(&mut texts, it.selection_text, sel.unwrap_or_default());
    // The pixel.
    let report = pixel_report(&inspector);
    if let Ok(mut n) = nodes.get_mut(it.pixel) {
        set(&mut n.display, show(report.is_some()));
    }
    if let Some((pos, full)) = report {
        text(&mut texts, it.pixel_text, pos);
        if let Ok(mut t) = tips.get_mut(it.pixel) {
            set(&mut t.body, Some(full));
        }
    }
    // NaN detector.
    let nan = settings.nan_detector;
    if let Ok(mut n) = nodes.get_mut(it.nan) {
        set(&mut n.display, show(nan));
    }
    if nan {
        let count = inspector.nan().map_or(0, |n| n.count);
        text(&mut texts, it.nan_text, format!("NaN {count}"));
    }
    // Compile.
    let editor = refs.editor;
    let session = editor.current();
    if let Ok(mut n) = nodes.get_mut(it.compile) {
        set(&mut n.display, show(session.is_some()));
    }
    if let Some(s) = session {
        let failed = s.diagnostics.iter().any(|d| d.is_error());
        let (dot, msg) = if editor.paused {
            (token::TEXT_TERTIARY, "paused".to_string())
        } else if failed {
            (token::STATUS_ERROR, "compile error".to_string())
        } else if s.has_pending() {
            (token::STATUS_WARNING, "applying…".to_string())
        } else {
            (
                token::STATUS_SUCCESS,
                format!("compiled {:.1} ms", s.compile_ms),
            )
        };
        if let Ok(mut bg) = fills.get_mut(it.compile_dot) {
            set(&mut bg.0, theme.color(dot));
        }
        text(&mut texts, it.compile_text, msg);
    }
    // Unsaved.
    let unsaved = refs.unsaved();
    if let Ok(mut n) = nodes.get_mut(it.unsaved) {
        set(&mut n.display, show(unsaved > 0));
    }
    text(&mut texts, it.unsaved_text, format!("{unsaved} unsaved"));
    // GPU.
    let gpu: f64 = refs.model.jobs.iter().filter_map(|j| j.gpu_ms).sum();
    let timed = refs.model.jobs.iter().any(|j| j.gpu_ms.is_some());
    if let Ok(mut n) = nodes.get_mut(it.gpu) {
        set(&mut n.display, show(timed));
    }
    text(&mut texts, it.gpu_text, format!("GPU {gpu:.1} ms"));
    // Errors.
    let errors = refs.errors();
    let tone = if errors > 0 {
        token::STATUS_ERROR
    } else {
        token::TEXT_SECONDARY
    };
    for e in [it.errors_icon, it.errors_text] {
        if let Ok(mut c) = ink.get_mut(e) {
            set(&mut c.0, theme.color(&tone));
        }
    }
    text(&mut texts, it.errors_text, errors.to_string());
    // Frame time: the mean of the last quarter second, written four times a second.
    cost.frame.0 += time.delta_secs();
    cost.frame.1 += 1;
    if cost.frame.0 >= 0.25 {
        let mean = cost.frame.0 / cost.frame.1 as f32 * 1000.0;
        cost.frame = (0.0, 0, mean);
        let ui_ms = cost.take_mean_ms();
        text(
            &mut texts,
            it.frame_text,
            format!("{mean:.1} ms · UI {ui_ms:.1}"),
        );
    }
    // Bell.
    if let Ok(mut n) = nodes.get_mut(it.bell_dot) {
        set(&mut n.display, show(log.unread > 0));
    }
    // Hover on the buttons.
    for b in [
        it.mode_chip,
        it.compile,
        it.errors,
        it.drawer,
        it.bell,
        it.gear,
    ] {
        let lit = hovers.get(b).is_ok_and(Hovered::get);
        if let Ok(mut bg) = fills.get_mut(b) {
            set(
                &mut bg.0,
                if lit || b == it.mode_chip {
                    theme.color(token::SURFACE_HIGH)
                } else {
                    Color::NONE
                },
            );
        }
    }
    let _ = it.pixel_text;
    let _ = (it.nan_text, it.gear);
}

/// Opens the menu of the view modes under the status bar's chip.
pub fn open_view_menu(world: &mut World) {
    let Some(e) = world.resource::<InspectorUi>().ui else {
        return;
    };
    let chip = {
        let Some(it) = world.get::<StatusItems>(e.status) else {
            return;
        };
        it.mode_chip
    };
    let list = cycle_list(world);
    let cur = world.resource::<CurrentView>().0;
    let items: Vec<MenuItem> = list
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut m = MenuEntry::new(format!("view:{i}"), view_title(*s)).checked(*s == cur);
            if i == 0 {
                m = m.shortcut("F5 cycles");
            }
            MenuItem::Entry(m)
        })
        .collect();
    let rect = world
        .get::<ComputedNode>(chip)
        .zip(world.get::<UiGlobalTransform>(chip))
        .map(|(c, t)| crate::widgets::kit::tooltip::screen_rect(c, t))
        .unwrap_or_default();
    open_menu(
        world,
        chip,
        MenuSpec {
            items: std::sync::Arc::new(items),
            search: false,
        },
        MenuOrigin::Below(rect),
        None,
    );
}

/// The title of a mode in the menu and the palette.
pub fn view_title(s: ViewSelection) -> String {
    super::commands::title_case(s.name())
}

/// An entry of the view-mode menu was chosen.
pub(crate) fn on_menu_chosen(ev: On<MenuChosen>, mut commands: Commands) {
    let Some(i) = ev
        .id
        .strip_prefix("view:")
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return;
    };
    commands.queue(move |w: &mut World| {
        let list = cycle_list(w);
        if let Some(s) = list.get(i) {
            w.write_message(ViewCommand::Set(*s));
        }
    });
}
