//! Draws the model: the systems that keep the node boxes, the wires, the grid, the marquee and the
//! ghost wire in step with the [`GraphEditor`] and the view. All of it is derived data: a box is
//! rebuilt when its signature changes, a wire when its ends or color change, and a wire that is
//! off screen does not exist.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use bevy::color::Luminance;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource};
use bevy::ui::{ComputedNode, ComputedUiRenderTargetInfo, UiScale, UiTransform};
use bevy::window::PrimaryWindow;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    GraphEditor, PgraphIndex, Session, Source, Target, edit_env, wires_of,
};
use prism_nodes::edit::{Accepts, InPort, short_ty};
use prism_nodes::{Lit, Node as GNode, Op, Ty, Wire};

use super::geom::{self, NODE_W, NodeBox, PortView};
use super::wire::{GridMaterial, GridUniform, WireMaterial, WireUniform};
use super::{
    Gesture, NodeBody, NodeCanvas, NodeView, PortDot, PortRow, WireInfo, WireView, type_color,
};
use crate::widgets::style::InspectorFonts;

/// What the canvas remembers of what it spawned.
#[derive(Default)]
pub(crate) struct SyncState {
    /// `(path, revision, library generation, index generation)` the layout was built for.
    built: Option<(String, u64, u64, u64)>,
    nodes: HashMap<String, NodeEntry>,
    wires: HashMap<Target, WireEntry>,
    wires_key: Option<WiresKey>,
    view_applied: Option<(f32, Vec2, Vec2)>,
    grid: Option<Handle<GridMaterial>>,
    collapsed: bool,
    ghost: Option<Entity>,
    ghost_hash: u64,
    highlighted: bool,
    /// Frame the whole graph on the next sync that knows the viewport's size.
    pub(crate) frame_all: bool,
}

struct NodeEntry {
    entity: Entity,
    body: Entity,
    sig: u64,
    pos: Vec2,
    height: f32,
}

struct WireEntry {
    entity: Entity,
    hash: u64,
}

type WiresKey = (u64, bool, Option<Target>, [i32; 4], u64);

/// What a node box shows (its signature is the hash of this).
#[derive(Debug, Clone)]
struct NodeInfo {
    id: String,
    title: String,
    header: [f32; 3],
    selected: bool,
    /// 0 clean, 1 warning, 2 error.
    diag: u8,
    inputs: Vec<InRow>,
    outputs: Vec<(String, Option<Ty>)>,
    value: Option<(String, Option<[f32; 4]>)>,
}

#[derive(Debug, Clone)]
struct InRow {
    name: String,
    ty: Option<Ty>,
    text: String,
    dim: bool,
}

fn lit_text(l: &Lit) -> String {
    let f = |x: f32| {
        let s = format!("{x:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s.is_empty() || s == "-" {
            "0".to_string()
        } else {
            s.to_string()
        }
    };
    match l {
        Lit::F32(x) => f(*x),
        Lit::Vec(v) => format!(
            "({})",
            v.iter().map(|x| f(*x)).collect::<Vec<_>>().join(", ")
        ),
        Lit::Rgba(c) => {
            let s = Srgba::from(LinearRgba::new(c[0], c[1], c[2], c[3]));
            s.to_hex()
        }
        Lit::Mat4(_) => "mat4".into(),
        other => other.ron(),
    }
}

fn node_title(n: &GNode, lib: &prism_nodes::NodeLibrary) -> String {
    if let Some(l) = &n.label {
        return l.clone();
    }
    let arg = |name: &str, a: &str| format!("{name}: {a}");
    match &n.op {
        Op::Call(p) => lib.get(p).map_or_else(
            || p.rsplit("::").next().unwrap_or(p).to_string(),
            |s| s.meta.title.clone(),
        ),
        Op::Subgraph(p) => p
            .rsplit('/')
            .next()
            .and_then(|f| f.strip_suffix(".pgraph"))
            .map_or_else(|| p.clone(), prism_nodes::title_case),
        Op::Input(f) => arg("Input", f),
        Op::Property(p) => arg("Property", p),
        Op::Swizzle(m) => arg("Swizzle", m),
        Op::StaticSwitch(c) => arg("Switch", c),
        Op::StaticSwitchEnum(c) => arg("Switch", c),
        Op::SurfaceValue(f) => arg("Surface", f),
        Op::LightInput(f) => arg("Light", f),
        Op::AmbientInput(f) => arg("Ambient", f),
        Op::SubInput(f) => arg("Input", f),
        Op::SubOutput(f) => arg("Output", f),
        Op::Cast(t) => arg("Cast", &short_ty(*t)),
        Op::Compare(c) => arg("Compare", c.symbol()),
        Op::Const(_) => "Const".into(),
        Op::Expression(..) => "Expression".into(),
        other => prism_nodes::title_case(&camel_to_snake(other.name())),
    }
}

