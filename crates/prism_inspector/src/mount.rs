//! Mounting one panel into a node the host made, without the shell (spike P0 of the Studio,
//! `docs/spikes/studio-p0.md`).
//!
//! The shell (zone, tab strip, status bar, palette) is what normally builds a page: it makes the
//! container, marks the page ready and calls the panel's hooks. [`mount_panel`] does the same for a
//! container the host owns, so a host that does not add the shell (no `F12`, no zone) can still show
//! Materials, Compute, Buffers... in a dock tab. It is a sketch: one panel at a time (the panels
//! are singletons, `InspectorUi.panel` is "the current page"), no state codec, no messages.
//!
//! ```ignore
//! let body = world.spawn(Node { flex_grow: 1.0, ..default() }).id(); // the host's rect
//! mount_panel(world, Panel::Materials, body);
//! // later: unmount_panel(world, Panel::Materials);
//! ```

use bevy::prelude::*;

use crate::panels::{InspectorUi, Panel};
use crate::shell::{PageRegistry, ShellState};

/// Builds `panel`'s page under `parent` (a host node) and marks it ready, so the panel's systems
/// fill it from the next frame on. Returns the page's body entity, or `None` if the panel is not
/// registered. Needs `InspectorPlugin` for the registry, services and systems, but not the shell:
/// the host never opens it (`set_open`, `F12`).
pub fn mount_panel(world: &mut World, panel: Panel, parent: Entity) -> Option<Entity> {
    if !world.resource::<PageRegistry>().has_page(panel) {
        return None;
    }
    unmount_panel(world, panel);
    let mut page = crate::shell::pages::build_page(world, panel, parent);
    page.ready = true;
    if let Some(mut n) = world.get_mut::<Node>(page.body) {
        n.display = Display::Flex;
    }
    {
        let mut ui = world.resource_mut::<InspectorUi>();
        ui.pages.insert(panel, page);
        ui.bump_epoch(panel);
        ui.panel = panel;
        ui.hosted = true;
        ui.open = true;
    }
    crate::shell::pages::run_ready_hooks(world, panel);
    // The model refreshes only while the inspector is "enabled" (what `set_open` flips).
    world
        .resource_mut::<prism_inspector_core::InspectorEnabled>()
        .0 = true;
    world.resource_mut::<ShellState>().pending = None;
    world.resource_mut::<crate::widgets::kit::KitGate>().0 = true;
    Some(page.body)
}

/// Despawns the page [`mount_panel`] built. The panel keeps its model; mounting again rebuilds.
pub fn unmount_panel(world: &mut World, panel: Panel) {
    let page = world.resource_mut::<InspectorUi>().pages.remove(&panel);
    if let Some(page) = page
        && let Ok(e) = world.get_entity_mut(page.body)
    {
        e.despawn();
    }
    let mut ui = world.resource_mut::<InspectorUi>();
    if ui.pages.is_empty() {
        ui.hosted = false;
        ui.open = false;
        world
            .resource_mut::<prism_inspector_core::InspectorEnabled>()
            .0 = false;
    }
}
