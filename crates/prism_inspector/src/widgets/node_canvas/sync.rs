//! Draws the model: the systems that keep the node boxes, the wires, the grid, the marquee, the
//! ghost wire, the guides and the cut stroke in step with the [`GraphEditor`] and the view. All of
//! it is derived data: a box is rebuilt when its signature changes, a wire when its ends or its
//! look change, and what the view does not reach does not exist (a node, a wire).

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiTransform};
use bevy::window::PrimaryWindow;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    GraphEditor, GraphPreviews, NodeLook, NodeSlot, PgraphIndex, PreviewCommand, Session, Source,
    Target, ThumbShape, ThumbSize, edit_env, wires_of,
};
use prism_nodes::edit::{Accepts, short_ty};

use super::geom::{self, Fold, NodeBox};
use super::node::{self, NodeInfo, PortShape};
use super::views::CanvasViews;
use super::wire::{GridMaterial, GridUniform, WireLook, WireMaterial, WireUniform, wire_uniform};
use super::{
    Gesture, GroupFrame, Hover, NodeCanvas, NodeView, PortDot, WireInfo, WireView, type_color,
};
use crate::theme::{PrismTheme, TextRole, token};

/// How many animated wires flow at once (§4.3); the rest draw dashed and still.
pub const MAX_FLOWING: usize = 120;

/// How long Tidy takes to move the nodes (§4.1), UI only: the model changes at once.
pub const TIDY_SECS: f32 = 0.22;

/// A Tidy (or Straighten) in flight: where the boxes were. The model has the new positions from
/// the first frame; the canvas draws the boxes between the two, so the move is one undo step and
/// the animation touches only `left` and `top`.
pub(crate) struct TidyAnim {
    /// The positions before the command, by node.
    pub from: HashMap<String, Vec2>,
    /// The session's revision when it was asked for (the command has run when it changes).
    pub rev0: u64,
    /// The real time the move began.
    pub t0: Option<f32>,
    /// Frames spent waiting for the command (it may have moved nothing).
    pub waited: u32,
    /// Frames drawn (part of the layout key, so each one is a new layout).
    pub tick: u64,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// What the canvas remembers of what it spawned.
#[derive(Default)]
pub(crate) struct SyncState {
    /// The viewport has been laid out (its size is real, not the default): a fit waits for it.
    pub(crate) measured: bool,
    /// A Tidy in flight.
    pub(crate) anim: Option<TidyAnim>,
    /// `(path, revision, library generation, index generation, previews generation)` the layout
    /// was built for.
    built: Option<(String, u64, u64, u64, u64)>,
    /// What each node shows, by id (the nodes the view reaches are spawned from it), with the
    /// hash of it and of its fields' values (worked out once, when the layout is rebuilt: the
    /// view moving must not format a `Debug` per node per frame).
    infos: HashMap<String, InfoEntry>,
    /// Grows when the infos are rebuilt (the minimap's buffer follows it).
    pub(crate) infos_gen: u64,
    /// The invisible node over what the pointer is on, with its tooltip (`hover.rs`).
    pub(crate) tip_proxy: Option<Entity>,
    nodes: HashMap<String, NodeEntry>,
    /// The boxes a rebuilt node replaced: they stay for one more frame, so the node is never
    /// missing (Bevy's retained UI extraction draws a new node one frame after it is spawned;
    /// despawning the old one at once made a node blink on every selection change).
    retired: Vec<Entity>,
    nodes_key: Option<u64>,
    wires: HashMap<Target, WireEntry>,
    wires_key: Option<WiresKey>,
    pub(crate) view_applied: Option<(f32, Vec2, Vec2)>,
    grid: Option<Handle<GridMaterial>>,
    ghost: Option<Entity>,
    ghost_hash: u64,
    highlighted: bool,
    /// The hover last drawn (the ports it scaled).
    hover_drawn: Hover,
    /// The entities of the group frames and sticky notes, and what they were drawn for.
    frames: Vec<Entity>,
    frames_key: Option<(String, u64, bool, u64)>,
    /// The pooled lines of the smart guides (at most six, spawned on the first use).
    guide_pool: Vec<Entity>,
    guides_drawn: Vec<geom::Guide>,
    /// The segments of the cut stroke (spawned during the gesture).
    cut_pool: Vec<Entity>,
    cut_drawn: (usize, Vec2),
    /// The minimap's state.
    pub(crate) minimap: super::minimap::MinimapSync,
    /// Frame the whole graph on the next sync that knows the viewport's size.
    pub(crate) frame_all: bool,
    /// Frame these nodes on the next sync that has their boxes.
    pub(crate) frame_nodes: Option<Vec<String>>,
    /// How many animated wires were visible at the last wire pass (for tests and the bench).
    pub(crate) flowing: usize,
}

struct InfoEntry {
    info: NodeInfo,
    /// Everything but the values of the fields.
    sig: u64,
    /// The values of the fields (a node whose controls are not live shows them as text).
    values: u64,
}

struct NodeEntry {
    entity: Entity,
    sig: u64,
    pos: Vec2,
    /// The border drawn (the hover raises it in place).
    hovered: bool,
}

struct WireEntry {
    entity: Entity,
    hash: u64,
}

type WiresKey = (u64, bool, Option<Target>, [i32; 4], u64, u64);

fn hash_of<T: Hash>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// A color as the linear `Vec4` the canvas shaders take.
fn linear_vec4(c: Color) -> Vec4 {
    let l = c.to_linear();
    Vec4::new(l.red, l.green, l.blue, l.alpha)
}

/// The canvas's text: the density does not scale it (the canvas has its own zoom).
fn font(theme: &PrismTheme, role: TextRole) -> TextFont {
    theme.text_fixed(role)
}

fn abs(left: f32, top: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(left),
        top: Val::Px(top),
        ..default()
    }
}

