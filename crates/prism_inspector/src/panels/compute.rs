//! Compute page (Jobs; `docs/ux-overhaul-proposal.md` §5.3): the frame at a glance and one job in
//! detail.
//!
//! - **The frame strip** at the top: every node of the last resolved frame as a bar on a shared
//!   time axis, colored by stage, with the total and the longest named; hover gives the node's
//!   time, a click selects its job ([`prism_inspector_core::frame_strip`], from
//!   [`PrismTimings`]). Without timestamp queries it says so.
//! - **The transport**: pause, resume and step one frame (`P`, `R`, `.`), on the selected job.
//! - **A banner** for a job in quarantine, with *Resume*.
//! - **The job list** is the kit's [`ItemList`]: a state badge, the dispatch, the last time and the
//!   error on the second line, chips by state.
//! - **The job** on the Details panel: its state, a real timings chart (a y axis in ms, a hover
//!   readout `0.278 ms · frame 337`, the mean, a budget the user sets that turns the line red
//!   above it) and the thread inspector (`x y z` fields, *Inspect*, and the values before and
//!   after with the fields that changed marked).

use std::collections::HashMap;
use std::sync::Arc;

use bevy::input_focus::InputFocus;
use bevy::picking::events::{PointerClick, PointerMove};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_compute::{GpuStage, JobStatus, PrismTimings};
use prism_debug::ThreadReport;
use prism_inspector_core::frame_strip::FrameStrip;
use prism_inspector_core::{InspectorCommand, InspectorModel, JobEntry};

use super::{InspectorUi, Panel, clear};
use crate::fonts::Icon;
use crate::theme::{Pillar, PrismTheme, TextRole, UiPrefs, token};
use crate::widgets::kit::common::tid;
use crate::widgets::kit::details::{CategorySpec, DetailsSpec, RowSpec};
use crate::widgets::kit::{
    ButtonKind, ChipTone, Ellipsis, ItemChip, ItemList, ItemRow, NumberSpec, Tooltip, spawn_button,
    spawn_chip, spawn_details_panel, spawn_number_field,
};
use crate::widgets::plot::{Plot, PlotMode};
use crate::widgets::style::{column, row};

const PILLAR: Pillar = Pillar::Compute;

/// The chips of the job list: `All` and the states.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "ok",
            label: "OK",
            tag: Some(TAG_OK),
        },
        ItemChip {
            id: "paused",
            label: "Paused",
            tag: Some(TAG_PAUSED),
        },
        ItemChip {
            id: "errors",
            label: "Errors",
            tag: Some(TAG_ERROR),
        },
    ]
}

const TAG_OK: u32 = 1 << 1;
const TAG_PAUSED: u32 = 1 << 2;
const TAG_ERROR: u32 = 1 << 3;

/// What a job's state is called, how it looks and which chip it belongs to.
fn state_of(j: &JobEntry) -> (&'static str, ChipTone, Icon, u32) {
    if j.quarantined {
        return ("quarantine", ChipTone::Err, Icon::Lock, TAG_ERROR);
    }
    if j.paused {
        return ("paused", ChipTone::Neutral, Icon::Pause, TAG_PAUSED);
    }
    match &j.status {
        JobStatus::Pending => ("pending", ChipTone::Info, Icon::Busy, TAG_OK),
        JobStatus::Ready => ("ok", ChipTone::Ok, Icon::Check, TAG_OK),
        JobStatus::Error(_) => ("error", ChipTone::Err, Icon::Error, TAG_ERROR),
    }
}

fn error_of(j: &JobEntry) -> Option<&str> {
    match &j.status {
        JobStatus::Error(e) => Some(e.lines().next().unwrap_or_default()),
        _ => None,
    }
}

fn ms(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |v| format!("{v:.3}"))
}

fn list_rows(jobs: &[JobEntry], ms_of: &dyn Fn(&JobEntry) -> Option<f64>) -> Vec<ItemRow> {
    jobs.iter()
        .map(|j| {
            let (label, _, icon, tag) = state_of(j);
            let mut path = format!("{} · {} ms", j.dispatch, ms(ms_of(j)));
            if let Some(e) = error_of(j) {
                path.push_str(" · ");
                path.push_str(e);
            }
            ItemRow {
                label: j.name.clone(),
                path,
                badge: label.to_string(),
                dirty: tag == TAG_ERROR,
                icon,
                tags: tag,
            }
        })
        .collect()
}

