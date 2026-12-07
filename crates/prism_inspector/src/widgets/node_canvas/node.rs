//! The node box (§4.2): what a node shows (its layout and its look, computed from the model) and the
//! entities that draw it.
//!
//! A node is built to cost few entities, because a graph has hundreds of them (the author's budget
//! is at most 30 entities per node at 200 nodes, prism-az1.23):
//!
//! | Part | Entities |
//! |---|---|
//! | the box (border, body) and the title bar | 2 |
//! | the category icon, the title, the eye and the chevron | 4 |
//! | the names of the inputs, the names of the outputs | 1 each (one text of one line per port) |
//! | a port | 1 glyph (shape by type, never color alone) |
//! | an inline value | 1 (a text on a rounded field), a **live control** instead on the nodes the pointer is on or that are selected |
//! | the preview | 1 (the tile, or a hatched skeleton) |
//!
//! Nothing here has an observer: the canvas hit-tests on the CPU ([`super::geom::hit_test`]).
//! Below zoom 0.4 a node is its title bar with the category icon and a tick for each port; a node
//! the view does not reach is not spawned at all (`super::sync`).

use bevy::feathers::theme::ThemeToken;
use bevy::prelude::*;
use bevy::text::LineHeight;
use bevy::ui::{
    BackgroundGradient, ColorStop, Gradient, InterpolationColorSpace, LinearGradient, Outline,
};
use prism_inspector_core::graph::{
    Control, ControlKind, ControlTarget, NodeLook, NodeSlot, Session, ThumbShape, ThumbSize,
    node_controls,
};
use prism_nodes::edit::{Accepts, InPort, OutPort, short_ty};
use prism_nodes::{Lit, Node as GNode, Op, Scalar, Ty, Wire};

use super::controls::{shape, spawn_control};
use super::geom::{self, Fold, NODE_W, NodeBox, PortView};
use super::{NodeView, PortDot, type_color};
use crate::fonts::Icon;
use crate::theme::{PrismTheme, TextRole, token};

/// The border of a node box: always the same width, so that what is inside does not move with the
/// state (selected, error). The selection is an [`Outline`], outside it.
pub(super) const BORDER: f32 = 1.0;

/// Left margin of a port's label, and the inline values' column starts after the longest label.
const LABEL_X: f32 = 12.0;

/// Where a control sits in the box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Slot {
    /// On the input row `i`, after the labels.
    Row(usize),
    /// On the first row, at the left (the value of a `Const`).
    Value,
    /// On the row `k` under the ports.
    Extra(usize),
}

/// A control in a node box.
#[derive(Clone)]
pub(super) struct BoxControl {
    pub control: Control,
    pub slot: Slot,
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

/// A graph with more nodes than this draws no drop shadow under them (§7.1: 200 nodes idle at most
/// 0.5 ms).
pub const SHADOW_MAX_NODES: usize = 128;

/// A category as the box shows it: the color token of its header and its icon.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Category {
    pub token: ThemeToken,
    pub icon: Icon,
    /// The category's name (the library's own, or the built-in group's).
    pub name: String,
}

/// The preview slot's state (part of the box's signature).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PreviewInfo {
    /// No slot.
    Off,
    /// Wanted, not drawn yet: a hatched skeleton, never a black square.
    Pending { large: bool, sphere: bool },
    /// The tile: its rectangle in the atlas image (pixels).
    Tile {
        rect: [i32; 4],
        large: bool,
        sphere: bool,
        /// Older than the graph: drawn dimmed until the atlas catches up.
        stale: bool,
    },
    /// No thumbnail, and why.
    Why(String),
}

impl PreviewInfo {
    pub(super) fn of(look: &NodeLook) -> Self {
        let (large, sphere) = (
            look.size == ThumbSize::Large,
            look.shape == ThumbShape::Sphere,
        );
        match &look.slot {
            NodeSlot::Off => PreviewInfo::Off,
            NodeSlot::Pending => PreviewInfo::Pending { large, sphere },
            NodeSlot::Tile { rect, stale } => PreviewInfo::Tile {
                rect: [
                    rect.min.x as i32,
                    rect.min.y as i32,
                    rect.max.x as i32,
                    rect.max.y as i32,
                ],
                large,
                sphere,
                stale: *stale,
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
            PreviewInfo::Why(_) => Some(Vec2::new(NODE_W - 24.0, 36.0)),
            _ => self.side().map(Vec2::splat),
        }
    }

    /// The preview shows a tile or its skeleton.
    pub(super) fn is_picture(&self) -> bool {
        matches!(self, PreviewInfo::Tile { .. } | PreviewInfo::Pending { .. })
    }
}

/// An input row. (Every field is part of what the box shows: its `Debug` is hashed into the
/// box's signature, so a change in any of them rebuilds the box.)
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(super) struct InRow {
    pub name: String,
    pub ty: Option<Ty>,
    /// A control sits on this row (live on a hot node, a field otherwise).
    pub has_control: bool,
    /// What the row's field shows when there is no control: a constant or the default, dim.
    pub static_text: Option<(String, bool)>,
    /// Must be wired and is not.
    pub required: bool,
    pub connected: bool,
}

/// An output row (see [`InRow`] on the unread fields).
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(super) struct OutRow {
    pub name: String,
    pub ty: Option<Ty>,
    pub connected: bool,
}

/// What a node box shows (its signature is the hash of this).
#[derive(Debug, Clone)]
pub(super) struct NodeInfo {
    pub id: String,
    pub title: String,
    /// The label the author gave, shown after the title (the op is not lost).
    pub label: Option<String>,
    pub category: Category,
    /// The library's `///` text for a library function (the tooltip of the title bar).
    pub description: Option<String>,
    pub selected: bool,
    /// Muted (bypassed, §4.2): a hatched header, a veiled body.
    pub muted: bool,
    /// 0 clean, 1 warning, 2 error.
    pub diag: u8,
    pub inputs: Vec<InRow>,
    pub outputs: Vec<OutRow>,
    /// A constant's value, when it has no control of its own: text and swatch.
    pub value: Option<(String, Option<[f32; 4]>)>,
    /// The controls inside the box (their values are not part of what the box shows).
    pub controls: Vec<BoxControl>,
    /// Ports that have a problem.
    pub bad_ports: Vec<String>,
    /// The preview's eye in the title bar (`None`: the node has no value), open or closed.
    pub eye: Option<bool>,
    /// What the slot under the ports shows.
    pub preview: PreviewInfo,
    pub fold: Fold,
    pub reroute: bool,
    /// The row of each input (the Surface Output's captions take rows of their own).
    pub rows_of: Vec<usize>,
    /// Captions between the rows: row, text, dim.
    pub captions: Vec<(usize, String, bool)>,
    /// `+ N more ports` on this row, with the count.
    pub more: Option<(usize, usize)>,
    /// The width of the labels' column (the inline values start after it).
    pub label_w: f32,
    /// The value of a control, as text, by slot (what a field shows while the node is not hot).
    /// Not part of the signature of a hot node: its controls are live and keep their own values.
    pub pill: Pills,
}

/// The values the fields of a node show: its `Debug` is empty, so that they are not part of the
/// signature that decides when a box is rebuilt (a number being dragged must survive its own
/// edits); the box adds them to the signature itself when its controls are not live.
#[derive(Clone, Default)]
pub(super) struct Pills(pub Vec<(Slot, String, Option<[f32; 4]>, bool)>);

impl std::fmt::Debug for Pills {
    fn fmt(&self, _: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Ok(())
    }
}

/// A rough width of `s` set at `px` (Inter's average advance is about 0.55 em; the numbers in
/// JetBrains Mono are 0.6 em).
pub(super) fn text_w(s: &str, px: f32, mono: bool) -> f32 {
    s.chars().count() as f32 * px * if mono { 0.6 } else { 0.54 }
}

pub(super) fn lit_text(l: &Lit) -> String {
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
        Lit::Vec(v) => v.iter().map(|x| f(*x)).collect::<Vec<_>>().join(", "),
        Lit::Rgba(c) => {
            let s = Srgba::from(LinearRgba::new(c[0], c[1], c[2], c[3]));
            s.to_hex()
        }
        Lit::Mat4(_) => "mat4".into(),
        other => other.ron(),
    }
}

fn num_text(x: f32, int: bool) -> String {
    if int {
        format!("{}", x.round() as i64)
    } else {
        let s = format!("{x:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        if s.is_empty() || s == "-" {
            "0".to_string()
        } else {
            s.to_string()
        }
    }
}

