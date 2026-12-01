//! `color_picker`: the inspector's color control (prism color picker).
//!
//! A row with a Feathers `FeathersColorInput` (a small swatch; clicking it opens the Feathers
//! picker popup: wheel or R/G or H/S plane, RGB/HSL sliders with numbers, alpha, hex field and
//! the recent colors; `Esc` or a click outside closes it), an always-visible **hex field** and a
//! **linear** button that unfolds four unbounded number inputs (R, G, B, A) for precise values and
//! HDR values above 1 (an emissive of `5.0`, say).
//!
//! # Color space
//!
//! Prism material params are **linear** ([`LinearRgba`]); a hex string and a swatch are
//! **sRGB**. This widget converts at the border and nowhere else:
//!
//! | Control | Space |
//! |---|---|
//! | the widget's value, [`ColorChange::value`], the four number inputs | linear |
//! | the swatch, the popup (wheel, planes, sliders, numbers) and the hex field | sRGB (gamma-encoded) |
//!
//! The conversions are [`linear_to_color`], [`color_to_linear`], [`to_hex`] and [`parse_hex`]
//! (exact sRGB transfer functions through `bevy_color`). The popup and the hex field cannot show
//! a value above 1: they clamp to the sRGB gamut, so edit HDR values in the linear row. Merely
//! opening the popup, or tabbing through the hex field, never rewrites a value.
//!
//! # Use
//!
//! [`spawn_color_picker`] builds the control; every edit triggers [`ColorChange`] on the root
//! (like [`VecChange`](super::VecChange)). To show a value that changed elsewhere, call
//! [`ColorPicker::sync`] each frame: it ignores the model for a few frames after a UI edit, so a
//! drag does not fight the round trip through the model.
//! [`ColorPopups::is_open`] says whether a picker popup is open (the Materials panel then
//! postpones rebuilding itself, which would close the popup).

use bevy::ecs::system::SystemParam;
use bevy::feathers::controls::{
    ColorInputValue, FeathersColorInput, FeathersMenuPopup, NumberInputValue,
};
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::{FocusLost, FocusedInput};
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui_widgets::{Activate, ValueChange};

use super::controls::{button, number, text_input};
use super::style::{InspectorFonts, TextStyle, column, row, text};

/// Frames the widget ignores [`ColorPicker::sync`] after a UI edit (the model needs a couple of
/// frames to apply a `SetParam`, and an older value must not overwrite a drag in progress).
const HOLD_FRAMES: u8 = 6;

/// Channel names of the linear row.
const CHANNELS: [&str; 4] = ["R", "G", "B", "A"];

/// Two linear values closer than this are the same value.
const EPS: f32 = 1e-6;

/// The control's root. Its `value` is linear.
#[derive(Component, Clone, Debug)]
pub struct ColorPicker {
    /// The color the control shows (linear, may be above 1).
    pub value: LinearRgba,
    input: Entity,
    hex: Entity,
    channels: [Entity; 4],
    toggle: Entity,
    hold: u8,
}

impl ColorPicker {
    /// The `FeathersColorInput` (swatch button and popup).
    pub fn input(&self) -> Entity {
        self.input
    }

    /// The hex text field (the entity with `EditableText`).
    pub fn hex_input(&self) -> Entity {
        self.hex
    }

    /// The "linear" button that folds and unfolds the number inputs.
    pub fn toggle(&self) -> Entity {
        self.toggle
    }

    /// The number input of linear channel `i` (0 = R .. 3 = A).
    pub fn channel(&self, i: usize) -> Entity {
        self.channels[i]
    }

    /// Shows `value` right away, even a moment after a UI edit (for a host that switches the
    /// color the control edits, like the gradient editor's selected stop). `root` is the entity
    /// this component is on.
    pub fn set(&mut self, commands: &mut Commands, root: Entity, value: LinearRgba) {
        self.hold = 0;
        if !same(self.value, value) {
            self.value = value;
            commands.entity(root).insert(Refresh::ALL);
        }
    }

    /// Shows `value` (what the model holds) unless the user edited the control a moment ago.
    /// `root` is the entity this component is on. Call it every frame.
    pub fn sync(&mut self, commands: &mut Commands, root: Entity, value: LinearRgba) {
        if self.hold > 0 {
            self.hold -= 1;
            return;
        }
        if !same(self.value, value) {
            self.value = value;
            commands.entity(root).insert(Refresh::ALL);
        }
    }
}