/// The text the chart shows under the pointer: the time and the frame it was measured in.
/// `frac` is the pointer's place across the chart (0 to 1), `frame` the model's current frame.
pub fn chart_readout(history: &[f32], frac: f32, frame: u32) -> String {
    if history.is_empty() {
        return "no samples yet".into();
    }
    let n = history.len();
    let i = ((frac.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
    format!(
        "{:.3} ms · frame {}",
        history[i],
        frame.saturating_sub((n - 1 - i) as u32)
    )
}

/// One line of the thread inspector's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRow {
    /// `watch[0]`, `particles[17].velocity`.
    pub label: String,
    /// The value before the dispatch (empty for a watch).
    pub before: String,
    /// The value after the dispatch, or the watched value.
    pub after: String,
    /// The dispatch changed it.
    pub changed: bool,
}

/// The rows the thread inspector shows for a report: its `debug::watch_*` values, then, per storage
/// binding, one row per field with the value before and after (so the fields that changed can be
/// marked), or the first words of an element whose struct is not known.
pub fn thread_rows(r: &ThreadReport) -> Vec<ThreadRow> {
    let mut out = Vec::new();
    for (slot, w) in &r.watch {
        out.push(ThreadRow {
            label: format!("watch[{slot}]"),
            before: String::new(),
            after: format!("{w:?}"),
            changed: false,
        });
    }
    for b in &r.bindings {
        let base = format!("{}[{}]", b.name, b.index);
        if let Some(e) = &b.error {
            out.push(ThreadRow {
                label: base,
                before: String::new(),
                after: e.clone(),
                changed: false,
            });
            continue;
        }
        let words = |bytes: Option<&Vec<u8>>| match bytes {
            Some(_) => binding_text(b, bytes),
            None => "—".into(),
        };
        if b.fields.is_empty() {
            let (before, after) = (words(b.before.as_ref()), words(b.after.as_ref()));
            out.push(ThreadRow {
                label: format!("{base} ({})", b.element_type),
                changed: before != after,
                before,
                after,
            });
            continue;
        }
        for (name, offset, ty) in &b.fields {
            let f = prism_inspector_core::FieldLayout {
                name: name.clone(),
                ty: ty.clone(),
                offset: u64::from(*offset),
                size: 0,
            };
            let one = |bytes: Option<&Vec<u8>>| {
                bytes.map_or_else(
                    || "—".to_string(),
                    |bytes| prism_inspector_core::layout::format_field(bytes, 0, &f),
                )
            };
            let (before, after) = (one(b.before.as_ref()), one(b.after.as_ref()));
            out.push(ThreadRow {
                label: format!("{base}.{name}"),
                changed: before != after,
                before,
                after,
            });
        }
    }
    out
}

/// An element read by the thread inspector, as one line of text.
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
                    c.get(1).copied().unwrap_or(0),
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

/// The color a stage's bars have in the frame strip.
fn stage_token(s: GpuStage) -> bevy::feathers::theme::ThemeToken {
    match s {
        GpuStage::FrameStart => token::CATEGORY_VECTOR,
        GpuStage::BeforePrepass => token::CATEGORY_PROCEDURAL,
        GpuStage::AfterPrepass => token::CATEGORY_TEXTURE,
        GpuStage::AfterMainPass => token::CATEGORY_COLOR,
        GpuStage::PostProcess => token::CATEGORY_LIGHTING,
        GpuStage::FrameEnd => token::CATEGORY_FLOW,
    }
}

// ---- the page's state -------------------------------------------------------------------------------

/// What the page keeps between frames.
#[derive(Resource, Default, Debug)]
pub struct ComputePanel {
    /// The budget of each job (ms, by name): 0 or none is no budget.
    pub budgets: HashMap<String, f32>,
    /// The thread each job inspects.
    pub threads: HashMap<Entity, UVec3>,
    key: Option<JobKey>,
    card_host: Option<Entity>,
    panel: Option<Entity>,
    header: Option<Header>,
    strip_key: Option<Vec<(String, GpuStage)>>,
    ms_cache: HashMap<Entity, Option<f64>>,
    ms_frame: u32,
    #[allow(clippy::type_complexity)]
    strip_seen: Option<((u64, u64, usize), Option<Entity>)>,
    banner_key: Option<Option<(String, String)>>,
    list_key: Option<(Vec<ItemRow>, Option<usize>)>,
    epoch: u32,
}

#[derive(Clone, Copy, Debug)]
struct Header {
    strip: Entity,
    summary: Entity,
    banner: Entity,
}

#[derive(Clone, Debug, PartialEq)]
struct JobKey {
    entity: Entity,
    state: &'static str,
    error: Option<String>,
    dims: u8,
    resources: Vec<String>,
    dispatch: String,
    stage: Option<GpuStage>,
}

fn key_of(j: &JobEntry) -> JobKey {
    JobKey {
        entity: j.entity,
        state: state_of(j).0,
        error: error_of(j).map(str::to_string),
        dims: j.dispatch_dims,
        resources: j.resources.clone(),
        dispatch: j.dispatch.clone(),
        stage: j.stage,
    }
}

/// What a live text shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Live {
    /// The last frame's time.
    Last,
    /// Min, mean and max over the history.
    Stats,
    /// The chart's hover readout (the last time until the pointer is over the chart).
    Readout,
}

/// A text that follows the selected job's numbers.
#[derive(Component, Clone, Copy, Debug)]
pub struct LiveText(pub Live, pub Entity);

/// The chart of a job's history.
#[derive(Component, Clone, Copy, Debug)]
pub struct JobChart(pub Entity);

/// The line a chart draws over the plot.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartLine {
    /// The mean of the history.
    Mean,
    /// The budget.
    Budget,
    /// The top of the y axis.
    AxisMax,
}

/// The result of the thread inspector.
#[derive(Component, Clone, Copy, Debug)]
pub struct ThreadResult(pub Entity);

/// The strip's bar of a node.
#[derive(Component, Clone, Debug)]
pub struct StripBar(pub String);

/// The strip's summary text.
#[derive(Component)]
pub struct StripSummary;

// ---- the header: transport, banner, frame strip ------------------------------------------------------