/// What a control's field shows while the node is not hot.
fn control_text(c: &Control) -> (String, Option<[f32; 4]>) {
    match &c.kind {
        ControlKind::Number { value, int, .. } => (num_text(*value, *int), None),
        ControlKind::Vec { value, n } => (
            (0..*n)
                .map(|i| num_text(value[i], false))
                .collect::<Vec<_>>()
                .join(", "),
            None,
        ),
        ControlKind::Color { value } => (
            String::new(),
            Some([value.red, value.green, value.blue, value.alpha]),
        ),
        ControlKind::Bool { value } => ((if *value { "on" } else { "off" }).into(), None),
        ControlKind::Text { value } => (
            if value.is_empty() {
                "\u{2014}".into()
            } else {
                value.clone()
            },
            None,
        ),
        ControlKind::Choice { options, selected } => (
            selected
                .and_then(|i| options.get(i).cloned())
                .unwrap_or_else(|| "\u{2014}".into()),
            None,
        ),
    }
}

pub(super) fn node_title(n: &GNode, lib: &prism_nodes::NodeLibrary) -> String {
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

/// The category of a library function: its `@node(category = ..)` mapped onto the eleven category
/// colors (§4.2). A category nobody mapped is math.
pub fn library_category(category: &str) -> (ThemeToken, Icon) {
    let c = category.to_ascii_lowercase();
    match c.as_str() {
        "noise" | "random" | "sdf" | "particle shape" | "particle random" => {
            (token::CATEGORY_PROCEDURAL, Icon::Activity)
        }
        "color" => (token::CATEGORY_COLOR, Icon::Eyedropper),
        "vector" | "rotation" | "space" | "quaternion" | "matrix" | "normal"
        | "particle orient" => (token::CATEGORY_VECTOR, Icon::Move),
        "texture" | "uv" => (token::CATEGORY_TEXTURE, Icon::Textures),
        "lighting" | "scene light" => (token::CATEGORY_LIGHTING, Icon::Bolt),
        "scene" | "view" => (token::CATEGORY_INPUT, Icon::Focus),
        "subgraphs" => (token::CATEGORY_SUBGRAPH, Icon::Chip),
        "post" => (token::CATEGORY_FLOW, Icon::Reroute),
        // The kinds of the GPU dependency graph (the read-only canvas of the Dependencies page).
        "dispatch" => (token::CATEGORY_PROCEDURAL, Icon::Compute),
        "render" => (token::CATEGORY_COLOR, Icon::Cube),
        "consumer" => (token::CATEGORY_LIGHTING, Icon::Materials),
        _ => (token::CATEGORY_MATH, Icon::Sliders),
    }
}

/// The category of a node (§4.2): the token whose hue tints its header and the icon in it. A
/// library function takes its own category from the library's metadata.
pub(crate) fn category_of(op: &Op, lib: &prism_nodes::NodeLibrary) -> Category {
    let mut name = String::new();
    let (cat, icon) = match op {
        o if o.is_output() => (token::CATEGORY_OUTPUT, Icon::Cube),
        Op::Property(_) | Op::Const(_) => (token::CATEGORY_CONSTANT, Icon::Pin),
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
        | Op::AmbientInput(_)
        | Op::Attribute(_)
        | Op::PlayerParam(_)
        | Op::Curve(_)
        | Op::Gradient(_) => (token::CATEGORY_INPUT, Icon::Focus),
        Op::Swizzle(_)
        | Op::Combine
        | Op::Split
        | Op::Cast(_)
        | Op::ToInt
        | Op::Transform(..)
        | Op::Bitcast(_)
        | Op::Append
        | Op::MakeMatrix
        | Op::SplitMatrix
        | Op::Transpose
        | Op::Determinant => (token::CATEGORY_VECTOR, Icon::Move),
        Op::Fresnel => (token::CATEGORY_LIGHTING, Icon::Bolt),
        Op::Call(p) => match lib.get(p) {
            Some(s) => {
                name = s.meta.category.clone();
                library_category(&s.meta.category)
            }
            None => (token::CATEGORY_SUBGRAPH, Icon::Chip),
        },
        Op::Subgraph(_) | Op::SubOutput(_) | Op::Expression(..) => {
            (token::CATEGORY_SUBGRAPH, Icon::Chip)
        }
        Op::StaticSwitch(_) | Op::StaticSwitchEnum(_) | Op::Varying | Op::Reroute | Op::Select => {
            (token::CATEGORY_FLOW, Icon::Reroute)
        }
        o if o.sample().is_some() => (token::CATEGORY_TEXTURE, Icon::Textures),
        _ => (token::CATEGORY_MATH, Icon::Sliders),
    };
    if name.is_empty() {
        name = (match &cat {
            t if *t == token::CATEGORY_OUTPUT => "Output",
            t if *t == token::CATEGORY_CONSTANT => "Constant",
            t if *t == token::CATEGORY_INPUT => "Input",
            t if *t == token::CATEGORY_VECTOR => "Vector",
            t if *t == token::CATEGORY_LIGHTING => "Lighting",
            t if *t == token::CATEGORY_SUBGRAPH => "Subgraph",
            t if *t == token::CATEGORY_FLOW => "Flow",
            t if *t == token::CATEGORY_TEXTURE => "Texture",
            _ => "Math",
        })
        .to_string();
    }
    Category {
        token: cat,
        icon,
        name,
    }
}

/// How the Surface Output lays its ports out (§4.2): the **Surface** ports under a caption, the
/// **Features** ports of the features the graph turned on (a caption that says `OFF` otherwise),
/// and the rest, **Advanced**, behind `+ N more ports`. A port with a wire is always shown.
struct SurfacePlan {
    /// The kept ports: indices into the visible inputs.
    ports: Vec<usize>,
    /// The row of each kept port.
    rows_of: Vec<usize>,
    /// Captions: row, text, dim.
    captions: Vec<(usize, String, bool)>,
    /// The `+ N more ports` row and the count.
    more: Option<(usize, usize)>,
    /// Rows in all.
    rows: usize,
}

const SURFACE_PORTS: [&str; 7] = [
    "base_color",
    "normal",
    "metallic",
    "roughness",
    "emissive",
    "occlusion",
    "alpha",
];

fn surface_plan(ins: &[&InPort], s: &Session, node: &GNode, open: bool) -> SurfacePlan {
    let wired = |name: &str| node.inputs.get(name).is_some();
    let features = &s.graph.settings.features;
    let mut plan = SurfacePlan {
        ports: Vec::new(),
        rows_of: Vec::new(),
        captions: Vec::new(),
        more: None,
        rows: 0,
    };
    let mut row = 0usize;
    let take = |plan: &mut SurfacePlan, i: usize, row: &mut usize| {
        plan.ports.push(i);
        plan.rows_of.push(*row);
        *row += 1;
    };
    // Surface.
    plan.captions.push((row, "SURFACE".into(), false));
    row += 1;
    for name in SURFACE_PORTS {
        if let Some(i) = ins.iter().position(|p| p.name == name) {
            take(&mut plan, i, &mut row);
        }
    }
    // Features: the ports of the features that are on, or wired.
    let feature_of = |name: &str| prism_nodes::Features::for_port(name);
    let on = |name: &str| feature_of(name).is_some_and(|f| features.has(f));
    let any_on = !features.names().is_empty();
    plan.captions.push((
        row,
        if any_on {
            "FEATURES".into()
        } else {
            "FEATURES \u{b7} OFF".into()
        },
        !any_on,
    ));
    row += 1;
    for (i, p) in ins.iter().enumerate() {
        if feature_of(&p.name).is_some() && (on(&p.name) || wired(&p.name)) {
            take(&mut plan, i, &mut row);
        }
    }
    // Advanced: everything else, behind "+ N more ports" (a wired one is always shown).
    let rest: Vec<usize> = ins
        .iter()
        .enumerate()
        .filter(|(_, p)| !SURFACE_PORTS.contains(&p.name.as_str()) && feature_of(&p.name).is_none())
        .map(|(i, _)| i)
        .collect();
    let hidden: Vec<usize> = ins
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            feature_of(&p.name).is_some()
                && !on(&p.name)
                && !wired(&p.name)
                && !plan.ports.contains(i)
        })
        .map(|(i, _)| i)
        .collect();
    let shown_rest: Vec<usize> = rest
        .iter()
        .copied()
        .filter(|&i| open || wired(&ins[i].name))
        .collect();
    if !shown_rest.is_empty() {
        plan.captions.push((row, "ADVANCED".into(), false));
        row += 1;
        for i in shown_rest.iter().copied() {
            take(&mut plan, i, &mut row);
        }
    }
    let more = rest.len() - shown_rest.len() + hidden.len();
    if more > 0 && !open {
        plan.more = Some((row, more));
        row += 1;
    }
    plan.rows = row;
    plan
}

