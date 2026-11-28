//! `vec_input`: uma linha de N `FeathersNumberInput` (rótulos x/y/z/w com as cores dos eixos)
//! para `vec2/3/4`. Cada mudança de um componente dispara [`VecChange`] na linha.

use bevy::feathers::controls::{FeathersNumberInput, NumberInputPrecision, NumberInputValue};
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;

use super::style::row;

/// A linha (o valor atual e quantos componentes).
#[derive(Component, Clone, Copy, Debug)]
pub struct VecInput {
    /// O valor (componentes além de `n` ficam em 0).
    pub value: Vec4,
    /// Componentes (2, 3 ou 4).
    pub n: usize,
}

/// Um componente da linha.
#[derive(Component, Clone, Copy, Debug)]
pub struct VecComponent {
    /// A linha.
    pub row: Entity,
    /// Índice (0 = x).
    pub index: usize,
}

/// Disparado na linha quando um componente muda.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct VecChange {
    /// A linha.
    pub entity: Entity,
    /// O valor novo (inteiro).
    pub value: Vec4,
    /// A interação terminou (como o `ValueChange::is_final`).
    pub is_final: bool,
}

const AXES: [&str; 4] = ["X", "Y", "Z", "W"];

/// Spawna a linha com `n` componentes de `value` como filha de `parent`.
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