/// Builds the header above the list (once, with the page).
pub(crate) fn attach(world: &mut World) {
    let Some(scroll) = world.resource::<InspectorUi>().scroll_area(Panel::Compute) else {
        return;
    };
    let theme = world.resource::<PrismTheme>().clone();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let header = {
        let mut c = Commands::new(&mut q, world);
        let head = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_shrink: 0.0,
                    padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(8.0), Val::Px(0.0)),
                    ..column(6.0)
                },
                ChildOf(scroll),
                Name::new("compute header"),
            ))
            .id();
        c.entity(scroll).insert_children(0, &[head]);
        // The transport.
        let bar = c
            .spawn((
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    ..row(6.0)
                },
                ChildOf(head),
            ))
            .id();
        for (id, label, icon, kbd, kind) in [
            (
                "compute.pause",
                "Pause",
                Icon::Pause,
                "P",
                ButtonKind::Secondary,
            ),
            (
                "compute.resume",
                "Resume",
                Icon::Play,
                "R",
                ButtonKind::Secondary,
            ),
            ("compute.step", "Step", Icon::Step, ".", ButtonKind::Ghost),
        ] {
            let b = spawn_button(
                &mut c,
                &theme,
                bar,
                id,
                label,
                Some(icon),
                Some(kbd),
                kind,
                PILLAR,
            );
            c.entity(b).observe(
                move |_: On<Activate>,
                      ui: Res<InspectorUi>,
                      mut out: MessageWriter<InspectorCommand>| {
                    match (id, ui.job) {
                        ("compute.pause", Some(e)) => {
                            out.write(InspectorCommand::PauseJob(e));
                        }
                        ("compute.resume", Some(e)) => {
                            out.write(InspectorCommand::ResumeJob(e));
                        }
                        ("compute.step", _) => {
                            out.write(InspectorCommand::StepFrame);
                        }
                        _ => {}
                    }
                },
            );
        }
        let banner = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    display: Display::None,
                    ..column(0.0)
                },
                ChildOf(head),
                Name::new("compute banner"),
            ))
            .id();
        // The strip.
        let summary = c
            .spawn((
                Text::new(""),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                StripSummary,
                tid("compute.strip.summary"),
                ChildOf(head),
            ))
            .id();
        let strip = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(28.0),
                    column_gap: Val::Px(1.0),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    overflow: Overflow::clip(),
                    ..row(1.0)
                },
                BackgroundColor(theme.color(token::SURFACE_BASE)),
                tid("compute.strip"),
                ChildOf(head),
                Name::new("frame strip"),
            ))
            .id();
        Header {
            strip,
            summary,
            banner,
        }
    };
    q.apply(world);
    world.resource_mut::<ComputePanel>().header = Some(header);
}

fn bar_ms(ms: f64) -> f32 {
    // Rounded: a time that moves in the fourth decimal does not lay the strip out again.
    ((ms * 1000.0).round() / 1000.0).max(0.001) as f32
}

