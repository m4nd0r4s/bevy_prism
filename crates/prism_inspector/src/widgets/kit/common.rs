//! What the kit's widgets share: the stable ids, the shared events, the keyboard modifiers, the
//! clipboard, and the small style helpers that every primitive reads from the theme.

use std::borrow::Cow;

use bevy::clipboard::Clipboard;
use bevy::feathers::focus::FocusIndicator;
use bevy::input::ButtonInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;

use crate::theme::{PrismTheme, radius};

/// A field's corner radius: the mockup draws fields at 4 px (`r.sm` is 3 px for chips).
pub const FIELD_RADIUS: f32 = radius::SM + 1.0;

/// The width of a field's left accent bar (a modified row, a vector axis tick).
pub const BAR_W: f32 = 2.0;

/// A stable id for tests and the palette (`TestId`, behind the `testing` feature): the bundle is
/// empty in a build without it, so an interactive widget carries its id at no cost.
pub fn tid(id: impl Into<Cow<'static, str>>) -> impl Bundle {
    #[cfg(any(test, feature = "testing"))]
    {
        crate::testing::TestId::new(id)
    }
    #[cfg(not(any(test, feature = "testing")))]
    {
        let _ = id;
    }
}

/// `"{id}.{part}"`: the id of a part of a widget.
pub fn part(id: &str, part: &str) -> String {
    format!("{id}.{part}")
}

/// The bundle of an interactive widget root: keyboard focus (`Tab`), the focus ring on keyboard
/// focus (`FocusIndicator`: 2 px violet, 2 px offset, never after a mouse click) and the hover
/// flag the style systems read.
pub fn focusable() -> impl Bundle {
    (
        TabIndex(0),
        FocusIndicator,
        bevy::picking::hover::Hovered::default(),
    )
}

/// A value differs from its default (a `PropertyRow` shows its bar and reset arrow).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Modified;

/// The reason the last edit of a field was refused, shown under the field (§6.3).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct FieldError(pub String);

/// "Reset to default" for a field: every kit field observes it, sets its default and emits its
/// change. `Backspace` over a hovered field, the reset arrow and the field menu send it.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct ResetValue {
    /// The field.
    #[event_target]
    pub entity: Entity,
}

/// The modifier keys the contract of §6.4 reads (`Shift` fine, `Ctrl/Cmd` snap or command, `Alt`
/// coarse).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    /// `Shift`.
    pub shift: bool,
    /// `Ctrl` or `Cmd`.
    pub command: bool,
    /// `Alt` (Option).
    pub alt: bool,
}

impl Mods {
    /// The modifiers held now.
    pub fn read(keys: &ButtonInput<KeyCode>) -> Self {
        Self {
            shift: keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            command: keys.any_pressed([
                KeyCode::ControlLeft,
                KeyCode::ControlRight,
                KeyCode::SuperLeft,
                KeyCode::SuperRight,
            ]),
            alt: keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]),
        }
    }

    /// `Shift` is x0.1, `Alt` is x10, both is x1 (they cancel).
    pub fn step_scale(self) -> f32 {
        match (self.shift, self.alt) {
            (true, false) => 0.1,
            (false, true) => 10.0,
            _ => 1.0,
        }
    }
}

/// The copy and paste of values (`Cmd+C`, `Cmd+V` over a field). The OS clipboard by default; a
/// test turns `system` off so that it never touches the clipboard of the machine it runs on.
#[derive(Resource, Clone, Debug)]
pub struct KitClipboard {
    /// Read and write `bevy_clipboard::Clipboard`; off: only the in-process buffer.
    pub system: bool,
    /// The last text copied by a field.
    pub buffer: String,
}

impl Default for KitClipboard {
    fn default() -> Self {
        Self {
            system: true,
            buffer: String::new(),
        }
    }
}

impl KitClipboard {
    /// Copies `text`.
    pub fn copy(&mut self, text: &str, system: Option<&mut Clipboard>) {
        self.buffer = text.to_string();
        if self.system
            && let Some(c) = system
        {
            let _ = c.set_text(text.to_string());
        }
    }

    /// The text to paste: the OS clipboard if it has text, else the in-process buffer.
    pub fn paste(&self, system: Option<&mut Clipboard>) -> Option<String> {
        if self.system
            && let Some(c) = system
            && let Some(Ok(text)) = c.fetch_text().poll_result()
            && !text.is_empty()
        {
            return Some(text);
        }
        (!self.buffer.is_empty()).then(|| self.buffer.clone())
    }
}

/// A node that only draws: it never takes the pointer, so the control under it does.
pub fn inert() -> Pickable {
    Pickable::IGNORE
}

/// A style value written only when it differs, so an idle widget does not flag its components as
/// changed every frame.
pub fn set<T: PartialEq>(slot: &mut T, value: T) {
    if *slot != value {
        *slot = value;
    }
}

/// The accent color of a pillar.
pub fn accent(theme: &PrismTheme, pillar: crate::theme::Pillar) -> Color {
    theme.color(pillar.accent())
}

/// Forces the look of a state on a field, for the gallery and the docs (a still picture of
/// "hover" and "scrubbing" needs a pointer that is not there).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Drawn as hovered.
    Hover,
    /// Drawn as scrubbing, with the readout above it.
    Scrub,
    /// Drawn as having the keyboard focus (a search field: the accent border).
    Focus,
    /// Drawn as being edited (`2*pi` and a caret): a field has one real edit at a time, a picture
    /// of three densities needs three.
    Edit,
    /// Drawn as holding an invalid text (`xg`); give the field a [`FieldError`] too.
    Invalid,
}
