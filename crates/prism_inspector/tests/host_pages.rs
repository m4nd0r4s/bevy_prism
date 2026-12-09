//! Host pages (session U8s, prism-az1.100): a host application registers its own pages and groups
//! with the shell, with no change in Prism. A page of the host shows in the tab strip, opens by
//! its shortcut, by `Ctrl+N` and from the palette, is built lazily behind the skeleton and freed
//! when left or when the inspector closes, and is remembered in `.prism/ui.ron`; the layout files
//! of the older form still load.
//!
//!   cargo test -p prism_inspector --test host_pages

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use prism_inspector::fonts::Icon;
use prism_inspector::shell::strip::{Badge, ShellTab, TabParts};
use prism_inspector::shell::{
    Group, GroupSpec, HostPageBody, Page, PageRegistry, PageStatus, RegisterPage, ShellLayout,
};
use prism_inspector::testing::{TestId, UiConfig, UiDriver};
use prism_inspector::theme::UiPrefs;
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::{HistoryView, HostHistory, RegisterHostHistory};

const WINDOW: Vec2 = Vec2::new(1600.0, 900.0);
const DOC: &str = "studio.doc";
const HIERARCHY: Panel = Panel::new("studio.hierarchy");
const CONSOLE: Panel = Panel::new("studio.console");

/// The host's document: a stack of labels, a position, and a log of what the shell asked.
#[derive(Resource, Default)]
struct Doc {
    labels: Vec<String>,
    applied: usize,
    log: Vec<String>,
}

struct DocHistory;

impl HostHistory for DocHistory {
    fn title(&self, w: &World) -> String {
        format!("{} steps", w.resource::<Doc>().labels.len())
    }
    fn view(&self, w: &World) -> HistoryView {
        let d = w.resource::<Doc>();
        HistoryView {
            labels: d.labels.clone(),
            applied: d.applied,
        }
    }
    fn undo(&self, w: &mut World) {
        let mut d = w.resource_mut::<Doc>();
        d.applied = d.applied.saturating_sub(1);
        d.log.push("undo".into());
    }
    fn redo(&self, w: &mut World) {
        let mut d = w.resource_mut::<Doc>();
        d.applied = (d.applied + 1).min(d.labels.len());
        d.log.push("redo".into());
    }
    fn jump_to(&self, w: &mut World, applied: usize) {
        let mut d = w.resource_mut::<Doc>();
        d.applied = applied.min(d.labels.len());
        d.log.push(format!("jump {applied}"));
    }
}

/// The inspector with a host group (`Studio`, one page), and a host page in Prism's Compute group.
fn rig(name: &str, builds: Arc<AtomicUsize>) -> Option<UiDriver> {
    UiDriver::new(
        name,
        UiConfig {
            size: WINDOW,
            ..default()
        },
        move |app| {
            // The host registers before the inspector exists: Prism's pages still come first.
            app.init_resource::<Doc>()
                .add_systems(
                    Update,
                    |mut clicked: MessageReader<prism_inspector::shell::StatusItemClicked>,
                     mut doc: ResMut<Doc>| {
                        for m in clicked.read() {
                            doc.log.push(format!("clicked {}", m.id));
                        }
                    },
                )
                .register_host_history(DOC, DocHistory)
                .register_group(GroupSpec::new("studio", "Studio", Icon::Tree))
                .register_page(
                    Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
                        .icon(Icon::Tree)
                        .history(DOC)
                        .shortcut("Ctrl+Shift+H")
                        .body(move |world, body| {
                            builds.fetch_add(1, Ordering::Relaxed);
                            world.spawn((
                                Text::new("the scene tree"),
                                TestId::new("host.hello"),
                                ChildOf(body),
                            ));
                        }),
                )
                .add_plugins(InspectorPlugin)
                // After the plugin too, and into a group of Prism's.
                .register_page(
                    Page::new("studio.console", "Console", Group::Compute)
                        .icon(Icon::Terminal)
                        .body(|world, body| {
                            world.spawn((
                                Text::new("the console"),
                                TestId::new("host.console"),
                                ChildOf(body),
                            ));
                        }),
                );
        },
    )
}

fn panel(ui: &UiDriver) -> Panel {
    ui.world().resource::<InspectorUi>().panel
}

fn bodies(ui: &mut UiDriver) -> usize {
    let w = ui.world_mut();
    w.query_filtered::<(), With<HostPageBody>>().iter(w).count()
}

fn open(ui: &mut UiDriver) {
    ui.world_mut().write_message(InspectorUiCommand::Open(true));
    ui.wait_frames(6);
}

fn tab_titles(ui: &mut UiDriver) -> Vec<String> {
    let w = ui.world_mut();
    let tabs = w.resource::<InspectorUi>().tabs().unwrap();
    let kids: Vec<Entity> = w.get::<Children>(tabs).unwrap().iter().collect();
    kids.into_iter()
        .filter_map(|t| w.get::<ShellTab>(t).map(|s| s.0))
        .map(|g| w.resource::<PageRegistry>().group_title(g).to_string())
        .collect()
}

