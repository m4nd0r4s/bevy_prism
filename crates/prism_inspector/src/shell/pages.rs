//! The pages: one page of the zone exists at a time (§7.1: "hidden tabs are not spawned", and
//! prism-az1.22: closing frees everything, the first open is not 12 to 24 ms in one frame).
//!
//! Showing a page takes three frames, and a skeleton stands in for it meanwhile (never a
//! half-built panel):
//!
//! 1. the page the previous one gave way to is despawned and a skeleton shows in the host;
//! 2. the page's container is built: the scroll area, the scrollbar, the list (a virtual table)
//!    and the empty details;
//! 3. the page is marked ready: from now on `InspectorUi::list` and `details` answer, and the
//!    panel's own system fills them (a Details panel with collapsed categories is cheap; the
//!    panels that have not moved to Details yet, U4, still build their content in this frame).
//!
//! A page that was despawned and is built again bumps its epoch ([`InspectorUi::epoch`]); a panel
//! system that caches what it built (`Local`) compares the epoch and forgets the cache.
//!
//! The same three frames hold for a page a host registered ([`Page::body`](super::Page::body)):
//! its container is a plain column marked [`HostPageBody`], and the host's function is called with
//! it in frame 3, when the page is ready; leaving the page despawns the container and with it
//! whatever the host built.

use bevy::ecs::template::EntityTemplate;
use bevy::ecs::world::CommandQueue;
use bevy::feathers::controls::FeathersScrollbar;
use bevy::prelude::*;
use bevy::ui_widgets::{ControlOrientation, ScrollArea};

use super::registry::{ItemsSpec, ListSpec, PageBody};
use super::{HostPageBody, PageEntities, PageRegistry, ShellState};
use crate::panels::{self, InspectorUi, Panel};
use crate::theme::PrismTheme;
use crate::widgets::kit::{spawn_item_list, spawn_skeleton};
use crate::widgets::style::{column, row};
use crate::widgets::virtual_table::{RowActivated, spawn_virtual_table};

/// The skeleton's container in the host.
#[derive(Component)]
pub struct PageSkeleton;

/// Moves the pages along: despawns the ones that are not shown, shows a skeleton, builds the
/// container of the wanted page, then lets its panel fill it.
pub(crate) fn drive(world: &mut World) {
    if world.resource::<InspectorUi>().ui.is_none() {
        return;
    }
    let host = world.resource::<InspectorUi>().ui.map(|u| u.host);
    let Some(host) = host else { return };
    let wanted = world.resource::<InspectorUi>().panel;
    // Pages that are not the wanted one go.
    let gone: Vec<Panel> = world
        .resource::<InspectorUi>()
        .pages
        .keys()
        .copied()
        .filter(|p| *p != wanted)
        .collect();
    for p in gone {
        if let Some(page) = world.resource_mut::<InspectorUi>().pages.remove(&p)
            && let Ok(e) = world.get_entity_mut(page.body)
        {
            e.despawn();
        }
    }
    if !world.resource::<PageRegistry>().has_page(wanted) {
        return;
    }
    let state_pending = world.resource::<ShellState>().pending;
    let existing = world.resource::<InspectorUi>().pages.get(&wanted).copied();
    let mut hooks = false;
    match existing {
        None => {
            if state_pending == Some(wanted) {
                // The container, hidden: the skeleton stays until the page can be filled.
                let page = build_page(world, wanted, host);
                world
                    .resource_mut::<InspectorUi>()
                    .pages
                    .insert(wanted, page);
                world.resource_mut::<ShellState>().pending = None;
            } else {
                if world.resource::<ShellState>().skeleton.is_none() {
                    let s = spawn_page_skeleton(world, host);
                    world.resource_mut::<ShellState>().skeleton = Some(s);
                }
                world.resource_mut::<ShellState>().pending = Some(wanted);
            }
        }
        Some(mut page) if !page.ready => {
            page.ready = true;
            world
                .resource_mut::<InspectorUi>()
                .pages
                .insert(wanted, page);
            hooks = true;
            // The page shows, the skeleton goes: never both, never an empty body.
            if let Some(s) = world.resource_mut::<ShellState>().skeleton.take()
                && let Ok(e) = world.get_entity_mut(s)
            {
                e.despawn();
            }
            if let Some(mut n) = world.get_mut::<Node>(page.body) {
                n.display = Display::Flex;
            }
        }
        Some(_) => {}
    }
    {
        let mut ui = world.resource_mut::<InspectorUi>();
        // The shell may have been rebuilt or closed while this ran.
        if ui.ui.is_none() {
            return;
        }
        if hooks {
            ui.bump_epoch(wanted);
        }
    }
    if hooks {
        run_ready_hooks(world, wanted);
    }
}

