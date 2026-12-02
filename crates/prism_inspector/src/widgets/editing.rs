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

/// Most steps an editor remembers.
pub const HISTORY_LIMIT: usize = 100;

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

/// An undo and redo stack of whole values.
#[derive(Clone, Debug)]
pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    /// A gesture is in progress (a change with `is_final == false` was recorded and its final one
    /// has not come yet): further changes belong to the same step.
    editing: bool,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            editing: false,
        }
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// Records that `old` is being replaced by `new`. Call it for every user edit, before the
    /// value is replaced; it opens a step on the first change of a gesture and keeps it open until
    /// the final one.
    pub fn record(&mut self, old: &T, new: &T, is_final: bool) {
        if !self.editing && old != new {
            self.undo.push(old.clone());
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        self.editing = !is_final;
    }

    /// The value one step back, pushing `current` onto the redo stack.
    pub fn undo(&mut self, current: &T) -> Option<T> {
        let prev = self.undo.pop()?;
        self.redo.push(current.clone());
        self.editing = false;
        Some(prev)
    }

    /// The value one step forward, pushing `current` onto the undo stack.
    pub fn redo(&mut self, current: &T) -> Option<T> {
        let next = self.redo.pop()?;
        self.undo.push(current.clone());
        self.editing = false;
        Some(next)
    }

    /// Can [`undo`](Self::undo) do anything?
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Can [`redo`](Self::redo) do anything?
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Forgets everything (a new value was loaded into the widget).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.editing = false;
    }

    /// Steps back and forward.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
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
    fn a_gesture_is_one_step_and_undo_redo_walk_the_steps() {
        let mut h = History::<i32>::default();
        // A drag: three non-final changes and the final one.
        h.record(&0, &1, false);
        h.record(&1, &2, false);
        h.record(&2, &3, false);
        h.record(&3, &3, true);
        // A click: one final change.
        h.record(&3, &4, true);
        assert_eq!(h.depth(), (2, 0));
        assert_eq!(h.undo(&4), Some(3), "the click goes first");
        assert_eq!(h.undo(&3), Some(0), "then the whole drag");
        assert_eq!(h.undo(&0), None);
        assert_eq!(h.redo(&0), Some(3));
        assert_eq!(h.redo(&3), Some(4));
        assert_eq!(h.redo(&4), None);
        // A new edit forgets the redo steps.
        h.undo(&4);
        h.record(&3, &9, true);
        assert!(!h.can_redo());
        // No change, no step.
        let before = h.depth();
        h.record(&9, &9, true);
        assert_eq!(h.depth(), before);
    }

    #[test]
    fn the_history_is_bounded() {
        let mut h = History::<usize>::default();
        for i in 0..HISTORY_LIMIT + 20 {
            h.record(&i, &(i + 1), true);
        }
        assert_eq!(h.depth().0, HISTORY_LIMIT);
    }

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
