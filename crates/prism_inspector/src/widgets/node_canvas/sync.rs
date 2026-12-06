//! Draws the model: the systems that keep the node boxes, the wires, the grid, the marquee and the
//! ghost wire in step with the [`GraphEditor`] and the view. All of it is derived data: a box is
//! rebuilt when its signature changes, a wire when its ends or color change, and a wire that is
//! off screen does not exist.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use bevy::color::Luminance;
use bevy::feathers::theme::ThemeToken;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiTransform};
use bevy::window::PrimaryWindow;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{
    Control, ControlKind, ControlTarget, GraphEditor, GraphPreviews, NodeLook, NodeSlot,
    PgraphIndex, PreviewCommand, Session, Source, Target, ThumbShape, ThumbSize, edit_env,
    node_controls, wires_of,
};
use prism_nodes::edit::{Accepts, InPort, short_ty};
use prism_nodes::{Lit, Node as GNode, Op, Ty, Wire};

use super::controls::{shape, spawn_control};
use super::geom::{self, NODE_W, NodeBox, PortView};
use super::wire::{GridMaterial, GridUniform, WireMaterial, WireUniform};
use super::{
    Gesture, GroupFrame, NodeBody, NodeCanvas, NodeView, PortDot, PortRow, WireInfo, WireView,
    type_color,
};
use crate::theme::{PrismTheme, TextRole, token};
use crate::widgets::style::InspectorFonts;

/// What the canvas remembers of what it spawned.
#[derive(Default)]
pub(crate) struct SyncState {
    /// `(path, revision, library generation, index generation)` the layout was built for.
    built: Option<(String, u64, u64, u64, u64)>,
    nodes: HashMap<String, NodeEntry>,
    wires: HashMap<Target, WireEntry>,
    wires_key: Option<WiresKey>,
    view_applied: Option<(f32, Vec2, Vec2)>,
    grid: Option<Handle<GridMaterial>>,
    collapsed: bool,
    ghost: Option<Entity>,
    ghost_hash: u64,
    highlighted: bool,
    /// The entities of the group frames and sticky notes, and what they were drawn for.
    frames: Vec<Entity>,
    frames_key: Option<(String, u64, bool, u64)>,
    /// Frame the whole graph on the next sync that knows the viewport's size.
    pub(crate) frame_all: bool,
    /// Frame these nodes on the next sync that has their boxes.
    pub(crate) frame_nodes: Option<Vec<String>>,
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
    /// The category's color token (the header tints it over `surface.high`).
    header: ThemeToken,
    selected: bool,
    /// 0 clean, 1 warning, 2 error.
    diag: u8,
    inputs: Vec<InRow>,
    outputs: Vec<(String, Option<Ty>)>,
    value: Option<(String, Option<[f32; 4]>)>,
    /// Controls drawn inside the box (their values are not part of what the box shows).
    controls: Vec<BoxControl>,
    /// Ports that have a problem.
    bad_ports: Vec<String>,
    /// The preview's eye in the title bar (`None`: the node has no value), open or closed.
    eye: Option<bool>,
    /// What the slot under the ports shows.
    preview: PreviewInfo,
}

/// What a node box shows under its ports for its preview (part of the box's signature).
#[derive(Debug, Clone, PartialEq)]
enum PreviewInfo {
    /// No slot.
    Off,
    /// Wanted, not drawn yet.
    Pending { large: bool, sphere: bool },
    /// The tile: its rectangle in the atlas image (pixels).
    Tile {
        rect: [i32; 4],
        large: bool,
        sphere: bool,
    },
    /// No thumbnail, and why.
    Why(String),
}

impl PreviewInfo {
    fn of(look: &NodeLook) -> Self {
        let (large, sphere) = (
            look.size == ThumbSize::Large,
            look.shape == ThumbShape::Sphere,
        );
        match &look.slot {
            NodeSlot::Off => PreviewInfo::Off,
            NodeSlot::Pending => PreviewInfo::Pending { large, sphere },
            NodeSlot::Tile { rect } => PreviewInfo::Tile {
                rect: [
                    rect.min.x as i32,
                    rect.min.y as i32,
                    rect.max.x as i32,
                    rect.max.y as i32,
                ],
                large,
                sphere,
            },
            NodeSlot::Unavailable(why) => PreviewInfo::Why(why.clone()),
        }
    }