#[allow(clippy::too_many_arguments)]
fn sync_header(
    commands: &mut Commands,
    theme: &PrismTheme,
    panel: &mut ComputePanel,
    model: &InspectorModel,
    timings: Option<&PrismTimings>,
    selected: Option<Entity>,
    texts: &mut Query<&mut Text>,
    nodes: &mut Query<&mut Node>,
    bars: &mut Query<(Entity, &StripBar, &mut BackgroundColor)>,
    children: &Query<&Children>,
) {
    let Some(h) = panel.header else { return };
    // The strip only changes with the timings or the selection: an idle page does no work here.
    let seen = (
        timings.map_or((0, 0, 0), |t| {
            (t.frames, t.total_ms().to_bits(), t.nodes.len())
        }),
        selected,
    );
    'strip: {
        if panel.strip_seen == Some(seen) {
            break 'strip;
        }
        panel.strip_seen = Some(seen);
        let strip = timings.map(FrameStrip::of).unwrap_or_default();
        // The summary and the strip.
        let summary = if strip.unavailable() {
            "GPU timings unavailable on this device".to_string()
        } else if timings.is_none() || (strip.segments.is_empty() && strip.supported.is_none()) {
            "Waiting for the GPU timings".to_string()
        } else {
            strip.summary()
        };
        if let Ok(mut t) = texts.get_mut(h.summary)
            && t.0 != summary
        {
            t.0 = summary;
        }
        let key: Vec<(String, GpuStage)> = strip
            .segments
            .iter()
            .map(|s| (s.name.clone(), s.stage))
            .collect();
        if panel.strip_key.as_ref() != Some(&key) {
            panel.strip_key = Some(key);
            clear(commands, children, h.strip);
            for s in &strip.segments {
                let tip = Tooltip::new(s.name.clone()).body(format!(
                    "{} · {:.3} ms{}",
                    s.stage.name(),
                    s.ms,
                    if s.runs > 1 {
                        format!(" over {} runs", s.runs)
                    } else {
                        String::new()
                    }
                ));
                commands
                .spawn((
                    Node {
                        flex_grow: bar_ms(s.ms),
                        flex_basis: Val::Px(0.0),
                        min_width: Val::Px(2.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(theme.color(stage_token(s.stage))),
                    StripBar(s.name.clone()),
                    tip,
                    ChildOf(h.strip),
                ))
                .observe(
                    |ev: On<PointerClick>,
                     bars: Query<&StripBar>,
                     model: Res<InspectorModel>,
                     mut out: MessageWriter<crate::panels::InspectorUiCommand>| {
                        if let Ok(b) = bars.get(ev.entity)
                            && let Some(j) = model.jobs.iter().find(|j| j.name == b.0)
                        {
                            out.write(crate::panels::InspectorUiCommand::SelectJob(j.entity));
                        }
                    },
                );
            }
        } else {
            // The bars grow and shrink with the times; the selected job's bar is brighter.
            let selected_name = selected
                .and_then(|e| model.jobs.iter().find(|j| j.entity == e))
                .map(|j| j.name.as_str());
            for (e, b, mut bg) in bars.iter_mut() {
                let Some(s) = strip.segments.iter().find(|s| s.name == b.0) else {
                    continue;
                };
                if let Ok(mut n) = nodes.get_mut(e) {
                    let g = bar_ms(s.ms);
                    if n.flex_grow != g {
                        n.flex_grow = g;
                    }
                }
                let c = theme.color(stage_token(s.stage)).with_alpha(
                    if selected_name == Some(b.0.as_str()) {
                        1.0
                    } else {
                        0.7
                    },
                );
                if bg.0 != c {
                    bg.0 = c;
                }
            }
        }
    }
    // The quarantine banner.
    let q = model
        .jobs
        .iter()
        .find(|j| j.quarantined)
        .map(|j| (j.name.clone(), error_of(j).unwrap_or("").to_string()));
    if panel.banner_key.as_ref() != Some(&q) {
        panel.banner_key = Some(q.clone());
        clear(commands, children, h.banner);
        if let Ok(mut n) = nodes.get_mut(h.banner) {
            n.display = if q.is_some() {
                Display::Flex
            } else {
                Display::None
            };
        }
        if let Some((name, error)) = q {
            let job = model.jobs.iter().find(|j| j.name == name).map(|j| j.entity);
            let card = commands
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..row(8.0)
                    },
                    BackgroundColor(theme.color(token::STATUS_ERROR_DIM)),
                    BorderColor::all(theme.color(token::STATUS_ERROR)),
                    tid("compute.banner"),
                    ChildOf(h.banner),
                ))
                .id();
            spawn_chip(
                commands,
                theme,
                card,
                "quarantine",
                ChipTone::Err,
                Some(Icon::Lock),
            );
            commands.spawn((
                Text::new(format!("{name}: {error}")),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_PRIMARY)),
                Ellipsis::new(format!("{name}: {error}")),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    ..default()
                },
                ChildOf(card),
            ));
            if let Some(e) = job {
                let b = spawn_button(
                    commands,
                    theme,
                    card,
                    "compute.banner.resume",
                    "Resume",
                    Some(Icon::Play),
                    None,
                    ButtonKind::Primary,
                    PILLAR,
                );
                commands.entity(b).observe(
                    move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                        out.write(InspectorCommand::ResumeJob(e));
                    },
                );
            }
        }
    }
}

// ---- the page ------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    mut panel: ResMut<ComputePanel>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    prefs: Res<UiPrefs>,
    timings: Option<Res<PrismTimings>>,
    mut lists: Query<&mut ItemList>,
    mut texts: Query<&mut Text>,
    mut nodes: Query<&mut Node>,
    mut bars: Query<(Entity, &StripBar, &mut BackgroundColor)>,
    children: Query<&Children>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Compute), ui.details(Panel::Compute)) else {
        return;
    };
    let mut epoch = panel.epoch;
    if ui.rebuilt(Panel::Compute, &mut epoch) {
        panel.epoch = epoch;
        panel.key = None;
        panel.card_host = None;
        panel.panel = None;
        panel.strip_key = None;
        panel.strip_seen = None;
        panel.banner_key = None;
        panel.list_key = None;
    }
    if ui
        .job
        .is_none_or(|e| !model.jobs.iter().any(|j| j.entity == e))
    {
        let first = model.jobs.first().map(|j| j.entity);
        if ui.job != first {
            ui.job = first;
        }
    }
    let selected = ui
        .job
        .and_then(|e| model.jobs.iter().position(|j| j.entity == e));
    // The times on the rows are refreshed a few times a second: a number that changes every frame
    // would refill the list every frame.
    if model.frame.wrapping_sub(panel.ms_frame) >= 15 || panel.ms_cache.len() != model.jobs.len() {
        panel.ms_frame = model.frame;
        panel.ms_cache = model.jobs.iter().map(|j| (j.entity, j.gpu_ms)).collect();
    }
    let cache = std::mem::take(&mut panel.ms_cache);
    let rows = list_rows(&model.jobs, &|j| cache.get(&j.entity).copied().flatten());
    panel.ms_cache = cache;
    if panel.list_key.as_ref() != Some(&(rows.clone(), selected)) {
        if let Ok(mut l) = lists.get_mut(list) {
            l.pillar = PILLAR;
            l.set(&rows, selected);
        }
        panel.list_key = Some((rows, selected));
    }
    sync_header(
        &mut commands,
        &theme,
        &mut panel,
        &model,
        timings.as_deref(),
        ui.job,
        &mut texts,
        &mut nodes,
        &mut bars,
        &children,
    );
    let Some(j) = selected.and_then(|i| model.jobs.get(i)) else {
        if panel.key.is_some() {
            clear(&mut commands, &children, detail);
            panel.key = None;
        }
        return;
    };
    let key = key_of(j);
    if panel.key.as_ref() == Some(&key) {
        return;
    }
    panel.key = Some(key);
    clear(&mut commands, &children, detail);
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..column(0.0)
            },
            ChildOf(detail),
            Name::new("job card host"),
        ))
        .id();
    build_card(&mut commands, &theme, card, j);
    let budget = panel.budgets.get(&j.name).copied().unwrap_or(0.0);
    let thread = panel.threads.get(&j.entity).copied().unwrap_or_default();
    let spec = details_spec(&theme, j, budget, thread);
    let p = spawn_details_panel(
        &mut commands,
        &theme,
        detail,
        "compute.details",
        spec,
        &prefs,
    );
    // Status and Timing open (the page is for reading them); Dispatch and the Thread inspector
    // open on a click, so an idle page does not carry their controls (§7.1: idle CPU).
    commands.queue(move |w: &mut World| {
        if let Some(mut d) = w.get_mut::<crate::widgets::kit::DetailsPanel>(p) {
            for id in ["status", "timing"] {
                d.expanded.insert(id.to_string());
            }
            d.collapsed.clear();
            d.rebuild();
        }
    });
    panel.card_host = Some(card);
    panel.panel = Some(p);
}

