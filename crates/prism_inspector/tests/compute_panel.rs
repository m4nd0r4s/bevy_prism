//! The Compute page (U9, prism-az1.11): the frame strip against `PrismTimings`, the job list and
//! the job's card, the transport (`P`, `R`, `.`), the chart's readout and budget, the thread
//! inspector's rows, and the goldens.
//!
//!   cargo test -p prism_inspector --test compute_panel

mod common;

use bevy::prelude::*;
use common::shell::{open_on, shell_rig};
use prism_compute::{Dispatch, GpuStage, JobSchedule, JobStatus, NodeTiming, Paused, PrismTimings};
use prism_debug::{ThreadBinding, ThreadReport};
use prism_inspector::panels::compute::{
    ComputePanel, JobChart, StripBar, StripSummary, chart_readout, thread_rows,
};
use prism_inspector::testing::{Crop, UiDriver};
use prism_inspector::widgets::kit::ItemList;
use prism_inspector::widgets::plot::Plot;
use prism_inspector::{InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::InspectorModel;
use prism_inspector_core::frame_strip::FrameStrip;

const JOBS: [(&str, GpuStage, f64, u32); 3] = [
    ("cull_reset", GpuStage::FrameStart, 0.05, 64),
    ("cull_grass", GpuStage::BeforePrepass, 0.75, 4096),
    ("audit_grass", GpuStage::BeforePrepass, 0.20, 256),
];

fn timings() -> PrismTimings {
    PrismTimings {
        supported: None,
        inside_encoders: false,
        nodes: JOBS
            .iter()
            .map(|(n, s, ms, _)| NodeTiming {
                name: (*n).into(),
                stage: *s,
                gpu_ms: *ms,
                runs: 1,
            })
            .collect(),
        frames: 7,
    }
}

fn rig(name: &str) -> Option<(UiDriver, Vec<Entity>)> {
    let mut ui = shell_rig(name, Vec2::new(1200.0, 940.0), 1.0)?;
    let jobs: Vec<Entity> = JOBS
        .iter()
        .enumerate()
        .map(|(i, (n, s, _, threads))| {
            ui.world_mut()
                .spawn((
                    JobStatus::Ready,
                    JobSchedule {
                        stage: *s,
                        rank: i as u32,
                        batch: 0,
                        name: (*n).into(),
                        scheduled: true,
                    },
                    Dispatch::threads(*threads),
                ))
                .id()
        })
        .collect();
    ui.world_mut().insert_resource(timings());
    open_on(&mut ui, Panel::Compute);
    ui.wait_frames(10);
    Some((ui, jobs))
}

fn job_named(ui: &UiDriver, name: &str) -> Entity {
    ui.world()
        .resource::<InspectorModel>()
        .jobs
        .iter()
        .find(|j| j.name == name)
        .expect("a job")
        .entity
}

fn texts(ui: &mut UiDriver) -> Vec<String> {
    let w = ui.world_mut();
    w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect()
}

#[test]
fn the_frame_strip_is_prism_timings() {
    let Some((mut ui, _)) = rig("compute_strip") else {
        return;
    };
    let t = ui.world().resource::<PrismTimings>().clone();
    let strip = FrameStrip::of(&t);
    // The summary line is the strip's, which is the timings' total and longest.
    let summary = {
        let w = ui.world_mut();
        w.query_filtered::<&Text, With<StripSummary>>()
            .iter(w)
            .next()
            .map(|t| t.0.clone())
            .unwrap()
    };
    assert_eq!(summary, strip.summary());
    assert_eq!(summary, "Total 1.000 ms · longest cull_grass 0.750 ms");
    assert_eq!(strip.total_ms, t.total_ms());
    // One bar per node, in execution order, each as wide as its time.
    let w = ui.world_mut();
    let mut q = w.query::<(&StripBar, &Node)>();
    let bars: Vec<(String, f32)> = q.iter(w).map(|(b, n)| (b.0.clone(), n.flex_grow)).collect();
    assert_eq!(bars.len(), t.nodes.len());
    let total: f32 = bars.iter().map(|b| b.1).sum();
    for (b, n) in bars.iter().zip(&t.nodes) {
        assert_eq!(b.0, n.name);
        assert!(
            (b.1 / total - (n.gpu_ms / t.total_ms()) as f32).abs() < 0.002,
            "{} is {:.3} of the strip, the timings say {:.3}",
            b.0,
            b.1 / total,
            n.gpu_ms / t.total_ms()
        );
    }
    // The model's last time per job is the node's.
    let jobs = ui.world().resource::<InspectorModel>().jobs.clone();
    for (n, _, ms, _) in JOBS {
        let j = jobs.iter().find(|j| j.name == n).unwrap();
        assert_eq!(j.gpu_ms, Some(ms), "{n}");
    }
}

#[test]
fn a_click_on_a_bar_selects_its_job() {
    let Some((mut ui, _)) = rig("compute_strip_click") else {
        return;
    };
    let w = ui.world_mut();
    let target = w
        .query::<(Entity, &StripBar)>()
        .iter(w)
        .find(|(_, b)| b.0 == "audit_grass")
        .map(|(e, _)| e)
        .unwrap();
    let at = ui.rect_of(target).center();
    ui.click_at(at);
    ui.wait_frames(6);
    assert_eq!(
        ui.world().resource::<InspectorUi>().job,
        Some(job_named(&ui, "audit_grass"))
    );
}

#[test]
fn the_list_shows_state_dispatch_and_time() {
    let Some((ui, _)) = rig("compute_list") else {
        return;
    };
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Compute)
        .unwrap();
    let l = ui.world().get::<ItemList>(list).unwrap().clone();
    assert_eq!(l.rows.len(), 3);
    let cull = l.rows.iter().find(|r| r.label == "cull_grass").unwrap();
    assert_eq!(cull.badge, "ok");
    assert!(cull.path.contains("4096 × 1 × 1 threads"), "{}", cull.path);
    assert!(cull.path.contains("0.750 ms"), "{}", cull.path);
}