#[test]
fn a_host_group_is_a_tab_after_prisms_six_and_opens_by_key_and_by_palette() {
    let builds = Arc::new(AtomicUsize::new(0));
    let Some(mut ui) = rig("host_pages_open", builds.clone()) else {
        return;
    };
    open(&mut ui);
    // (At a 520 px zone the seventh tab is behind the "…" button: a wider zone shows it.)
    ui.world_mut()
        .write_message(InspectorUiCommand::ZoneWidth(720.0));
    ui.wait_frames(8);
    assert_eq!(
        tab_titles(&mut ui),
        [
            "Materials",
            "Textures",
            "Compute",
            "Nodes",
            "VFX",
            "Problems",
            "Studio"
        ]
    );
    // Lazy: nothing of the host's page exists until it is shown.
    assert_eq!(builds.load(Ordering::Relaxed), 0);
    assert_eq!(bodies(&mut ui), 0);
    ui.click("shell.tab.studio");
    ui.wait_until("the host page", 60, |w| {
        w.resource::<InspectorUi>().panel == HIERARCHY
    });
    ui.wait_frames(8);
    assert_eq!(builds.load(Ordering::Relaxed), 1);
    assert_eq!(ui.text("host.hello"), "the scene tree");
    assert_eq!(bodies(&mut ui), 1);

    // Ctrl+7 is the seventh group, the page's own chord opens it too.
    ui.key_with(KeyCode::Digit1, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    assert_eq!(panel(&ui), Panel::Materials);
    assert_eq!(bodies(&mut ui), 0, "leaving the page frees it");
    ui.key_with(KeyCode::Digit7, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    assert_eq!(panel(&ui), HIERARCHY, "Ctrl+7");
    ui.key_with(KeyCode::Digit1, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    ui.key_with(KeyCode::KeyH, &[KeyCode::ControlLeft, KeyCode::ShiftLeft]);
    ui.wait_frames(8);
    assert_eq!(panel(&ui), HIERARCHY, "Ctrl+Shift+H");
    assert_eq!(builds.load(Ordering::Relaxed), 3, "built again each time");

    // The palette finds it and runs it.
    ui.key_with(KeyCode::Digit1, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    ui.key_with(KeyCode::KeyK, &[KeyCode::ControlLeft]);
    ui.wait_frames(3);
    ui.type_text("Open panel: Studio");
    ui.wait_frames(3);
    ui.key(KeyCode::Enter);
    ui.wait_frames(8);
    assert_eq!(panel(&ui), HIERARCHY, "from the palette");

    // Ctrl+Tab goes round the seven groups.
    ui.key_with(KeyCode::Tab, &[KeyCode::ControlLeft]);
    ui.wait_frames(6);
    assert_eq!(panel(&ui), Panel::Materials, "after the last, the first");
    ui.key_with(KeyCode::Tab, &[KeyCode::ControlLeft, KeyCode::ShiftLeft]);
    ui.wait_frames(6);
    assert_eq!(panel(&ui), HIERARCHY, "before the first, the last");
}

#[test]
fn a_host_page_in_a_prism_group_is_a_sub_tab_with_a_palette_command() {
    let Some(mut ui) = rig("host_pages_sub", Arc::new(AtomicUsize::new(0))) else {
        return;
    };
    open(&mut ui);
    ui.key_with(KeyCode::Digit3, &[KeyCode::ControlLeft]);
    ui.wait_frames(6);
    assert_eq!(panel(&ui), Panel::Compute);
    // Four sub-tabs now: Jobs, Buffers, Dependencies and the host's Console.
    ui.click("shell.subtab.3");
    ui.wait_until("the console", 60, |w| {
        w.resource::<InspectorUi>().panel == CONSOLE
    });
    ui.wait_frames(8);
    assert_eq!(ui.text("host.console"), "the console");
    // The group remembers it, and Ctrl+3 comes back to it.
    ui.key_with(KeyCode::Digit1, &[KeyCode::ControlLeft]);
    ui.wait_frames(6);
    ui.key_with(KeyCode::Digit3, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    assert_eq!(panel(&ui), CONSOLE);
    // The palette lists it as `Group: Page`.
    ui.key_with(KeyCode::KeyK, &[KeyCode::ControlLeft]);
    ui.wait_frames(3);
    ui.type_text("Compute: Console");
    ui.wait_frames(3);
    ui.key(KeyCode::Enter);
    ui.wait_frames(6);
    assert_eq!(panel(&ui), CONSOLE);
}

#[test]
fn a_host_page_is_freed_when_the_inspector_closes_and_badges_and_selection_show() {
    let builds = Arc::new(AtomicUsize::new(0));
    let Some(mut ui) = rig("host_pages_free", builds.clone()) else {
        return;
    };
    open(&mut ui);
    let before = ui.entity_count();
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(HIERARCHY));
    ui.wait_frames(10);
    assert_eq!(bodies(&mut ui), 1);
    // The host's badge on its tab, and its selection in the breadcrumb.
    {
        let mut status = ui.world_mut().resource_mut::<PageStatus>();
        status.set_badge(Group::new("studio"), Badge::Count(3, true));
        status.set_selection(HIERARCHY, "Cube");
    }
    ui.wait_frames(4);
    {
        let w = ui.world_mut();
        let tab = w
            .query::<(Entity, &ShellTab)>()
            .iter(w)
            .find(|(_, t)| t.0 == Group::new("studio"))
            .map(|(e, _)| e)
            .unwrap();
        let parts = *w.get::<TabParts>(tab).unwrap();
        assert_ne!(w.get::<Node>(parts.badge).unwrap().display, Display::None);
        assert_eq!(w.get::<Text>(parts.badge).unwrap().0, "3");
    }
    assert_eq!(ui.text("shell.crumb.selection"), "Cube");
    assert_eq!(ui.text("shell.crumb.group"), "Studio");
    // Closed is free: no host body, no shell, no more entities than there were closed.
    ui.world_mut()
        .write_message(InspectorUiCommand::Open(false));
    ui.wait_frames(6);
    assert_eq!(bodies(&mut ui), 0);
    assert!(
        ui.world().resource::<InspectorUi>().root().is_none(),
        "the shell is gone"
    );
    assert!(
        ui.entity_count() < before,
        "the zone and the page are freed"
    );
    // Opened again on the same page: built again, once.
    ui.world_mut().write_message(InspectorUiCommand::Open(true));
    ui.wait_frames(10);
    assert_eq!(panel(&ui), HIERARCHY);
    assert_eq!(bodies(&mut ui), 1);
    assert_eq!(builds.load(Ordering::Relaxed), 2);
}

#[test]
fn registering_while_the_inspector_is_open_makes_the_tab_strip_again() {
    let Some(mut ui) = rig("host_pages_late", Arc::new(AtomicUsize::new(0))) else {
        return;
    };
    open(&mut ui);
    assert_eq!(tab_titles(&mut ui).len(), 7);
    prism_inspector::shell::registry::register_group_in(
        ui.world_mut(),
        GroupSpec::new("studio.build", "Build", Icon::Cube),
    );
    prism_inspector::shell::registry::register_page_in(
        ui.world_mut(),
        Page::new("studio.build", "Build", Group::new("studio.build")),
    );
    ui.wait_frames(8);
    assert_eq!(tab_titles(&mut ui).len(), 8);
    assert_eq!(tab_titles(&mut ui).last().unwrap(), "Build");
    ui.key_with(KeyCode::Digit8, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    assert_eq!(panel(&ui), Panel::new("studio.build"));
}

#[test]
fn the_sub_tab_and_the_last_page_of_a_host_are_persisted() {
    let Some(mut ui) = rig("host_pages_persist", Arc::new(AtomicUsize::new(0))) else {
        return;
    };
    open(&mut ui);
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(CONSOLE));
    ui.wait_frames(8);
    // What the shell writes to `.prism/ui.ron` (300 ms after the last change)...
    let registry = ui.world().resource::<PageRegistry>().clone();
    let layout = ui.world().resource::<ShellLayout>().clone();
    let mut prefs = UiPrefs::default();
    layout.write_prefs(&mut prefs, CONSOLE, &registry);
    assert_eq!(prefs.last_panel, "studio.console");
    assert_eq!(prefs.sub_tabs.get("Compute").unwrap(), "studio.console");
    assert_eq!(prefs.sub_tabs.get("studio").unwrap(), "studio.hierarchy");
    // ...and the next run reads back.
    let saved = UiPrefs::from_ron(&prefs.to_ron()).unwrap();
    let back = ShellLayout::from_prefs(&saved, &registry);
    assert_eq!(back.sub_tab(Group::Compute, &registry), Some(CONSOLE));
    // A run in which the host registers late (the layout was read before): the saved page is taken
    // when it appears, and until then the group opens on its first page.
    let bare = PageRegistry::default();
    let mut early = ShellLayout::from_prefs(&saved, &bare);
    assert_eq!(early.sub_tab(Group::Compute, &bare), Some(Panel::Compute));
    early.adopt_sub_tabs(&saved, &registry);
    assert_eq!(early.sub_tab(Group::Compute, &registry), Some(CONSOLE));
    // A page the host no longer registers is ignored, and kept in the file.
    let mut rewritten = saved.clone();
    back.write_prefs(&mut rewritten, Panel::Compute, &bare);
    assert_eq!(rewritten.sub_tabs.get("Compute").unwrap(), "studio.console");
    assert_eq!(
        rewritten.sub_tabs.get("studio").unwrap(),
        "studio.hierarchy"
    );
}

/// A file of the form before the registry (a title for the group, a title for the page) loads as
/// it did.
#[test]
fn a_layout_file_of_the_older_form_still_loads() {
    let old = r#"(
        zone_width: 640.0,
        last_panel: "Buffers",
        sub_tabs: {"Compute": "Buffers", "VFX": "Particles", "Problems": "Errors", "Nodes": "Nope"},
    )"#;
    let prefs = UiPrefs::from_ron(old).unwrap();
    let registry = PageRegistry::default();
    let layout = ShellLayout::from_prefs(&prefs, &registry);
    assert_eq!(layout.width, 640.0);
    assert_eq!(
        layout.sub_tab(Group::Compute, &registry),
        Some(Panel::Buffers)
    );
    assert_eq!(
        layout.sub_tab(Group::Vfx, &registry),
        Some(Panel::Particles)
    );
    assert_eq!(
        layout.sub_tab(Group::Problems, &registry),
        Some(Panel::Errors)
    );
    // A name no page answers to leaves the group on its first page.
    assert_eq!(layout.sub_tab(Group::Nodes, &registry), Some(Panel::Nodes));
    // A page of another group under this group's name is not taken.
    let crossed = UiPrefs::from_ron(r#"(sub_tabs: {"Compute": "Particles"})"#).unwrap();
    let l = ShellLayout::from_prefs(&crossed, &registry);
    assert_eq!(l.sub_tab(Group::Compute, &registry), Some(Panel::Compute));
    // Titles in lower case (a hand-edited file) answer too.
    let lower = UiPrefs::from_ron(r#"(sub_tabs: {"compute": "buffers"})"#).unwrap();
    let l = ShellLayout::from_prefs(&lower, &registry);
    assert_eq!(l.sub_tab(Group::Compute, &registry), Some(Panel::Buffers));
    // And what it writes is the same form.
    let mut out = UiPrefs::default();
    layout.write_prefs(&mut out, Panel::Buffers, &registry);
    assert_eq!(out.last_panel, "Buffers");
    assert_eq!(out.sub_tabs.get("Compute").unwrap(), "Buffers");
}

/// The Materials page does not list the editor's own `StandardMaterial`s (`EditorAssets`): a host
/// that draws pick proxies and gizmos in the same world keeps them out of the author's list.
#[test]
fn the_materials_page_leaves_out_the_editors_own_materials() {
    let Some(mut ui) = rig("host_pages_editor_assets", Arc::new(AtomicUsize::new(0))) else {
        return;
    };
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    ui.wait_until("the page", 60, |w| {
        w.resource::<InspectorUi>().list(Panel::Materials).is_some()
    });
    let rows = |ui: &mut UiDriver| {
        ui.wait_frames(6);
        let list = ui
            .world()
            .resource::<InspectorUi>()
            .list(Panel::Materials)
            .unwrap();
        ui.world()
            .get::<prism_inspector::widgets::kit::ItemList>(list)
            .unwrap()
            .rows
            .len()
    };
    let base = rows(&mut ui);
    let w = ui.world_mut();
    let mut editor = w
        .remove_resource::<prism_gpu::EditorAssets>()
        .unwrap_or_default();
    let game = w
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    let _proxy = editor.add(
        &mut w.resource_mut::<Assets<StandardMaterial>>(),
        StandardMaterial::default(),
    );
    w.insert_resource(editor);
    assert_eq!(
        rows(&mut ui),
        base + 1,
        "the game's material, not the editor's"
    );
    drop(game);
}

// ---- host status items (session U8t, prism-az1.118) ---------------------------------------------

use prism_inspector::shell::host_status::HostSpinner;
use prism_inspector::shell::{HostStatus, StatusItem, StatusTone};

fn status_rig(name: &str) -> Option<UiDriver> {
    let mut ui = rig(name, Arc::new(AtomicUsize::new(0)))?;
    open(&mut ui);
    Some(ui)
}

/// A host sets an item and it shows in the status bar's middle, updates in place, is a button when
/// it has a click, and goes away on `remove`; the bar is never made again.
#[test]
fn a_host_status_item_shows_updates_clicks_and_goes_away() {
    let Some(mut ui) = status_rig("host_status_item") else {
        return;
    };
    let bar = ui.world().resource::<InspectorUi>().status_bar().unwrap();
    ui.world_mut().resource_mut::<HostStatus>().set(
        StatusItem::new("studio.build", "Build: 1 error")
            .icon(Icon::Error)
            .tone(StatusTone::Error)
            .tooltip("Build", "The last build failed.")
            .opens(HIERARCHY),
    );
    ui.wait_frames(4);
    assert!(
        ui.text("shell.status.host.studio.build")
            .ends_with("Build: 1 error")
    );
    // In the middle zone: after the left items, before the errors on the right.
    let item = ui.rect("shell.status.host.studio.build");
    let errors = ui.rect("shell.status.errors");
    let mode = ui.rect("shell.status.mode");
    assert!(
        mode.max.x < item.min.x && item.max.x < errors.min.x,
        "{item:?}"
    );
    assert_eq!(item.height(), 24.0, "a 24 px target");
    // It is a button with a tooltip and a pointer cursor.
    ui.hover("shell.status.host.studio.build");
    ui.wait_frames(2);
    assert_eq!(ui.cursor(), Some(bevy::window::SystemCursorIcon::Pointer));

    // An update changes the text and the tone in place: the same entity.
    let e = ui.find("shell.status.host.studio.build");
    ui.world_mut().resource_mut::<HostStatus>().set(
        StatusItem::new("studio.build", "Build: 2 errors")
            .icon(Icon::Error)
            .tone(StatusTone::Error)
            .tooltip("Build", "The last build failed.")
            .opens(HIERARCHY),
    );
    ui.wait_frames(3);
    assert!(
        ui.text("shell.status.host.studio.build")
            .ends_with("Build: 2 errors")
    );
    assert_eq!(ui.find("shell.status.host.studio.build"), e);

    // A click writes the message and opens the page.
    ui.click("shell.status.host.studio.build");
    ui.wait_frames(8);
    assert_eq!(ui.world().resource::<Doc>().log, ["clicked studio.build"]);
    assert_eq!(panel(&ui), HIERARCHY);

    // Gone.
    ui.world_mut()
        .resource_mut::<HostStatus>()
        .remove("studio.build");
    ui.wait_frames(3);
    assert!(
        ui.world().get_entity(e).is_err(),
        "the item's entity is despawned"
    );
    assert_eq!(
        ui.world().resource::<InspectorUi>().status_bar().unwrap(),
        bar,
        "the bar was not made again"
    );
}

/// Items keep their `order`, a busy one spins (and asks for redraws), a still one does not, and
/// setting the same item every frame writes nothing.
#[test]
fn host_status_items_are_ordered_busy_ones_spin_and_an_idle_set_is_free() {
    use bevy::window::RequestRedraw;
    let Some(mut ui) = status_rig("host_status_busy") else {
        return;
    };
    {
        let mut s = ui.world_mut().resource_mut::<HostStatus>();
        s.set(StatusItem::new("b", "second").order(5));
        s.set(
            StatusItem::new("a", "Building… 40%")
                .tone(StatusTone::Busy)
                .order(1),
        );
        s.set(StatusItem::new("c", "third").order(5));
    }
    ui.wait_frames(4);
    let (a, b, c) = (
        ui.rect("shell.status.host.a"),
        ui.rect("shell.status.host.b"),
        ui.rect("shell.status.host.c"),
    );
    assert!(
        a.max.x <= b.min.x && b.max.x <= c.min.x,
        "ordered a, b, c: {a:?} {b:?} {c:?}"
    );
    // The busy item's icon turns, and the loop is asked to draw while it does.
    let spinner = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        let e = w
            .query_filtered::<Entity, With<HostSpinner>>()
            .iter(w)
            .next();
        e.map(|e| w.get::<UiTransform>(e).unwrap().rotation)
    };
    let first = spinner(&mut ui).expect("a spinner");
    ui.wait_frames(5);
    let later = spinner(&mut ui).expect("still a spinner");
    assert_ne!(first, later, "it turns");
    let redraws = {
        let m = ui.world().resource::<Messages<RequestRedraw>>();
        m.iter_current_update_messages().count()
    };
    assert!(redraws > 0, "a spinner asks the loop for frames");
    // Not busy any more: no spinner, no redraw requests.
    ui.world_mut()
        .resource_mut::<HostStatus>()
        .set(StatusItem::new("a", "Built").tone(StatusTone::Ok).order(1));
    ui.wait_frames(4);
    assert!(spinner(&mut ui).is_none());
    ui.wait_frames(2);
    let m = ui.world().resource::<Messages<RequestRedraw>>();
    assert_eq!(m.iter_current_update_messages().count(), 0);

    // An idle `set` of the same items every frame changes nothing: no new generation, and the
    // item's text component is not touched.
    let text = {
        let w = ui.world_mut();
        w.query::<(Entity, &Text)>()
            .iter(w)
            .find(|(_, t)| t.0 == "second")
            .map(|(e, _)| e)
            .unwrap()
    };
    let changed = |ui: &UiDriver| {
        ui.world()
            .entity(text)
            .get_change_ticks::<Text>()
            .unwrap()
            .changed
    };
    let (generation, tick) = (
        ui.world().resource::<HostStatus>().generation(),
        changed(&ui),
    );
    for _ in 0..6 {
        ui.world_mut()
            .resource_mut::<HostStatus>()
            .set(StatusItem::new("b", "second").order(5));
        ui.wait_frames(1);
    }
    assert_eq!(ui.world().resource::<HostStatus>().generation(), generation);
    assert_eq!(changed(&ui), tick, "an idle set writes nothing");
}

/// A host command by id runs from an item's click.
#[test]
fn a_host_status_item_can_run_a_palette_command() {
    let Some(mut ui) = status_rig("host_status_command") else {
        return;
    };
    ui.world_mut()
        .resource_mut::<prism_inspector::shell::commands::CommandRegistry>()
        .add(prism_inspector::shell::commands::Command::new(
            "host.ping",
            "Ping",
            |w| w.resource_mut::<Doc>().log.push("ping".into()),
        ));
    ui.world_mut()
        .resource_mut::<HostStatus>()
        .set(StatusItem::new("p", "Ping").runs("host.ping"));
    ui.wait_frames(4);
    ui.click("shell.status.host.p");
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Doc>().log, ["ping", "clicked p"]);
}

// ---- host undo ---------------------------------------------------------------------------------

use prism_inspector::shell::DrawerTab;
use prism_inspector::shell::history::HistoryState;
use prism_inspector_core::UndoScope;

/// `Cmd+Z` and `Cmd+Shift+Z` on a page that names a host history call the host's stack; the History
/// tab lists the host's labels (newest first) and a click jumps; another page's scope is not the
/// host's.
#[test]
fn cmd_z_on_a_host_page_calls_the_host_stack_and_the_history_tab_lists_it() {
    let Some(mut ui) = status_rig("host_undo") else {
        return;
    };
    {
        let mut d = ui.world_mut().resource_mut::<Doc>();
        d.labels = vec!["Set a".into(), "Set b".into(), "Insert c".into()];
        d.applied = 3;
    }
    ui.world_mut()
        .write_message(InspectorUiCommand::Show(HIERARCHY));
    ui.wait_frames(10);
    {
        let h = ui.world().resource::<HistoryState>();
        assert_eq!(h.scope, UndoScope::Host(DOC.into()));
        assert_eq!(h.view.labels, ["Set a", "Set b", "Insert c"]);
        assert_eq!(h.title, "3 steps");
    }
    let cmd = KeyCode::SuperLeft;
    ui.key_with(KeyCode::KeyZ, &[cmd]);
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Doc>().applied, 2);
    assert_eq!(ui.world().resource::<HistoryState>().view.applied, 2);
    ui.key_with(KeyCode::KeyZ, &[cmd, KeyCode::ShiftLeft]);
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Doc>().applied, 3);
    assert_eq!(ui.world().resource::<Doc>().log, ["undo", "redo"]);

    // The History tab (Cmd+Alt+Z): the host's labels, a click jumps.
    ui.key_with(KeyCode::KeyZ, &[cmd, KeyCode::AltLeft]);
    ui.wait_frames(6);
    assert_eq!(
        ui.world()
            .resource::<prism_inspector::shell::ShellLayout>()
            .drawer_tab,
        DrawerTab::History
    );
    for n in 0..=3 {
        ui.find(&format!("shell.drawer.history.step.{n}"));
    }
    assert_eq!(
        ui.text("shell.drawer.history.scope"),
        "Document · 3 steps",
        "the header names the host's title"
    );
    ui.click("shell.drawer.history.step.1");
    ui.wait_frames(6);
    assert_eq!(ui.world().resource::<Doc>().applied, 1);
    assert_eq!(
        ui.world().resource::<Doc>().log.last().unwrap(),
        "jump 1",
        "one jump, not three undos"
    );

    // The undo button of the header is the host's too (the palette's `Undo` command).
    assert!(
        prism_inspector::shell::commands::resolve(ui.world_mut())
            .iter()
            .any(|c| c.id == "edit.undo")
    );

    // On a page that names no history the scope is Prism's, and the host's stack is not touched.
    ui.key_with(KeyCode::Digit1, &[KeyCode::ControlLeft]);
    ui.wait_frames(8);
    assert!(!matches!(
        ui.world().resource::<HistoryState>().scope,
        UndoScope::Host(_)
    ));
    let before = ui.world().resource::<Doc>().log.len();
    ui.key_with(KeyCode::KeyZ, &[cmd]);
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Doc>().log.len(), before);
}