fn build_card(commands: &mut Commands, theme: &PrismTheme, parent: Entity, j: &JobEntry) {
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                ..column(6.0)
            },
            tid("compute.card"),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Text::new(j.name.clone()),
        theme.text(TextRole::Title),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        ChildOf(card),
    ));
    let chips = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..row(6.0)
            },
            ChildOf(card),
        ))
        .id();
    let (state, tone, icon, _) = state_of(j);
    spawn_chip(commands, theme, chips, state, tone, Some(icon));
    if let Some(s) = j.stage {
        spawn_chip(commands, theme, chips, s.name(), ChipTone::Neutral, None);
    }
    spawn_chip(
        commands,
        theme,
        chips,
        if j.per_view { "per view" } else { "global" },
        ChipTone::Neutral,
        None,
    );
    if j.paused_by_inspector {
        spawn_chip(
            commands,
            theme,
            chips,
            "paused by the inspector",
            ChipTone::Warn,
            Some(Icon::Pause),
        );
    }
    // The kernel and the dispatch, whichever of them is known (no empty field, no stray separator).
    let line = [j.kind.as_str(), j.dispatch.as_str()]
        .into_iter()
        .filter(|p| !p.is_empty() && *p != "—")
        .collect::<Vec<_>>()
        .join(" · ");
    if !line.is_empty() {
        commands.spawn((
            Text::new(line),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            ChildOf(card),
        ));
    }
}

