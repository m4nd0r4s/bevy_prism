//! The node controls as widgets (session G6, proposal §4.1): the Feathers control that
//! [`prism_inspector_core::graph::node_controls`] asks for, inside a node box and in the Nodes tab.
//!
//! The model decides **which** controls a node has, what their values are and which command an
//! edit is (`prism_inspector_core::graph::controls`, tested with no UI); this file spawns the
//! widget for a [`Control`], turns what the user does into a [`ControlValue`] and sends the
//! command, and keeps the widget in step with the model.
//!
//! | Control | Widget |
//! |---|---|
//! | number | `FeathersNumberInput` (type, drag to scrub, arrows) |
//! | vector | a [`VecInput`](crate::widgets::VecInput) row |
//! | color | `FeathersColorInput` (swatch and popup) |
//! | bool | checkbox |
//! | mask, condition, label | a text input, committed with Enter or when it loses the focus |
//! | property | a `FeathersSelect` |
//!
//! A widget that is being used is never rewritten from the model: a number being typed keeps its
//! text (the focus), and for a few frames after an edit the model's older value does not overwrite
//! the user's (the command reaches the graph a frame later).

use bevy::feathers::controls::{
    ColorInputValue, FeathersColorInput, NumberInputPrecision, NumberInputValue, OptionIndex,
};
use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::{FocusLost, FocusedInput, InputFocus};
use bevy::picking::events::PointerPress;
use bevy::prelude::*;
use bevy::text::{EditableText, TextEdit};
use bevy::ui::Checked;
use bevy::ui_widgets::ValueChange;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    Control, ControlKind, ControlTarget, ControlValue, GraphEditor, NodesPanelCommand, PgraphIndex,
    Pickers, control_command_with, current_control, edit_env,
};

use crate::widgets::color_picker::{color_to_linear, linear_to_color};
use crate::widgets::controls::{checkbox, number, select, selected_index, text_input};
use crate::widgets::vec_input::{VecChange, VecInput, spawn_vec_input};

/// Frames a widget ignores the model after the user edited it.
const HOLD_FRAMES: u8 = 6;

/// A control widget (on the entity that sends and receives the values).
#[derive(Component, Clone, Debug)]
pub struct NodeControl {
    /// What it edits.
    pub target: ControlTarget,
    /// What it shows (the model's value is compared with this).
    pub shown: ControlKind,
    hold: u8,
}

/// The widget of a control kind is built from this part of its identity: the box is rebuilt when
/// it changes, and not when only the value does (a number being dragged must survive its own
/// edits).
pub fn shape(c: &Control) -> String {
    match &c.kind {
        ControlKind::Number { int, .. } => format!("n{int}"),
        ControlKind::Vec { n, .. } => format!("v{n}"),
        ControlKind::Color { .. } => "c".into(),
        ControlKind::Bool { .. } => "b".into(),
        // Text and a choice commit as a whole, and change what the node shows: they are part of
        // the shape.
        ControlKind::Text { value } => format!("t{value}"),
        ControlKind::Choice { options, selected } => format!("o{options:?}{selected:?}"),
    }
}

/// Spawns the widget for `c` as a child of `parent`. Returns the widget.
pub fn spawn_control(commands: &mut Commands, parent: Entity, c: &Control) -> Entity {
    let nc = NodeControl {
        target: c.target.clone(),
        shown: c.kind.clone(),
        hold: 0,
    };
    let e = match &c.kind {
        ControlKind::Number { value, int, .. } => {
            let mut e = number(commands, parent, *value);
            if *int {
                e.insert(NumberInputPrecision(0));
            }
            e.insert(nc).observe(on_number);
            e.id()
        }
        ControlKind::Vec { value, n } => {
            let row = spawn_vec_input(commands, parent, *value, *n);
            commands.entity(row).insert(nc).observe(on_vec);
            row
        }
        ControlKind::Color { value } => {
            let id = commands
                .spawn_scene(bsn! { @FeathersColorInput })
                .insert((
                    ChildOf(parent),
                    ColorInputValue(linear_to_color(*value)),
                    nc,
                ))
                .observe(on_color)
                .id();
            id
        }
        ControlKind::Bool { value } => {
            let mut e = checkbox(commands, parent, "", *value);
            e.insert(nc).observe(on_bool);
            e.id()
        }
        ControlKind::Text { value } => {
            let id = text_input(commands, parent, value);
            commands
                .entity(id)
                .insert(nc)
                .observe(on_text_key)
                .observe(on_text_blur);
            id
        }
        ControlKind::Choice { options, selected } => {
            let mut e = select(commands, parent, options, selected.unwrap_or(0));
            e.insert(nc).observe(on_choice);
            e.id()
        }
    };
    // Using a control selects its node (the canvas's own press handlers skip it).
    commands.entity(e).observe(select_node);
    e
}

