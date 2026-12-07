//! Subgraph entry and the breadcrumb (proposal §4.8, session U8): a double click on a subgraph node
//! **enters** it (the canvas shows its graph, the toolbar's breadcrumb gains the parent), `Esc` or
//! a click on the parent in the breadcrumb returns. The trail is view state: the graphs
//! themselves are ordinary sessions of the editor, each with its own undo stack.

use bevy::input::keyboard::KeyCode;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand};

use crate::widgets::node_canvas::NodeCanvas;
use crate::widgets::node_canvas::palette::Palette;

/// The graphs the author came from, oldest first; the last one is the parent of the graph shown.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct GraphTrail {
    /// The parents' asset paths.
    pub parents: Vec<String>,
    /// The graph the last entry led to (a different one shown means the author left the trail).
    child: Option<String>,
}

impl GraphTrail {
    /// The breadcrumb's text for the parents (`rock_graph ›`), empty when there are none.
    pub fn text(&self, graph_name: impl Fn(&str) -> String) -> String {
        if self.parents.is_empty() {
            return String::new();
        }
        let names: Vec<String> = self.parents.iter().map(|p| graph_name(p)).collect();
        format!("{} \u{203a}", names.join(" \u{203a} "))
    }
}

/// Enters the subgraph a canvas asked for: the current graph becomes the parent, the subgraph
/// opens (or is shown, when it is open already).
pub(crate) fn enter_subgraph(
    mut canvases: Query<&mut NodeCanvas>,
    editor: Res<GraphEditor>,
    mut trail: ResMut<GraphTrail>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    // Leaving the trail by another way (the Graphs list, a Problems entry) forgets it.
    if let Some(child) = &trail.child
        && editor.current_path() != Some(child.as_str())
        && !trail.parents.is_empty()
        && editor.current_path() != trail.parents.last().map(String::as_str)
    {
        trail.parents.clear();
        trail.child = None;
    }
    for mut c in &mut canvases {
        let Some(path) = c.enter_request.take() else {
            continue;
        };
        let Some(here) = editor.current_path().map(str::to_string) else {
            continue;
        };
        if path == here {
            continue;
        }
        trail.parents.push(here);
        trail.child = Some(path.clone());
        if editor.session(&path).is_some() {
            out.write(NodesPanelCommand::Show { path });
        } else {
            out.write(NodesPanelCommand::Open { path });
        }
    }
}

/// Goes back to the parent: what `Esc` and a click on the breadcrumb do.
pub(crate) fn leave_subgraph(
    trail: &mut GraphTrail,
    out: &mut MessageWriter<NodesPanelCommand>,
) -> bool {
    let Some(parent) = trail.parents.pop() else {
        return false;
    };
    trail.child = (!trail.parents.is_empty()).then(|| parent.clone());
    out.write(NodesPanelCommand::Show { path: parent });
    true
}

/// `Esc` on the canvas returns to the parent graph (when nothing else wants the key: no card, no
/// quick-add, no text being edited).
#[allow(clippy::too_many_arguments)]
pub(crate) fn trail_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    canvases: Query<&NodeCanvas>,
    palettes: Query<&Palette>,
    focus: Option<Res<InputFocus>>,
    editable: Query<(), With<EditableText>>,
    mut trail: ResMut<GraphTrail>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    let Some(keys) = keys else { return };
    if !keys.just_pressed(KeyCode::Escape) || trail.parents.is_empty() {
        return;
    }
    let typing = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|e| editable.contains(e));
    let busy = canvases
        .iter()
        .any(|c| !c.active || c.docs_shown || c.shortcuts_open)
        || palettes.iter().any(|p| p.open);
    if typing || busy {
        return;
    }
    leave_subgraph(&mut trail, &mut out);
}

/// A click on the breadcrumb's parent returns to it.
pub(crate) fn on_parent_click(
    _: On<bevy::picking::events::PointerClick>,
    mut trail: ResMut<GraphTrail>,
    mut out: MessageWriter<NodesPanelCommand>,
) {
    leave_subgraph(&mut trail, &mut out);
}
