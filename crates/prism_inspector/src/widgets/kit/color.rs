//! `ColorField`: a swatch split into its opaque half and its alpha-over-checker half, the hex, a
//! **linear** toggle that shows the four numbers on a second line (HDR values above 1 live there),
//! an **eyedropper** and an `HDR` chip (§5.1). The popup is the Feathers `FeathersColorInput`
//! (wheel, planes, sliders, recents), so the swatch **is** a `FeathersColorInput`.
//!
//! The value is a [`LinearRgba`] (Prism's material colors are linear; the swatch, the popup and
//! the hex are sRGB: the conversions are those of [`color_picker`](crate::widgets::color_picker)).
//! A change reaches the host as [`ColorChange`] on the field, the message the older color picker
//! sends, so a panel moves over without changing its observer.
//!
//! | Gesture | Pointer | Keyboard |
//! |---|---|---|
//! | Pick | click the swatch: the popup | `Enter` on the focused swatch |
//! | Type the hex | click the hex: `#F6B26B`, `F6B26B`, `#F6B` (an HDR color opens the linear row) | `Enter` or `F2` on the focused hex |
//! | Linear numbers | the `linear` chip | `Space` on the focused chip |
//! | Copy a color onto another | drag the hex label onto another color field (the swatch opens the popup on press) | `Cmd+C`, then `Cmd+V` |
//! | Eyedropper | the pipette button: triggers [`EyedropperRequested`] (U10 samples the scene) | `Enter` |
//! | Reset, copy, paste | `Backspace` over it; `Cmd+C` and `Cmd+V` (a hex or `(r, g, b, a)` linear) | the same |

use std::borrow::Cow;

use bevy::feathers::controls::{ColorInputValue, FeathersColorInput};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusLost, FocusedInput, InputFocus};
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::{PointerClick, PointerDragDrop};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle, TextEdit};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{TextInput, ValueChange};
use bevy::window::SystemCursorIcon;

use super::chip::{ChipButton, ChipTone, spawn_chip, spawn_chip_button};
use super::common::{
    FIELD_RADIUS, FieldError, KitClipboard, Modified, ResetValue, focusable, inert, set, tid,
};
use super::keys::{CopyValue, KitField, PasteValue};
use super::number::{NumberField, NumberSpec, spawn_number_field};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::color_picker::{ColorChange, linear_to_color, parse_hex, to_hex};

/// A color that can be dragged onto a color field (the pixel inspector's swatch): dropping it on a
/// field sets the field to this color, as a drag from another field does.
#[derive(Component, Clone, Copy, Debug)]
pub struct ColorDragSource(pub LinearRgba);

/// Triggered on the field when the eyedropper button is pressed: U10 samples the scene pixel and
/// answers with a [`ColorChange`]-equivalent through [`ColorField::sync`].
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct EyedropperRequested {
    /// The field.
    #[event_target]
    pub entity: Entity,
}

/// A color field.
#[derive(Component, Clone, Debug)]
pub struct ColorField {
    /// The color shown (linear; a channel above 1 is HDR).
    pub value: LinearRgba,
    /// What reset restores.
    pub default: Option<LinearRgba>,
    /// The second line with the four linear numbers is open.
    pub linear: bool,
    swatch: Entity,
    hex: Entity,
    hdr: Entity,
    head: Entity,
    toggle: Entity,
    channels: Option<[Entity; 4]>,
    /// The text input of a hex edit.
    edit: Option<Entity>,
    original: LinearRgba,
}

impl ColorField {
    /// Shows `value` (what the model holds) unless the hex is being typed. Returns whether it
    /// changed.
    pub fn sync(&mut self, value: LinearRgba) -> bool {
        if self.edit.is_some() || same(self.value, value) {
            return false;
        }
        self.value = value;
        true
    }

    /// The swatch (`FeathersColorInput`).
    pub fn swatch(&self) -> Entity {
        self.swatch
    }

    /// The `linear` chip button that opens the four linear numbers.
    pub fn toggle(&self) -> Entity {
        self.toggle
    }

    /// The linear number of channel `i`, while the row is open.
    pub fn channel(&self, i: usize) -> Option<Entity> {
        self.channels.map(|c| c[i])
    }