    /// The side of the picture (canvas units), when there is one.
    fn side(&self) -> Option<f32> {
        match self {
            PreviewInfo::Pending { large, .. } | PreviewInfo::Tile { large, .. } => {
                Some(if *large {
                    ThumbSize::Large.logical_px()
                } else {
                    ThumbSize::Small.logical_px()
                })
            }
            _ => None,
        }
    }

    /// The slot's size, `None` when there is none.
    fn slot_size(&self) -> Option<Vec2> {
        match self {
            PreviewInfo::Off => None,
            PreviewInfo::Why(_) => Some(Vec2::new(NODE_W - 16.0, 40.0)),
            _ => self.side().map(Vec2::splat),
        }
    }
}

/// Where a control sits in the box.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Slot {
    /// On the input row `i`, at the right.
    Row(usize),
    /// On the first row, at the left (the value of a `Const`).
    Value,
    /// On the row `k` under the ports.
    Extra(usize),
}

/// A control in a node box.
#[derive(Clone)]
struct BoxControl {
    control: Control,
    slot: Slot,
}

impl std::fmt::Debug for BoxControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The shape, not the value: a number being dragged is not a new box.
        write!(
            f,
            "{:?}{:?}{}",
            self.control.target,
            self.slot,
            shape(&self.control)
        )
    }
}

