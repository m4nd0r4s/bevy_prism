//! The canvas's geometry, as pure functions: the view (`screen = zoom * p + offset`), the zoom
//! policy (prism-c9z.28), the layout of a node box and where its ports are, the wire's Bezier curve
//! and its CPU hit test and culling (prism-c9z.30), and the marquee.
//!
//! Everything the gestures need to know about "what is under the pointer" is computed here from the
//! graph's layout, never from the UI entities, so the same answer holds at any zoom, with the nodes
//! collapsed, and in a test with no UI at all.

use bevy::math::{Rect, Vec2};
use prism_nodes::Ty;
use prism_nodes::edit::Accepts;

/// Width of a node box (canvas units). §4.2: 200, was 180.
pub const NODE_W: f32 = 200.0;
/// Height of the title bar. §4.2: 28, was 26.
pub const HEADER_H: f32 = 28.0;
/// Where the preview's eye sits in the title bar: its distance from the right edge.
pub const EYE_FROM_RIGHT: f32 = 16.0;
/// Where the collapse chevron sits in the title bar: its distance from the right edge.
pub const COLLAPSE_FROM_RIGHT: f32 = 40.0;
/// Side of the buttons in a title bar (the eye, the chevron): §4.4 says 20.
pub const HEADER_BTN: f32 = 20.0;
/// Side of the small buttons on a thumbnail (size and shape).
pub const THUMB_BTN: f32 = 16.0;
/// Height of a port row.
pub const ROW_H: f32 = 24.0;
/// Space between the title bar and the first row.
pub const TOP_PAD: f32 = 4.0;
/// Space under the last row.
pub const PAD_BOTTOM: f32 = 8.0;
/// Radius of a port glyph (an 8 px glyph).
pub const PORT_R: f32 = 4.0;
/// How near the pointer must be to a port to take it (canvas units, at least): 16 px at zoom 1.
pub const PORT_HIT: f32 = 16.0;
/// A port's hit radius is never below this many screen px (§4.4: nothing under 12 px).
pub const PORT_HIT_MIN_PX: f32 = 12.0;
/// The box of a reroute (a 10 px dot with room to grab it).
pub const REROUTE_SIZE: f32 = 20.0;
/// The dot of a reroute.
pub const REROUTE_DOT: f32 = 10.0;
/// How near the pointer must be to a wire to take it (screen px).
pub const WIRE_HIT_PX: f32 = 6.0;
/// The grid nodes snap to (canvas units); `Alt` turns it off.
pub const SNAP: f32 = 8.0;
/// Below this zoom a node is its title bar only (prism-c9z.28).
pub const COLLAPSE_BELOW: f32 = 0.4;
/// The smallest zoom.
pub const MIN_ZOOM: f32 = 0.25;

/// The largest zoom for a display: text is a bitmap scaled by the zoom, so a non-retina screen stops
/// at 2 and a scale-factor-2 one goes to 3 (prism-c9z.28).
pub fn max_zoom(scale_factor: f32) -> f32 {
    if scale_factor >= 2.0 { 3.0 } else { 2.0 }
}

/// A node is its title bar only at this zoom.
pub fn collapsed(zoom: f32) -> bool {
    zoom < COLLAPSE_BELOW
}

/// A canvas point in view coordinates.
pub fn to_view(p: Vec2, zoom: f32, offset: Vec2) -> Vec2 {
    p * zoom + offset
}

/// A view point in canvas coordinates.
pub fn to_canvas(p: Vec2, zoom: f32, offset: Vec2) -> Vec2 {
    (p - offset) / zoom
}

/// Zooms by `factor` around the view point `pivot` (the canvas point under it stays under it),
/// within `[MIN_ZOOM, max]`. Returns the new zoom and offset.
pub fn zoom_about(zoom: f32, offset: Vec2, factor: f32, pivot: Vec2, max: f32) -> (f32, Vec2) {
    let new = (zoom * factor).clamp(MIN_ZOOM, max);
    let k = new / zoom;
    (new, pivot - (pivot - offset) * k)
}

/// The zoom and offset that fit the canvas rectangle `rect` in a `view`-sized area with `margin`
/// px around it. A single point or a tiny rectangle does not zoom past 1.
pub fn frame(rect: Rect, view: Vec2, margin: f32, max: f32) -> (f32, Vec2) {
    let size = rect.size().max(Vec2::splat(1.0));
    let avail = (view - Vec2::splat(2.0 * margin)).max(Vec2::splat(1.0));
    let zoom = (avail.x / size.x)
        .min(avail.y / size.y)
        .clamp(MIN_ZOOM, max.min(1.0));
    let center = rect.center();
    (zoom, view * 0.5 - center * zoom)
}

/// The canvas rectangle a view of `view` px shows.
pub fn visible(view: Vec2, zoom: f32, offset: Vec2) -> Rect {
    Rect::from_corners(
        to_canvas(Vec2::ZERO, zoom, offset),
        to_canvas(view, zoom, offset),
    )
}

/// `v` snapped to the grid.
pub fn snap(v: f32) -> f32 {
    (v / SNAP).round() * SNAP
}