    /// Whether any channel is above 1.
    pub fn is_hdr(&self) -> bool {
        let [r, g, b, _] = self.value.to_f32_array();
        r > 1.0 || g > 1.0 || b > 1.0
    }

    /// Whether the value differs from its default.
    pub fn is_modified(&self) -> bool {
        self.default.is_some_and(|d| !same(d, self.value))
    }
}

fn same(a: LinearRgba, b: LinearRgba) -> bool {
    a.to_f32_array()
        .iter()
        .zip(b.to_f32_array())
        .all(|(x, y)| (x - y).abs() <= 1e-6)
}

/// The swatch of a field.
#[derive(Component, Clone, Copy, Debug)]
pub struct ColorSwatchPart {
    field: Entity,
}

/// The swatch's Feathers parts have been resized.
#[derive(Component)]
pub struct SwatchFitted;

/// The hex text.
#[derive(Component, Clone, Copy, Debug)]
pub struct ColorHexPart {
    field: Entity,
}

/// The pipette button.
#[derive(Component, Clone, Copy, Debug)]
pub struct EyedropperPart {
    field: Entity,
}

/// A linear channel's number field.
#[derive(Component, Clone, Copy, Debug)]
pub struct ChannelPart {
    field: Entity,
    index: usize,
}

/// The text input of a hex edit.
#[derive(Component, Clone, Copy, Debug)]
pub struct HexEditText {
    field: Entity,
}

/// Spawns a color field under `parent`.
pub fn spawn_color_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    value: LinearRgba,
    default_value: Option<LinearRgba>,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let m = theme.metrics();
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                row_gap: Val::Px(4.0),
                ..default()
            },
            tid(id.clone()),
            ChildOf(parent),
            Name::new("color field"),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(2.0),
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let swatch = commands
        .spawn_scene(bsn! { @FeathersColorInput { @opaque_color_percentage: 50.0f32 } })
        .insert((
            ChildOf(head),
            ColorInputValue(linear_to_color(value)),
            ColorSwatchPart { field: root },
            tid(format!("{id}.swatch")),
        ))
        .id();
    let hex = commands
        .spawn((
            Node {
                height: Val::Px(m.hit),
                align_items: AlignItems::Center,
                flex_shrink: 0.0,
                min_width: Val::Px(72.0),
                ..default()
            },
            focusable(),
            EntityCursor::System(SystemCursorIcon::Text),
            ColorHexPart { field: root },
            tid(format!("{id}.hex")),
            ChildOf(head),
        ))
        .id();
    commands.spawn((
        Text::new(shown_hex(value)),
        theme.text(TextRole::MonoSmall),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(hex),
    ));
    let toggle = spawn_chip_button(
        commands,
        theme,
        head,
        format!("{id}.linear"),
        "linear",
        None,
        false,
    );
    let eye = commands
        .spawn((
            Node {
                width: Val::Px(m.hit),
                height: Val::Px(m.hit),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            EyedropperPart { field: root },
            tid(format!("{id}.eyedropper")),
            ChildOf(head),
        ))
        .id();
    commands.spawn((
        Text::new(Icon::Eyedropper.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(eye),
    ));
    // The HDR chip, shown only above 1.
    let hdr = spawn_chip(commands, theme, head, ">1", ChipTone::Warn, None);
    commands.entity(hdr).try_insert(Node {
        display: Display::None,
        height: Val::Px(18.0),
        align_items: AlignItems::Center,
        padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(9.0)),
        flex_shrink: 0.0,
        ..default()
    });
    commands.entity(root).try_insert((
        ColorField {
            value,
            default: default_value,
            linear: false,
            swatch,
            hex,
            hdr,
            head,
            toggle,
            channels: None,
            edit: None,
            original: value,
        },
        KitField,
    ));
    root
}

fn shown_hex(v: LinearRgba) -> String {
    let [r, g, b, _] = v.to_f32_array();
    let max = r.max(g).max(b);
    if max > 1.0 {
        format!("{max:.2} · HDR")
    } else {
        to_hex(v)
    }
}

fn announce(commands: &mut Commands, root: Entity, field: &ColorField, is_final: bool) {
    commands.trigger(ColorChange {
        entity: root,
        value: field.value,
        is_final,
    });
}

