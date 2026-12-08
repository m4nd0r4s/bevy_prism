//! `Ellipsis`: a one-line text that **shortens itself with `…`** to the width its box gets
//! (§6.3: nothing in a panel runs off the zone's edge; `bevy_text` has no text overflow of its
//! own). A name, a path, a pipeline label or a row label keeps `full` here and the system writes
//! the part that fits into the `Text`; the tooltip or the field's doc carries the whole text.
//!
//! The width of the box is the layout's (last frame's `ComputedNode`), so the text converges in
//! one to three frames after a resize, and it only ever writes when the shown text changes. The
//! node must be allowed to shrink (`min_width: 0`, a flex child) and must not wrap.

use bevy::prelude::*;

/// A text that is shortened to its box.
#[derive(Component, Clone, Debug)]
pub struct Ellipsis {
    /// The whole text.
    pub full: String,
    /// The width of the whole text in logical px, once measured.
    full_width: Option<f32>,
    /// How many characters of `full` are shown (before the `…`), when it does not fit.
    shown: Option<usize>,
    /// The box the text must fit, when it is not the text's own (a text aligned to the right of
    /// a table cell has the width of its content: the cell is what limits it).
    container: Option<Entity>,
}

impl Ellipsis {
    /// A text of `full`.
    pub fn new(full: impl Into<String>) -> Self {
        Self {
            full: full.into(),
            full_width: None,
            shown: None,
            container: None,
        }
    }

    /// The text fits `container`'s inner width (its size minus padding and border) instead of
    /// its own box.
    pub fn within(mut self, container: Entity) -> Self {
        self.container = Some(container);
        self
    }

    /// Changes the whole text (the measurement starts again).
    pub fn set(&mut self, full: &str) {
        if self.full != full {
            self.full = full.to_string();
            self.full_width = None;
            self.shown = None;
        }
    }

    /// The width of the whole text in logical px, once it was measured.
    pub fn full_width(&self) -> Option<f32> {
        self.full_width
    }

    /// Whether the text is shortened now.
    pub fn is_shortened(&self) -> bool {
        self.shown.is_some()
    }
}

fn clipped(full: &str, keep: usize) -> String {
    let mut s: String = full.chars().take(keep).collect();
    let trimmed = s.trim_end().len();
    s.truncate(trimmed);
    s.push('…');
    s
}

/// Writes into each [`Ellipsis`] text the part of the text that fits.
pub(super) fn fit(
    mut texts: Query<(&mut Ellipsis, &mut Text, &ComputedNode, &Node)>,
    boxes: Query<&ComputedNode, Without<Ellipsis>>,
) {
    for (mut e, mut text, c, node) in &mut texts {
        if node.display == Display::None {
            continue;
        }
        let own = c.size().x * c.inverse_scale_factor();
        let avail = match e.container.and_then(|b| boxes.get(b).ok()) {
            Some(b) => {
                let inset = b.content_inset();
                (b.size().x - inset.min_inset.x - inset.max_inset.x).max(0.0)
                    * b.inverse_scale_factor()
            }
            None => own,
        };
        let content = c.content_size().x * c.inverse_scale_factor();
        let total = e.full.chars().count();
        if total == 0 {
            if !text.0.is_empty() {
                text.0.clear();
            }
            continue;
        }
        // The box has not been laid out yet (or is hidden): show the whole text.
        if avail <= 1.0 {
            if text.0 != e.full && e.shown.is_none() {
                text.0.clone_from(&e.full);
            }
            continue;
        }
        let bypass = e.bypass_change_detection();
        let showing_full = bypass.shown.is_none();
        if showing_full {
            if text.0 != bypass.full {
                text.0.clone_from(&bypass.full);
                continue;
            }
            bypass.full_width = Some(content);
            if content > avail + 0.5 {
                let keep = ((total as f32 * avail / content).floor() as usize)
                    .saturating_sub(1)
                    .max(1);
                bypass.shown = Some(keep.min(total - 1));
            } else {
                continue;
            }
        } else {
            let full_width = bypass.full_width.unwrap_or(content);
            let keep = bypass.shown.unwrap_or(1);
            if avail + 0.5 >= full_width {
                // It fits whole now (the zone grew).
                bypass.shown = None;
            } else if content > avail + 0.5 {
                // Still too wide: fewer characters.
                let k = ((keep as f32 * avail / content).floor() as usize)
                    .saturating_sub(1)
                    .max(1);
                bypass.shown = Some(k.min(keep.saturating_sub(1)).max(1));
            } else {
                // Room for more: one average character's width of slack adds characters.
                let avg = (full_width / total as f32).max(1.0);
                let slack = avail - content;
                if slack >= avg * 1.5 {
                    let add = ((slack / avg).floor() as usize).saturating_sub(1).max(1);
                    bypass.shown = Some((keep + add).min(total - 1));
                } else {
                    continue;
                }
            }
        }
        let want = match bypass.shown {
            Some(k) => clipped(&bypass.full, k),
            None => bypass.full.clone(),
        };
        if text.0 != want {
            text.0 = want;
        }
    }
}