// ---- tab overflow ------------------------------------------------------------------------------

use prism_inspector::shell::strip::{TabOverflow, tabs_that_fit};
use prism_inspector::testing::layout;

const EXTRA: [(&str, &str); 2] = [("host.assets", "Assets"), ("host.build", "Build")];

/// The inspector with the Studio group and `extra` more groups (7, 8 or 9 tabs), at a 520 px zone.
fn overflow_rig(name: &str, extra: usize) -> Option<UiDriver> {
    let mut ui = UiDriver::new(
        name,
        UiConfig {
            size: Vec2::new(1200.0, 800.0),
            ..default()
        },
        move |app| {
            app.register_group(GroupSpec::new("studio", "Studio", Icon::Tree))
                .register_page(Page::new(
                    "studio.hierarchy",
                    "Hierarchy",
                    Group::new("studio"),
                ));
            for (id, title) in EXTRA.iter().take(extra) {
                app.register_group(GroupSpec::new(id, *title, Icon::Cube))
                    .register_page(Page::new(id, *title, Group::new(id)));
            }
            app.add_plugins(InspectorPlugin);
        },
    )?;
    open(&mut ui);
    ui.world_mut()
        .write_message(InspectorUiCommand::ZoneWidth(520.0));
    ui.wait_frames(10);
    Some(ui)
}