/// The layout and the visuals' data of one node. `used` holds the outputs that have a wire
/// (`(node, port)`, the port empty for the first), for the fold to connected ports only.
#[allow(clippy::too_many_arguments)]
pub(super) fn describe(
    s: &Session,
    node: &GNode,
    ins: &[InPort],
    outs: &[OutPort],
    lib: &prism_nodes::NodeLibrary,
    selected: bool,
    look: &NodeLook,
    fold: Fold,
    more: bool,
    used: &std::collections::HashSet<(String, String)>,
) -> (NodeBox, NodeInfo) {
    let reroute = matches!(node.op, Op::Reroute);
    let wired = |name: &str| matches!(node.inputs.get(name).map(|x| &x.wire), Some(Wire::From(..)));
    let out_used = |i: usize, name: &str| {
        used.contains(&(node.id.clone(), name.to_string()))
            || (i == 0 && used.contains(&(node.id.clone(), String::new())))
    };
    let visible_in: Vec<&InPort> = ins
        .iter()
        .filter(|p| !p.hidden)
        .filter(|p| fold != Fold::Connected || wired(&p.name))
        .collect();
    let visible_out: Vec<(usize, &OutPort)> = outs
        .iter()
        .enumerate()
        .filter(|(i, o)| fold != Fold::Connected || out_used(*i, &o.name))
        .collect();
    // The Surface Output groups its ports under captions (§4.2); the others list theirs.
    let plan = (matches!(node.op, Op::SurfaceOutput) && fold == Fold::Full)
        .then(|| surface_plan(&visible_in, s, node, more));
    let (visible_in, rows_of, captions, more_row, plan_rows): (
        Vec<&InPort>,
        Vec<usize>,
        Vec<(usize, String, bool)>,
        Option<(usize, usize)>,
        usize,
    ) = match plan {
        Some(p) => (
            p.ports.iter().map(|&i| visible_in[i]).collect(),
            p.rows_of,
            p.captions,
            p.more,
            p.rows,
        ),
        None => (
            visible_in.clone(),
            (0..visible_in.len()).collect(),
            Vec::new(),
            None,
            visible_in.len(),
        ),
    };
    let rows = plan_rows.max(visible_out.len());
    let full = fold == Fold::Full;
    // The controls the box has room for: a number or a color on the row of its input, the value
    // of a `Const` on the first row (a vector under the ports), the mask, the condition and the
    // property on a row of their own.
    let mut controls: Vec<BoxControl> = Vec::new();
    let mut extra = 0;
    if full && !reroute {
        for c in node_controls(s, &node.id, ins) {
            let slot = match (&c.target, &c.kind) {
                (
                    ControlTarget::Input { port, .. },
                    ControlKind::Number { .. } | ControlKind::Color { .. },
                ) => visible_in
                    .iter()
                    .position(|p| &p.name == port)
                    .map(Slot::Row),
                (
                    ControlTarget::Const { .. },
                    ControlKind::Number { .. }
                    | ControlKind::Color { .. }
                    | ControlKind::Bool { .. },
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
    }
    let preview = if reroute || fold == Fold::Title {
        PreviewInfo::Off
    } else {
        PreviewInfo::of(look)
    };
    let base_rows = rows + extra;
    let slot = preview.slot_size();
    let slot_top = geom::HEADER_H + geom::TOP_PAD + base_rows.max(1) as f32 * geom::ROW_H;
    let height = if reroute {
        geom::REROUTE_SIZE
    } else if fold == Fold::Title {
        geom::HEADER_H
    } else {
        geom::node_height(base_rows, false) + slot.map_or(0.0, |s| s.y + 4.0)
    };
    let mut b = NodeBox {
        id: node.id.clone(),
        pos: Vec2::new(node.at.0, node.at.1),
        size: Vec2::new(if reroute { geom::REROUTE_SIZE } else { NODE_W }, height),
        eye: (!reroute).then_some(()).and_then(|()| {
            look.eye
                .map(|_| Vec2::new(NODE_W - geom::EYE_FROM_RIGHT, geom::HEADER_H * 0.5))
        }),
        thumb: slot.map(|s| {
            Rect::from_corners(
                Vec2::new(LABEL_X, slot_top + 4.0),
                Vec2::new(LABEL_X + s.x, slot_top + 4.0 + s.y),
            )
        }),
        inputs: Vec::new(),
        outputs: Vec::new(),
        chevron: (!reroute).then_some(Vec2::new(
            NODE_W - geom::COLLAPSE_FROM_RIGHT,
            geom::HEADER_H * 0.5,
        )),
        fold,
        reroute,
        more_y: more_row.map(|(r, _)| geom::HEADER_H + geom::TOP_PAD + r as f32 * geom::ROW_H),
    };
    let centre = Vec2::splat(geom::REROUTE_SIZE * 0.5);
    let mut info_in = Vec::new();
    let mut label_w: f32 = 0.0;
    // A Title-folded node keeps every port in its box (the wires find them by name); the rows are
    // not drawn.
    let listed_in: Vec<&InPort> = if fold == Fold::Title {
        ins.iter().filter(|p| !p.hidden).collect()
    } else {
        visible_in.clone()
    };
    for (i, p) in listed_in.iter().enumerate() {
        let port = node.inputs.get(&p.name);
        let connected = wired(&p.name);
        let has_control = controls.iter().any(|c| c.slot == Slot::Row(i));
        let ty = match port.map(|x| &x.wire) {
            Some(Wire::Const(l)) => Some(l.ty()),
            _ => None,
        };
        let want = match p.accepts {
            Accepts::Fixed(t) => Some(t),
            _ => ty,
        };
        // What the row's field shows when it has no control: the constant on the port, else the
        // port's default (dim).
        let static_text = if connected || has_control || !full {
            None
        } else {
            match port.map(|x| &x.wire) {
                Some(Wire::Const(l)) => Some((lit_text(l), false)),
                _ => p.default.as_ref().map(|d| (lit_text(d), true)),
            }
        };
        let required =
            !connected && !has_control && port.is_none() && p.default.is_none() && !p.optional;
        label_w = label_w.max(text_w(&p.name, 12.0, false));
        let at = if reroute {
            centre
        } else {
            Vec2::new(0.0, geom::row_y(rows_of.get(i).copied().unwrap_or(i)))
        };
        b.inputs.push(PortView {
            name: p.name.clone(),
            ty: want,
            accepts: p.accepts,
            at,
            required,
            connected,
        });
        info_in.push(InRow {
            name: p.name.clone(),
            ty: want,
            has_control,
            static_text,
            required,
            connected,
        });
    }
    let mut info_out = Vec::new();
    let listed_out: Vec<(usize, &OutPort)> = if fold == Fold::Title {
        outs.iter().enumerate().collect()
    } else {
        visible_out
    };
    for (i, (orig, o)) in listed_out.iter().enumerate() {
        let connected = out_used(*orig, &o.name);
        let at = if reroute {
            centre
        } else {
            Vec2::new(NODE_W, geom::row_y(i))
        };
        b.outputs.push(PortView {
            name: o.name.clone(),
            ty: o.ty,
            accepts: Accepts::Any,
            at,
            required: false,
            connected,
        });
        info_out.push(OutRow {
            name: o.name.clone(),
            ty: o.ty,
            connected,
        });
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
        Op::Const(l) if full => Some((
            lit_text(l),
            matches!(l, Lit::Rgba(_)).then(|| match l {
                Lit::Rgba(c) => *c,
                _ => [0.0; 4],
            }),
        )),
        _ => None,
    };
    let pill = Pills(
        controls
            .iter()
            .map(|c| {
                let (text, swatch) = control_text(&c.control);
                (c.slot, text, swatch, c.control.dimmed)
            })
            .collect(),
    );
    let info = NodeInfo {
        id: node.id.clone(),
        title: node_title(node, lib),
        label: node.label.clone(),
        category: category_of(&node.op, lib),
        description: match &node.op {
            Op::Call(p) => lib
                .get(p)
                .map(|s| s.meta.description.clone())
                .filter(|d| !d.is_empty()),
            _ => None,
        },
        selected,
        muted: node.mute,
        diag,
        inputs: info_in,
        outputs: info_out,
        value,
        controls,
        bad_ports,
        eye: look.eye,
        preview,
        fold,
        reroute,
        rows_of,
        captions,
        more: more_row,
        label_w,
        pill,
    };
    (b, info)
}

/// The canvas's text: the density does not scale it (the canvas has its own zoom).
fn font(theme: &PrismTheme, role: TextRole) -> TextFont {
    theme.text_fixed(role)
}

/// The hatched header of a muted node: a diagonal stripe of `fill` and a darker one, every 6 px,
/// then the body (no fill). A gradient with hard stops on the box itself, no entity of its own.
fn muted_header(theme: &PrismTheme, fill: Color) -> BackgroundGradient {
    use bevy::color::Mix;
    let dark = fill.mix(&theme.color(&token::NODE_BODY), 0.55);
    // The gradient runs to the bottom right: its length is the diagonal projection of the box.
    let len = (NODE_W + geom::HEADER_H) * std::f32::consts::FRAC_1_SQRT_2 + 8.0;
    let mut stops: Vec<ColorStop> = Vec::new();
    let mut at = 0.0;
    let mut k = 0;
    while at < len {
        let c = if k % 2 == 0 { fill } else { dark };
        stops.push(ColorStop::px(c, at));
        stops.push(ColorStop::px(c, at + 6.0));
        at += 6.0;
        k += 1;
    }
    let hatch = LinearGradient {
        angle: std::f32::consts::FRAC_PI_4 * 3.0,
        stops,
        color_space: InterpolationColorSpace::Srgba,
    };
    // Under the header only: a second gradient clips the hatch to its 28 px by painting the body
    // over it from there on.
    let body = LinearGradient {
        angle: LinearGradient::TO_BOTTOM,
        stops: vec![
            ColorStop::px(Color::NONE, 0.0),
            ColorStop::px(Color::NONE, geom::HEADER_H - BORDER),
            ColorStop::px(theme.color(&token::NODE_BODY), geom::HEADER_H - BORDER),
            ColorStop::px(theme.color(&token::NODE_BODY), 1000.0),
        ],
        color_space: InterpolationColorSpace::Srgba,
    };
    BackgroundGradient(vec![hatch.into(), body.into()])
}

/// A node header's fill: the category color at about 36% over `surface.high` (§4.2).
pub(super) fn header_fill(theme: &PrismTheme, category: &ThemeToken) -> Color {
    use bevy::color::Mix;
    theme
        .color(&token::SURFACE_HIGH)
        .mix(&theme.color(category), 0.36)
}

fn abs(left: f32, top: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(left),
        top: Val::Px(top),
        ..default()
    }
}

/// A position in the node (canvas units from its top left corner) as an offset in the box's padding
/// box, where an absolute child is placed.
fn at(x: f32, y: f32) -> Node {
    abs(x - BORDER, y - BORDER)
}

/// The rectangle of a field (a control's resting look) in the node, from its slot.
pub(super) fn field_rect(slot: Slot, kind: &FieldKind, info: &NodeInfo) -> Rect {
    let rows = info.inputs.len().max(info.outputs.len());
    let col = LABEL_X + info.label_w + 10.0;
    let (x, y, w) = match slot {
        Slot::Row(i) => {
            let want = match kind {
                FieldKind::Number => 64.0,
                FieldKind::Vec(n) => 22.0 + 34.0 * *n as f32,
                FieldKind::Color => 48.0,
                FieldKind::Bool => 36.0,
                FieldKind::Text => 90.0,
            };
            (
                col,
                geom::row_y(info.rows_of.get(i).copied().unwrap_or(i)) - geom::ROW_H * 0.5,
                want.min(NODE_W - col - 10.0).max(24.0),
            )
        }
        Slot::Value => {
            let w = match kind {
                FieldKind::Color => 52.0,
                FieldKind::Bool => 40.0,
                _ => 92.0,
            };
            (LABEL_X, geom::row_y(0) - geom::ROW_H * 0.5, w)
        }
        Slot::Extra(k) => (
            LABEL_X,
            geom::HEADER_H + geom::TOP_PAD + (rows.max(1) + k) as f32 * geom::ROW_H,
            NODE_W - 2.0 * LABEL_X,
        ),
    };
    Rect::from_corners(Vec2::new(x, y), Vec2::new(x + w, y + geom::ROW_H))
}

/// What a field holds, for its width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum FieldKind {
    Number,
    Vec(usize),
    Color,
    Bool,
    Text,
}

impl FieldKind {
    fn of(k: &ControlKind) -> Self {
        match k {
            ControlKind::Number { .. } => FieldKind::Number,
            ControlKind::Vec { n, .. } => FieldKind::Vec(*n),
            ControlKind::Color { .. } => FieldKind::Color,
            ControlKind::Bool { .. } => FieldKind::Bool,
            ControlKind::Text { .. } | ControlKind::Choice { .. } => FieldKind::Text,
        }
    }
}

/// How a port of a type is drawn (§4.2): the shape says the type, so it is never color alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortShape {
    /// `f32`: a filled circle.
    Circle,
    /// `i32`, `u32`: a circle with a ring.
    Ring,
    /// `bool`: a half-filled circle.
    Half,
    /// `vec2`: a rounded square.
    Square,
    /// `vec3`: a rounded square with a bar.
    Bar,
    /// `vec4`, `Color`: a rounded square within a square.
    Frame,
    /// A matrix: a hollow diamond.
    Diamond,
    /// A texture or a sampler: a diamond.
    Texture,
    /// Unknown, or an `any` that is unconnected: a hollow circle.
    Hollow,
}

