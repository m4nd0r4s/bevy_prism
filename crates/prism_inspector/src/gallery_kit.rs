//! The kit in the style gallery (prism-az1.32, `docs/ux/mockups/details_controls.html`): every
//! primitive of `widgets::kit` in every state it can be shown in, at each density.
//!
//! One block per density, five cards in three columns like the mockup: the number field states, the
//! context menu, tooltip and focus ring, vector, color and enum fields, a Details panel with
//! search, categories and favorites, and the toast, empty and loading states. The states that need
//! a pointer (hover, scrubbing) are forced with [`Look`], the ones that need a keyboard (an edit in
//! progress, an invalid expression) are begun for real; the menu and the tooltip are the real
//! thing drawn in place.

use std::sync::Arc;

use bevy::feathers::theme::{ThemeBackgroundColor, ThemeBorderColor, ThemeTextColor};
use bevy::prelude::*;

use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Density, Pillar, PrismTheme, TextRole, UiPrefs, radius, token};
use crate::widgets::controls::sized_button;
use crate::widgets::kit::details::{CategorySpec, DetailsSpec, RowSpec};
use crate::widgets::kit::menu::{MenuEntry, MenuItem, spawn_menu_preview};
use crate::widgets::kit::toast::spawn_toast_preview;
use crate::widgets::kit::tooltip::spawn_tooltip_preview;
use crate::widgets::kit::{
    EnumSpec, FieldError, Look, NumberSpec, RowInit, ShowToast, Tooltip, ValueSource,
    spawn_asset_field, spawn_color_field, spawn_curve_field, spawn_details_panel,
    spawn_empty_state, spawn_enum_field, spawn_gradient_field, spawn_property_row,
    spawn_search_field, spawn_skeleton, spawn_toggle_field, spawn_vector_field,
};

/// The ids of what a test crops.
pub mod ids {
    use crate::theme::Density;

    /// A block: the whole kit at one density.
    pub fn block(d: Density) -> String {
        format!("gallery.kit.{}", d.label().to_lowercase())
    }

    /// A card of a block: `numbers`, `menu`, `vector`, `details`, `toast`.
    pub fn card(d: Density, section: &str) -> String {
        format!("gallery.kit.{}.{section}", d.label().to_lowercase())
    }

    /// A widget of a block: `<density>.<name>`.
    pub fn widget(d: Density, name: &str) -> String {
        format!("{}.{name}", d.label().to_lowercase())
    }
}

/// The kit at all three densities, one block each, under `parent`.
pub fn spawn_kit_gallery(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    for d in Density::ALL {
        spawn_kit_block(commands, &theme.with_density(d), parent, d);
    }
}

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

/// A card: a raised box with a 34 px header (an icon, an upper-case title and a hint). Returns
/// the body.
fn card(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: String,
    icon: Icon,
    title: &str,
    hint: &str,
) -> Entity {
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(12.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_BASE),
            ThemeBorderColor(token::BORDER_DEFAULT),
            test_id(id),
            ChildOf(parent),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                height: Val::Px(34.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(0.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            ThemeBackgroundColor(token::SURFACE_RAISED),
            ThemeBorderColor(token::BORDER_SUBTLE),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        Text::new(icon.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_TERTIARY)),
        ChildOf(head),
    ));
    commands.spawn((
        Text::new(title.to_uppercase()),
        theme.text(TextRole::CaptionStrong),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        ChildOf(head),
    ));
    commands.spawn((
        Text::new(hint),
        theme.text(TextRole::Caption),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        Node {
            margin: UiRect::left(Val::Auto),
            ..default()
        },
        ChildOf(head),
    ));
    commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                padding: UiRect::vertical(Val::Px(8.0)),
                ..default()
            },
            ChildOf(root),
        ))
        .id()
}

fn caption(commands: &mut Commands, theme: &PrismTheme, parent: Entity, text: &str, left: f32) {
    commands.spawn((
        Text::new(text),
        theme.text(TextRole::Caption),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        Node {
            padding: UiRect::new(Val::Px(left), Val::Px(14.0), Val::Px(2.0), Val::Px(6.0)),
            ..default()
        },
        ChildOf(parent),
    ));
}

