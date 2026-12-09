//! Undo and history in the shell (§3.7; session U5, prism-az1.7): which scope `Cmd+Z` acts on,
//! what the History tab and the undo and redo buttons show, and what runs them.
//!
//! The **scope follows the page**: Materials undoes the selected material, Particles the selected
//! module asset, VFX the selected effect, Nodes the open graph; any other page has the global
//! scope. A page of a host application can name a **host history** ([`Page::history`](super::Page::history)):
//! its scope is then [`UndoScope::Host`], the stack is the host's and the shell only asks it
//! (session U8t, prism-az1.118). Scopes never touch each other (§3.7). Everything goes through
//! [`InspectorCommand::Undo`], `Redo` and `UndoTo`, so the keys, the palette, the buttons, the
//! toasts and the tests share one path.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use prism_inspector_core::{
    GraphEditor, HistoryView, InspectorCommand, UndoScope, UndoStack, view_in,
};

use super::PageRegistry;
use crate::panels::vfx::VfxSnapshot;
use crate::panels::{InspectorUi, Panel};
use crate::theme::{PrismTheme, token};
use crate::widgets::kit::Tooltip;
use crate::widgets::kit::common::set;

/// The scope of the page that is open.
pub fn scope_of(
    ui: &InspectorUi,
    vfx: Option<&VfxSnapshot>,
    editor: &GraphEditor,
    registry: Option<&PageRegistry>,
) -> UndoScope {
    // A page that names a host history is that history's, whatever group it is in.
    if let Some(id) = registry.and_then(|r| r.history_of(ui.panel)) {
        return UndoScope::Host(id.to_string());
    }
    match ui.panel {
        Panel::Materials => ui.material.map(UndoScope::Material),
        Panel::Particles => ui.particle.map(UndoScope::Particle),
        Panel::Vfx => vfx
            .and_then(|v| crate::panels::vfx::selected_vfx_of(ui, v))
            .map(|(id, _)| UndoScope::Effect(id.untyped())),
        Panel::Nodes => editor
            .current_path()
            .map(|p| UndoScope::Graph(p.to_string())),
        _ => None,
    }
    .unwrap_or(UndoScope::Global)
}

/// The scope of the page that is open now (for the keys and the commands, which have the world).
pub fn scope_now(world: &World) -> UndoScope {
    match (
        world.get_resource::<InspectorUi>(),
        world.get_resource::<GraphEditor>(),
    ) {
        (Some(ui), Some(editor)) => scope_of(
            ui,
            world.get_resource::<VfxSnapshot>(),
            editor,
            world.get_resource::<PageRegistry>(),
        ),
        _ => UndoScope::Global,
    }
}

/// What the History tab and the buttons show: the active scope, its name and its steps.
#[derive(Resource, Default, Debug, Clone, PartialEq)]
pub struct HistoryState {
    /// The scope `Cmd+Z` acts on now.
    pub scope: UndoScope,
    /// The scope's object by name (`rock`, `materials/stripes.pgraph`), or its kind.
    pub title: String,
    /// The steps and the position.
    pub view: HistoryView,
}

/// Takes one step back in the active scope (the `Cmd+Z`).
pub fn undo_now(world: &mut World) {
    let scope = scope_now(world);
    world.write_message(InspectorCommand::Undo(scope));
}

/// Takes one step forward in the active scope.
pub fn redo_now(world: &mut World) {
    let scope = scope_now(world);
    world.write_message(InspectorCommand::Redo(scope));
}

/// Goes to a step of the active scope.
pub fn jump_now(world: &mut World, applied: usize) {
    let scope = scope_now(world);
    world.write_message(InspectorCommand::UndoTo { scope, applied });
}

fn stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.split('.').next().unwrap_or(file).to_string()
}