fn camel_to_snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn header_color(op: &Op) -> [f32; 3] {
    match op {
        o if o.is_output() => [0.27, 0.42, 0.74],
        Op::Input(_)
        | Op::Property(_)
        | Op::Const(_)
        | Op::SubInput(_)
        | Op::Time
        | Op::SinTime
        | Op::Pi
        | Op::Tau
        | Op::E
        | Op::Golden
        | Op::ViewDirection
        | Op::ScreenPosition
        | Op::SurfaceValue(_)
        | Op::LightInput(_)
        | Op::AmbientInput(_) => [0.26, 0.5, 0.36],
        Op::Call(_) => [0.47, 0.36, 0.68],
        Op::Subgraph(_) => [0.25, 0.52, 0.56],
        Op::StaticSwitch(_) | Op::StaticSwitchEnum(_) | Op::Varying | Op::Reroute => {
            [0.68, 0.47, 0.22]
        }
        o if o.sample().is_some() => [0.63, 0.36, 0.5],
        _ => [0.31, 0.35, 0.43],
    }
}

fn hash_of<T: Hash>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

fn rgb(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

/// The layout and the visuals' data of one node.
fn describe(
    s: &Session,
    node: &GNode,
    ins: &[InPort],
    outs: &[prism_nodes::edit::OutPort],
    lib: &prism_nodes::NodeLibrary,
    selected: bool,
) -> (NodeBox, NodeInfo) {
    let inputs: Vec<&InPort> = ins.iter().filter(|p| !p.hidden).collect();
    let rows = inputs.len().max(outs.len());
    let mut b = NodeBox {
        id: node.id.clone(),
        pos: Vec2::new(node.at.0, node.at.1),
        size: Vec2::new(NODE_W, geom::node_height(rows, false)),
        inputs: Vec::new(),
        outputs: Vec::new(),
    };
    let mut info_in = Vec::new();
    for (i, p) in inputs.iter().enumerate() {
        let port = node.inputs.get(&p.name);
        let (text, dim, ty) = match port.map(|x| &x.wire) {
            Some(Wire::From(..)) => (p.name.clone(), false, None),
            Some(Wire::Const(l)) => (format!("{} = {}", p.name, lit_text(l)), false, Some(l.ty())),
            None => match &p.default {
                Some(d) => (format!("{} = {}", p.name, lit_text(d)), true, None),
                None => (p.name.clone(), true, None),
            },
        };
        let want = match p.accepts {
            Accepts::Fixed(t) => Some(t),
            _ => ty,
        };
        b.inputs.push(PortView {
            name: p.name.clone(),
            ty: want,
            accepts: p.accepts,
            at: Vec2::new(0.0, geom::row_y(i)),
        });
        info_in.push(InRow {
            name: p.name.clone(),
            ty: want,
            text,
            dim,
        });
    }
    let mut info_out = Vec::new();
    for (i, o) in outs.iter().enumerate() {
        b.outputs.push(PortView {
            name: o.name.clone(),
            ty: o.ty,
            accepts: Accepts::Any,
            at: Vec2::new(NODE_W, geom::row_y(i)),
        });
        info_out.push((o.name.clone(), o.ty));
    }
    let diag = s
        .diagnostics
        .iter()
        .filter(|d| d.node.as_deref() == Some(node.id.as_str()))
        .map(|d| if d.is_error() { 2 } else { 1 })
        .max()
        .unwrap_or(0);
    let value = match &node.op {
        Op::Const(l) => Some((
            lit_text(l),
            matches!(l, Lit::Rgba(_)).then(|| match l {
                Lit::Rgba(c) => *c,
                _ => [0.0; 4],
            }),
        )),
        _ => None,
    };
    let info = NodeInfo {
        id: node.id.clone(),
        title: node_title(node, lib),
        header: header_color(&node.op),
        selected,
        diag,
        inputs: info_in,
        outputs: info_out,
        value,
    };
    (b, info)
}

fn font(fonts: &InspectorFonts, size: f32, bold: bool, mono: bool) -> TextFont {
    TextFont {
        font: FontSource::Handle(if mono {
            fonts.mono.clone()
        } else if bold {
            fonts.bold.clone()
        } else {
            fonts.regular.clone()
        }),
        font_size: FontSize::Px(size),
        ..default()
    }
}

/// The border of a node box: always the same width, so what is inside does not move with the
/// state (selected, error).
const BORDER: f32 = 2.0;

fn abs(left: f32, top: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(left),
        top: Val::Px(top),
        ..default()
    }
}

