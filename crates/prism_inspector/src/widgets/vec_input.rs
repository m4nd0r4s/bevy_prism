//! `vec_input`: a row of N `FeathersNumberInput`s (x/y/z/w labels with the axis colors)
//! for `vec2/3/4`. Each change of a component triggers [`VecChange`] on the row.

use bevy::feathers::controls::{FeathersNumberInput, NumberInputPrecision, NumberInputValue};
use bevy::feathers::tokens;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;

use super::style::row;

/// The row (the current value and how many components).
#[derive(Component, Clone, Copy, Debug)]
pub struct VecInput {
    /// The value (components beyond `n` stay at 0).
    pub value: Vec4,
    /// Components (2, 3 or 4).
    pub n: usize,
    /// The number input of each component (entities beyond `n` are `Entity::PLACEHOLDER`).
    pub parts: [Entity; 4],
    /// Frames [`sync`](Self::sync) ignores the model after an edit of the row.
    hold: u8,
}

/// Frames [`VecInput::sync`] keeps the user's value after an edit, so the model's older value
/// (the write reaches the asset a frame later) does not flicker over it.
const HOLD_FRAMES: u8 = 6;

impl VecInput {
    /// Whether [`sync`](Self::sync) would change anything (or still counts down its hold-off):
    /// check it before taking the component mutably, so an idle row is not flagged as changed.
    pub fn is_stale(&self, value: Vec4) -> bool {
        self.hold > 0 || (0..self.n).any(|i| !same(self.value[i], value[i]))
    }

    /// Shows `value` (what the model holds, the first `n` components) unless the user edited the
    /// row a moment ago. A component that has the keyboard focus (being typed) is left alone.
    /// Call it every frame.
    pub fn sync(&mut self, commands: &mut Commands, focus: &InputFocus, value: Vec4) {
        if self.hold > 0 {
            self.hold -= 1;
            return;
        }
        for i in 0..self.n {
            if same(self.value[i], value[i]) || focus.get() == Some(self.parts[i]) {
                continue;
            }
            self.value[i] = value[i];
            commands
                .entity(self.parts[i])
                .insert(NumberInputValue::F32(value[i]));
        }
    }
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

/// A component of the row.
#[derive(Component, Clone, Copy, Debug)]
pub struct VecComponent {
    /// The row.
    pub row: Entity,
    /// Index (0 = x).
    pub index: usize,
}

/// Triggered on the row when a component changes.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct VecChange {
    /// The row.
    pub entity: Entity,
    /// The new value (whole vector).
    pub value: Vec4,
    /// The interaction ended (like `ValueChange::is_final`).
    pub is_final: bool,
}

const AXES: [&str; 4] = ["X", "Y", "Z", "W"];

/// Spawns the row with `n` components of `value` as a child of `parent`.
pub fn spawn_vec_input(commands: &mut Commands, parent: Entity, value: Vec4, n: usize) -> Entity {
    let n = n.clamp(1, 4);
    let row_e = commands
        .spawn((
            VecInput {
                value,
                n,
                parts: [Entity::PLACEHOLDER; 4],
                hold: 0,
            },
            Node {
                flex_grow: 1.0,
                ..row(4.0)
            },
            ChildOf(parent),
        ))
        .id();
    let mut parts = [Entity::PLACEHOLDER; 4];
    for i in 0..n {
        let sigil = [
            tokens::TEXT_INPUT_X_AXIS,
            tokens::TEXT_INPUT_Y_AXIS,
            tokens::TEXT_INPUT_Z_AXIS,
            tokens::TEXT_INPUT_X_AXIS,
        ][i]
            .clone();
        let label: &'static str = AXES[i];
        parts[i] = commands
            .spawn_scene(bsn! {
                @FeathersNumberInput {
                    @sigil_color: {sigil.clone()},
                    @label_text: {Some(label)},
                }
                NumberInputPrecision(3)
                Node { flex_grow: 1.0 }
            })
            .insert((
                VecComponent {
                    row: row_e,
                    index: i,
                },
                ChildOf(row_e),
                NumberInputValue::F32(value[i]),
            ))
            .observe(on_component_change)
            .id();
    }
    commands.entity(row_e).insert(VecInput {
        value,
        n,
        parts,
        hold: 0,
    });
    row_e
}

fn on_component_change(
    ev: On<ValueChange<f32>>,
    comps: Query<&VecComponent>,
    mut rows: Query<&mut VecInput>,
    mut commands: Commands,
) {
    let Ok(c) = comps.get(ev.source) else {
        return;
    };
    let Ok(mut r) = rows.get_mut(c.row) else {
        return;
    };
    r.value[c.index] = ev.value;
    r.hold = HOLD_FRAMES;
    commands.trigger(VecChange {
        entity: c.row,
        value: r.value,
        is_final: ev.is_final,
    });
}
