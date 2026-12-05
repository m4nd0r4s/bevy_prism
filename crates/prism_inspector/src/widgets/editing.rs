//! What the curve and gradient editors share: an undo/redo history, a clipboard, the keyboard
//! modifiers and the look of a hovered handle.
//!
//! The history is **per editor** (it lives on the editor component and goes with it when the panel
//! rebuilds its controls), not an inspector-wide stack: the Materials panel has no undo to share
//! one with. A gesture is one entry: a drag, or a number typed and confirmed, is a single undo
//! step however many `is_final == false` changes it sent. A change that arrives from outside
//! (the model changed under the widget) is not recorded.
//!
//! The clipboard ([`EditorClipboard`]) is a resource: copying a curve in one field and pasting it in
//! another works across editors, panels and rebuilds. It holds one curve and one gradient.

use bevy::color::Mix;
use bevy::input::ButtonInput;
use bevy::prelude::*;
use prism_particles::{ParticleCurve, ParticleGradient};

pub use prism_inspector_core::history::{HISTORY_LIMIT, History};

/// How far toward white a hovered handle's fill is lightened.
pub const HOVER_TINT: f32 = 0.35;

/// The last curve and gradient copied from an editor (Ctrl or Cmd + C, or the "Copy" button).
#[derive(Resource, Default, Clone, Debug)]
pub struct EditorClipboard {
    /// A copied curve.
    pub curve: Option<ParticleCurve<f32>>,
    /// A copied gradient.
    pub gradient: Option<ParticleGradient>,
}

/// Is Shift held?
pub fn shift_down(keys: &Option<Res<ButtonInput<KeyCode>>>) -> bool {
    keys.as_ref()
        .is_some_and(|k| k.pressed(KeyCode::ShiftLeft) || k.pressed(KeyCode::ShiftRight))
}

/// Is the command modifier held (Ctrl, or Cmd on macOS)?
pub fn command_down(keys: &Option<Res<ButtonInput<KeyCode>>>) -> bool {
    keys.as_ref().is_some_and(|k| {
        k.pressed(KeyCode::ControlLeft)
            || k.pressed(KeyCode::ControlRight)
            || k.pressed(KeyCode::SuperLeft)
            || k.pressed(KeyCode::SuperRight)
    })
}

/// What a shortcut with the command modifier asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Ctrl/Cmd + Z.
    Undo,
    /// Ctrl/Cmd + Shift + Z, or Ctrl/Cmd + Y.
    Redo,
    /// Ctrl/Cmd + C.
    Copy,
    /// Ctrl/Cmd + V.
    Paste,
}

/// The shortcut of `key` with the modifiers `command` and `shift`, if it is one.
pub fn shortcut(key: KeyCode, command: bool, shift: bool) -> Option<Shortcut> {
    if !command {
        return None;
    }
    match key {
        KeyCode::KeyZ if shift => Some(Shortcut::Redo),
        KeyCode::KeyZ => Some(Shortcut::Undo),
        KeyCode::KeyY => Some(Shortcut::Redo),
        KeyCode::KeyC => Some(Shortcut::Copy),
        KeyCode::KeyV => Some(Shortcut::Paste),
        _ => None,
    }
}

/// A handle's fill, lightened while the pointer is over it.
pub fn hover_tint(base: Color, hovered: bool) -> Color {
    if hovered {
        Color::from(base.to_linear().mix(&LinearRgba::WHITE, HOVER_TINT))
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_need_the_command_key() {
        assert_eq!(shortcut(KeyCode::KeyZ, true, false), Some(Shortcut::Undo));
        assert_eq!(shortcut(KeyCode::KeyZ, true, true), Some(Shortcut::Redo));
        assert_eq!(shortcut(KeyCode::KeyY, true, false), Some(Shortcut::Redo));
        assert_eq!(shortcut(KeyCode::KeyC, true, false), Some(Shortcut::Copy));
        assert_eq!(shortcut(KeyCode::KeyV, true, false), Some(Shortcut::Paste));
        assert_eq!(shortcut(KeyCode::KeyZ, false, false), None);
    }
}