fn tab_rect(ui: &mut UiDriver, g: &str) -> Rect {
    ui.rect(&format!("shell.tab.{}", g.to_ascii_lowercase()))
}

/// The tabs the strip shows now, in order.
fn visible_tabs(ui: &mut UiDriver) -> Vec<String> {
    let w = ui.world_mut();
    let tabs = w.resource::<InspectorUi>().tabs().unwrap();
    let kids: Vec<Entity> = w.get::<Children>(tabs).unwrap().iter().collect();
    kids.into_iter()
        .filter(|t| {
            w.get::<ShellTab>(*t).is_some() && w.get::<Visibility>(*t) != Some(&Visibility::Hidden)
        })
        .filter_map(|t| w.get::<ShellTab>(t).map(|s| s.0.id().to_string()))
        .collect()
}

#[test]
fn the_fit_rule_keeps_the_active_tab_and_the_order() {
    let w = [80.0; 7];
    assert_eq!(tabs_that_fit(&w, 0, 600.0), vec![true; 7], "all fit");
    // 520 px: the button takes 28, five tabs fit.
    let s = tabs_that_fit(&w, 0, 520.0);
    assert_eq!(s.iter().filter(|x| **x).count(), 6);
    assert!(s[0] && !s[6]);
    // The active tab is always among them, the rest from the left.
    let s = tabs_that_fit(&w, 6, 520.0);
    assert!(s[6]);
    assert_eq!(s.iter().filter(|x| **x).count(), 6);
    assert_eq!(&s[..5], &[true; 5]);
    // Nothing fits but the active one.
    let s = tabs_that_fit(&w, 3, 120.0);
    assert_eq!(s, vec![false, false, false, true, false, false, false]);
}