/// [`snap`] for a position, or the position itself when `on` is false.
pub fn snap_pos(p: Vec2, on: bool) -> Vec2 {
    if on {
        Vec2::new(snap(p.x), snap(p.y))
    } else {
        p
    }
}

/// One port of a node, as the canvas lays it out.
#[derive(Clone, Debug, PartialEq)]
pub struct PortView {
    /// The port's name.
    pub name: String,
    /// The type of the wire (outputs) or what the port takes (inputs).
    pub ty: Option<Ty>,
    /// What an input takes (outputs: `Any`).
    pub accepts: Accepts,
    /// Center, relative to the node's top left corner (canvas units).
    pub at: Vec2,
    /// An input that must be wired: no default, not optional, and nothing arrives (§4.2's
    /// required-port marker).
    pub required: bool,
    /// A wire arrives at (input) or leaves from (output) this port.
    pub connected: bool,
}

/// How much of a node's body is shown (the chevron and `H`, §4.2): view state, never saved in the
/// graph.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fold {
    /// Every port, the inline values and the preview.
    #[default]
    Full,
    /// Only the ports that have a wire (Blender's hide-unconnected-sockets).
    Connected,
    /// The title bar: every port meets at the middle of its edges.
    Title,
}

impl Fold {
    /// The next state of the chevron: full, connected only, title bar, full.
    pub fn next(self) -> Self {
        match self {
            Fold::Full => Fold::Connected,
            Fold::Connected => Fold::Title,
            Fold::Title => Fold::Full,
        }
    }
}

/// A node box on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeBox {
    /// The node's id.
    pub id: String,
    /// Top left corner.
    pub pos: Vec2,
    /// Size.
    pub size: Vec2,
    /// The eye of the preview, in the title bar: its center, relative to the top left corner
    /// (`None`: the node has no eye).
    pub eye: Option<Vec2>,
    /// The thumbnail slot under the ports, relative to the top left corner (`None`: eye closed).
    pub thumb: Option<Rect>,
    /// The input ports, top to bottom.
    pub inputs: Vec<PortView>,
    /// The output ports.
    pub outputs: Vec<PortView>,
    /// The collapse chevron in the title bar: its center, relative to the top left corner
    /// (`None`: a reroute has no title bar).
    pub chevron: Option<Vec2>,
    /// How much of the body is shown.
    pub fold: Fold,
    /// A reroute: a dot, no title bar; its two ports are on the dot's left and right.
    pub reroute: bool,
    /// The Surface Output's `+ N more ports` row: its top, relative to the node (a click on it
    /// opens the advanced ports).
    pub more_y: Option<f32>,
}

/// The height of a node with `rows` port rows (`collapsed`: the title bar only).
pub fn node_height(rows: usize, collapsed: bool) -> f32 {
    if collapsed {
        HEADER_H
    } else {
        HEADER_H + TOP_PAD + rows.max(1) as f32 * ROW_H + PAD_BOTTOM
    }
}

/// Where row `i` has its port, relative to the node's top left corner.
pub fn row_y(i: usize) -> f32 {
    HEADER_H + TOP_PAD + (i as f32 + 0.5) * ROW_H
}

/// The size and shape buttons of a thumbnail slot `thumb` (relative to the node): the top right
/// corner of the picture, the size button left of the shape button.
pub fn thumb_buttons(thumb: Rect) -> (Rect, Rect) {
    let top = thumb.min.y + 2.0;
    let shape = Rect::from_corners(
        Vec2::new(thumb.max.x - 2.0 - THUMB_BTN, top),
        Vec2::new(thumb.max.x - 2.0, top + THUMB_BTN),
    );
    let size = Rect::from_corners(
        Vec2::new(shape.min.x - 2.0 - THUMB_BTN, top),
        Vec2::new(shape.min.x - 2.0, top + THUMB_BTN),
    );
    (size, shape)
}

impl NodeBox {
    /// The rectangle (canvas units); `collapsed` is the title bar only.
    pub fn rect(&self, collapsed: bool) -> Rect {
        let h = if collapsed && !self.reroute {
            HEADER_H
        } else {
            self.size.y
        };
        Rect::from_corners(self.pos, self.pos + Vec2::new(self.size.x, h))
    }

    /// Where an output port is (canvas units). Collapsed (by the zoom, or the node's own fold to
    /// the title bar), they all meet at the middle of the title bar's right edge.
    pub fn output_at(&self, i: usize, collapsed: bool) -> Vec2 {
        if self.reroute {
            self.pos + self.outputs[i].at
        } else if collapsed || self.fold == Fold::Title {
            self.pos + Vec2::new(self.size.x, HEADER_H * 0.5)
        } else {
            self.pos + self.outputs[i].at
        }
    }

    /// Where an input port is (canvas units).
    pub fn input_at(&self, i: usize, collapsed: bool) -> Vec2 {
        if self.reroute {
            self.pos + self.inputs[i].at
        } else if collapsed || self.fold == Fold::Title {
            self.pos + Vec2::new(0.0, HEADER_H * 0.5)
        } else {
            self.pos + self.inputs[i].at
        }
    }

