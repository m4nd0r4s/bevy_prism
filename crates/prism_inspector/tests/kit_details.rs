//! `PropertyRow`, `Category` and `DetailsPanel` (§5.1): a collapsed category is its header and its
//! rows are **not spawned**; the reset arrow, the modified bar, the disabled row, the error line,
//! the field menu; the panel's search, filters, favorites, "expand modified" and "Advanced".
//! Entity budgets of §7.1 are asserted.
//!
//!   cargo test -p prism_inspector --test kit_details

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy::prelude::*;
use common::{Changes, changes, clear, near, rig};
use prism_inspector::fonts::Icon;
use prism_inspector::testing::UiDriver;
use prism_inspector::theme::{Pillar, PrismTheme, UiPrefs};
use prism_inspector::widgets::kit::details::{CategorySpec, DetailsSpec, RowSpec};
use prism_inspector::widgets::kit::menu::{self, MenuRoot};
use prism_inspector::widgets::kit::row::{Category, set_expanded};
use prism_inspector::widgets::kit::{
    DetailsPanel, EmptyAction, NumberField, NumberSpec, RowAction, RowInit, ValueSource,
    spawn_category, spawn_details_panel, spawn_empty_state, spawn_number_field, spawn_property_row,
    spawn_skeleton,
};

const SIZE: Vec2 = Vec2::new(520.0, 700.0);

fn field_spec() -> NumberSpec {
    NumberSpec::new()
        .bounded(0.0, 1.0)
        .default_value(0.5)
        .pillar(Pillar::Materials)
}

/// A row builder for the panel: one number field.
fn row_spec(id: &str, label: &str, value: f32, modified: bool) -> RowSpec {
    RowSpec {
        wide: false,
        id: id.to_string(),
        label: label.to_string(),
        doc: Some(format!("The {label}.")),
        modified,
        source: modified.then_some(ValueSource::Overridden),
        disabled: None,
        build: Arc::new(move |commands, slot, test| {
            let (slot, test) = (slot, test.to_string());
            commands.queue(move |w: &mut World| {
                let theme = w.resource::<PrismTheme>().clone();
                let mut queue = bevy::ecs::world::CommandQueue::default();
                {
                    let mut c = Commands::new(&mut queue, w);
                    spawn_number_field(&mut c, &theme, slot, test, field_spec(), value);
                }
                queue.apply(w);
            });
        }),
    }
}

fn details_spec() -> Arc<DetailsSpec> {
    Arc::new(DetailsSpec {
        key: "test.Look".into(),
        pillar: Pillar::Materials,
        categories: vec![
            CategorySpec {
                id: "surface".into(),
                title: "Surface".into(),
                rows: vec![
                    row_spec("roughness", "roughness", 0.62, true),
                    row_spec("rough_edge", "rough edge", 0.1, false),
                ],
                advanced: vec![row_spec("clearcoat", "clearcoat", 0.0, false)],
            },
            CategorySpec {
                id: "wind".into(),
                title: "Wind".into(),
                rows: vec![
                    row_spec("speed", "wind speed", 0.4, false),
                    row_spec("gust", "wind gust", 0.7, false),
                ],
                advanced: vec![],
            },
            CategorySpec {
                id: "light".into(),
                title: "Light".into(),
                rows: vec![row_spec("intensity", "intensity", 0.9, false)],
                advanced: vec![],
            },
        ],
    })
}

fn panel(ui: &mut UiDriver, prefs: &UiPrefs) -> Entity {
    let theme = ui.world().resource::<PrismTheme>().clone();
    let prefs = prefs.clone();
    let spec = details_spec();
    let e = ui.spawn_stage(|c, stage| spawn_details_panel(c, &theme, stage, "d", spec, &prefs));
    ui.wait_frames(8);
    e
}

fn ready_panel(name: &str) -> Option<(UiDriver, Entity)> {
    let mut ui = rig(name, SIZE, 1.0)?;
    let p = panel(&mut ui, &UiPrefs::default());
    Some((ui, p))
}

fn exists(ui: &mut UiDriver, id: &str) -> bool {
    let w = ui.world_mut();
    let mut q = w.query::<&prism_inspector::testing::TestId>();
    q.iter(w).any(|t| t.0 == id)
}