fn srgb(hex: &str) -> LinearRgba {
    crate::widgets::color_picker::parse_hex(hex, 1.0).unwrap_or(LinearRgba::BLACK)
}

fn spawn_kit_block(commands: &mut Commands, theme: &PrismTheme, parent: Entity, d: Density) {
    let p = d.label().to_lowercase();
    let block = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(12.0),
                width: Val::Percent(100.0),
                ..default()
            },
            test_id(ids::block(d)),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Text::new(format!("The kit at {} density", d.label())),
        theme.text(TextRole::Title),
        ThemeTextColor(token::TEXT_PRIMARY),
        ChildOf(block),
    ));
    let cols = commands
        .spawn((
            Node {
                column_gap: Val::Px(20.0),
                align_items: AlignItems::FlexStart,
                width: Val::Percent(100.0),
                ..default()
            },
            ChildOf(block),
        ))
        .id();
    let col = |commands: &mut Commands| {
        commands
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(20.0),
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    ..default()
                },
                ChildOf(cols),
            ))
            .id()
    };
    let (c1, c2, c3) = (col(commands), col(commands), col(commands));
    numbers_card(commands, theme, c1, d, &p);
    menu_card(commands, theme, c1, d, &p);
    vector_card(commands, theme, c2, d, &p);
    details_card(commands, theme, c3, d, &p);
    toast_card(commands, theme, c3, d, &p);
}

// ---- number field -------------------------------------------------------------------------------

fn numbers_card(commands: &mut Commands, theme: &PrismTheme, parent: Entity, d: Density, p: &str) {
    let body = card(
        commands,
        theme,
        parent,
        ids::card(d, "numbers"),
        Icon::Sliders,
        "Number field",
        "drag · click · type · reset",
    );
    let spec = || {
        NumberSpec::new()
            .bounded(0.0, 1.0)
            .precision(2)
            .default_value(0.5)
            .pillar(Pillar::Materials)
    };
    let row = |commands: &mut Commands,
               name: &str,
               label: &str,
               value: f32,
               modified: bool,
               source: Option<ValueSource>| {
        let id = ids::widget(d, name);
        let (row, slot) = spawn_property_row(
            commands,
            theme,
            body,
            format!("{id}.row"),
            label,
            Pillar::Materials,
            None,
            RowInit {
                modified: Some(modified),
                source,
                ..default()
            },
        );
        let f = crate::widgets::kit::spawn_number_field(commands, theme, slot, id, spec(), value);
        let _ = row;
        f
    };
    row(commands, "default", "default", 0.5, false, None);
    let hover = row(commands, "hover", "hover", 0.5, false, None);
    commands.entity(hover).insert(Look::Hover);
    let scrub = row(commands, "scrubbing", "scrubbing", 0.82, true, None);
    commands.entity(scrub).insert(Look::Scrub);
    let edit = row(commands, "editing", "editing", 0.82, true, None);
    row(
        commands,
        "modified",
        "modified",
        0.85,
        true,
        Some(ValueSource::Overridden),
    );
    let invalid = row(commands, "invalid", "invalid", 0.5, false, None);
    commands.entity(edit).insert(Look::Edit);
    commands.entity(invalid).insert((
        Look::Invalid,
        FieldError("Can't read \"xg\": use a number or an expression like 2*pi.".into()),
    ));
    let (disabled_row, slot) = spawn_property_row(
        commands,
        theme,
        body,
        format!("{}.row", ids::widget(d, "disabled")),
        "cutoff",
        Pillar::Materials,
        None,
        RowInit {
            disabled: Some("Disabled by an edit condition: needs blend = Masked.".into()),
            ..default()
        },
    );
    let _ = disabled_row;
    crate::widgets::kit::spawn_number_field(
        commands,
        theme,
        slot,
        ids::widget(d, "disabled"),
        spec(),
        0.5,
    );
    caption(
        commands,
        theme,
        body,
        "Disabled by an edit condition: needs blend = Masked.",
        14.0,
    );
    let _ = p;
}

