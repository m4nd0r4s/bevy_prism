//! Compute panel: jobs (state, stage, mean GPU time) and, for the selected one, the timings
//! chart, pause/resume, one frame at a time and the thread inspector (`SelectThread`).

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_compute::JobStatus;
use prism_inspector_core::{InspectorCommand, InspectorModel, JobEntry};

use super::{InspectorUi, Panel, clear, fill_list, kv};
use crate::widgets::controls::{button, number};
use crate::widgets::plot::{Plot, PlotMode, spawn_plot};
use crate::widgets::style::{InspectorFonts, TextStyle, row, text};
use crate::widgets::{VirtualTable, VirtualTableData};

/// The timings chart of the selected job.
#[derive(Component)]
pub struct JobPlot(pub Entity);

/// The state/time text of the selected job.
#[derive(Component)]
pub struct JobStatusText(pub Entity);

/// The thread inspector report text.
#[derive(Component)]
pub struct ThreadReportText;

/// The requested thread (`gid.x`) of the selected job.
#[derive(Component)]
pub struct ThreadGid(pub Entity, pub u32);

fn status(j: &JobEntry) -> String {
    if j.quarantined {
        return "quarantine".into();
    }
    if j.paused {
        return "paused".into();
    }
    match &j.status {
        JobStatus::Pending => "pending".into(),
        JobStatus::Ready => "ok".into(),
        JobStatus::Error(_) => "error".into(),
    }
}

fn ms(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |v| format!("{v:.3}"))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    fonts: Res<InspectorFonts>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut plots: Query<(&JobPlot, &mut Plot)>,
    mut texts: Query<(&JobStatusText, &mut Text), Without<ThreadReportText>>,
    mut report: Query<&mut Text, With<ThreadReportText>>,
    inspector: prism_inspector_core::Inspector,
    mut built: Local<Option<Entity>>,
    mut epoch: Local<u32>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Compute), ui.details(Panel::Compute)) else {
        return;
    };
    if ui.rebuilt(Panel::Compute, &mut epoch) {
        *built = None;
    }
    let rows = model
        .jobs
        .iter()
        .map(|j| {
            vec![
                j.name.clone(),
                status(j),
                j.stage.map_or_else(|| "—".into(), |s| format!("{s:?}")),
                ms(j.mean_ms),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    if ui
        .job
        .is_none_or(|e| !model.jobs.iter().any(|j| j.entity == e))
    {
        ui.job = model.jobs.first().map(|j| j.entity);
    }
    let Some(j) = ui
        .job
        .and_then(|e| model.jobs.iter().find(|j| j.entity == e))
    else {
        return;
    };
    if *built != Some(j.entity) {
        clear(&mut commands, &children, detail);
        build_detail(&mut commands, &fonts, detail, j);
        *built = Some(j.entity);
        return;
    }
    for (p, mut plot) in &mut plots {
        if p.0 == j.entity && plot.samples != j.history {
            plot.samples.clone_from(&j.history);
        }
    }
    for (t, mut text) in &mut texts {
        if t.0 == j.entity {
            let s = format!(
                "{} · last {} ms · mean {} ms{}",
                status(j),
                ms(j.gpu_ms),
                ms(j.mean_ms),
                match &j.status {
                    JobStatus::Error(e) => format!(" · {}", e.lines().next().unwrap_or_default()),
                    _ => String::new(),
                }
            );
            if text.0 != s {
                text.0 = s;
            }
        }
    }
    if let Ok(mut t) = report.single_mut() {
        let s = match inspector.thread() {
            Some(r) => {
                let mut s = format!("thread {:?} · hits {}", r.gid, r.hits);
                for (slot, w) in &r.watch {
                    s.push_str(&format!("\nwatch[{slot}] {w:?}"));
                }
                for b in &r.bindings {
                    s.push_str(&format!("\n{}[{}] ({})", b.name, b.index, b.element_type));
                    s.push_str(&format!(
                        "\n  before: {}",
                        binding_text(b, b.before.as_ref())
                    ));
                    s.push_str(&format!(
                        "\n  after:  {}",
                        binding_text(b, b.after.as_ref())
                    ));
                }
                s
            }
            None => "(no thread selected)".into(),
        };
        if t.0 != s {
            t.0 = s;
        }
    }
}

/// An element read by the thread inspector, per field when the struct is known.
pub fn binding_text(b: &prism_debug::ThreadBinding, bytes: Option<&Vec<u8>>) -> String {
    if let Some(error) = &b.error {
        return error.clone();
    }
    let Some(bytes) = bytes else {
        return "—".into();
    };
    if b.fields.is_empty() {
        let words: Vec<String> = bytes
            .chunks(4)
            .take(8)
            .map(|c| {
                let w = u32::from_le_bytes([
                    c[0],
                    c[1],
                    c.get(2).copied().unwrap_or(0),
                    c.get(3).copied().unwrap_or(0),
                ]);
                format!("{:.4}", f32::from_bits(w))
            })
            .collect();
        return words.join(", ");
    }
    b.fields
        .iter()
        .map(|(name, offset, ty)| {
            let f = prism_inspector_core::FieldLayout {
                name: name.clone(),
                ty: ty.clone(),
                offset: u64::from(*offset),
                size: 0,
            };
            format!(
                "{name}={}",
                prism_inspector_core::layout::format_field(bytes, 0, &f)
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn build_detail(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, j: &JobEntry) {
    let e = j.entity;
    commands.spawn((
        text(fonts, j.name.clone(), TextStyle::Header),
        ChildOf(parent),
    ));
    kv(commands, fonts, parent, "kernel", j.kind.clone());
    kv(
        commands,
        fonts,
        parent,
        "scope",
        if j.per_view { "per view" } else { "global" },
    );
    kv(commands, fonts, parent, "resources", j.resources.join(", "));
    commands.spawn((
        text(fonts, "", TextStyle::Mono),
        JobStatusText(e),
        ChildOf(parent),
    ));
    let p = spawn_plot(
        commands,
        parent,
        Plot {
            samples: j.history.clone(),
            mode: PlotMode::Lines,
            ..default()
        },
        440.0,
        70.0,
    );
    commands.entity(p).insert(JobPlot(e));
    let actions = commands.spawn((row(6.0), ChildOf(parent))).id();
    button(commands, actions, "Pause", false).observe(
        move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::PauseJob(e));
        },
    );
    button(commands, actions, "Resume", false).observe(
        move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::ResumeJob(e));
        },
    );
    button(commands, actions, "1 frame", false).observe(
        |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::StepFrame);
        },
    );
    let thread = commands.spawn((row(6.0), ChildOf(parent))).id();
    commands.spawn((text(fonts, "thread x", TextStyle::Dim), ChildOf(thread)));
    number(commands, thread, 0.0)
        .insert(ThreadGid(e, 0))
        .observe(|ev: On<ValueChange<f32>>, mut q: Query<&mut ThreadGid>| {
            if let Ok(mut g) = q.get_mut(ev.source) {
                g.1 = ev.value.max(0.0) as u32;
            }
        });
    button(commands, thread, "Inspect thread", true).observe(
        move |_: On<Activate>,
              gids: Query<&ThreadGid>,
              mut out: MessageWriter<InspectorCommand>| {
            let x = gids.iter().find(|g| g.0 == e).map_or(0, |g| g.1);
            out.write(InspectorCommand::SelectThread {
                job: e,
                gid: UVec3::new(x, 0, 0),
            });
        },
    );
    commands.spawn((
        text(fonts, "", TextStyle::Mono),
        ThreadReportText,
        ChildOf(parent),
    ));
}