/// The popup (or its recents grid) chose a color: sRGB or HSL, converted to linear here.
pub(super) fn on_popup_change(
    ev: On<ValueChange<Color>>,
    parts: Query<&ColorSwatchPart>,
    mut fields: Query<&mut ColorField>,
    mut commands: Commands,
) {
    let Ok(part) = parts.get(ev.source) else {
        return;
    };
    let Ok(mut f) = fields.get_mut(part.field) else {
        return;
    };
    // Feathers expects the input to keep its own value (`color_input_self_update`).
    commands
        .entity(ev.source)
        .try_insert(ColorInputValue(ev.value));
    let value: LinearRgba = ev.value.into();
    if !same(f.value, value) || ev.is_final {
        f.value = value;
        announce(&mut commands, part.field, &f, ev.is_final);
    }
}

/// A linear channel number changed.
pub(super) fn on_channel_change(
    ev: On<ValueChange<f32>>,
    parts: Query<&ChannelPart>,
    mut fields: Query<&mut ColorField>,
    mut commands: Commands,
) {
    let Ok(part) = parts.get(ev.source) else {
        return;
    };
    let Ok(mut f) = fields.get_mut(part.field) else {
        return;
    };
    let mut a = f.value.to_f32_array();
    a[part.index] = ev.value;
    f.value = LinearRgba::from_f32_array(a);
    announce(&mut commands, part.field, &f, ev.is_final);
}

/// The `linear` chip toggled: the four numbers spawn or despawn (collapsed means not spawned).
pub(super) fn on_linear_toggle(
    ev: On<ValueChange<bool>>,
    chips: Query<&ChildOf, With<ChipButton>>,
    mut fields: Query<(Entity, &ColorField)>,
    mut commands: Commands,
) {
    let Ok(parent) = chips.get(ev.source) else {
        return;
    };
    // The chip is a child of the head row, which is a child of the field.
    let head = parent.parent();
    let Some((root, f)) = fields
        .iter_mut()
        .find(|(_, f)| f.head == head && f.toggle == ev.source)
    else {
        return;
    };
    let (open, f_value) = (ev.value, f.value);
    commands.queue(move |w: &mut World| set_linear(w, root, open, f_value));
}

fn set_linear(world: &mut World, root: Entity, open: bool, value: LinearRgba) {
    let Some(theme) = world.get_resource::<PrismTheme>().cloned() else {
        return;
    };
    let Some(f) = world.get::<ColorField>(root).cloned() else {
        return;
    };
    if open == f.channels.is_some() {
        return;
    }
    if !open {
        if let Some(chs) = f.channels {
            // The row is the first channel's parent.
            if let Some(row) = world.get::<ChildOf>(chs[0]).map(ChildOf::parent)
                && let Ok(e) = world.get_entity_mut(row)
            {
                e.despawn();
            }
        }
        if let Some(mut f) = world.get_mut::<ColorField>(root) {
            f.channels = None;
            f.linear = false;
        }
        return;
    }
    #[cfg(any(test, feature = "testing"))]
    let id = world
        .get::<crate::testing::TestId>(root)
        .map(|t| t.0.to_string())
        .unwrap_or_default();
    #[cfg(not(any(test, feature = "testing")))]
    let id = String::new();
    let mut channels = [Entity::PLACEHOLDER; 4];
    let mut queue = bevy::ecs::world::CommandQueue::default();
    {
        let mut commands = Commands::new(&mut queue, world);
        let row = commands
            .spawn((
                Node {
                    column_gap: Val::Px(3.0),
                    ..default()
                },
                ChildOf(root),
            ))
            .id();
        for (i, name) in ["r", "g", "b", "a"].iter().enumerate() {
            let spec = NumberSpec::new()
                .precision(2)
                .step(0.01)
                .pillar(Pillar::Materials);
            let e = spawn_number_field(
                &mut commands,
                &theme,
                row,
                format!("{id}.{name}"),
                spec,
                value.to_f32_array()[i],
            );
            commands.entity(e).try_insert(ChannelPart {
                field: root,
                index: i,
            });
            channels[i] = e;
        }
    }
    queue.apply(world);
    if let Some(mut f) = world.get_mut::<ColorField>(root) {
        f.channels = Some(channels);
        f.linear = true;
    }
}