/// Spawns the box of one node under `canvas`.
fn spawn_node(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    canvas: Entity,
    b: &NodeBox,
    info: &NodeInfo,
    collapsed: bool,
) -> (Entity, Entity) {
    let border = match (info.selected, info.diag) {
        (_, 2) => Color::srgb(0.95, 0.3, 0.3),
        (true, _) => Color::srgb(0.55, 0.78, 1.0),
        (_, 1) => Color::srgb(0.95, 0.75, 0.3),
        _ => Color::srgb(0.07, 0.07, 0.09),
    };
    let height = if collapsed { geom::HEADER_H } else { b.size.y };
    let root = commands
        .spawn((
            NodeView {
                id: info.id.clone(),
            },
            Node {
                width: Val::Px(NODE_W),
                height: Val::Px(height),
                border: UiRect::all(Val::Px(BORDER)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..abs(b.pos.x, b.pos.y)
            },
            BackgroundColor(Color::srgb(0.145, 0.15, 0.175)),
            BorderColor::all(border),
            ZIndex(if info.selected { 2 } else { 1 }),
            Pickable::IGNORE,
            ChildOf(canvas),
            Name::new(format!("node {}", info.id)),
        ))
        .id();
    // The title bar.
    let header = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(geom::HEADER_H - BORDER),
                border_radius: BorderRadius::top(Val::Px(5.0)),
                overflow: Overflow::clip(),
                ..abs(0.0, 0.0)
            },
            BackgroundColor(rgb(info.header)),
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        Text::new(info.title.clone()),
        font(fonts, 12.5, true, false),
        TextColor(Color::srgb(0.95, 0.96, 0.98)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        abs(8.0, 4.0),
        Pickable::IGNORE,
        ChildOf(header),
    ));
    // Everything under the title bar collapses with it.
    let body = commands
        .spawn((
            NodeBody,
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(b.size.y - geom::HEADER_H),
                display: if collapsed {
                    Display::None
                } else {
                    Display::Flex
                },
                ..abs(0.0, geom::HEADER_H - BORDER)
            },
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    let dim = Color::srgb(0.62, 0.65, 0.72);
    let text = Color::srgb(0.88, 0.9, 0.94);
    let dot = |commands: &mut Commands, x: f32, y: f32, port: &str, input: bool, ty: Option<Ty>| {
        let rest = type_color(ty);
        commands.spawn((
            PortDot {
                node: info.id.clone(),
                port: port.to_string(),
                input,
                rest,
            },
            Node {
                width: Val::Px(geom::PORT_R * 2.0),
                height: Val::Px(geom::PORT_R * 2.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::MAX,
                // Relative to the body (the box's inner corner is `BORDER` in from the edge).
                ..abs(x - geom::PORT_R - BORDER, y - geom::HEADER_H - geom::PORT_R)
            },
            BackgroundColor(rest),
            BorderColor::all(Color::srgb(0.06, 0.06, 0.08)),
            Pickable::IGNORE,
            ChildOf(body),
        ));
    };
    for (i, r) in info.inputs.iter().enumerate() {
        let y = geom::row_y(i);
        dot(commands, 0.0, y, &r.name, true, r.ty);
        // The row: the slot G6 puts a control in.
        let row = commands
            .spawn((
                PortRow {
                    node: info.id.clone(),
                    port: r.name.clone(),
                },
                Node {
                    height: Val::Px(geom::ROW_H),
                    ..abs(10.0, y - geom::HEADER_H - geom::ROW_H * 0.5)
                },
                Pickable::IGNORE,
                ChildOf(body),
            ))
            .id();
        commands.spawn((
            Text::new(r.text.clone()),
            font(fonts, 11.5, false, false),
            TextColor(if r.dim { dim } else { text }),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            abs(0.0, 2.0),
            Pickable::IGNORE,
            ChildOf(row),
        ));
    }
    if let Some((v, swatch)) = &info.value {
        let y = geom::row_y(0) - geom::HEADER_H - geom::ROW_H * 0.5;
        let mut x = 10.0;
        if let Some(c) = swatch {
            commands.spawn((
                Node {
                    width: Val::Px(34.0),
                    height: Val::Px(geom::ROW_H - 4.0),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..abs(x, y + 2.0)
                },
                BackgroundColor(Color::linear_rgba(c[0], c[1], c[2], 1.0)),
                BorderColor::all(Color::srgb(0.06, 0.06, 0.08)),
                Pickable::IGNORE,
                ChildOf(body),
            ));
            x += 40.0;
        }
        commands.spawn((
            Text::new(v.clone()),
            font(fonts, 11.0, false, true),
            TextColor(text),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            abs(x, y + 3.0),
            Pickable::IGNORE,
            ChildOf(body),
        ));
    }
    for (i, (name, ty)) in info.outputs.iter().enumerate() {
        let y = geom::row_y(i);
        dot(commands, NODE_W, y, name, false, *ty);
        commands.spawn((
            Text::new(name.clone()),
            font(fonts, 11.5, false, false),
            TextColor(dim),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                justify: Justify::Right,
            },
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(10.0),
                top: Val::Px(y - geom::HEADER_H - geom::ROW_H * 0.5 + 3.0),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(body),
        ));
    }
    (root, body)
}