/// The frame of a group: a translucent box behind its nodes with a title bar.
fn spawn_group(
    commands: &mut Commands,
    theme: &PrismTheme,
    canvas: Entity,
    g: &prism_nodes::Group,
    r: Rect,
    selected: bool,
) -> Entity {
    // The group's own color (a hex in the file), or the theme's default.
    let base = g
        .color
        .as_deref()
        .and_then(prism_nodes::edit::parse_hex_color)
        .map_or_else(
            || theme.color(&token::GROUP_DEFAULT),
            |[r, g, b]| Color::from(bevy::color::Srgba::rgb_u8(r, g, b)),
        );
    let root = commands
        .spawn((
            Node {
                width: Val::Px(r.width()),
                height: Val::Px(r.height()),
                border: UiRect::all(Val::Px(if selected { 2.0 } else { 1.0 })),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..abs(r.min.x, r.min.y)
            },
            BackgroundColor(base.with_alpha(0.06)),
            BorderColor::all(if selected {
                theme.color(&token::ACCENT_GRAPH)
            } else {
                base.with_alpha(0.55)
            }),
            ZIndex(-2),
            Pickable::IGNORE,
            ChildOf(canvas),
            Name::new(format!("group {}", g.title)),
        ))
        .id();
    let bar = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Px(geom::GROUP_TITLE_H - 2.0),
                border_radius: BorderRadius::top(Val::Px(8.0)),
                ..abs(0.0, 0.0)
            },
            BackgroundColor(base.with_alpha(0.20)),
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    if selected {
        // The six color dots of §4.7, on the title bar; the group's own color has a ring.
        let frame = Rect::from_corners(Vec2::ZERO, Vec2::new(r.width(), r.height()));
        for (k, dot) in geom::group_dot_rects(frame).iter().enumerate() {
            let hex = prism_inspector_core::graph::GROUP_COLORS[k].1;
            let [cr, cg, cb] = prism_nodes::edit::parse_hex_color(hex).unwrap_or([128; 3]);
            let own = g.color.as_deref() == Some(hex);
            commands.spawn((
                Node {
                    width: Val::Px(12.0),
                    height: Val::Px(12.0),
                    border: UiRect::all(Val::Px(if own { 2.0 } else { 0.0 })),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..abs(dot.min.x - 1.0, dot.min.y - 1.0)
                },
                BackgroundColor(Color::from(bevy::color::Srgba::rgb_u8(cr, cg, cb))),
                BorderColor::all(Color::WHITE),
                Pickable::IGNORE,
                ChildOf(root),
            ));
        }
    }
    commands.spawn((
        Text::new(g.title.clone()),
        font(theme, TextRole::BodyStrong),
        TextColor(theme.color(&token::GROUP_TITLE)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        abs(10.0, 3.0),
        Pickable::IGNORE,
        ChildOf(bar),
    ));
    root
}

/// A sticky note: a yellow box with wrapped text and a resize corner.
fn spawn_comment(
    commands: &mut Commands,
    theme: &PrismTheme,
    canvas: Entity,
    text: &str,
    r: Rect,
    selected: bool,
) -> Entity {
    let root = commands
        .spawn((
            Node {
                width: Val::Px(r.width()),
                height: Val::Px(r.height()),
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                padding: UiRect::all(Val::Px(8.0)),
                overflow: Overflow::clip(),
                ..abs(r.min.x, r.min.y)
            },
            BackgroundColor(theme.color(&token::NOTE_BG)),
            BorderColor::all(theme.color(if selected {
                token::NOTE_BORDER_SELECTED
            } else {
                token::NOTE_BORDER
            })),
            ZIndex(-1),
            Pickable::IGNORE,
            ChildOf(canvas),
            Name::new("comment"),
        ))
        .id();
    commands.spawn((
        Text::new(text.to_string()),
        font(theme, TextRole::Body),
        TextColor(theme.color(&token::NOTE_TEXT)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(root),
    ));
    // The corner that resizes it.
    commands.spawn((
        Node {
            width: Val::Px(10.0),
            height: Val::Px(10.0),
            border_radius: BorderRadius::bottom_right(Val::Px(3.0)),
            ..abs(r.width() - 14.0, r.height() - 14.0)
        },
        BackgroundColor(theme.color(&token::NOTE_GRIP)),
        Pickable::IGNORE,
        ChildOf(root),
    ));
    root
}

impl SyncState {
    /// The category color token of a node, for the minimap.
    pub(crate) fn category_of(&self, id: &str) -> Option<&bevy::feathers::theme::ThemeToken> {
        self.infos.get(id).map(|i| &i.info.category.token)
    }

    /// The title a node shows.
    pub(crate) fn title_of(&self, id: &str) -> Option<String> {
        self.infos.get(id).map(|i| i.info.title.clone())
    }

    /// The name of a node's category.
    pub(crate) fn category_name(&self, id: &str) -> Option<String> {
        self.infos.get(id).map(|i| i.info.category.name.clone())
    }

    /// The library's description of a node's function.
    pub(crate) fn description(&self, id: &str) -> Option<String> {
        self.infos.get(id).and_then(|i| i.info.description.clone())
    }

    /// How many nodes are spawned (the bench and the tests count them).
    pub fn spawned_nodes(&self) -> usize {
        self.nodes.len()
    }
}

fn despawn_all(commands: &mut Commands, st: &mut SyncState) {
    for (_, n) in st.nodes.drain() {
        commands.entity(n.entity).despawn();
    }
    for e in st.retired.drain(..) {
        commands.entity(e).despawn();
    }
    for (_, w) in st.wires.drain() {
        commands.entity(w.entity).despawn();
    }
    for e in st.frames.drain(..) {
        commands.entity(e).despawn();
    }
    st.infos.clear();
    st.built = None;
    st.nodes_key = None;
    st.wires_key = None;
    st.frames_key = None;
}

/// A wire's visual: the node that covers its curve and the uniform it draws with.
struct WireSpec {
    a: Vec2,
    b: Vec2,
    color: LinearRgba,
    /// In canvas units.
    width: f32,
    look: WireLook,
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
        wire_uniform(
            Vec4::new(p0.x, p0.y, p3.x, p3.y),
            size,
            spec.width,
            geom::wire_tangent(spec.a, spec.b),
            Vec4::new(
                spec.color.red,
                spec.color.green,
                spec.color.blue,
                spec.color.alpha,
            ),
            spec.look,
        ),
    )
}