#[test]
fn pause_resume_and_step_by_button_and_by_key() {
    let Some((mut ui, _)) = rig("compute_transport") else {
        return;
    };
    let cull = job_named(&ui, "cull_grass");
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectJob(cull));
    ui.wait_frames(4);
    ui.click("compute.pause");
    ui.wait_frames(4);
    assert!(ui.world().entity(cull).contains::<Paused>());
    let model = ui.world().resource::<InspectorModel>();
    let j = model.jobs.iter().find(|j| j.entity == cull).unwrap();
    assert!(j.paused && j.paused_by_inspector);
    ui.click("compute.resume");
    ui.wait_frames(4);
    assert!(!ui.world().entity(cull).contains::<Paused>());
    // The keys.
    ui.key(KeyCode::KeyP);
    ui.wait_frames(4);
    assert!(ui.world().entity(cull).contains::<Paused>(), "P pauses");
    // `.` steps: the job runs for one frame (it loses `Paused`), then is paused again.
    ui.key(KeyCode::Period);
    ui.wait_frames(2);
    assert!(
        ui.world().entity(cull).contains::<Paused>(),
        "paused again after the step"
    );
    ui.key(KeyCode::KeyR);
    ui.wait_frames(4);
    assert!(!ui.world().entity(cull).contains::<Paused>(), "R resumes");
    // A paused job is in the Paused chip.
    ui.key(KeyCode::KeyP);
    ui.wait_frames(6);
    let list = ui
        .world()
        .resource::<InspectorUi>()
        .list(Panel::Compute)
        .unwrap();
    let l = ui.world().get::<ItemList>(list).unwrap();
    let paused = l.rows.iter().find(|r| r.label == "cull_grass").unwrap();
    assert_eq!(paused.badge, "paused");
}