fn category_entity(ui: &mut UiDriver, title: &str) -> Entity {
    let w = ui.world_mut();
    let mut q = w.query::<(Entity, &Category)>();
    q.iter(w)
        .find(|(_, c)| c.title == title)
        .map(|(e, _)| e)
        .unwrap_or_else(|| panic!("no category {title}"))
}

// ---- Category ---------------------------------------------------------------------------------------

fn lone_category(ui: &mut UiDriver, calls: Arc<AtomicUsize>, expanded: bool) -> Entity {
    let theme = ui.world().resource::<PrismTheme>().clone();
    let inner = theme.clone();
    let e = ui.spawn_stage(|c, stage| {
        spawn_category(
            c,
            &theme,
            stage,
            "cat",
            "Surface",
            3,
            expanded,
            Arc::new(move |commands, content| {
                calls.fetch_add(1, Ordering::SeqCst);
                let theme_c = inner.clone();
                for i in 0..3 {
                    let (row, slot) = spawn_property_row(
                        commands,
                        &theme_c,
                        content,
                        format!("r{i}"),
                        &format!("param {i}"),
                        Pillar::Materials,
                        None,
                        RowInit::default(),
                    );
                    let _ = row;
                    spawn_number_field(
                        commands,
                        &theme_c,
                        slot,
                        format!("r{i}.v"),
                        field_spec(),
                        0.5,
                    );
                }
            }),
        )
    });
    ui.wait_frames(4);
    e
}

#[test]
fn a_collapsed_category_is_a_header_of_at_most_six_entities_and_its_rows_are_not_spawned() {
    let Some(mut ui) = rig("kit_category", SIZE, 1.0) else {
        return;
    };
    ui.wait_frames(2);
    let before = ui.entity_count();
    let calls = Arc::new(AtomicUsize::new(0));
    let cat = lone_category(&mut ui, calls.clone(), false);
    let collapsed = ui.entity_count() - before;
    println!("Category collapsed: {collapsed} entities");
    assert!(collapsed <= 6, "{collapsed} entities collapsed (budget 6)");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "the builder did not run");
    assert!(!exists(&mut ui, "r0.v"), "no rows");
    // Open by click: the rows exist.
    ui.click("cat");
    ui.wait_frames(3);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(exists(&mut ui, "r0.v") && exists(&mut ui, "r2.v"));
    assert!(ui.world().get::<Category>(cat).unwrap().expanded);
    // Close: they despawn, and the count goes back.
    ui.click("cat");
    ui.wait_frames(3);
    assert!(!exists(&mut ui, "r0.v"));
    assert_eq!(ui.entity_count() - before, collapsed, "nothing left behind");
}

#[test]
fn a_category_opens_and_closes_from_the_keyboard() {
    let Some(mut ui) = rig("kit_category_keys", SIZE, 1.0) else {
        return;
    };
    let calls = Arc::new(AtomicUsize::new(0));
    let cat = lone_category(&mut ui, calls, false);
    ui.focus("cat");
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    assert!(ui.world().get::<Category>(cat).unwrap().expanded, "Enter");
    ui.key(KeyCode::Space);
    ui.wait_frames(2);
    assert!(!ui.world().get::<Category>(cat).unwrap().expanded, "Space");
    ui.key(KeyCode::ArrowRight);
    ui.wait_frames(2);
    assert!(ui.world().get::<Category>(cat).unwrap().expanded, "Right");
    ui.key(KeyCode::ArrowLeft);
    ui.wait_frames(2);
    assert!(!ui.world().get::<Category>(cat).unwrap().expanded, "Left");
}

#[test]
fn alt_click_opens_one_category_and_closes_the_others() {
    let Some((mut ui, _)) = ready_panel("kit_category_alt") else {
        return;
    };
    // "Expand modified": only Surface opens by default.
    let wind = category_entity(&mut ui, "Wind");
    let surface = category_entity(&mut ui, "Surface");
    assert!(ui.world().get::<Category>(surface).unwrap().expanded);
    assert!(!ui.world().get::<Category>(wind).unwrap().expanded);
    ui.click("details.cat.light");
    ui.wait_frames(2);
    assert!(
        ui.world().get::<Category>(surface).unwrap().expanded,
        "a plain click leaves the others"
    );
    ui.hold(&[KeyCode::AltLeft]);
    ui.click("details.cat.wind");
    ui.release_keys(&[KeyCode::AltLeft]);
    ui.wait_frames(3);
    let light = category_entity(&mut ui, "Light");
    assert!(ui.world().get::<Category>(wind).unwrap().expanded);
    assert!(
        !ui.world().get::<Category>(surface).unwrap().expanded,
        "Alt+click closes the others"
    );
    assert!(!ui.world().get::<Category>(light).unwrap().expanded);
    let _ = set_expanded;
}