#[derive(Debug, Clone)]
struct InRow {
    name: String,
    ty: Option<Ty>,
    text: String,
    dim: bool,
    /// A control sits on this row (the text is only the port's name).
    has_control: bool,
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

/// The category of a node (§4.2): the token whose hue tints its header.
fn header_color(op: &Op) -> ThemeToken {
    match op {
        o if o.is_output() => token::CATEGORY_OUTPUT,
        Op::Property(_) | Op::Const(_) => token::CATEGORY_CONSTANT,
        Op::Input(_)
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
        | Op::AmbientInput(_) => token::CATEGORY_INPUT,
        Op::Call(_) | Op::Subgraph(_) => token::CATEGORY_SUBGRAPH,
        Op::StaticSwitch(_) | Op::StaticSwitchEnum(_) | Op::Varying | Op::Reroute => {
            token::CATEGORY_FLOW
        }
        o if o.sample().is_some() => token::CATEGORY_TEXTURE,
        _ => token::CATEGORY_MATH,
    }
}

fn hash_of<T: Hash>(t: &T) -> u64 {
    let mut h = DefaultHasher::new();
    t.hash(&mut h);
    h.finish()
}

/// The layout and the visuals' data of one node.
fn describe(
    s: &Session,
    node: &GNode,
    ins: &[InPort],
    outs: &[prism_nodes::edit::OutPort],
    lib: &prism_nodes::NodeLibrary,
    selected: bool,
    look: &NodeLook,
) -> (NodeBox, NodeInfo) {
    let inputs: Vec<&InPort> = ins.iter().filter(|p| !p.hidden).collect();
    let rows = inputs.len().max(outs.len());
    // The controls the box has room for: a number or a color on the row of its input, the value
    // of a `Const` on the first row (a vector under the ports), the mask, the condition and the
    // property on a row of their own.
    let mut controls: Vec<BoxControl> = Vec::new();
    let mut extra = 0;
    for c in node_controls(s, &node.id, ins) {
        let slot = match (&c.target, &c.kind) {
            (
                ControlTarget::Input { port, .. },
                ControlKind::Number { .. } | ControlKind::Color { .. },
            ) => inputs.iter().position(|p| &p.name == port).map(Slot::Row),
            (
                ControlTarget::Const { .. },
                ControlKind::Number { .. } | ControlKind::Color { .. } | ControlKind::Bool { .. },
            ) => Some(Slot::Value),
            (
                ControlTarget::Const { .. }
                | ControlTarget::Mask { .. }
                | ControlTarget::Condition { .. }
                | ControlTarget::Property { .. },
                ControlKind::Vec { .. } | ControlKind::Text { .. } | ControlKind::Choice { .. },
            ) => {
                extra += 1;
                Some(Slot::Extra(extra - 1))
            }
            _ => None,
        };
        if let Some(slot) = slot {
            controls.push(BoxControl { control: c, slot });
        }
    }
    let preview = PreviewInfo::of(look);
    let base_rows = rows + extra;
    let slot = preview.slot_size();
    let slot_top = geom::HEADER_H + base_rows.max(1) as f32 * geom::ROW_H;
    let mut b = NodeBox {
        id: node.id.clone(),
        pos: Vec2::new(node.at.0, node.at.1),
        size: Vec2::new(
            NODE_W,
            geom::node_height(base_rows, false) + slot.map_or(0.0, |s| s.y + 4.0),
        ),
        eye: look
            .eye
            .map(|_| Vec2::new(NODE_W - geom::EYE_FROM_RIGHT, geom::HEADER_H * 0.5)),
        thumb: slot.map(|s| {
            Rect::from_corners(
                Vec2::new(8.0, slot_top + 2.0),
                Vec2::new(8.0 + s.x, slot_top + 2.0 + s.y),
            )
        }),
        inputs: Vec::new(),
        outputs: Vec::new(),
    };
    let mut info_in = Vec::new();
    for (i, p) in inputs.iter().enumerate() {
        let port = node.inputs.get(&p.name);
        let has_control = controls.iter().any(|c| c.slot == Slot::Row(i));
        let (text, dim, ty) = match port.map(|x| &x.wire) {
            Some(Wire::From(..)) => (p.name.clone(), false, None),
            _ if has_control => (p.name.clone(), false, None),
            Some(Wire::Const(l)) => (format!("{} = {}", p.name, lit_text(l)), false, Some(l.ty())),
            None => match &p.default {
                Some(d) => (format!("{} = {}", p.name, lit_text(d)), true, None),
                None => (p.name.clone(), true, None),
            },
        };
        let ty = match port.map(|x| &x.wire) {
            Some(Wire::Const(l)) => Some(l.ty()),
            _ => ty,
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
            has_control,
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
    let here = || {
        s.diagnostics
            .iter()
            .filter(|d| d.node.as_deref() == Some(node.id.as_str()))
    };
    let diag = here()
        .map(|d| if d.is_error() { 2 } else { 1 })
        .max()
        .unwrap_or(0);
    let mut bad_ports: Vec<String> = here().filter_map(|d| d.port.clone()).collect();
    bad_ports.sort();
    bad_ports.dedup();
    let value = match &node.op {
        // A constant that has a control inside the box shows no text of its own.
        Op::Const(_)
            if controls
                .iter()
                .any(|c| matches!(c.control.target, ControlTarget::Const { .. })) =>
        {
            None
        }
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
        controls,
        bad_ports,
        eye: look.eye,
        preview,
    };
    (b, info)
}

/// The canvas's text: the density does not scale it (the canvas has its own zoom).
fn font(theme: &PrismTheme, role: TextRole) -> TextFont {
    theme.text_fixed(role)
}

/// A color as the linear `Vec4` the canvas shaders take.
fn linear_vec4(c: Color) -> Vec4 {
    let l = c.to_linear();
    Vec4::new(l.red, l.green, l.blue, l.alpha)
}

/// A node header's fill: the category color at about 38% over `surface.high` (§4.2).
fn header_fill(theme: &PrismTheme, category: &ThemeToken) -> Color {
    use bevy::color::Mix;
    theme
        .color(&token::SURFACE_HIGH)
        .mix(&theme.color(category), 0.38)
}

/// Width of a number or color control on an input row.
const CONTROL_W: f32 = 78.0;

/// Marks the badge of a node that has a problem.
#[derive(Component)]
pub struct NodeBadge;

/// Spawns the controls of a node inside its body (under the title bar).
fn place_controls(commands: &mut Commands, body: Entity, info: &NodeInfo) {
    let rows = info.inputs.len().max(info.outputs.len());
    for bc in &info.controls {
        // Position in the box (canvas units), then relative to the body.
        let (x, y, w) = match bc.slot {
            Slot::Row(i) => (
                NODE_W - 8.0 - CONTROL_W,
                geom::row_y(i) - geom::ROW_H * 0.5,
                CONTROL_W,
            ),
            Slot::Value => (8.0, geom::row_y(0) - geom::ROW_H * 0.5, 100.0),
            Slot::Extra(k) => (
                8.0,
                geom::HEADER_H + (rows.max(1) + k) as f32 * geom::ROW_H,
                NODE_W - 16.0,
            ),
        };
        let holder = commands
            .spawn((
                Node {
                    width: Val::Px(w),
                    height: Val::Px(geom::ROW_H),
                    align_items: AlignItems::Center,
                    ..abs(x - BORDER, y - geom::HEADER_H)
                },
                ChildOf(body),
            ))
            .id();
        spawn_control(commands, holder, &bc.control);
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
    theme: &InspectorFonts,
    canvas: Entity,
    b: &NodeBox,
    info: &NodeInfo,
    collapsed: bool,
    atlas: Option<&Handle<Image>>,
) -> (Entity, Entity) {
    let border = theme.color(match (info.selected, info.diag) {
        (_, 2) => token::STATUS_ERROR,
        (true, _) => token::ACCENT_GRAPH,
        (_, 1) => token::STATUS_WARNING,
        _ => token::NODE_BORDER,
    });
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
            BackgroundColor(theme.color(&token::NODE_BODY)),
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
            BackgroundColor(header_fill(theme, &info.header)),
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        Text::new(info.title.clone()),
        font(theme, TextRole::BodyStrong),
        TextColor(theme.color(&token::NODE_TITLE)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        abs(8.0, 4.0),
        Pickable::IGNORE,
        ChildOf(header),
    ));
    // A badge on the title bar when the node has a problem: red for an error, amber for a warning.
    if info.diag > 0 {
        let (color, glyph) = if info.diag == 2 {
            (theme.color(&token::STATUS_ERROR), "!")
        } else {
            (theme.color(&token::STATUS_WARNING), "!")
        };
        let badge = commands
            .spawn((
                NodeBadge,
                Node {
                    width: Val::Px(16.0),
                    height: Val::Px(16.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border_radius: BorderRadius::MAX,
                    ..abs(
                        NODE_W - BORDER * 2.0 - 22.0 - if info.eye.is_some() { 24.0 } else { 0.0 },
                        4.0,
                    )
                },
                BackgroundColor(color),
                Pickable::IGNORE,
                ChildOf(header),
            ))
            .id();
        commands.spawn((
            Text::new(glyph),
            font(theme, TextRole::CaptionStrong),
            TextColor(theme.color(&token::NODE_BADGE_TEXT)),
            Pickable::IGNORE,
            ChildOf(badge),
        ));
    }
    // The preview's eye: open (an eye with a pupil) or closed (a line). Its hit zone is on the
    // CPU (`geom::hit_test`), like everything else on the canvas.
    if let Some(open) = info.eye {
        let center =
            Vec2::new(NODE_W - geom::EYE_FROM_RIGHT, geom::HEADER_H * 0.5) - Vec2::splat(BORDER);
        let ink = theme.color(if open {
            token::NODE_ICON
        } else {
            token::NODE_ICON_MUTED
        });
        if open {
            let eye = commands
                .spawn((
                    Node {
                        width: Val::Px(15.0),
                        height: Val::Px(10.0),
                        border: UiRect::all(Val::Px(1.5)),
                        border_radius: BorderRadius::MAX,
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..abs(center.x - 7.5, center.y - 5.0)
                    },
                    BorderColor::all(ink),
                    Pickable::IGNORE,
                    EyeIcon,
                    ChildOf(header),
                ))
                .id();
            commands.spawn((
                Node {
                    width: Val::Px(4.5),
                    height: Val::Px(4.5),
                    border_radius: BorderRadius::MAX,
                    ..default()
                },
                BackgroundColor(ink),
                Pickable::IGNORE,
                ChildOf(eye),
            ));
        } else {
            commands.spawn((
                Node {
                    width: Val::Px(15.0),
                    height: Val::Px(2.0),
                    border_radius: BorderRadius::MAX,
                    ..abs(center.x - 7.5, center.y - 1.0)
                },
                BackgroundColor(ink),
                Pickable::IGNORE,
                EyeIcon,
                ChildOf(header),
            ));
        }
    }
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
    let dim = theme.color(&token::NODE_LABEL);
    let text = theme.color(&token::TEXT_PRIMARY);
    let dot = |commands: &mut Commands, x: f32, y: f32, port: &str, input: bool, ty: Option<Ty>| {
        let rest = type_color(theme, ty);
        let bad = input && info.bad_ports.iter().any(|p| p == port);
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
                border: UiRect::all(Val::Px(if bad { 2.0 } else { 1.0 })),
                border_radius: BorderRadius::MAX,
                // Relative to the body (the box's inner corner is `BORDER` in from the edge).
                ..abs(x - geom::PORT_R - BORDER, y - geom::HEADER_H - geom::PORT_R)
            },
            BackgroundColor(rest),
            BorderColor::all(theme.color(if bad {
                token::STATUS_ERROR
            } else {
                token::SURFACE_CANVAS
            })),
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
                    // The name gets what the control leaves; a long one is cut.
                    width: if r.has_control {
                        Val::Px(NODE_W - 10.0 - CONTROL_W - 14.0)
                    } else {
                        Val::Auto
                    },
                    overflow: Overflow::clip(),
                    ..abs(10.0, y - geom::HEADER_H - geom::ROW_H * 0.5)
                },
                Pickable::IGNORE,
                ChildOf(body),
            ))
            .id();
        commands.spawn((
            Text::new(r.text.clone()),
            font(theme, TextRole::Small),
            TextColor(if r.dim { dim } else { text }),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            abs(0.0, 4.0),
            Pickable::IGNORE,
            ChildOf(row),
        ));
    }
    place_controls(commands, body, info);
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
                BorderColor::all(theme.color(&token::SURFACE_CANVAS)),
                Pickable::IGNORE,
                ChildOf(body),
            ));
            x += 40.0;
        }
        commands.spawn((
            Text::new(v.clone()),
            font(theme, TextRole::MonoSmall),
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
            font(theme, TextRole::Small),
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
    if let Some(t) = b.thumb {
        spawn_thumb(commands, theme, body, t, &info.preview, atlas);
    }
    (root, body)
}

/// Marks the eye icon of a node (a test finds it).
#[derive(Component)]
pub struct EyeIcon;

/// Marks the picture of a node's thumbnail (its `ImageNode` shows the tile).
#[derive(Component)]
pub struct ThumbPicture;

/// The preview slot under the ports: the tile (or a placeholder, or the reason there is none)
/// with the size and shape buttons on its corner.
fn spawn_thumb(
    commands: &mut Commands,
    theme: &InspectorFonts,
    body: Entity,
    t: Rect,
    info: &PreviewInfo,
    atlas: Option<&Handle<Image>>,
) {
    let size = t.size();
    // Relative to the body (see `place_controls`).
    let frame = Node {
        width: Val::Px(size.x),
        height: Val::Px(size.y),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(3.0)),
        overflow: Overflow::clip(),
        ..abs(t.min.x - BORDER, t.min.y - geom::HEADER_H)
    };
    let dim = theme.color(&token::NODE_LABEL);
    let slot = commands
        .spawn((
            frame,
            BackgroundColor(theme.color(&token::NODE_SLOT)),
            BorderColor::all(theme.color(&token::NODE_SLOT_BORDER)),
            Pickable::IGNORE,
            ChildOf(body),
        ))
        .id();
    match info {
        PreviewInfo::Tile { rect, .. } => {
            if let Some(image) = atlas {
                commands.spawn((
                    ThumbPicture,
                    ImageNode {
                        image: image.clone(),
                        rect: Some(Rect::new(
                            rect[0] as f32,
                            rect[1] as f32,
                            rect[2] as f32,
                            rect[3] as f32,
                        )),
                        ..default()
                    },
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    Pickable::IGNORE,
                    ChildOf(slot),
                ));
            }
        }
        PreviewInfo::Pending { .. } => {
            commands.spawn((
                Text::new("…"),
                font(theme, TextRole::BodyStrong),
                TextColor(dim),
                abs(size.x * 0.5 - 6.0, size.y * 0.5 - 10.0),
                Pickable::IGNORE,
                ChildOf(slot),
            ));
        }
        PreviewInfo::Why(why) => {
            commands.spawn((
                Text::new(format!("no thumbnail: {why}")),
                font(theme, TextRole::Caption),
                TextColor(dim),
                TextLayout {
                    linebreak: LineBreak::WordBoundary,
                    ..default()
                },
                Node {
                    width: Val::Px(size.x - 8.0),
                    ..abs(4.0, 3.0)
                },
                Pickable::IGNORE,
                ChildOf(slot),
            ));
        }
        PreviewInfo::Off => {}
    }
    // The size and the shape buttons, on the picture (not on the reason).
    if matches!(info, PreviewInfo::Tile { .. } | PreviewInfo::Pending { .. }) {
        let (size_btn, shape_btn) = geom::thumb_buttons(t);
        let (large, sphere) = match info {
            PreviewInfo::Tile { large, sphere, .. } | PreviewInfo::Pending { large, sphere } => {
                (*large, *sphere)
            }
            _ => (false, false),
        };
        let btn_bg = theme.color(&token::NODE_BUTTON_BG);
        let ink = theme.color(&token::NODE_ICON);
        let at = |r: Rect| {
            let local = r.min - t.min - Vec2::splat(1.0);
            abs(local.x, local.y)
        };
        let b1 = commands
            .spawn((
                Node {
                    width: Val::Px(geom::THUMB_BTN),
                    height: Val::Px(geom::THUMB_BTN),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..at(size_btn)
                },
                BackgroundColor(btn_bg),
                Pickable::IGNORE,
                ChildOf(slot),
            ))
            .id();
        commands.spawn((
            Text::new(if large { "L" } else { "S" }),
            font(theme, TextRole::CaptionStrong),
            TextColor(ink),
            Pickable::IGNORE,
            ChildOf(b1),
        ));
        let b2 = commands
            .spawn((
                Node {
                    width: Val::Px(geom::THUMB_BTN),
                    height: Val::Px(geom::THUMB_BTN),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..at(shape_btn)
                },
                BackgroundColor(btn_bg),
                Pickable::IGNORE,
                ChildOf(slot),
            ))
            .id();
        commands.spawn((
            Node {
                width: Val::Px(8.0),
                height: Val::Px(8.0),
                border: UiRect::all(Val::Px(1.5)),
                border_radius: if sphere {
                    BorderRadius::MAX
                } else {
                    BorderRadius::all(Val::Px(1.0))
                },
                ..default()
            },
            BorderColor::all(ink),
            Pickable::IGNORE,
            ChildOf(b2),
        ));
    }
}

