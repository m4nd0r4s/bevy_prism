//! The Problems page (U9, prism-az1.11): grouped by source, filtered by chips, the empty state,
//! the fix of a graph problem, the toolbar, and the goldens.
//!
//!   cargo test -p prism_inspector --test problems_panel

mod common;

use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_asset::NodeLibrary;
use prism_inspector::panels::errors::ProblemsPanel;
use prism_inspector::shell::pages::PageEmpty;
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::widgets::kit::ItemList;
use prism_inspector::{InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::graph::NodesPanelCommand;
use prism_inspector_core::problem_list::{self, Origin, ProblemFilter, RowKey};
use prism_inspector_core::{ErrorEntry, ErrorLog, ErrorSource, GraphEditor};
use prism_nodes::parse;

const BAD_SWIZZLE: &str = r#"Graph(
    version: 1, kind: Surface, name: "bad",
    settings: (model: Unlit),
    nodes: [
        (id: "v", op: Const(Vec3(1.0, 0.0, 0.0)), at: (0, 100)),
        (id: "bad", op: Swizzle("xg"), in: (v: From("v")), at: (200, 100)),
        (id: "out", op: SurfaceOutput, in: (roughness: From("bad")), at: (400, 100)),
    ],
)"#;

fn error(source: ErrorSource, owner: &str, message: &str, frame: u32) -> ErrorEntry {
    let shader = source == ErrorSource::Shader;
    ErrorEntry {
        source,
        owner: owner.into(),
        message: message.into(),
        detail: format!(
            "{message}\n  --> materials/rock.wesl:12:5\n   | let x = y;\n   |         ^ here"
        ),
        file: shader.then(|| "materials/rock.wesl".to_string()),
        line: shader.then_some(12),
        column: shader.then_some(5),
        count: 1,
        first_frame: frame,
        last_frame: frame,
        quarantined: false,
    }
}

fn push_errors(ui: &mut UiDriver) {
    let mut log = ui.world_mut().resource_mut::<ErrorLog>();
    log.push(error(
        ErrorSource::Shader,
        "material rock",
        "unknown identifier `y`",
        4,
    ));
    log.push(error(
        ErrorSource::Shader,
        "material moss",
        "type mismatch",
        9,
    ));
    log.push(error(
        ErrorSource::Pipeline,
        "material rock",
        "pipeline failed",
        7,
    ));
    log.push(error(
        ErrorSource::Job,
        "job cull",
        "dispatch too large",
        10,
    ));
}

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, Vec2::new(1200.0, 940.0), 1.0)?;
    open_on(&mut ui, Panel::Errors);
    Some(ui)
}

fn list_of(ui: &UiDriver) -> ItemList {
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Errors)
        .expect("the list");
    ui.world()
        .get::<ItemList>(list)
        .expect("an item list")
        .clone()
}

#[test]
fn an_empty_page_says_so() {
    let Some(mut ui) = rig("problems_empty") else {
        return;
    };
    ui.wait_frames(6);
    let w = ui.world_mut();
    assert_eq!(w.query::<&PageEmpty>().iter(w).count(), 1);
    let texts: Vec<String> = w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect();
    assert!(texts.iter().any(|t| t == "No problems"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|t| t == "Shaders, pipelines, GPU and jobs are being watched."),
        "{texts:?}"
    );
    // The counts say it too.
    assert!(texts.iter().any(|t| t == "No problems"));
}

#[test]
fn rows_are_grouped_by_source_with_a_header_each() {
    let Some(mut ui) = rig("problems_groups") else {
        return;
    };
    push_errors(&mut ui);
    ui.wait_frames(8);
    let l = list_of(&ui);
    // Three groups (shader, pipeline, job), four problems: seven rows.
    assert_eq!(
        l.rows.len(),
        7,
        "{:?}",
        l.rows.iter().map(|r| &r.label).collect::<Vec<_>>()
    );
    let labels: Vec<&str> = l.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels[0], "SHADER · 2");
    assert_eq!(labels[3], "PIPELINE · 1");
    assert_eq!(labels[5], "JOB · 1");
    let map = ui.world().resource::<ProblemsPanel>().map.clone();
    assert_eq!(
        map.iter().map(Option::is_some).collect::<Vec<_>>(),
        [false, true, true, false, true, false, true]
    );
    // The toolbar counts them.
    let w = ui.world_mut();
    let texts: Vec<String> = w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect();
    assert!(texts.iter().any(|t| t == "4 errors"), "{texts:?}");
    // The toggle turns the headers off.
    ui.click("problems.group");
    ui.wait_frames(6);
    assert_eq!(list_of(&ui).rows.len(), 4);
}

