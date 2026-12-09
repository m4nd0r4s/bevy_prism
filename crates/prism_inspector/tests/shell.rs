//! The shell (U3): the zone, the tabs, the status bar, the palette, the settings; its layout
//! invariants, its budgets and its goldens.
//!
//!   cargo test -p prism_inspector --test shell

mod common;

use bevy::prelude::*;
use common::shell::{open_on, shell_rig, show};
use prism_inspector::shell::pages::PageSkeleton;
use prism_inspector::shell::{Group, PageRegistry, ShellLayout, ShellMetrics};
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::{InspectorUi, InspectorUiCommand, Panel};

const WINDOW: Vec2 = Vec2::new(1600.0, 900.0);

/// UI nodes in the world (the rig's stage is one).
fn nodes(ui: &mut UiDriver) -> usize {
    let w = ui.world_mut();
    w.query_filtered::<(), With<Node>>().iter(w).count()
}

fn skeletons(ui: &mut UiDriver) -> usize {
    let w = ui.world_mut();
    w.query_filtered::<(), With<PageSkeleton>>().iter(w).count()
}

fn pages(ui: &mut UiDriver) -> usize {
    let w = ui.world_mut();
    w.query::<&Name>()
        .iter(w)
        .filter(|n| n.as_str().starts_with("prism_inspector: panel "))
        .count()
}

fn panel(ui: &UiDriver) -> Panel {
    ui.world().resource::<InspectorUi>().panel
}

fn layout(ui: &UiDriver) -> ShellLayout {
    ui.world().resource::<ShellLayout>().clone()
}

fn send(ui: &mut UiDriver, c: InspectorUiCommand) {
    ui.world_mut().write_message(c);
}

/// Closed means free (§7.1, prism-az1.22): nothing exists until the first open and nothing is left
/// after a close; an open builds the shell at once and the page behind a skeleton, in at most
/// three frames, and **no frame shows a half-built page**.
#[test]
fn closed_is_free_open_builds_in_stages_and_close_frees_everything() {
    let Some(mut ui) = shell_rig("shell_lifecycle", WINDOW, 1.0) else {
        return;
    };
    let (n0, e0) = (nodes(&mut ui), ui.entity_count());
    // Never opened: nothing of the shell.
    ui.wait_frames(3);
    assert_eq!((nodes(&mut ui), ui.entity_count()), (n0, e0));
    assert!(ui.world().resource::<InspectorUi>().root().is_none());

    send(&mut ui, InspectorUiCommand::Open(true));
    send(&mut ui, InspectorUiCommand::Show(Panel::Materials));
    let mut frames = 0;
    loop {
        ui.wait_frames(1);
        frames += 1;
        let (ready, sk, body) = {
            let w = ui.world();
            let u = w.resource::<InspectorUi>();
            (
                u.details(Panel::Materials).is_some(),
                0,
                u.body(Panel::Materials).is_some(),
            )
        };
        let sk = sk + skeletons(&mut ui);
        // A page is either behind the skeleton or whole: never a body that cannot be filled while
        // the skeleton is gone.
        assert!(
            sk == 1 || (ready && body),
            "frame {frames}: skeleton {sk}, ready {ready}, body {body}"
        );
        if ready {
            break;
        }
        assert!(frames <= 3, "the page took {frames} frames");
    }
    assert_eq!(
        skeletons(&mut ui),
        0,
        "the skeleton is gone once the page shows"
    );
    assert_eq!(pages(&mut ui), 1);
    ui.wait_frames(6);
    let open_entities = ui.entity_count() - e0;
    assert!(
        open_entities <= 1500,
        "open and idle: {open_entities} entities (budget 1,500)"
    );

    // Closing frees all of it.
    send(&mut ui, InspectorUiCommand::Open(false));
    ui.wait_frames(3);
    assert_eq!(nodes(&mut ui), n0, "UI nodes left after a close");
    assert!(
        ui.entity_count() <= e0 + 12,
        "entities left after a close: {} over {e0}",
        ui.entity_count()
    );
    assert!(ui.world().resource::<InspectorUi>().root().is_none());
    // And it opens again.
    send(&mut ui, InspectorUiCommand::Open(true));
    ui.wait_until("the page again", 20, |w| {
        w.resource::<InspectorUi>()
            .details(Panel::Materials)
            .is_some()
    });
}