fn despawn_all(commands: &mut Commands, st: &mut SyncState) {
    for (_, n) in st.nodes.drain() {
        commands.entity(n.entity).despawn();
    }
    for (_, w) in st.wires.drain() {
        commands.entity(w.entity).despawn();
    }
    st.built = None;
    st.wires_key = None;
}

/// A wire's visual: the node that covers its curve and the uniform it draws with.
struct WireSpec {
    a: Vec2,
    b: Vec2,
    color: LinearRgba,
    width: f32,
}

fn wire_node(spec: &WireSpec) -> (Node, WireUniform) {
    let pad = 16.0 + spec.width;
    let bounds = geom::wire_bounds(spec.a, spec.b, pad);
    let (lo, size) = (bounds.min, bounds.size());
    let node = Node {
        width: Val::Px(size.x),
        height: Val::Px(size.y),
        ..abs(lo.x, lo.y)
    };
    let (p0, p3) = (spec.a - lo, spec.b - lo);
    (
        node,
        WireUniform {
            pts: Vec4::new(p0.x, p0.y, p3.x, p3.y),
            params: Vec4::new(
                spec.width,
                size.x,
                size.y,
                geom::wire_tangent(spec.a, spec.b),
            ),
            color: Vec4::new(
                spec.color.red,
                spec.color.green,
                spec.color.blue,
                spec.color.alpha,
            ),
        },
    )
}

fn quant(r: Rect) -> [i32; 4] {
    let q = |v: f32| (v / 64.0).floor() as i32;
    [q(r.min.x), q(r.min.y), q(r.max.x), q(r.max.y)]
}