// ---- menu, tooltip, focus ----------------------------------------------------------------------------

fn menu_card(commands: &mut Commands, theme: &PrismTheme, parent: Entity, d: Density, p: &str) {
    let body = card(
        commands,
        theme,
        parent,
        ids::card(d, "menu"),
        Icon::More,
        "Context menu · tooltip · focus",
        "right click, hover, keyboard",
    );
    let split = commands
        .spawn((
            Node {
                column_gap: Val::Px(18.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                align_items: AlignItems::FlexStart,
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let items = Arc::new(vec![
        MenuEntry::new("copy", "Copy value")
            .icon(Icon::Copy)
            .shortcut("⌘C")
            .into(),
        MenuEntry::new("paste", "Paste value")
            .icon(Icon::Paste)
            .shortcut("⌘V")
            .into(),
        MenuItem::Separator,
        MenuEntry::new("reset", "Reset to default")
            .icon(Icon::Reset)
            .shortcut("⌫")
            .into(),
        MenuEntry::new("reset_file", "Reset to file value")
            .icon(Icon::File)
            .into(),
        MenuItem::Separator,
        MenuEntry::new("favorite", "Add to favorites")
            .icon(Icon::Star)
            .into(),
        MenuEntry::new("copy_path", "Copy path")
            .icon(Icon::Link)
            .into(),
        MenuEntry::new("docs", "Documentation")
            .icon(Icon::Book)
            .shortcut("F1")
            .into(),
    ]);
    commands.queue(move |w: &mut World| {
        spawn_menu_preview(w, split, items, Some(3));
    });
    let right = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(14.0),
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(split),
        ))
        .id();
    spawn_tooltip_preview(
        commands,
        theme,
        right,
        &Tooltip::new("Mute")
            .body("Pass the first input through unchanged, so you can compare.")
            .kbd("M")
            .docs("or right click, then Mute"),
    );
    let buttons = commands
        .spawn((
            Node {
                column_gap: Val::Px(10.0),
                align_items: AlignItems::Center,
                padding: UiRect::axes(Val::Px(4.0), Val::Px(8.0)),
                ..default()
            },
            ChildOf(right),
        ))
        .id();
    // The keyboard focus ring on the primary button, as after a Tab: drawn on a wrapper (the one
    // focus of the gallery is in the field being edited).
    let ring = commands
        .spawn((
            Node {
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            Outline {
                color: theme.color(token::FOCUS_RING),
                width: Val::Px(2.0),
                offset: Val::Px(2.0),
            },
            ChildOf(buttons),
        ))
        .id();
    let h = theme.metrics().hit.max(24.0);
    sized_button(commands, ring, "Save", true, false, h).insert(test_id(ids::widget(d, "save")));
    sized_button(commands, buttons, "Save as…", false, true, h)
        .insert(test_id(ids::widget(d, "save_as")));
    commands.spawn((
        Text::new("Keyboard focus ring: 2 px violet, 2 px offset, visible on keyboard focus only."),
        theme.text(TextRole::Caption),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        ChildOf(right),
    ));
    let _ = p;
}

// ---- vector, color, enum -----------------------------------------------------------------------------

fn vector_card(commands: &mut Commands, theme: &PrismTheme, parent: Entity, d: Density, p: &str) {
    let body = card(
        commands,
        theme,
        parent,
        ids::card(d, "vector"),
        Icon::Layers,
        "Vector · colour · enum",
        "one field per kind",
    );
    let row = |commands: &mut Commands, name: &str, label: &str, init: RowInit| {
        spawn_property_row(
            commands,
            theme,
            body,
            format!("{}.row", ids::widget(d, name)),
            label,
            Pillar::Materials,
            None,
            init,
        )
        .1
    };
    let modified = |source| RowInit {
        modified: Some(true),
        source,
        ..default()
    };
    let plain = |source| RowInit {
        modified: Some(false),
        source,
        ..default()
    };
    let slot = row(commands, "position", "position", modified(None));
    spawn_vector_field(
        commands,
        theme,
        slot,
        ids::widget(d, "position"),
        3,
        NumberSpec::new().pillar(Pillar::Materials),
        Vec4::new(0.0, 1.25, -3.4, 0.0),
        Some(Vec4::ZERO),
        false,
    );
    let slot = row(commands, "scale", "scale", plain(None));
    spawn_vector_field(
        commands,
        theme,
        slot,
        ids::widget(d, "scale"),
        3,
        NumberSpec::new().pillar(Pillar::Materials),
        Vec4::new(1.0, 1.0, 1.0, 0.0),
        Some(Vec4::new(1.0, 1.0, 1.0, 0.0)),
        true,
    );
    let slot = row(
        commands,
        "tint",
        "tint",
        modified(Some(ValueSource::Overridden)),
    );
    let tint = spawn_color_field(
        commands,
        theme,
        slot,
        ids::widget(d, "tint"),
        srgb("#F6B26B"),
        Some(srgb("#FFFFFF")),
    );
    let slot = row(commands, "emissive", "emissive", plain(None));
    spawn_color_field(
        commands,
        theme,
        slot,
        ids::widget(d, "emissive"),
        LinearRgba::new(5.0, 5.0, 5.0, 1.0),
        None,
    );
    let slot = row(commands, "cull", "cull", plain(Some(ValueSource::Default)));
    spawn_enum_field(
        commands,
        theme,
        slot,
        ids::widget(d, "cull"),
        EnumSpec::new(["Back", "Front", "None"]).default_index(0),
        0,
    );
    let slot = row(commands, "render_path", "render path", plain(None));
    spawn_enum_field(
        commands,
        theme,
        slot,
        ids::widget(d, "render_path"),
        EnumSpec::new(["Auto", "Forward", "Deferred", "Forward+", "Visibility"]),
        0,
    );
    let slot = row(commands, "double_sided", "double sided", modified(None));
    spawn_toggle_field(
        commands,
        theme,
        slot,
        ids::widget(d, "double_sided"),
        true,
        Some(false),
        Pillar::Materials,
    );
    let slot = row(commands, "falloff", "falloff", plain(None));
    spawn_curve_field(
        commands,
        theme,
        slot,
        ids::widget(d, "falloff"),
        &[
            Vec2::new(0.0, 0.1),
            Vec2::new(0.25, 0.9),
            Vec2::new(1.0, 0.1),
        ],
    );
    let slot = row(commands, "color_over_life", "color over life", plain(None));
    let c = |hex: &str, a: f32| Color::from(srgb(hex)).with_alpha(a);
    spawn_gradient_field(
        commands,
        theme,
        slot,
        ids::widget(d, "color_over_life"),
        &[
            (0.0, c("#fde68a", 1.0)),
            (0.35, c("#fb923c", 1.0)),
            (0.6, c("#4ade80", 1.0)),
            (0.95, c("#7f1d1d", 0.9)),
            (1.0, c("#7f1d1d", 0.0)),
        ],
    );
    let slot = row(commands, "albedo", "albedo", plain(None));
    spawn_asset_field(
        commands,
        theme,
        slot,
        ids::widget(d, "albedo"),
        "textures/moss.png",
        (Color::from(srgb("#b45f4a")), Color::from(srgb("#6e3326"))),
    );
    // The hover card of a color: hex, linear, HSL.
    let tip = commands
        .spawn((
            Node {
                margin: UiRect::new(Val::Px(14.0), Val::Px(14.0), Val::Px(8.0), Val::Px(6.0)),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    spawn_tooltip_preview(
        commands,
        theme,
        tip,
        &Tooltip::new("Color · tint")
            .body("Hex #F6B26B   Linear 0.92 0.44 0.15 1.00   HSL 32° 90% 69%"),
    );
    let _ = (p, tint);
}

// ---- details panel ------------------------------------------------------------------------------------

fn details_spec(d: Density) -> Arc<DetailsSpec> {
    let row = |id: &str, label: &str, value: f32, modified: bool, source| {
        let id_owned = id.to_string();
        RowSpec {
            wide: false,
            id: id.to_string(),
            label: label.to_string(),
            doc: Some(format!("The {label} of the surface.")),
            modified,
            source,
            disabled: None,
            build: Arc::new(move |commands: &mut Commands, slot: Entity, test: &str| {
                let _ = &id_owned;
                commands.queue({
                    let (slot, test) = (slot, format!("{}.{test}", d.label().to_lowercase()));
                    move |w: &mut World| {
                        let theme = w.resource::<PrismTheme>().with_density(d);
                        let mut queue = bevy::ecs::world::CommandQueue::default();
                        {
                            let mut commands = Commands::new(&mut queue, w);
                            crate::widgets::kit::spawn_number_field(
                                &mut commands,
                                &theme,
                                slot,
                                test,
                                NumberSpec::new()
                                    .bounded(0.0, 1.0)
                                    .default_value(0.5)
                                    .pillar(Pillar::Materials),
                                value,
                            );
                        }
                        queue.apply(w);
                    }
                });
            }),
        }
    };
    Arc::new(DetailsSpec {
        key: "gallery.Look".into(),
        pillar: Pillar::Materials,
        categories: vec![
            CategorySpec {
                id: "surface".into(),
                title: "Surface".into(),
                rows: vec![
                    row(
                        "roughness",
                        "roughness",
                        0.62,
                        true,
                        Some(ValueSource::Overridden),
                    ),
                    row(
                        "rough_edge",
                        "rough edge",
                        0.1,
                        false,
                        Some(ValueSource::File),
                    ),
                ],
                advanced: vec![],
            },
            CategorySpec {
                id: "wind".into(),
                title: "Wind".into(),
                rows: vec![
                    row("wind_speed", "wind speed", 0.4, false, None),
                    row("wind_scale", "wind scale", 0.2, false, None),
                    row("wind_gust", "wind gust", 0.7, false, None),
                ],
                advanced: vec![
                    row("bias_a", "depth bias", 0.1, false, None),
                    row("bias_b", "normal bias", 0.1, false, None),
                    row("bias_c", "slope bias", 0.1, false, None),
                    row("bias_d", "shadow bias", 0.1, false, None),
                    row("bias_e", "cascade bias", 0.1, false, None),
                ],
            },
        ],
    })
}

fn details_card(commands: &mut Commands, theme: &PrismTheme, parent: Entity, d: Density, p: &str) {
    let body = card(
        commands,
        theme,
        parent,
        ids::card(d, "details"),
        Icon::Search,
        "Panel: search · categories · favorites",
        "progressive disclosure",
    );
    // A search field with text and the focus, as while typing (the panel's own is below).
    let holder = commands
        .spawn((
            Node {
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let search = spawn_search_field(
        commands,
        theme,
        holder,
        ids::widget(d, "search"),
        "Search properties",
    );
    commands.entity(search).insert(Look::Focus);
    commands.queue(move |w: &mut World| {
        crate::widgets::kit::search::set_text(w, search, "rough");
    });
    let mut prefs = UiPrefs::default();
    prefs.details.insert(
        "gallery.Look".into(),
        crate::theme::DetailsPrefs {
            favorites: vec!["roughness".into()],
            ..default()
        },
    );
    let panel = spawn_details_panel(
        commands,
        theme,
        body,
        ids::widget(d, "details"),
        details_spec(d),
        &prefs,
    );
    let _ = panel;
    // The legend of the value sources.
    let legend = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(12.0)),
                border: UiRect::top(Val::Px(1.0)),
                ..default()
            },
            ThemeBorderColor(token::BORDER_SUBTLE),
            test_id(ids::card(d, "source")),
            ChildOf(body),
        ))
        .id();
    commands.spawn((
        Text::new("VALUE SOURCE"),
        theme.text(TextRole::CaptionStrong),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        ChildOf(legend),
    ));
    let grid = commands
        .spawn((
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::flex(2, 1.0),
                row_gap: Val::Px(6.0),
                column_gap: Val::Px(14.0),
                ..default()
            },
            ChildOf(legend),
        ))
        .id();
    for src in [
        ValueSource::File,
        ValueSource::Inherited,
        ValueSource::Overridden,
        ValueSource::Code,
        ValueSource::Default,
    ] {
        let cell = commands
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    ..default()
                },
                ChildOf(grid),
            ))
            .id();
        commands.spawn((
            Node {
                width: Val::Px(7.0),
                height: Val::Px(7.0),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(theme.color(src.token())),
            ChildOf(cell),
        ));
        commands.spawn((
            Text::new(src.label().to_lowercase()),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            ChildOf(cell),
        ));
    }
    // The reset arrow, which is not a source but is in the legend of the mockup.
    let cell = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                ..default()
            },
            ChildOf(grid),
        ))
        .id();
    commands.spawn((
        Text::new(Icon::Reset.glyph().to_string()),
        theme.icon(12.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::ACCENT_MATERIALS)),
        ChildOf(cell),
    ));
    commands.spawn((
        Text::new("differs, click to reset"),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        ChildOf(cell),
    ));
    let _ = (p, radius::SM);
}

