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

use bevy::ecs::template::EntityTemplate;
use bevy::ecs::world::CommandQueue;
use bevy::feathers::controls::FeathersScrollbar;
use bevy::prelude::*;
use bevy::ui_widgets::{ControlOrientation, ScrollArea};

use super::{PageEntities, ShellState};
use crate::panels::{self, InspectorUi, LIST_ROWS, Panel};
use crate::theme::{Pillar, PrismTheme};
use crate::widgets::kit::{spawn_item_list, spawn_skeleton};
use crate::widgets::style::{column, row};
use crate::widgets::virtual_table::{RowActivated, spawn_virtual_table};

/// The skeleton's container in the host.
#[derive(Component)]
pub struct PageSkeleton;

/// Moves the pages along: despawns the ones that are not shown, shows a skeleton, builds the
/// container of the wanted page, then lets its panel fill it.
pub(crate) fn drive(world: &mut World) {
    let Some(mut ents) = world.resource::<InspectorUi>().ui else {
        return;
    };
    let wanted = world.resource::<InspectorUi>().panel;
    // Pages that are not the wanted one go.
    for p in Panel::ALL {
        if p != wanted
            && let Some(page) = ents.pages[p.index()].take()
            && let Ok(e) = world.get_entity_mut(page.body)
        {
            e.despawn();
        }
    }
    let state_pending = world.resource::<ShellState>().pending;
    let mut hooks = false;
    match ents.pages[wanted.index()] {
        None => {
            if state_pending == Some(wanted) {
                // The container, hidden: the skeleton stays until the page can be filled.
                let page = build_page(world, wanted, ents.host);
                ents.pages[wanted.index()] = Some(page);
                world.resource_mut::<ShellState>().pending = None;
            } else {
                if world.resource::<ShellState>().skeleton.is_none() {
                    let s = spawn_page_skeleton(world, ents.host);
                    world.resource_mut::<ShellState>().skeleton = Some(s);
                }
                world.resource_mut::<ShellState>().pending = Some(wanted);
            }
        }
        Some(mut page) if !page.ready => {
            page.ready = true;
            ents.pages[wanted.index()] = Some(page);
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
        ui.ui = Some(ents);
        if hooks {
            ui.bump_epoch(wanted);
        }
    }
    if hooks {
        match wanted {
            Panel::Graph => panels::graph::attach(world),
            Panel::Nodes => panels::nodes::attach(world),
            _ => {}
        }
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

/// Builds the container of page `p` under `host`: the body (a row) with the scroll area (the list
/// and the details) and its scrollbar.
pub(crate) fn build_page(world: &mut World, p: Panel, host: Entity) -> PageEntities {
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
                Name::new(format!("prism_inspector: panel {}", p.title())),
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
                Name::new(format!("prism_inspector: scroll {}", p.title())),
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
        let (cols, widths) = panels::list_columns(p);
        let rows = match p {
            Panel::Graph => 4,
            // A handful of module assets: the fields need the room.
            Panel::Particles | Panel::Vfx => 3,
            _ => LIST_ROWS,
        };
        let list = match p {
            // The two panels on the Details control set have the filterable list.
            Panel::Materials => spawn_item_list(
                &mut c,
                &fonts,
                scroll,
                "materials.list",
                Pillar::Materials,
                panels::materials::list_chips(),
                5,
                "materials",
            ),
            Panel::Particles => spawn_item_list(
                &mut c,
                &fonts,
                scroll,
                "particles.list",
                Pillar::Vfx,
                panels::particles::list_chips(),
                4,
                "modules",
            ),
            // The Graphs list (U7): the same list as Materials'.
            Panel::Nodes => spawn_item_list(
                &mut c,
                &fonts,
                scroll,
                "graphs.list",
                Pillar::Graph,
                panels::nodes::graphs::list_chips(),
                6,
                "graphs",
            ),
            _ => {
                let list = spawn_virtual_table(&mut c, &fonts, scroll, cols, widths, 0, rows);
                c.entity(list)
                    .observe(move |ev: On<RowActivated>, mut commands: Commands| {
                        let row = ev.row;
                        commands.queue(move |w: &mut World| panels::select_row(w, p, row));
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

/// A page's empty state (§6.1): an icon, what is missing and the next step, in place of a list of
/// blank stripes.
#[derive(Component)]
pub struct PageEmpty;

/// What an empty page says: `(icon, title, sentence)`.
pub fn empty_text(p: Panel) -> (crate::fonts::Icon, &'static str, &'static str) {
    use crate::fonts::Icon;
    match p {
        Panel::Materials => (
            Icon::Materials,
            "No materials yet",
            "Register one with add_surface_material_asset::<T>() or load a .mat.ron.",
        ),
        Panel::Compute => (
            Icon::Compute,
            "No compute jobs are running",
            "Jobs appear when a Dispatch entity exists.",
        ),
        Panel::Buffers => (
            Icon::Buffers,
            "No buffers",
            "Buffers made through GpuAssets show up here.",
        ),
        Panel::Textures => (
            Icon::Textures,
            "No textures",
            "Images in the asset store show up here.",
        ),
        Panel::Graph => (
            Icon::Dependencies,
            "Nothing scheduled this frame",
            "Jobs and the materials that read their buffers are drawn here.",
        ),
        Panel::Nodes => (
            Icon::Nodes,
            "No graph open",
            "Open a .pgraph or start a new one.",
        ),
        Panel::Errors => (
            Icon::Success,
            "No problems",
            "Shaders, pipelines, GPU and jobs are being watched.",
        ),
        Panel::Particles => (
            Icon::Vfx,
            "No particle modules registered",
            "Register one with add_particle_module::<M>().",
        ),
        Panel::Vfx => (
            Icon::Vfx,
            "No effects are playing",
            "Spawn a VfxPlayer or an emitter.",
        ),
    }
}

/// Shows the empty state of the page in use while its list has no rows (after the panel has had
/// two frames to fill it), and hides the list's blank stripes meanwhile.
#[allow(clippy::too_many_arguments)]
pub(crate) fn empty_states(
    ui: Res<InspectorUi>,
    theme: Res<PrismTheme>,
    tables: Query<&crate::widgets::VirtualTable>,
    item_lists: Query<&crate::widgets::kit::ItemList>,
    mut nodes: Query<&mut Node>,
    existing: Query<Entity, With<PageEmpty>>,
    mut commands: Commands,
    mut seen: Local<(u32, u32)>,
) {
    let Some(ents) = ui.ui else { return };
    let p = ui.panel;
    let Some(page) = ents.pages[p.index()].filter(|g| g.ready) else {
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
        let (icon, title, sentence) = empty_text(p);
        let root = crate::widgets::kit::spawn_empty_state(
            &mut commands,
            &theme,
            page.scroll,
            format!("shell.empty.{}", p.title().to_ascii_lowercase()),
            icon,
            title,
            sentence,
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