/// A static line of text in a row.
fn value_text(
    commands: &mut Commands,
    theme: &PrismTheme,
    slot: Entity,
    s: &str,
    mono: bool,
) -> Entity {
    commands
        .spawn((
            Text::new(s),
            theme.text(if mono {
                TextRole::MonoSmall
            } else {
                TextRole::Small
            }),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            Node {
                width: Val::Percent(100.0),
                flex_shrink: 1.0,
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(slot),
        ))
        .id()
}

fn text_row(id: &str, label: &str, value: String, mono: bool, theme: &PrismTheme) -> RowSpec {
    let theme = theme.clone();
    RowSpec {
        id: id.into(),
        label: label.into(),
        doc: None,
        modified: false,
        source: None,
        disabled: None,
        wide: false,
        build: Arc::new(move |c: &mut Commands, slot: Entity, _id: &str| {
            value_text(c, &theme, slot, &value, mono);
        }),
    }
}

fn live_row(
    id: &str,
    label: &str,
    which: Live,
    job: Entity,
    doc: &str,
    theme: &PrismTheme,
) -> RowSpec {
    let theme = theme.clone();
    RowSpec {
        id: id.into(),
        label: label.into(),
        doc: Some(doc.into()),
        modified: false,
        source: None,
        disabled: None,
        wide: false,
        build: Arc::new(move |c: &mut Commands, slot: Entity, _id: &str| {
            let t = value_text(c, &theme, slot, "", true);
            c.entity(t).insert(LiveText(which, job));
        }),
    }
}

fn details_spec(theme: &PrismTheme, j: &JobEntry, budget: f32, thread: UVec3) -> Arc<DetailsSpec> {
    let e = j.entity;
    let name = j.name.clone();
    let mut status = vec![
        live_row(
            "last",
            "Last frame",
            Live::Last,
            e,
            "GPU time of the last resolved frame.",
            theme,
        ),
        live_row(
            "stats",
            "History",
            Live::Stats,
            e,
            "Mean, shortest and longest GPU time over the frames the inspector remembers.",
            theme,
        ),
    ];
    if let Some(err) = error_of(j) {
        status.push(text_row("error", "Error", err.to_string(), false, theme));
    }
    // The chart and its budget.
    let chart_theme = theme.clone();
    let budget_name = name.clone();
    let timing = vec![
        RowSpec {
            id: "chart".into(),
            label: "Timings".into(),
            doc: Some("GPU time per frame. The line is the mean; hover a frame to read it.".into()),
            modified: false,
            source: None,
            disabled: None,
            wide: true,
            build: Arc::new(move |c: &mut Commands, slot: Entity, _id: &str| {
                spawn_chart(c, &chart_theme, slot, e);
            }),
        },
        RowSpec {
            id: "budget".into(),
            label: "Budget".into(),
            doc: Some(
                "A time you want this job to stay under. The chart turns red above it; 0 turns it off."
                    .into(),
            ),
            modified: budget > 0.0,
            source: None,
            disabled: None,
            wide: false,
            build: Arc::new({
                let theme = theme.clone();
                move |c: &mut Commands, slot: Entity, id: &str| {
                    let field = spawn_number_field(
                        c,
                        &theme,
                        slot,
                        id.to_string(),
                        NumberSpec {
                            min: Some(0.0),
                            max: Some(100.0),
                            step: Some(0.05),
                            precision: 2,
                            unit: Some("ms"),
                            default: Some(0.0),
                            pillar: PILLAR,
                            ..default()
                        },
                        budget,
                    );
                    let name = budget_name.clone();
                    c.entity(field).observe(
                        move |ev: On<ValueChange<f32>>, mut p: ResMut<ComputePanel>| {
                            if ev.value > 0.0 {
                                p.budgets.insert(name.clone(), ev.value);
                            } else {
                                p.budgets.remove(&name);
                            }
                        },
                    );
                }
            }),
        },
    ];
    let mut dispatch = Vec::new();
    if !j.kind.is_empty() {
        dispatch.push(text_row("kernel", "Kernel", j.kind.clone(), true, theme));
    }
    dispatch.extend([
        text_row("dispatch", "Dispatch", j.dispatch.clone(), true, theme),
        text_row(
            "stage",
            "Stage",
            j.stage.map_or_else(|| "—".into(), |s| s.name().to_string()),
            false,
            theme,
        ),
    ]);
    if !j.resources.is_empty() {
        dispatch.push(text_row(
            "resources",
            "Resources",
            j.resources.join(", "),
            true,
            theme,
        ));
    }
    // The thread inspector.
    let dims = j.dispatch_dims.clamp(1, 3);
    let thread_theme = theme.clone();
    let result_theme = theme.clone();
    let threads = vec![
        RowSpec {
            id: "thread".into(),
            label: "Thread".into(),
            doc: Some(
                "The invocation to read: its `global_invocation_id`, the `debug::watch_*` values it wrote and the elements it touched, before and after the dispatch."
                    .into(),
            ),
            modified: false,
            source: None,
            disabled: None,
            wide: true,
            build: Arc::new(move |c: &mut Commands, slot: Entity, id: &str| {
                spawn_thread_form(c, &thread_theme, slot, id, e, dims, thread);
            }),
        },
        RowSpec {
            id: "result".into(),
            label: "Result".into(),
            doc: None,
            modified: false,
            source: None,
            disabled: None,
            wide: true,
            build: Arc::new(move |c: &mut Commands, slot: Entity, _id: &str| {
                let host = c
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            ..column(2.0)
                        },
                        ThreadResult(e),
                        tid("compute.thread.result"),
                        ChildOf(slot),
                    ))
                    .id();
                let _ = (&result_theme, host);
            }),
        },
    ];
    Arc::new(DetailsSpec {
        key: "compute.job".into(),
        pillar: PILLAR,
        categories: vec![
            CategorySpec {
                id: "status".into(),
                title: "Status".into(),
                rows: status,
                advanced: Vec::new(),
            },
            CategorySpec {
                id: "timing".into(),
                title: "Timing".into(),
                rows: timing,
                advanced: Vec::new(),
            },
            CategorySpec {
                id: "dispatch".into(),
                title: "Dispatch".into(),
                rows: dispatch,
                advanced: Vec::new(),
            },
            CategorySpec {
                id: "thread".into(),
                title: "Thread inspector".into(),
                rows: threads,
                advanced: Vec::new(),
            },
        ],
    })
}

/// The `x y z` fields of the thread inspector and its buttons.
fn spawn_thread_form(
    c: &mut Commands,
    theme: &PrismTheme,
    slot: Entity,
    id: &str,
    job: Entity,
    dims: u8,
    start: UVec3,
) {
    let form = c
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                width: Val::Percent(100.0),
                ..row(6.0)
            },
            ChildOf(slot),
        ))
        .id();
    for (axis, name) in ["x", "y", "z"].iter().enumerate().take(dims as usize) {
        c.spawn((
            Text::new(*name),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            ChildOf(form),
        ));
        let field = spawn_number_field(
            c,
            theme,
            form,
            format!("{id}.{name}"),
            NumberSpec {
                min: Some(0.0),
                step: Some(1.0),
                precision: 0,
                integer: true,
                default: Some(0.0),
                pillar: PILLAR,
                ..default()
            },
            start[axis] as f32,
        );
        c.queue(move |w: &mut World| {
            if let Some(mut n) = w.get_mut::<Node>(field) {
                n.width = Val::Px(84.0);
            }
        });
        c.entity(field).observe(
            move |ev: On<ValueChange<f32>>, mut p: ResMut<ComputePanel>| {
                let g = p.threads.entry(job).or_default();
                g[axis] = ev.value.max(0.0) as u32;
            },
        );
    }
    let go = spawn_button(
        c,
        theme,
        form,
        "compute.thread.inspect",
        "Inspect",
        Some(Icon::Focus),
        None,
        ButtonKind::Primary,
        PILLAR,
    );
    c.entity(go).observe(
        move |_: On<Activate>, p: Res<ComputePanel>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::SelectThread {
                job,
                gid: p.threads.get(&job).copied().unwrap_or_default(),
            });
        },
    );
    let stop = spawn_button(
        c,
        theme,
        form,
        "compute.thread.clear",
        "Clear",
        None,
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    c.entity(stop).observe(
        |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::ClearSelection);
        },
    );
}