/// Keeps the layout, the boxes and the wires in step with the model.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_canvas(
    mut commands: Commands,
    editor: Res<GraphEditor>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    fonts: Option<Res<InspectorFonts>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut canvases: Query<(
        &mut NodeCanvas,
        Option<&ComputedNode>,
        Option<&ComputedUiRenderTargetInfo>,
    )>,
    ui_scale: Option<Res<UiScale>>,
    mut nodes: Query<&mut Node>,
    mut materials: ResMut<Assets<WireMaterial>>,
) {
    let Some(fonts) = fonts else { return };
    let fonts = &*fonts;
    let sf = windows.single().map_or(1.0, Window::scale_factor);
    for (mut c, computed, target) in &mut canvases {
        if let Some(cn) = computed {
            // Physical px to the UI's logical px (what `Val::Px` and `UiTransform` use): the render
            // target's scale factor times `UiScale`.
            let k = target.map_or(cn.inverse_scale_factor, |t| {
                1.0 / (t.scale_factor() * ui_scale.as_ref().map_or(1.0, |u| u.0)).max(1e-3)
            });
            let s = cn.size() * k;
            if s.x > 1.0 && s.y > 1.0 && s != c.size {
                c.size = s;
            }
        }
        let max = geom::max_zoom(sf);
        if c.max_zoom != max {
            c.max_zoom = max;
            c.zoom = c.zoom.min(max);
        }
        if !c.active {
            // Closed: no entities (a hidden tree still costs its systems about 0.2 ms at 200
            // nodes), the view is remembered, and the next open builds it again.
            if c.sync.built.is_some() || !c.sync.nodes.is_empty() {
                let c = &mut *c;
                if let Some(p) = c.path.take() {
                    c.views.insert(p, (c.zoom, c.offset));
                }
                despawn_all(&mut commands, &mut c.sync);
                c.boxes.clear();
                c.wire_list.clear();
            }
            continue;
        }
        let Some(session) = editor.current() else {
            if c.path.is_some() || c.sync.built.is_some() {
                let c = &mut *c;
                despawn_all(&mut commands, &mut c.sync);
                c.path = None;
                c.boxes.clear();
                c.wire_list.clear();
            }
            continue;
        };
        let canvas_e = c.canvas;
        // A different graph: forget what was drawn, remember the view of the one that goes.
        if c.path.as_deref() != Some(session.path.as_str()) {
            let c = &mut *c;
            if let Some(old) = c.path.take() {
                c.views.insert(old, (c.zoom, c.offset));
            }
            despawn_all(&mut commands, &mut c.sync);
            c.path = Some(session.path.clone());
            match c.views.get(&session.path).copied() {
                Some((z, o)) => {
                    c.zoom = z;
                    c.offset = o;
                }
                None => c.sync.frame_all = true,
            }
        }
        let lib_gen = library.as_ref().map_or(0, |l| l.generation());
        let idx_gen = index.as_ref().map_or(0, |i| i.generation);
        let key = (session.path.clone(), session.revision, lib_gen, idx_gen);
        let collapsed = c.collapsed();
        let rebuilt = c.sync.built.as_ref() != Some(&key);
        if rebuilt {
            let default_index = PgraphIndex::default();
            let env = edit_env(
                &editor,
                index.as_deref().unwrap_or(&default_index),
                library.as_deref(),
            );
            let store = session.store(&env);
            let mut described: Vec<(NodeBox, NodeInfo)> =
                Vec::with_capacity(session.graph.nodes.len());
            for n in &session.graph.nodes {
                let ins = session.inputs_in(&n.id, &env, &store);
                let outs = session.outputs_in(&n.id, &env, &store);
                let selected = session.selection.nodes.contains(&n.id);
                described.push(describe(session, n, &ins, &outs, &env.library, selected));
            }
            // Selected nodes are drawn last (on top) and hit first.
            described.sort_by_key(|(_, i)| i.selected);
            let index_of: HashMap<&str, usize> = described
                .iter()
                .enumerate()
                .map(|(i, (b, _))| (b.id.as_str(), i))
                .collect();
            let mut wire_list = Vec::new();
            for w in wires_of(&session.graph) {
                let (Some(&fi), Some(&ti)) = (
                    index_of.get(w.from.as_str()),
                    index_of.get(w.to.node.as_str()),
                ) else {
                    continue;
                };
                let (fb, tb) = (&described[fi].0, &described[ti].0);
                let out = match &w.port {
                    Some(p) => fb.outputs.iter().position(|o| &o.name == p),
                    None => (!fb.outputs.is_empty()).then_some(0),
                };
                let inp = tb.inputs.iter().position(|p| p.name == w.to.port);
                let (Some(out), Some(inp)) = (out, inp) else {
                    continue;
                };
                let ty = fb.outputs[out].ty;
                let accepts = tb.inputs[inp].accepts;
                let badge = ty.and_then(|t| {
                    let conv = accepts.conv(t)?;
                    if conv.is_none() {
                        return None;
                    }
                    let to = match accepts {
                        Accepts::Fixed(f) => short_ty(f),
                        _ => "f32".into(),
                    };
                    Some(format!("{} \u{2192} {to}", short_ty(t)))
                });
                wire_list.push(WireInfo {
                    from: Source::new(&fb.id, &fb.outputs[out].name),
                    to: w.to.clone(),
                    from_at: (fi, out),
                    to_at: (ti, inp),
                    ty,
                    badge,
                });
            }
            // Spawn, rebuild or move the boxes.
            let mut seen: HashSet<String> = HashSet::new();
            for (b, info) in &described {
                seen.insert(b.id.clone());
                let sig = hash_of(&format!("{info:?}{}", b.size.y));
                match c.sync.nodes.get_mut(&b.id) {
                    Some(e) if e.sig == sig => {
                        if e.pos != b.pos
                            && let Ok(mut n) = nodes.get_mut(e.entity)
                        {
                            n.left = Val::Px(b.pos.x);
                            n.top = Val::Px(b.pos.y);
                            e.pos = b.pos;
                        }
                    }
                    old => {
                        if let Some(e) = old {
                            commands.entity(e.entity).despawn();
                        }
                        let (entity, body) =
                            spawn_node(&mut commands, fonts, canvas_e, b, info, collapsed);
                        c.sync.nodes.insert(
                            b.id.clone(),
                            NodeEntry {
                                entity,
                                body,
                                sig,
                                pos: b.pos,
                                height: b.size.y,
                            },
                        );
                    }
                }
            }
            let gone: Vec<String> = c
                .sync
                .nodes
                .keys()
                .filter(|k| !seen.contains(*k))
                .cloned()
                .collect();
            for k in gone {
                if let Some(e) = c.sync.nodes.remove(&k) {
                    commands.entity(e.entity).despawn();
                }
            }
            c.boxes = described.into_iter().map(|(b, _)| b).collect();
            c.wire_list = wire_list;
            c.sync.built = Some(key);
        }
        // Collapse: the title bar only.
        if c.sync.collapsed != collapsed {
            c.sync.collapsed = collapsed;
            for e in c.sync.nodes.values() {
                if let Ok(mut n) = nodes.get_mut(e.entity) {
                    n.height = Val::Px(if collapsed { geom::HEADER_H } else { e.height });
                }
                if let Ok(mut n) = nodes.get_mut(e.body) {
                    n.display = if collapsed {
                        Display::None
                    } else {
                        Display::Flex
                    };
                }
            }
        }
        // The wires that touch the view.
        let moving = match &c.gesture {
            Gesture::Wire { moving, .. } => moving.clone(),
            _ => None,
        };
        let vis = geom::visible(c.size, c.zoom, c.offset);
        let vis = Rect::from_corners(vis.min - Vec2::splat(160.0), vis.max + Vec2::splat(160.0));
        let sel_hash = hash_of(&session.selection.wires.iter().collect::<Vec<_>>());
        let wkey: WiresKey = (
            session.revision,
            collapsed,
            moving.clone(),
            quant(vis),
            sel_hash,
        );
        if c.sync.wires_key.as_ref() != Some(&wkey) || rebuilt {
            c.sync.wires_key = Some(wkey);
            let mut live: HashSet<Target> = HashSet::new();
            let list = c.wire_list.clone();
            for w in &list {
                if moving.as_ref() == Some(&w.to) {
                    continue;
                }
                let a = c.boxes[w.from_at.0].output_at(w.from_at.1, collapsed);
                let b = c.boxes[w.to_at.0].input_at(w.to_at.1, collapsed);
                if geom::wire_bounds(a, b, 4.0).intersect(vis).is_empty() {
                    continue;
                }
                live.insert(w.to.clone());
                let selected = session.selection.wires.contains(&w.to);
                let col = type_color(w.ty);
                let color = if selected {
                    LinearRgba::new(1.0, 1.0, 1.0, 1.0)
                } else {
                    col.to_linear()
                };
                let spec = WireSpec {
                    a,
                    b,
                    color,
                    width: if selected { 4.0 } else { 2.5 },
                };
                let hash = hash_of(&format!(
                    "{:?}{:?}{:?}{:?}",
                    (a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits()),
                    selected,
                    w.ty,
                    w.badge
                ));
                if let Some(e) = c.sync.wires.get_mut(&w.to) {
                    if e.hash == hash {
                        continue;
                    }
                    e.hash = hash;
                    let (node, u) = wire_node(&spec);
                    if let Ok(mut n) = nodes.get_mut(e.entity) {
                        *n = node;
                    }
                    let h = materials.add(WireMaterial { u });
                    commands.entity(e.entity).insert(MaterialNode(h));
                    respawn_badge(&mut commands, fonts, e.entity, &spec, w.badge.as_deref());
                    continue;
                }
                let (node, u) = wire_node(&spec);
                let h = materials.add(WireMaterial { u });
                let entity = commands
                    .spawn((
                        WireView { to: w.to.clone() },
                        node,
                        MaterialNode(h),
                        ZIndex(0),
                        Pickable::IGNORE,
                        ChildOf(canvas_e),
                    ))
                    .id();
                respawn_badge(&mut commands, fonts, entity, &spec, w.badge.as_deref());
                c.sync
                    .wires
                    .insert(w.to.clone(), WireEntry { entity, hash });
            }
            let gone: Vec<Target> = c
                .sync
                .wires
                .keys()
                .filter(|k| !live.contains(*k))
                .cloned()
                .collect();
            for k in gone {
                if let Some(e) = c.sync.wires.remove(&k) {
                    commands.entity(e.entity).despawn();
                }
            }
        }
        if c.sync.frame_all && c.size.x > 1.0 {
            c.sync.frame_all = false;
            if let Some(r) = geom::bounds_of(c.boxes.iter(), false) {
                let (z, o) = geom::frame(r, c.size, 40.0, c.max_zoom);
                c.set_view(z, o);
            }
        }
    }
}