    /// The ports can be picked: not while the zoom collapses the nodes, nor when the node is
    /// folded to its title bar (its ports all sit on one point).
    pub fn ports_live(&self, collapsed: bool) -> bool {
        self.reroute || !(collapsed || self.fold == Fold::Title)
    }
}

/// What is under a canvas point.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    /// Nothing.
    Empty,
    /// An output port: `(node index, output index)`.
    Output(usize, usize),
    /// An input port: `(node index, input index)`.
    Input(usize, usize),
    /// A node's body or title.
    Node(usize),
    /// The eye in a node's title bar.
    Eye(usize),
    /// The collapse chevron in a node's title bar.
    Collapse(usize),
    /// The size button of a node's thumbnail.
    ThumbSize(usize),
    /// The shape button of a node's thumbnail.
    ThumbShape(usize),
    /// A wire (index into the wire list).
    Wire(usize),
    /// The title bar of a group's frame (index into the group list).
    Group(usize),
    /// A sticky note (index into the graph's comments).
    Comment(usize),
    /// The resize corner of a sticky note.
    CommentResize(usize),
}

/// Space between a group's nodes and its frame.
pub const GROUP_PAD: f32 = 16.0;
/// Height of a group's title bar (above the frame's nodes).
pub const GROUP_TITLE_H: f32 = 24.0;
/// Side of a sticky note's resize corner.
pub const RESIZE_HANDLE: f32 = 16.0;

/// The frame of a group: the box that holds its nodes, grown by [`GROUP_PAD`] with the title bar on
/// top. **Derived**: moving a node never edits a group. `None` when no member is on the canvas.
pub fn group_rect(nodes: &[NodeBox], members: &[String], collapsed: bool) -> Option<Rect> {
    let r = bounds_of(nodes.iter().filter(|b| members.contains(&b.id)), collapsed)?;
    Some(Rect::from_corners(
        r.min - Vec2::new(GROUP_PAD, GROUP_PAD + GROUP_TITLE_H),
        r.max + Vec2::splat(GROUP_PAD),
    ))
}

/// The title bar of a group frame `r`.
pub fn group_title_rect(r: Rect) -> Rect {
    Rect::from_corners(r.min, Vec2::new(r.max.x, r.min.y + GROUP_TITLE_H))
}

/// The six color dots on the title bar of a selected group frame `r` (canvas units), left to right
/// (§4.7): each 12 px, 6 px apart, 10 px from the right edge.
pub fn group_dot_rects(r: Rect) -> [Rect; 6] {
    let top = r.min.y + (GROUP_TITLE_H - 12.0) * 0.5;
    std::array::from_fn(|i| {
        let right = r.max.x - 10.0 - (5 - i) as f32 * 18.0;
        Rect::from_corners(Vec2::new(right - 12.0, top), Vec2::new(right, top + 12.0))
    })
}

/// The resize corner of a note `r`.
pub fn resize_rect(r: Rect) -> Rect {
    Rect::from_corners(r.max - Vec2::splat(RESIZE_HANDLE), r.max)
}

/// What is under the canvas point `p`: a port first (they stick out of the box), then a node (the
/// last one wins, it is drawn on top), then a wire. Ports are not hit while `collapsed`. `wires`
/// holds `(start, end)` in canvas units. `zoom` widens the hit areas so they stay about the same
/// size on screen.
pub fn hit_test(
    p: Vec2,
    nodes: &[NodeBox],
    wires: &[(Vec2, Vec2)],
    zoom: f32,
    collapsed: bool,
) -> Hit {
    hit_test_frames(p, nodes, wires, &[], &[], zoom, collapsed)
}

