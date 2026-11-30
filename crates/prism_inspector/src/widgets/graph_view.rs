//! `graph_view`: the read-only `PrismGraph` DAG (basis of the Phase 6 editor, prism-c9z.7):
//! layers (top to bottom) by the longest path from the sources, boxes = nodes, lines = edges (thin nodes
//! rotated with `UiTransform`); dragging pans, the wheel zooms. Until the user pans or zooms, the
//! whole graph is fitted to the view by an automatic zoom ([`fit`], prism-0cz.25): a layer with many
//! nodes no longer runs past the panel's width. [`GraphView::refit`] goes back to the fitted view.

use bevy::feathers::tokens;
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::events::{PointerDrag, PointerScroll};
use bevy::prelude::*;
use bevy::ui::ComputedNode;
use prism_inspector_core::GraphSnapshot;

use super::style::{InspectorFonts, TextStyle, bg, border, text};

/// Box width (px).
pub const BOX_W: f32 = 140.0;
/// Box height (px).
pub const BOX_H: f32 = 34.0;
const GAP_X: f32 = 10.0;
const GAP_Y: f32 = 36.0;

/// The viewer (the graph to show; swapping it rebuilds the boxes).
#[derive(Component, Clone, Debug, Default)]
pub struct GraphView {
    /// The graph.
    pub graph: GraphSnapshot,
    /// Offset (pan), px: the screen position of the canvas origin (`screen = zoom * p + offset`).
    pub offset: Vec2,
    /// Zoom.
    pub zoom: f32,
    /// The user panned or zoomed: stop fitting automatically (until [`Self::refit`]).
    pub user: bool,
    canvas: Option<Entity>,
    /// Size of the content (px, zoom 1) of the graph last laid out.
    content: Vec2,
    /// What the last fit was computed for (content and view size, rounded).
    fitted: Option<(IVec2, IVec2)>,
    built: Option<(Vec<String>, Vec<(usize, usize)>)>,
}

/// A box (graph node).
#[derive(Component, Clone, Copy, Debug)]
pub struct GraphBox {
    /// Index into `GraphSnapshot::nodes`.
    pub node: usize,
    /// Layer (column).
    pub layer: usize,
}

/// A line (edge).
#[derive(Component, Clone, Copy, Debug)]
pub struct GraphLine {
    /// Source.
    pub from: usize,
    /// Destination.
    pub to: usize,
}

/// Layer of each node: the largest number of edges from a source (nodes without edges go in the
/// layer given by the stage's execution order).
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

/// Position (top-left corner, px) of each node.
pub fn positions(g: &GraphSnapshot) -> Vec<Vec2> {
    let l = layers(g);
    let mut count = vec![0usize; l.iter().copied().max().map_or(0, |m| m + 1)];
    let mut order: Vec<usize> = (0..g.nodes.len()).collect();
    order.sort_by_key(|&i| (l[i], g.nodes[i].rank));
    let mut pos = vec![Vec2::ZERO; g.nodes.len()];
    for i in order {
        let k = count[l[i]];
        count[l[i]] += 1;
        // Layers top to bottom (the panel is narrow).
        pos[i] = Vec2::new(
            10.0 + k as f32 * (BOX_W + GAP_X),
            10.0 + l[i] as f32 * (BOX_H + GAP_Y),
        );
    }
    pos
}

/// Smallest zoom [`fit`] gives (below it the text is unreadable anyway).
pub const MIN_FIT_ZOOM: f32 = 0.12;

/// Size (px, zoom 1) of the area the laid-out graph occupies, with a 10 px margin.
pub fn content_size(g: &GraphSnapshot) -> Vec2 {
    positions(g)
        .into_iter()
        .fold(Vec2::ZERO, |m, p| m.max(p + Vec2::new(BOX_W, BOX_H)))
        + Vec2::splat(10.0)
}

/// Zoom and offset that fit `content` into a `view`-sized area: never larger than 1 (a small
/// graph stays at its natural size), centered horizontally.
pub fn fit(content: Vec2, view: Vec2) -> (f32, Vec2) {
    if content.x <= 0.0 || content.y <= 0.0 || view.x <= 0.0 || view.y <= 0.0 {
        return (1.0, Vec2::ZERO);
    }
    let zoom = (view.x / content.x)
        .min(view.y / content.y)
        .clamp(MIN_FIT_ZOOM, 1.0);
    let offset = Vec2::new(((view.x - content.x * zoom) * 0.5).max(0.0), 0.0);
    (zoom, offset)
}

/// Half the canvas side: `UiTransform` scales around the node's center, so a zoom around the
/// canvas origin needs this correction ([`canvas_transform`]).
const CANVAS_HALF: f32 = 2000.0;