/// The command a control's new value is, against the open graph.
fn command(
    editor: &GraphEditor,
    index: &PgraphIndex,
    library: Option<&NodeLibrary>,
    target: &ControlTarget,
    v: ControlValue,
    is_final: bool,
) -> Option<NodesPanelCommand> {
    let s = editor.current()?;
    let ins = match target {
        ControlTarget::Input { node, .. } => {
            let env = edit_env(editor, index, library);
            s.inputs(node, &env)
        }
        _ => Vec::new(),
    };
    control_command_with(s, target, &ins, &Pickers::of(index), v, is_final)
}

/// Everything an edit handler needs to send a command.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Emit<'w, 's> {
    editor: Res<'w, GraphEditor>,
    index: Option<Res<'w, PgraphIndex>>,
    library: Option<Res<'w, NodeLibrary>>,
    out: MessageWriter<'w, NodesPanelCommand>,
    controls: Query<'w, 's, &'static mut NodeControl>,
}

impl Emit<'_, '_> {
    fn send(&mut self, widget: Entity, v: ControlValue, is_final: bool) {
        let Ok(mut c) = self.controls.get_mut(widget) else {
            return;
        };
        c.hold = HOLD_FRAMES;
        let target = c.target.clone();
        let default = PgraphIndex::default();
        let cmd = command(
            &self.editor,
            self.index.as_deref().unwrap_or(&default),
            self.library.as_deref(),
            &target,
            v,
            is_final,
        );
        if let Some(cmd) = cmd {
            self.out.write(cmd);
        }
    }

    fn remember(&mut self, widget: Entity, kind: ControlKind) {
        if let Ok(mut c) = self.controls.get_mut(widget) {
            c.shown = kind;
        }
    }
}

fn on_number(ev: On<ValueChange<f32>>, mut emit: Emit) {
    let range = match emit.controls.get(ev.source).map(|c| &c.shown) {
        Ok(ControlKind::Number { range, int, .. }) => (*range, *int),
        _ => return,
    };
    let v = ev.value;
    emit.remember(
        ev.source,
        ControlKind::Number {
            value: v,
            int: range.1,
            range: range.0,
        },
    );
    emit.send(ev.source, ControlValue::Number(v), ev.is_final);
}

fn on_vec(ev: On<VecChange>, mut emit: Emit) {
    let n = match emit.controls.get(ev.entity).map(|c| &c.shown) {
        Ok(ControlKind::Vec { n, .. }) => *n,
        _ => return,
    };
    emit.remember(ev.entity, ControlKind::Vec { value: ev.value, n });
    emit.send(ev.entity, ControlValue::Vec(ev.value), ev.is_final);
}

fn on_color(ev: On<ValueChange<Color>>, mut emit: Emit, mut commands: Commands) {
    // Feathers expects the input to keep its own value.
    commands.entity(ev.source).insert(ColorInputValue(ev.value));
    let v = color_to_linear(ev.value);
    emit.remember(ev.source, ControlKind::Color { value: v });
    emit.send(ev.source, ControlValue::Color(v), ev.is_final);
}

fn on_bool(ev: On<ValueChange<bool>>, mut emit: Emit, mut commands: Commands) {
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
    emit.remember(ev.source, ControlKind::Bool { value: ev.value });
    emit.send(ev.source, ControlValue::Bool(ev.value), true);
}

fn commit_text(field: Entity, emit: &mut Emit, texts: &Query<&EditableText>) {
    let Ok(t) = texts.get(field) else { return };
    let typed = t.value().to_string();
    let Ok(c) = emit.controls.get(field) else {
        return;
    };
    // Nothing changed: no command (and no history step).
    if matches!(&c.shown, ControlKind::Text { value } if *value == typed) {
        return;
    }
    emit.remember(
        field,
        ControlKind::Text {
            value: typed.clone(),
        },
    );
    emit.send(field, ControlValue::Text(typed), true);
}

fn on_text_key(ev: On<FocusedInput<KeyboardInput>>, mut emit: Emit, texts: Query<&EditableText>) {
    if ev.input.key_code == KeyCode::Enter && ev.input.state == ButtonState::Pressed {
        commit_text(ev.event_target(), &mut emit, &texts);
    }
}

fn on_text_blur(ev: On<FocusLost>, mut emit: Emit, texts: Query<&EditableText>) {
    commit_text(ev.event_target(), &mut emit, &texts);
}