/// [`hit_test`] with the group frames (their title bars: `groups` holds each group's frame) and
/// the sticky notes (`comments`). Order: ports, nodes, a note's resize corner, a note, wires, a
/// group's title bar (notes and groups are drawn behind the nodes).
pub fn hit_test_frames(
    p: Vec2,
    nodes: &[NodeBox],
    wires: &[(Vec2, Vec2)],
    groups: &[Rect],
    comments: &[Rect],
    zoom: f32,
    collapsed: bool,
) -> Hit {
    // A port's hit radius: 16 px at zoom 1, at least 12 screen px at any zoom, and never more
    // than 16 px (a deep zoom must not make neighbouring rows overlap more).
    let port_r = (PORT_HIT * zoom.min(1.0)).max(PORT_HIT_MIN_PX) / zoom;
    for (n, b) in nodes.iter().enumerate().rev() {
        if !b.ports_live(collapsed) {
            continue;
        }
        // A reroute is a dot: its core is the node, its left side the input, its right the output.
        let core = if b.reroute {
            (REROUTE_DOT * 0.5 + 2.0).max(5.0 / zoom)
        } else {
            0.0
        };
        // The nearest port wins: rows are 24 px apart and the hit radius is 16.
        let mut best: Option<(f32, Hit)> = None;
        let mut take = |d: f32, hit: Hit| {
            if d <= port_r
                && (core == 0.0 || d > core)
                && best.as_ref().is_none_or(|(bd, _)| d < *bd)
            {
                best = Some((d, hit));
            }
        };
        for i in 0..b.outputs.len() {
            let at = b.output_at(i, false);
            if !b.reroute || p.x >= at.x {
                take(at.distance(p), Hit::Output(n, i));
            }
        }
        for i in 0..b.inputs.len() {
            let at = b.input_at(i, false);
            if !b.reroute || p.x < at.x {
                take(at.distance(p), Hit::Input(n, i));
            }
        }
        if let Some((_, hit)) = best {
            return hit;
        }
    }
    // The eye and the chevron are in the title bar (they stay when the node is collapsed); the
    // size and shape buttons are on the picture under the ports.
    let btn_r = (HEADER_BTN * 0.5).max(7.0 / zoom);
    for (n, b) in nodes.iter().enumerate().rev() {
        if let Some(eye) = b.eye
            && (b.pos + eye).distance(p) <= btn_r
        {
            return Hit::Eye(n);
        }
        if let Some(ch) = b.chevron
            && (b.pos + ch).distance(p) <= btn_r
        {
            return Hit::Collapse(n);
        }
        if !collapsed && let Some(t) = b.thumb {
            let (size, shape) = thumb_buttons(t);
            let local = p - b.pos;
            if size.contains(local) {
                return Hit::ThumbSize(n);
            }
            if shape.contains(local) {
                return Hit::ThumbShape(n);
            }
        }
        if b.rect(collapsed).contains(p) {
            return Hit::Node(n);
        }
    }
    for (i, r) in comments.iter().enumerate().rev() {
        if resize_rect(*r).contains(p) {
            return Hit::CommentResize(i);
        }
        if r.contains(p) {
            return Hit::Comment(i);
        }
    }
    let tol = (WIRE_HIT_PX / zoom).max(3.0);
    let mut best: Option<(usize, f32)> = None;
    for (i, (a, b)) in wires.iter().enumerate() {
        let d = wire_distance(p, *a, *b);
        if d <= tol && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((i, d));
        }
    }
    if let Some((i, _)) = best {
        return Hit::Wire(i);
    }
    for (i, r) in groups.iter().enumerate().rev() {
        if group_title_rect(*r).contains(p) {
            return Hit::Group(i);
        }
    }
    Hit::Empty
}

/// The horizontal tangent of a wire from `a` to `b` (§4.3). A forward wire takes half the gap,
/// within 48 to 220; a **backward** one (the target is left of the source) takes half the gap plus
/// a quarter of the height, within 80 to 320, so a loop does not pinch into a knot.
pub fn wire_tangent(a: Vec2, b: Vec2) -> f32 {
    let dx = b.x - a.x;
    if dx >= 0.0 {
        (0.5 * dx).clamp(48.0, 220.0)
    } else {
        (0.5 * -dx + 0.25 * (b.y - a.y).abs()).clamp(80.0, 320.0)
    }
}

/// The point of the wire's Bezier curve at `t` (the same curve `wire.wesl` draws).
pub fn wire_point(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    let k = wire_tangent(a, b);
    let (p1, p2) = (a + Vec2::new(k, 0.0), b - Vec2::new(k, 0.0));
    let u = 1.0 - t;
    a * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + b * (t * t * t)
}

fn segment_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let h = if len2 > 1e-9 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * h)
}

/// How far `p` is from the wire from `a` to `b` (32 segments, as the shader draws it).
pub fn wire_distance(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    // A cheap reject: the curve stays inside the box of its four control points.
    let k = wire_tangent(a, b);
    let lo = a.min(b) - Vec2::new(0.0, 0.0);
    let hi = a.max(b);
    let (lo, hi) = (lo - Vec2::new(k, 0.0), hi + Vec2::new(k, 0.0));
    if p.x < lo.x - 40.0 || p.x > hi.x + 40.0 || p.y < lo.y - 40.0 || p.y > hi.y + 40.0 {
        return f32::INFINITY;
    }
    let mut d = f32::INFINITY;
    let mut prev = a;
    for i in 1..=32 {
        let q = wire_point(a, b, i as f32 / 32.0);
        d = d.min(segment_distance(p, prev, q));
        prev = q;
    }
    d
}

/// The box a wire covers (its control points), grown by `pad`: the node of the wire's
/// `UiMaterial` and the rectangle the cull tests.
pub fn wire_bounds(a: Vec2, b: Vec2, pad: f32) -> Rect {
    let k = wire_tangent(a, b);
    let lo = a
        .min(b)
        .min(a + Vec2::new(k, 0.0))
        .min(b - Vec2::new(k, 0.0));
    let hi = a
        .max(b)
        .max(a + Vec2::new(k, 0.0))
        .max(b - Vec2::new(k, 0.0));
    // The curve is inside the hull of its control points, and only reaches the outer control
    // points' x at the ends; the box of the end points plus a quarter of the tangents is enough,
    // but the hull is simpler and a little generous.
    Rect::from_corners(lo - Vec2::splat(pad), hi + Vec2::splat(pad))
}

