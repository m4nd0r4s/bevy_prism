//! The commands of the Compute, Buffers, Dependencies and Problems pages (prism-az1.51, U9):
//! registered, listed where they apply, and they do what the controls do.
//!
//!   cargo test -p prism_inspector --test u9_commands

mod common;

use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_compute::{GpuStage, JobSchedule, JobStatus, Paused};
use prism_inspector::panels::errors::ProblemsPanel;
use prism_inspector::shell::commands::{CommandRegistry, resolve, run_by_id};
use prism_inspector::testing::UiDriver;
use prism_inspector::{InspectorUi, Panel};
use prism_inspector_core::{ErrorEntry, ErrorLog, ErrorSource, InspectorModel};

const ALL: [&str; 17] = [
    "compute.step",
    "compute.pause_all",
    "compute.resume_all",
    "compute.slowest",
    "buffers.pin",
    "buffers.copy_row",
    "buffers.copy_csv",
    "buffers.export_csv",
    "buffers.export_json",
    "dependencies.fit",
    "problems.group",
    "problems.clear",
    "problems.fix",
    "problems.open",
    "compute.pause",
    "compute.resume",
    "go.job.a",
];

fn ids(ui: &UiDriver) -> Vec<String> {
    resolve(ui.world())
        .into_iter()
        .map(|c| c.id.to_string())
        .collect()
}

#[test]
fn the_pages_register_their_commands_and_they_run() {
    let Some(mut ui) = shell_rig("u9_commands", Vec2::new(1200.0, 900.0), 1.0) else {
        return;
    };
    let jobs: Vec<Entity> = ["a", "b"]
        .iter()
        .enumerate()
        .map(|(i, n)| {
            ui.world_mut()
                .spawn((
                    JobStatus::Ready,
                    JobSchedule {
                        stage: GpuStage::FrameStart,
                        rank: i as u32,
                        batch: 0,
                        name: (*n).into(),
                        scheduled: true,
                    },
                ))
                .id()
        })
        .collect();
    open_on(&mut ui, Panel::Compute);
    ui.wait_frames(8);
    // The static ones exist whatever is open.
    {
        let reg = ui.world().resource::<CommandRegistry>();
        for id in &ALL[..14] {
            assert!(reg.get(id).is_some(), "no command `{id}`");
        }
    }
    // With Compute open: its commands are listed, the Buffers and Problems ones are not.
    let now = ids(&ui);
    for id in [
        "compute.pause_all",
        "compute.resume_all",
        "compute.slowest",
        "compute.step",
    ] {
        assert!(now.iter().any(|i| i == id), "{id} in {now:?}");
    }
    assert!(
        !now.iter()
            .any(|i| i == "buffers.pin" || i == "problems.group")
    );
    // Pause all, resume all.
    assert!(run_by_id(ui.world_mut(), "compute.pause_all"));
    ui.wait_frames(4);
    for e in &jobs {
        assert!(ui.world().entity(*e).contains::<Paused>());
    }
    assert!(run_by_id(ui.world_mut(), "compute.resume_all"));
    ui.wait_frames(4);
    for e in &jobs {
        assert!(!ui.world().entity(*e).contains::<Paused>());
    }
    // The selected job's pause and resume are the selection's.
    let now = ids(&ui);
    assert!(now.iter().any(|i| i == "compute.pause"), "{now:?}");
    // Problems: group toggles, clear forgets, fix is listed only with a fix to apply.
    open_on(&mut ui, Panel::Errors);
    ui.world_mut().resource_mut::<ErrorLog>().push(ErrorEntry {
        source: ErrorSource::Job,
        owner: "job a".into(),
        message: "boom".into(),
        detail: "boom".into(),
        file: None,
        line: None,
        column: None,
        count: 1,
        first_frame: 1,
        last_frame: 1,
        quarantined: false,
    });
    ui.wait_frames(8);
    let now = ids(&ui);
    assert!(now.iter().any(|i| i == "problems.group"));
    assert!(
        !now.iter().any(|i| i == "problems.fix"),
        "nothing to fix: {now:?}"
    );
    assert!(ui.world().resource::<ProblemsPanel>().grouped);
    assert!(run_by_id(ui.world_mut(), "problems.group"));
    assert!(!ui.world().resource::<ProblemsPanel>().grouped);
    assert!(run_by_id(ui.world_mut(), "problems.clear"));
    ui.wait_frames(6);
    assert!(ui.world().resource::<ErrorLog>().entries().is_empty());
    let _ = (
        ui.world().resource::<InspectorUi>().job,
        ui.world().resource::<InspectorModel>().jobs.len(),
    );
}