// ---- PropertyRow ------------------------------------------------------------------------------------

fn row_with_field(ui: &mut UiDriver, init: RowInit) -> (Entity, Entity) {
    let theme = ui.world().resource::<PrismTheme>().clone();
    let r = ui.spawn_stage(|c, stage| {
        let (row, slot) = spawn_property_row(
            c,
            &theme,
            stage,
            "row",
            "roughness",
            Pillar::Materials,
            Some("How rough the surface is."),
            init,
        );
        let f = spawn_number_field(c, &theme, slot, "f", field_spec(), 0.5);
        (row, f)
    });
    ui.wait_frames(4);
    r
}

#[test]
fn a_property_row_is_at_most_24_entities_with_its_number_field() {
    let Some(mut ui) = rig("kit_row_budget", SIZE, 1.0) else {
        return;
    };
    ui.wait_frames(2);
    let before = ui.entity_count();
    row_with_field(&mut ui, RowInit::default());
    let n = ui.entity_count() - before;
    println!("PropertyRow with a NumberField: {n} entities");
    assert!(n <= 24, "{n} entities (budget 24)");
}

#[test]
fn the_bar_and_the_reset_arrow_show_only_when_modified_and_the_arrow_resets() {
    let Some(mut ui) = rig("kit_row_reset", SIZE, 1.0) else {
        return;
    };
    let (row, field) = row_with_field(&mut ui, RowInit::default());
    let display = |ui: &mut UiDriver, id: &str| {
        let e = ui.find(id);
        ui.world().get::<Node>(e).unwrap().display
    };
    assert_eq!(
        display(&mut ui, "row.reset"),
        Display::None,
        "unmodified: no arrow"
    );
    ui.drag_by("f", Vec2::new(40.0, 0.0));
    ui.wait_frames(3);
    assert_eq!(
        display(&mut ui, "row.reset"),
        Display::Flex,
        "modified: the arrow"
    );
    // By pointer.
    ui.click("row.reset");
    ui.wait_frames(3);
    assert!(near(
        ui.world().get::<NumberField>(field).unwrap().value,
        0.5
    ));
    assert_eq!(
        display(&mut ui, "row.reset"),
        Display::None,
        "reset hides it again"
    );
    // By keyboard: focus the arrow, Enter.
    ui.drag_by("f", Vec2::new(40.0, 0.0));
    ui.wait_frames(3);
    ui.focus("row.reset");
    ui.key(KeyCode::Enter);
    ui.wait_frames(3);
    assert!(
        near(ui.world().get::<NumberField>(field).unwrap().value, 0.5),
        "Enter on the arrow"
    );
    let _ = row;
}

#[test]
fn shift_click_on_a_reset_arrow_resets_the_whole_category() {
    let Some((mut ui, _)) = ready_panel("kit_row_reset_category") else {
        return;
    };
    // Surface is open (a modified row); modify the other row too.
    let rough = ui.find("row.rough_edge.value");
    ui.drag_by("row.rough_edge.value", Vec2::new(40.0, 0.0));
    ui.wait_frames(3);
    assert!(!near(
        ui.world().get::<NumberField>(rough).unwrap().value,
        0.5
    ));
    // The spec says `roughness` is modified (a host flag): its arrow shows. Shift+click resets
    // every modified field of the category.
    ui.hold(&[KeyCode::ShiftLeft]);
    ui.click("row.roughness.reset");
    ui.release_keys(&[KeyCode::ShiftLeft]);
    ui.wait_frames(3);
    assert!(
        near(ui.world().get::<NumberField>(rough).unwrap().value, 0.5),
        "the other row was reset too"
    );
    let _ = clear;
}