/// What a page that just became ready runs: a host page's body function (with its container) and
/// the panel's `on_ready`. Shared by the shell's `drive` and by [`crate::mount::mount_panel`].
pub(crate) fn run_ready_hooks(world: &mut World, wanted: Panel) {
    let (body, on_ready) = {
        let reg = world.resource::<PageRegistry>();
        let spec = reg.spec(wanted);
        let build = spec.and_then(|s| match &s.body {
            PageBody::Custom(f) => Some(f.clone()),
            PageBody::ListDetails(_) => None,
        });
        (build, spec.and_then(|s| s.on_ready))
    };
    if let Some(build) = body
        && let Some(page) = world.resource::<InspectorUi>().pages.get(&wanted).copied()
    {
        build(world, page.body);
    }
    if let Some(f) = on_ready {
        f(world);
    }
}

fn spawn_page_skeleton(world: &mut World, host: Entity) -> Entity {
    let theme = world.resource::<PrismTheme>().clone();
    let mut queue = CommandQueue::default();
    let root = {
        let mut c = Commands::new(&mut queue, world);
        let root = c
            .spawn((
                Node {
                    padding: UiRect::all(Val::Px(12.0)),
                    ..column(8.0)
                },
                PageSkeleton,
                ChildOf(host),
                Name::new("page skeleton"),
            ))
            .id();
        for (i, h) in [34.0, 120.0, 72.0].into_iter().enumerate() {
            spawn_skeleton(
                &mut c,
                &theme,
                root,
                format!("shell.skeleton.{i}"),
                Val::Percent(100.0),
                h,
            );
        }
        root
    };
    queue.apply(world);
    root
}

/// Builds the container of page `p` under `host`: for one of Prism's pages the body (a row) with
/// the scroll area (the list and the details) and its scrollbar; for a host's, a plain column the
/// host fills.
pub(crate) fn build_page(world: &mut World, p: Panel, host: Entity) -> PageEntities {
    let registry = world.resource::<PageRegistry>();
    let title = registry.title(p).to_string();
    let list_spec = registry.spec(p).and_then(|s| match &s.body {
        PageBody::ListDetails(l) => Some(l.clone()),
        PageBody::Custom(_) => None,
    });
    let Some(list_spec) = list_spec else {
        return build_custom_page(world, p, host, &title);
    };
    let fonts = world.resource::<PrismTheme>().clone();
    let mut queue = CommandQueue::default();
    let page = {
        let mut c = Commands::new(&mut queue, world);
        let body = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    // `row()` centers: the scroll area must stretch to the body's height.
                    align_items: AlignItems::Stretch,
                    // Hidden until the page is ready: the skeleton shows meanwhile.
                    display: Display::None,
                    ..row(2.0)
                },
                ChildOf(host),
                Name::new(format!("prism_inspector: panel {title}")),
            ))
            .id();
        // Wheel/trackpad scroll (`ScrollArea`) and a Feathers scrollbar (prism-0cz.53).
        let scroll = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    min_height: Val::Px(0.0),
                    padding: UiRect::all(Val::Px(6.0)),
                    overflow: Overflow::scroll_y(),
                    align_items: AlignItems::Stretch,
                    ..column(6.0)
                },
                ScrollArea,
                ChildOf(body),
                Name::new(format!("prism_inspector: scroll {title}")),
            ))
            .id();
        c.spawn_scene(bsn! {
            @FeathersScrollbar {
                @target: {EntityTemplate::from(scroll)},
                @orientation: {ControlOrientation::Vertical},
                @auto_hide: {true},
            }
        })
        .insert((
            Node {
                width: Val::Px(8.0),
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            ChildOf(body),
        ));
        let ListSpec {
            columns,
            widths,
            rows,
            items,
            select,
        } = list_spec;
        let list = match items {
            // The pages on the Details control set have the filterable list.
            Some(ItemsSpec {
                id,
                pillar,
                chips,
                visible,
                noun,
            }) => spawn_item_list(&mut c, &fonts, scroll, id, pillar, chips(), visible, noun),
            None => {
                let list = spawn_virtual_table(&mut c, &fonts, scroll, columns, widths, 0, rows);
                c.entity(list)
                    .observe(move |ev: On<RowActivated>, mut commands: Commands| {
                        let row = ev.row;
                        commands.queue(move |w: &mut World| select(w, row));
                    });
                list
            }
        };
        c.entity(list).insert(panels::PageList(p));
        let details = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    // Natural height: the scroll area scrolls when it does not fit.
                    flex_shrink: 0.0,
                    ..column(4.0)
                },
                ChildOf(scroll),
            ))
            .id();
        PageEntities {
            body,
            scroll,
            list,
            details,
            ready: false,
        }
    };
    queue.apply(world);
    page
}