/// The entities [`spawn_color_picker`] made.
#[derive(Clone, Copy, Debug)]
pub struct ColorPickerIds {
    /// The root (it has [`ColorPicker`]); [`ColorChange`] is triggered on it.
    pub root: Entity,
    /// The `FeathersColorInput`.
    pub input: Entity,
    /// The hex field.
    pub hex: Entity,
    /// The linear R, G, B, A number inputs.
    pub channels: [Entity; 4],
}

/// Triggered on the root when the user edits the color.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct ColorChange {
    /// The root.
    pub entity: Entity,
    /// The new color, **linear**.
    pub value: LinearRgba,
    /// The interaction ended (like `ValueChange::is_final`).
    pub is_final: bool,
}

/// Whether a color picker popup is open.
#[derive(SystemParam)]
pub struct ColorPopups<'w, 's> {
    popups: Query<'w, 's, &'static ChildOf, With<FeathersMenuPopup>>,
    inputs: Query<'w, 's, (), With<ColorInputValue>>,
}

impl ColorPopups<'_, '_> {
    /// A `FeathersColorInput`'s popup exists (a drop-down's popup does not count).
    pub fn is_open(&self) -> bool {
        self.popups.iter().any(|c| self.inputs.contains(c.parent()))
    }
}

/// Which controls to update from [`ColorPicker::value`] (the one that made the edit already
/// shows it).
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Refresh {
    popup: bool,
    hex: bool,
    channels: bool,
}

impl Refresh {
    const ALL: Self = Self {
        popup: true,
        hex: true,
        channels: true,
    };
    const NOT_POPUP: Self = Self {
        popup: false,
        ..Self::ALL
    };
    const NOT_CHANNELS: Self = Self {
        channels: false,
        ..Self::ALL
    };
    /// Only rewrite the hex text (to its canonical form, or back after a bad input).
    const HEX_ONLY: Self = Self {
        popup: false,
        hex: true,
        channels: false,
    };
}

/// A control of a picker (the swatch/popup, the hex field), pointing at the root.
#[derive(Component, Clone, Copy, Debug)]
struct PickerPart(Entity);

/// A linear channel number input.
#[derive(Component, Clone, Copy, Debug)]
struct PickerChannel {
    root: Entity,
    index: usize,
}

// ---------------------------------------------------------------------------------------------
// Color space (pure)
// ---------------------------------------------------------------------------------------------

/// A linear color as a Bevy `Color` (what the swatch and the popup take; they convert to sRGB to
/// draw and edit it).
pub fn linear_to_color(c: LinearRgba) -> Color {
    Color::LinearRgba(c)
}

/// Any `Color` (the popup answers in sRGB or HSL) as linear, with the exact sRGB transfer function.
pub fn color_to_linear(c: Color) -> LinearRgba {
    c.into()
}