impl PortShape {
    /// The shape of a type (`None`: not known).
    pub fn of(ty: Option<Ty>) -> Self {
        match ty {
            None => PortShape::Hollow,
            Some(Ty::Color) => PortShape::Frame,
            Some(Ty::Scalar(Scalar::F32)) => PortShape::Circle,
            Some(Ty::Scalar(Scalar::Bool) | Ty::Vec(_, Scalar::Bool)) => PortShape::Half,
            Some(Ty::Scalar(_) | Ty::Vec(_, Scalar::I32 | Scalar::U32)) => PortShape::Ring,
            Some(Ty::Vec(2, _)) => PortShape::Square,
            Some(Ty::Vec(3, _)) => PortShape::Bar,
            Some(Ty::Vec(..)) => PortShape::Frame,
            Some(Ty::Mat(_)) => PortShape::Diamond,
            Some(Ty::Texture(_)) => PortShape::Texture,
        }
    }
}

/// The glyph of a port: `size` px at `center` in the node (canvas units). A required input that is
/// not wired is a hollow red ring; an input with a problem has a red outline.
#[allow(clippy::too_many_arguments)]
fn spawn_port(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    node: &str,
    port: &str,
    input: bool,
    shape: PortShape,
    ty: Option<Ty>,
    center: Vec2,
    required: bool,
    bad: bool,
) -> Entity {
    let color = type_color(theme, ty);
    let canvas = theme.color(&token::SURFACE_CANVAS);
    let side = geom::PORT_R * 2.0;
    let mut style = Node {
        width: Val::Px(side),
        height: Val::Px(side),
        border_radius: BorderRadius::MAX,
        ..at(center.x - geom::PORT_R, center.y - geom::PORT_R)
    };
    let mut bg = BackgroundColor(color);
    let mut border = BorderColor::all(Color::NONE);
    let mut transform = UiTransform::IDENTITY;
    let mut gradient: Option<BackgroundGradient> = None;
    let ring = |style: &mut Node, bg: &mut BackgroundColor, border: &mut BorderColor, c: Color| {
        style.border = UiRect::all(Val::Px(2.0));
        bg.0 = canvas;
        *border = BorderColor::all(c);
    };
    let mut rest = color;
    if required {
        // A hollow, red-outlined glyph: a required input nothing arrives at.
        rest = theme.color(&token::STATUS_ERROR);
        ring(&mut style, &mut bg, &mut border, rest);
    } else {
        match shape {
            PortShape::Circle => {}
            PortShape::Ring | PortShape::Hollow => ring(&mut style, &mut bg, &mut border, color),
            PortShape::Half => {
                // Half filled: a gradient with a hard stop in the middle.
                bg.0 = canvas;
                style.border = UiRect::all(Val::Px(1.0));
                border = BorderColor::all(color);
                gradient = Some(
                    LinearGradient {
                        angle: LinearGradient::TO_RIGHT,
                        stops: vec![
                            ColorStop::new(color, Val::Percent(0.0)),
                            ColorStop::new(color, Val::Percent(50.0)),
                            ColorStop::new(Color::NONE, Val::Percent(50.0)),
                            ColorStop::new(Color::NONE, Val::Percent(100.0)),
                        ],
                        color_space: InterpolationColorSpace::Srgba,
                    }
                    .into(),
                );
            }
            PortShape::Square => style.border_radius = BorderRadius::all(Val::Px(2.0)),
            PortShape::Bar => {
                style.border_radius = BorderRadius::all(Val::Px(2.0));
                // A dark bar across the middle.
                gradient = Some(
                    LinearGradient {
                        angle: LinearGradient::TO_BOTTOM,
                        stops: vec![
                            ColorStop::new(Color::NONE, Val::Percent(0.0)),
                            ColorStop::new(Color::NONE, Val::Percent(38.0)),
                            ColorStop::new(canvas.with_alpha(0.6), Val::Percent(38.0)),
                            ColorStop::new(canvas.with_alpha(0.6), Val::Percent(62.0)),
                            ColorStop::new(Color::NONE, Val::Percent(62.0)),
                            ColorStop::new(Color::NONE, Val::Percent(100.0)),
                        ],
                        color_space: InterpolationColorSpace::Srgba,
                    }
                    .into(),
                );
            }
            PortShape::Frame => {
                // A square within a square: the fill, a ring in the canvas color, a smaller fill.
                style.border_radius = BorderRadius::all(Val::Px(2.0));
                style.border = UiRect::all(Val::Px(1.5));
                border = BorderColor::all(color);
                bg.0 = canvas.mix_toward(color, 0.45);
            }
            PortShape::Diamond => {
                style.border_radius = BorderRadius::all(Val::Px(1.0));
                style.width = Val::Px(side - 0.5);
                style.height = Val::Px(side - 0.5);
                style.border = UiRect::all(Val::Px(1.5));
                bg.0 = canvas;
                border = BorderColor::all(color);
                transform = UiTransform::from_rotation(Rot2::degrees(45.0));
            }
            PortShape::Texture => {
                style.border_radius = BorderRadius::all(Val::Px(1.0));
                style.width = Val::Px(side - 0.5);
                style.height = Val::Px(side - 0.5);
                transform = UiTransform::from_rotation(Rot2::degrees(45.0));
            }
        }
    }
    let mut e = commands.spawn((
        PortDot {
            node: node.to_string(),
            port: port.to_string(),
            input,
            rest,
            shape,
            ring: matches!(shape, PortShape::Ring | PortShape::Hollow) || required,
        },
        style,
        bg,
        border,
        transform,
        // The glyph is cut out of the node's edge by a 2 px ring in the canvas color.
        Outline {
            width: Val::Px(if bad { 2.0 } else { 1.5 }),
            offset: Val::Px(0.0),
            color: if bad {
                theme.color(&token::STATUS_ERROR)
            } else {
                canvas
            },
        },
        Pickable::IGNORE,
        ChildOf(parent),
    ));
    if let Some(g) = gradient {
        e.insert(g);
    }
    e.id()
}

