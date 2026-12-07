//! The toasts the inspector raises on its own (§3.6, §6.5; session U5, prism-az1.38):
//!
//! - the **outcome** of a command that can fail (`Saved materials/rock.mat.ron`, a refused edit)
//!   becomes a toast, so no panel keeps a stale `ok: saved ...` line;
//! - a **reset** or a **delete** offers `Undo` (the toast's action takes the step back in its
//!   scope);
//! - the action buttons are routed here: a toast's action id names a [`ToastEffect`].
//!
//! Everything a toast says is also a `ShaderError`, an `ErrorLog` entry or a step of the history:
//! the toast is a view ([`overlay`](crate::overlay) does the same for the error log).

use std::collections::{HashMap, VecDeque};

use bevy::prelude::*;
use prism_inspector_core::{GraphEditor, InspectorCommand, InspectorState, UndoScope, UndoStack};

use crate::panels::{InspectorUiCommand, Panel};
use crate::widgets::kit::{ShowToast, ToastAction, ToastDone};

/// What a toast's action does.
#[derive(Clone, Debug, PartialEq)]
pub enum ToastEffect {
    /// Takes a step back in a scope.
    Undo(UndoScope),
    /// Opens a file in the editor (`$PRISM_EDITOR`).
    OpenFile(String),
    /// Shows an error in the Problems page.
    ShowError(usize),
}

/// The effects of the toasts that show or wait, by action id.
#[derive(Resource, Default)]
pub struct ToastEffects {
    next: u64,
    map: HashMap<String, ToastEffect>,
    order: VecDeque<String>,
}