#[test]
fn the_chart_reads_a_frame_and_turns_red_over_the_budget() {
    let h = [0.1, 0.2, 0.3];
    assert_eq!(chart_readout(&h, 1.0, 337), "0.300 ms · frame 337");
    assert_eq!(chart_readout(&h, 0.0, 337), "0.100 ms · frame 335");
    assert_eq!(chart_readout(&h, 0.5, 337), "0.200 ms · frame 336");
    assert_eq!(chart_readout(&[], 0.5, 1), "no samples yet");
    let Some((mut ui, _)) = rig("compute_chart") else {
        return;
    };
    let cull = job_named(&ui, "cull_grass");
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectJob(cull));
    ui.wait_frames(8);
    let color_of = |ui: &mut UiDriver| {
        let w = ui.world_mut();
        w.query::<(&JobChart, &Plot)>()
            .iter(w)
            .find(|(c, _)| c.0 == cull)
            .map(|(_, p)| p.color)
            .expect("a chart")
    };
    let calm = color_of(&mut ui);
    // 0.75 ms against a budget of 0.5: red.
    ui.world_mut()
        .resource_mut::<ComputePanel>()
        .budgets
        .insert("cull_grass".into(), 0.5);
    ui.wait_frames(4);
    let over = color_of(&mut ui);
    assert_ne!(calm, over);
    // A budget above it: calm again.
    ui.world_mut()
        .resource_mut::<ComputePanel>()
        .budgets
        .insert("cull_grass".into(), 2.0);
    ui.wait_frames(4);
    assert_eq!(color_of(&mut ui), calm);
    let t = texts(&mut ui);
    assert!(t.iter().any(|t| t == "0.750 ms"), "{t:?}");
}

fn le(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

#[test]
fn the_thread_result_marks_what_the_dispatch_changed() {
    let report = ThreadReport {
        job: Entity::from_raw_u32(1).unwrap(),
        gid: UVec3::new(17, 0, 0),
        frame: 3,
        hits: 1,
        watch: Vec::new(),
        bindings: vec![ThreadBinding {
            name: "blades".into(),
            element_type: "Blade".into(),
            index: 17,
            before: Some(le(&[1.0, 2.0, 3.0, 0.5])),
            after: Some(le(&[1.0, 2.5, 3.0, 0.5])),
            frame: 3,
            fields: vec![
                ("position".into(), 0, "vec3<f32>".into()),
                ("height".into(), 12, "f32".into()),
            ],
            error: None,
        }],
    };
    let rows = thread_rows(&report);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].label, "blades[17].position");
    assert_eq!(rows[0].before, "1, 2, 3");
    assert_eq!(rows[0].after, "1, 2.5, 3");
    assert!(rows[0].changed);
    assert_eq!(rows[1].label, "blades[17].height");
    assert!(!rows[1].changed, "{:?}", rows[1]);
}

#[test]
fn the_compute_page_goldens() {
    use prism_test::Tolerance;
    let tol = Tolerance::MaxDiff { max: 28, mean: 0.6 };
    let Some((mut ui, _)) = rig("compute_golden") else {
        return;
    };
    let cull = job_named(&ui, "cull_grass");
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectJob(cull));
    ui.wait_frames(12);
    ui.golden(
        "compute_comfortable_strip",
        Crop::Id("compute.strip", 6.0),
        tol,
    );
    ui.golden("compute_comfortable_list", Crop::Id("jobs.list", 0.0), tol);
    ui.golden(
        "compute_comfortable_card",
        Crop::Id("compute.card", 0.0),
        tol,
    );
}

/// Writes the Compute pictures of `docs/ux/img/u9/` from the rig: `cargo test -p prism_inspector
/// --test compute_panel -- --ignored pictures`.
#[test]
#[ignore = "writes pictures into docs/"]
fn pictures() {
    let out = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/ux/img/u9");
    std::fs::create_dir_all(&out).unwrap();
    let size = Vec2::new(1280.0, 1000.0);
    let Some(mut ui) = shell_rig("pic_compute", size, 1.0) else {
        return;
    };
    for (i, (n, s, _, threads)) in JOBS.iter().enumerate() {
        ui.world_mut().spawn((
            JobStatus::Ready,
            JobSchedule {
                stage: *s,
                rank: i as u32,
                batch: 0,
                name: (*n).into(),
                scheduled: true,
            },
            Dispatch::threads(*threads),
        ));
    }
    ui.world_mut().insert_resource(timings());
    open_on(&mut ui, Panel::Compute);
    ui.wait_frames(10);
    let cull = job_named(&ui, "cull_grass");
    ui.world_mut()
        .write_message(InspectorUiCommand::SelectJob(cull));
    ui.wait_frames(20);
    let p = ui.save(
        "u9_compute",
        Crop::Rect(Rect::new(size.x - 520.0, 0.0, size.x, size.y)),
    );
    std::fs::copy(&p, out.join("compute_rig.png")).unwrap();
}