/// A mix of two colors in sRGB (for a tint that is not a token of its own).
trait MixToward {
    fn mix_toward(self, other: Color, t: f32) -> Color;
}

impl MixToward for Color {
    fn mix_toward(self, other: Color, t: f32) -> Color {
        use bevy::color::Mix;
        Color::Srgba(self.to_srgba().mix(&other.to_srgba(), t))
    }
}

/// Marks the badge of a node that has a problem.
#[derive(Component)]
pub struct NodeBadge;

/// Marks the eye icon of a node (a test finds it).
#[derive(Component)]
pub struct EyeIcon;

/// Marks the chevron of a node's title bar.
#[derive(Component)]
pub struct ChevronIcon;

/// Marks the picture of a node's thumbnail (its `ImageNode` shows the tile).
#[derive(Component, Clone, Debug)]
pub struct ThumbPicture {
    /// The node it is the picture of.
    pub node: String,
}

/// Marks the skeleton that stands for a thumbnail that has not been drawn.
#[derive(Component, Clone, Debug)]
pub struct ThumbSkeleton {
    /// The node it stands in for.
    pub node: String,
}

/// What a spawned node box holds that the canvas updates in place (hover and the ports lit while
/// a wire is dragged).
pub(super) struct Spawned {
    pub root: Entity,
}