fn quant(r: Rect) -> [i32; 4] {
    let q = |v: f32| (v / 64.0).floor() as i32;
    [q(r.min.x), q(r.min.y), q(r.max.x), q(r.max.y)]
}

/// The zoom's bucket for what is drawn at a constant size on screen (a wire is 2 px at any zoom):
/// a step of about 20%, so that the wires are rewritten a few times in a zoom, not on every frame.
fn zoom_bucket(zoom: f32) -> i32 {
    (zoom.ln() / 0.2).round() as i32
}

/// The width of a wire in canvas units for 2 screen px at this zoom's bucket.
fn wire_width(zoom: f32) -> f32 {
    2.0 / (zoom_bucket(zoom) as f32 * 0.2).exp()
}

/// The nodes the pointer or the selection make live: their inline values are real controls. A
/// large selection is not (a hundred nodes with number inputs would be thousands of entities).
fn hot_set(c: &NodeCanvas, session: &Session) -> HashSet<String> {
    let mut set: HashSet<String> = HashSet::new();
    if session.selection.nodes.len() <= 6 {
        set.extend(session.selection.nodes.iter().cloned());
    }
    if let Some(h) = &c.hot_hover {
        set.insert(h.clone());
    }
    set
}

/// The border of a node box at rest, hovered, with a warning or an error.
fn border_color(theme: &PrismTheme, diag: u8, hovered: bool) -> Color {
    theme.color(match (diag, hovered) {
        (2, _) => token::STATUS_ERROR,
        (1, _) => token::STATUS_WARNING,
        (_, true) => token::NODE_BORDER_HOVER,
        _ => token::NODE_BORDER,
    })
}

