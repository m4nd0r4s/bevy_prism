//! The shell's keys (§3.2, §3.3, §3.8.6):
//!
//! | Key | |
//! |---|---|
//! | `F12` | opens and closes the inspector (in [`panels`](crate::panels)) |
//! | `Cmd+K` (`Ctrl+K`) | the command palette, which opens the inspector too |
//! | `Ctrl+1` to `Ctrl+9` | the first nine groups (Prism's six, then a host's) |
//! | a page's own chord | the page, when a host registered one ([`Page::shortcut`](super::Page::shortcut)) |
//! | `Ctrl+Tab`, `Ctrl+Shift+Tab` | the next and the previous group |
//! | `Ctrl+J` | the bottom drawer |
//! | `Cmd+Z`, `Cmd+Shift+Z` | undo and redo in the scope of the page that is open (session U5) |
//! | `Cmd+Alt+Z` | the History tab |
//! | `Cmd+,` | the settings |
//! | `?` | the keyboard shortcuts (the settings' list), when no text is being edited |
//!
//! `F5`, `F6` and `F7` (view mode, NaN) are in [`view`](crate::view) and `prism_debug`; every one
//! of these is also a command in the palette with its key shown.

use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;

use super::PageRegistry;
use super::palette::PaletteState;
use crate::panels::{InspectorUi, InspectorUiCommand};
use crate::widgets::curve_editor::CurveEditor;
use crate::widgets::gradient_editor::GradientEditor;

/// The digit keys `1` to `9`, in order.
const DIGITS: [KeyCode; 9] = [
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
    KeyCode::Digit4,
    KeyCode::Digit5,
    KeyCode::Digit6,
    KeyCode::Digit7,
    KeyCode::Digit8,
    KeyCode::Digit9,
];

/// The shell's keys. While the inspector is closed only `Cmd+K` is read (it opens the inspector).
#[allow(clippy::too_many_arguments)]
pub(crate) fn shell_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    ui: Res<InspectorUi>,
    registry: Res<PageRegistry>,
    palette: Res<PaletteState>,
    focus: Option<Res<InputFocus>>,
    editables: Query<(), With<EditableText>>,
    editors: Query<(), Or<(With<CurveEditor>, With<GradientEditor>)>>,
    parents: Query<&ChildOf>,
    nodes_ui: Option<Res<crate::panels::nodes::NodesUi>>,
    mut out: MessageWriter<InspectorUiCommand>,
) {
    let Some(keys) = keys else { return };
    if !keys.get_just_pressed().next().is_some() {
        return;
    }
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let cmd = keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if (cmd || ctrl) && keys.just_pressed(KeyCode::KeyK) {
        out.write(InspectorUiCommand::Palette(!palette.is_open()));
        return;
    }
    if !ui.open || palette.is_open() {
        return;
    }
    if ctrl && !cmd {
        for (i, k) in DIGITS.iter().enumerate() {
            if keys.just_pressed(*k)
                && let Some(g) = registry.group_at(i)
            {
                out.write(InspectorUiCommand::ShowGroup(g));
                return;
            }
        }
        if keys.just_pressed(KeyCode::Tab) {
            let cur = registry.group_index(registry.group_of(ui.panel));
            let n = registry.group_count();
            let next = if shift {
                (cur + n - 1) % n
            } else {
                (cur + 1) % n
            };
            if let Some(g) = registry.group_at(next) {
                out.write(InspectorUiCommand::ShowGroup(g));
            }
            return;
        }
        if keys.just_pressed(KeyCode::KeyJ) {
            out.write(InspectorUiCommand::ToggleDrawer);
            return;
        }
    }
    // A key a host gave a page.
    if let Some(page) = registry.keyed_pages().find(|(_, c)| c.just_pressed(&keys)) {
        out.write(InspectorUiCommand::Show(page.0));
        return;
    }
    // Undo and redo in the scope of the page. Not while a text is being edited or a curve or a
    // gradient has the focus (they undo their own edits), and not while the node canvas is open:
    // it answers `Cmd+Z` itself with the same `InspectorCommand::Undo(UndoScope::Graph(..))` this
    // sends (prism-az1.71), because its own keys (copy, paste, delete) are there too.
    let canvas_open = nodes_ui.is_some_and(|n| n.canvas_open);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    if (cmd || ctrl) && keys.just_pressed(KeyCode::KeyZ) {
        let focused = focus.as_ref().and_then(|f| f.get());
        let in_text = focused.is_some_and(|e| editables.contains(e));
        let in_editor = focused.is_some_and(|e| {
            editors.contains(e) || parents.iter_ancestors(e).any(|a| editors.contains(a))
        });
        if alt {
            out.write(InspectorUiCommand::Drawer(Some(super::DrawerTab::History)));
        } else if !in_text
            && !in_editor
            && !(ui.panel == crate::panels::Panel::Nodes && canvas_open)
        {
            out.write(if shift {
                InspectorUiCommand::Redo
            } else {
                InspectorUiCommand::Undo
            });
        }
        return;
    }
    if cmd && keys.just_pressed(KeyCode::Comma) {
        out.write(InspectorUiCommand::Settings(true));
        return;
    }
    let editing = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|e| editables.contains(e));
    // (With the node canvas open `?` is the canvas's own shortcuts overlay.)
    let canvas_has_it = ui.panel == crate::panels::Panel::Nodes && canvas_open;
    if shift && !ctrl && !cmd && !editing && !canvas_has_it && keys.just_pressed(KeyCode::Slash) {
        out.write(InspectorUiCommand::Settings(true));
    }
}