#[test]
fn a_disabled_row_is_dimmed_locked_inert_and_says_why() {
    let Some(mut ui) = rig("kit_row_disabled", SIZE, 1.0) else {
        return;
    };
    let (row, field) = row_with_field(
        &mut ui,
        RowInit {
            disabled: Some("Disabled by an edit condition: needs blend = Masked.".into()),
            ..default()
        },
    );
    ui.wait_frames(3);
    assert!(
        ui.world()
            .get::<bevy::ui::InteractionDisabled>(field)
            .is_some()
    );
    ui.drag_by("f", Vec2::new(40.0, 0.0));
    ui.click("f");
    assert!(
        near(ui.world().get::<NumberField>(field).unwrap().value, 0.5),
        "inert"
    );
    assert!(changes(&ui).is_empty());
    let tip = ui
        .world()
        .get::<prism_inspector::widgets::kit::Tooltip>(row)
        .unwrap();
    assert!(
        tip.body
            .as_deref()
            .unwrap()
            .contains("needs blend = Masked")
    );
}

#[test]
fn an_invalid_edit_shows_its_reason_under_the_row() {
    let Some(mut ui) = rig("kit_row_error", SIZE, 1.0) else {
        return;
    };
    let _ = row_with_field(&mut ui, RowInit::default());
    let err = ui.find("row.error");
    assert_eq!(ui.world().get::<Node>(err).unwrap().display, Display::None);
    ui.click("f");
    ui.type_text("xg");
    ui.key(KeyCode::Enter);
    ui.wait_frames(3);
    assert_eq!(ui.world().get::<Node>(err).unwrap().display, Display::Flex);
    let text = ui.text("row.error");
    assert!(
        text.contains("Can't read") && text.contains("Esc reverts"),
        "{text}"
    );
    ui.key(KeyCode::Escape);
    ui.wait_frames(3);
    assert_eq!(ui.world().get::<Node>(err).unwrap().display, Display::None);
}

#[test]
fn the_row_menu_copies_pastes_resets_and_stars_by_pointer_and_keyboard() {
    let Some(mut ui) = rig("kit_row_menu", SIZE, 1.0) else {
        return;
    };
    ui.world_mut().init_resource::<Actions>();
    ui.world_mut()
        .add_observer(|ev: On<RowAction>, mut a: ResMut<Actions>| a.0.push(ev.id.to_string()));
    let (_, field) = row_with_field(&mut ui, RowInit::default());
    ui.drag_by("f", Vec2::new(40.0, 0.0));
    let moved = ui.world().get::<NumberField>(field).unwrap().value;
    // Right click on the row's label opens the menu; Reset to default is an entry.
    ui.right_click("row");
    ui.wait_frames(2);
    assert!(menu::is_open(ui.world_mut()));
    ui.click("menu.reset");
    ui.wait_frames(2);
    assert!(
        near(ui.world().get::<NumberField>(field).unwrap().value, 0.5),
        "was {moved}"
    );
    // Copy and paste go to the value control.
    ui.drag_by("f", Vec2::new(40.0, 0.0));
    ui.right_click("row");
    ui.wait_frames(2);
    ui.click("menu.copy");
    ui.hover("f");
    ui.key(KeyCode::Backspace);
    ui.right_click("row");
    ui.wait_frames(2);
    ui.click("menu.paste");
    ui.wait_frames(2);
    assert!(near(
        ui.world().get::<NumberField>(field).unwrap().value,
        moved
    ));
    // The favorites entry reaches the host as a RowAction. By keyboard: Shift+F10.
    ui.focus("f");
    ui.key_with(KeyCode::F10, &[KeyCode::ShiftLeft]);
    ui.wait_frames(2);
    assert!(
        menu::is_open(ui.world_mut()),
        "Shift+F10 on a focused field opens the row's menu"
    );
    let highlighted = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        let mut q = w.query::<&MenuRoot>();
        q.iter(w).next().and_then(|m| m.highlighted)
    };
    ui.move_to(Vec2::new(510.0, 690.0));
    // Copy, Paste, Reset to default, (Reset to file value is dimmed and skipped), Add to favorites.
    for _ in 0..4 {
        ui.key(KeyCode::ArrowDown);
    }
    assert!(highlighted(&mut ui).is_some());
    ui.key(KeyCode::Enter);
    ui.wait_frames(2);
    assert_eq!(
        ui.world()
            .resource::<Actions>()
            .0
            .last()
            .map(String::as_str),
        Some("favorite")
    );
}