/// Keeps the layout, the boxes and the wires in step with the model.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_canvas(
    mut commands: Commands,
    editor: Res<GraphEditor>,
    read_only_graph: Res<super::ReadOnlyGraph>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    theme: Option<Res<PrismTheme>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut canvases: Query<(&mut NodeCanvas, Option<&ComputedNode>)>,
    mut nodes: Query<&mut Node>,
    mut borders: Query<&mut BorderColor>,
    mut materials: ResMut<Assets<WireMaterial>>,
    previews: Option<Res<GraphPreviews>>,
    mut saved: ResMut<CanvasViews>,
    time: Option<Res<Time<Real>>>,
) {
    let Some(theme) = theme else { return };
    let fonts = &*theme;
    let sf = windows.single().map_or(1.0, Window::scale_factor);
    let (shader_editor, shader_previews) = (&editor, previews);
    for (mut c, computed) in &mut canvases {
        // A read-only canvas (the Dependencies page) shows a graph of its own: not the shader
        // graph editor's session, its library, its index or its previews.
        let read_only = c.read_only;
        let editor: &GraphEditor = if read_only {
            &read_only_graph.editor
        } else {
            shader_editor
        };
        let library: Option<&NodeLibrary> = if read_only { None } else { library.as_deref() };
        let index: Option<&PgraphIndex> = if read_only { None } else { index.as_deref() };
        let previews: Option<&GraphPreviews> = if read_only {
            None
        } else {
            shader_previews.as_deref()
        };
        if let Some(cn) = computed {
            // Physical px to the UI's logical px (what `Val::Px` and `UiTransform` use).
            // `inverse_scale_factor` is one over the render target's scale factor **times
            // `UiScale`** (checked at scale factor 2 with a `UiScale` of 1.5 by
            // `tests/node_canvas_pointer.rs`, prism-c9z.60: G5 divided by `UiScale` a second time
            // and the canvas believed its viewport smaller than it is).
            let s = cn.size() * cn.inverse_scale_factor;
            if s.x > 1.0 && s.y > 1.0 {
                c.sync.measured = true;
                if s != c.size {
                    c.size = s;
                }
            }
        }
        for e in std::mem::take(&mut c.sync.retired) {
            commands.entity(e).despawn();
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
                    saved.remember(&p, c.zoom, c.offset, &c.folds);
                }
                despawn_all(&mut commands, &mut c.sync);
                c.boxes.clear();
                c.groups.clear();
                c.comments.clear();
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
                c.groups.clear();
                c.comments.clear();
                c.wire_list.clear();
            }
            continue;
        };
        let canvas_e = c.canvas;
        // A different graph: forget what was drawn, remember the view of the one that goes.
        if c.path.as_deref() != Some(session.path.as_str()) {
            let c = &mut *c;
            if let Some(old) = c.path.take() {
                saved.remember(&old, c.zoom, c.offset, &c.folds);
            }
            despawn_all(&mut commands, &mut c.sync);
            c.path = Some(session.path.clone());
            c.motion.stop();
            match saved.get(&session.path) {
                Some(v) => {
                    c.zoom = v.zoom;
                    c.offset = v.offset;
                    c.folds = v.folds.clone();
                }
                None => {
                    c.sync.frame_all = true;
                    c.folds.clear();
                }
            }
        }
        let lib_gen = if read_only {
            read_only_graph.generation
        } else {
            library.map_or(0, |l| l.generation())
        };
        let idx_gen = index.map_or(0, |i| i.generation);
        let prev_gen = previews.as_ref().map_or(0, |p| p.generation);
        let folds_hash = {
            let mut v: Vec<(&String, u8)> = c.folds.iter().map(|(k, f)| (k, *f as u8)).collect();
            v.sort();
            let mut m: Vec<&String> = c.more.iter().collect();
            m.sort();
            hash_of(&(v, m))
        };
        // A Tidy in flight: every frame is a layout (the boxes between the old and new places).
        let now = time.as_ref().map_or(0.0, |t| t.elapsed_secs());
        let mut anim_t: Option<f32> = None;
        let mut anim_tick = 0u64;
        if let Some(a) = c.sync.anim.as_mut() {
            if session.revision != a.rev0 {
                let t0 = *a.t0.get_or_insert(now);
                let t = (now - t0) / TIDY_SECS;
                // (A stalled clock cannot hold it: at most 120 frames.)
                if t >= 1.0 || theme.reduce_motion || a.tick >= 120 {
                    c.sync.anim = None;
                } else {
                    a.tick += 1;
                    anim_tick = a.tick;
                    anim_t = Some(ease(t));
                }
            } else {
                a.waited += 1;
                if a.waited > 6 {
                    c.sync.anim = None;
                }
            }
        }
        let key = (
            session.path.clone(),
            session.revision,
            lib_gen,
            idx_gen,
            prev_gen ^ folds_hash ^ (anim_tick << 40),
        );
        let collapsed = c.collapsed();
        let rebuilt = c.sync.built.as_ref() != Some(&key);
        if rebuilt {
            let default_index = PgraphIndex::default();
            let env = if read_only {
                prism_inspector_core::graph::EditEnv {
                    library: read_only_graph.library.clone(),
                    ..Default::default()
                }
            } else {
                edit_env(editor, index.unwrap_or(&default_index), library)
            };
            let store = session.store(&env);
            let wires = wires_of(&session.graph);
            // The outputs that have a wire (for the fold to the connected ports).
            let used: HashSet<(String, String)> = wires
                .iter()
                .map(|w| (w.from.clone(), w.port.clone().unwrap_or_default()))
                .collect();
            let mut described: Vec<(NodeBox, NodeInfo)> =
                Vec::with_capacity(session.graph.nodes.len());
            for n in &session.graph.nodes {
                let ins = session.inputs_in(&n.id, &env, &store);
                let outs = session.outputs_in(&n.id, &env, &store);
                let selected = session.selection.nodes.contains(&n.id);
                let look = match &previews {
                    Some(p) => p.look(&session.path, &session.graph, n),
                    None => NodeLook {
                        eye: None,
                        slot: NodeSlot::Off,
                        size: ThumbSize::Small,
                        shape: ThumbShape::Quad,
                    },
                };
                let fold = c.folds.get(&n.id).copied().unwrap_or_default();
                described.push(node::describe(
                    session,
                    n,
                    &ins,
                    &outs,
                    &env.library,
                    selected,
                    &look,
                    fold,
                    c.more.contains(&n.id),
                    &used,
                ));
            }
            // Selected nodes are drawn last (on top) and hit first.
            described.sort_by_key(|(_, i)| i.selected);
            let index_of: HashMap<&str, usize> = described
                .iter()
                .enumerate()
                .map(|(i, (b, _))| (b.id.as_str(), i))
                .collect();
            let mut wire_list = Vec::new();
            for w in wires {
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
            let mut boxes = Vec::with_capacity(described.len());
            c.sync.infos.clear();
            for (b, info) in described {
                let sig = hash_of(&format!("{info:?}{}", b.size.y));
                let values = hash_of(&format!("{:?}", info.pill.0));
                c.sync
                    .infos
                    .insert(b.id.clone(), InfoEntry { info, sig, values });
                boxes.push(b);
            }
            if let (Some(t), Some(a)) = (anim_t, c.sync.anim.as_ref()) {
                for b in &mut boxes {
                    if let Some(from) = a.from.get(&b.id) {
                        b.pos = from.lerp(b.pos, t);
                    }
                }
            }
            c.boxes = boxes;
            c.wire_list = wire_list;
            c.sync.infos_gen += 1;
            c.sync.built = Some(key);
            c.sync.nodes_key = None;
        }
        // The nodes the view reaches: spawned, rebuilt when what they show changes, moved when
        // only their position did; the others do not exist (§7.1, the author's budget).
        let hot = hot_set(&c, session);
        let vis = geom::visible(c.size, c.zoom, c.offset);
        let grow = vis.size() * 0.1;
        let reach = Rect::from_corners(vis.min - grow, vis.max + grow);
        let atlas_gen = previews.as_ref().map_or(0, |p| p.generation);
        let hover_node = c.hover.node().map(str::to_string);
        let nodes_key = hash_of(&(
            c.sync.built.clone(),
            quant(reach),
            collapsed,
            {
                let mut h: Vec<&String> = hot.iter().collect();
                h.sort();
                h.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(",")
            },
            atlas_gen,
            hover_node.clone(),
        ));
        if c.sync.nodes_key != Some(nodes_key) {
            let NodeCanvas { boxes, sync, .. } = &mut *c;
            sync.nodes_key = Some(nodes_key);
            let shadows = boxes.len() <= node::SHADOW_MAX_NODES;
            let mut seen: HashSet<&str> = HashSet::new();
            let atlas = previews.as_ref().and_then(|p| p.image());
            for b in boxes.iter() {
                let Some(entry) = sync.infos.get(&b.id) else {
                    continue;
                };
                let info = &entry.info;
                if b.rect(collapsed).intersect(reach).is_empty() {
                    continue;
                }
                seen.insert(b.id.as_str());
                // Live controls and the thumbnail's buttons exist only on a hot node that has
                // something to show for it.
                let is_hot = !collapsed
                    && hot.contains(&b.id)
                    && (!info.controls.is_empty() || info.preview.is_picture());
                let hovered = hover_node.as_deref() == Some(b.id.as_str());
                // A hot node's controls are live and keep their own values; the others show them
                // as text, so a value that changed is a new box.
                let sig = hash_of(&(
                    entry.sig,
                    collapsed,
                    is_hot,
                    if is_hot { 0 } else { entry.values },
                    shadows,
                ));
                match sync.nodes.get_mut(&b.id) {
                    Some(e) if e.sig == sig => {
                        if e.pos != b.pos
                            && let Ok(mut n) = nodes.get_mut(e.entity)
                        {
                            n.left = Val::Px(b.pos.x);
                            n.top = Val::Px(b.pos.y);
                            e.pos = b.pos;
                        }
                        if e.hovered != hovered {
                            e.hovered = hovered;
                            if let Ok(mut bc) = borders.get_mut(e.entity) {
                                *bc = BorderColor::all(border_color(fonts, info.diag, hovered));
                            }
                        }
                    }
                    old => {
                        if let Some(e) = old {
                            // One more frame on screen (see `SyncState::retired`), no longer a
                            // node of the graph for the lookups.
                            commands.entity(e.entity).remove::<NodeView>();
                            sync.retired.push(e.entity);
                        }
                        let spawned = node::spawn_node(
                            &mut commands,
                            fonts,
                            canvas_e,
                            b,
                            info,
                            collapsed,
                            is_hot,
                            hovered,
                            atlas,
                            shadows,
                        );
                        sync.nodes.insert(
                            b.id.clone(),
                            NodeEntry {
                                entity: spawned.root,
                                sig,
                                pos: b.pos,
                                hovered,
                            },
                        );
                    }
                }
            }
            let gone: Vec<String> = sync
                .nodes
                .keys()
                .filter(|k| !seen.contains(k.as_str()))
                .cloned()
                .collect();
            for k in gone {
                if let Some(e) = sync.nodes.remove(&k) {
                    commands.entity(e.entity).despawn();
                }
            }
        }
        // Group frames and sticky notes: derived from the graph, redrawn when it changes.
        let fkey = (
            session.path.clone(),
            session.revision,
            collapsed,
            lib_gen ^ (anim_tick << 40),
        );
        if c.sync.frames_key.as_ref() != Some(&fkey) {
            c.sync.frames_key = Some(fkey);
            // (They stay for one more frame, like a rebuilt node: Bevy draws a spawned box one
            // frame late, and a frame that vanished for one frame blinked on every selection.)
            let old = std::mem::take(&mut c.sync.frames);
            c.sync.retired.extend(old);
            let mut groups = Vec::new();
            let mut spawned = Vec::new();
            for (i, g) in session.graph.groups.iter().enumerate() {
                let Some(rect) = geom::group_rect(&c.boxes, &g.nodes, collapsed) else {
                    continue;
                };
                let selected = session.selection.group == Some(i);
                spawned.push(spawn_group(
                    &mut commands,
                    fonts,
                    canvas_e,
                    g,
                    rect,
                    selected,
                ));
                groups.push(GroupFrame {
                    index: i,
                    rect,
                    members: g.nodes.clone(),
                });
            }
            let mut comments = Vec::new();
            for (i, n) in session.graph.comments.iter().enumerate() {
                let rect = Rect::from_corners(
                    Vec2::new(n.at.0, n.at.1),
                    Vec2::new(n.at.0 + n.size.0, n.at.1 + n.size.1),
                );
                let selected = session.selection.comment == Some(i);
                spawned.push(spawn_comment(
                    &mut commands,
                    fonts,
                    canvas_e,
                    &n.text,
                    rect,
                    selected,
                ));
                comments.push(rect);
            }
            c.groups = groups;
            c.comments = comments;
            c.sync.frames = spawned;
        }
        // The wires that touch the view.
        let moving = match &c.gesture {
            Gesture::Wire { moving, .. } => moving.clone(),
            _ => None,
        };
        let vis_w = Rect::from_corners(vis.min - Vec2::splat(160.0), vis.max + Vec2::splat(160.0));
        let sel_hash = hash_of(&(
            session.selection.wires.iter().collect::<Vec<_>>(),
            session.selection.nodes.iter().collect::<Vec<_>>(),
        ));
        let look_hash = hash_of(&(
            zoom_bucket(c.zoom),
            theme.reduce_motion,
            c.flow_all,
            c.hover.wire().cloned(),
            c.cut_hits.iter().collect::<Vec<_>>(),
            session.animated.iter().collect::<Vec<_>>(),
        ));
        let wkey: WiresKey = (
            session.revision,
            collapsed,
            moving.clone(),
            quant(vis_w),
            sel_hash,
            look_hash,
        );
        if c.sync.wires_key.as_ref() != Some(&wkey) || rebuilt {
            c.sync.wires_key = Some(wkey);
            let mut live: HashSet<Target> = HashSet::new();
            let list = c.wire_list.clone();
            let focus = !session.selection.nodes.is_empty();
            let hovered_wire = c.hover.wire().cloned();
            let width = wire_width(c.zoom);
            let mut flowing = 0usize;
            for w in &list {
                if moving.as_ref() == Some(&w.to) {
                    continue;
                }
                let a = c.boxes[w.from_at.0].output_at(w.from_at.1, collapsed);
                let b = c.boxes[w.to_at.0].input_at(w.to_at.1, collapsed);
                if geom::wire_bounds(a, b, 4.0).intersect(vis_w).is_empty() {
                    continue;
                }
                live.insert(w.to.clone());
                let selected = session.selection.wires.contains(&w.to);
                let hovered = hovered_wire.as_ref() == Some(&w.to);
                let cut = c.cut_hits.contains(&w.to);
                // The wires of the selected nodes brighten and the rest dim while there is a
                // selection (§4.3 "focus").
                let touches = session.selection.nodes.contains(&w.from.node)
                    || session.selection.nodes.contains(&w.to.node);
                let (mut col, mut alpha, mut wwidth) = (type_color(fonts, w.ty), 0.85, width);
                if focus && !selected {
                    alpha = if touches { 1.0 } else { 0.55 };
                    if touches {
                        wwidth = width * 1.2;
                    }
                }
                if hovered {
                    alpha = 1.0;
                    wwidth = width * 1.5;
                }
                if selected {
                    col = fonts.color(&token::ACCENT_GRAPH);
                    alpha = 1.0;
                    wwidth = width * 1.5;
                }
                if cut {
                    col = fonts.color(&token::WIRE_CUT);
                    alpha = 1.0;
                    wwidth = width * 1.5;
                }
                // Dashes travel along the wires whose value changes in time (`Compiled::animated`)
                // or all of them with "show data flow": free on the CPU (the shader reads
                // `globals.time`), at most 120 at once, and still under `reduce_motion`.
                let animated = c.flow_all || session.animated.contains(&w.from.node);
                // A wire into or out of a muted node is dashed (§4.3): the value only passes.
                let muted = [&w.from.node, &w.to.node]
                    .iter()
                    .any(|n| session.graph.node(n).is_some_and(|n| n.mute));
                let look = if muted {
                    WireLook::Dashed
                } else if !animated {
                    WireLook::Solid
                } else if theme.reduce_motion || flowing >= MAX_FLOWING {
                    WireLook::Dashed
                } else {
                    flowing += 1;
                    WireLook::Flow
                };
                let show_badge = w.badge.is_some() && (hovered || selected || c.zoom >= 1.25);
                let spec = WireSpec {
                    a,
                    b,
                    color: col.to_linear().with_alpha(alpha),
                    width: wwidth,
                    look,
                };
                let hash = hash_of(&(
                    (a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits()),
                    (alpha.to_bits(), wwidth.to_bits()),
                    selected,
                    hovered,
                    cut,
                    w.ty,
                    show_badge,
                    look as u8,
                ));
                let badge = show_badge.then_some(w.badge.as_deref()).flatten();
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
                    respawn_badge(&mut commands, fonts, e.entity, &spec, badge);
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
                respawn_badge(&mut commands, fonts, entity, &spec, badge);
                c.sync
                    .wires
                    .insert(w.to.clone(), WireEntry { entity, hash });
            }
            c.sync.flowing = flowing;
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
        let sized = c.sync.measured || computed.is_none();
        if c.size.x > 1.0
            && sized
            && let Some(ids) = c.sync.frame_nodes.take()
        {
            let r = geom::bounds_of(c.boxes.iter().filter(|b| ids.contains(&b.id)), false);
            if let Some(r) = r {
                // Centered, at a zoom where the node can be read (not below 0.6).
                let (z, _) = geom::frame(r, c.size, 120.0, c.max_zoom);
                let z = z.max(0.6);
                let size = c.size;
                c.set_view(z, size * 0.5 - r.center() * z);
            }
        }
        if c.sync.frame_all && c.size.x > 1.0 && sized {
            c.sync.frame_all = false;
            if let Some(r) = geom::bounds_of(c.boxes.iter(), false) {
                let (z, o) = geom::frame(r, c.size, 40.0, c.max_zoom);
                // A canvas that must stay readable does not zoom out below its floor: what does
                // not fit is reached by panning (the minimap shows where), and the graph starts
                // at the top left corner, where its first nodes are.
                let (z, o) = if z < c.min_fit_zoom {
                    let z = c.min_fit_zoom.min(c.max_zoom);
                    let clipped = r.width() * z > c.size.x || r.height() * z > c.size.y;
                    let o = if clipped {
                        Vec2::splat(24.0) - r.min * z
                    } else {
                        c.size * 0.5 - r.center() * z
                    };
                    (z, o)
                } else {
                    (z, o)
                };
                c.set_view(z, o);
            }
        }
    }
}