/// Whether the stroke from `p` to `q` (canvas units) crosses the wire from `a` to `b`: the cut
/// stroke (§4.3). The wire is the same 32-segment polyline the hit test and the shader use.
pub fn stroke_crosses_wire(p: Vec2, q: Vec2, a: Vec2, b: Vec2) -> bool {
    // A cheap reject: the stroke's box against the wire's.
    let wb = wire_bounds(a, b, 2.0);
    // (Not `Rect::intersect`: a vertical or horizontal stroke is an empty rectangle.)
    let (lo, hi) = (p.min(q), p.max(q));
    if lo.x > wb.max.x || hi.x < wb.min.x || lo.y > wb.max.y || hi.y < wb.min.y {
        return false;
    }
    let mut prev = a;
    for i in 1..=32 {
        let next = wire_point(a, b, i as f32 / 32.0);
        if segments_cross(p, q, prev, next) {
            return true;
        }
        prev = next;
    }
    false
}

/// Whether the segments `a`-`b` and `c`-`d` cross.
pub fn segments_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let cross = |o: Vec2, p: Vec2, q: Vec2| (p - o).perp_dot(q - o);
    let (d1, d2) = (cross(a, b, c), cross(a, b, d));
    let (d3, d4) = (cross(c, d, a), cross(c, d, b));
    if (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0) {
        return true;
    }
    // Touching or collinear: near enough counts (a stroke is a line of pixels).
    segment_distance(a, c, d) < 0.25
        || segment_distance(b, c, d) < 0.25
        || segment_distance(c, a, b) < 0.25
        || segment_distance(d, a, b) < 0.25
}

/// One alignment guide: a line at `at` (x for a vertical guide, y for a horizontal one) from `from`
/// to `to` along the other axis (canvas units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    /// A vertical line (`at` is x) or a horizontal one (`at` is y).
    pub vertical: bool,
    /// Where it is.
    pub at: f32,
    /// Where it starts along the other axis.
    pub from: f32,
    /// Where it ends.
    pub to: f32,
}

/// Most guides drawn at once (§4.1 says at most 6 pooled lines).
pub const MAX_GUIDES: usize = 6;

/// Smart guides for a node being moved (§4.1, React Flow's helper-lines method): compares the
/// left, center and right and the top, middle and bottom of `moving` with those of `others`
/// (the **visible** nodes, not the moving ones). Within `threshold` (canvas units) on an axis the
/// moving box is pulled onto the match: the returned delta is what to add to `moving` to land on
/// it (it overrides the grid). The guides are the lines of every match after the pull, at most
/// [`MAX_GUIDES`].
pub fn smart_guides(
    moving: Rect,
    others: impl Iterator<Item = Rect> + Clone,
    threshold: f32,
) -> (Vec2, Vec<Guide>) {
    let marks = |r: Rect| {
        [
            (r.min.x, r.center().x, r.max.x),
            (r.min.y, r.center().y, r.max.y),
        ]
    };
    let mine = marks(moving);
    let mut delta = Vec2::ZERO;
    for axis in 0..2 {
        let m = [mine[axis].0, mine[axis].1, mine[axis].2];
        let mut best: Option<f32> = None;
        for o in others.clone() {
            let t = marks(o);
            let t = [t[axis].0, t[axis].1, t[axis].2];
            for a in m {
                for b in t {
                    let d = b - a;
                    if d.abs() <= threshold && best.is_none_or(|bd| d.abs() < bd.abs()) {
                        best = Some(d);
                    }
                }
            }
        }
        if let Some(d) = best {
            delta[axis] = d;
        }
    }
    let snapped = Rect::from_corners(moving.min + delta, moving.max + delta);
    let sm = marks(snapped);
    let mut guides: Vec<Guide> = Vec::new();
    for axis in 0..2 {
        let m = [sm[axis].0, sm[axis].1, sm[axis].2];
        for o in others.clone() {
            let t = marks(o);
            let t = [t[axis].0, t[axis].1, t[axis].2];
            for a in m {
                for b in t {
                    if (a - b).abs() > 0.5 || delta[axis] == 0.0 && (a - b).abs() > 0.01 {
                        continue;
                    }
                    let (lo, hi) = if axis == 0 {
                        (snapped.min.y.min(o.min.y), snapped.max.y.max(o.max.y))
                    } else {
                        (snapped.min.x.min(o.min.x), snapped.max.x.max(o.max.x))
                    };
                    let g = Guide {
                        vertical: axis == 0,
                        at: b,
                        from: lo,
                        to: hi,
                    };
                    // Same line: grow it.
                    if let Some(x) = guides
                        .iter_mut()
                        .find(|x| x.vertical == g.vertical && (x.at - g.at).abs() < 0.5)
                    {
                        x.from = x.from.min(g.from);
                        x.to = x.to.max(g.to);
                    } else if guides.len() < MAX_GUIDES {
                        guides.push(g);
                    }
                }
            }
        }
    }
    (delta, guides)
}

/// The nodes whose boxes touch the marquee `rect` (canvas units), by index.
pub fn marquee_hits(rect: Rect, nodes: &[NodeBox], collapsed: bool) -> Vec<usize> {
    nodes
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.rect(collapsed).intersect(rect).is_empty())
        .map(|(i, _)| i)
        .collect()
}