/// With the Studio group the strip has seven tabs; at 520 px none is shown clipped ("Stud"):
/// what does not fit is behind the "…" button, the active tab always shows, and the walker finds
/// no clipped label.
#[test]
fn at_520_px_with_seven_tabs_none_is_clipped_and_the_active_one_always_shows() {
    let Some(mut ui) = overflow_rig("tab_overflow_7", 0) else {
        return;
    };
    let root = ui.world().resource::<InspectorUi>().root().unwrap();
    let violations: Vec<String> = layout::check(ui.world_mut(), root, 24.0)
        .into_iter()
        .map(|v| v.to_string())
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
    let strip = ui.rect("shell.tabs");
    // Every tab that shows is inside the strip, whole.
    for g in visible_tabs(&mut ui) {
        let r = tab_rect(&mut ui, &g);
        assert!(
            r.min.x >= strip.min.x - 0.5 && r.max.x <= strip.max.x + 0.5,
            "{g}: {r:?} in {strip:?}"
        );
    }
    // Go to every group by key: its tab shows each time.
    for n in 1..=7u8 {
        let key = [
            KeyCode::Digit1,
            KeyCode::Digit2,
            KeyCode::Digit3,
            KeyCode::Digit4,
            KeyCode::Digit5,
            KeyCode::Digit6,
            KeyCode::Digit7,
        ][n as usize - 1];
        ui.key_with(key, &[KeyCode::ControlLeft]);
        ui.wait_frames(8);
        let active = {
            let w = ui.world();
            let reg = w.resource::<PageRegistry>();
            reg.group_of(w.resource::<InspectorUi>().panel)
                .id()
                .to_string()
        };
        assert!(
            visible_tabs(&mut ui).contains(&active),
            "Ctrl+{n}: the tab of {active} shows: {:?}",
            visible_tabs(&mut ui)
        );
        let root = ui.world().resource::<InspectorUi>().root().unwrap();
        let v: Vec<String> = layout::check(ui.world_mut(), root, 24.0)
            .into_iter()
            .map(|v| v.to_string())
            .collect();
        assert!(v.is_empty(), "Ctrl+{n}: {v:#?}");
    }
}

