//! `vec_input`: a row of N `FeathersNumberInput`s (x/y/z/w labels with the axis colors)
//! for `vec2/3/4`. Each change of a component triggers [`VecChange`] on the row.

use bevy::feathers::controls::{FeathersNumberInput, NumberInputPrecision, NumberInputValue};
use bevy::feathers::tokens;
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
            VecInput { value, n },
            Node {
                flex_grow: 1.0,
                ..row(4.0)
            },
            ChildOf(parent),
        ))
        .id();
    for i in 0..n {
        let sigil = [
            tokens::TEXT_INPUT_X_AXIS,
            tokens::TEXT_INPUT_Y_AXIS,
            tokens::TEXT_INPUT_Z_AXIS,
            tokens::TEXT_INPUT_X_AXIS,
        ][i]
            .clone();
        let label: &'static str = AXES[i];
        commands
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
            .observe(on_component_change);
    }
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
    commands.trigger(VecChange {
        entity: c.row,
        value: r.value,
        is_final: ev.is_final,
    });
}