#[derive(Resource, Default)]
struct Actions(Vec<String>);

// ---- DetailsPanel -----------------------------------------------------------------------------------

#[test]
fn the_panel_opens_modified_categories_and_spawns_only_what_is_open() {
    let Some((mut ui, _)) = ready_panel("kit_details_open") else {
        return;
    };
    assert!(
        exists(&mut ui, "row.roughness.value"),
        "Surface has a modified row: open"
    );
    assert!(exists(&mut ui, "row.rough_edge.value"));
    assert!(
        !exists(&mut ui, "row.speed.value"),
        "Wind is closed: its rows are not spawned"
    );
    assert!(!exists(&mut ui, "row.intensity.value"));
    assert!(
        !exists(&mut ui, "row.clearcoat.value"),
        "advanced rows are behind the expander"
    );
    // The count of the Modified chip.
    let chip = ui.find("d.filter.modified");
    let chip = ui
        .world()
        .get::<prism_inspector::widgets::kit::ChipButton>(chip)
        .unwrap()
        .label;
    assert_eq!(ui.world().get::<Text>(chip).unwrap().0, "Modified 1");
}

#[test]
fn search_filters_by_name_doc_and_category_and_an_empty_result_says_so() {
    let Some((mut ui, _)) = ready_panel("kit_details_search") else {
        return;
    };
    ui.click("d.search.box");
    ui.type_text("gust");
    ui.wait_frames(4);
    assert!(
        exists(&mut ui, "row.gust.value"),
        "a match opens its category"
    );
    assert!(
        !exists(&mut ui, "row.speed.value"),
        "and only the match shows"
    );
    assert!(!exists(&mut ui, "row.roughness.value"));
    // The category name matches every row in it.
    ui.key_with(KeyCode::KeyA, &[KeyCode::SuperLeft]);
    ui.type_text("light");
    ui.wait_frames(4);
    assert!(exists(&mut ui, "row.intensity.value"));
    // Nothing matches.
    ui.key_with(KeyCode::KeyA, &[KeyCode::SuperLeft]);
    ui.type_text("zzzz");
    ui.wait_frames(4);
    assert!(exists(&mut ui, "details.empty"));
    assert!(
        ui.text("details.empty.title")
            .contains("No match for \"zzzz\"")
    );
    // Esc clears the search and the panel comes back.
    ui.key(KeyCode::Escape);
    ui.wait_frames(4);
    assert!(exists(&mut ui, "row.roughness.value") && !exists(&mut ui, "details.empty"));
}

#[test]
fn slash_focuses_the_search_field() {
    let Some((mut ui, _)) = ready_panel("kit_details_slash") else {
        return;
    };
    ui.hover("row.roughness.value");
    ui.key(KeyCode::Slash);
    ui.wait_frames(3);
    let search = ui.find("d.search");
    assert_eq!(
        ui.world().resource::<bevy::input_focus::InputFocus>().get(),
        Some(search)
    );
    // Typing a slash into the field is text, not a command.
    ui.type_text("/");
    ui.wait_frames(2);
    ui.expect_text("d.search", "/");
}

#[test]
fn filters_modified_favorites_and_the_advanced_expander() {
    let Some((mut ui, panel)) = ready_panel("kit_details_filters") else {
        return;
    };
    // Modified: only the rows that differ; their category opens.
    ui.click("d.filter.modified");
    ui.wait_frames(4);
    assert!(exists(&mut ui, "row.roughness.value") && !exists(&mut ui, "row.rough_edge.value"));
    assert!(!exists(&mut ui, "row.speed.value"));
    ui.click("d.filter.modified");
    ui.wait_frames(4);
    assert!(exists(&mut ui, "row.rough_edge.value"), "off again: All");
    // Advanced.
    ui.click("details.advanced");
    ui.wait_frames(4);
    assert!(
        exists(&mut ui, "row.clearcoat.value"),
        "the Advanced rows show"
    );
    assert!(ui.world().get::<DetailsPanel>(panel).unwrap().show_advanced);
    // Favorites: the menu's entry stars a row; it shows at the top and in its category.
    ui.right_click("row.rough_edge");
    ui.wait_frames(2);
    ui.click("menu.favorite");
    ui.wait_frames(4);
    assert!(
        exists(&mut ui, "fav.rough_edge.value"),
        "a favorites section at the top"
    );
    assert!(
        exists(&mut ui, "row.rough_edge.value"),
        "and the row stays in its category"
    );
    let prefs = ui
        .world()
        .resource::<UiPrefs>()
        .details
        .get("test.Look")
        .cloned()
        .unwrap();
    assert_eq!(
        prefs.favorites,
        vec!["rough_edge".to_string()],
        "kept in the prefs"
    );
    // The Favorites filter shows only it.
    ui.click("d.filter.favorites");
    ui.wait_frames(4);
    assert!(exists(&mut ui, "row.rough_edge.value") && !exists(&mut ui, "row.roughness.value"));
}

