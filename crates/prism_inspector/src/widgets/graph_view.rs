//! `graph_view`: o DAG do `PrismGraph` somente leitura (base do editor da Fase 6, prism-c9z.7):
//! camadas (de cima para baixo) pelo caminho mais longo desde as fontes, caixas = nós, linhas = arestas (nós finos
//! girados com `UiTransform`); arrastar move, a roda aproxima.

use bevy::feathers::tokens;
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::events::{PointerDrag, PointerScroll};
use bevy::prelude::*;
use prism_inspector_core::GraphSnapshot;

use super::style::{InspectorFonts, TextStyle, bg, border, text};

/// Largura de uma caixa (px).
pub const BOX_W: f32 = 140.0;
/// Altura de uma caixa (px).
pub const BOX_H: f32 = 34.0;
const GAP_X: f32 = 10.0;
const GAP_Y: f32 = 36.0;

/// O visualizador (o grafo a mostrar; trocar reconstrói as caixas).
#[derive(Component, Clone, Debug, Default)]
pub struct GraphView {
    /// O grafo.
    pub graph: GraphSnapshot,
    /// Deslocamento (pan), px.
    pub offset: Vec2,
    /// Zoom.
    pub zoom: f32,
    canvas: Option<Entity>,
    built: Option<(Vec<String>, Vec<(usize, usize)>)>,
}

/// Uma caixa (nó do grafo).
#[derive(Component, Clone, Copy, Debug)]
pub struct GraphBox {
    /// Índice em `GraphSnapshot::nodes`.
    pub node: usize,
    /// Camada (coluna).
    pub layer: usize,
}

/// Uma linha (aresta).
#[derive(Component, Clone, Copy, Debug)]
pub struct GraphLine {
    /// Origem.
    pub from: usize,
    /// Destino.
    pub to: usize,
}

/// Camada de cada nó: o maior número de arestas desde uma fonte (os nós sem arestas ficam na
/// camada pela ordem de execução do estágio).
pub fn layers(g: &GraphSnapshot) -> Vec<usize> {
    let n = g.nodes.len();
    let mut layer = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for &(a, b, _) in &g.edges {
            if a < n && b < n && layer[b] < layer[a] + 1 {
                layer[b] = layer[a] + 1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    layer
}

/// Posição (canto superior esquerdo, px) de cada nó.
pub fn positions(g: &GraphSnapshot) -> Vec<Vec2> {
    let l = layers(g);
    let mut count = vec![0usize; l.iter().copied().max().map_or(0, |m| m + 1)];
    let mut order: Vec<usize> = (0..g.nodes.len()).collect();
    order.sort_by_key(|&i| (l[i], g.nodes[i].rank));
    let mut pos = vec![Vec2::ZERO; g.nodes.len()];
    for i in order {
        let k = count[l[i]];
        count[l[i]] += 1;
        // Camadas de cima para baixo (o painel é estreito).
        pos[i] = Vec2::new(
            10.0 + k as f32 * (BOX_W + GAP_X),
            10.0 + l[i] as f32 * (BOX_H + GAP_Y),
        );
    }
    pos
}

/// Spawna o visualizador (área `w`×`h`, recorta o que sai) como filho de `parent`.
pub fn spawn_graph_view(commands: &mut Commands, parent: Entity, w: Val, h: Val) -> Entity {
    let view = commands
        .spawn((
            GraphView {
                zoom: 1.0,
                ..default()
            },
            Node {
                width: w,
                height: h,
                overflow: Overflow::clip(),
                ..default()
            },
            bg(tokens::SUBPANE_BODY_BG),
            ChildOf(parent),
            Name::new("prism_inspector: grafo"),
        ))
        .observe(on_drag)
        .observe(on_scroll)
        .id();
    let canvas = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(4000.0),
                height: Val::Px(4000.0),
                ..default()
            },
            UiTransform::IDENTITY,
            ChildOf(view),
        ))
        .id();
    commands.entity(view).insert(GraphView {
        zoom: 1.0,
        canvas: Some(canvas),
        ..default()
    });
    view
}