/// The canvas transform for `screen = zoom * p + offset`.
pub fn canvas_transform(offset: Vec2, zoom: f32) -> UiTransform {
    let t = offset + Vec2::splat(CANVAS_HALF * (zoom - 1.0));
    UiTransform {
        translation: Val2::px(t.x, t.y),
        scale: Vec2::splat(zoom),
        ..UiTransform::IDENTITY
    }
}

impl GraphView {
    /// Fits the graph to the view again (and keeps fitting when the graph or the view changes).
    pub fn refit(&mut self) {
        self.user = false;
        self.fitted = None;
    }
}

/// Spawns the viewer (`w`×`h` area, clips what goes outside) as a child of `parent`.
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
            Name::new("prism_inspector: graph"),
        ))
        .observe(on_drag)
        .observe(on_scroll)
        .id();
    let canvas = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(2.0 * CANVAS_HALF),
                height: Val::Px(2.0 * CANVAS_HALF),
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
        v.user = true;
    }
}

fn on_scroll(mut ev: On<PointerScroll>, mut views: Query<&mut GraphView>) {
    if let Ok(mut v) = views.get_mut(ev.entity) {
        ev.propagate(false);
        let step = match ev.unit {
            MouseScrollUnit::Line => ev.y * 0.1,
            MouseScrollUnit::Pixel => ev.y * 0.002,
        };
        v.zoom = (v.zoom * (1.0 + step)).clamp(MIN_FIT_ZOOM, 3.0);
        v.user = true;
    }
}

/// Fits the graph to the view (until the user pans or zooms), rebuilds the boxes when the graph
/// changes and applies pan/zoom.
pub(crate) fn sync_graph_views(
    mut commands: Commands,
    fonts: Res<InspectorFonts>,
    mut views: Query<(&mut GraphView, &ComputedNode)>,
    mut transforms: Query<&mut UiTransform>,
    children: Query<&Children>,
) {
    for (mut v, node) in &mut views {
        let changed = v.is_changed();
        if changed {
            let content = content_size(&v.graph);
            if v.content != content {
                v.content = content;
            }
        }
        let view = node.size() * node.inverse_scale_factor();
        if !v.user && view.x > 1.0 && view.y > 1.0 {
            let sig = (v.content.round().as_ivec2(), view.round().as_ivec2());
            if v.fitted != Some(sig) {
                let (zoom, offset) = fit(v.content, view);
                v.zoom = zoom;
                v.offset = offset;
                v.fitted = Some(sig);
            }
        }
        if !changed && !v.is_changed() {
            continue;
        }
        let Some(canvas) = v.canvas else { continue };
        if let Ok(mut t) = transforms.get_mut(canvas) {
            let want = canvas_transform(v.offset, v.zoom);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_never_zooms_in_and_clamps_the_zoom_out() {
        // Fits exactly by width.
        let (z, o) = fit(Vec2::new(880.0, 100.0), Vec2::new(440.0, 300.0));
        assert!((z - 0.5).abs() < 1e-6 && o == Vec2::ZERO, "{z} {o}");
        // Limited by height.
        let (z, _) = fit(Vec2::new(400.0, 900.0), Vec2::new(440.0, 300.0));
        assert!((z - 300.0 / 900.0).abs() < 1e-6, "{z}");
        // A small graph keeps zoom 1 and is centered horizontally.
        let (z, o) = fit(Vec2::new(200.0, 100.0), Vec2::new(440.0, 300.0));
        assert_eq!((z, o), (1.0, Vec2::new(120.0, 0.0)));
        // Enormous: the floor.
        let (z, _) = fit(Vec2::new(100_000.0, 100.0), Vec2::new(440.0, 300.0));
        assert_eq!(z, MIN_FIT_ZOOM);
        // Degenerate inputs.
        assert_eq!(fit(Vec2::ZERO, Vec2::new(440.0, 300.0)), (1.0, Vec2::ZERO));
        assert_eq!(fit(Vec2::new(10.0, 10.0), Vec2::ZERO), (1.0, Vec2::ZERO));
    }

    #[test]
    fn canvas_transform_zooms_around_the_origin() {
        // screen = zoom * p + offset: the node's center (CANVAS_HALF) scales around itself, so
        // the translation compensates.
        let t = canvas_transform(Vec2::new(10.0, 20.0), 0.5);
        let center = Vec2::splat(CANVAS_HALF);
        let Val2 { x, y } = t.translation;
        let (Val::Px(tx), Val::Px(ty)) = (x, y) else {
            panic!("pixels");
        };
        let p = Vec2::new(100.0, 40.0);
        let screen = center + t.scale * (p - center) + Vec2::new(tx, ty);
        assert!(
            (screen - (0.5 * p + Vec2::new(10.0, 20.0))).length() < 1e-3,
            "{screen}"
        );
    }
}
