//! Painel Graph: o DAG do `prism_graph` (jobs, sistemas de render e materiais consumidores),
//! na ordem final, com o `graph_view` (pan/zoom) e os diagnósticos do grafo.

use bevy::prelude::*;
use prism_inspector_core::InspectorModel;

use super::{InspectorUi, Panel, fill_list};
use crate::widgets::graph_view::{GraphView, spawn_graph_view};
use crate::widgets::style::{InspectorFonts, TextStyle, text};
use crate::widgets::{VirtualTable, VirtualTableData};

/// O texto dos diagnósticos do grafo.
#[derive(Component)]
pub struct GraphDiagnosticsText;

/// Monta o visualizador no painel (uma vez, com a UI).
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
                "{} nós, {} arestas · sem diagnósticos (* = estágio inferido)",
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