/// The frame of a group: a translucent box behind its nodes with a title bar.
fn spawn_group(
    commands: &mut Commands,
    theme: &InspectorFonts,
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
                border: UiRect::all(Val::Px(2.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..abs(r.min.x, r.min.y)
            },
            BackgroundColor(base.with_alpha(0.10)),
            BorderColor::all(if selected {
                theme.color(&token::ACCENT_GRAPH)
            } else {
                base.with_alpha(0.75)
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
            BackgroundColor(base.with_alpha(0.32)),
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .id();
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
    theme: &InspectorFonts,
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

fn despawn_all(commands: &mut Commands, st: &mut SyncState) {
    for (_, n) in st.nodes.drain() {
        commands.entity(n.entity).despawn();
    }
    for (_, w) in st.wires.drain() {
        commands.entity(w.entity).despawn();
    }
    for e in st.frames.drain(..) {
        commands.entity(e).despawn();
    }
    st.built = None;
    st.wires_key = None;
    st.frames_key = None;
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
    mut canvases: Query<(&mut NodeCanvas, Option<&ComputedNode>)>,
    mut nodes: Query<&mut Node>,
    mut materials: ResMut<Assets<WireMaterial>>,
    previews: Option<Res<GraphPreviews>>,
) {
    let Some(fonts) = fonts else { return };
    let fonts = &*fonts;
    let sf = windows.single().map_or(1.0, Window::scale_factor);
    for (mut c, computed) in &mut canvases {
        if let Some(cn) = computed {
            // Physical px to the UI's logical px (what `Val::Px` and `UiTransform` use).
            // `inverse_scale_factor` is one over the render target's scale factor **times
            // `UiScale`** (checked at scale factor 2 with a `UiScale` of 1.5 by
            // `tests/node_canvas_pointer.rs`, prism-c9z.60: G5 divided by `UiScale` a second time
            // and the canvas believed its viewport smaller than it is).
            let s = cn.size() * cn.inverse_scale_factor;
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
        let prev_gen = previews.as_ref().map_or(0, |p| p.generation);
        let key = (
            session.path.clone(),
            session.revision,
            lib_gen,
            idx_gen,
            prev_gen,
        );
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
                let look = match &previews {
                    Some(p) => p.look(&session.path, &session.graph, n),
                    None => NodeLook {
                        eye: None,
                        slot: NodeSlot::Off,
                        size: ThumbSize::Small,
                        shape: ThumbShape::Quad,
                    },
                };
                described.push(describe(
                    session,
                    n,
                    &ins,
                    &outs,
                    &env.library,
                    selected,
                    &look,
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
                        let (entity, body) = spawn_node(
                            &mut commands,
                            fonts,
                            canvas_e,
                            b,
                            info,
                            collapsed,
                            previews.as_ref().and_then(|p| p.image()),
                        );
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
        // Group frames and sticky notes: derived from the graph, redrawn when it changes.
        let fkey = (session.path.clone(), session.revision, collapsed, lib_gen);
        if c.sync.frames_key.as_ref() != Some(&fkey) {
            c.sync.frames_key = Some(fkey);
            for e in std::mem::take(&mut c.sync.frames) {
                commands.entity(e).despawn();
            }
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
                let col = type_color(fonts, w.ty);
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
        if c.size.x > 1.0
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
        if c.sync.frame_all && c.size.x > 1.0 {
            c.sync.frame_all = false;
            if let Some(r) = geom::bounds_of(c.boxes.iter(), false) {
                let (z, o) = geom::frame(r, c.size, 40.0, c.max_zoom);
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
    mut sent_view: Local<Option<(String, Vec<String>)>>,
    mut out: MessageWriter<PreviewCommand>,
) {
    let Some(c) = canvases.iter().next() else {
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
    let mut nodes: Vec<String> = Vec::new();
    if !c.collapsed() {
        let view = geom::visible(c.size, c.zoom, c.offset);
        let grow = view.size() * 0.25;
        let view = Rect::from_corners(view.min - grow, view.max + grow);
        let center = view.center();
        let mut seen: Vec<(bool, f32, &str)> = c
            .boxes
            .iter()
            .filter(|b| !b.rect(false).intersect(view).is_empty())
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
        nodes = seen.into_iter().map(|s| s.2.to_string()).collect();
    }
    let now = (session.path.clone(), nodes);
    if sent_view.as_ref() != Some(&now) {
        out.write(PreviewCommand::SetView {
            path: now.0.clone(),
            nodes: now.1.clone(),
        });
        *sent_view = Some(now);
    }
}

/// The badge of a converted wire: a small label at the middle of the curve (the node's children).
fn respawn_badge(
    commands: &mut Commands,
    theme: &InspectorFonts,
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
        font(theme, TextRole::MonoSmall),
        TextColor(theme.color(&token::CARD_TEXT)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        Node {
            padding: UiRect::axes(Val::Px(3.0), Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(3.0)),
            ..abs(mid.x - 22.0, mid.y - 7.0)
        },
        BackgroundColor(theme.color(&token::CARD_BG)),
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
    theme: Option<Res<PrismTheme>>,
) {
    let Some(theme) = theme else { return };
    let theme = &*theme;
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
                background: linear_vec4(theme.color(&token::SURFACE_CANVAS)),
                dot: linear_vec4(theme.color(&token::CANVAS_DOT)),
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
