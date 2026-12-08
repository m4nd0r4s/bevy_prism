//! Dependencies page (the GPU Graph panel, renamed; `docs/ux-overhaul-proposal.md` §5.6): the
//! `prism_graph` DAG (jobs, render systems and consumer materials) drawn with **the node canvas in
//! read-only mode**: the same pan, zoom, wires, culling and node boxes, a header color per kind
//! (dispatch, render, consumer), and one input port per edge named after its hazard (`RAW`, `WAR`,
//! `WAW`).
//!
//! The graph is converted to a node graph ([`prism_inspector_core::dag`]) and opened as a
//! read-only session ([`ReadOnlyGraph`]): every editing command is rejected, a press selects, a
//! double click opens the job or the material, `F` fits. The layout is Tidy's, run once when the
//! graph is built.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use prism_compute::PrismTimings;
use prism_inspector_core::dag::{self, Dag};
use prism_inspector_core::{GraphSnapshot, InspectorModel};

use super::{InspectorUi, InspectorUiCommand, Panel, fill_list};
use crate::fonts::Icon;
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::tid;
use crate::widgets::kit::{ButtonKind, spawn_button};
use crate::widgets::node_canvas::{NodeCanvas, ReadOnlyGraph, ReadOnlyPicked, spawn_node_canvas};
use crate::widgets::style::row;
use crate::widgets::{VirtualTable, VirtualTableData};

const PILLAR: Pillar = Pillar::Compute;

/// The graph diagnostics text.
#[derive(Component)]
pub struct GraphDiagnosticsText;

/// The box the canvas lives in (hidden while there is nothing to draw).
#[derive(Component)]
pub struct DependenciesBox;

/// What the page keeps between frames.
#[derive(Resource, Default, Debug)]
pub struct DependenciesUi {
    /// The selected node, by name.
    pub selected: Option<String>,
    /// The graph the canvas shows.
    pub shown: Option<GraphSnapshot>,
    /// The node ids, by index (the order of the snapshot), for the tests.
    pub ids: Vec<String>,
    /// The viewport of the canvas, while the page exists.
    pub canvas: Option<Entity>,
    shown_selection: Option<String>,
    epoch: u32,
}

/// Builds the canvas in the page (once, with the page).
pub(crate) fn attach(world: &mut World) {
    let Some(detail) = world.resource::<InspectorUi>().details(Panel::Graph) else {
        return;
    };
    let theme = world.resource::<PrismTheme>().clone();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let canvas = {
        let mut c = Commands::new(&mut q, world);
        let diag = c
            .spawn((
                Text::new(""),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                GraphDiagnosticsText,
                tid("dependencies.summary"),
                Node {
                    margin: UiRect::axes(Val::Px(12.0), Val::Px(0.0)),
                    ..default()
                },
                ChildOf(detail),
            ))
            .id();
        let _ = diag;
        let bar = c
            .spawn((
                Node {
                    margin: UiRect::axes(Val::Px(12.0), Val::Px(0.0)),
                    ..row(8.0)
                },
                ChildOf(detail),
            ))
            .id();
        let fit = spawn_button(
            &mut c,
            &theme,
            bar,
            "dependencies.fit",
            "Fit",
            Some(Icon::Frame),
            Some("F"),
            ButtonKind::Secondary,
            PILLAR,
        );
        c.entity(fit)
            .observe(|_: On<Activate>, mut canvases: Query<&mut NodeCanvas>| {
                for mut v in &mut canvases {
                    if v.read_only {
                        v.request_frame_all();
                    }
                }
            });
        c.spawn((
            Text::new("drag to pan, wheel to zoom, double click to open"),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            ChildOf(bar),
        ));
        let boxed = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Vh(62.0),
                    min_height: Val::Px(420.0),
                    flex_shrink: 0.0,
                    margin: UiRect::top(Val::Px(4.0)),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    overflow: Overflow::clip(),
                    ..default()
                },
                BorderColor::all(theme.color(token::BORDER_SUBTLE)),
                DependenciesBox,
                tid("dependencies.canvas"),
                ChildOf(detail),
            ))
            .id();
        let ids = spawn_node_canvas(&mut c, &theme, boxed);
        let viewport = ids.viewport;
        c.queue(move |w: &mut World| {
            if let Some(mut canvas) = w.get_mut::<NodeCanvas>(viewport) {
                canvas.read_only = true;
                // Text stays at 11 px or more (a port label is 12 px at zoom 1).
                canvas.min_fit_zoom = 0.9;
                canvas.active = true;
            }
        });
        viewport
    };
    q.apply(world);
    world.resource_mut::<DependenciesUi>().canvas = Some(canvas);
}

/// The node of the graph named `name`.
fn index_of(g: &GraphSnapshot, name: &str) -> Option<usize> {
    g.nodes.iter().position(|n| n.name == name)
}

/// The tooltip line of a node.
fn detail_of(g: &GraphSnapshot, i: usize) -> String {
    let n = &g.nodes[i];
    format!(
        "{} · {:?}{}",
        n.kind,
        n.stage,
        if n.inferred {
            " (inferred: the stage was not set)"
        } else {
            ""
        }
    )
}

