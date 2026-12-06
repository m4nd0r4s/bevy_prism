//! The style gallery (`docs/ux-overhaul-proposal.md` §7.2): every token, the type scale, the icons,
//! the three density modes, the focus ring and the elevations on one page. The `style_gallery`
//! example opens it in a window; the tests render the same scene offscreen and compare crops with
//! goldens (the look of the design system is a regression test).
//!
//! The scene is plain UI nodes that follow the theme (`ThemeBackgroundColor(token)`), so it also
//! shows that the Feathers mapping works: it is the first thing to look at after a token change.

use bevy::feathers::theme::{ThemeBackgroundColor, ThemeBorderColor, ThemeTextColor, ThemeToken};
use bevy::prelude::*;

use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::colors::{self, TABLE};
use crate::theme::{
    Density, Elevation, ICON_SIZES, Motion, Pillar, PrismTheme, SPACE, TextRole, box_shadow,
    radius, token,
};

/// The ids of what a test crops.
pub mod ids {
    /// The sample of one density: `gallery.density.<compact|comfortable|spacious>`.
    pub fn density(d: crate::theme::Density) -> String {
        format!("gallery.density.{}", d.label().to_lowercase())
    }
    /// The color swatches.
    pub const COLORS: &str = "gallery.colors";
    /// The type scale.
    pub const TYPE: &str = "gallery.type";
    /// The icons.
    pub const ICONS: &str = "gallery.icons";
    /// The elevations.
    pub const ELEVATION: &str = "gallery.elevation";
}

/// What a section of the gallery has (a test addresses sections by [`ids`]).
fn test_id(id: impl Into<std::borrow::Cow<'static, str>>) -> impl Bundle {
    #[cfg(any(test, feature = "testing"))]
    {
        crate::testing::TestId::new(id)
    }
    #[cfg(not(any(test, feature = "testing")))]
    {
        let _ = id;
    }
}

/// The whole gallery under `parent`: a column of sections.
pub fn spawn_gallery(commands: &mut Commands, theme: &PrismTheme, parent: Entity) -> Entity {
    let page = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(24.0),
                padding: UiRect::all(Val::Px(24.0)),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_BASE),
            ChildOf(parent),
            Name::new("gallery"),
        ))
        .id();
    heading(
        commands,
        theme,
        page,
        "Prism style gallery",
        TextRole::Display,
    );
    caption(
        commands,
        theme,
        page,
        "Tokens, type, icons, densities, focus and elevation. Docs: docs/ux-overhaul-proposal.md section 3.8.",
    );
    section(
        commands,
        theme,
        page,
        "Density: Compact, Comfortable, Spacious",
    );
    let row = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(24.0),
                align_items: AlignItems::FlexStart,
                ..default()
            },
            ChildOf(page),
        ))
        .id();
    for d in Density::ALL {
        spawn_density_sample(commands, theme, row, d);
    }
    section(commands, theme, page, "Type scale");
    spawn_type_scale(commands, theme, page);
    section(commands, theme, page, "Icons");
    spawn_icons(commands, theme, page);
    section(commands, theme, page, "Elevation, radius and spacing");
    spawn_elevation(commands, theme, page);
    section(commands, theme, page, "Pillar accents");
    spawn_pillars(commands, theme, page);
    section(commands, theme, page, "Color tokens");
    spawn_colors(commands, theme, page);
    page
}

fn heading(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    text: &str,
    role: TextRole,
) {
    commands.spawn((
        Text::new(text),
        theme.text(role),
        ThemeTextColor(token::TEXT_PRIMARY),
        ChildOf(parent),
    ));
}

fn caption(commands: &mut Commands, theme: &PrismTheme, parent: Entity, text: &str) {
    commands.spawn((
        Text::new(text),
        theme.text(TextRole::Caption),
        ThemeTextColor(token::TEXT_TERTIARY),
        ChildOf(parent),
    ));
}

fn section(commands: &mut Commands, theme: &PrismTheme, parent: Entity, title: &str) {
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::top(Val::Px(12.0)),
                border: UiRect::top(Val::Px(1.0)),
                ..default()
            },
            ThemeBorderColor(token::BORDER_SUBTLE),
            ChildOf(parent),
        ))
        .with_child((
            Text::new(title),
            theme.text(TextRole::Title),
            ThemeTextColor(token::TEXT_PRIMARY),
        ));
}