/// Tells the previews whether the canvas is open and which nodes it shows: those whose boxes touch
/// the view (a quarter of it more on every side, so a small pan does not compile), the selection
/// first and then the nearest to the center. Nothing is shown while the nodes are collapsed to
/// their title bars.
pub(crate) fn report_previews(
    canvases: Query<&NodeCanvas>,
    editor: Res<GraphEditor>,
    mut sent_active: Local<Option<bool>>,
    mut sent_view: Local<Option<(String, u64)>>,
    mut out: MessageWriter<PreviewCommand>,
) {
    // (A read-only canvas shows the dependency graph: it has no previews.)
    let Some(c) = canvases.iter().find(|c| !c.read_only) else {
        return;
    };
    let session = editor.current();
    let active = c.active && session.is_some();
    if *sent_active != Some(active) {
        *sent_active = Some(active);
        out.write(PreviewCommand::SetActive(active));
    }
    let (Some(session), true) = (session, active) else {
        return;
    };
    if c.size.x < 1.0 || c.size.y < 1.0 || c.path.as_deref() != Some(session.path.as_str()) {
        return;
    }
    let mut ids: Vec<&str> = Vec::new();
    if !c.collapsed() {
        let view = geom::visible(c.size, c.zoom, c.offset);
        let grow = view.size() * 0.25;
        let view = Rect::from_corners(view.min - grow, view.max + grow);
        let center = view.center();
        let mut seen: Vec<(bool, f32, &str)> = c
            .boxes
            .iter()
            .filter(|b| b.fold != Fold::Title && !b.rect(false).intersect(view).is_empty())
            .map(|b| {
                (
                    !session.selection.nodes.contains(&b.id),
                    b.rect(false).center().distance(center),
                    b.id.as_str(),
                )
            })
            .collect();
        seen.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.2.cmp(b.2))
        });
        ids = seen.into_iter().map(|s| s.2).collect();
    }
    // The list is compared as a hash, and only built (as strings) when it changed.
    let key = hash_of(&ids);
    if sent_view
        .as_ref()
        .is_none_or(|(p, k)| *p != session.path || *k != key)
    {
        out.write(PreviewCommand::SetView {
            path: session.path.clone(),
            nodes: ids.iter().map(|s| s.to_string()).collect(),
        });
        *sent_view = Some((session.path.clone(), key));
    }
}