/// The rectangle that holds every node of `boxes` (`None` when there are none).
pub fn bounds_of<'a>(
    boxes: impl IntoIterator<Item = &'a NodeBox>,
    collapsed: bool,
) -> Option<Rect> {
    boxes
        .into_iter()
        .map(|b| b.rect(collapsed))
        .reduce(|a, b| a.union(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, pos: Vec2, inputs: usize, outputs: usize) -> NodeBox {
        let port = |n: usize, x: f32| {
            (0..n)
                .map(|i| PortView {
                    name: format!("p{i}"),
                    ty: Some(Ty::F32),
                    accepts: Accepts::Any,
                    at: Vec2::new(x, row_y(i)),
                    required: false,
                    connected: false,
                })
                .collect()
        };
        NodeBox {
            id: id.into(),
            pos,
            eye: None,
            thumb: None,
            size: Vec2::new(NODE_W, node_height(inputs.max(outputs), false)),
            inputs: port(inputs, 0.0),
            outputs: port(outputs, NODE_W),
            chevron: None,
            fold: Fold::Full,
            reroute: false,
            more_y: None,
        }
    }

    #[test]
    fn zoom_keeps_the_point_under_the_pointer_and_stays_in_range() {
        let (z, o) = zoom_about(
            1.0,
            Vec2::new(30.0, 20.0),
            1.25,
            Vec2::new(200.0, 100.0),
            2.0,
        );
        let before = to_canvas(Vec2::new(200.0, 100.0), 1.0, Vec2::new(30.0, 20.0));
        let after = to_canvas(Vec2::new(200.0, 100.0), z, o);
        assert!((before - after).length() < 1e-4);
        assert_eq!(zoom_about(1.9, Vec2::ZERO, 2.0, Vec2::ZERO, 2.0).0, 2.0);
        assert_eq!(
            zoom_about(0.3, Vec2::ZERO, 0.1, Vec2::ZERO, 2.0).0,
            MIN_ZOOM
        );
        assert_eq!(max_zoom(1.0), 2.0);
        assert_eq!(max_zoom(2.0), 3.0);
    }

    #[test]
    fn nodes_collapse_below_the_threshold() {
        assert!(collapsed(0.39));
        assert!(!collapsed(0.4));
        assert_eq!(node_height(3, true), HEADER_H);
        assert!(node_height(3, false) > node_height(3, true));
    }

    #[test]
    fn framing_puts_the_rectangle_in_the_view() {
        let rect = Rect::from_corners(Vec2::new(100.0, 100.0), Vec2::new(900.0, 500.0));
        let view = Vec2::new(800.0, 600.0);
        let (z, o) = frame(rect, view, 40.0, 2.0);
        let a = to_view(rect.min, z, o);
        let b = to_view(rect.max, z, o);
        assert!(
            a.x >= 39.0 && a.y >= 0.0 && b.x <= 761.0 && b.y <= 600.0,
            "{a} {b} zoom {z}"
        );
        // A small thing is not blown up.
        let (z, _) = frame(
            Rect::from_corners(Vec2::ZERO, Vec2::new(10.0, 10.0)),
            view,
            40.0,
            3.0,
        );
        assert!(z <= 1.0);
    }

    #[test]
    fn ports_are_hit_before_nodes_and_nodes_before_wires() {
        let nodes = vec![
            node("a", Vec2::new(0.0, 0.0), 1, 1),
            node("b", Vec2::new(400.0, 0.0), 1, 1),
        ];
        let a_out = nodes[0].output_at(0, false);
        let b_in = nodes[1].input_at(0, false);
        let wires = vec![(a_out, b_in)];
        assert_eq!(
            hit_test(a_out, &nodes, &wires, 1.0, false),
            Hit::Output(0, 0)
        );
        assert_eq!(hit_test(b_in, &nodes, &wires, 1.0, false), Hit::Input(1, 0));
        // A little outside the box, on the port's dot: still the port.
        assert_eq!(
            hit_test(a_out + Vec2::new(8.0, 0.0), &nodes, &wires, 1.0, false),
            Hit::Output(0, 0)
        );
        assert_eq!(
            hit_test(Vec2::new(60.0, 10.0), &nodes, &wires, 1.0, false),
            Hit::Node(0)
        );
        let mid = wire_point(a_out, b_in, 0.5);
        assert_eq!(hit_test(mid, &nodes, &wires, 1.0, false), Hit::Wire(0));
        assert_eq!(
            hit_test(mid + Vec2::new(0.0, 60.0), &nodes, &wires, 1.0, false),
            Hit::Empty
        );
        // Collapsed: no ports, the title bar is the node.
        assert_eq!(
            hit_test(Vec2::new(178.0, 13.0), &nodes, &[], 0.3, true),
            Hit::Node(0),
            "the port is not hit, the title bar is"
        );
        assert_eq!(
            hit_test(Vec2::new(60.0, 60.0), &nodes, &[], 0.3, true),
            Hit::Empty
        );
    }

    #[test]
    fn the_wire_hit_test_follows_the_curve_at_every_zoom() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(300.0, 120.0));
        for t in [0.1, 0.3, 0.5, 0.8] {
            let p = wire_point(a, b, t);
            assert!(wire_distance(p, a, b) < 0.5, "t = {t}");
        }
        // Zoomed out the hit area widens in canvas units so it stays about 6 px on screen.
        let p = wire_point(a, b, 0.5) + Vec2::new(0.0, 14.0);
        assert_eq!(hit_test(p, &[], &[(a, b)], 1.0, false), Hit::Empty);
        assert_eq!(hit_test(p, &[], &[(a, b)], 0.4, false), Hit::Wire(0));
    }

    #[test]
    fn wires_are_culled_by_their_box() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(300.0, 120.0));
        let bounds = wire_bounds(a, b, 8.0);
        assert!(bounds.contains(wire_point(a, b, 0.5)));
        assert!(bounds.contains(a) && bounds.contains(b));
        let view = Rect::from_corners(Vec2::new(1000.0, 1000.0), Vec2::new(1400.0, 1300.0));
        assert!(bounds.intersect(view).is_empty());
        assert!(
            !bounds
                .intersect(Rect::from_corners(
                    Vec2::new(100.0, 0.0),
                    Vec2::new(200.0, 50.0)
                ))
                .is_empty()
        );
    }

    #[test]
    fn a_marquee_takes_the_nodes_it_touches() {
        let nodes = vec![
            node("a", Vec2::new(0.0, 0.0), 1, 1),
            node("b", Vec2::new(400.0, 0.0), 1, 1),
            node("c", Vec2::new(0.0, 300.0), 1, 1),
        ];
        let m = Rect::from_corners(Vec2::new(-10.0, -10.0), Vec2::new(60.0, 40.0));
        assert_eq!(marquee_hits(m, &nodes, false), [0]);
        let all = Rect::from_corners(Vec2::new(-10.0, -10.0), Vec2::new(900.0, 900.0));
        assert_eq!(marquee_hits(all, &nodes, false), [0, 1, 2]);
        // Collapsed, a node is only as tall as its title bar.
        let low = Rect::from_corners(Vec2::new(0.0, 50.0), Vec2::new(60.0, 60.0));
        assert_eq!(marquee_hits(low, &nodes, false), [0]);
        assert!(marquee_hits(low, &nodes, true).is_empty());
    }

    #[test]
    fn snap_is_eight_units_and_alt_turns_it_off() {
        assert_eq!(snap(11.0), 8.0);
        assert_eq!(snap(13.0), 16.0);
        assert_eq!(snap(-5.0), -8.0);
        assert_eq!(snap_pos(Vec2::new(11.0, 13.0), true), Vec2::new(8.0, 16.0));
        assert_eq!(
            snap_pos(Vec2::new(11.0, 13.0), false),
            Vec2::new(11.0, 13.0)
        );
    }

    #[test]
    fn the_nearest_port_wins_and_a_port_is_easy_to_hit() {
        // Rows are 24 px apart and the hit radius is 16: a point between two ports takes the
        // closer one, not the first.
        let nodes = vec![node("a", Vec2::ZERO, 3, 1)];
        let (p0, p1) = (nodes[0].input_at(0, false), nodes[0].input_at(1, false));
        let near_second = p0 + (p1 - p0) * 0.7;
        assert_eq!(
            hit_test(near_second, &nodes, &[], 1.0, false),
            Hit::Input(0, 1)
        );
        // 16 px at zoom 1, 12 screen px at least when zoomed out (24 canvas units at 0.5).
        let off = nodes[0].output_at(0, false) + Vec2::new(14.0, 0.0);
        assert_eq!(hit_test(off, &nodes, &[], 1.0, false), Hit::Output(0, 0));
        let far = nodes[0].output_at(0, false) + Vec2::new(22.0, 0.0);
        assert_eq!(hit_test(far, &nodes, &[], 1.0, false), Hit::Empty);
        assert_eq!(hit_test(far, &nodes, &[], 0.5, false), Hit::Output(0, 0));
    }

    #[test]
    fn a_folded_node_has_no_ports_to_hit_and_its_ports_meet_on_the_title_bar() {
        let mut n = node("a", Vec2::ZERO, 2, 1);
        n.fold = Fold::Title;
        n.size.y = HEADER_H;
        assert_eq!(n.input_at(1, false), Vec2::new(0.0, HEADER_H * 0.5));
        assert_eq!(n.output_at(0, false), Vec2::new(NODE_W, HEADER_H * 0.5));
        assert_eq!(
            hit_test(Vec2::new(0.0, HEADER_H * 0.5), &[n], &[], 1.0, false),
            Hit::Node(0)
        );
        assert_eq!(Fold::Full.next(), Fold::Connected);
        assert_eq!(Fold::Connected.next(), Fold::Title);
        assert_eq!(Fold::Title.next(), Fold::Full);
    }

    #[test]
    fn a_reroute_is_a_dot_with_an_input_on_the_left_and_an_output_on_the_right() {
        let mut r = node("r", Vec2::new(100.0, 100.0), 1, 1);
        r.reroute = true;
        r.size = Vec2::splat(REROUTE_SIZE);
        let c = Vec2::splat(REROUTE_SIZE * 0.5);
        r.inputs[0].at = c;
        r.outputs[0].at = c;
        let centre = r.pos + c;
        let nodes = [r];
        assert_eq!(hit_test(centre, &nodes, &[], 1.0, false), Hit::Node(0));
        assert_eq!(
            hit_test(centre + Vec2::new(11.0, 0.0), &nodes, &[], 1.0, false),
            Hit::Output(0, 0)
        );
        assert_eq!(
            hit_test(centre - Vec2::new(11.0, 0.0), &nodes, &[], 1.0, false),
            Hit::Input(0, 0)
        );
    }

    #[test]
    fn wire_tangents_follow_the_mockup_forward_and_backward() {
        // Forward: half the gap within 48 to 220.
        assert_eq!(wire_tangent(Vec2::ZERO, Vec2::new(40.0, 0.0)), 48.0);
        assert_eq!(wire_tangent(Vec2::ZERO, Vec2::new(200.0, 50.0)), 100.0);
        assert_eq!(wire_tangent(Vec2::ZERO, Vec2::new(900.0, 0.0)), 220.0);
        // Backward: half the gap plus a quarter of the height, within 80 to 320.
        assert_eq!(wire_tangent(Vec2::ZERO, Vec2::new(-20.0, 0.0)), 80.0);
        assert_eq!(wire_tangent(Vec2::ZERO, Vec2::new(-200.0, 200.0)), 150.0);
        assert_eq!(wire_tangent(Vec2::ZERO, Vec2::new(-900.0, 900.0)), 320.0);
        // The curve ends where the ports are, the hit test follows it.
        let (a, b) = (Vec2::new(300.0, 100.0), Vec2::new(100.0, 160.0));
        assert!(wire_point(a, b, 0.0).distance(a) < 1e-3);
        assert!(wire_point(a, b, 1.0).distance(b) < 1e-3);
        assert!(wire_distance(wire_point(a, b, 0.4), a, b) < 0.5);
    }

    #[test]
    fn the_stroke_cuts_the_wires_it_crosses_and_only_those() {
        let (a, b) = (Vec2::new(0.0, 0.0), Vec2::new(300.0, 120.0));
        let mid = wire_point(a, b, 0.5);
        // A stroke across the middle.
        assert!(stroke_crosses_wire(
            mid - Vec2::new(0.0, 40.0),
            mid + Vec2::new(0.0, 40.0),
            a,
            b
        ));
        // One that stops short of it, and one far away.
        assert!(!stroke_crosses_wire(
            mid - Vec2::new(0.0, 40.0),
            mid - Vec2::new(0.0, 10.0),
            a,
            b
        ));
        assert!(!stroke_crosses_wire(
            Vec2::new(0.0, 300.0),
            Vec2::new(300.0, 320.0),
            a,
            b
        ));
        // A vertical stroke across a horizontal wire.
        let (h0, h1) = (Vec2::new(0.0, 44.0), Vec2::new(120.0, 44.0));
        assert!(stroke_crosses_wire(
            Vec2::new(62.0, 8.0),
            Vec2::new(62.0, 48.0),
            h0,
            h1
        ));
        assert!(segments_cross(
            Vec2::ZERO,
            Vec2::new(10.0, 10.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(10.0, 0.0)
        ));
        assert!(!segments_cross(
            Vec2::ZERO,
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 5.0),
            Vec2::new(10.0, 5.0)
        ));
    }

    #[test]
    fn smart_guides_pull_within_the_threshold_and_draw_the_matching_lines() {
        let other = Rect::from_corners(Vec2::new(300.0, 0.0), Vec2::new(500.0, 100.0));
        // A box whose top is 4 units under the other's top: pulled up by 4, a horizontal guide.
        let moving = Rect::from_corners(Vec2::new(0.0, 4.0), Vec2::new(200.0, 104.0));
        let (d, g) = smart_guides(moving, [other].into_iter(), 6.0);
        assert_eq!(d, Vec2::new(0.0, -4.0));
        assert!(g.iter().any(|l| !l.vertical && l.at == 0.0), "{g:?}");
        // The right edge 3 units short of the other's left: pulled right by 3, a vertical guide.
        let moving = Rect::from_corners(Vec2::new(97.0, 400.0), Vec2::new(297.0, 500.0));
        let (d, g) = smart_guides(moving, [other].into_iter(), 6.0);
        assert_eq!(d.x, 3.0);
        assert!(g.iter().any(|l| l.vertical && l.at == 300.0), "{g:?}");
        // Out of range: no pull, no lines.
        let moving = Rect::from_corners(Vec2::new(0.0, 200.0), Vec2::new(150.0, 260.0));
        let (d, g) = smart_guides(moving, [other].into_iter(), 6.0);
        assert_eq!(d, Vec2::ZERO);
        assert!(g.is_empty());
        // Never more than six lines, however many nodes line up.
        let many: Vec<Rect> = (0..20)
            .map(|i| {
                Rect::from_corners(
                    Vec2::new(300.0 + i as f32 * 4.0, 0.0),
                    Vec2::new(340.0 + i as f32 * 4.0, 50.0),
                )
            })
            .collect();
        let moving = Rect::from_corners(Vec2::new(0.0, 0.0), Vec2::new(40.0, 50.0));
        let (_, g) = smart_guides(moving, many.into_iter(), 400.0);
        assert!(g.len() <= MAX_GUIDES);
    }
}