/// The chart: a y axis in ms, the plot with the mean and the budget drawn over it, and the hover
/// readout under it.
fn spawn_chart(c: &mut Commands, theme: &PrismTheme, slot: Entity, job: Entity) {
    let col = c
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..column(4.0)
            },
            ChildOf(slot),
        ))
        .id();
    let body = c
        .spawn((
            Node {
                width: Val::Percent(100.0),
                column_gap: Val::Px(6.0),
                ..default()
            },
            ChildOf(col),
        ))
        .id();
    // The y axis: the top of the range and zero, in ms.
    let axis = c
        .spawn((
            Node {
                width: Val::Px(52.0),
                height: Val::Px(84.0),
                flex_shrink: 0.0,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::FlexEnd,
                flex_direction: FlexDirection::Column,
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    for (line, s) in [(Some(ChartLine::AxisMax), "— ms"), (None, "0")] {
        let t = c
            .spawn((
                Text::new(s),
                theme.text(TextRole::Caption),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                ChildOf(axis),
            ))
            .id();
        if let Some(l) = line {
            c.entity(t).insert((l, ChartAxisText(job)));
        }
    }
    let plot = c
        .spawn((
            Plot {
                mode: PlotMode::Lines,
                ..default()
            },
            Node {
                flex_grow: 1.0,
                height: Val::Px(84.0),
                min_width: Val::Px(0.0),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            JobChart(job),
            tid("compute.chart"),
            ChildOf(body),
        ))
        .observe(
            |ev: On<PointerMove>,
             charts: Query<(&JobChart, &ComputedNode, &UiGlobalTransform)>,
             model: Res<InspectorModel>,
             mut readouts: Query<(&LiveText, &mut Text)>| {
                let Ok((chart, node, gt)) = charts.get(ev.entity) else {
                    return;
                };
                let Some(j) = model.jobs.iter().find(|j| j.entity == chart.0) else {
                    return;
                };
                let s = node.inverse_scale_factor();
                let (w, left) = (
                    node.size().x * s,
                    (gt.translation.x - node.size().x * 0.5) * s,
                );
                if w <= 1.0 {
                    return;
                }
                let frac = (ev.pointer.position.x - left) / w;
                let text = chart_readout(&j.history, frac, model.frame);
                for (l, mut t) in &mut readouts {
                    if l.0 == Live::Readout && l.1 == chart.0 && t.0 != text {
                        t.0 = text.clone();
                    }
                }
            },
        )
        .id();
    // The mean and the budget over the plot.
    for (line, token) in [
        (ChartLine::Mean, token::TEXT_SECONDARY),
        (ChartLine::Budget, token::STATUS_ERROR),
    ] {
        c.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                bottom: Val::Percent(0.0),
                height: Val::Px(1.0),
                display: Display::None,
                ..default()
            },
            BackgroundColor(theme.color(token).with_alpha(0.8)),
            line,
            ChartLineOf(job),
            Pickable::IGNORE,
            ChildOf(plot),
        ));
    }
    let readout = c
        .spawn((
            Text::new(""),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            LiveText(Live::Readout, job),
            tid("compute.chart.readout"),
            ChildOf(col),
        ))
        .id();
    let _ = readout;
}

/// The axis label that follows the chart's range.
#[derive(Component, Clone, Copy, Debug)]
pub struct ChartAxisText(pub Entity);

/// A line over a job's plot.
#[derive(Component, Clone, Copy, Debug)]
pub struct ChartLineOf(pub Entity);

