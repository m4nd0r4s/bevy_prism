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

const WINDOW: Vec2 = Vec2::new(1600.0, 900.0);
const HIERARCHY: Panel = Panel::new("studio.hierarchy");
const CONSOLE: Panel = Panel::new("studio.console");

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
            app.register_group(GroupSpec::new("studio", "Studio", Icon::Tree))
                .register_page(
                    Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
                        .icon(Icon::Tree)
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