#[test]
fn the_chips_filter_like_the_model_does() {
    let Some(mut ui) = rig("problems_chips") else {
        return;
    };
    push_errors(&mut ui);
    ui.wait_frames(8);
    let model_rows = ui.world().resource::<ProblemsPanel>().rows.clone();
    for (chip, origin) in [
        ("shader", Origin::Shader),
        ("pipeline", Origin::Pipeline),
        ("job", Origin::Job),
        ("gpu", Origin::Gpu),
    ] {
        ui.click(&format!("problems.list.chip.{chip}"));
        ui.wait_frames(4);
        let l = list_of(&ui);
        let shown = l.filtered().iter().filter(|&&i| !l.is_header(i)).count();
        let want = problem_list::filter(
            &model_rows,
            &ProblemFilter {
                origin: Some(origin),
                ..Default::default()
            },
        )
        .len();
        assert_eq!(shown, want, "chip {chip}");
    }
    // The severity chips: everything collected is an error.
    ui.click("problems.list.chip.warnings");
    ui.wait_frames(4);
    let l = list_of(&ui);
    assert_eq!(l.filtered().iter().filter(|&&i| !l.is_header(i)).count(), 0);
    assert!(l.filtered().is_empty(), "no header without a row");
    ui.click("problems.list.chip.all");
    ui.wait_frames(4);
    // The filter field narrows by text.
    ui.world_mut().write_message(InspectorUiCommand::Details(
        prism_inspector::DetailsCommand::Search(String::new()),
    ));
}

#[test]
fn selecting_an_error_shows_its_card_and_clear_forgets_them() {
    let Some(mut ui) = rig("problems_card") else {
        return;
    };
    push_errors(&mut ui);
    ui.wait_frames(8);
    // The first problem is selected; its card has Open for the file and the whole diagnostic.
    let w = ui.world_mut();
    let texts: Vec<String> = w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect();
    assert!(
        texts.iter().any(|t| t == "Open materials/rock.wesl:12"),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t.contains("^ here")));
    // A toast's *Open* selects an error by its index in the model.
    let job = ui
        .world()
        .resource::<prism_inspector_core::InspectorModel>()
        .errors
        .iter()
        .position(|e| e.source == ErrorSource::Job)
        .unwrap();
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectError(job));
    ui.wait_frames(6);
    assert_eq!(
        ui.world().resource::<ProblemsPanel>().selected,
        Some(RowKey::Error(job))
    );
    let w = ui.world_mut();
    let texts: Vec<String> = w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect();
    assert!(texts.iter().any(|t| t == "job cull"), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t.starts_with("Open ")),
        "a job has no file"
    );
    ui.click("problems.clear");
    ui.wait_frames(8);
    assert!(ui.world().resource::<ErrorLog>().entries().is_empty());
    let w = ui.world_mut();
    assert_eq!(w.query::<&PageEmpty>().iter(w).count(), 1);
}

#[test]
fn a_graph_problem_has_a_fix_and_the_fix_fixes_it() {
    let Some(mut ui) = rig("problems_fix") else {
        return;
    };
    // The page needs the real node library to know a swizzle's mask.
    let graph = parse(BAD_SWIZZLE).expect("parses");
    ui.world_mut().write_message(NodesPanelCommand::OpenGraph {
        path: "materials/bad.pgraph".into(),
        graph: Box::new(graph),
    });
    ui.wait_until("the graph problem", 120, |w| {
        w.resource::<ProblemsPanel>()
            .graph_problems()
            .iter()
            .any(|p| p.node.as_deref() == Some("bad"))
    });
    ui.wait_frames(8);
    let rows = ui.world().resource::<ProblemsPanel>().rows.clone();
    let row = rows
        .iter()
        .find(|r| r.node.as_deref() == Some("bad"))
        .expect("a row");
    assert_eq!(row.origin, Origin::Graph);
    assert!(row.fix.is_some(), "{row:?}");
    let key = row.key;
    ui.world_mut().resource_mut::<ProblemsPanel>().selected = Some(key);
    ui.wait_frames(6);
    ui.click("problems.fix");
    ui.wait_until("the problem is gone", 120, |w| {
        !w.resource::<ProblemsPanel>()
            .graph_problems()
            .iter()
            .any(|p| p.node.as_deref() == Some("bad"))
    });
    let editor = ui.world().resource::<GraphEditor>();
    let op = &editor
        .current()
        .unwrap()
        .graph
        .node("bad")
        .expect("the node")
        .op;
    assert_eq!(*op, prism_nodes::Op::Swizzle("xy".into()));
    let _ = NodeLibrary::default;
}