/// Keeps [`HistoryState`] in step with the page and the stacks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn track(
    ui: Res<InspectorUi>,
    vfx: Option<Res<VfxSnapshot>>,
    editor: Res<GraphEditor>,
    stack: Res<UndoStack>,
    server: Res<AssetServer>,
    model: Res<prism_inspector_core::InspectorModel>,
    registry: Res<PageRegistry>,
    mut state: ResMut<HistoryState>,
) {
    let scope = scope_of(&ui, vfx.as_deref(), &editor, Some(&registry));
    if matches!(scope, UndoScope::Host(_)) {
        return; // `track_host`: a host's history needs the world
    }
    let view = view_in(Some(&stack), Some(&editor), &scope);
    let title = match &scope {
        UndoScope::Graph(p) => stem(p),
        UndoScope::Material(id) | UndoScope::Particle(id) | UndoScope::Effect(id) => server
            .get_path(*id)
            .map(|p| stem(&p.path().to_string_lossy()))
            .or_else(|| {
                model
                    .materials
                    .iter()
                    .find(|m| m.id == *id)
                    .map(|m| m.name.clone())
            })
            .unwrap_or_else(|| scope.kind().to_string()),
        UndoScope::Host(_) => scope.kind().to_string(),
        UndoScope::Global => "Everything else".to_string(),
    };
    if state.scope != scope || state.view != view || state.title != title {
        *state = HistoryState { scope, title, view };
    }
}

/// [`track`] for a host's history: it asks the host's [`HostHistory`](prism_inspector_core::HostHistory)
/// with the world, so it is a system of its own, and a step only when the page that is open names
/// one.
pub(crate) fn track_host(world: &mut World) {
    let scope = scope_now(world);
    let UndoScope::Host(id) = &scope else { return };
    let Some(history) = world
        .get_resource::<prism_inspector_core::HostHistories>()
        .and_then(|h| h.get(id))
    else {
        return;
    };
    let view = history.view(world);
    let title = history.title(world);
    let state = world.resource::<HistoryState>();
    if state.scope != scope || state.view != view || state.title != title {
        *world.resource_mut::<HistoryState>() = HistoryState { scope, title, view };
    }
}

/// An undo or a redo button (the header card of a panel).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryButton {
    /// Takes a step back.
    Undo,
    /// Takes a step forward.
    Redo,
}

/// A click on an undo or redo button.
pub(crate) fn on_history_button(
    ev: On<Activate>,
    buttons: Query<&HistoryButton>,
    mut commands: Commands,
) {
    let Ok(b) = buttons.get(ev.entity) else {
        return;
    };
    let b = *b;
    commands.queue(move |w: &mut World| match b {
        HistoryButton::Undo => undo_now(w),
        HistoryButton::Redo => redo_now(w),
    });
}

/// Enables the buttons that have a step to take and names it in their tooltip.
pub(crate) fn sync_buttons(
    state: Res<HistoryState>,
    mut buttons: Query<(
        Entity,
        &HistoryButton,
        Has<InteractionDisabled>,
        &mut Tooltip,
    )>,
    mut commands: Commands,
) {
    for (e, b, disabled, mut tip) in &mut buttons {
        let (can, title, body, key) = match b {
            HistoryButton::Undo => (
                state.view.can_undo(),
                "Undo",
                state.view.undo_label().map(str::to_string),
                "⌘Z",
            ),
            HistoryButton::Redo => (
                state.view.can_redo(),
                "Redo",
                state.view.redo_label().map(str::to_string),
                "⇧⌘Z",
            ),
        };
        if can == disabled {
            if can {
                commands.entity(e).try_remove::<InteractionDisabled>();
            } else {
                commands.entity(e).try_insert(InteractionDisabled);
            }
        }
        let want = body.unwrap_or_else(|| format!("Nothing to {}", title.to_lowercase()));
        if tip.title != title {
            tip.title = title.to_string();
        }
        set(&mut tip.body, Some(want));
        if tip.kbd.as_deref() != Some(key) {
            tip.kbd = Some(key.to_string());
        }
    }
}

/// A row of the History tab: the step a click goes to (`applied` steps stay applied).
#[derive(Component, Clone, Copy, Debug)]
pub struct HistoryRow {
    /// How many steps are applied once the row is chosen.
    pub applied: usize,
    /// It is the current position.
    pub current: bool,
}

/// Row hover and current marker.
pub(crate) fn style_rows(
    theme: Res<PrismTheme>,
    mut rows: Query<(&HistoryRow, &Hovered, &mut BackgroundColor)>,
) {
    for (r, h, mut bg) in &mut rows {
        let want = if r.current {
            theme.tinted(token::SURFACE_BASE, token::ACCENT_TOOLS, 0.22)
        } else if h.get() {
            theme.color(token::SURFACE_HIGH)
        } else {
            Color::NONE
        };
        set(&mut bg.0, want);
    }
}