fn on_choice(ev: On<ValueChange<Entity>>, mut emit: Emit, rows: Query<&OptionIndex>) {
    let Some(i) = selected_index(&rows, ev.value) else {
        return;
    };
    emit.send(ev.source, ControlValue::Choice(i), true);
}

/// A press on a control selects the node it belongs to.
fn select_node(
    ev: On<PointerPress>,
    controls: Query<&NodeControl>,
    editor: Res<GraphEditor>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    let Ok(c) = controls.get(ev.entity) else {
        return;
    };
    if !c.target.is_node() {
        return;
    }
    let node = c.target.node().to_string();
    if editor
        .current()
        .is_some_and(|s| s.selection.nodes.len() == 1 && s.selection.nodes.contains(&node))
    {
        return;
    }
    out.write(NodesPanelCommand::Select {
        nodes: vec![node],
        extend: false,
    });
}

/// Keeps every control widget in step with the model: when the graph changed, each widget that is
/// not being used shows the model's value.
pub(crate) fn sync_controls(
    mut commands: Commands,
    editor: Res<GraphEditor>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    focus: Option<Res<InputFocus>>,
    mut widgets: Query<(Entity, &mut NodeControl)>,
    mut vecs: Query<&mut VecInput>,
    mut texts: Query<&mut EditableText>,
    mut last: Local<Option<(String, u64)>>,
) {
    // Hold counters tick every frame.
    for (_, mut w) in &mut widgets {
        if w.hold > 0 {
            w.hold -= 1;
        }
    }
    let Some(s) = editor.current() else {
        *last = None;
        return;
    };
    let now = (s.path.clone(), s.revision);
    // Nothing changed since the widgets were last checked, and none is waiting out a hold.
    if last.as_ref() == Some(&now) && widgets.iter().all(|(_, w)| w.hold == 0) {
        return;
    }
    let default = PgraphIndex::default();
    let env = edit_env(
        &editor,
        index.as_deref().unwrap_or(&default),
        library.as_deref(),
    );
    let store = s.store(&env);
    let pickers = Pickers::of(index.as_deref().unwrap_or(&default));
    let focused = focus.as_ref().and_then(|f| f.get());
    let mut all_done = true;
    for (e, mut w) in &mut widgets {
        if w.hold > 0 {
            // The graph has not caught up with this widget yet: look again afterwards.
            all_done = false;
            continue;
        }
        let ins = if w.target.is_node() {
            s.inputs_in(w.target.node(), &env, &store)
        } else {
            Vec::new()
        };
        let Some(model) = current_control(s, &w.target, &ins, &pickers) else {
            continue;
        };
        if same(&model.kind, &w.shown) {
            continue;
        }
        let is_focused = focused == Some(e);
        match &model.kind {
            ControlKind::Number { value, .. } => {
                if is_focused {
                    continue;
                }
                commands.entity(e).insert(NumberInputValue::F32(*value));
            }
            ControlKind::Vec { value, .. } => {
                if let Ok(mut v) = vecs.get_mut(e)
                    && let Some(f) = focus.as_deref()
                {
                    v.sync(&mut commands, f, *value);
                }
            }
            ControlKind::Color { value } => {
                commands
                    .entity(e)
                    .insert(ColorInputValue(linear_to_color(*value)));
            }
            ControlKind::Bool { value } => {
                if *value {
                    commands.entity(e).insert(Checked);
                } else {
                    commands.entity(e).remove::<Checked>();
                }
            }
            ControlKind::Text { value } => {
                if is_focused {
                    continue;
                }
                if let Ok(mut t) = texts.get_mut(e)
                    && t.value().to_string() != *value
                {
                    t.queue_edit(TextEdit::SelectAll);
                    t.queue_edit(TextEdit::Insert(value.clone().into()));
                }
            }
            // A choice changes the node's shape: the box is rebuilt.
            ControlKind::Choice { .. } => {}
        }
        w.shown = model.kind;
    }
    if all_done {
        *last = Some(now);
    }
}

fn same(a: &ControlKind, b: &ControlKind) -> bool {
    let close = |x: f32, y: f32| (x - y).abs() <= 1e-6 * x.abs().max(y.abs()).max(1.0);
    match (a, b) {
        (ControlKind::Number { value: x, .. }, ControlKind::Number { value: y, .. }) => {
            close(*x, *y)
        }
        (ControlKind::Vec { value: x, n }, ControlKind::Vec { value: y, .. }) => {
            (0..*n).all(|i| close(x[i], y[i]))
        }
        (ControlKind::Color { value: x }, ControlKind::Color { value: y }) => x
            .to_f32_array()
            .iter()
            .zip(y.to_f32_array())
            .all(|(p, q)| close(*p, q)),
        _ => a == b,
    }
}