#[test]
fn the_overflow_menu_lists_the_hidden_tabs_and_opens_one() {
    let Some(mut ui) = overflow_rig("tab_overflow_menu", 2) else {
        return;
    };
    let hidden = {
        let e = ui.find("shell.tabs.more");
        ui.world().get::<TabOverflow>(e).unwrap().hidden.clone()
    };
    assert!(
        hidden.len() >= 2,
        "nine tabs at 520 px do not all fit: {hidden:?}"
    );
    assert_eq!(
        hidden.last().map(|g| g.id()),
        Some("host.build"),
        "the last ones go first"
    );
    // The button shows; a hidden tab does not.
    assert!(ui.rect("shell.tabs.more").width() > 0.0);
    // Click it: a menu with an entry per hidden tab; choosing one opens that group.
    ui.click("shell.tabs.more");
    ui.wait_frames(4);
    ui.click("menu.tab:host.build");
    ui.wait_until("the group", 60, |w| {
        w.resource::<InspectorUi>().panel == Panel::new("host.build")
    });
    ui.wait_frames(8);
    assert!(visible_tabs(&mut ui).contains(&"host.build".to_string()));
    let root = ui.world().resource::<InspectorUi>().root().unwrap();
    assert!(layout::check(ui.world_mut(), root, 24.0).is_empty());
}

