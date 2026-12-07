//! An undo and redo stack of whole values (the curve and gradient editors' history, and the shader
//! graph editor's `History<Graph>`, session G5).
//!
//! The history is **per editor**: it lives with the value it protects and goes with it. A gesture
//! is one entry: a drag, or a number typed and confirmed, is a single undo step however many
//! `is_final == false` changes it sent. A change that arrives from outside (the model changed under
//! the widget) is not recorded.

/// Most steps an editor remembers.
pub const HISTORY_LIMIT: usize = 100;

/// An undo and redo stack of whole values.
#[derive(Clone, Debug)]
pub struct History<T> {
    undo: Vec<T>,
    redo: Vec<T>,
    /// The label of each step, in step with `undo` and `redo` (the History tab, session U5).
    undo_labels: Vec<String>,
    redo_labels: Vec<String>,
    /// A gesture is in progress (a change with `is_final == false` was recorded and its final one
    /// has not come yet): further changes belong to the same step.
    editing: bool,
    /// How many steps were ever recorded: it grows with every new step, also at the limit, where
    /// the depth stops moving (a toast that follows the history watches this one, prism-az1.71).
    recorded: u64,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            undo_labels: Vec::new(),
            redo_labels: Vec::new(),
            editing: false,
            recorded: 0,
        }
    }
}

impl<T: Clone + PartialEq> History<T> {
    /// Records that `old` is being replaced by `new`. Call it for every user edit, before the
    /// value is replaced; it opens a step on the first change of a gesture and keeps it open until
    /// the final one.
    pub fn record(&mut self, old: &T, new: &T, is_final: bool) {
        self.record_labeled(old, new, is_final, "Edit");
    }

    /// [`record`](Self::record) with the step's label (the label of the first change of a gesture
    /// is the step's).
    pub fn record_labeled(&mut self, old: &T, new: &T, is_final: bool, label: &str) {
        if !self.editing && old != new {
            self.recorded += 1;
            self.undo.push(old.clone());
            self.undo_labels.push(label.to_string());
            if self.undo.len() > HISTORY_LIMIT {
                self.undo.remove(0);
                self.undo_labels.remove(0);
            }
            self.redo.clear();
            self.redo_labels.clear();
        }
        self.editing = !is_final;
    }

    /// The labels of every step, oldest first, and how many are applied (the steps after that
    /// are the redo steps, the next redo first in line).
    pub fn labels(&self) -> (Vec<String>, usize) {
        let mut all = self.undo_labels.clone();
        all.extend(self.redo_labels.iter().rev().cloned());
        (all, self.undo_labels.len())
    }

    /// The value one step back, pushing `current` onto the redo stack.
    pub fn undo(&mut self, current: &T) -> Option<T> {
        let prev = self.undo.pop()?;
        if let Some(l) = self.undo_labels.pop() {
            self.redo_labels.push(l);
        }
        self.redo.push(current.clone());
        self.editing = false;
        Some(prev)
    }

    /// The value one step forward, pushing `current` onto the undo stack.
    pub fn redo(&mut self, current: &T) -> Option<T> {
        let next = self.redo.pop()?;
        if let Some(l) = self.redo_labels.pop() {
            self.undo_labels.push(l);
        }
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
        self.undo_labels.clear();
        self.redo_labels.clear();
        self.editing = false;
    }

    /// How many steps were ever recorded (see the field).
    pub fn recorded(&self) -> u64 {
        self.recorded
    }

    /// Steps back and forward.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// Drops the step recorded last (an edit that was recorded and then refused). The redo steps
    /// that the edit cleared do not come back.
    pub fn discard_last(&mut self) {
        self.undo.pop();
        self.undo_labels.pop();
        self.editing = false;
    }

    /// A gesture is open: the next [`record`](Self::record) belongs to the same step, so a caller
    /// that edits in place needs no copy of the old value for it.
    pub fn in_gesture(&self) -> bool {
        self.editing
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
}