/// The sRGB hex of a linear color: `#RRGGBB`, or `#RRGGBBAA` when the alpha is not 1. Channels
/// above 1 (HDR) clamp to 1, and negative ones to 0.
pub fn to_hex(c: LinearRgba) -> String {
    let s = Srgba::from(c);
    let [r, g, b, a] = [s.red, s.green, s.blue, s.alpha].map(to_u8);
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

fn to_u8(x: f32) -> u8 {
    (x.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Parses an sRGB hex (`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, with or without `#`, any case)
/// into a linear color. A hex without alpha gets `alpha`.
pub fn parse_hex(s: &str, alpha: f32) -> Option<LinearRgba> {
    let t = s.trim().trim_start_matches('#');
    let srgb = Srgba::hex(t).ok()?;
    let mut linear = LinearRgba::from(srgb);
    if !matches!(t.len(), 4 | 8) {
        linear.alpha = alpha;
    }
    Some(linear)
}

/// A channel as the number input shows it (4 decimals: the field is narrow). The value the
/// widget holds is not rounded.
fn shown(v: f32) -> f32 {
    (v * 1e4).round() / 1e4
}

fn same(a: LinearRgba, b: LinearRgba) -> bool {
    a.to_f32_array()
        .iter()
        .zip(b.to_f32_array())
        .all(|(x, y)| (x - y).abs() <= EPS)
}

// ---------------------------------------------------------------------------------------------
// Spawn
// ---------------------------------------------------------------------------------------------

/// Spawns the control for `value` (linear) as a child of `parent`.
pub fn spawn_color_picker(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    value: LinearRgba,
) -> ColorPickerIds {
    let root = commands.spawn((column(2.0), ChildOf(parent))).id();
    let head = commands.spawn((row(6.0), ChildOf(root))).id();

    let input = commands
        .spawn_scene(bsn! { @FeathersColorInput })
        .insert((
            ChildOf(head),
            ColorInputValue(linear_to_color(value)),
            PickerPart(root),
        ))
        .observe(on_popup_change)
        .id();

    let holder = commands
        .spawn((
            Node {
                width: Val::Px(92.0),
                ..default()
            },
            ChildOf(head),
        ))
        .id();
    let hex = text_input(commands, holder, &to_hex(value));
    commands
        .entity(hex)
        .insert(PickerPart(root))
        .observe(on_hex_key)
        .observe(on_hex_blur);

    // The linear row (folded): unbounded numbers for precise and HDR values.
    let linear = commands
        .spawn((
            Node {
                display: Display::None,
                ..column(2.0)
            },
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        text(fonts, "linear RGBA, above 1 = HDR", TextStyle::MonoDim),
        ChildOf(linear),
    ));
    let numbers = commands.spawn((row(4.0), ChildOf(linear))).id();
    let mut channels = [Entity::PLACEHOLDER; 4];
    for (i, name) in CHANNELS.iter().enumerate() {
        let cell = commands
            .spawn((
                Node {
                    flex_grow: 1.0,
                    ..row(2.0)
                },
                ChildOf(numbers),
            ))
            .id();
        commands.spawn((text(fonts, *name, TextStyle::MonoDim), ChildOf(cell)));
        channels[i] = number(commands, cell, shown(value.to_f32_array()[i]))
            .insert(PickerChannel { root, index: i })
            .observe(on_channel)
            .id();
    }
    let toggle = button(commands, head, "linear", false)
        .observe(move |_: On<Activate>, mut nodes: Query<&mut Node>| {
            if let Ok(mut n) = nodes.get_mut(linear) {
                n.display = if n.display == Display::None {
                    Display::Flex
                } else {
                    Display::None
                };
            }
        })
        .id();

    commands.entity(root).insert(ColorPicker {
        value,
        input,
        hex,
        channels,
        toggle,
        hold: 0,
    });
    ColorPickerIds {
        root,
        input,
        hex,
        channels,
    }
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

/// Records an edit: sets the value, refreshes the other controls and announces it.
fn edit(
    commands: &mut Commands,
    root: Entity,
    picker: &mut ColorPicker,
    value: LinearRgba,
    is_final: bool,
    refresh: Refresh,
) {
    picker.value = value;
    picker.hold = HOLD_FRAMES;
    commands.entity(root).insert(refresh);
    commands.trigger(ColorChange {
        entity: root,
        value,
        is_final,
    });
}

/// The popup (or the swatch grid in it) chose a color (sRGB or HSL, converted here to linear).
fn on_popup_change(
    ev: On<ValueChange<Color>>,
    parts: Query<&PickerPart>,
    mut pickers: Query<&mut ColorPicker>,
    mut commands: Commands,
) {
    let Ok(PickerPart(root)) = parts.get(ev.source) else {
        return;
    };
    let Ok(mut picker) = pickers.get_mut(*root) else {
        return;
    };
    // Feathers expects the input to keep its own value (`color_input_self_update`).
    commands.entity(ev.source).insert(ColorInputValue(ev.value));
    let value = color_to_linear(ev.value);
    edit(
        &mut commands,
        *root,
        &mut picker,
        value,
        ev.is_final,
        Refresh::NOT_POPUP,
    );
}

fn on_hex_key(
    ev: On<FocusedInput<KeyboardInput>>,
    parts: Query<&PickerPart>,
    pickers: Query<&mut ColorPicker>,
    texts: Query<&EditableText>,
    commands: Commands,
) {
    if ev.input.key_code == KeyCode::Enter && ev.input.state == ButtonState::Pressed {
        commit_hex(ev.event_target(), &parts, pickers, &texts, commands);
    }
}

fn on_hex_blur(
    ev: On<FocusLost>,
    parts: Query<&PickerPart>,
    pickers: Query<&mut ColorPicker>,
    texts: Query<&EditableText>,
    commands: Commands,
) {
    commit_hex(ev.event_target(), &parts, pickers, &texts, commands);
}

/// Applies what is typed in the hex field. A bad hex goes back to the current color's; a hex that
/// names the color already shown changes nothing (an HDR value is never clamped by looking at it).
fn commit_hex(
    field: Entity,
    parts: &Query<&PickerPart>,
    mut pickers: Query<&mut ColorPicker>,
    texts: &Query<&EditableText>,
    mut commands: Commands,
) {
    let (Ok(PickerPart(root)), Ok(typed)) = (parts.get(field), texts.get(field)) else {
        return;
    };
    let Ok(mut picker) = pickers.get_mut(*root) else {
        return;
    };
    let typed = typed.value().to_string();
    match parse_hex(&typed, picker.value.alpha) {
        Some(v) if to_hex(v) != to_hex(picker.value) => {
            edit(&mut commands, *root, &mut picker, v, true, Refresh::ALL);
        }
        _ => {
            commands.entity(*root).insert(Refresh::HEX_ONLY);
        }
    }
}

/// A linear channel number changed.
fn on_channel(
    ev: On<ValueChange<f32>>,
    channels: Query<&PickerChannel>,
    mut pickers: Query<&mut ColorPicker>,
    mut commands: Commands,
) {
    let Ok(c) = channels.get(ev.source) else {
        return;
    };
    let Ok(mut picker) = pickers.get_mut(c.root) else {
        return;
    };
    let mut a = picker.value.to_f32_array();
    // No negative light; alpha is a fraction.
    a[c.index] = if c.index == 3 {
        ev.value.clamp(0.0, 1.0)
    } else {
        ev.value.max(0.0)
    };
    let value = LinearRgba::from_f32_array(a);
    edit(
        &mut commands,
        c.root,
        &mut picker,
        value,
        ev.is_final,
        Refresh::NOT_CHANNELS,
    );
}

/// Shows [`ColorPicker::value`] in the controls a [`Refresh`] names.
pub(crate) fn refresh(
    mut commands: Commands,
    pickers: Query<(Entity, &ColorPicker, &Refresh)>,
    mut texts: Query<&mut EditableText>,
) {
    for (root, p, r) in &pickers {
        commands.entity(root).remove::<Refresh>();
        if r.popup {
            commands
                .entity(p.input)
                .insert(ColorInputValue(linear_to_color(p.value)));
        }
        if r.hex
            && let Ok(mut t) = texts.get_mut(p.hex)
        {
            let hex = to_hex(p.value);
            if t.value().to_string() != hex {
                t.queue_edit(TextEdit::SelectAll);
                t.queue_edit(TextEdit::Insert(hex.into()));
            }
        }
        if r.channels {
            for (i, v) in p.value.to_f32_array().into_iter().enumerate() {
                commands
                    .entity(p.channels[i])
                    .insert(NumberInputValue::F32(shown(v)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: LinearRgba, b: LinearRgba, eps: f32) -> bool {
        a.to_f32_array()
            .iter()
            .zip(b.to_f32_array())
            .all(|(x, y)| (x - y).abs() <= eps)
    }

    #[test]
    fn hex_formats_srgb_and_alpha_only_when_needed() {
        assert_eq!(to_hex(LinearRgba::WHITE), "#FFFFFF");
        assert_eq!(to_hex(LinearRgba::BLACK), "#000000");
        // sRGB 0x80 = 0.5019.. is linear 0.2158..: the hex is the gamma-encoded value.
        assert_eq!(to_hex(LinearRgba::new(0.2158605, 0.0, 0.0, 1.0)), "#800000");
        assert_eq!(
            to_hex(LinearRgba::new(0.0, 1.0, 0.0, 0.5)),
            "#00FF0080",
            "alpha is linear: 0.5 stays 0x80"
        );
        // HDR clamps, negatives clamp.
        assert_eq!(to_hex(LinearRgba::new(5.0, -1.0, 0.0, 1.0)), "#FF0000");
    }

    #[test]
    fn hex_parses_every_form_to_linear() {
        for s in ["#FF8000", "ff8000", " #ff8000 "] {
            let c = parse_hex(s, 0.25).unwrap_or_else(|| panic!("{s}"));
            assert!((c.red - 1.0).abs() < 1e-6, "{s}");
            assert!(c.green > 0.2 && c.green < 0.23, "{s}: {c:?}"); // 0x80 -> 0.2158
            assert_eq!(c.blue, 0.0, "{s}");
            assert_eq!(
                c.alpha, 0.25,
                "{s}: no alpha in the hex keeps the given one"
            );
        }
        // `#F80` is `#FF8800` (each digit doubled).
        assert_eq!(to_hex(parse_hex("#F80", 1.0).unwrap()), "#FF8800");
        let c = parse_hex("#FF000080", 1.0).unwrap();
        assert!(
            (c.alpha - 128.0 / 255.0).abs() < 1e-6,
            "alpha digits win: {c:?}"
        );
        let c = parse_hex("#F008", 1.0).unwrap();
        assert!((c.alpha - 136.0 / 255.0).abs() < 1e-6, "#RGBA: {c:?}");
    }

    #[test]
    fn hex_rejects_garbage() {
        for s in ["", "#", "#12", "#12345", "#GG0000", "red", "#1234567"] {
            assert!(parse_hex(s, 1.0).is_none(), "{s:?}");
        }
    }

    #[test]
    fn hex_round_trips_every_8_bit_value() {
        for v in 0..=255u32 {
            let s = format!("#{v:02X}{:02X}{:02X}", 255 - v, v / 2);
            let c = parse_hex(&s, 1.0).unwrap();
            assert_eq!(to_hex(c), s);
        }
        let s = "#10203080";
        assert_eq!(to_hex(parse_hex(s, 1.0).unwrap()), s);
    }

    #[test]
    fn srgb_linear_round_trip() {
        for c in [
            LinearRgba::new(0.0, 0.0, 0.0, 1.0),
            LinearRgba::new(0.001, 0.2, 0.9, 0.3),
            LinearRgba::new(0.95, 0.05, 0.05, 1.0),
            // HDR survives the Color round trip, only the hex clamps.
            LinearRgba::new(4.0, 2.5, 0.5, 1.0),
        ] {
            let srgb = Srgba::from(c);
            let back = color_to_linear(Color::Srgba(srgb));
            assert!(close(c, back, 1e-4 * c.red.max(1.0)), "{c:?} -> {back:?}");
            let via_color = color_to_linear(linear_to_color(c));
            assert!(close(c, via_color, 0.0), "{c:?}");
        }
        // The transfer function itself: linear 0.5 is sRGB 0.735..
        let s = Srgba::from(LinearRgba::new(0.5, 0.5, 0.5, 1.0));
        assert!((s.red - 0.7353569).abs() < 1e-5, "{}", s.red);
    }

    #[test]
    fn popup_colors_in_hsl_convert_to_linear() {
        // The popup answers in HSL: pure red, 50% lightness, is linear (1, 0, 0).
        let red = color_to_linear(Color::Hsla(Hsla::new(0.0, 1.0, 0.5, 1.0)));
        assert!(
            close(red, LinearRgba::new(1.0, 0.0, 0.0, 1.0), 1e-5),
            "{red:?}"
        );
        // Mid gray (HSL l = 0.5) is sRGB 0.5, not linear 0.5.
        let gray = color_to_linear(Color::Hsla(Hsla::new(0.0, 0.0, 0.5, 1.0)));
        assert!((gray.red - 0.21404114).abs() < 1e-5, "{gray:?}");
        // Back: HSL of a linear color round-trips through the same conversions.
        let c = LinearRgba::new(0.4, 0.1, 0.7, 0.6);
        let hsl = Hsla::from(Srgba::from(c));
        let back = color_to_linear(Color::Hsla(hsl));
        assert!(close(c, back, 1e-4), "{c:?} -> {hsl:?} -> {back:?}");
    }

    #[test]
    fn hex_of_an_hdr_color_names_the_clamped_color() {
        // What `commit_hex` relies on: an HDR color and its clamped hex compare equal, so
        // focusing and leaving the field does not rewrite the HDR value.
        let hdr = LinearRgba::new(5.0, 0.5, 0.0, 1.0);
        let typed = to_hex(hdr);
        let v = parse_hex(&typed, hdr.alpha).unwrap();
        assert_eq!(to_hex(v), to_hex(hdr));
    }
}