impl ToastEffects {
    /// Remembers `effect` and returns the action id that runs it.
    pub fn register(&mut self, effect: ToastEffect) -> String {
        self.next += 1;
        let id = format!("fx:{}", self.next);
        self.map.insert(id.clone(), effect);
        self.order.push_back(id.clone());
        while self.order.len() > 64 {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
        id
    }

    /// The effect of an action id.
    pub fn get(&self, id: &str) -> Option<&ToastEffect> {
        self.map.get(id)
    }
}

/// Runs the effect of a toast's action.
pub(crate) fn on_toast_action(
    ev: On<ToastAction>,
    effects: Res<ToastEffects>,
    mut commands: Commands,
) {
    let Some(effect) = effects.get(&ev.id).cloned() else {
        return;
    };
    commands.queue(move |w: &mut World| match effect {
        ToastEffect::Undo(scope) => {
            w.write_message(InspectorCommand::Undo(scope));
        }
        ToastEffect::OpenFile(file) => {
            w.write_message(InspectorCommand::OpenInEditor {
                file: file.into(),
                line: 1,
                col: 1,
            });
        }
        ToastEffect::ShowError(i) => {
            w.write_message(InspectorUiCommand::Show(Panel::Errors));
            w.write_message(InspectorUiCommand::SelectError(i));
        }
    });
}

/// The toast of a command outcome (`saved ...`, an error).
fn outcome_toast(message: &str, ok: bool, fx: &mut ToastEffects) -> ShowToast {
    if !ok {
        let title = if message.starts_with('`') {
            "The edit was refused"
        } else {
            "That did not work"
        };
        return ShowToast::error(title, message.to_string());
    }
    if let Some(rest) = message.strip_prefix("saved as ") {
        let id = fx.register(ToastEffect::OpenFile(rest.to_string()));
        return ShowToast::success(format!("Saved as {rest}"), "A new file").action(id, "Open");
    }
    if let Some(rest) = message.strip_prefix("saved ") {
        let (path, detail) = match rest.split_once(" (") {
            Some((p, d)) => (p, d.trim_end_matches(')').to_string()),
            None => (rest, String::new()),
        };
        let id = fx.register(ToastEffect::OpenFile(path.to_string()));
        return ShowToast::success(format!("Saved {path}"), detail).action(id, "Open");
    }
    if message.starts_with("opened: ") {
        return ShowToast::info(
            "Opened in the editor",
            message.trim_start_matches("opened: "),
        );
    }
    ShowToast::info(message.to_string(), String::new())
}

/// A new outcome in the inspector's state is a toast.
pub(crate) fn outcome_toasts(
    state: Res<InspectorState>,
    mut seen: Local<Option<u64>>,
    mut fx: ResMut<ToastEffects>,
    mut commands: Commands,
) {
    let n = state.outcome_count();
    let Some(prev) = *seen else {
        *seen = Some(n);
        return;
    };
    if n == prev {
        return;
    }
    *seen = Some(n);
    if let Some(o) = state.last_outcome() {
        commands.trigger(outcome_toast(&o.message, o.ok, &mut fx));
    }
}

/// A reset or a delete offers `Undo`.
pub(crate) fn step_toasts(
    stack: Res<UndoStack>,
    editor: Res<GraphEditor>,
    mut fx: ResMut<ToastEffects>,
    mut seen: Local<Option<(u64, Option<(String, u64)>)>>,
    mut commands: Commands,
) {
    // The graph's steps ever recorded, not its depth: the depth does not move at the 100-step
    // limit and the toast of a delete there would be missed (prism-az1.71).
    let graph = editor
        .current()
        .map(|s| (s.path.clone(), s.steps_recorded()));
    let Some((recorded, was)) = seen.clone() else {
        *seen = Some((stack.recorded, graph));
        return;
    };
    if stack.recorded != recorded
        && let Some((scope, label)) = &stack.last
        && label.starts_with("Reset")
    {
        let id = fx.register(ToastEffect::Undo(scope.clone()));
        commands.trigger(
            ShowToast::info(label.clone(), "Undo brings the value back")
                .action(id, "Undo")
                .key(format!("reset:{label}")),
        );
    }
    if let (Some((path, depth)), Some((was_path, was_depth))) = (&graph, &was)
        && path == was_path
        && depth > was_depth
    {
        let view = editor.history_view(path);
        if let Some(label) = view.labels.get(view.applied.saturating_sub(1))
            && label.starts_with("Delete")
        {
            let id = fx.register(ToastEffect::Undo(UndoScope::Graph(path.clone())));
            commands.trigger(
                ShowToast::info(label.clone(), "Undo brings it back")
                    .action(id, "Undo")
                    .key(format!("delete:{label}")),
            );
        }
    }
    *seen = Some((stack.recorded, graph));
}

/// What the graph editor says about its last save or load (`Session::notice`) is a toast once.
pub(crate) fn graph_notices(
    editor: Res<GraphEditor>,
    mut seen: Local<Option<(String, String)>>,
    mut commands: Commands,
) {
    let now = editor
        .current()
        .and_then(|s| s.notice.clone().map(|n| (s.path.clone(), n)));
    if *seen == now {
        return;
    }
    if let Some((path, notice)) = &now {
        let (title, detail) = match notice.split_once(". ") {
            Some((t, d)) => (t.to_string(), d.to_string()),
            None => (notice.clone(), path.clone()),
        };
        let toast = if notice.to_lowercase().contains("failed") {
            ShowToast::error(title, detail)
        } else if notice.to_lowercase().starts_with("saved") {
            ShowToast::success(title, detail)
        } else {
            ShowToast::info(title, detail)
        };
        commands.trigger(toast);
    }
    *seen = now;
}

/// A compile that waits for the material for more than 200 ms (§6.2: nothing earlier, so fast
/// things do not flicker) is a **progress toast** (`Applying graph…`) that turns into a success
/// line with the time it took (`Applied graph · 340 ms`) when the material has it. A paused
/// compile is not "applying": the status bar says `paused`.
pub(crate) fn applying_toast(
    editor: Res<GraphEditor>,
    time: Res<Time<Real>>,
    mut since: Local<Option<(String, f32)>>,
    mut shown: Local<Option<String>>,
    mut commands: Commands,
) {
    let now = time.elapsed_secs();
    let pending = editor
        .current()
        .filter(|s| s.has_pending() && !editor.paused)
        .map(|s| s.path.clone());
    match pending {
        Some(path) => {
            let start = match &*since {
                Some((p, t)) if *p == path => *t,
                _ => {
                    *since = Some((path.clone(), now));
                    now
                }
            };
            if now - start >= 0.2 && shown.as_deref() != Some(path.as_str()) {
                commands.trigger(ShowToast::progress(
                    format!("applying:{path}"),
                    "Applying graph…",
                    path.clone(),
                ));
                *shown = Some(path);
            }
        }
        None => {
            if let Some(path) = shown.take() {
                let ms = since.as_ref().map_or(0.0, |(_, t)| (now - t) * 1000.0);
                commands.trigger(ToastDone {
                    key: format!("applying:{path}"),
                    done: ShowToast::success("Applied graph", format!("{path} · {ms:.0} ms")),
                });
            }
            *since = None;
        }
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ToastEffects>()
        .add_observer(on_toast_action)
        .add_systems(
            Update,
            (outcome_toasts, step_toasts, graph_notices, applying_toast),
        );
}

/// Says what a panel's command did (`saved materials/x.vfx.ron: spawn`, `save failed: ...`) in a
/// toast: the panels keep no status line on screen. `who` is the panel (`VFX`, `Particles`).
pub fn status_toast(world: &mut World, who: &str, status: &str) {
    let toast = {
        let mut fx = world.resource_mut::<ToastEffects>();
        if let Some(rest) = status.strip_prefix("saved as ") {
            let id = fx.register(ToastEffect::OpenFile(rest.to_string()));
            ShowToast::success(format!("Saved as {rest}"), "A new file").action(id, "Open")
        } else if let Some(rest) = status.strip_prefix("saved ") {
            let (path, what) = rest.split_once(": ").unwrap_or((rest, ""));
            let id = fx.register(ToastEffect::OpenFile(path.to_string()));
            ShowToast::success(format!("Saved {path}"), what.to_string()).action(id, "Open")
        } else if status.contains("failed") {
            ShowToast::error(format!("{who}: {status}"), String::new())
        } else {
            ShowToast::info(status.to_string(), who.to_string())
        }
    };
    world.trigger(toast);
}