/// The badge of a converted wire: a small label at the middle of the curve (the node's children).
fn respawn_badge(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    wire: Entity,
    spec: &WireSpec,
    badge: Option<&str>,
) {
    commands.entity(wire).despawn_children();
    let Some(text) = badge else { return };
    let pad = 16.0 + spec.width;
    let lo = geom::wire_bounds(spec.a, spec.b, pad).min;
    let mid = geom::wire_point(spec.a, spec.b, 0.5) - lo;
    commands.spawn((
        Text::new(text.to_string()),
        font(fonts, 9.5, false, true),
        TextColor(Color::srgb(0.95, 0.95, 0.98)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        Node {
            padding: UiRect::axes(Val::Px(3.0), Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            ..abs(mid.x - 22.0, mid.y - 7.0)
        },
        BackgroundColor(Color::srgba(0.1, 0.1, 0.13, 0.92)),
        Pickable::IGNORE,
        ChildOf(wire),
    ));
}

/// The pan and zoom transform, the grid, the marquee, the ghost wire and the ports that light up
/// while a wire is dragged.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_overlays(
    mut commands: Commands,
    editor: Res<GraphEditor>,
    mut canvases: Query<&mut NodeCanvas>,
    mut transforms: Query<&mut UiTransform>,
    mut nodes: Query<&mut Node>,
    mut dots: Query<(&PortDot, &mut BackgroundColor)>,
    mut grids: ResMut<Assets<GridMaterial>>,
    mut materials: ResMut<Assets<WireMaterial>>,
) {
    for mut c in &mut canvases {
        let (zoom, offset, size) = (c.zoom, c.offset, c.size);
        if c.sync.view_applied != Some((zoom, offset, size)) {
            c.sync.view_applied = Some((zoom, offset, size));
            if let Ok(mut t) = transforms.get_mut(c.canvas) {
                *t = UiTransform {
                    translation: Val2::px(offset.x, offset.y),
                    scale: Vec2::splat(zoom),
                    ..UiTransform::IDENTITY
                };
            }
            let u = GridUniform {
                view: Vec4::new(offset.x, offset.y, zoom, 24.0),
                size: Vec4::new(size.x, size.y, 0.0, 0.0),
                background: Vec4::new(0.075, 0.078, 0.092, 1.0),
                dot: Vec4::new(0.42, 0.45, 0.55, 0.55),
            };
            let grid = c.grid;
            // One material for the grid, made on first use.
            match c.sync.grid.clone() {
                Some(h) => {
                    if let Some(mut m) = grids.get_mut(&h) {
                        m.u = u;
                    }
                }
                None => {
                    let h = grids.add(GridMaterial { u });
                    commands.entity(grid).insert(MaterialNode(h.clone()));
                    c.sync.grid = Some(h);
                }
            }
        }
        // The marquee.
        if let Ok(mut n) = nodes.get_mut(c.marquee) {
            match &c.gesture {
                Gesture::Marquee { from, .. } => {
                    let r = Rect::from_corners(*from, c.pointer);
                    n.display = Display::Flex;
                    n.left = Val::Px(r.min.x);
                    n.top = Val::Px(r.min.y);
                    n.width = Val::Px(r.width());
                    n.height = Val::Px(r.height());
                }
                _ => n.display = Display::None,
            }
        }
        // The ghost wire.
        match (&c.gesture, c.sync.ghost) {
            (Gesture::Wire { from, end, ty, .. }, ghost) => {
                if let Some(b) = c.node_box(&from.node) {
                    let collapsed = c.collapsed();
                    let Some(i) = b.outputs.iter().position(|p| p.name == from.port) else {
                        continue;
                    };
                    let a = b.output_at(i, collapsed);
                    let spec = WireSpec {
                        a,
                        b: *end,
                        color: type_color(*ty).to_linear().with_alpha(0.9),
                        width: 3.0,
                    };
                    let hash = hash_of(&(
                        a.x.to_bits(),
                        a.y.to_bits(),
                        end.x.to_bits(),
                        end.y.to_bits(),
                    ));
                    let (node, u) = wire_node(&spec);
                    match ghost {
                        Some(g) => {
                            if c.sync.ghost_hash != hash {
                                c.sync.ghost_hash = hash;
                                if let Ok(mut n) = nodes.get_mut(g) {
                                    *n = node;
                                }
                                let h = materials.add(WireMaterial { u });
                                commands.entity(g).insert(MaterialNode(h));
                            }
                        }
                        None => {
                            let h = materials.add(WireMaterial { u });
                            let g = commands
                                .spawn((
                                    node,
                                    MaterialNode(h),
                                    ZIndex(3),
                                    Pickable::IGNORE,
                                    ChildOf(c.canvas),
                                    Name::new("ghost wire"),
                                ))
                                .id();
                            c.sync.ghost = Some(g);
                            c.sync.ghost_hash = hash;
                        }
                    }
                }
            }
            (_, Some(g)) => {
                commands.entity(g).despawn();
                c.sync.ghost = None;
            }
            _ => {}
        }
        // The ports a dragged wire can go to are bright; the others fade.
        let dragging = match &c.gesture {
            Gesture::Wire { ty, .. } => Some(*ty),
            _ => None,
        };
        if dragging.is_some() || c.sync.highlighted {
            let mut ok: HashSet<(&str, &str)> = HashSet::new();
            if let Some(ty) = dragging {
                for b in &c.boxes {
                    for p in &b.inputs {
                        if ty.is_none_or(|t| p.accepts.conv(t).is_some()) {
                            ok.insert((b.id.as_str(), p.name.as_str()));
                        }
                    }
                }
            }
            for (d, mut bgc) in &mut dots {
                let want = match dragging {
                    Some(_) if d.input => {
                        if ok.contains(&(d.node.as_str(), d.port.as_str())) {
                            d.rest.lighter(0.25)
                        } else {
                            d.rest.with_alpha(0.25)
                        }
                    }
                    Some(_) => d.rest.with_alpha(0.5),
                    None => d.rest,
                };
                if bgc.0 != want {
                    bgc.0 = want;
                }
            }
            c.sync.highlighted = dragging.is_some();
        }
        let _ = &editor;
    }
}