// ---- toast, empty, loading ---------------------------------------------------------------------------

fn toast_card(commands: &mut Commands, theme: &PrismTheme, parent: Entity, d: Density, p: &str) {
    let body = card(
        commands,
        theme,
        parent,
        ids::card(d, "toast"),
        Icon::Bell,
        "Toast · empty · loading",
        "no blank states",
    );
    let pad = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(4.0)),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let base = match d {
        Density::Compact => 1000,
        Density::Comfortable => 1010,
        Density::Spacious => 1020,
    };
    spawn_toast_preview(
        commands,
        theme,
        pad,
        base,
        &ShowToast::success(
            "Saved materials/grass.mat.ron",
            "1 line changed · comments kept",
        )
        .action("undo", "Undo"),
    );
    spawn_toast_preview(
        commands,
        theme,
        pad,
        base + 1,
        &ShowToast::error(
            "Shader rejected",
            "grass.wesl:42:9 · expected `;`. The last good version keeps drawing.",
        )
        .action("open", "Open")
        .key("repeat:3"),
    );
    spawn_empty_state(
        commands,
        theme,
        body,
        ids::widget(d, "empty"),
        Icon::Check,
        "No problems",
        "Shaders, pipelines, GPU and jobs are being watched.",
        None,
    );
    let sk = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
                border: UiRect::top(Val::Px(1.0)),
                ..default()
            },
            ThemeBorderColor(token::BORDER_SUBTLE),
            ChildOf(body),
        ))
        .id();
    for (i, w) in [100.0, 88.0, 78.0].into_iter().enumerate() {
        spawn_skeleton(
            commands,
            theme,
            sk,
            ids::widget(d, &format!("skeleton.{i}")),
            Val::Percent(w),
            theme.metrics().row + 4.0,
        );
    }
    let _ = p;
}