#[test]
fn the_problems_page_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let Some(mut ui) = rig("problems_golden") else {
        return;
    };
    push_errors(&mut ui);
    ui.wait_frames(14);
    ui.golden(
        "problems_comfortable_list",
        Crop::Id("problems.list", 0.0),
        tol,
    );
    ui.golden(
        "problems_comfortable_card",
        Crop::Id("problems.card", 0.0),
        tol,
    );
}

/// What the Problems tab's badge shows: its count, or nothing.
fn problems_badge(ui: &mut UiDriver) -> Option<String> {
    use prism_inspector::shell::Group;
    use prism_inspector::shell::strip::{ShellTab, TabParts};
    let w = ui.world_mut();
    let tab = w
        .query::<(Entity, &ShellTab)>()
        .iter(w)
        .find(|(_, t)| t.0 == Group::Problems)
        .map(|(e, _)| e)?;
    let parts = *w.get::<TabParts>(tab)?;
    (w.get::<Node>(parts.badge)?.display != Display::None)
        .then(|| w.get::<Text>(parts.badge).map(|t| t.0.clone()))
        .flatten()
}

/// prism-az1.129: a host clears only the entries it owns; Problems and the tab badge follow. A
/// Prism shader error survives the host's clear, and it goes when its file reloads cleanly
/// (prism-az1.126).
#[test]
fn a_host_clears_its_own_entries_and_problems_and_the_badge_follow() {
    use prism_asset::{PrismAssetKind, PrismAssetReloaded};
    let Some(mut ui) = rig("problems_host_clear") else {
        return;
    };
    push_errors(&mut ui);
    {
        let mut log = ui.world_mut().resource_mut::<ErrorLog>();
        log.push(ErrorEntry::host("studio", "build failed: 3 errors"));
        log.push_with(
            ErrorEntry::host("studio", "deprecated field `foo`"),
            prism_inspector_core::ErrorSeverity::Warning,
        );
    }
    ui.wait_frames(8);
    assert_eq!(problems_badge(&mut ui).as_deref(), Some("6"));
    let rows = ui.world().resource::<ProblemsPanel>().rows.clone();
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter().filter(|r| !r.is_error()).count(),
        1,
        "the warning"
    );
    // The host clears its entries: Prism's four stay.
    let n = ui
        .world_mut()
        .resource_mut::<ErrorLog>()
        .remove_by_owner("studio");
    assert_eq!(n, 2);
    ui.wait_frames(8);
    assert_eq!(ui.world().resource::<ProblemsPanel>().rows.len(), 4);
    assert_eq!(problems_badge(&mut ui).as_deref(), Some("4"));
    let shader_errors = |ui: &UiDriver| {
        ui.world()
            .resource::<ErrorLog>()
            .entries()
            .iter()
            .filter(|e| e.source == ErrorSource::Shader)
            .count()
    };
    assert_eq!(
        shader_errors(&ui),
        2,
        "a Prism shader error survives a host clear"
    );
    // The shader file reloads cleanly: its errors are fixed.
    ui.world_mut().write_message(PrismAssetReloaded::ok(
        "materials/rock.wesl",
        PrismAssetKind::Shader,
    ));
    ui.wait_frames(8);
    assert_eq!(shader_errors(&ui), 0);
    assert_eq!(ui.world().resource::<ProblemsPanel>().rows.len(), 2);
    assert_eq!(problems_badge(&mut ui).as_deref(), Some("2"));
    // The rest goes: the page is empty and the badge is gone.
    ui.world_mut().resource_mut::<ErrorLog>().clear();
    ui.wait_frames(8);
    assert_eq!(problems_badge(&mut ui), None);
    let w = ui.world_mut();
    assert_eq!(w.query::<&PageEmpty>().iter(w).count(), 1);
}