// ---- hex ------------------------------------------------------------------------------------------

pub(super) fn on_hex_click(
    mut ev: On<PointerClick>,
    parts: Query<&ColorHexPart>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(p) = parts.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let field = p.field;
    commands.queue(move |w: &mut World| begin_hex_edit(w, field));
}

fn begin_hex_edit(world: &mut World, root: Entity) {
    let Some(theme) = world.get_resource::<PrismTheme>().cloned() else {
        return;
    };
    let Some(f) = world.get::<ColorField>(root).cloned() else {
        return;
    };
    if let Some(e) = f.edit {
        world
            .resource_mut::<InputFocus>()
            .set(e, FocusCause::Navigated);
        return;
    }
    // An HDR color cannot be typed as a hex: the linear numbers are the way.
    if f.is_hdr() {
        if let Some(mut chip) = world.get_mut::<ChipButton>(f.toggle) {
            chip.on = true;
        }
        set_linear(world, root, true, f.value);
        return;
    }
    let m = theme.metrics();
    let text = world
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                padding: UiRect::axes(Val::Px(6.0), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS)),
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG_EDIT)),
            BorderColor::all(theme.color(token::ACCENT_GRAPH)),
            TextInput,
            EditableText::new(to_hex(f.value)),
            TabIndex(0),
            theme.text(TextRole::MonoSmall),
            LineHeight::Px(m.hit - 2.0),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            TextCursorStyle {
                color: theme.color(token::ACCENT_GRAPH),
                selection_color: theme.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            HexEditText { field: root },
            ChildOf(f.hex),
        ))
        .id();
    #[cfg(any(test, feature = "testing"))]
    if let Some(id) = world.get::<crate::testing::TestId>(root).cloned() {
        world
            .entity_mut(text)
            .insert(crate::testing::TestId::new(format!("{}.hex.text", id.0)));
    }
    if let Some(mut e) = world.entity_mut(text).get_mut::<EditableText>() {
        e.queue_edit(TextEdit::SelectAll);
    }
    if let Some(mut f) = world.get_mut::<ColorField>(root) {
        f.edit = Some(text);
        f.original = f.value;
    }
    world.entity_mut(f.hex).insert(TabIndex(-1));
    world
        .resource_mut::<InputFocus>()
        .set(text, FocusCause::Navigated);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Finish {
    Commit,
    Cancel,
    Blur,
}

fn finish_hex_edit(world: &mut World, root: Entity, how: Finish) {
    let Some(f) = world.get::<ColorField>(root).cloned() else {
        return;
    };
    let Some(edit) = f.edit else {
        return;
    };
    let typed = world
        .get::<EditableText>(edit)
        .map(|t| t.value().to_string())
        .unwrap_or_default();
    if how != Finish::Cancel {
        match parse_hex(&typed, f.value.alpha) {
            Some(v) => {
                let changed = !same(v, f.original);
                if let Some(mut field) = world.get_mut::<ColorField>(root) {
                    field.value = v;
                }
                if changed {
                    world.trigger(ColorChange {
                        entity: root,
                        value: v,
                        is_final: true,
                    });
                }
            }
            None => {
                world.entity_mut(root).insert(FieldError(format!(
                    "\"{}\" isn't a color: use #RRGGBB, #RGB or #RRGGBBAA",
                    typed.trim()
                )));
                return;
            }
        }
    }
    if let Some(mut field) = world.get_mut::<ColorField>(root) {
        field.edit = None;
    }
    if how == Finish::Commit {
        world
            .resource_mut::<InputFocus>()
            .set(f.hex, FocusCause::Navigated);
    }
    world.entity_mut(root).remove::<FieldError>();
    world.entity_mut(f.hex).insert(TabIndex(0));
    if let Ok(e) = world.get_entity_mut(edit) {
        e.despawn();
    }
}