/// Spawns the box of one node under `canvas`. `hot` (the pointer is on it, or it is selected)
/// makes the inline values live controls and shows the thumbnail's buttons; `lod` is the zoom's
/// level: collapsed, a node is its title bar, its icon and a tick for each port.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_node(
    commands: &mut Commands,
    theme: &PrismTheme,
    canvas: Entity,
    b: &NodeBox,
    info: &NodeInfo,
    collapsed: bool,
    hot: bool,
    hovered: bool,
    atlas: Option<&Handle<Image>>,
    shadow: bool,
) -> Spawned {
    if info.reroute {
        return spawn_reroute(commands, theme, canvas, b, info);
    }
    let cat_color = theme.color(&info.category.token);
    let border = theme.color(match (info.diag, hovered) {
        (2, _) => token::STATUS_ERROR,
        (1, _) => token::STATUS_WARNING,
        (_, true) => token::NODE_BORDER_HOVER,
        _ => token::NODE_BORDER,
    });
    let height = if collapsed { geom::HEADER_H } else { b.size.y };
    let mut root = commands.spawn((
        NodeView {
            id: info.id.clone(),
        },
        Node {
            width: Val::Px(NODE_W),
            height: Val::Px(height),
            border: UiRect::all(Val::Px(BORDER)),
            // The mockup's radius, and a drop shadow under the box (a selected node's glow
            // replaces it, below).
            border_radius: BorderRadius::all(Val::Px(8.0)),
            ..abs(b.pos.x, b.pos.y)
        },
        BackgroundColor(theme.color(&token::NODE_BODY)),
        BorderColor::all(border),
        ZIndex(if info.selected { 2 } else { 1 }),
        Pickable::IGNORE,
        ChildOf(canvas),
        Name::new(format!("node {}", info.id)),
    ));
    // (A graph with more than `SHADOW_MAX_NODES` nodes draws no shadow: it is one more instance to
    // extract and draw for each, and the canvas has a budget of 200 nodes.)
    if shadow {
        root.insert(BoxShadow::new(
            theme.color_a(&token::SHADOW_POPOVER, 0.8),
            Val::Px(0.0),
            Val::Px(4.0),
            Val::Px(0.0),
            Val::Px(12.0),
        ));
    }
    if info.selected {
        // The selection's glow replaces the shadow.
        root.insert(selected_look(theme));
    }
    let root = root.id();
    // The title bar is a gradient with a hard stop on the box itself (no entity of its own): the
    // category color over the body for the first 28 px.
    let fill = header_fill(theme, &info.category.token);
    commands
        .entity(root)
        .insert(BackgroundGradient::from(LinearGradient {
            angle: LinearGradient::TO_BOTTOM,
            stops: vec![
                ColorStop::px(fill, 0.0),
                ColorStop::px(fill, geom::HEADER_H - BORDER),
                ColorStop::px(Color::NONE, geom::HEADER_H - BORDER),
                ColorStop::px(Color::NONE, geom::HEADER_H),
            ],
            color_space: InterpolationColorSpace::Srgba,
        }));
    if info.muted {
        // A muted node must be unmistakable (§4.2): the header is hatched, in diagonal stripes of
        // the category color and a darker one; the body is veiled below.
        commands.entity(root).insert(muted_header(theme, fill));
        let veil = theme.color(&token::SURFACE_CANVAS).with_alpha(0.45);
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(-BORDER),
                right: Val::Px(-BORDER),
                top: Val::Px(geom::HEADER_H - BORDER),
                bottom: Val::Px(-BORDER),
                border_radius: BorderRadius::bottom(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(veil),
            ZIndex(3),
            Pickable::IGNORE,
            ChildOf(root),
            Name::new("muted veil"),
        ));
    }
    let header = root;
    // The category icon (the category color, lightened) and the title.
    commands.spawn((
        theme.fonts.icon_text(
            if info.muted {
                Icon::Mute
            } else {
                info.category.icon
            },
            14.0,
            if info.muted {
                theme.color(&token::NODE_ICON_MUTED)
            } else {
                cat_color.mix_toward(Color::WHITE, 0.2)
            },
        ),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0 - BORDER),
            top: Val::Px((geom::HEADER_H - 14.0) * 0.5 - BORDER),
            ..default()
        },
        Pickable::IGNORE,
        ChildOf(header),
    ));
    let room = NODE_W - 28.0 - geom::COLLAPSE_FROM_RIGHT - 12.0;
    // (Semibold Inter is wider than the 0.54 em of the regular weight.)
    let title_w = |s: &str| text_w(s, 13.0, false) * 1.12;
    let title = if title_w(&info.title) <= room {
        info.title.clone()
    } else {
        fit_text(&info.title, room / 1.12, 13.0)
    };
    let mut t = commands.spawn((
        Text::new(title.clone()),
        font(theme, TextRole::BodyStrong),
        LineHeight::Px(geom::HEADER_H - BORDER * 2.0),
        TextColor(theme.color(&token::NODE_TITLE)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        abs(28.0 - BORDER, 0.0),
        Pickable::IGNORE,
        ChildOf(header),
    ));
    if let Some(label) = &info.label {
        // The author's label follows the title, in the tertiary color (the op is not lost).
        let left = room - title_w(&title) - 10.0;
        // Room for at least a few letters, else the title has the bar to itself.
        if left >= 30.0 {
            let shown = fit_text(label, left, 11.0);
            t.with_child((
                TextSpan::new(format!("  {shown}")),
                font(theme, TextRole::Caption),
                TextColor(theme.color(&token::TEXT_TERTIARY)),
            ));
        }
    }
    // The chevron and the eye.
    let icon_at = |center: Vec2| Node {
        position_type: PositionType::Absolute,
        left: Val::Px(center.x - 7.0 - BORDER),
        top: Val::Px(center.y - 7.0 - BORDER),
        ..default()
    };
    if let Some(ch) = b.chevron {
        commands.spawn((
            ChevronIcon,
            theme.fonts.icon_text(
                match info.fold {
                    Fold::Full => Icon::ChevronDown,
                    _ => Icon::ChevronRight,
                },
                14.0,
                theme.color(&token::NODE_ICON_MUTED),
            ),
            icon_at(ch),
            Pickable::IGNORE,
            ChildOf(header),
        ));
    }
    if let Some(open) = info.eye {
        commands.spawn((
            EyeIcon,
            theme.fonts.icon_text(
                if open { Icon::Eye } else { Icon::EyeOff },
                14.0,
                theme.color(if open {
                    token::NODE_ICON
                } else {
                    token::NODE_ICON_MUTED
                }),
            ),
            icon_at(Vec2::new(
                NODE_W - geom::EYE_FROM_RIGHT,
                geom::HEADER_H * 0.5,
            )),
            Pickable::IGNORE,
            ChildOf(header),
        ));
    }
    // A badge on the title bar's corner when the node has a problem: red for an error, amber for
    // a warning.
    if info.diag > 0 {
        let color = theme.color(if info.diag == 2 {
            token::STATUS_ERROR
        } else {
            token::STATUS_WARNING
        });
        let badge = commands
            .spawn((
                NodeBadge,
                Node {
                    width: Val::Px(18.0),
                    height: Val::Px(18.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::MAX,
                    ..abs(NODE_W - BORDER - 10.0, -9.0)
                },
                BackgroundColor(color),
                BorderColor::all(theme.color(&token::SURFACE_CANVAS)),
                ZIndex(3),
                Pickable::IGNORE,
                ChildOf(root),
            ))
            .id();
        commands.spawn((
            Text::new("!"),
            font(theme, TextRole::CaptionStrong),
            TextColor(theme.color(&token::NODE_BADGE_TEXT)),
            Pickable::IGNORE,
            ChildOf(badge),
        ));
    }
    // Everything under the title bar: collapsed by the zoom it is not spawned at all, a tick for
    // each port stands for it.
    if collapsed {
        spawn_ticks(commands, theme, root, b);
        return Spawned { root };
    }
    if info.fold == Fold::Title {
        return Spawned { root };
    }
    let dim = theme.color(&token::NODE_LABEL);
    // The names of the inputs, one line per row: one entity for all of them.
    if info.fold != Fold::Title && !info.inputs.is_empty() {
        // One line per row: the captions' rows are blank here (they have their own text).
        let total = info
            .rows_of
            .iter()
            .copied()
            .max()
            .map_or(0, |m| m + 1)
            .max(info.inputs.len());
        let mut lines: Vec<&str> = vec![""; total];
        for (i, r) in info.inputs.iter().enumerate() {
            let row = info.rows_of.get(i).copied().unwrap_or(i);
            if row < lines.len() {
                lines[row] = r.name.as_str();
            }
        }
        commands.spawn((
            Text::new(lines.join("\n")),
            font(theme, TextRole::Small),
            LineHeight::Px(geom::ROW_H),
            TextColor(dim),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            at(LABEL_X, geom::HEADER_H + geom::TOP_PAD),
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
    if !info.outputs.is_empty() {
        commands.spawn((
            Text::new(
                info.outputs
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            font(theme, TextRole::Small),
            LineHeight::Px(geom::ROW_H),
            TextColor(dim),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                justify: Justify::Right,
            },
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(LABEL_X - BORDER),
                top: Val::Px(geom::HEADER_H + geom::TOP_PAD - BORDER),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
    // The ports.
    for (i, r) in info.inputs.iter().enumerate() {
        let bad = info.bad_ports.iter().any(|p| p == &r.name);
        spawn_port(
            commands,
            theme,
            root,
            &info.id,
            &r.name,
            true,
            PortShape::of(r.ty),
            r.ty,
            Vec2::new(0.0, geom::row_y(info.rows_of.get(i).copied().unwrap_or(i))),
            r.required,
            bad,
        );
    }
    for (i, r) in info.outputs.iter().enumerate() {
        spawn_port(
            commands,
            theme,
            root,
            &info.id,
            &r.name,
            false,
            PortShape::of(r.ty),
            r.ty,
            Vec2::new(NODE_W, geom::row_y(i)),
            false,
            false,
        );
    }
    // The Surface Output's captions and its "+ N more ports" row.
    for (row, text, dim) in &info.captions {
        commands.spawn((
            Text::new(text.clone()),
            font(theme, TextRole::Caption),
            LineHeight::Px(geom::ROW_H),
            TextColor(theme.color(if *dim {
                token::TEXT_DISABLED
            } else {
                token::TEXT_TERTIARY
            })),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            abs(
                LABEL_X,
                geom::HEADER_H + geom::TOP_PAD + *row as f32 * geom::ROW_H - BORDER,
            ),
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
    if let Some((row, n)) = info.more {
        commands.spawn((
            Text::new(format!("+ {n} more ports")),
            font(theme, TextRole::Caption),
            LineHeight::Px(geom::ROW_H),
            TextColor(theme.color(&token::TEXT_TERTIARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            abs(
                LABEL_X,
                geom::HEADER_H + geom::TOP_PAD + row as f32 * geom::ROW_H - BORDER,
            ),
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
    // The fields: live controls on a hot node, a text on a rounded field otherwise.
    spawn_fields(commands, theme, root, b, info, hot);
    if let Some(t) = b.thumb {
        spawn_thumb(
            commands,
            theme,
            root,
            &info.id,
            t,
            &info.preview,
            hot,
            atlas,
        );
    }
    Spawned { root }
}

/// The selected look of a node: a 2 px outline in the graph's accent and a soft glow.
pub(super) fn selected_look(theme: &PrismTheme) -> impl Bundle {
    let accent = theme.color(&token::ACCENT_GRAPH);
    (
        Outline {
            width: Val::Px(2.0),
            offset: Val::Px(0.0),
            color: accent,
        },
        BoxShadow::new(
            accent.with_alpha(0.28),
            Val::Px(0.0),
            Val::Px(0.0),
            Val::Px(1.0),
            Val::Px(10.0),
        ),
    )
}

/// `s` cut to fit `room` px at `px`, with an ellipsis.
fn fit_text(s: &str, room: f32, px: f32) -> String {
    if text_w(s, px, false) <= room {
        return s.to_string();
    }
    let keep = ((room / (px * 0.54)) as usize).saturating_sub(1).max(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('\u{2026}');
    out
}

/// A tick for each port at the edges of a title bar (a node below zoom 0.4): a strip of marks on
/// the left for the inputs and on the right for the outputs, one entity each.
fn spawn_ticks(commands: &mut Commands, theme: &PrismTheme, root: Entity, b: &NodeBox) {
    let tick = |n: usize, right: bool| {
        let n = n.min(6);
        let h = (n as f32 * 4.0 - 2.0).max(2.0);
        let top = (geom::HEADER_H - h) * 0.5 - BORDER;
        let stops: Vec<ColorStop> = (0..n)
            .flat_map(|i| {
                let c = theme.color(&token::NODE_ICON_MUTED);
                let a = i as f32 * 4.0;
                [
                    ColorStop::px(c, a),
                    ColorStop::px(c, a + 2.0),
                    ColorStop::px(Color::NONE, a + 2.0),
                    ColorStop::px(Color::NONE, a + 4.0),
                ]
            })
            .collect();
        let mut e = Node {
            width: Val::Px(3.0),
            height: Val::Px(h),
            position_type: PositionType::Absolute,
            top: Val::Px(top),
            ..default()
        };
        if right {
            e.right = Val::Px(2.0);
        } else {
            e.left = Val::Px(2.0);
        }
        (
            e,
            BackgroundGradient::from(LinearGradient {
                angle: LinearGradient::TO_BOTTOM,
                stops,
                color_space: InterpolationColorSpace::Srgba,
            }),
            Pickable::IGNORE,
            ChildOf(root),
        )
    };
    if !b.inputs.is_empty() {
        commands.spawn(tick(b.inputs.len(), false));
    }
    if !b.outputs.is_empty() {
        commands.spawn(tick(b.outputs.len(), true));
    }
}

/// The fields of a node: what each unwired input shows, and the controls of a `Const`, a mask, a
/// condition and a property.
fn spawn_fields(
    commands: &mut Commands,
    theme: &PrismTheme,
    root: Entity,
    _b: &NodeBox,
    info: &NodeInfo,
    hot: bool,
) {
    let field_bg = theme.color(&token::SURFACE_HIGH);
    let text = theme.color(&token::TEXT_PRIMARY);
    let dim = theme.color(&token::TEXT_TERTIARY);
    // The pill: 18 px tall, centered in the row.
    let pill = |r: Rect| Node {
        width: Val::Px(r.width()),
        height: Val::Px(18.0),
        padding: UiRect::axes(Val::Px(6.0), Val::Px(0.0)),
        align_items: AlignItems::Center,
        border_radius: BorderRadius::all(Val::Px(3.0)),
        overflow: Overflow::clip(),
        ..at(r.min.x, r.min.y + 3.0)
    };
    for bc in &info.controls {
        let rect = field_rect(bc.slot, &FieldKind::of(&bc.control.kind), info);
        if hot {
            // The real control (G6): scrub, type, pick, choose.
            let holder = commands
                .spawn((
                    Node {
                        width: Val::Px(rect.width()),
                        height: Val::Px(geom::ROW_H),
                        align_items: AlignItems::Center,
                        ..at(rect.min.x, rect.min.y)
                    },
                    // The holder is layout only: the control inside it takes the pointer, the
                    // rest of the row stays the canvas's.
                    Pickable::IGNORE,
                    ChildOf(root),
                ))
                .id();
            spawn_control(commands, holder, &bc.control);
        } else {
            let (txt, swatch, dimmed) = info
                .pill
                .0
                .iter()
                .find(|(s, ..)| *s == bc.slot)
                .map(|(_, t, sw, d)| (t.clone(), *sw, *d))
                .unwrap_or_default();
            match swatch {
                Some(c) => {
                    commands.spawn((
                        Node {
                            border: UiRect::all(Val::Px(1.0)),
                            ..pill(rect)
                        },
                        BackgroundColor(Color::linear_rgba(c[0], c[1], c[2], 1.0)),
                        BorderColor::all(theme.color(&token::BORDER_DEFAULT)),
                        Pickable::IGNORE,
                        ChildOf(root),
                    ));
                }
                None => {
                    commands.spawn((
                        Text::new(txt),
                        font(theme, TextRole::MonoSmall),
                        LineHeight::Px(18.0),
                        TextColor(if dimmed { dim } else { text }),
                        TextLayout {
                            linebreak: LineBreak::NoWrap,
                            ..default()
                        },
                        BackgroundColor(field_bg),
                        pill(rect),
                        Pickable::IGNORE,
                        ChildOf(root),
                    ));
                }
            }
        }
    }
    // The rows that have no control: a constant on the port, or the port's default, dim.
    let col = LABEL_X + info.label_w + 10.0;
    for (i, r) in info.inputs.iter().enumerate() {
        let Some((txt, is_default)) = &r.static_text else {
            continue;
        };
        let w = (text_w(txt, 11.0, true) + 14.0).clamp(28.0, NODE_W - col - 10.0);
        let ry = geom::row_y(info.rows_of.get(i).copied().unwrap_or(i));
        let rect = Rect::from_corners(
            Vec2::new(col, ry - geom::ROW_H * 0.5),
            Vec2::new(col + w, ry + geom::ROW_H * 0.5),
        );
        commands.spawn((
            Text::new(txt.clone()),
            font(theme, TextRole::MonoSmall),
            LineHeight::Px(18.0),
            TextColor(if *is_default { dim } else { text }),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            BackgroundColor(field_bg),
            pill(rect),
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
    // A constant without a control (a matrix, a string): its text, with its swatch.
    if let Some((v, swatch)) = &info.value {
        let rect = Rect::from_corners(
            Vec2::new(LABEL_X, geom::row_y(0) - geom::ROW_H * 0.5),
            Vec2::new(
                LABEL_X + (text_w(v, 11.0, true) + 14.0).min(120.0),
                geom::row_y(0) + geom::ROW_H * 0.5,
            ),
        );
        match swatch {
            Some(c) => {
                commands.spawn((
                    Node {
                        border: UiRect::all(Val::Px(1.0)),
                        ..pill(rect)
                    },
                    BackgroundColor(Color::linear_rgba(c[0], c[1], c[2], 1.0)),
                    BorderColor::all(theme.color(&token::BORDER_DEFAULT)),
                    Pickable::IGNORE,
                    ChildOf(root),
                ));
            }
            None => {
                commands.spawn((
                    Text::new(v.clone()),
                    font(theme, TextRole::MonoSmall),
                    LineHeight::Px(18.0),
                    TextColor(text),
                    TextLayout {
                        linebreak: LineBreak::NoWrap,
                        ..default()
                    },
                    BackgroundColor(field_bg),
                    pill(rect),
                    Pickable::IGNORE,
                    ChildOf(root),
                ));
            }
        }
    }
}

/// The hatched placeholder of a thumbnail that has not been drawn: diagonal stripes in two
/// grays, never black.
fn skeleton_gradient(theme: &PrismTheme, side: Vec2) -> BackgroundGradient {
    let a = theme.color(&token::SURFACE_HIGH);
    let b = theme.color(&token::SURFACE_FLOAT);
    let period = 7.0;
    let len = (side.x + side.y) * std::f32::consts::FRAC_1_SQRT_2;
    let n = (len / period).ceil() as usize + 1;
    let mut stops = Vec::with_capacity(n * 2);
    for i in 0..n {
        let c = if i % 2 == 0 { a } else { b };
        stops.push(ColorStop::px(c, i as f32 * period));
        stops.push(ColorStop::px(c, (i + 1) as f32 * period));
    }
    // The hatch, and over it the shimmer: a soft highlight that sweeps across (`shimmer`).
    BackgroundGradient(vec![
        Gradient::Linear(LinearGradient {
            angle: LinearGradient::TO_BOTTOM_RIGHT,
            stops,
            color_space: InterpolationColorSpace::Srgba,
        }),
        sweep(theme, None),
    ])
}

/// The highlight of the skeleton's shimmer centered at `center` (0 to 1 across the tile), or
/// nothing (`None`: reduced motion, or between two sweeps).
fn sweep(theme: &PrismTheme, center: Option<f32>) -> Gradient {
    let (hi, none) = (theme.color_a(&token::TEXT_PRIMARY, 0.10), Color::NONE);
    let c = center.unwrap_or(0.5).clamp(-0.5, 1.5);
    let w = 0.22;
    let at = |v: f32| Val::Percent(v.clamp(0.0, 1.0) * 100.0);
    let (a, b, d) = if center.is_some() {
        (none, hi, none)
    } else {
        (none, none, none)
    };
    Gradient::Linear(LinearGradient {
        angle: std::f32::consts::FRAC_PI_2,
        stops: vec![
            ColorStop::new(a, Val::Percent(0.0)),
            ColorStop::new(a, at(c - w)),
            ColorStop::new(b, at(c)),
            ColorStop::new(d, at(c + w)),
            ColorStop::new(d, Val::Percent(100.0)),
        ],
        color_space: InterpolationColorSpace::Srgba,
    })
}

/// Moves the shimmer of every skeleton thumbnail (one sweep per second and a half, the same for
/// all of them); under reduced motion it stays still and shows nothing. Nothing runs without a
/// skeleton.
pub(crate) fn shimmer(
    time: Res<Time<Real>>,
    theme: Res<PrismTheme>,
    mut skeletons: Query<&mut BackgroundGradient, With<ThumbSkeleton>>,
    mut still: Local<bool>,
) {
    if skeletons.is_empty() {
        *still = false;
        return;
    }
    if theme.reduce_motion {
        // Already still: the sweep was written without a center.
        if *still {
            return;
        }
        *still = true;
        for mut g in &mut skeletons {
            if g.0.len() > 1 {
                g.0[1] = sweep(&theme, None);
            }
        }
        return;
    }
    *still = false;
    let phase = (time.elapsed_secs() / 1.5).fract();
    let center = -0.25 + phase * 1.5;
    for mut g in &mut skeletons {
        if g.0.len() > 1 {
            g.0[1] = sweep(&theme, Some(center));
        }
    }
}

/// The preview slot under the ports: the tile, a hatched skeleton while it is not drawn, or the
/// reason there is none (a gray tile with an icon: the reason is in the tooltip). On a hot node the
/// size and shape buttons sit on the picture's corner.
#[allow(clippy::too_many_arguments)]
fn spawn_thumb(
    commands: &mut Commands,
    theme: &PrismTheme,
    root: Entity,
    node: &str,
    t: Rect,
    info: &PreviewInfo,
    hot: bool,
    atlas: Option<&Handle<Image>>,
) {
    let size = t.size();
    let frame = Node {
        width: Val::Px(size.x),
        height: Val::Px(size.y),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(5.0)),
        overflow: Overflow::clip(),
        ..at(t.min.x, t.min.y)
    };
    let slot_border = theme.color(&token::NODE_SLOT_BORDER);
    match info {
        PreviewInfo::Tile { rect, stale, .. } => {
            // One entity: the tile is the slot's own image. A tile that is not there (no atlas)
            // is a skeleton, not a black square.
            if let Some(image) = atlas {
                commands.spawn((
                    ThumbPicture {
                        node: node.to_string(),
                    },
                    ImageNode {
                        image: image.clone(),
                        rect: Some(Rect::new(
                            rect[0] as f32,
                            rect[1] as f32,
                            rect[2] as f32,
                            rect[3] as f32,
                        )),
                        // A picture older than the graph is dimmed until the new one is drawn.
                        color: Color::WHITE.with_alpha(if *stale { 0.45 } else { 1.0 }),
                        ..default()
                    },
                    frame,
                    BorderColor::all(theme.color_a(&token::TEXT_PRIMARY, 0.1)),
                    Pickable::IGNORE,
                    ChildOf(root),
                    Name::new("thumbnail"),
                ));
            } else {
                commands.spawn((
                    ThumbSkeleton {
                        node: node.to_string(),
                    },
                    frame,
                    BackgroundColor(theme.color(&token::SURFACE_HIGH)),
                    skeleton_gradient(theme, size),
                    BorderColor::all(slot_border),
                    Pickable::IGNORE,
                    ChildOf(root),
                    Name::new("thumbnail skeleton"),
                ));
            }
        }
        PreviewInfo::Pending { .. } => {
            commands.spawn((
                ThumbSkeleton {
                    node: node.to_string(),
                },
                frame,
                BackgroundColor(theme.color(&token::SURFACE_HIGH)),
                skeleton_gradient(theme, size),
                BorderColor::all(slot_border),
                Pickable::IGNORE,
                ChildOf(root),
                Name::new("thumbnail skeleton"),
            ));
        }
        PreviewInfo::Why(_) => {
            let slot = commands
                .spawn((
                    frame,
                    BackgroundColor(theme.color(&token::SURFACE_HIGH)),
                    BorderColor::all(slot_border),
                    Pickable::IGNORE,
                    ChildOf(root),
                    Name::new("thumbnail unavailable"),
                ))
                .id();
            commands.spawn((
                theme
                    .fonts
                    .icon_text(Icon::EyeOff, 14.0, theme.color(&token::NODE_ICON_MUTED)),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(8.0),
                    top: Val::Px((size.y - 2.0 - 14.0) * 0.5),
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(slot),
            ));
            commands.spawn((
                Text::new(match info {
                    PreviewInfo::Why(why) => {
                        format!(
                            "no picture: {}",
                            prism_inspector_core::graph::why_short(why)
                        )
                    }
                    _ => "no picture".to_string(),
                }),
                font(theme, TextRole::Caption),
                LineHeight::Px(size.y - 2.0),
                TextColor(theme.color(&token::TEXT_TERTIARY)),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(28.0),
                    top: Val::Px(0.0),
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(slot),
            ));
        }
        PreviewInfo::Off => {}
    }
    // The size and the shape buttons, on the picture (not on the reason), when the node is hot.
    if hot && info.is_picture() {
        let (size_btn, shape_btn) = geom::thumb_buttons(t);
        let (large, sphere) = match info {
            PreviewInfo::Tile { large, sphere, .. } | PreviewInfo::Pending { large, sphere } => {
                (*large, *sphere)
            }
            _ => (false, false),
        };
        let btn_bg = theme.color(&token::NODE_BUTTON_BG);
        let ink = theme.color(&token::NODE_ICON);
        let place = |r: Rect| at(r.min.x, r.min.y);
        commands.spawn((
            Text::new(if large { "L" } else { "S" }),
            font(theme, TextRole::CaptionStrong),
            LineHeight::Px(geom::THUMB_BTN),
            TextColor(ink),
            Node {
                width: Val::Px(geom::THUMB_BTN),
                height: Val::Px(geom::THUMB_BTN),
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..place(size_btn)
            },
            BackgroundColor(btn_bg),
            TextLayout {
                justify: Justify::Center,
                ..default()
            },
            ZIndex(2),
            Pickable::IGNORE,
            ChildOf(root),
        ));
        commands.spawn((
            theme
                .fonts
                .icon_text(if sphere { Icon::Sphere } else { Icon::Cube }, 12.0, ink),
            Node {
                width: Val::Px(geom::THUMB_BTN),
                height: Val::Px(geom::THUMB_BTN),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..place(shape_btn)
            },
            BackgroundColor(btn_bg),
            ZIndex(2),
            Pickable::IGNORE,
            ChildOf(root),
        ));
    }
}

/// A reroute: a 10 px dot in the type color on a 20 px box (the box is where it is grabbed).
fn spawn_reroute(
    commands: &mut Commands,
    theme: &PrismTheme,
    canvas: Entity,
    b: &NodeBox,
    info: &NodeInfo,
) -> Spawned {
    let ty = info
        .outputs
        .first()
        .and_then(|o| o.ty)
        .or_else(|| info.inputs.first().and_then(|i| i.ty));
    let color = type_color(theme, ty);
    let root = commands
        .spawn((
            NodeView {
                id: info.id.clone(),
            },
            Node {
                width: Val::Px(geom::REROUTE_SIZE),
                height: Val::Px(geom::REROUTE_SIZE),
                ..abs(b.pos.x, b.pos.y)
            },
            ZIndex(if info.selected { 2 } else { 1 }),
            Pickable::IGNORE,
            ChildOf(canvas),
            Name::new(format!("reroute {}", info.id)),
        ))
        .id();
    let d = geom::REROUTE_DOT;
    let mut dot = commands.spawn((
        Node {
            width: Val::Px(d),
            height: Val::Px(d),
            border_radius: BorderRadius::MAX,
            ..abs(
                (geom::REROUTE_SIZE - d) * 0.5,
                (geom::REROUTE_SIZE - d) * 0.5,
            )
        },
        BackgroundColor(color),
        PortDot {
            node: info.id.clone(),
            port: "out".into(),
            input: false,
            rest: color,
            shape: PortShape::Circle,
            ring: false,
        },
        Outline {
            width: Val::Px(2.0),
            offset: Val::Px(0.0),
            color: if info.selected {
                theme.color(&token::ACCENT_GRAPH)
            } else if info.diag == 2 {
                theme.color(&token::STATUS_ERROR)
            } else {
                theme.color(&token::SURFACE_CANVAS)
            },
        },
        Pickable::IGNORE,
        ChildOf(root),
    ));
    if info.selected {
        dot.insert(BoxShadow::new(
            theme.color(&token::ACCENT_GRAPH).with_alpha(0.35),
            Val::Px(0.0),
            Val::Px(0.0),
            Val::Px(1.0),
            Val::Px(8.0),
        ));
    }
    Spawned { root }
}