/// The material a consumer node stands for (`material:grass#0` is `grass`).
fn material_of(name: &str) -> Option<&str> {
    name.strip_prefix("material:")
        .map(|m| m.split('#').next().unwrap_or(m))
}

/// What choosing a node does: the job or the material that has its name becomes the selection of
/// its own page, and with `open` the page shows.
fn choose(world: &mut World, name: &str, open: bool) {
    world.resource_mut::<DependenciesUi>().selected = Some(name.to_string());
    let (job, material) = {
        let model = world.resource::<InspectorModel>();
        (
            model.jobs.iter().find(|j| j.name == name).map(|j| j.entity),
            material_of(name)
                .and_then(|m| model.materials.iter().find(|x| x.name == m))
                .map(|m| m.id),
        )
    };
    if let Some(e) = job {
        world.write_message(InspectorUiCommand::SelectJob(e));
        if open {
            world.write_message(InspectorUiCommand::Show(Panel::Compute));
        }
    } else if let Some(id) = material {
        world.write_message(InspectorUiCommand::SelectMaterial(id));
        if open {
            world.write_message(InspectorUiCommand::Show(Panel::Materials));
        }
    }
}

/// A row of the node list was activated.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let name = world
        .resource::<InspectorModel>()
        .graph
        .nodes
        .get(ordered(&world.resource::<InspectorModel>().graph)[row as usize])
        .map(|n| n.name.clone());
    if let Some(n) = name {
        choose(world, &n, false);
    }
}

/// The node indices in execution order (the order of the list).
fn ordered(g: &GraphSnapshot) -> Vec<usize> {
    let mut order: Vec<usize> = (0..g.nodes.len()).collect();
    order.sort_by_key(|&i| g.nodes[i].rank);
    order
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    ui: Res<InspectorUi>,
    model: Res<InspectorModel>,
    timings: Option<Res<PrismTimings>>,
    mut state: ResMut<DependenciesUi>,
    mut ro: ResMut<ReadOnlyGraph>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    mut picks: MessageReader<ReadOnlyPicked>,
    mut diag: Query<&mut Text, With<GraphDiagnosticsText>>,
    mut boxes: Query<&mut Node, With<DependenciesBox>>,
    mut commands: Commands,
) {
    let Some(list) = ui.list(Panel::Graph) else {
        // The page is gone: its canvas goes with it.
        if state.canvas.is_some() || state.shown.is_some() {
            state.canvas = None;
            state.shown = None;
        }
        picks.clear();
        return;
    };
    let mut epoch = state.epoch;
    if ui.rebuilt(Panel::Graph, &mut epoch) {
        state.epoch = epoch;
        state.shown = None;
        state.shown_selection = None;
    }
    let g = &model.graph;
    // The list: nodes in execution order, with the last GPU time.
    let rows = ordered(g)
        .iter()
        .map(|&i| {
            let n = &g.nodes[i];
            vec![
                n.name.clone(),
                n.kind.clone(),
                format!("{:?}{}", n.stage, if n.inferred { "*" } else { "" }),
                timings
                    .as_ref()
                    .and_then(|t| t.get(&n.name))
                    .map_or_else(|| "—".into(), |t| format!("{:.3}", t.gpu_ms)),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    // What a press on the canvas chose.
    let picked: Vec<ReadOnlyPicked> = picks.read().cloned().collect();
    for p in picked {
        match p.node.as_deref().and_then(Dag::index_of) {
            Some(i) if i < g.nodes.len() => {
                let name = g.nodes[i].name.clone();
                commands.queue(move |w: &mut World| choose(w, &name, p.activate));
            }
            _ => state.selected = None,
        }
    }
    // The graph, when it changed.
    if state.shown.as_ref() != Some(g) {
        let details: Vec<String> = (0..g.nodes.len()).map(|i| detail_of(g, i)).collect();
        let dag = dag::build(g, &details);
        let sel = state.selected.as_deref().and_then(|n| dag.id_named(n));
        ro.show(&dag, sel.as_deref());
        state.ids = (0..g.nodes.len()).map(Dag::id_of).collect();
        state.shown = Some(g.clone());
        state.shown_selection = state.selected.clone();
    } else if state.shown_selection != state.selected {
        let id = state
            .selected
            .as_deref()
            .and_then(|n| index_of(g, n))
            .map(Dag::id_of);
        ro.select(id.as_deref());
        state.shown_selection = state.selected.clone();
    }
    if let Some(mut n) = boxes.iter_mut().next() {
        let want = if g.nodes.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if n.display != want {
            n.display = want;
        }
    }
    if let Ok(mut t) = diag.single_mut() {
        let s = if g.diagnostics.is_empty() {
            format!(
                "{} nodes, {} edges · no diagnostics (* = stage inferred)",
                g.nodes.len(),
                g.edges.len()
            )
        } else {
            g.diagnostics.join("\n")
        };
        if t.0 != s {
            t.0 = s;
        }
    }
}