fn on_drag(mut ev: On<PointerDrag>, mut views: Query<&mut GraphView>) {
    if let Ok(mut v) = views.get_mut(ev.entity) {
        ev.propagate(false);
        v.offset += ev.delta;
    }
}

fn on_scroll(mut ev: On<PointerScroll>, mut views: Query<&mut GraphView>) {
    if let Ok(mut v) = views.get_mut(ev.entity) {
        ev.propagate(false);
        let step = match ev.unit {
            MouseScrollUnit::Line => ev.y * 0.1,
            MouseScrollUnit::Pixel => ev.y * 0.002,
        };
        v.zoom = (v.zoom * (1.0 + step)).clamp(0.25, 3.0);
    }
}

/// Reconstrói as caixas quando o grafo muda e aplica pan/zoom.
pub(crate) fn sync_graph_views(
    mut commands: Commands,
    fonts: Res<InspectorFonts>,
    mut views: Query<&mut GraphView, Changed<GraphView>>,
    mut transforms: Query<&mut UiTransform>,
    children: Query<&Children>,
) {
    for mut v in &mut views {
        let Some(canvas) = v.canvas else { continue };
        if let Ok(mut t) = transforms.get_mut(canvas) {
            let want = UiTransform {
                translation: Val2::px(v.offset.x, v.offset.y),
                scale: Vec2::splat(v.zoom),
                ..UiTransform::IDENTITY
            };
            if *t != want {
                *t = want;
            }
        }
        let key = (
            v.graph
                .nodes
                .iter()
                .map(|n| n.name.clone())
                .collect::<Vec<_>>(),
            v.graph
                .edges
                .iter()
                .map(|(a, b, _)| (*a, *b))
                .collect::<Vec<_>>(),
        );
        if v.built.as_ref() == Some(&key) {
            continue;
        }
        if let Ok(kids) = children.get(canvas) {
            for k in kids.iter() {
                commands.entity(k).despawn();
            }
        }
        let g = v.graph.clone();
        let pos = positions(&g);
        let lay = layers(&g);
        for &(a, b, _) in &g.edges {
            if a >= pos.len() || b >= pos.len() {
                continue;
            }
            let p0 = pos[a] + Vec2::new(BOX_W * 0.5, BOX_H);
            let p1 = pos[b] + Vec2::new(BOX_W * 0.5, 0.0);
            let d = p1 - p0;
            let len = d.length().max(1.0);
            let mid = (p0 + p1) * 0.5;
            commands.spawn((
                GraphLine { from: a, to: b },
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(mid.x - len * 0.5),
                    top: Val::Px(mid.y - 1.0),
                    width: Val::Px(len),
                    height: Val::Px(2.0),
                    ..default()
                },
                UiTransform::from_rotation(Rot2::radians(d.y.atan2(d.x))),
                bg(tokens::TEXT_DIM),
                ChildOf(canvas),
            ));
        }
        for (i, n) in g.nodes.iter().enumerate() {
            let token = match n.kind.as_str() {
                "consumer" => tokens::BUTTON_PRIMARY_BG,
                "render" => tokens::SLIDER_BAR,
                _ => tokens::BUTTON_BG,
            };
            commands
                .spawn((
                    GraphBox {
                        node: i,
                        layer: lay[i],
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(pos[i].x),
                        top: Val::Px(pos[i].y),
                        width: Val::Px(BOX_W),
                        height: Val::Px(BOX_H),
                        flex_direction: FlexDirection::Column,
                        justify_content: JustifyContent::Center,
                        padding: UiRect::horizontal(Val::Px(6.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    bg(token),
                    border(tokens::FOCUS_RING),
                    ChildOf(canvas),
                ))
                .with_children(|c| {
                    c.spawn(text(&fonts, n.name.clone(), TextStyle::Mono));
                    c.spawn(text(
                        &fonts,
                        format!("{} · {:?} · #{}", n.kind, n.stage, n.rank),
                        TextStyle::MonoDim,
                    ));
                });
        }
        v.built = Some(key);
    }
}
