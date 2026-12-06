//! The thumbnail fields of §5.1: **`CurveField`** and **`GradientField`** (a 28 px thumbnail drawn
//! from the data that **opens the editor** instead of unfolding it inline) and **`AssetField`**
//! (a thumbnail, the path, a *Reveal* button). The editors themselves are U11's; these send the
//! request ([`OpenEditor`], [`RevealRequested`]) and show the data.

use std::borrow::Cow;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::{
    BackgroundGradient, ColorStop, Gradient, InterpolationColorSpace, LinearGradient, UiTransform,
};
use bevy::window::SystemCursorIcon;

use super::common::{FIELD_RADIUS, focusable, inert, tid};
use super::keys::KitField;
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{PrismTheme, TextRole, token};

/// The thumbnail's size.
pub const THUMB: Vec2 = Vec2::new(96.0, 24.0);

/// The expand button of a curve or gradient field was pressed (or `Enter` on the field): open its
/// editor in a popover or the drawer.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct OpenEditor {
    /// The field.
    #[event_target]
    pub entity: Entity,
}

/// The folder button of an asset field was pressed.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct RevealRequested {
    /// The field.
    #[event_target]
    pub entity: Entity,
}

/// A field that opens an editor.
#[derive(Component, Clone, Copy, Debug)]
pub struct EditorButton {
    field: Entity,
    reveal: bool,
}

fn button(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: String,
    field: Entity,
    icon: Icon,
    reveal: bool,
) -> Entity {
    let hit = theme.metrics().hit;
    let b = commands
        .spawn((
            Node {
                width: Val::Px(hit),
                height: Val::Px(hit),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.0,
                margin: UiRect::left(Val::Auto),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            EditorButton { field, reveal },
            tid(id),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Text::new(icon.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(b),
    ));
    b
}

fn thumb_box(commands: &mut Commands, theme: &PrismTheme, parent: Entity, w: f32) -> Entity {
    commands
        .spawn((
            Node {
                width: Val::Px(w),
                height: Val::Px(theme.metrics().field - 2.0),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS)),
                border: UiRect::all(Val::Px(1.0)),
                overflow: Overflow::clip(),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            BorderColor::all(Color::NONE),
            inert(),
            ChildOf(parent),
        ))
        .id()
}

fn caption(commands: &mut Commands, theme: &PrismTheme, parent: Entity, text: &str) {
    commands.spawn((
        Text::new(text),
        theme.text(TextRole::Caption),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(parent),
    ));
}

/// A curve field: a thumbnail of the polyline through `points` (x and y in 0 to 1), `3 keys`, and
/// the expand button.
pub fn spawn_curve_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    points: &[Vec2],
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let root = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            KitField,
            tid(id.clone()),
            ChildOf(parent),
            Name::new("curve field"),
        ))
        .id();
    let t = thumb_box(commands, theme, root, THUMB.x);
    let h = theme.metrics().field - 4.0;
    let pt = |p: Vec2| Vec2::new(p.x * (THUMB.x - 4.0) + 2.0, (1.0 - p.y) * (h - 4.0) + 2.0);
    for w in points.windows(2) {
        let (a, b) = (pt(w[0]), pt(w[1]));
        let d = b - a;
        let len = d.length();
        let mid = (a + b) * 0.5;
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(mid.x - len / 2.0),
                top: Val::Px(mid.y - 0.7),
                width: Val::Px(len),
                height: Val::Px(1.4),
                ..default()
            },
            UiTransform::from_rotation(Rot2::radians(d.y.atan2(d.x))),
            BackgroundColor(theme.color(token::ACCENT_COMPUTE_STRONG)),
            inert(),
            ChildOf(t),
        ));
    }
    for p in points {
        let p = pt(*p);
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(p.x - 2.4),
                top: Val::Px(p.y - 2.4),
                width: Val::Px(4.8),
                height: Val::Px(4.8),
                border_radius: BorderRadius::all(Val::Px(2.4)),
                ..default()
            },
            BackgroundColor(theme.color(token::TEXT_PRIMARY)),
            inert(),
            ChildOf(t),
        ));
    }
    caption(commands, theme, root, &format!("{} keys", points.len()));
    button(
        commands,
        theme,
        root,
        format!("{id}.open"),
        root,
        Icon::Maximize,
        false,
    );
    root
}

/// A gradient field: a thumbnail of the stops (`(position 0 to 1, color)`), `4 stops`, and the
/// expand button.
pub fn spawn_gradient_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    stops: &[(f32, Color)],
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let root = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            KitField,
            tid(id.clone()),
            ChildOf(parent),
            Name::new("gradient field"),
        ))
        .id();
    let t = thumb_box(commands, theme, root, THUMB.x);
    commands
        .entity(t)
        .try_insert(BackgroundGradient(vec![Gradient::Linear(LinearGradient {
            angle: std::f32::consts::FRAC_PI_2,
            stops: stops
                .iter()
                .map(|(p, c)| ColorStop::new(*c, Val::Percent(p * 100.0)))
                .collect(),
            color_space: InterpolationColorSpace::Srgba,
        })]));
    caption(commands, theme, root, &format!("{} stops", stops.len()));
    button(
        commands,
        theme,
        root,
        format!("{id}.open"),
        root,
        Icon::Maximize,
        false,
    );
    root
}

/// An asset field: a thumbnail (`thumb` is a pair of colors until the texture's own tile is
/// drawn), the path in a field, and the *Reveal* button.
pub fn spawn_asset_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    path: &str,
    thumb: (Color, Color),
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let m = theme.metrics();
    let root = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                ..default()
            },
            KitField,
            tid(id.clone()),
            ChildOf(parent),
            Name::new("asset field"),
        ))
        .id();
    let t = thumb_box(commands, theme, root, m.field - 2.0);
    commands
        .entity(t)
        .try_insert(BackgroundGradient(vec![Gradient::Linear(LinearGradient {
            angle: std::f32::consts::FRAC_PI_4 * 3.0,
            stops: vec![
                ColorStop::new(thumb.0, Val::Percent(0.0)),
                ColorStop::new(thumb.1, Val::Percent(100.0)),
            ],
            color_space: InterpolationColorSpace::Srgba,
        })]));
    commands
        .entity(t)
        .try_insert(BorderColor::all(theme.color(token::BORDER_DEFAULT)));
    let field = commands
        .spawn((
            Node {
                height: Val::Px(m.field),
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Center,
                padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            inert(),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        Text::new(path),
        theme.text(TextRole::MonoSmall),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(field),
    ));
    button(
        commands,
        theme,
        root,
        format!("{id}.reveal"),
        root,
        Icon::Folder,
        true,
    );
    root
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    buttons: Query<&EditorButton>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(b) = buttons.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    fire(&mut commands, b);
}

fn fire(commands: &mut Commands, b: &EditorButton) {
    if b.reveal {
        commands.trigger(RevealRequested { entity: b.field });
    } else {
        commands.trigger(OpenEditor { entity: b.field });
    }
}

pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    buttons: Query<&EditorButton>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(b) = buttons.get(hop) else {
        return;
    };
    if ev.input.state == ButtonState::Pressed
        && ev.original_event_target() == hop
        && matches!(ev.input.logical_key, Key::Enter | Key::Space)
    {
        ev.propagate(false);
        fire(&mut commands, b);
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    mut buttons: Query<(&Hovered, &mut BackgroundColor), With<EditorButton>>,
) {
    for (h, mut bg) in &mut buttons {
        let want = if h.get() {
            theme.color(token::SURFACE_HIGH)
        } else {
            Color::NONE
        };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}