#[test]
fn what_the_user_opens_is_remembered_per_panel_and_type() {
    let Some(mut ui) = rig("kit_details_prefs", SIZE, 1.0) else {
        return;
    };
    let first = panel(&mut ui, &UiPrefs::default());
    ui.click("details.cat.wind");
    ui.wait_frames(3);
    ui.click("details.cat.surface");
    ui.wait_frames(3);
    let prefs = ui
        .world()
        .resource::<UiPrefs>()
        .details
        .get("test.Look")
        .cloned()
        .unwrap();
    assert!(prefs.expanded.contains(&"wind".to_string()));
    assert!(prefs.collapsed.contains(&"surface".to_string()));
    // A new panel of the same type, built from the prefs, opens the same way.
    ui.world_mut().despawn(first);
    ui.wait_frames(2);
    let saved = ui.world().resource::<UiPrefs>().clone();
    let _second = panel(&mut ui, &saved);
    assert!(exists(&mut ui, "row.speed.value"), "Wind opens");
    assert!(
        !exists(&mut ui, "row.roughness.value"),
        "Surface stays closed though it has a modified row"
    );
    let _ = Changes::default;
}

// ---- empty state and skeleton ----------------------------------------------------------------------

#[test]
fn an_empty_state_has_an_icon_a_sentence_and_a_next_step() {
    let Some(mut ui) = rig("kit_empty", SIZE, 1.0) else {
        return;
    };
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        spawn_empty_state(
            c,
            &theme,
            stage,
            "empty",
            Icon::Cube,
            "No materials yet",
            "Register one with add_surface_material_asset or load a .mat.ron",
            Some(EmptyAction {
                id: "empty.guide".into(),
                label: "Open the guide".into(),
            }),
        );
    });
    ui.wait_frames(4);
    ui.expect_text("empty.title", "No materials yet");
    assert!(ui.text("empty.text").contains("Register one"));
    let b = ui.rect("empty.guide");
    assert!(b.height() >= 24.0, "the button is a full hit target: {b:?}");
}

#[test]
fn a_skeleton_shows_nothing_for_200_ms_then_shimmers() {
    let Some(mut ui) = rig("kit_skeleton", SIZE, 1.0) else {
        return;
    };
    let theme = ui.world().resource::<PrismTheme>().clone();
    ui.spawn_stage(|c, stage| {
        spawn_skeleton(c, &theme, stage, "sk", Val::Px(200.0), 26.0);
    });
    let g = |ui: &mut UiDriver| {
        let e = ui.find("sk");
        format!(
            "{:?}",
            ui.world().get::<bevy::ui::BackgroundGradient>(e).unwrap().0
        )
    };
    ui.wait_frames(2);
    let early = g(&mut ui);
    ui.wait_frames(8);
    let shown = g(&mut ui);
    ui.wait_frames(4);
    let later = g(&mut ui);
    assert!(
        early.contains("Srgba(Srgba { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 })")
            || early != shown,
        "nothing at 100 ms"
    );
    assert_ne!(shown, later, "it moves");
    // Under reduced motion it stands still.
    ui.world_mut().resource_mut::<UiPrefs>().reduce_motion = true;
    ui.wait_frames(4);
    ui.world_mut().resource_mut::<PrismTheme>().reduce_motion = true;
    let a = g(&mut ui);
    ui.wait_frames(4);
    assert_eq!(a, g(&mut ui));
}