/// The badge of a converted wire: a small label at the middle of the curve (the node's children),
/// shown on hover, on selection and from zoom 1.25 (§4.3), so a graph of 70 wires has no 70 pills.
fn respawn_badge(
    commands: &mut Commands,
    theme: &PrismTheme,
    wire: Entity,
    spec: &WireSpec,
    badge: Option<&str>,
) {
    commands.entity(wire).despawn_children();
    let Some(text) = badge else { return };
    let pad = 16.0 + spec.width;
    let lo = geom::wire_bounds(spec.a, spec.b, pad).min;
    let mid = geom::wire_point(spec.a, spec.b, 0.5) - lo;
    let w = node::text_w(text, 11.0, true) + 8.0;
    commands.spawn((
        Text::new(text.to_string()),
        font(theme, TextRole::MonoSmall),
        TextColor(theme.color(&token::CARD_TEXT)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        Node {
            padding: UiRect::axes(Val::Px(4.0), Val::Px(1.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..abs(mid.x - w * 0.5, mid.y - 8.0)
        },
        BackgroundColor(theme.color(&token::CARD_BG)),
        BorderColor::all(theme.color(&token::BORDER_DEFAULT)),
        Pickable::IGNORE,
        ChildOf(wire),
    ));
}

/// A line of a pool at a view-space rectangle, rotated: a guide or a segment of the cut stroke.
fn line_node(a: Vec2, b: Vec2, thick: f32) -> (Node, UiTransform) {
    let len = a.distance(b).max(1.0);
    let mid = (a + b) * 0.5;
    let angle = (b - a).y.atan2((b - a).x);
    (
        Node {
            width: Val::Px(len),
            height: Val::Px(thick),
            ..abs(mid.x - len * 0.5, mid.y - thick * 0.5)
        },
        UiTransform::from_rotation(Rot2::radians(angle)),
    )
}

/// The pan and zoom transform, the grid, the marquee, the ghost wire, the guides, the cut stroke
/// and the ports that light up while a wire is dragged or the pointer is over them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_overlays(
    mut commands: Commands,
    mut canvases: Query<(Entity, &mut NodeCanvas)>,
    mut transforms: Query<&mut UiTransform, Without<PortDot>>,
    mut nodes: Query<&mut Node>,
    mut dots: Query<(
        &PortDot,
        &mut BackgroundColor,
        &mut BorderColor,
        &mut UiTransform,
    )>,
    mut grids: ResMut<Assets<GridMaterial>>,
    mut materials: ResMut<Assets<WireMaterial>>,
    theme: Option<Res<PrismTheme>>,
    mut saved: ResMut<CanvasViews>,
) {
    let Some(theme) = theme else { return };
    let theme = &*theme;
    for (viewport, mut c) in &mut canvases {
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
            if let Some(p) = c.path.clone() {
                saved.remember(&p, zoom, offset, &c.folds);
            }
            let u = GridUniform {
                view: Vec4::new(offset.x, offset.y, zoom, 24.0),
                size: Vec4::new(size.x, size.y, 0.0, 0.0),
                background: linear_vec4(theme.color(&token::SURFACE_CANVAS)),
                dot: linear_vec4(theme.color(&token::CANVAS_DOT)),
                major: linear_vec4(theme.color(&token::CANVAS_DOT_MAJOR)),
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
                        color: type_color(theme, *ty).to_linear().with_alpha(0.9),
                        width: wire_width(c.zoom) * 1.5,
                        look: WireLook::Solid,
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
        // The smart guides: at most six lines from a pool, spawned on the first use, hidden when
        // idle (an idle canvas does nothing here but compare two empty lists).
        if c.sync.guides_drawn != c.guides {
            let guides = c.guides.clone();
            while c.sync.guide_pool.len() < guides.len().min(geom::MAX_GUIDES) {
                let canvas = c.canvas;
                let e = commands
                    .spawn((
                        Node {
                            display: Display::None,
                            position_type: PositionType::Absolute,
                            ..default()
                        },
                        BackgroundColor(theme.color(&token::ACCENT_GRAPH)),
                        ZIndex(4),
                        Pickable::IGNORE,
                        ChildOf(canvas),
                        Name::new("smart guide"),
                    ))
                    .id();
                c.sync.guide_pool.push(e);
            }
            // A guide is 1 screen px thick whatever the zoom.
            let thick = 1.0 / c.zoom;
            for (i, e) in c.sync.guide_pool.iter().enumerate() {
                let Ok(mut n) = nodes.get_mut(*e) else {
                    continue;
                };
                match guides.get(i) {
                    Some(g) => {
                        n.display = Display::Flex;
                        if g.vertical {
                            n.left = Val::Px(g.at - thick * 0.5);
                            n.top = Val::Px(g.from);
                            n.width = Val::Px(thick);
                            n.height = Val::Px((g.to - g.from).max(1.0));
                        } else {
                            n.left = Val::Px(g.from);
                            n.top = Val::Px(g.at - thick * 0.5);
                            n.width = Val::Px((g.to - g.from).max(1.0));
                            n.height = Val::Px(thick);
                        }
                    }
                    None => n.display = Display::None,
                }
            }
            c.sync.guides_drawn = guides;
        }
        // The cut stroke: one rotated bar per segment of the path, in view space.
        let cut_now = if matches!(c.gesture, Gesture::Cut) {
            (c.cut.len(), c.pointer)
        } else {
            (0, Vec2::ZERO)
        };
        if c.sync.cut_drawn != cut_now {
            c.sync.cut_drawn = cut_now;
            let mut pts = c.cut.clone();
            if matches!(c.gesture, Gesture::Cut) {
                pts.push(c.pointer);
            }
            let segments = pts.len().saturating_sub(1);
            let viewport = Some(viewport);
            while c.sync.cut_pool.len() < segments {
                if let Some(vp) = viewport {
                    let e = commands
                        .spawn((
                            Node {
                                position_type: PositionType::Absolute,
                                ..default()
                            },
                            BackgroundColor(theme.color(&token::WIRE_CUT)),
                            ZIndex(6),
                            Pickable::IGNORE,
                            ChildOf(vp),
                            Name::new("cut stroke"),
                        ))
                        .id();
                    c.sync.cut_pool.push(e);
                } else {
                    break;
                }
            }
            for (i, e) in c.sync.cut_pool.clone().into_iter().enumerate() {
                if i < segments {
                    let (node, t) = line_node(pts[i], pts[i + 1], 2.0);
                    commands.entity(e).insert((node, t));
                } else {
                    commands.entity(e).despawn();
                }
            }
            c.sync.cut_pool.truncate(segments);
        }
        // The ports a dragged wire can go to are bright; the others fade. A hovered port grows.
        let dragging = match &c.gesture {
            Gesture::Wire { ty, .. } => Some(*ty),
            _ => None,
        };
        let hover = c.hover.clone();
        let hover_changed = c.sync.hover_drawn != hover;
        if dragging.is_some() || c.sync.highlighted || hover_changed {
            c.sync.hover_drawn = hover.clone();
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
            let canvas_bg = theme.color(&token::SURFACE_CANVAS);
            for (d, mut bgc, mut border, mut tr) in &mut dots {
                // While a wire is dragged the fit ports glow, the others dim to 35% (§4.3).
                let tint = |c: Color| match dragging {
                    Some(_) if d.input => {
                        if ok.contains(&(d.node.as_str(), d.port.as_str())) {
                            c.lighter(0.25)
                        } else {
                            c.with_alpha(0.35)
                        }
                    }
                    Some(_) => c.with_alpha(0.5),
                    None => c,
                };
                let want = tint(d.rest);
                // A filled glyph takes its color on the fill, a ring on its border.
                if d.ring {
                    let b = BorderColor::all(want);
                    if *border != b {
                        *border = b;
                    }
                    if bgc.0 != canvas_bg {
                        bgc.0 = canvas_bg;
                    }
                } else if !matches!(d.shape, PortShape::Half)
                    && !matches!(d.shape, PortShape::Frame | PortShape::Diamond)
                    && bgc.0 != want
                {
                    bgc.0 = want;
                }
                // The port under the pointer grows 20% (§4.4).
                let hovered = matches!(&hover, Hover::Port { node, port, input }
                    if *node == d.node && *port == d.port && *input == d.input);
                let s = if hovered { 1.2 } else { 1.0 };
                if tr.scale != Vec2::splat(s) {
                    tr.scale = Vec2::splat(s);
                }
            }
            c.sync.highlighted = dragging.is_some();
        }
    }
}