/// Keeps the live values of the selected job, its chart and the thread inspector's result in step
/// with the model.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    model: Res<InspectorModel>,
    panel: Res<ComputePanel>,
    theme: Res<PrismTheme>,
    inspector: prism_inspector_core::Inspector,
    mut texts: Query<(&LiveText, &mut Text), Without<ChartAxisText>>,
    mut axes: Query<(&ChartAxisText, &mut Text), Without<LiveText>>,
    mut plots: Query<(&JobChart, &mut Plot)>,
    mut lines: Query<(&ChartLineOf, &ChartLine, &mut Node, &mut Visibility)>,
    results: Query<(Entity, &ThreadResult)>,
    children: Query<&Children>,
    mut built: Local<Option<(Entity, Vec<ThreadRow>)>>,
) {
    if ui.panel != Panel::Compute {
        return;
    }
    let find = |e: Entity| model.jobs.iter().find(|j| j.entity == e);
    for (l, mut t) in &mut texts {
        // The numbers refresh eight times a second (the first fill is at once).
        if !t.0.is_empty() && !model.frame.is_multiple_of(8) {
            continue;
        }
        let Some(j) = find(l.1) else { continue };
        let s = match l.0 {
            Live::Last => format!("{} ms", ms(j.gpu_ms)),
            Live::Stats => {
                if j.history.is_empty() {
                    "no samples yet".to_string()
                } else {
                    let (mn, mx) = j
                        .history
                        .iter()
                        .fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
                    format!(
                        "mean {} · min {mn:.3} · max {mx:.3} ms · {} frames",
                        ms(j.mean_ms),
                        j.history.len()
                    )
                }
            }
            Live::Readout => continue,
        };
        if t.0 != s {
            t.0 = s;
        }
    }
    for (chart, mut plot) in &mut plots {
        // The chart moves fifteen times a second (the first fill is at once).
        if !plot.samples.is_empty() && !model.frame.is_multiple_of(4) {
            continue;
        }
        let Some(j) = find(chart.0) else { continue };
        let budget = panel.budgets.get(&j.name).copied().unwrap_or(0.0);
        let max = j.history.iter().copied().fold(0.0f32, f32::max);
        let top = max.max(budget) * 1.15;
        let range = Some((0.0, if top > 0.0 { top } else { 1.0 }));
        if plot.samples != j.history {
            plot.samples.clone_from(&j.history);
        }
        if plot.range != range {
            plot.range = range;
        }
        let over = budget > 0.0 && j.gpu_ms.is_some_and(|v| v as f32 > budget);
        let color = if over {
            theme.color(token::STATUS_ERROR).to_linear()
        } else {
            theme.color(token::ACCENT_COMPUTE).to_linear()
        };
        if plot.color != color {
            plot.color = color;
        }
        let hi = range.map_or(1.0, |r| r.1);
        for (of, line, mut n, mut vis) in &mut lines {
            if of.0 != chart.0 {
                continue;
            }
            let value = match line {
                ChartLine::Mean => j.mean_ms.map(|v| v as f32),
                ChartLine::Budget => (budget > 0.0).then_some(budget),
                ChartLine::AxisMax => None,
            };
            let want = if value.is_some() {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != want {
                n.display = want;
            }
            if let Some(v) = value {
                let pct = Val::Percent((v / hi * 100.0).clamp(0.0, 100.0));
                if n.bottom != pct {
                    n.bottom = pct;
                }
            }
            let _ = &mut vis;
        }
        for (a, mut t) in &mut axes {
            if a.0 == chart.0 {
                let s = format!("{hi:.2} ms");
                if t.0 != s {
                    t.0 = s;
                }
            }
        }
    }
    // The thread inspector's result: rebuilt when the report changes.
    let report = inspector.thread().cloned();
    let rows = report.as_ref().map(thread_rows).unwrap_or_default();
    for (host, _) in &results {
        let key = (host, rows.clone());
        if built.as_ref() == Some(&key) {
            continue;
        }
        *built = Some(key);
        clear(&mut commands, &children, host);
        if report.is_none() {
            commands.spawn((
                Text::new("Pick a thread and press Inspect."),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                ChildOf(host),
            ));
            continue;
        }
        let rep = report.as_ref().expect("checked");
        commands.spawn((
            Text::new(format!("thread {:?} · hits {}", rep.gid, rep.hits)),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            ChildOf(host),
        ));
        for tr in &rows {
            let line = commands
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        column_gap: Val::Px(8.0),
                        padding: UiRect::axes(Val::Px(4.0), Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..row(8.0)
                    },
                    BackgroundColor(if tr.changed {
                        theme.color(token::ACCENT_COMPUTE_DIM)
                    } else {
                        Color::NONE
                    }),
                    ChildOf(host),
                ))
                .id();
            commands.spawn((
                Text::new(tr.label.clone()),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                Node {
                    width: Val::Px(150.0),
                    flex_shrink: 0.0,
                    overflow: Overflow::clip(),
                    ..default()
                },
                ChildOf(line),
            ));
            let value = if tr.before.is_empty() {
                tr.after.clone()
            } else if tr.changed {
                format!("{}  →  {}", tr.before, tr.after)
            } else {
                tr.after.clone()
            };
            commands.spawn((
                Text::new(value),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(if tr.changed {
                    token::ACCENT_COMPUTE_STRONG
                } else {
                    token::TEXT_PRIMARY
                })),
                ChildOf(line),
            ));
        }
    }
}

/// The page's keys: `P` pauses the selected job, `R` resumes it, `.` steps one frame. Not while a
/// text is being edited or a modifier is held.
pub(crate) fn keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    ui: Res<InspectorUi>,
    focus: Option<Res<InputFocus>>,
    editables: Query<(), With<EditableText>>,
    palette: Option<Res<crate::shell::palette::PaletteState>>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Some(keys) = keys else { return };
    if !ui.open
        || ui.panel != Panel::Compute
        || palette.is_some_and(|p| p.is_open())
        || focus
            .as_ref()
            .and_then(|f| f.get())
            .is_some_and(|e| editables.contains(e))
        || keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
        ])
    {
        return;
    }
    if let Some(e) = ui.job {
        if keys.just_pressed(KeyCode::KeyP) {
            out.write(InspectorCommand::PauseJob(e));
        }
        if keys.just_pressed(KeyCode::KeyR) {
            out.write(InspectorCommand::ResumeJob(e));
        }
    }
    if keys.just_pressed(KeyCode::Period) {
        out.write(InspectorCommand::StepFrame);
    }
}

/// A row of the job list was activated: selects the job.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let model = world.resource::<InspectorModel>();
    if let Some(j) = model.jobs.get(row as usize) {
        let e = j.entity;
        world.write_message(crate::panels::InspectorUiCommand::SelectJob(e));
    }
}