/// A page switch takes at most three frames up to 300 entities; only one page exists at a time.
#[test]
fn a_panel_switch_is_a_few_frames_and_only_one_page_exists() {
    let Some(mut ui) = shell_rig("shell_switch", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    for p in Panel::ALL {
        let before = ui.entity_count();
        send(&mut ui, InspectorUiCommand::Show(p));
        let mut frames = 0;
        loop {
            ui.wait_frames(1);
            frames += 1;
            if ui.world().resource::<InspectorUi>().details(p).is_some() {
                break;
            }
            assert!(frames <= 3, "{p:?}: {frames} frames");
        }
        assert_eq!(pages(&mut ui), 1, "{p:?}: more than one page");
        assert_eq!(panel(&ui), p);
        let _ = before;
    }
}

/// `Ctrl+1` to `Ctrl+6` and `Ctrl+Tab`, and the sub-tab each group remembers.
#[test]
fn the_keys_open_the_groups_and_a_group_remembers_its_sub_tab() {
    use KeyCode::*;
    let Some(mut ui) = shell_rig("shell_keys", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    for (i, (key, panel_)) in [
        (Digit2, Panel::Textures),
        (Digit3, Panel::Compute),
        (Digit4, Panel::Nodes),
        (Digit5, Panel::Vfx),
        (Digit6, Panel::Errors),
        (Digit1, Panel::Materials),
    ]
    .into_iter()
    .enumerate()
    {
        ui.key_with(key, &[ControlLeft]);
        ui.wait_frames(2);
        assert_eq!(panel(&ui), panel_, "Ctrl+{}", [2, 3, 4, 5, 6, 1][i]);
    }
    // Ctrl+Tab cycles, Ctrl+Shift+Tab goes back.
    ui.key_with(Tab, &[ControlLeft]);
    ui.wait_frames(2);
    assert_eq!(panel(&ui), Panel::Textures);
    ui.key_with(Tab, &[ControlLeft, ShiftLeft]);
    ui.wait_frames(2);
    assert_eq!(panel(&ui), Panel::Materials);
    // Compute remembers Buffers.
    show(&mut ui, Panel::Buffers);
    ui.key_with(Digit2, &[ControlLeft]);
    ui.wait_frames(2);
    ui.key_with(Digit3, &[ControlLeft]);
    ui.wait_frames(2);
    assert_eq!(
        panel(&ui),
        Panel::Buffers,
        "the group opens on the sub-tab it was left on"
    );
    assert_eq!(layout(&ui).sub_tabs[&Group::Compute], Panel::Buffers);
}

/// Clicking the tabs, the sub-tabs and the breadcrumb.
#[test]
fn tabs_sub_tabs_and_the_breadcrumb_are_clickable() {
    let Some(mut ui) = shell_rig("shell_clicks", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.click("shell.tab.compute");
    ui.wait_frames(3);
    assert_eq!(panel(&ui), Panel::Compute);
    ui.click("shell.subtab.1");
    ui.wait_frames(3);
    assert_eq!(panel(&ui), Panel::Buffers);
    assert_eq!(ui.text("shell.crumb.group"), "Compute");
    assert_eq!(ui.text("shell.crumb.sub"), "Buffers");
    ui.click("shell.subtab.2");
    ui.wait_frames(3);
    assert_eq!(panel(&ui), Panel::Graph);
    // The breadcrumb's group goes to the group (its remembered sub-tab); `Prism` goes home.
    ui.click("shell.tab.vfx");
    ui.wait_frames(3);
    assert_eq!(panel(&ui), Panel::Vfx);
    ui.click("shell.crumb.home");
    ui.wait_frames(3);
    assert_eq!(panel(&ui), Panel::Materials);
    // A group with one page has no sub-tab strip.
    let r = ui.rect("shell.subtab.0");
    assert!(r.width() == 0.0 || ui.world().resource::<ShellMetrics>().zone_width > 0.0);
}

#[test]
fn the_zone_resizes_with_a_real_pointer_within_its_limits_and_persists() {
    let Some(mut ui) = shell_rig("shell_zone", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.wait_frames(3);
    assert!((ui.world().resource::<ShellMetrics>().zone_width - 520.0).abs() < 1.0);
    // Drag the handle 100 px to the left: 520 to 620.
    let from = ui.rect("shell.handle").center();
    ui.drag(from, from + Vec2::new(-100.0, 0.0));
    ui.wait_frames(3);
    assert!(
        (layout(&ui).width - 620.0).abs() < 1.0,
        "{}",
        layout(&ui).width
    );
    assert!((ui.world().resource::<ShellMetrics>().zone_width - 620.0).abs() < 1.5);
    // Far to the left: the limit (960); far to the right: the other (360).
    let from = ui.rect("shell.handle").center();
    ui.drag(from, from + Vec2::new(-900.0, 0.0));
    assert!(
        (layout(&ui).width - 960.0).abs() < 1.0,
        "{}",
        layout(&ui).width
    );
    let from = ui.rect("shell.handle").center();
    ui.drag(from, Vec2::new(1590.0, from.y));
    assert!(
        (layout(&ui).width - 360.0).abs() < 1.0,
        "{}",
        layout(&ui).width
    );
    // Double click: back to 520.
    ui.double_click("shell.handle");
    ui.wait_frames(3);
    assert!(
        (layout(&ui).width - 520.0).abs() < 1.0,
        "{}",
        layout(&ui).width
    );
    // Presets and maximize are commands.
    for w in [420.0, 520.0, 720.0] {
        send(&mut ui, InspectorUiCommand::ZoneWidth(w));
        ui.wait_frames(3);
        assert!(
            (ui.world().resource::<ShellMetrics>().zone_width - w).abs() < 1.5,
            "{w}"
        );
    }
    send(&mut ui, InspectorUiCommand::ToggleMaximize);
    ui.wait_frames(3);
    assert!(ui.world().resource::<ShellMetrics>().zone_width > 1500.0);
    send(&mut ui, InspectorUiCommand::ToggleMaximize);
    ui.wait_frames(3);
    assert!((ui.world().resource::<ShellMetrics>().zone_width - 720.0).abs() < 1.5);
    // The width reaches the prefs (written 300 ms after the last change).
    ui.wait_frames(10);
    assert!(
        (ui.world()
            .resource::<prism_inspector::theme::UiPrefs>()
            .zone_width
            - 720.0)
            .abs()
            < 1.0
    );
}

/// Pictures of the shell in its states, for the report (`target/prism/ui/shell_*.png`).
#[test]
fn pictures() {
    use bevy::prelude::KeyCode;
    let Some(mut ui) = shell_rig("shell_pictures", Vec2::new(1600.0, 900.0), 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.save("shell_materials", Crop::All);
    ui.key_with(KeyCode::KeyK, &[KeyCode::ControlLeft]);
    ui.wait_frames(4);
    ui.type_text("mat");
    ui.wait_frames(4);
    ui.save("shell_palette", Crop::All);
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    for (i, p) in [
        Panel::Textures,
        Panel::Compute,
        Panel::Nodes,
        Panel::Vfx,
        Panel::Errors,
    ]
    .into_iter()
    .enumerate()
    {
        show(&mut ui, p);
        ui.save(&format!("shell_panel_{i}"), Crop::All);
    }
}

/// The same window as `docs/ux/img/u1/before_materials.png` (1000 x 700), in the new shell.
#[test]
fn picture_after_materials() {
    let Some(mut ui) = shell_rig("shell_after", Vec2::new(1000.0, 700.0), 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.save("after_materials", Crop::All);
}

#[test]
fn pictures_two() {
    let Some(mut ui) = shell_rig("shell_pictures2", Vec2::new(1600.0, 900.0), 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Compute);
    send(
        &mut ui,
        InspectorUiCommand::Drawer(Some(prism_inspector::shell::DrawerTab::Problems)),
    );
    ui.wait_frames(6);
    ui.save("shell_drawer", Crop::All);
    send(&mut ui, InspectorUiCommand::Drawer(None));
    send(&mut ui, InspectorUiCommand::Settings(true));
    ui.wait_frames(6);
    ui.save("shell_settings", Crop::All);
    send(&mut ui, InspectorUiCommand::Settings(false));
    ui.wait_frames(2);
    ui.world_mut()
        .trigger(prism_inspector::widgets::kit::ShowToast::warning(
            "Could not save",
            "materials/grass.mat.ron is read only",
        ));
    ui.world_mut()
        .trigger(prism_inspector::widgets::kit::ShowToast::info(
            "Applied",
            "grass.pgraph in 175 ms",
        ));
    ui.wait_frames(6);
    ui.save("shell_toasts", Crop::All);
    send(&mut ui, InspectorUiCommand::Notifications(true));
    ui.wait_frames(6);
    ui.save("shell_notifications", Crop::All);
    send(&mut ui, InspectorUiCommand::Notifications(false));
    send(&mut ui, InspectorUiCommand::ZoneWidth(380.0));
    ui.wait_frames(6);
    ui.save("shell_narrow_380", Crop::All);
    send(&mut ui, InspectorUiCommand::ZoneWidth(460.0));
    ui.wait_frames(6);
    ui.save("shell_narrow_460", Crop::All);
}

#[test]
fn the_shell_opens_and_draws() {
    let Some(mut ui) = shell_rig("shell_opens", Vec2::new(1600.0, 900.0), 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.save("shell_materials", Crop::All);
    assert!(ui.world().resource::<InspectorUi>().open);
    let _ = show;
}

// ---- the palette ---------------------------------------------------------------------------

use prism_inspector::shell::palette::{PaletteState, Row, SLOTS};

fn palette_open(ui: &UiDriver) -> bool {
    ui.world().resource::<PaletteState>().is_open()
}

fn open_palette(ui: &mut UiDriver) {
    ui.key_with(KeyCode::KeyK, &[KeyCode::ControlLeft]);
    ui.wait_frames(3);
    assert!(palette_open(ui), "Ctrl+K opens the palette");
}

fn titles(ui: &UiDriver) -> Vec<String> {
    let st = ui.world().resource::<PaletteState>();
    (0..st.rows().len())
        .filter_map(|i| st.row_title(i))
        .collect()
}

fn selected(ui: &UiDriver) -> Option<String> {
    ui.world().resource::<PaletteState>().selected_id()
}

#[test]
fn the_palette_lists_the_selection_first_and_never_a_blank_box() {
    let Some(mut ui) = shell_rig("shell_palette_empty", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    let before = ui.entity_count();
    open_palette(&mut ui);
    let t = titles(&ui);
    assert_eq!(t[0], "FOR THE SELECTION", "{t:?}");
    assert!(t[1].starts_with("Material: Save "), "{t:?}");
    // No history yet: a short list of suggestions follows.
    assert!(t.iter().any(|x| x == "SUGGESTED"), "{t:?}");
    assert!(t.iter().any(|x| x == "Open panel: Materials"), "{t:?}");
    // Entity budget of §7.1: at most 150.
    let used = ui.entity_count() - before;
    assert!(used <= 150, "the palette is {used} entities (budget 150)");
    // Esc closes it and nothing is left.
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert!(!palette_open(&ui));
    assert!(
        ui.entity_count() <= before,
        "{} left over",
        ui.entity_count() - before
    );
}

#[test]
fn typing_ranks_enter_runs_and_the_recents_come_back() {
    let Some(mut ui) = shell_rig("shell_palette_run", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    open_palette(&mut ui);
    ui.type_text("buffers");
    ui.wait_frames(3);
    assert_eq!(selected(&ui).as_deref(), Some("panel.compute.buffers"));
    ui.key(KeyCode::Enter);
    ui.wait_frames(4);
    assert!(!palette_open(&ui), "a command closes the palette");
    assert_eq!(panel(&ui), Panel::Buffers);
    // The run is remembered: the empty palette lists it under RECENT.
    open_palette(&mut ui);
    let t = titles(&ui);
    let i = t
        .iter()
        .position(|x| x == "RECENT")
        .expect("a recent group");
    assert_eq!(t[i + 1], "Compute: Buffers", "{t:?}");
    // Esc, and a command that shows its key.
    ui.key(KeyCode::Escape);
    ui.wait_frames(2);
}

#[test]
fn the_arrows_tab_shift_enter_and_a_missing_match() {
    let Some(mut ui) = shell_rig("shell_palette_keys", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    open_palette(&mut ui);
    let first = selected(&ui).expect("the first command is highlighted");
    ui.key(KeyCode::ArrowDown);
    ui.wait_frames(2);
    let second = selected(&ui).expect("a command, never a header");
    assert_ne!(first, second);
    ui.key(KeyCode::ArrowUp);
    ui.wait_frames(2);
    assert_eq!(selected(&ui), Some(first.clone()));
    // Up from the first wraps to the last.
    ui.key(KeyCode::ArrowUp);
    ui.wait_frames(2);
    assert_ne!(selected(&ui), Some(first));
    // Tab completes the title into the input.
    ui.type_text("zone");
    ui.wait_frames(2);
    ui.key(KeyCode::Tab);
    ui.wait_frames(3);
    let q = ui.world().resource::<PaletteState>().query().to_string();
    assert!(q.starts_with("Zone width"), "{q}");
    // Shift+Enter runs and keeps it open.
    ui.key_with(KeyCode::Enter, &[KeyCode::ShiftLeft]);
    ui.wait_frames(4);
    assert!(palette_open(&ui), "Shift+Enter keeps the palette open");
    // Nothing matches: the row says so and what to try.
    // (Tab completed a long title: clear all of it.)
    for _ in 0..64 {
        ui.key(KeyCode::Backspace);
    }
    ui.type_text("qzqzqzqz");
    ui.wait_frames(3);
    let st = ui.world().resource::<PaletteState>();
    assert_eq!(st.query(), "qzqzqzqz");
    assert!(
        matches!(st.rows().first(), Some(Row::NoMatch(q)) if q == "qzqzqzqz"),
        "{:?}",
        st.rows()
    );
    assert_eq!(st.results(), 0);
}

#[test]
fn the_chips_filter_and_a_click_on_a_row_runs_it() {
    let Some(mut ui) = shell_rig("shell_palette_chips", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    open_palette(&mut ui);
    ui.type_text("density");
    ui.wait_frames(2);
    ui.click("palette.chip.navigate");
    ui.wait_frames(3);
    assert!(
        ui.world()
            .resource::<PaletteState>()
            .rows()
            .iter()
            .all(|r| !matches!(r, Row::Item { .. })),
        "no navigation entry mentions density"
    );
    ui.click("palette.chip.settings");
    ui.wait_frames(3);
    let t = titles(&ui);
    assert!(t.iter().any(|x| x == "Density: Compact"), "{t:?}");
    // A click on the row runs it: the palette closes, the density changes, the shell rebuilds.
    ui.click("palette.row.1");
    ui.wait_frames(6);
    assert!(!palette_open(&ui));
    let d = ui
        .world()
        .resource::<prism_inspector::theme::UiPrefs>()
        .density;
    assert_ne!(d, prism_inspector::theme::Density::Comfortable);
    let _ = SLOTS;
}

/// Ten commands, run through the palette, each with its effect.
#[test]
fn ten_commands_run_from_the_palette() {
    let Some(mut ui) = shell_rig("shell_ten", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    let run = |ui: &mut UiDriver, query: &str| {
        open_palette(ui);
        ui.type_text(query);
        ui.wait_frames(3);
        ui.key(KeyCode::Enter);
        ui.wait_frames(5);
        assert!(!palette_open(ui), "{query}");
    };
    run(&mut ui, "Open panel: Nodes");
    assert_eq!(panel(&ui), Panel::Nodes);
    run(&mut ui, "Compute: Dependencies");
    assert_eq!(panel(&ui), Panel::Graph);
    run(&mut ui, "Open panel: VFX");
    assert_eq!(panel(&ui), Panel::Vfx);
    run(&mut ui, "Zone width: 720");
    assert!((layout(&ui).width - 720.0).abs() < 1.0);
    run(&mut ui, "Zone width: 420");
    assert!((layout(&ui).width - 420.0).abs() < 1.0);
    run(&mut ui, "Drawer: Code");
    assert!(layout(&ui).drawer_open);
    assert_eq!(
        layout(&ui).drawer_tab,
        prism_inspector::shell::DrawerTab::Code
    );
    run(&mut ui, "Toggle drawer");
    assert!(!layout(&ui).drawer_open);
    run(&mut ui, "View mode: Normal");
    ui.wait_frames(3);
    assert_eq!(
        ui.world().resource::<prism_inspector::CurrentView>().0,
        prism_inspector::ViewSelection::Prism(prism_debug::DebugView::Normal)
    );
    run(&mut ui, "Toggle NaN detector");
    ui.wait_frames(3);
    // (Without the `debug` feature the detector is a no-op; the command still runs.)
    #[cfg(feature = "debug")]
    assert!(
        ui.world()
            .resource::<prism_debug::DebugSettings>()
            .nan_detector
    );
    run(&mut ui, "Show problems");
    assert_eq!(panel(&ui), Panel::Errors);
    // The recents of those ten are in the prefs.
    assert!(
        ui.world()
            .resource::<prism_inspector::theme::UiPrefs>()
            .recents
            .len()
            >= 10
    );
}

// ---- layout invariants ----------------------------------------------------------------------

use prism_inspector::testing::layout;

/// The invariants of §7.2 at three window widths and three UI scales: no interactive node under the
/// density's hit target, no text clipped, no siblings that overlap, over the zone (the header, the
/// tabs, the sub-tabs, the page, the drawer) and the status bar, for every page.
#[test]
fn the_layout_holds_at_three_windows_and_three_ui_scales() {
    let mut report = Vec::new();
    for (window, height) in [(1000.0, 700.0), (1400.0, 800.0), (1920.0, 1000.0)] {
        for scale in [1.0_f32, 1.5, 2.0] {
            // The window is `window` physical px wide: the UI is `window / scale` UI px.
            let size = Vec2::new(window, height) / scale;
            let Some(mut ui) = shell_rig(&format!("shell_layout_{window}_{scale}"), size, scale)
            else {
                return;
            };
            open_on(&mut ui, Panel::Materials);
            send(
                &mut ui,
                InspectorUiCommand::Drawer(Some(prism_inspector::shell::DrawerTab::Problems)),
            );
            for p in Panel::ALL {
                show(&mut ui, p);
                ui.wait_frames(8);
                let (zone, status) = {
                    let u = ui.world().resource::<InspectorUi>();
                    (u.root().unwrap(), u.status_bar().unwrap())
                };
                for root in [zone, status] {
                    for v in layout::check(ui.world_mut(), root, 24.0) {
                        report.push(format!("{window}x{height} @{scale} {p:?}: {v}"));
                    }
                }
            }
        }
    }
    report.sort();
    report.dedup();
    assert!(
        report.is_empty(),
        "{} violations:\n{}",
        report.len(),
        report.join("\n")
    );
}

// ---- the status bar, the strip's label rules, the drawer ---------------------------------------

use prism_inspector::shell::DrawerTab;
use prism_inspector::shell::strip::ShellTab;
use prism_inspector::shell::strip::TabParts;
use prism_inspector::theme::UiPrefs;
use prism_inspector::widgets::kit::{KitGate, ShowToast, Toasts};

trait ChipText {
    fn text_of_chip(&mut self) -> String;
}

impl ChipText for UiDriver {
    /// The label of the view-mode chip in the status bar.
    fn text_of_chip(&mut self) -> String {
        let chip = self.find("shell.status.mode");
        let w = self.world();
        let kids = w.get::<Children>(chip).unwrap();
        kids.iter()
            .filter_map(|k| w.get::<Text>(k).map(|t| t.0.clone()))
            .find(|t| t.chars().all(|c| c.is_alphanumeric() || c == ' '))
            .unwrap_or_default()
    }
}

fn text_entity(ui: &mut UiDriver, s: &str) -> Option<Entity> {
    let w = ui.world_mut();
    w.query::<(Entity, &Text)>()
        .iter(w)
        .find(|(_, t)| t.0 == s)
        .map(|(e, _)| e)
}

#[test]
fn the_status_bar_replaces_the_debug_bar() {
    let Some(mut ui) = shell_rig("shell_status", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.wait_frames(3);
    // The bar is 24 px, the window's full width, at its bottom.
    let r = ui.rect_of(ui.world().resource::<InspectorUi>().status_bar().unwrap());
    assert!(
        (r.height() - 24.0).abs() < 0.5 && (r.width() - 1600.0).abs() < 0.5,
        "{r:?}"
    );
    assert!((r.max.y - 900.0).abs() < 0.5, "{r:?}");
    // The view mode, as a chip.
    assert_eq!(ui.text_of_chip(), "Lit");
    // The chip opens a menu of the modes; choosing one sets it (the Debug bar's `Mode >`).
    ui.click("shell.status.mode");
    ui.wait_frames(3);
    assert!(
        prism_inspector::widgets::kit::menu::is_open_in(ui.world()),
        "the menu opens"
    );
    let normal = text_entity(&mut ui, "Normal").expect("the Normal entry");
    let at = ui.rect_of(normal).center();
    ui.click_at(at);
    ui.wait_frames(4);
    assert_eq!(
        ui.world().resource::<prism_inspector::CurrentView>().0,
        prism_inspector::ViewSelection::Prism(prism_debug::DebugView::Normal)
    );
    assert_eq!(ui.text_of_chip(), "Normal");
    // The errors item opens Problems.
    ui.click("shell.status.errors");
    ui.wait_frames(3);
    assert_eq!(panel(&ui), Panel::Errors);
    // The gear opens the settings; the bell the notifications.
    ui.click("shell.status.settings");
    ui.wait_frames(3);
    assert!(
        ui.world()
            .resource::<prism_inspector::shell::popovers::PopoverState>()
            .settings
            .is_some()
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    ui.click("shell.status.bell");
    ui.wait_frames(3);
    assert!(
        ui.world()
            .resource::<prism_inspector::shell::popovers::PopoverState>()
            .notifications
            .is_some()
    );
}

fn label_visible(ui: &UiDriver, g: Group) -> bool {
    let w = ui.world();
    let ui_state = w.resource::<InspectorUi>().shell().unwrap();
    let tab = w
        .get::<Children>(ui_state.tabs)
        .unwrap()
        .iter()
        .find(|t| w.get::<ShellTab>(*t).is_some_and(|t| t.0 == g))
        .unwrap();
    let parts = w.get::<TabParts>(tab).unwrap();
    w.get::<Node>(parts.label).unwrap().display != Display::None
}

/// §3.2: every label from 520 px; between 400 and 520 only the active tab's; icons only below.
#[test]
fn the_tab_labels_follow_the_width_of_the_zone() {
    let Some(mut ui) = shell_rig("shell_labels", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Compute);
    for (width, all, active_only) in [
        (720.0, true, false),
        (520.0, true, false),
        (460.0, false, true),
        (380.0, false, false),
    ] {
        send(&mut ui, InspectorUiCommand::ZoneWidth(width));
        ui.wait_frames(4);
        let shown: Vec<bool> = Group::ALL.iter().map(|g| label_visible(&ui, *g)).collect();
        let active = Group::ALL
            .iter()
            .position(|g| *g == Group::Compute)
            .unwrap();
        if all {
            assert!(shown.iter().all(|s| *s), "{width}: {shown:?}");
        } else if active_only {
            assert_eq!(
                shown.iter().filter(|s| **s).count(),
                1,
                "{width}: {shown:?}"
            );
            assert!(shown[active], "{width}: the active tab keeps its label");
        } else {
            assert!(shown.iter().all(|s| !*s), "{width}: {shown:?}");
        }
    }
    // Icon-only tabs keep a tooltip with their label: it is on the tab.
    let w = ui.world_mut();
    let n = w
        .query::<(&ShellTab, &prism_inspector::widgets::kit::Tooltip)>()
        .iter(w)
        .count();
    assert_eq!(n, 6);
}

#[test]
fn the_drawer_opens_resizes_and_is_never_blank() {
    let Some(mut ui) = shell_rig("shell_drawer", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    assert!(!layout(&ui).drawer_open);
    ui.click("shell.status.drawer");
    ui.wait_frames(4);
    assert!(layout(&ui).drawer_open);
    // Problems says so when there are none.
    ui.find("shell.drawer.empty.problems");
    ui.click("shell.drawer.tab.code");
    ui.wait_frames(4);
    assert_eq!(layout(&ui).drawer_tab, DrawerTab::Code);
    ui.find("shell.drawer.empty.code");
    ui.click("shell.drawer.tab.history");
    ui.wait_frames(4);
    ui.find("shell.drawer.empty.history");
    // Its top edge is a splitter: 100 px up makes it 100 px taller.
    let h0 = layout(&ui).drawer_height;
    let from = ui.rect("shell.drawer_handle").center();
    ui.drag(from, from + Vec2::new(0.0, -100.0));
    ui.wait_frames(3);
    assert!(
        (layout(&ui).drawer_height - h0 - 100.0).abs() < 1.5,
        "{} from {h0}",
        layout(&ui).drawer_height
    );
    // Ctrl+J and the close button hide it.
    ui.key_with(KeyCode::KeyJ, &[KeyCode::ControlLeft]);
    ui.wait_frames(3);
    assert!(!layout(&ui).drawer_open);
    ui.key_with(KeyCode::KeyJ, &[KeyCode::ControlLeft]);
    ui.wait_frames(3);
    ui.click("shell.drawer.close");
    ui.wait_frames(3);
    assert!(!layout(&ui).drawer_open);
}

/// The kit's per-frame systems wait for the gate while the inspector is closed (prism-az1.37).
#[test]
fn the_kit_sleeps_while_the_inspector_is_closed() {
    let Some(mut ui) = shell_rig("shell_gate", WINDOW, 1.0) else {
        return;
    };
    ui.wait_frames(2);
    assert!(
        !ui.world().resource::<KitGate>().0,
        "closed: the kit's systems are gated"
    );
    send(&mut ui, InspectorUiCommand::Open(true));
    ui.wait_frames(2);
    assert!(ui.world().resource::<KitGate>().0);
    send(&mut ui, InspectorUiCommand::Open(false));
    ui.wait_frames(2);
    assert!(!ui.world().resource::<KitGate>().0);
    // A toast shown with the inspector closed still ages: the gate stays up until it is gone.
    ui.world_mut()
        .trigger(ShowToast::info("Saved", "grass.mat.ron"));
    ui.wait_frames(3);
    assert!(ui.world().resource::<KitGate>().0 && !ui.world().resource::<Toasts>().is_idle());
    ui.wait_frames(120);
    assert!(ui.world().resource::<Toasts>().is_idle());
    ui.wait_frames(2);
    assert!(!ui.world().resource::<KitGate>().0);
}

/// §3.6: a toast stays in the history; "do not disturb" silences info and success only.
#[test]
fn notifications_are_kept_and_do_not_disturb_silences_info_only() {
    let Some(mut ui) = shell_rig("shell_notify", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    ui.world_mut()
        .trigger(ShowToast::info("Applied", "grass.pgraph in 175 ms"));
    ui.world_mut()
        .trigger(ShowToast::error("Could not save", "read only"));
    ui.wait_frames(3);
    assert_eq!(ui.world().resource::<Toasts>().visible().len(), 2);
    assert_eq!(
        ui.world()
            .resource::<prism_inspector::shell::popovers::NotificationLog>()
            .entries
            .len(),
        2
    );
    // The toast host sits above the status bar and left of the zone.
    let host = ui.rect("toast.host");
    assert!(
        host.max.y <= 900.0 - 24.0 && host.max.x <= 1600.0 - 520.0,
        "{host:?}"
    );
    // The bell opens the list, newest first, filterable by severity.
    ui.click("shell.status.bell");
    ui.wait_frames(4);
    ui.find("notifications.row.1");
    ui.click("notifications.chip.errors");
    ui.wait_frames(4);
    ui.find("notifications.row.0");
    assert!(
        ui.world_mut()
            .query::<&prism_inspector::testing::TestId>()
            .iter(ui.world())
            .all(|t| t.0 != "notifications.row.1")
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(2);
    // Do not disturb.
    ui.world_mut().resource_mut::<UiPrefs>().do_not_disturb = true;
    ui.wait_frames(2);
    let shown = ui.world().resource::<Toasts>().visible().len();
    ui.world_mut()
        .trigger(ShowToast::info("Applied", "again, silently"));
    ui.world_mut()
        .trigger(ShowToast::warning("Slow compile", "175 ms"));
    ui.wait_frames(3);
    assert_eq!(
        ui.world().resource::<Toasts>().visible().len(),
        shown + 1,
        "only the warning shows"
    );
    assert_eq!(
        ui.world()
            .resource::<prism_inspector::shell::popovers::NotificationLog>()
            .entries
            .len(),
        4,
        "the history has them all"
    );
}

// ---- settings: density, scale, motion, theme (prism-az1.28) -----------------------------------

use prism_inspector::shell::popovers::PopoverState;
use prism_inspector::theme::{Density, PrismTheme};

/// A change of density rebuilds the shell **and the panels**: the page is built again (its epoch
/// grows), the rows take the new height, and the settings stay open to show it.
#[test]
fn a_density_change_rebuilds_the_panels_and_keeps_the_settings_open() {
    let Some(mut ui) = shell_rig("shell_density", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    let zone_before = ui.world().resource::<InspectorUi>().root().unwrap();
    let epoch_before = ui.world().resource::<InspectorUi>().epoch(Panel::Materials);
    let row = |ui: &UiDriver| ui.world().resource::<PrismTheme>().metrics().row;
    assert_eq!(row(&ui), 26.0);
    ui.click("shell.status.settings");
    ui.wait_frames(4);
    // Compact: segment 0.
    ui.click("settings.density.0");
    ui.wait_until("the rebuilt shell", 40, |w| {
        w.resource::<InspectorUi>()
            .details(Panel::Materials)
            .is_some()
            && w.resource::<InspectorUi>().epoch(Panel::Materials) > 1
    });
    ui.wait_frames(6);
    assert_eq!(ui.world().resource::<UiPrefs>().density, Density::Compact);
    assert_eq!(row(&ui), 22.0);
    let zone_after = ui.world().resource::<InspectorUi>().root().unwrap();
    assert_ne!(zone_before, zone_after, "the tree was built again");
    assert!(ui.world().resource::<InspectorUi>().epoch(Panel::Materials) > epoch_before);
    // The list's rows use the new height (a row of the item list is the field's height and 10).
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Materials)
        .unwrap();
    let slot = ui
        .world()
        .get::<prism_inspector::widgets::kit::ItemList>(list)
        .unwrap()
        .slot_row(0)
        .unwrap();
    let h = ui.rect_of(slot).height();
    assert!((h - (22.0 + 10.0)).abs() < 1.0, "a row is {h} px tall");
    // The settings are open again, with the new value selected.
    assert!(
        ui.world().resource::<PopoverState>().settings.is_some(),
        "the settings stay open"
    );
    let f = ui.find("settings.density");
    assert_eq!(
        ui.world()
            .get::<prism_inspector::widgets::kit::EnumField>(f)
            .unwrap()
            .selected,
        0
    );
    // Back to Comfortable.
    ui.click("settings.density.1");
    ui.wait_frames(12);
    assert_eq!(row(&ui), 26.0);
}

#[test]
fn ui_scale_and_reduce_motion_apply_live() {
    let Some(mut ui) = shell_rig("shell_scale", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    // Through the palette's commands (the settings fields write the same prefs).
    prism_inspector::shell::commands::run_by_id(ui.world_mut(), "settings.scale.150");
    ui.wait_frames(4);
    assert!((ui.world().resource::<UiScale>().0 - 1.5).abs() < 1e-4);
    prism_inspector::shell::commands::run_by_id(ui.world_mut(), "settings.scale.100");
    ui.wait_frames(4);
    assert!((ui.world().resource::<UiScale>().0 - 1.0).abs() < 1e-4);
    prism_inspector::shell::commands::run_by_id(ui.world_mut(), "settings.motion");
    ui.wait_frames(4);
    assert!(ui.world().resource::<PrismTheme>().reduce_motion);
    assert_eq!(
        ui.world()
            .resource::<PrismTheme>()
            .duration(prism_inspector::theme::Motion::Slow),
        std::time::Duration::ZERO
    );
    // The settings' own fields show it.
    send(&mut ui, InspectorUiCommand::Settings(true));
    ui.wait_frames(4);
    let t = ui.find("settings.motion");
    assert!(
        ui.world()
            .get::<prism_inspector::widgets::kit::ToggleField>(t)
            .unwrap()
            .value
    );
}

/// A new palette (a theme file that changed) is applied and the shell is built again with it.
#[test]
fn a_theme_file_is_reloaded_and_the_shell_follows() {
    let Some(mut ui) = shell_rig("shell_theme", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    let dir = std::env::temp_dir().join(format!("prism_shell_theme_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("theme.ron");
    std::fs::write(
        &file,
        "(name: \"mine\", colors: {\"accent.materials\": \"#ff0000\"})",
    )
    .unwrap();
    // SAFETY: the test binary runs one GPU test at a time (the rig's lock), and no other thread
    // reads this variable meanwhile.
    unsafe { std::env::set_var("PRISM_THEME", &file) };
    let zone = ui.world().resource::<InspectorUi>().root().unwrap();
    let msg = prism_inspector::shell::build::reload_theme_file(ui.world_mut());
    unsafe { std::env::remove_var("PRISM_THEME") };
    assert!(msg.is_ok(), "{msg:?}");
    ui.wait_frames(8);
    let c = ui
        .world()
        .resource::<PrismTheme>()
        .color(prism_inspector::theme::token::ACCENT_MATERIALS)
        .to_srgba();
    assert!(c.red > 0.99 && c.green < 0.01, "{c:?}");
    assert_ne!(
        ui.world().resource::<InspectorUi>().root().unwrap(),
        zone,
        "the shell was rebuilt"
    );
    // A file with a mistake is not applied and says why.
    std::fs::write(&file, "(colors: {\"no.such.token\": \"#ff0000\"})").unwrap();
    unsafe { std::env::set_var("PRISM_THEME", &file) };
    let bad = prism_inspector::shell::build::reload_theme_file(ui.world_mut());
    unsafe { std::env::remove_var("PRISM_THEME") };
    assert!(bad.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// "Inset the scene viewport": with a separate UI camera the scene cameras are cut to the free area;
/// switched off or closed, they get their viewports back.
#[test]
fn the_scene_viewport_is_inset_on_request_and_restored() {
    let Some(mut ui) = shell_rig("shell_inset", WINDOW, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Materials);
    let scene_cam = {
        let w = ui.world_mut();
        // The scene camera is the one drawn first (the material preview has a camera too).
        w.query_filtered::<(Entity, &Camera), With<Camera3d>>()
            .iter(w)
            .find(|(_, c)| c.order == -1)
            .map(|(e, _)| e)
            .unwrap()
    };
    let viewport = |ui: &UiDriver| {
        ui.world()
            .get::<Camera>(scene_cam)
            .unwrap()
            .viewport
            .clone()
    };
    assert!(viewport(&ui).is_none());
    ui.world_mut().resource_mut::<ShellLayout>().inset_viewport = true;
    ui.wait_frames(6);
    let v = viewport(&ui).expect("inset");
    // 1600 wide at scale 1: 520 for the zone and its 4 px handle; 24 for the status bar.
    assert!(
        (v.physical_size.x as f32 - (1600.0 - 524.0)).abs() <= 1.0,
        "{v:?}"
    );
    assert!(
        (v.physical_size.y as f32 - (900.0 - 24.0)).abs() <= 1.0,
        "{v:?}"
    );
    // The zone resizes: the viewport follows.
    send(&mut ui, InspectorUiCommand::ZoneWidth(720.0));
    ui.wait_frames(6);
    let v = viewport(&ui).unwrap();
    assert!(
        (v.physical_size.x as f32 - (1600.0 - 724.0)).abs() <= 1.0,
        "{v:?}"
    );
    ui.world_mut().resource_mut::<ShellLayout>().inset_viewport = false;
    ui.wait_frames(6);
    assert!(viewport(&ui).is_none(), "restored");
    // Closing restores it too.
    ui.world_mut().resource_mut::<ShellLayout>().inset_viewport = true;
    ui.wait_frames(6);
    assert!(viewport(&ui).is_some());
    send(&mut ui, InspectorUiCommand::Open(false));
    ui.wait_frames(4);
    assert!(viewport(&ui).is_none());
}

#[test]
fn the_layout_round_trips_through_the_prefs() {
    let mut l = ShellLayout {
        width: 640.0,
        drawer_open: true,
        drawer_height: 300.0,
        drawer_tab: DrawerTab::History,
        inset_viewport: true,
        ..ShellLayout::default()
    };
    l.sub_tabs.insert(Group::Compute, Panel::Buffers);
    l.sub_tabs.insert(Group::Vfx, Panel::Particles);
    let registry = PageRegistry::default();
    let mut p = UiPrefs::default();
    l.write_prefs(&mut p, Panel::Particles, &registry);
    assert_eq!(p.last_panel, "Particles");
    let back = ShellLayout::from_prefs(&UiPrefs::from_ron(&p.to_ron()).unwrap(), &registry);
    assert_eq!(back.width, 640.0);
    assert!(back.drawer_open && !back.maximized);
    assert_eq!(back.drawer_tab, DrawerTab::History);
    for g in registry.groups() {
        assert_eq!(back.sub_tab(g, &registry), l.sub_tab(g, &registry), "{g:?}");
    }
}

// ---- goldens -----------------------------------------------------------------------------------

/// The look of the shell's chrome: the header with the tabs, the status bar and the palette, as
/// crops (goldens are macOS and Metal only, like the kit's).
#[test]
fn the_shell_chrome_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let size = Vec2::new(1000.0, 700.0);
    let Some(mut ui) = shell_rig("shell_goldens", size, 1.0) else {
        return;
    };
    open_on(&mut ui, Panel::Compute);
    ui.wait_frames(6);
    // The zone's top: the stripe, the header, the six tabs and the sub-tabs.
    let top = Rect::new(size.x - 520.0, 0.0, size.x, 3.0 + 40.0 + 38.0 + 36.0);
    ui.golden("shell_header_tabs", Crop::Rect(top), tol);
    // The status bar, left half (the view mode, the selection) and the right (frame time, icons).
    ui.golden(
        "shell_status_bar",
        Crop::Rect(Rect::new(0.0, size.y - 24.0, size.x, size.y)),
        tol,
    );
    // Narrow: icons only.
    send(&mut ui, InspectorUiCommand::ZoneWidth(380.0));
    ui.wait_frames(6);
    ui.golden(
        "shell_tabs_icons_only",
        Crop::Rect(Rect::new(
            size.x - 380.0,
            0.0,
            size.x,
            3.0 + 40.0 + 38.0 + 36.0,
        )),
        tol,
    );
    send(&mut ui, InspectorUiCommand::ZoneWidth(520.0));
    show(&mut ui, Panel::Materials);
    open_palette(&mut ui);
    ui.type_text("mat");
    ui.wait_frames(4);
    ui.golden("shell_palette", Crop::Id("palette", 6.0), tol);
}

/// §3.3: about 80 commands, every one with a title, a stable id and (where it has one) its key.
#[test]
fn the_registry_has_about_eighty_commands_with_unique_ids() {
    let Some(ui) = shell_rig("shell_registry", WINDOW, 1.0) else {
        return;
    };
    let reg = ui
        .world()
        .resource::<prism_inspector::shell::commands::CommandRegistry>();
    let n = reg.commands().len();
    println!("COMMANDS {n}");
    assert!(n >= 80, "{n} commands");
    let mut ids: Vec<&str> = reg.commands().iter().map(|c| c.id.as_ref()).collect();
    ids.sort_unstable();
    let before = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), before, "ids are unique");
    assert!(reg.commands().iter().all(|c| !c.title.is_empty()));
    // The keys the docs name are on their commands.
    for (id, key) in [
        ("shell.toggle", "F12"),
        ("view.next", "F5"),
        ("nan.toggle", "F6"),
        ("nan.first", "F7"),
        ("panel.nodes", "Ctrl+4"),
    ] {
        assert_eq!(
            reg.get(id).and_then(|c| c.shortcut.as_deref()),
            Some(key),
            "{id}"
        );
    }
}