pub(super) fn on_hex_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    parts: Query<&ColorHexPart>,
    texts: Query<&HexEditText>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    // On the text of an edit's ancestor, the hex node.
    if let Ok(p) = parts.get(hop) {
        let field = p.field;
        let key = ev.input.logical_key.clone();
        if ev.original_event_target() == hop {
            if matches!(key, Key::Enter | Key::F2) {
                ev.propagate(false);
                commands.queue(move |w: &mut World| begin_hex_edit(w, field));
            }
            return;
        }
        match key {
            Key::Enter => {
                ev.propagate(false);
                commands.queue(move |w: &mut World| finish_hex_edit(w, field, Finish::Commit));
            }
            Key::Escape => {
                ev.propagate(false);
                commands.queue(move |w: &mut World| finish_hex_edit(w, field, Finish::Cancel));
            }
            _ => {}
        }
    }
    let _ = texts;
}

pub(super) fn on_hex_focus_lost(
    ev: On<FocusLost>,
    texts: Query<&HexEditText>,
    mut commands: Commands,
) {
    if let Ok(t) = texts.get(ev.entity) {
        let field = t.field;
        commands.queue(move |w: &mut World| finish_hex_edit(w, field, Finish::Blur));
    }
}

// ---- eyedropper, drag and drop, reset, copy, paste ---------------------------------------------------

pub(super) fn on_eyedropper_click(
    mut ev: On<PointerClick>,
    parts: Query<&EyedropperPart>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(p) = parts.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    commands.trigger(EyedropperRequested { entity: p.field });
}

pub(super) fn on_eyedropper_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    parts: Query<&EyedropperPart>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(p) = parts.get(hop) else {
        return;
    };
    if ev.input.state == ButtonState::Pressed
        && matches!(ev.input.logical_key, Key::Enter | Key::Space)
    {
        ev.propagate(false);
        commands.trigger(EyedropperRequested { entity: p.field });
    }
}

/// A color dragged from one field's swatch or hex label (or from the pixel inspector's swatch) and
/// dropped on another field copies it.
pub(super) fn on_drop(
    ev: On<PointerDragDrop>,
    parents: Query<&ChildOf>,
    mut fields: Query<(Entity, &mut ColorField)>,
    sources: Query<&ColorDragSource>,
    mut commands: Commands,
) {
    let up = |mut e: Entity, fields: &Query<(Entity, &mut ColorField)>| {
        loop {
            if fields.contains(e) {
                return Some(e);
            }
            e = parents.get(e).ok()?.parent();
        }
    };
    let Some(target) = up(ev.entity, &fields) else {
        return;
    };
    // A color source anywhere up the dragged entity's chain (the pixel card's swatch).
    let from_source = std::iter::once(ev.dropped)
        .chain(parents.iter_ancestors(ev.dropped))
        .find_map(|e| sources.get(e).ok())
        .map(|s| s.0);
    let value = match (from_source, up(ev.dropped, &fields)) {
        (Some(v), _) => Some(v),
        (None, Some(source)) if source != target => fields.get(source).map(|(_, f)| f.value).ok(),
        _ => None,
    };
    if let (Some(v), Ok((_, mut t))) = (value, fields.get_mut(target)) {
        t.value = v;
        announce(&mut commands, target, &t, true);
    }
}

pub(super) fn on_reset(
    ev: On<ResetValue>,
    mut fields: Query<&mut ColorField>,
    mut commands: Commands,
) {
    let Ok(mut f) = fields.get_mut(ev.entity) else {
        return;
    };
    if let Some(d) = f.default
        && !same(d, f.value)
    {
        f.value = d;
        announce(&mut commands, ev.entity, &f, true);
    }
}

pub(super) fn on_copy(
    ev: On<CopyValue>,
    fields: Query<&ColorField>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    if let Ok(f) = fields.get(ev.entity) {
        let text = if f.is_hdr() {
            let a = f.value.to_f32_array();
            format!("({:.4}, {:.4}, {:.4}, {:.4})", a[0], a[1], a[2], a[3])
        } else {
            to_hex(f.value)
        };
        clip.copy(&text, system.as_deref_mut());
    }
}

pub(super) fn on_paste(
    ev: On<PasteValue>,
    mut fields: Query<&mut ColorField>,
    clip: Res<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok(mut f) = fields.get_mut(ev.entity) else {
        return;
    };
    let Some(text) = clip.paste(system.as_deref_mut()) else {
        return;
    };
    let t = text.trim();
    let parsed = if t.starts_with('(') {
        super::vector::parse_tuple(t, 4).map(|(v, _)| LinearRgba::new(v.x, v.y, v.z, v.w))
    } else {
        parse_hex(t, f.value.alpha)
    };
    if let Some(v) = parsed
        && !same(v, f.value)
    {
        f.value = v;
        announce(&mut commands, ev.entity, &f, true);
    }
}