/// The look: seven and nine tabs at 520 px (the golden crops include the "…").
#[test]
fn the_tab_overflow_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    // Seven tabs with the first active, nine with the last one active (it takes the place of the
    // tabs that give way: the active tab always shows).
    for (extra, name, page) in [
        (0, "shell_tabs_overflow_7", Panel::Materials),
        (2, "shell_tabs_overflow_9", Panel::new("host.build")),
    ] {
        let Some(mut ui) = overflow_rig(name, extra) else {
            return;
        };
        ui.world_mut().write_message(InspectorUiCommand::Show(page));
        ui.wait_frames(8);
        ui.golden(
            name,
            prism_inspector::testing::Crop::Rect(Rect::new(
                1200.0 - 520.0,
                0.0,
                1200.0,
                3.0 + 40.0 + 38.0,
            )),
            tol,
        );
    }
}

// ---- wake diagnostics --------------------------------------------------------------------------

use prism_inspector::wake::{WakeLog, WakeLogPlugin};

/// `PRISM_WAKE_LOG`: once a second the log says how many frames came and what asked for them. With
/// a busy status item the shell's own spinner is the waker, and the summary names it; once the item
/// is done nothing asks for a frame any more.
#[test]
fn the_wake_log_names_the_spinner_that_keeps_the_loop_awake() {
    let Some(mut ui) = UiDriver::new(
        "wake_log",
        UiConfig {
            size: Vec2::new(1000.0, 700.0),
            ..default()
        },
        |app| {
            app.add_plugins((InspectorPlugin, WakeLogPlugin { frames: false }));
        },
    ) else {
        return;
    };
    open(&mut ui);
    ui.world_mut()
        .resource_mut::<HostStatus>()
        .set(StatusItem::new("studio.build", "Building… 40%").tone(StatusTone::Busy));
    ui.wait_until("a summary with a spinner", 3000, |w| {
        w.resource::<WakeLog>()
            .summaries
            .iter()
            .any(|s| s.contains("spinners 1"))
    });
    let s = ui
        .world()
        .resource::<WakeLog>()
        .summaries
        .iter()
        .find(|s| s.contains("spinners 1"))
        .cloned()
        .unwrap();
    assert!(
        s.contains("RequestRedraw x") && !s.contains("RequestRedraw x0 (shell spinners x0)"),
        "the spinner's redraw requests are counted: {s}"
    );
    assert!(s.contains("resources changed ["), "{s}");
    // Done: no spinner, no shell redraw requests in the next summaries.
    ui.world_mut()
        .resource_mut::<HostStatus>()
        .set(StatusItem::new("studio.build", "Built").tone(StatusTone::Ok));
    let seen = ui.world().resource::<WakeLog>().summaries.len();
    ui.wait_until("a quiet summary", 3000, |w| {
        w.resource::<WakeLog>()
            .summaries
            .iter()
            .skip(seen + 1)
            .any(|s| s.contains("spinners 0"))
    });
    let quiet = ui
        .world()
        .resource::<WakeLog>()
        .summaries
        .iter()
        .skip(seen + 1)
        .find(|s| s.contains("spinners 0"))
        .cloned()
        .unwrap();
    assert!(quiet.contains("(shell spinners x0)"), "{quiet}");
}

