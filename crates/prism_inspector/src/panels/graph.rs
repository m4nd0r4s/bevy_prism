//! Graph panel: the `prism_graph` DAG (jobs, render systems and consumer materials), in final
//! order, with the `graph_view` (pan/zoom) and the graph diagnostics.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use prism_inspector_core::InspectorModel;

use super::{InspectorUi, Panel, fill_list};
use crate::widgets::controls::button;
use crate::widgets::graph_view::{GraphView, spawn_graph_view};
use crate::widgets::style::{InspectorFonts, TextStyle, row, text};
use crate::widgets::{VirtualTable, VirtualTableData};

/// The graph diagnostics text.
#[derive(Component)]
pub struct GraphDiagnosticsText;

/// Builds the viewer in the panel (once, with the UI).
pub(crate) fn attach(world: &mut World) {
    let Some(detail) = world.resource::<InspectorUi>().details(Panel::Graph) else {
        return;
    };
    let fonts = world.resource::<InspectorFonts>().clone();
    let mut q = bevy::ecs::world::CommandQueue::default();
    {
        let mut c = Commands::new(&mut q, world);
        c.spawn((
            text(&fonts, "", TextStyle::MonoDim),
            GraphDiagnosticsText,
            ChildOf(detail),
        ));
        let bar = c.spawn((row(8.0), ChildOf(detail))).id();
        button(&mut c, bar, "Fit", false).observe(
            |_: On<Activate>, mut views: Query<&mut GraphView>| {
                for mut v in &mut views {
                    v.refit();
                }
            },
        );
        c.spawn((
            text(
                &fonts,
                "fitted to the panel · drag to pan, wheel to zoom",
                TextStyle::MonoDim,
            ),
            ChildOf(bar),
        ));
        spawn_graph_view(&mut c, detail, Val::Percent(100.0), Val::Px(420.0));
    }
    q.apply(world);
}

pub(crate) fn update(
    ui: Res<InspectorUi>,
    model: Res<InspectorModel>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    mut views: Query<&mut GraphView>,
    mut diag: Query<&mut Text, With<GraphDiagnosticsText>>,
) {
    let Some(list) = ui.list(Panel::Graph) else {
        return;
    };
    let g = &model.graph;
    let mut order: Vec<usize> = (0..g.nodes.len()).collect();
    order.sort_by_key(|&i| g.nodes[i].rank);
    let rows = order
        .iter()
        .map(|&i| {
            let n = &g.nodes[i];
            vec![
                n.name.clone(),
                n.kind.clone(),
                format!("{:?}{}", n.stage, if n.inferred { "*" } else { "" }),
                n.rank.to_string(),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    for mut v in &mut views {
        if v.graph != *g {
            v.graph = g.clone();
        }
    }
    if let Ok(mut t) = diag.single_mut() {
        let s = if g.diagnostics.is_empty() {
            format!(
                "{} nodes, {} edges · no diagnostics (* = inferred stage)",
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