// ---- style ------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn style(
    theme: Res<PrismTheme>,
    fields: Query<(Entity, &ColorField, Has<Modified>, Option<&FieldError>)>,
    swatches: Query<&ColorInputValue>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut nodes: Query<&mut Node>,
    mut numbers: Query<&mut NumberField>,
    hexes: Query<(&Hovered, &Children), With<ColorHexPart>>,
    mut commands: Commands,
) {
    for (root, f, modified, error) in &fields {
        // The swatch follows the value (the popup keeps its own while open).
        if let Ok(current) = swatches.get(f.swatch) {
            let want = linear_to_color(f.value);
            if current.0 != want && f.edit.is_none() {
                commands.entity(f.swatch).try_insert(ColorInputValue(want));
            }
        }
        if let Ok((hovered, kids)) = hexes.get(f.hex) {
            for k in kids.iter() {
                if let Ok((mut t, mut c)) = texts.get_mut(k) {
                    let shown = shown_hex(f.value);
                    if t.0 != shown {
                        t.0 = shown;
                    }
                    let ink = if error.is_some() {
                        token::STATUS_ERROR
                    } else if hovered.get() {
                        token::TEXT_PRIMARY
                    } else {
                        token::TEXT_SECONDARY
                    };
                    set(&mut c.0, theme.color(ink));
                }
            }
        }
        if let Ok(mut n) = nodes.get_mut(f.hdr) {
            set(
                &mut n.display,
                if f.is_hdr() {
                    Display::Flex
                } else {
                    Display::None
                },
            );
        }
        if let Some(chs) = f.channels {
            for (i, e) in chs.iter().enumerate() {
                if let Ok(mut n) = numbers.get_mut(*e) {
                    n.sync(f.value.to_f32_array()[i]);
                }
            }
        }
        match (f.is_modified(), modified) {
            (true, false) => {
                commands.entity(root).try_insert(Modified);
            }
            (false, true) => {
                commands.entity(root).try_remove::<Modified>();
            }
            _ => {}
        }
    }
}

/// Makes the Feathers swatch fill the slot the kit gives it (44 x field height): Feathers draws
/// an 18 px swatch in a tool button.
#[allow(clippy::too_many_arguments)]
pub(super) fn fit_swatches(
    theme: Res<PrismTheme>,
    swatches: Query<Entity, (With<ColorSwatchPart>, Without<SwatchFitted>)>,
    children: Query<&Children>,
    mut nodes: Query<&mut Node>,
    marks: Query<(), With<bevy::feathers::controls::FeathersColorSwatch>>,
    images: Query<(), With<ImageNode>>,
    menu_buttons: Query<(), With<bevy::ui_widgets::MenuButton>>,
    mut commands: Commands,
) {
    let h = theme.metrics().field - 2.0;
    for root in &swatches {
        // The button: the first child; the swatch: inside it.
        let mut stack: Vec<Entity> = children.get(root).map(|c| c.to_vec()).unwrap_or_default();
        while let Some(e) = stack.pop() {
            // The swatch opens its popup on release, not on press (Feathers' menu buttons open on
            // press): a press that moves is a drag, and the swatch is a drag source (prism-az1.39).
            if menu_buttons.contains(e) {
                commands
                    .entity(e)
                    .try_remove::<bevy::ui_widgets::ActivateOnPress>();
            }
            // The tool button's own chevron: the swatch is the whole control.
            if images.contains(e)
                && let Ok(mut n) = nodes.get_mut(e)
            {
                n.display = Display::None;
            }
            if marks.contains(e) {
                if let Ok(mut n) = nodes.get_mut(e) {
                    n.width = Val::Px(44.0);
                    n.min_width = Val::Px(44.0);
                    n.height = Val::Px(h);
                    commands.entity(root).try_insert(SwatchFitted);
                }
                continue;
            }
            if let Ok(c) = children.get(e) {
                stack.extend(c.iter());
            }
        }
    }
    let _ = InteractionDisabled;
}