/// A live split view and a notes field, for the window example (`style_gallery`): a split of two
/// panes that the pointer resizes, and a multi-line note in the second. Not part of the goldens
/// (it is for the hand: `docs/ux/hand-check.md`).
pub fn spawn_split_demo(commands: &mut Commands, theme: &PrismTheme, parent: Entity) {
    let body = card(
        commands,
        theme,
        parent,
        "gallery.split".to_string(),
        Icon::PanelRight,
        "Split view · notes",
        "drag the edge, double click resets",
    );
    let frame = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(150.0),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let parts = crate::widgets::kit::spawn_split_view(
        commands,
        theme,
        frame,
        "gallery.split.view",
        crate::widgets::kit::Axis::Horizontal,
        260.0,
        (120.0, 480.0),
    );
    commands.spawn((
        Text::new("Pane A: 120 to 480 px"),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        Node {
            margin: UiRect::all(Val::Px(12.0)),
            ..default()
        },
        ChildOf(parts.first),
    ));
    commands.entity(parts.second).insert(Node {
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        min_width: Val::Px(0.0),
        overflow: Overflow::hidden(),
        padding: UiRect::all(Val::Px(12.0)),
        ..default()
    });
    crate::widgets::kit::spawn_notes_field(
        commands,
        theme,
        parts.second,
        "gallery.split.note",
        "A note: click, type, press Enter for a new line,\nShift + arrows select, double click a word.",
        4.0,
    );
}