/// Nothing of the shell asks the loop for a frame by itself (the Studio's idle budget): open, a
/// toast, a progress toast, a hover with its tooltip and a drawer, and not one `RequestRedraw`.
/// (The one exception is a busy status item's spinner, above.)
#[test]
fn an_idle_shell_with_toasts_and_tooltips_never_requests_a_redraw() {
    use bevy::window::RequestRedraw;
    use prism_inspector::widgets::kit::ShowToast;
    #[derive(Resource, Default)]
    struct Asked(u32);
    let Some(mut ui) = UiDriver::new(
        "no_redraw",
        UiConfig {
            size: Vec2::new(1000.0, 700.0),
            ..default()
        },
        |app| {
            app.init_resource::<Asked>()
                .add_plugins(InspectorPlugin)
                .add_systems(
                    Last,
                    |mut r: MessageReader<RequestRedraw>, mut n: ResMut<Asked>| {
                        n.0 += r.read().count() as u32;
                    },
                );
        },
    ) else {
        return;
    };
    open(&mut ui);
    ui.world_mut()
        .trigger(ShowToast::progress("apply", "Applying graph…", "175 ms"));
    ui.world_mut()
        .trigger(ShowToast::error("Oops", "a failure"));
    ui.world_mut()
        .write_message(InspectorUiCommand::Drawer(Some(
            prism_inspector::shell::DrawerTab::History,
        )));
    ui.hover("shell.status.mode");
    ui.wait_frames(120);
    assert_eq!(ui.world().resource::<Asked>().0, 0);
}

#[test]
fn a_host_puts_the_toasts_inside_the_zone() {
    use prism_inspector::shell::ToastPlacement;
    use prism_inspector::widgets::kit::ToastAnchor;
    let Some(mut ui) = rig("toasts_inside", Arc::new(AtomicUsize::new(0))) else {
        return;
    };
    open(&mut ui);
    ui.wait_frames(4);
    // The default: beside the zone, over the scene.
    let beside = *ui.world().resource::<ToastAnchor>();
    assert!(beside.right > 300.0, "beside the zone: {beside:?}");
    // The host asks for them inside the zone: the host moves at the window's right edge.
    ui.world_mut().insert_resource(ToastPlacement::InsideZone);
    ui.wait_frames(2);
    let inside = *ui.world().resource::<ToastAnchor>();
    assert_eq!(inside.right, 12.0);
    assert_eq!(inside.bottom, beside.bottom, "still above the status bar");
}