// ---- density ----------------------------------------------------------------------------------

/// One density mode's sample: a card of property rows, buttons, list rows, chips, the focus ring
/// and the minimum hit target, all sized by that mode's metrics and text sizes.
pub fn spawn_density_sample(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    density: Density,
) -> Entity {
    let t = theme.with_density(density);
    let m = density.metrics();
    let gap = Val::Px(m.gap);
    let card = commands
        .spawn((
            Node {
                width: Val::Px(360.0),
                flex_direction: FlexDirection::Column,
                row_gap: gap,
                padding: UiRect::all(Val::Px(12.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(radius::MD)),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_RAISED),
            ThemeBorderColor(token::BORDER_DEFAULT),
            test_id(ids::density(density)),
            ChildOf(parent),
            Name::new(format!("density {}", density.label())),
        ))
        .id();
    commands.spawn((
        Text::new(density.label()),
        t.text(TextRole::Title),
        ThemeTextColor(token::TEXT_PRIMARY),
        ChildOf(card),
    ));
    commands.spawn((
        Text::new(format!(
            "row {} · field {} · gap {} · body {} · hit {}",
            m.row, m.field, m.gap, m.body_px, m.hit
        )),
        t.text(TextRole::Caption),
        ThemeTextColor(token::TEXT_TERTIARY),
        ChildOf(card),
    ));
    // Property rows: a label and a field.
    for (label, value, unit) in [
        ("moss_amount", "0.350", ""),
        ("roughness", "0.600", ""),
        ("scale", "2.000", "px"),
    ] {
        let row = commands
            .spawn((
                Node {
                    height: Val::Px(m.row),
                    align_items: AlignItems::Center,
                    column_gap: gap,
                    ..default()
                },
                ChildOf(card),
            ))
            .id();
        commands
            .spawn((
                Node {
                    width: Val::Percent(38.0),
                    ..default()
                },
                ChildOf(row),
            ))
            .with_child((
                Text::new(label),
                t.text(TextRole::Body),
                ThemeTextColor(token::TEXT_SECONDARY),
            ));
        let field = commands
            .spawn((
                Node {
                    flex_grow: 1.0,
                    height: Val::Px(m.field),
                    padding: UiRect::horizontal(Val::Px(8.0)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::SpaceBetween,
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(radius::SM)),
                    ..default()
                },
                ThemeBackgroundColor(token::FIELD_BG),
                ThemeBorderColor(token::SURFACE_HIGH),
                ChildOf(row),
            ))
            .id();
        commands.spawn((
            Text::new(value),
            t.text(TextRole::MonoBody),
            ThemeTextColor(token::TEXT_PRIMARY),
            ChildOf(field),
        ));
        if !unit.is_empty() {
            commands.spawn((
                Text::new(unit),
                t.text(TextRole::Caption),
                ThemeTextColor(token::TEXT_TERTIARY),
                ChildOf(field),
            ));
        }
    }
    // Buttons: primary (the pillar accent), default, ghost, and two icon buttons.
    let buttons = commands
        .spawn((
            Node {
                column_gap: gap,
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    button(
        commands,
        &t,
        buttons,
        "Save",
        ButtonKind::Primary(Pillar::Materials),
    );
    button(commands, &t, buttons, "Reset", ButtonKind::Default);
    button(commands, &t, buttons, "Cancel", ButtonKind::Ghost);
    icon_button(commands, &t, buttons, Icon::Reset);
    icon_button(commands, &t, buttons, Icon::Eye);
    // List rows: rest, hover, selected.
    for (i, label) in ["Rock", "Moss stone", "Water"].into_iter().enumerate() {
        let bg = match i {
            1 => token::SURFACE_HIGH,
            2 => token::SELECTION_FILL,
            _ => token::SURFACE_RAISED,
        };
        let row = commands
            .spawn((
                Node {
                    height: Val::Px(m.row),
                    padding: UiRect::horizontal(Val::Px(8.0)),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    border: UiRect::left(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(radius::SM)),
                    ..default()
                },
                ThemeBackgroundColor(bg),
                ThemeBorderColor(if i == 2 {
                    token::ACCENT_MATERIALS
                } else {
                    token::SURFACE_RAISED
                }),
                ChildOf(card),
            ))
            .id();
        commands
            .spawn(t.fonts.icon_text(
                Icon::Materials,
                ICON_SIZES[1],
                t.color(if i == 2 {
                    token::ACCENT_MATERIALS
                } else {
                    token::TEXT_TERTIARY
                }),
            ))
            .insert(ChildOf(row));
        commands.spawn((
            Text::new(label),
            t.text(TextRole::Body),
            ThemeTextColor(token::TEXT_PRIMARY),
            ChildOf(row),
        ));
    }
    // Chips: the status colors, an icon and a word each (never hue alone).
    let chips = commands
        .spawn((
            Node {
                column_gap: Val::Px(6.0),
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(6.0),
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    for (icon, label, fg, bg) in [
        (
            Icon::Check,
            "ready",
            token::STATUS_SUCCESS,
            token::STATUS_SUCCESS_DIM,
        ),
        (
            Icon::Info,
            "3 info",
            token::STATUS_INFO,
            token::STATUS_INFO_DIM,
        ),
        (
            Icon::Warning,
            "2 warnings",
            token::STATUS_WARNING,
            token::STATUS_WARNING_DIM,
        ),
        (
            Icon::Error,
            "1 error",
            token::STATUS_ERROR,
            token::STATUS_ERROR_DIM,
        ),
    ] {
        chip(commands, &t, chips, icon, label, fg, bg);
    }
    // The focus ring: 2 px, offset 2 px, on a field; and the minimum hit target of the mode.
    let focus = commands
        .spawn((
            Node {
                column_gap: Val::Px(16.0),
                align_items: AlignItems::Center,
                padding: UiRect::all(Val::Px(4.0)),
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    commands
        .spawn((
            Node {
                width: Val::Px(120.0),
                height: Val::Px(m.field),
                padding: UiRect::horizontal(Val::Px(8.0)),
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(radius::SM)),
                ..default()
            },
            ThemeBackgroundColor(token::FIELD_BG_EDIT),
            ThemeBorderColor(token::FOCUS_RING),
            Outline {
                color: t.color(token::FOCUS_RING),
                width: Val::Px(2.0),
                offset: Val::Px(2.0),
            },
            ChildOf(focus),
        ))
        .with_child((
            Text::new("focused"),
            t.text(TextRole::Body),
            ThemeTextColor(token::TEXT_PRIMARY),
        ));
    commands
        .spawn((
            Node {
                width: Val::Px(m.hit),
                height: Val::Px(m.hit),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(radius::SM)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            ThemeBorderColor(token::BORDER_STRONG),
            ChildOf(focus),
        ))
        .with_child((
            Text::new(format!("{}", m.hit)),
            t.text(TextRole::Caption),
            ThemeTextColor(token::TEXT_TERTIARY),
        ));
    commands.spawn((
        Text::new("minimum hit target"),
        t.text(TextRole::Caption),
        ThemeTextColor(token::TEXT_TERTIARY),
        ChildOf(focus),
    ));
    card
}

enum ButtonKind {
    Primary(Pillar),
    Default,
    Ghost,
}

fn button(commands: &mut Commands, t: &PrismTheme, parent: Entity, label: &str, kind: ButtonKind) {
    let m = t.metrics();
    let (bg, border, fg): (ThemeToken, ThemeToken, ThemeToken) = match kind {
        ButtonKind::Primary(p) => (p.accent(), p.accent(), token::TEXT_ON_ACCENT),
        ButtonKind::Default => (
            token::SURFACE_HIGH,
            token::BORDER_DEFAULT,
            token::TEXT_PRIMARY,
        ),
        ButtonKind::Ghost => (
            token::SURFACE_RAISED,
            token::SURFACE_RAISED,
            token::TEXT_SECONDARY,
        ),
    };
    commands
        .spawn((
            Node {
                height: Val::Px(m.field),
                padding: UiRect::horizontal(Val::Px(10.0)),
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            ThemeBackgroundColor(bg),
            ThemeBorderColor(border),
            ChildOf(parent),
        ))
        .with_child((
            Text::new(label),
            t.text(TextRole::SmallStrong),
            ThemeTextColor(fg),
        ));
}

fn icon_button(commands: &mut Commands, t: &PrismTheme, parent: Entity, icon: Icon) {
    let m = t.metrics();
    commands
        .spawn((
            Node {
                width: Val::Px(m.field),
                height: Val::Px(m.field),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_HIGH),
            ThemeBorderColor(token::BORDER_DEFAULT),
            ChildOf(parent),
        ))
        .with_child(
            t.fonts
                .icon_text(icon, ICON_SIZES[2], t.color(token::TEXT_SECONDARY)),
        );
}

fn chip(
    commands: &mut Commands,
    t: &PrismTheme,
    parent: Entity,
    icon: Icon,
    label: &str,
    fg: ThemeToken,
    bg: ThemeToken,
) {
    let chip = commands
        .spawn((
            Node {
                height: Val::Px(20.0),
                padding: UiRect::horizontal(Val::Px(8.0)),
                align_items: AlignItems::Center,
                column_gap: Val::Px(5.0),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..default()
            },
            ThemeBackgroundColor(bg),
            ChildOf(parent),
        ))
        .id();
    commands
        .spawn(t.fonts.icon_text(icon, ICON_SIZES[0], t.color(&fg)))
        .insert(ChildOf(chip));
    commands.spawn((
        Text::new(label),
        t.text(TextRole::CaptionStrong),
        ThemeTextColor(fg),
        ChildOf(chip),
    ));
}

// ---- type, icons -------------------------------------------------------------------------------

fn spawn_type_scale(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    let col = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..default()
            },
            test_id(ids::TYPE),
            ChildOf(parent),
        ))
        .id();
    for role in TextRole::ALL {
        let s = role.style(theme.density);
        let row = commands
            .spawn((
                Node {
                    column_gap: Val::Px(16.0),
                    align_items: AlignItems::Baseline,
                    ..default()
                },
                ChildOf(col),
            ))
            .id();
        commands
            .spawn((
                Node {
                    width: Val::Px(420.0),
                    ..default()
                },
                ChildOf(row),
            ))
            .with_child((
                Text::new(match role {
                    TextRole::MonoSmall | TextRole::MonoBody => "moss_amount 0.350 · 12.500",
                    _ => "Materials · moss_amount 0.350",
                }),
                theme.text(role),
                ThemeTextColor(token::TEXT_PRIMARY),
            ));
        commands.spawn((
            Text::new(format!(
                "{role:?}: {:?} {} px / {} line {} px",
                s.face, s.px, s.weight, s.line
            )),
            theme.text(TextRole::MonoSmall),
            ThemeTextColor(token::TEXT_TERTIARY),
            ChildOf(row),
        ));
    }
    // Numbers: a column in the mono face lines up; inside text Inter's `tnum` does.
    let nums = commands
        .spawn((
            Node {
                column_gap: Val::Px(32.0),
                padding: UiRect::top(Val::Px(8.0)),
                ..default()
            },
            ChildOf(col),
        ))
        .id();
    for (face, mono) in [
        ("JetBrains Mono, a column", true),
        ("Inter tnum, inside text", false),
    ] {
        let c = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                ChildOf(nums),
            ))
            .id();
        commands.spawn((
            Text::new(face),
            theme.text(TextRole::Caption),
            ThemeTextColor(token::TEXT_TERTIARY),
            ChildOf(c),
        ));
        for n in ["1,111.00", "888.88", "0.35", "-12.5"] {
            let font = if mono {
                theme.text(TextRole::MonoBody)
            } else {
                theme.fonts.sans_tnum(theme.metrics().body_px, 400)
            };
            commands.spawn((
                Text::new(n),
                font,
                ThemeTextColor(token::TEXT_PRIMARY),
                ChildOf(c),
            ));
        }
    }
}

fn spawn_icons(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    let grid = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                width: Val::Px(1060.0),
                column_gap: Val::Px(4.0),
                row_gap: Val::Px(4.0),
                ..default()
            },
            test_id(ids::ICONS),
            ChildOf(parent),
        ))
        .id();
    for icon in Icon::ALL {
        let cell = commands
            .spawn((
                Node {
                    width: Val::Px(100.0),
                    height: Val::Px(52.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    row_gap: Val::Px(4.0),
                    border_radius: BorderRadius::all(Val::Px(radius::SM)),
                    ..default()
                },
                ThemeBackgroundColor(token::SURFACE_RAISED),
                ChildOf(grid),
            ))
            .id();
        commands
            .spawn(
                theme
                    .fonts
                    .icon_text(icon, ICON_SIZES[2], theme.color(token::TEXT_PRIMARY)),
            )
            .insert(ChildOf(cell));
        commands.spawn((
            Text::new(icon.lucide_name()),
            theme.text(TextRole::Caption),
            ThemeTextColor(token::TEXT_TERTIARY),
            ChildOf(cell),
        ));
    }
    // The four sizes the icon font is used at.
    let sizes = commands
        .spawn((
            Node {
                column_gap: Val::Px(16.0),
                align_items: AlignItems::Center,
                padding: UiRect::top(Val::Px(8.0)),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for px in ICON_SIZES {
        commands
            .spawn(
                theme
                    .fonts
                    .icon_text(Icon::Settings, px, theme.color(token::TEXT_PRIMARY)),
            )
            .insert(ChildOf(sizes));
        commands.spawn((
            Text::new(format!("{px} px")),
            theme.text(TextRole::Caption),
            ThemeTextColor(token::TEXT_TERTIARY),
            ChildOf(sizes),
        ));
    }
    let _ = ICON_LINE_HEIGHT;
}

// ---- elevation, radius, spacing, pillars -------------------------------------------------------

fn spawn_elevation(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    let row = commands
        .spawn((
            Node {
                column_gap: Val::Px(32.0),
                padding: UiRect::all(Val::Px(24.0)),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_BASE),
            test_id(ids::ELEVATION),
            ChildOf(parent),
        ))
        .id();
    for (level, name, bg) in [
        (Elevation::Flat, "0 flat", token::SURFACE_BASE),
        (Elevation::Raised, "1 raised", token::SURFACE_RAISED),
        (Elevation::Popover, "2 popover", token::SURFACE_FLOAT),
        (Elevation::Modal, "3 modal", token::SURFACE_FLOAT),
    ] {
        let mut card = commands.spawn((
            Node {
                width: Val::Px(150.0),
                height: Val::Px(84.0),
                padding: UiRect::all(Val::Px(12.0)),
                border: UiRect::all(Val::Px(if level.bordered() { 1.0 } else { 0.0 })),
                border_radius: BorderRadius::all(Val::Px(radius::LG)),
                ..default()
            },
            ThemeBackgroundColor(bg),
            ThemeBorderColor(token::BORDER_DEFAULT),
            ChildOf(row),
        ));
        if let Some(shadow) = box_shadow(
            level,
            theme.color(if level == Elevation::Modal {
                token::SHADOW_MODAL
            } else {
                token::SHADOW_POPOVER
            }),
        ) {
            card.insert(shadow);
        }
        card.with_child((
            Text::new(name),
            theme.text(TextRole::SmallStrong),
            ThemeTextColor(token::TEXT_PRIMARY),
        ));
    }
    // Radius and spacing, and the motion durations.
    let scales = commands
        .spawn((
            Node {
                column_gap: Val::Px(24.0),
                align_items: AlignItems::End,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for (name, r) in [
        ("r.sm 3", radius::SM),
        ("r.md 6", radius::MD),
        ("r.lg 10", radius::LG),
        ("r.pill", radius::PILL),
    ] {
        let c = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(4.0),
                    ..default()
                },
                ChildOf(scales),
            ))
            .id();
        commands.spawn((
            Node {
                width: Val::Px(56.0),
                height: Val::Px(36.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(r)),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_HIGH),
            ThemeBorderColor(token::BORDER_DEFAULT),
            ChildOf(c),
        ));
        commands.spawn((
            Text::new(name),
            theme.text(TextRole::Caption),
            ThemeTextColor(token::TEXT_TERTIARY),
            ChildOf(c),
        ));
    }
    let space_row = commands
        .spawn((
            Node {
                column_gap: Val::Px(12.0),
                align_items: AlignItems::End,
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for (i, s) in SPACE.iter().enumerate() {
        let c = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(4.0),
                    ..default()
                },
                ChildOf(space_row),
            ))
            .id();
        commands.spawn((
            Node {
                width: Val::Px(*s),
                height: Val::Px(*s),
                ..default()
            },
            ThemeBackgroundColor(token::ACCENT_GRAPH),
            ChildOf(c),
        ));
        commands.spawn((
            Text::new(format!("space.{} {s}", i + 1)),
            theme.text(TextRole::Caption),
            ThemeTextColor(token::TEXT_TERTIARY),
            ChildOf(c),
        ));
    }
    commands.spawn((
        Text::new(format!(
            "motion {} / {} / {} ms (ease-out cubic), 0 with reduce_motion",
            Motion::Fast.duration(false).as_millis(),
            Motion::Base.duration(false).as_millis(),
            Motion::Slow.duration(false).as_millis()
        )),
        theme.text(TextRole::Caption),
        ThemeTextColor(token::TEXT_TERTIARY),
        ChildOf(parent),
    ));
}

fn spawn_pillars(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    let row = commands
        .spawn((
            Node {
                column_gap: Val::Px(16.0),
                ..default()
            },
            ChildOf(parent),
        ))
        .id();
    for p in Pillar::ALL {
        let c = commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        commands.spawn((
            Text::new(p.label()),
            theme.text(TextRole::SmallStrong),
            ThemeTextColor(p.accent()),
            ChildOf(c),
        ));
        let bars = commands
            .spawn((
                Node {
                    column_gap: Val::Px(4.0),
                    ..default()
                },
                ChildOf(c),
            ))
            .id();
        for tok in [p.dim(), p.accent(), p.strong()] {
            commands.spawn((
                Node {
                    width: Val::Px(48.0),
                    height: Val::Px(24.0),
                    border_radius: BorderRadius::all(Val::Px(radius::SM)),
                    ..default()
                },
                ThemeBackgroundColor(tok),
                ChildOf(bars),
            ));
        }
    }
}

// ---- color swatches ----------------------------------------------------------------------------

fn spawn_colors(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    let mut groups: Vec<(String, Vec<&'static str>)> = Vec::new();
    for (name, _) in TABLE {
        let group = name.split('.').next().unwrap_or(name).to_string();
        match groups.last_mut() {
            Some((g, v)) if *g == group => v.push(name),
            _ => groups.push((group, vec![name])),
        }
    }
    let col = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(12.0),
                ..default()
            },
            test_id(ids::COLORS),
            ChildOf(parent),
        ))
        .id();
    for (group, names) in groups {
        caption(commands, theme, col, &group);
        let row = commands
            .spawn((
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    width: Val::Px(1060.0),
                    column_gap: Val::Px(8.0),
                    row_gap: Val::Px(8.0),
                    ..default()
                },
                ChildOf(col),
            ))
            .id();
        for name in names {
            let tok = ThemeToken::new(format!("prism.{name}").into());
            let hex = TABLE
                .iter()
                .find(|(n, _)| *n == name)
                .map_or("", |(_, h)| h);
            let c = commands
                .spawn((
                    Node {
                        width: Val::Px(120.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(2.0),
                        ..default()
                    },
                    ChildOf(row),
                ))
                .id();
            // A checker-free swatch: the color over its own border on the base surface.
            commands.spawn((
                Node {
                    height: Val::Px(28.0),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(radius::SM)),
                    ..default()
                },
                BackgroundColor(theme.color(&tok)),
                ThemeBorderColor(token::BORDER_DEFAULT),
                ChildOf(c),
            ));
            commands.spawn((
                Text::new(name),
                theme.text(TextRole::Caption),
                ThemeTextColor(token::TEXT_SECONDARY),
                ChildOf(c),
            ));
            commands.spawn((
                Text::new(hex),
                theme.text(TextRole::MonoSmall),
                ThemeTextColor(token::TEXT_TERTIARY),
                ChildOf(c),
            ));
        }
    }
    let _ = colors::TABLE.len();
}