/// The container of a host's page: a column that fills the host, hidden until ready.
fn build_custom_page(world: &mut World, p: Panel, host: Entity, title: &str) -> PageEntities {
    let body = world
        .spawn((
            Node {
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                min_width: Val::Px(0.0),
                display: Display::None,
                overflow: Overflow::clip(),
                ..column(0.0)
            },
            HostPageBody(p),
            ChildOf(host),
            Name::new(format!("prism_inspector: panel {title}")),
        ))
        .id();
    PageEntities {
        body,
        scroll: body,
        list: body,
        details: body,
        ready: false,
    }
}

/// A page's empty state (§6.1): an icon, what is missing and the next step, in place of a list of
/// blank stripes.
#[derive(Component)]
pub struct PageEmpty;

/// What an empty page says: `(icon, title, sentence)`.
pub fn empty_text(registry: &PageRegistry, p: Panel) -> (crate::fonts::Icon, String, String) {
    registry.empty_text(p)
}

/// Shows the empty state of the page in use while its list has no rows (after the panel has had
/// two frames to fill it), and hides the list's blank stripes meanwhile.
#[allow(clippy::too_many_arguments)]
pub(crate) fn empty_states(
    ui: Res<InspectorUi>,
    registry: Res<PageRegistry>,
    theme: Res<PrismTheme>,
    tables: Query<&crate::widgets::VirtualTable>,
    item_lists: Query<&crate::widgets::kit::ItemList>,
    mut nodes: Query<&mut Node>,
    existing: Query<Entity, With<PageEmpty>>,
    mut commands: Commands,
    mut seen: Local<(u32, u32)>,
) {
    if ui.ui.is_none() {
        return;
    }
    let p = ui.panel;
    let Some(page) = ui.pages.get(&p).copied().filter(|g| g.ready) else {
        *seen = (0, 0);
        return;
    };
    let epoch = ui.epoch(p);
    if seen.0 != epoch {
        *seen = (epoch, 0);
    }
    seen.1 = seen.1.saturating_add(1);
    let empty = tables.get(page.list).is_ok_and(|t| t.rows == 0)
        || item_lists.get(page.list).is_ok_and(|l| l.rows.is_empty());
    let have = existing.iter().next();
    if empty && seen.1 >= 3 && have.is_none() {
        let (icon, title, sentence) = empty_text(&registry, p);
        let root = crate::widgets::kit::spawn_empty_state(
            &mut commands,
            &theme,
            page.scroll,
            format!("shell.empty.{}", p.id().to_ascii_lowercase()),
            icon,
            &title,
            &sentence,
            None,
        );
        commands.entity(root).insert(PageEmpty);
        // Right under the list, above the details.
        commands.entity(page.scroll).insert_children(1, &[root]);
        if let Ok(mut n) = nodes.get_mut(page.list) {
            n.display = Display::None;
        }
    } else if !empty && let Some(e) = have {
        commands.entity(e).despawn();
        if let Ok(mut n) = nodes.get_mut(page.list) {
            n.display = Display::Flex;
        }
    }
}
