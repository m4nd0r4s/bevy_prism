//! `curve_editor`: edits a `ParticleCurve<f32>` (the `#[curve]` fields of a particle module, but the widget
//! only needs the curve type).
//!
//! **Inline**, a compact sparkline of the curve with a one-line summary; clicking it unfolds the
//! **editor** in place (not a popover: the editor needs a wide plot and lives in a scrolling panel,
//! and an in-place body scrolls with the panel, needs no click-outside logic and leaves the
//! `GlobalZIndex(1100)` layer to the Feathers popups it may open).
//!
//! ```text
//!  [~~~ sparkline ~~~]  3 keys · linear · click to edit
//!  [Constant][Ramp up][Ramp down][Ease][Bell][Pulse]
//!  1.0 |        ____                  <- grid every 0.25 in t, nice steps in value, zero line
//!      |      /      \                <- the line is `ParticleCurve::sample` (the CPU reference)
//!  0.0 |_____/        \____           <- handles: drag; Shift snaps; double-click adds on the curve
//!       0    .25   .5   .75    1
//!  key 2/4  t [0.300]  value [1.000]  [Delete key]    [x] smooth
//!  range  min [-0.1]  max [1.1]  [Auto]
//! ```
//!
//! # Interaction
//!
//! | Gesture | Effect |
//! |---|---|
//! | click the sparkline | folds / unfolds the editor |
//! | press a handle | selects the key |
//! | drag a handle | moves it; `t` stays between its neighbours and in `[0, 1]`; **Shift** snaps to the grid |
//! | double-click the plot | adds a key **on the curve** at that `t` (the shape does not change) |
//! | `Delete` / `Backspace` (plot focused), right-click a handle, or the button | removes the selected key; the last key is never removed |
//! | `t` / `value` fields | numeric edit of the selected key |
//! | `smooth` | the curve's default `Interpolation::Linear` / `Smooth` |
//! | the segment buttons | the interpolation of the segment after the selected key: `Linear`, `Smooth`, `Step`, `Hermite`, or `Default` (the curve's) |
//! | the tangent handles and `in` / `out` fields | the slopes of a key beside a `Hermite` segment (the handles show while one touches the selected key; dragging one sets both slopes, the fields set them apart); `Auto` goes back to the slope between the neighbours |
//! | Tab | focuses the plot (Shift+Tab leaves it) |
//! | arrow keys (plot focused) | nudge the selected key: left/right in `t`, up/down in value; **Shift** moves by the grid step, otherwise a tenth of it |
//! | `[` / `]` (plot focused) | select the previous / next key |
//! | Ctrl or Cmd + Z, + Shift + Z (or Y) | undo and redo (the buttons too): a drag or a typed number is one step; 100 steps are kept |
//! | Ctrl or Cmd + C / V | copy this curve / paste the copied one (the buttons too); the clipboard ([`EditorClipboard`]) is shared by all curve editors |
//! | presets | constant 1, ramp up, ramp down, ease in-out, bell, pulse |
//! | `min` / `max` / `Auto` | the vertical range (auto = the keys plus the zero line); frozen while dragging |
//!
//! # Use
//!
//! [`spawn_curve_editor`] builds it; every edit triggers [`CurveChange`] on the root. To show a
//! curve that changed elsewhere call [`CurveEditor::sync`] each frame (it ignores the source for a
//! few frames after a UI edit and while dragging). [`CurveEditor::preview`] draws a marker moving
//! along `t` ("the life fraction now").
//!
//! Handles light up under the pointer and the pointer becomes a hand over them; the plot has a
//! focus ring while it holds the keyboard.
//!
//! The math (key insertion, drag clamping, the plot mapping, the grid, the presets, the polyline)
//! is plain functions at the top of this file, tested without a UI.

use bevy::feathers::controls::NumberInputValue;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerPress,
};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui::{Checked, ComputedNode, InteractionDisabled};
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use bevy::ui_widgets::{Activate, ValueChange};
use bevy::window::SystemCursorIcon;
use prism_bevy_compat::material::{AsBindGroup, ShaderType};
use prism_particles::{Interpolation, ParticleCurve};

use super::controls::{button, checkbox, number};
use super::editing::{
    EditorClipboard, History, Shortcut, command_down, hover_tint, shift_down, shortcut,
};
use super::style::{InspectorFonts, TextStyle, bg, border, column, row, text};
use crate::theme::{default_color, token};
use bevy::feathers::tokens;

/// Smallest distance in `t` between two keys: keys never share a `t`, so a curve edited here has
/// no zero-width segment.
pub const MIN_KEY_GAP: f32 = 1e-3;
/// `t` snaps to multiples of this (Shift while dragging): the minor grid.
pub const SNAP_T: f32 = 0.05;
/// Major grid and labels every this in `t`.
pub const GRID_T: f32 = 0.25;
/// Height of the plot (logical px).
pub const PLOT_HEIGHT: f32 = 170.0;
/// Width of the value-label gutter left of the plot.
pub const GUTTER: f32 = 38.0;
/// Most points the plot shader draws (two per `vec4`).
pub const MAX_POINTS: usize = 128;
/// Uniformly spaced points of the polyline (the keys' own `t` are added on top).
const UNIFORM_POINTS: usize = 96;
/// Frames the widget ignores [`CurveEditor::sync`] after a UI edit.
const HOLD_FRAMES: u8 = 6;
/// How far before the next key a `Step` segment's polyline ends (in `t`).
const STEP_EDGE: f32 = 1e-4;
/// Length of a tangent handle's arm (px).
pub const TANGENT_PX: f32 = 38.0;
/// Half-size of a tangent handle (px).
const TANGENT_R: f32 = 4.5;
/// Radius of a key handle (px).
const HANDLE_R: f32 = 6.0;
/// The curve's color.
const ACCENT: LinearRgba = LinearRgba::new(0.25, 0.65, 1.0, 1.0);

// ---------------------------------------------------------------------------------------------
// Math (pure)
// ---------------------------------------------------------------------------------------------

/// The mapping between `(t, value)` and plot pixels (`y` down) for a `size` px plot showing
/// `t` in `[0, 1]` and `value` in `[lo, hi]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlotMap {
    /// Plot size, px.
    pub size: Vec2,
    /// Value at the bottom edge.
    pub lo: f32,
    /// Value at the top edge.
    pub hi: f32,
}

impl PlotMap {
    fn span(&self) -> f32 {
        (self.hi - self.lo).max(1e-6)
    }

    /// Pixel of `(t, value)`.
    pub fn to_px(&self, t: f32, v: f32) -> Vec2 {
        Vec2::new(
            t * self.size.x,
            (1.0 - (v - self.lo) / self.span()) * self.size.y,
        )
    }

    /// `(t, value)` under a pixel (not clamped).
    pub fn from_px(&self, p: Vec2) -> (f32, f32) {
        (
            p.x / self.size.x.max(1e-6),
            self.lo + (1.0 - p.y / self.size.y.max(1e-6)) * self.span(),
        )
    }

    /// Position as a fraction of the plot (`0..1`, `y` down): what the UI lays handles out with.
    pub fn to_unit(&self, t: f32, v: f32) -> Vec2 {
        Vec2::new(t, 1.0 - (v - self.lo) / self.span())
    }

    /// `(t, value)` of a fraction of the plot (the inverse of [`Self::to_unit`]).
    pub fn from_unit(&self, u: Vec2) -> (f32, f32) {
        (u.x, self.lo + (1.0 - u.y) * self.span())
    }
}

/// The automatic vertical range of a set of keys: the keys' values and the zero line, padded by 8%
/// so a key at the extreme is not on the edge. Never empty.
pub fn auto_range(keys: &[(f32, f32)]) -> (f32, f32) {
    let (mut lo, mut hi) = (0.0f32, 0.0f32);
    for &(_, v) in keys {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if hi - lo < 1e-3 {
        hi = lo + 1.0;
    }
    let pad = (hi - lo) * 0.08;
    (lo - pad, hi + pad)
}

/// The major and minor grid steps in value for a range: a "nice" major step (1, 2 or 5 times a
/// power of ten) giving about four lines, and its subdivision.
pub fn value_grid(lo: f32, hi: f32) -> (f32, f32) {
    let raw = ((hi - lo).max(1e-6) / 4.0).abs();
    let mag = 10f32.powf(raw.log10().floor());
    let norm = raw / mag;
    let (first, subdivisions) = if norm <= 1.0 {
        (1.0, 5.0)
    } else if norm <= 2.0 {
        (2.0, 4.0)
    } else if norm <= 5.0 {
        (5.0, 5.0)
    } else {
        (10.0, 5.0)
    };
    let major = first * mag;
    (major, major / subdivisions)
}

/// The multiples of `step` in `[lo, hi]`.
pub fn grid_values(lo: f32, hi: f32, step: f32) -> Vec<f32> {
    if step <= 0.0 || !step.is_finite() {
        return Vec::new();
    }
    let first = (lo / step).ceil() as i32;
    let last = (hi / step).floor() as i32;
    (first..=last).take(64).map(|k| k as f32 * step).collect()
}

/// A label for a grid value: the decimals the step needs, without trailing zeros (`0.25`, `1`).
pub fn format_value(v: f32, step: f32) -> String {
    let decimals = (0..=4)
        .find(|d| {
            let k = step.abs() * 10f32.powi(*d);
            (k - k.round()).abs() < 1e-3
        })
        .unwrap_or(4) as usize;
    let s = format!("{v:.decimals$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" { "0".to_string() } else { s }
}

/// `x` rounded to the nearest multiple of `step`.
pub fn snap(x: f32, step: f32) -> f32 {
    if step <= 0.0 {
        x
    } else {
        (x / step).round() * step
    }
}

/// Where `t` of key `i` may go: between its neighbours (a [`MIN_KEY_GAP`] away) and inside
/// `[0, 1]`. A key already squeezed between neighbours closer than twice the gap stays where it is.
pub fn clamp_key_t(keys: &[(f32, f32)], i: usize, t: f32) -> f32 {
    let lo = if i == 0 {
        0.0
    } else {
        keys[i - 1].0 + MIN_KEY_GAP
    };
    let hi = if i + 1 >= keys.len() {
        1.0
    } else {
        keys[i + 1].0 - MIN_KEY_GAP
    };
    if lo > hi { keys[i].0 } else { t.clamp(lo, hi) }
}

/// Inserts a key keeping `t` sorted (clamped to `[0, 1]`) and returns its index. A key closer than
/// [`MIN_KEY_GAP`] to an existing one is not added: the existing key's index is returned.
pub fn insert_key(keys: &mut Vec<(f32, f32)>, t: f32, v: f32) -> usize {
    let t = t.clamp(0.0, 1.0);
    let at = keys.partition_point(|k| k.0 < t);
    for near in [at.checked_sub(1), Some(at)].into_iter().flatten() {
        if let Some(k) = keys.get(near)
            && (k.0 - t).abs() < MIN_KEY_GAP
        {
            return near;
        }
    }
    keys.insert(at, (t, v));
    at
}

/// Removes key `i`. The last key is never removed (a curve has at least one): returns whether a key
/// was removed.
pub fn remove_key(keys: &mut Vec<(f32, f32)>, i: usize) -> bool {
    if keys.len() <= 1 || i >= keys.len() {
        return false;
    }
    keys.remove(i);
    true
}

/// Moves key `i` to `(t, v)`: `t` goes through [`clamp_key_t`], so the keys stay sorted.
pub fn move_key(keys: &mut [(f32, f32)], i: usize, t: f32, v: f32) {
    if i < keys.len() {
        keys[i] = (clamp_key_t(keys, i, t), v);
    }
}

/// The keys of `curve`, to edit.
pub fn keys_of(curve: &ParticleCurve<f32>) -> Vec<(f32, f32)> {
    curve.key_list().to_vec()
}

/// A curve from edited keys (`ParticleCurve::keys` sorts, and needs finite values).
pub fn curve_of(keys: &[(f32, f32)], interpolation: Interpolation) -> ParticleCurve<f32> {
    ParticleCurve::keys(keys.iter().copied()).with_interpolation(interpolation)
}

/// The polyline the plot draws: `ParticleCurve::sample` at 96 evenly spaced `t` plus at every key's own
/// `t` (so a linear curve is exact at its corners) and, before each key that ends a `Step` segment,
/// just before it (so the jump is vertical), sorted, at most [`MAX_POINTS`].
pub fn polyline(curve: &ParticleCurve<f32>) -> Vec<(f32, f32)> {
    let mut ts: Vec<f32> = (0..UNIFORM_POINTS)
        .map(|i| i as f32 / (UNIFORM_POINTS - 1) as f32)
        .collect();
    let keys = curve.key_list();
    let mut extra: Vec<f32> = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        if (0.0..=1.0).contains(&k.0) {
            extra.push(k.0);
        }
        if i > 0 && curve.segment_interpolation(i - 1) == Interpolation::Step {
            extra.push((k.0 - STEP_EDGE).max(keys[i - 1].0));
        }
    }
    extra.truncate(MAX_POINTS - UNIFORM_POINTS);
    ts.extend(extra);
    ts.sort_by(f32::total_cmp);
    ts.dedup();
    ts.into_iter().map(|t| (t, curve.sample(t))).collect()
}

/// The pixel offset from a key to its tangent handle: [`TANGENT_PX`] along the slope (value per
/// unit of `t`), to the right for the **out** handle and to the left for the **in** one.
pub fn tangent_offset(map: &PlotMap, slope: f32, out: bool) -> Vec2 {
    let dir = Vec2::new(map.size.x, -slope * map.size.y / map.span());
    let dir = dir.try_normalize().unwrap_or(Vec2::X) * TANGENT_PX;
    if out { dir } else { -dir }
}

/// The slope a handle dragged to `handle_px` implies for the key at `key_px` (plot pixels), or
/// `None` while the handle is on the wrong side of the key (or on top of it).
pub fn slope_from_handle(map: &PlotMap, key_px: Vec2, handle_px: Vec2, out: bool) -> Option<f32> {
    let d = handle_px - key_px;
    let dx = if out { d.x } else { -d.x };
    if dx < 1.0 {
        return None;
    }
    Some(-(d.y / d.x) * (map.span() / map.size.y.max(1e-6)) * map.size.x)
}

/// The ready-made curves of the preset buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurvePreset {
    /// 1 everywhere (the identity of a multiplier).
    Constant,
    /// 0 to 1.
    RampUp,
    /// 1 to 0.
    RampDown,
    /// 0 to 1, eased at both ends.
    EaseInOut,
    /// 0, up to 1 in the middle, back to 0.
    Bell,
    /// Off, a sharp pulse of 1 in the middle, off.
    Pulse,
}

impl CurvePreset {
    /// All of them, in button order.
    pub const ALL: [Self; 6] = [
        Self::Constant,
        Self::RampUp,
        Self::RampDown,
        Self::EaseInOut,
        Self::Bell,
        Self::Pulse,
    ];

    /// Button label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Constant => "Constant 1",
            Self::RampUp => "Ramp up",
            Self::RampDown => "Ramp down",
            Self::EaseInOut => "Ease in-out",
            Self::Bell => "Bell",
            Self::Pulse => "Pulse",
        }
    }

    /// The curve.
    pub fn curve(self) -> ParticleCurve<f32> {
        match self {
            Self::Constant => ParticleCurve::constant(1.0),
            Self::RampUp => ParticleCurve::linear(0.0, 1.0),
            Self::RampDown => ParticleCurve::linear(1.0, 0.0),
            Self::EaseInOut => ParticleCurve::linear(0.0, 1.0).smooth(),
            Self::Bell => ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]).smooth(),
            Self::Pulse => ParticleCurve::keys([
                (0.0, 0.0),
                (0.2, 0.0),
                (0.25, 1.0),
                (0.75, 1.0),
                (0.8, 0.0),
                (1.0, 0.0),
            ]),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The plot material
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, ShaderType)]
struct CurvePlotUniform {
    params: Vec4,
    grid: Vec4,
    marks: Vec4,
    line: Vec4,
    background: Vec4,
    grid_color: Vec4,
    points: [Vec4; MAX_POINTS / 2],
}

/// The plot's `UiMaterial`.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct CurvePlotMaterial {
    #[uniform(0)]
    uniform: CurvePlotUniform,
}

impl UiMaterial for CurvePlotMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/curve_plot.wesl".into()
    }
}

/// What a plot node draws (node component; changing it updates the material).
#[derive(Component, Clone, Debug, PartialEq)]
pub struct CurvePlot {
    /// The `(t, value)` polyline ([`polyline`]).
    pub points: Vec<(f32, f32)>,
    /// Value at the bottom edge.
    pub lo: f32,
    /// Value at the top edge.
    pub hi: f32,
    /// Draw the grid (the sparkline does not).
    pub grid: bool,
    /// The preview marker's `t`.
    pub preview: Option<f32>,
}

impl CurvePlot {
    fn uniform(&self) -> CurvePlotUniform {
        let n = self.points.len().min(MAX_POINTS);
        let mut points = [Vec4::ZERO; MAX_POINTS / 2];
        for (i, (t, v)) in self.points.iter().take(n).enumerate() {
            let slot = &mut points[i / 2];
            if i % 2 == 0 {
                slot.x = *t;
                slot.y = *v;
            } else {
                slot.z = *t;
                slot.w = *v;
            }
        }
        let (major, minor) = value_grid(self.lo, self.hi);
        CurvePlotUniform {
            params: Vec4::new(
                n as f32,
                self.lo,
                self.hi,
                if self.grid { 1.25 } else { 1.0 },
            ),
            grid: if self.grid {
                Vec4::new(GRID_T, SNAP_T, major, minor)
            } else {
                Vec4::ZERO
            },
            marks: Vec4::new(
                self.preview.map_or(-1.0, |t| t.clamp(0.0, 1.0)),
                if self.grid { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ),
            line: ACCENT.to_vec4(),
            background: LinearRgba::new(0.02, 0.02, 0.025, 1.0).to_vec4(),
            grid_color: LinearRgba::new(0.30, 0.32, 0.36, 1.0).to_vec4(),
            points,
        }
    }
}

/// Creates or updates the material of each changed [`CurvePlot`].
pub(crate) fn sync_curve_plots(
    mut commands: Commands,
    plots: Query<
        (Entity, &CurvePlot, Option<&MaterialNode<CurvePlotMaterial>>),
        Changed<CurvePlot>,
    >,
    mut materials: ResMut<Assets<CurvePlotMaterial>>,
) {
    for (e, p, node) in &plots {
        let uniform = p.uniform();
        if let Some(n) = node
            && let Some(mut m) = materials.get_mut(&n.0)
        {
            m.uniform = uniform;
            continue;
        }
        let h = materials.add(CurvePlotMaterial { uniform });
        commands.entity(e).insert(MaterialNode(h));
    }
}

// ---------------------------------------------------------------------------------------------
// The widget
// ---------------------------------------------------------------------------------------------

/// The editor's state (on the root). Its `curve` is what the widget shows and edits.
#[derive(Component, Clone, Debug)]
pub struct CurveEditor {
    /// The curve.
    pub curve: ParticleCurve<f32>,
    /// The selected key.
    pub selected: usize,
    /// A manual vertical range; `None` = automatic ([`auto_range`]).
    pub range: Option<(f32, f32)>,
    /// A marker moving along `t` (the life fraction now), drawn on the plot and the sparkline.
    pub preview: Option<f32>,
    /// The editor is unfolded.
    pub open: bool,
    history: History<ParticleCurve<f32>>,
    drag: Option<Drag>,
    tangent_drag: Option<TangentDrag>,
    hold: u8,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    index: usize,
    start: (f32, f32),
    /// The vertical range when the drag began (kept, so the plot does not rescale under the cursor).
    range: (f32, f32),
}

#[derive(Clone, Copy, Debug)]
struct TangentDrag {
    index: usize,
    out: bool,
    /// Where the handle was (plot px) when the drag began.
    start_px: Vec2,
    range: (f32, f32),
}

impl CurveEditor {
    /// A folded editor on `curve`.
    pub fn new(curve: ParticleCurve<f32>) -> Self {
        Self {
            curve,
            selected: 0,
            range: None,
            preview: None,
            open: false,
            history: History::default(),
            drag: None,
            tangent_drag: None,
            hold: 0,
        }
    }

    /// The vertical range shown: the one frozen by a drag, the manual one, or the automatic one.
    pub fn view_range(&self) -> (f32, f32) {
        self.drag
            .map(|d| d.range)
            .or(self.tangent_drag.map(|d| d.range))
            .or(self.range)
            .unwrap_or_else(|| auto_range(self.curve.key_list()))
    }

    /// A drag is in progress.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some() || self.tangent_drag.is_some()
    }

    /// The undo and redo steps (see [`editing`](super::editing)).
    pub fn history(&self) -> &History<ParticleCurve<f32>> {
        &self.history
    }

    /// Whether [`sync`](Self::sync) would change anything (or still counts down its hold-off): check
    /// it before taking the component mutably, so an idle editor is not flagged as changed.
    pub fn is_stale(&self, curve: &ParticleCurve<f32>) -> bool {
        self.hold > 0 || (!self.is_dragging() && self.curve != *curve)
    }

    /// Shows `curve` (what the model holds) unless the user edited the widget a moment ago.
    /// Call it every frame.
    pub fn sync(&mut self, curve: &ParticleCurve<f32>) {
        if self.hold > 0 {
            self.hold -= 1;
            return;
        }
        if !self.is_dragging() && self.curve != *curve {
            self.curve = curve.clone();
            self.selected = self.selected.min(self.curve.key_list().len() - 1);
        }
    }

    /// The plot mapping for a plot of `size` px.
    pub fn map(&self, size: Vec2) -> PlotMap {
        let (lo, hi) = self.view_range();
        PlotMap { size, lo, hi }
    }
}

/// The entities of the widget.
#[derive(Component, Clone, Debug)]
pub struct CurveEditorIds {
    /// The root (it has [`CurveEditor`]); [`CurveChange`] is triggered on it.
    pub root: Entity,
    /// The clickable header (sparkline and summary).
    pub header: Entity,
    /// The sparkline node.
    pub spark: Entity,
    /// The unfolded part.
    pub body: Entity,
    /// The plot node (double-click, keys, focus for `Delete`).
    pub plot: Entity,
    /// The key's `t` field.
    pub key_t: Entity,
    /// The key's value field.
    pub key_value: Entity,
    /// "Delete key".
    pub delete: Entity,
    /// The range minimum field.
    pub range_min: Entity,
    /// The range maximum field.
    pub range_max: Entity,
    /// "Auto" range.
    pub range_auto: Entity,
    /// The "smooth" checkbox (the curve's default interpolation).
    pub smooth: Entity,
    /// "Undo".
    pub undo: Entity,
    /// "Redo".
    pub redo: Entity,
    /// "Copy".
    pub copy: Entity,
    /// "Paste".
    pub paste: Entity,
    /// The selected key's `in` tangent field.
    pub tangent_in: Entity,
    /// The selected key's `out` tangent field.
    pub tangent_out: Entity,
    /// "Auto" tangents.
    pub tangent_auto: Entity,
    /// The segment buttons: `Default`, `Linear`, `Smooth`, `Step`, `Hermite` (the interpolation
    /// of the segment after the selected key).
    pub segments: [Entity; 5],
    /// The `in` and `out` tangent handles on the plot (shown while a `Hermite` segment touches the
    /// selected key).
    pub tangent_handles: [Entity; 2],
    summary: Entity,
    key_label: Entity,
    seg_label: Entity,
    gutter: Entity,
}

/// What the widget last drew (to update only what changed).
#[derive(Component, Default, Debug)]
pub(crate) struct CurveView {
    handles: Vec<Entity>,
    labels: Vec<Entity>,
    labels_for: Option<[i32; 2]>,
    shown_key: Option<(f32, f32)>,
    shown_range: Option<(f32, f32)>,
    shown_tangents: Option<(f32, f32)>,
}

/// Triggered on the root when the user edits the curve.
#[derive(EntityEvent, Clone, Debug)]
pub struct CurveChange {
    /// The root.
    pub entity: Entity,
    /// The new curve.
    pub curve: ParticleCurve<f32>,
    /// The interaction ended (a drag released; every other edit is final).
    pub is_final: bool,
    /// The editor's own undo or redo (`Cmd+Z` over it) brought this value back: a host that
    /// keeps an undo stack of its own must not record it as an edit.
    pub restored: bool,
}

/// A tangent handle on the plot (the selected key's `in` or `out` arm).
#[derive(Component, Clone, Copy, Debug)]
pub struct TangentHandle {
    /// The editor root.
    pub editor: Entity,
    /// The out arm (right of the key), else the in arm (left).
    pub out: bool,
}

/// A key handle on the plot.
#[derive(Component, Clone, Copy, Debug)]
pub struct KeyHandle {
    /// The editor root.
    pub editor: Entity,
    /// The key it shows.
    pub index: usize,
}

#[derive(Component, Clone, Copy, Debug)]
struct CurveAction {
    editor: Entity,
    kind: ActionKind,
}

#[derive(Clone, Copy, Debug)]
enum ActionKind {
    Preset(CurvePreset),
    Delete,
    AutoRange,
    /// The interpolation of the segment after the selected key (`None`: the curve's).
    Segment(Option<Interpolation>),
    AutoTangents,
    Undo,
    Redo,
    Copy,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    T,
    Value,
    TangentIn,
    TangentOut,
    Min,
    Max,
}

#[derive(Component, Clone, Copy, Debug)]
struct CurveField {
    editor: Entity,
    which: Field,
}

#[derive(Component, Clone, Copy, Debug)]
struct SmoothToggle(Entity);

/// Spawns the editor on `curve` (folded) as a child of `parent`.
pub fn spawn_curve_editor(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    curve: ParticleCurve<f32>,
) -> CurveEditorIds {
    let root = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..column(4.0)
            },
            ChildOf(parent),
            Name::new("prism_inspector: curve editor"),
        ))
        .id();

    // Header: sparkline and summary.
    let header = commands
        .spawn((
            Node {
                padding: UiRect::all(Val::Px(2.0)),
                ..row(8.0)
            },
            bg(tokens::SUBPANE_HEADER_BG),
            ChildOf(root),
        ))
        .observe(on_header_click)
        .id();
    let spark = commands
        .spawn((
            Node {
                width: Val::Px(150.0),
                height: Val::Px(26.0),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            border(tokens::SLIDER_BAR),
            ChildOf(header),
        ))
        .id();
    let summary = commands
        .spawn((text(fonts, "", TextStyle::MonoDim), ChildOf(header)))
        .id();

    // Body (folded).
    let body = commands
        .spawn((
            Node {
                display: Display::None,
                ..column(4.0)
            },
            ChildOf(root),
        ))
        .id();
    let presets = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(3.0),
                ..row(4.0)
            },
            ChildOf(body),
        ))
        .id();
    for p in CurvePreset::ALL {
        button(commands, presets, p.label(), false)
            .insert(CurveAction {
                editor: root,
                kind: ActionKind::Preset(p),
            })
            .observe(on_action);
    }

    // Plot with the value gutter on its left and the `t` labels under it.
    let area = commands.spawn((row(0.0), ChildOf(body))).id();
    let gutter = commands
        .spawn((
            Node {
                width: Val::Px(GUTTER),
                height: Val::Px(PLOT_HEIGHT),
                ..default()
            },
            ChildOf(area),
        ))
        .id();
    let plot = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                height: Val::Px(PLOT_HEIGHT),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            border(tokens::SLIDER_BAR),
            TabIndex(0),
            EntityCursor::System(SystemCursorIcon::Crosshair),
            ChildOf(area),
            Name::new("prism_inspector: curve plot"),
        ))
        .observe(on_plot_press)
        .observe(on_plot_click)
        .observe(on_plot_key)
        .id();
    let axis = commands
        .spawn((
            Node {
                margin: UiRect::left(Val::Px(GUTTER)),
                height: Val::Px(14.0),
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    for k in 0..=4 {
        let t = k as f32 * GRID_T;
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(t * 100.0),
                width: Val::Px(30.0),
                margin: UiRect::left(Val::Px(-15.0)),
                justify_content: JustifyContent::Center,
                ..default()
            },
            ChildOf(axis),
            children![text(fonts, format_value(t, GRID_T), TextStyle::MonoDim)],
        ));
    }

    // The selected key.
    let keyrow = commands.spawn((row(6.0), ChildOf(body))).id();
    let key_label = commands
        .spawn((text(fonts, "key", TextStyle::Dim), ChildOf(keyrow)))
        .id();
    commands.spawn((text(fonts, "t", TextStyle::MonoDim), ChildOf(keyrow)));
    let key_t = field(commands, keyrow, root, Field::T, 0.0);
    commands.spawn((text(fonts, "value", TextStyle::MonoDim), ChildOf(keyrow)));
    let key_value = field(commands, keyrow, root, Field::Value, 0.0);
    let delete = button(commands, keyrow, "Delete key", false)
        .insert(CurveAction {
            editor: root,
            kind: ActionKind::Delete,
        })
        .observe(on_action)
        .id();

    // The interpolation of the segment after the selected key, and the key's tangents.
    let segrow = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(3.0),
                ..row(4.0)
            },
            ChildOf(body),
        ))
        .id();
    let seg_label = commands
        .spawn((text(fonts, "segment", TextStyle::Dim), ChildOf(segrow)))
        .id();
    let mut segments = [Entity::PLACEHOLDER; 5];
    for (i, (label, mode)) in [
        ("Default", None),
        ("Linear", Some(Interpolation::Linear)),
        ("Smooth", Some(Interpolation::Smooth)),
        ("Step", Some(Interpolation::Step)),
        ("Hermite", Some(Interpolation::Hermite)),
    ]
    .into_iter()
    .enumerate()
    {
        segments[i] = button(commands, segrow, label, false)
            .insert(CurveAction {
                editor: root,
                kind: ActionKind::Segment(mode),
            })
            .observe(on_action)
            .id();
    }
    let tanrow = commands.spawn((row(6.0), ChildOf(body))).id();
    commands.spawn((
        text(fonts, "tangent in", TextStyle::MonoDim),
        ChildOf(tanrow),
    ));
    let tangent_in = field(commands, tanrow, root, Field::TangentIn, 0.0);
    commands.spawn((text(fonts, "out", TextStyle::MonoDim), ChildOf(tanrow)));
    let tangent_out = field(commands, tanrow, root, Field::TangentOut, 0.0);
    let tangent_auto = button(commands, tanrow, "Auto", false)
        .insert(CurveAction {
            editor: root,
            kind: ActionKind::AutoTangents,
        })
        .observe(on_action)
        .id();

    // Undo, redo, copy and paste.
    let histrow = commands.spawn((row(4.0), ChildOf(body))).id();
    let mut hist = [Entity::PLACEHOLDER; 4];
    for (i, (label, kind)) in [
        ("Undo", ActionKind::Undo),
        ("Redo", ActionKind::Redo),
        ("Copy", ActionKind::Copy),
        ("Paste", ActionKind::Paste),
    ]
    .into_iter()
    .enumerate()
    {
        hist[i] = button(commands, histrow, label, false)
            .insert(CurveAction { editor: root, kind })
            .observe(on_action)
            .id();
    }

    // Range and interpolation.
    let optrow = commands.spawn((row(6.0), ChildOf(body))).id();
    commands.spawn((text(fonts, "range", TextStyle::MonoDim), ChildOf(optrow)));
    let range_min = field(commands, optrow, root, Field::Min, 0.0);
    commands.spawn((text(fonts, "to", TextStyle::MonoDim), ChildOf(optrow)));
    let range_max = field(commands, optrow, root, Field::Max, 1.0);
    let range_auto = button(commands, optrow, "Auto", false)
        .insert(CurveAction {
            editor: root,
            kind: ActionKind::AutoRange,
        })
        .observe(on_action)
        .id();
    let smooth = checkbox(commands, optrow, "smooth", false)
        .insert(SmoothToggle(root))
        .observe(on_smooth)
        .id();
    commands.spawn((
        text(
            fonts,
            "dbl-click adds · Del removes · Shift snaps · arrows nudge · [ ] select",
            TextStyle::MonoDim,
        ),
        ChildOf(body),
    ));

    // The tangent handles of the selected key (shown while a Hermite segment touches it).
    let mut tangent_handles = [Entity::PLACEHOLDER; 2];
    for (i, out) in [false, true].into_iter().enumerate() {
        tangent_handles[i] = commands
            .spawn((
                TangentHandle { editor: root, out },
                Node {
                    display: Display::None,
                    ..default()
                },
                Hovered::default(),
                EntityCursor::System(SystemCursorIcon::Grab),
                ChildOf(plot),
            ))
            .observe(on_tangent_press)
            .observe(on_tangent_drag_start)
            .observe(on_tangent_drag)
            .observe(on_tangent_drag_end)
            .id();
    }

    let ids = CurveEditorIds {
        root,
        header,
        spark,
        body,
        plot,
        key_t,
        key_value,
        delete,
        range_min,
        range_max,
        range_auto,
        smooth,
        undo: hist[0],
        redo: hist[1],
        copy: hist[2],
        paste: hist[3],
        tangent_in,
        tangent_out,
        tangent_auto,
        segments,
        tangent_handles,
        summary,
        key_label,
        seg_label,
        gutter,
    };
    commands
        .entity(root)
        .insert((CurveEditor::new(curve), ids.clone(), CurveView::default()));
    commands.entity(header).insert(Header(root));
    ids
}

#[derive(Component, Clone, Copy, Debug)]
struct Header(Entity);

fn field(
    commands: &mut Commands,
    parent: Entity,
    editor: Entity,
    which: Field,
    value: f32,
) -> Entity {
    number(commands, parent, value)
        .insert(CurveField { editor, which })
        .observe(on_field)
        .id()
}

// ---------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------

/// Records an edit: remembers the old curve for undo, shows `curve`, holds off `sync` and
/// announces it.
fn commit(
    commands: &mut Commands,
    root: Entity,
    editor: &mut CurveEditor,
    curve: ParticleCurve<f32>,
    is_final: bool,
) {
    editor.history.record(&editor.curve, &curve, is_final);
    show(commands, root, editor, curve, is_final, false);
}

/// Shows `curve` and announces it, without touching the history (undo and redo use it).
fn show(
    commands: &mut Commands,
    root: Entity,
    editor: &mut CurveEditor,
    curve: ParticleCurve<f32>,
    is_final: bool,
    restored: bool,
) {
    editor.curve = curve.clone();
    editor.hold = HOLD_FRAMES;
    editor.selected = editor.selected.min(editor.curve.key_list().len() - 1);
    commands.trigger(CurveChange {
        entity: root,
        curve,
        is_final,
        restored,
    });
}

/// Undo, redo, copy or paste on `editor`.
fn run_shortcut(
    what: Shortcut,
    commands: &mut Commands,
    root: Entity,
    editor: &mut CurveEditor,
    clipboard: &mut Option<ResMut<EditorClipboard>>,
) {
    match what {
        Shortcut::Undo => {
            if let Some(prev) = editor.history.undo(&editor.curve) {
                show(commands, root, editor, prev, true, true);
            }
        }
        Shortcut::Redo => {
            if let Some(next) = editor.history.redo(&editor.curve) {
                show(commands, root, editor, next, true, true);
            }
        }
        Shortcut::Copy => {
            if let Some(c) = clipboard {
                c.curve = Some(editor.curve.clone());
            }
        }
        Shortcut::Paste => {
            if let Some(c) = clipboard.as_ref().and_then(|c| c.curve.clone()) {
                editor.selected = 0;
                commit(commands, root, editor, c, true);
            }
        }
    }
}

fn plot_size(nodes: &Query<&ComputedNode>, plot: Entity) -> Vec2 {
    nodes
        .get(plot)
        .map(|n| n.size() * n.inverse_scale_factor())
        .ok()
        .filter(|s| s.x > 1.0 && s.y > 1.0)
        .unwrap_or(Vec2::new(380.0, PLOT_HEIGHT))
}

fn on_header_click(
    mut ev: On<PointerClick>,
    headers: Query<&Header>,
    mut editors: Query<&mut CurveEditor>,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    ev.propagate(false);
    if let Ok(Header(root)) = headers.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(*root)
    {
        e.open = !e.open;
    }
}

fn plot_owner(ids: &Query<&CurveEditorIds>, plot: Entity) -> Option<Entity> {
    ids.iter().find(|i| i.plot == plot).map(|i| i.root)
}

fn on_plot_press(
    mut ev: On<PointerPress>,
    ids: Query<&CurveEditorIds>,
    mut focus: ResMut<InputFocus>,
) {
    if ev.button == PointerButton::Primary && plot_owner(&ids, ev.entity).is_some() {
        ev.propagate(false);
        focus.set(ev.entity, FocusCause::Pressed);
    }
}

/// Double-click on the plot background: a key on the curve at that `t`.
fn on_plot_click(
    mut ev: On<PointerClick>,
    ids: Query<&CurveEditorIds>,
    nodes: Query<&ComputedNode>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary || ev.count < 2 {
        return;
    }
    // Only the background: a handle stops its own clicks.
    if ev.original_event_target() != ev.entity {
        return;
    }
    let Some(root) = plot_owner(&ids, ev.entity) else {
        return;
    };
    let Some(pos) = ev.hit.position else { return };
    ev.propagate(false);
    let Ok(mut editor) = editors.get_mut(root) else {
        return;
    };
    let map = editor.map(plot_size(&nodes, ev.entity));
    // `hit.position` is relative to the node, from (-0.5, -0.5) at the top left.
    let (t, _) = map.from_unit(pos.truncate() + Vec2::splat(0.5));
    let mut curve = editor.curve.clone();
    editor.selected = add_key(&mut curve, t);
    commit(&mut commands, root, &mut editor, curve, true);
}

/// Adds a key **on the curve** at `t` (clamped to `[0, 1]`) and returns its index; a key closer
/// than [`MIN_KEY_GAP`] to an existing one is not added (that key's index is returned).
pub fn add_key(curve: &mut ParticleCurve<f32>, t: f32) -> usize {
    let t = t.clamp(0.0, 1.0);
    let keys = curve.key_list();
    let at = keys.partition_point(|k| k.0 < t);
    for near in [at.checked_sub(1), Some(at)].into_iter().flatten() {
        if let Some(k) = keys.get(near)
            && (k.0 - t).abs() < MIN_KEY_GAP
        {
            return near;
        }
    }
    curve.insert_on_curve(t)
}

/// Moves key `i` of `curve` to `(t, v)`; `t` goes through [`clamp_key_t`], so the keys stay sorted.
pub fn move_curve_key(curve: &mut ParticleCurve<f32>, i: usize, t: f32, v: f32) {
    if i < curve.key_list().len() {
        let t = clamp_key_t(curve.key_list(), i, t);
        curve.set_key(i, t, v);
    }
}

/// Keys of the plot: Delete, the arrows, `[` and `]`, and the undo, copy and paste shortcuts.
#[allow(clippy::too_many_arguments)]
fn on_plot_key(
    ev: On<FocusedInput<KeyboardInput>>,
    ids: Query<&CurveEditorIds>,
    mut editors: Query<&mut CurveEditor>,
    keys_down: Option<Res<ButtonInput<KeyCode>>>,
    mut clipboard: Option<ResMut<EditorClipboard>>,
    mut commands: Commands,
) {
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    let Some(root) = plot_owner(&ids, ev.event_target()) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(root) else {
        return;
    };
    let code = ev.input.key_code;
    let (command, shift) = (command_down(&keys_down), shift_down(&keys_down));
    if let Some(what) = shortcut(code, command, shift) {
        run_shortcut(what, &mut commands, root, &mut editor, &mut clipboard);
        return;
    }
    let n = editor.curve.key_list().len();
    let i = editor.selected.min(n - 1);
    match code {
        KeyCode::Delete | KeyCode::Backspace => remove_selected(&mut commands, root, &mut editor),
        KeyCode::BracketLeft => editor.selected = i.saturating_sub(1),
        KeyCode::BracketRight => editor.selected = (i + 1).min(n - 1),
        KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::ArrowUp | KeyCode::ArrowDown => {
            let (lo, hi) = editor.view_range();
            let (_, minor) = value_grid(lo, hi);
            // Shift: one grid step; otherwise a tenth of it.
            let (dt, dv) = if shift {
                (SNAP_T, minor)
            } else {
                (SNAP_T / 10.0, minor / 10.0)
            };
            let (t, v) = editor.curve.key_list()[i];
            let (t, v) = match code {
                KeyCode::ArrowLeft => (t - dt, v),
                KeyCode::ArrowRight => (t + dt, v),
                KeyCode::ArrowUp => (t, v + dv),
                _ => (t, v - dv),
            };
            let mut curve = editor.curve.clone();
            move_curve_key(&mut curve, i, t, v);
            commit(&mut commands, root, &mut editor, curve, true);
        }
        _ => {}
    }
}

fn remove_selected(commands: &mut Commands, root: Entity, editor: &mut CurveEditor) {
    let mut curve = editor.curve.clone();
    if curve.remove_key(editor.selected) {
        editor.selected = editor.selected.min(curve.key_list().len() - 1);
        commit(commands, root, editor, curve, true);
    }
}

fn on_handle_press(
    mut ev: On<PointerPress>,
    handles: Query<&KeyHandle>,
    ids: Query<&CurveEditorIds>,
    mut editors: Query<&mut CurveEditor>,
    mut focus: ResMut<InputFocus>,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    if let Ok(mut e) = editors.get_mut(h.editor) {
        e.selected = h.index.min(e.curve.key_list().len() - 1);
    }
    if let Ok(i) = ids.get(h.editor) {
        focus.set(i.plot, FocusCause::Pressed);
    }
}

fn on_handle_click(
    mut ev: On<PointerClick>,
    handles: Query<&KeyHandle>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Secondary {
        return;
    }
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
    {
        e.selected = h.index.min(e.curve.key_list().len() - 1);
        remove_selected(&mut commands, h.editor, &mut e);
    }
}

fn on_handle_drag_start(
    mut ev: On<PointerDragStart>,
    handles: Query<&KeyHandle>,
    mut editors: Query<&mut CurveEditor>,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
        && let Some(&start) = e.curve.key_list().get(h.index)
    {
        let range = e.view_range();
        e.selected = h.index;
        e.drag = Some(Drag {
            index: h.index,
            start,
            range,
        });
    }
}

fn on_handle_drag(
    mut ev: On<PointerDrag>,
    handles: Query<&KeyHandle>,
    ids: Query<&CurveEditorIds>,
    nodes: Query<&ComputedNode>,
    keys_down: Option<Res<ButtonInput<KeyCode>>>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    let (Ok(mut editor), Ok(i)) = (editors.get_mut(h.editor), ids.get(h.editor)) else {
        return;
    };
    let Some(drag) = editor.drag else { return };
    let map = editor.map(plot_size(&nodes, i.plot));
    let (mut t, mut v) = map.from_px(map.to_px(drag.start.0, drag.start.1) + ev.distance);
    if shift_down(&keys_down) {
        let (major, minor) = value_grid(map.lo, map.hi);
        let _ = major;
        t = snap(t, SNAP_T);
        v = snap(v, minor);
    }
    let mut curve = editor.curve.clone();
    move_curve_key(&mut curve, drag.index, t, v);
    commit(&mut commands, h.editor, &mut editor, curve, false);
}

fn on_handle_drag_end(
    mut ev: On<PointerDragEnd>,
    handles: Query<&KeyHandle>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
        && e.drag.take().is_some()
    {
        let curve = e.curve.clone();
        commit(&mut commands, h.editor, &mut e, curve, true);
    }
}

fn on_tangent_press(
    mut ev: On<PointerPress>,
    handles: Query<&TangentHandle>,
    ids: Query<&CurveEditorIds>,
    mut focus: ResMut<InputFocus>,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(i) = ids.get(h.editor)
    {
        focus.set(i.plot, FocusCause::Pressed);
    }
}

fn on_tangent_drag_start(
    mut ev: On<PointerDragStart>,
    handles: Query<&TangentHandle>,
    ids: Query<&CurveEditorIds>,
    nodes: Query<&ComputedNode>,
    mut editors: Query<&mut CurveEditor>,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    let (Ok(mut e), Ok(i)) = (editors.get_mut(h.editor), ids.get(h.editor)) else {
        return;
    };
    let range = e.view_range();
    let map = e.map(plot_size(&nodes, i.plot));
    let index = e.selected.min(e.curve.key_list().len() - 1);
    let (t, v) = e.curve.key_list()[index];
    let (tin, tout) = e.curve.tangents_at(index);
    let slope = if h.out { tout } else { tin };
    e.tangent_drag = Some(TangentDrag {
        index,
        out: h.out,
        start_px: map.to_px(t, v) + tangent_offset(&map, slope, h.out),
        range,
    });
}

fn on_tangent_drag(
    mut ev: On<PointerDrag>,
    handles: Query<&TangentHandle>,
    ids: Query<&CurveEditorIds>,
    nodes: Query<&ComputedNode>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    let (Ok(mut editor), Ok(i)) = (editors.get_mut(h.editor), ids.get(h.editor)) else {
        return;
    };
    let Some(drag) = editor.tangent_drag else {
        return;
    };
    let map = editor.map(plot_size(&nodes, i.plot));
    let (t, v) = editor.curve.key_list()[drag.index];
    let Some(slope) =
        slope_from_handle(&map, map.to_px(t, v), drag.start_px + ev.distance, drag.out)
    else {
        return;
    };
    let curve = with_dragged_tangent(&editor.curve, drag.index, drag.out, slope);
    commit(&mut commands, h.editor, &mut editor, curve, false);
}

/// `curve` with the slope of key `i`'s `out` (or `in`) arm set to `slope`. While the key's two
/// arms are equal (an auto key, or a smooth one) they stay together; once they differ only the
/// dragged one moves.
pub fn with_dragged_tangent(
    curve: &ParticleCurve<f32>,
    i: usize,
    out: bool,
    slope: f32,
) -> ParticleCurve<f32> {
    let (tin, tout) = curve.tangents_at(i);
    let mut c = curve.clone();
    let tangents = if (tin - tout).abs() < 1e-6 {
        (slope, slope)
    } else if out {
        (tin, slope)
    } else {
        (slope, tout)
    };
    c.set_tangents(i, Some(tangents));
    c
}

fn on_tangent_drag_end(
    mut ev: On<PointerDragEnd>,
    handles: Query<&TangentHandle>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    ev.propagate(false);
    if let Ok(h) = handles.get(ev.entity)
        && let Ok(mut e) = editors.get_mut(h.editor)
        && e.tangent_drag.take().is_some()
    {
        let curve = e.curve.clone();
        commit(&mut commands, h.editor, &mut e, curve, true);
    }
}

fn on_action(
    ev: On<Activate>,
    actions: Query<&CurveAction>,
    mut editors: Query<&mut CurveEditor>,
    mut clipboard: Option<ResMut<EditorClipboard>>,
    mut commands: Commands,
) {
    let Ok(action) = actions.get(ev.entity) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(action.editor) else {
        return;
    };
    let i = editor.selected.min(editor.curve.key_list().len() - 1);
    match action.kind {
        ActionKind::Preset(p) => {
            editor.selected = 0;
            commit(&mut commands, action.editor, &mut editor, p.curve(), true);
        }
        ActionKind::Delete => remove_selected(&mut commands, action.editor, &mut editor),
        ActionKind::AutoRange => editor.range = None,
        ActionKind::Segment(mode) => {
            let mut curve = editor.curve.clone();
            curve.set_segment(i, mode);
            commit(&mut commands, action.editor, &mut editor, curve, true);
        }
        ActionKind::AutoTangents => {
            let mut curve = editor.curve.clone();
            curve.set_tangents(i, None);
            commit(&mut commands, action.editor, &mut editor, curve, true);
        }
        ActionKind::Undo => run_shortcut(
            Shortcut::Undo,
            &mut commands,
            action.editor,
            &mut editor,
            &mut clipboard,
        ),
        ActionKind::Redo => run_shortcut(
            Shortcut::Redo,
            &mut commands,
            action.editor,
            &mut editor,
            &mut clipboard,
        ),
        ActionKind::Copy => run_shortcut(
            Shortcut::Copy,
            &mut commands,
            action.editor,
            &mut editor,
            &mut clipboard,
        ),
        ActionKind::Paste => run_shortcut(
            Shortcut::Paste,
            &mut commands,
            action.editor,
            &mut editor,
            &mut clipboard,
        ),
    }
}

fn on_smooth(
    ev: On<ValueChange<bool>>,
    toggles: Query<&SmoothToggle>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    let Ok(SmoothToggle(root)) = toggles.get(ev.source) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(*root) else {
        return;
    };
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
    let interpolation = if ev.value {
        Interpolation::Smooth
    } else {
        Interpolation::Linear
    };
    let curve = editor.curve.clone().with_interpolation(interpolation);
    commit(&mut commands, *root, &mut editor, curve, true);
}

fn on_field(
    ev: On<ValueChange<f32>>,
    fields: Query<&CurveField>,
    mut editors: Query<&mut CurveEditor>,
    mut commands: Commands,
) {
    let Ok(f) = fields.get(ev.source) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(f.editor) else {
        return;
    };
    if !ev.value.is_finite() {
        return;
    }
    match f.which {
        Field::T | Field::Value => {
            let mut curve = editor.curve.clone();
            let i = editor.selected.min(curve.key_list().len() - 1);
            let (t, v) = curve.key_list()[i];
            if f.which == Field::T {
                move_curve_key(&mut curve, i, ev.value, v);
            } else {
                move_curve_key(&mut curve, i, t, ev.value);
            }
            commit(&mut commands, f.editor, &mut editor, curve, ev.is_final);
        }
        Field::TangentIn | Field::TangentOut => {
            let mut curve = editor.curve.clone();
            let i = editor.selected.min(curve.key_list().len() - 1);
            let (tin, tout) = curve.tangents_at(i);
            curve.set_tangents(
                i,
                Some(if f.which == Field::TangentIn {
                    (ev.value, tout)
                } else {
                    (tin, ev.value)
                }),
            );
            commit(&mut commands, f.editor, &mut editor, curve, ev.is_final);
        }
        Field::Min | Field::Max => {
            let (lo, hi) = editor.view_range();
            let (lo, hi) = if f.which == Field::Min {
                (ev.value, hi)
            } else {
                (lo, ev.value)
            };
            if hi - lo > 1e-4 {
                editor.range = Some((lo, hi));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Showing the state
// ---------------------------------------------------------------------------------------------

fn summary_text(curve: &ParticleCurve<f32>, open: bool) -> String {
    let n = curve.key_list().len();
    let mut how = match curve.interpolation() {
        Interpolation::Linear => "linear",
        Interpolation::Smooth => "smooth",
        Interpolation::Step => "step",
        Interpolation::Hermite => "hermite",
    }
    .to_string();
    if curve.has_extras() {
        how.push_str(" + custom");
    }
    let hint = if open {
        "click to fold"
    } else {
        "click to edit"
    };
    format!("{n} key{} · {how} · {hint}", if n == 1 { "" } else { "s" })
}

/// A key handle's look.
fn key_handle_look(selected: bool, hovered: bool) -> (Color, Color) {
    let fill = if selected {
        Color::from(ACCENT)
    } else {
        default_color(&token::HANDLE_FILL)
    };
    let edge = if selected {
        Color::WHITE
    } else {
        default_color(&token::HANDLE_EDGE)
    };
    (
        hover_tint(fill, hovered),
        if hovered { Color::WHITE } else { edge },
    )
}

/// A tangent handle's look.
fn tangent_handle_look(hovered: bool) -> (Color, Color) {
    (
        hover_tint(default_color(&token::HANDLE_TANGENT), hovered),
        if hovered {
            Color::WHITE
        } else {
            default_color(&token::HANDLE_TANGENT_EDGE)
        },
    )
}

/// Repaints the handles whose hover state changed (between two [`sync_editors`] passes, which
/// only run when the editor itself changed).
pub(crate) fn hover_handles(
    keys: Query<(&KeyHandle, &Hovered, &mut BackgroundColor, &mut BorderColor), Changed<Hovered>>,
    tangents: Query<
        (
            &TangentHandle,
            &Hovered,
            &mut BackgroundColor,
            &mut BorderColor,
        ),
        (Changed<Hovered>, Without<KeyHandle>),
    >,
    editors: Query<&CurveEditor>,
) {
    for (h, hov, mut bgc, mut bc) in keys {
        let selected = editors.get(h.editor).is_ok_and(|e| e.selected == h.index);
        let (fill, edge) = key_handle_look(selected, hov.get());
        bgc.0 = fill;
        *bc = BorderColor::all(edge);
    }
    for (_, hov, mut bgc, mut bc) in tangents {
        let (fill, edge) = tangent_handle_look(hov.get());
        bgc.0 = fill;
        *bc = BorderColor::all(edge);
    }
}

/// Gives the plot the focus ring while it holds the keyboard.
pub(crate) fn focus_rings(
    mut commands: Commands,
    focus: Res<InputFocus>,
    ids: Query<&CurveEditorIds>,
    mut rings: Local<Vec<Entity>>,
) {
    if !focus.is_changed() {
        return;
    }
    let now = focus.get();
    for i in &ids {
        let on = now == Some(i.plot);
        let was = rings.contains(&i.plot);
        if on && !was {
            commands.entity(i.plot).insert(border(tokens::FOCUS_RING));
            rings.push(i.plot);
        } else if !on && was {
            commands.entity(i.plot).insert(border(tokens::SLIDER_BAR));
            rings.retain(|e| *e != i.plot);
        }
    }
}

/// Draws the state of each changed editor: the sparkline and the plot, the handles and the grid
/// labels, the fields and the summary.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_editors(
    mut commands: Commands,
    fonts: Res<InspectorFonts>,
    focus: Res<InputFocus>,
    mut editors: Query<(&CurveEditor, &CurveEditorIds, &mut CurveView), Changed<CurveEditor>>,
    mut nodes: Query<&mut Node>,
    computed: Query<&ComputedNode>,
    hovers: Query<&Hovered>,
    mut texts: Query<&mut Text>,
) {
    for (editor, ids, mut view) in &mut editors {
        let keys = keys_of(&editor.curve);
        let (lo, hi) = editor.view_range();
        let map = PlotMap {
            size: Vec2::new(1.0, 1.0),
            lo,
            hi,
        };
        let points = polyline(&editor.curve);
        commands.entity(ids.spark).insert(CurvePlot {
            points: points.clone(),
            lo: auto_range(&keys).0,
            hi: auto_range(&keys).1,
            grid: false,
            preview: editor.preview,
        });
        if let Ok(mut n) = nodes.get_mut(ids.body) {
            let display = if editor.open {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != display {
                n.display = display;
            }
        }
        if let Ok(mut t) = texts.get_mut(ids.summary) {
            let s = summary_text(&editor.curve, editor.open);
            if t.0 != s {
                t.0 = s;
            }
        }
        if !editor.open {
            continue;
        }
        commands.entity(ids.plot).insert(CurvePlot {
            points,
            lo,
            hi,
            grid: true,
            preview: editor.preview,
        });

        // Handles: one per key, kept by index (a drag's entity stays the same).
        while view.handles.len() > keys.len() {
            if let Some(h) = view.handles.pop() {
                commands.entity(h).despawn();
            }
        }
        while view.handles.len() < keys.len() {
            let index = view.handles.len();
            let h = commands
                .spawn((
                    KeyHandle {
                        editor: ids.root,
                        index,
                    },
                    Hovered::default(),
                    EntityCursor::System(SystemCursorIcon::Grab),
                    ChildOf(ids.plot),
                ))
                .observe(on_handle_press)
                .observe(on_handle_click)
                .observe(on_handle_drag_start)
                .observe(on_handle_drag)
                .observe(on_handle_drag_end)
                .id();
            view.handles.push(h);
        }
        for (i, (t, v)) in keys.iter().enumerate() {
            let u = map.to_unit(*t, *v);
            let selected = i == editor.selected;
            let hovered = hovers.get(view.handles[i]).is_ok_and(Hovered::get);
            let (fill, edge) = key_handle_look(selected, hovered);
            commands.entity(view.handles[i]).insert((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(u.x * 100.0),
                    top: Val::Percent(u.y * 100.0),
                    width: Val::Px(HANDLE_R * 2.0),
                    height: Val::Px(HANDLE_R * 2.0),
                    margin: UiRect::all(Val::Px(-HANDLE_R)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(HANDLE_R)),
                    ..default()
                },
                BackgroundColor(fill),
                BorderColor::all(edge),
                KeyHandle {
                    editor: ids.root,
                    index: i,
                },
            ));
        }

        // The tangent handles of the selected key: shown while a Hermite segment touches it.
        let sel = editor.selected.min(keys.len() - 1);
        let plot_px = plot_size(&computed, ids.plot);
        let pmap = PlotMap {
            size: plot_px,
            lo,
            hi,
        };
        let (tin, tout) = editor.curve.tangents_at(sel);
        let show_in =
            sel > 0 && editor.curve.segment_interpolation(sel - 1) == Interpolation::Hermite;
        let show_out = sel + 1 < keys.len()
            && editor.curve.segment_interpolation(sel) == Interpolation::Hermite;
        for (h, out, slope, shown) in [
            (ids.tangent_handles[0], false, tin, show_in),
            (ids.tangent_handles[1], true, tout, show_out),
        ] {
            if !shown {
                commands.entity(h).insert(Node {
                    display: Display::None,
                    ..default()
                });
                continue;
            }
            let (kt, kv) = keys[sel];
            let px = pmap.to_px(kt, kv) + tangent_offset(&pmap, slope, out);
            let hovered = hovers.get(h).is_ok_and(Hovered::get);
            let (fill, edge) = tangent_handle_look(hovered);
            commands.entity(h).insert((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(px.x / plot_px.x * 100.0),
                    top: Val::Percent(px.y / plot_px.y * 100.0),
                    width: Val::Px(TANGENT_R * 2.0),
                    height: Val::Px(TANGENT_R * 2.0),
                    margin: UiRect::all(Val::Px(-TANGENT_R)),
                    border: UiRect::all(Val::Px(1.5)),
                    border_radius: BorderRadius::all(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(fill),
                BorderColor::all(edge),
            ));
        }

        // Value labels in the gutter, rebuilt when the range changes.
        let tag = [(lo * 1000.0).round() as i32, (hi * 1000.0).round() as i32];
        if view.labels_for != Some(tag) {
            view.labels_for = Some(tag);
            for l in view.labels.drain(..) {
                commands.entity(l).despawn();
            }
            let (major, _) = value_grid(lo, hi);
            for v in grid_values(lo, hi, major) {
                let y = map.to_unit(0.0, v).y;
                let l = commands
                    .spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            top: Val::Percent(y * 100.0),
                            right: Val::Px(4.0),
                            margin: UiRect::top(Val::Px(-7.0)),
                            ..default()
                        },
                        ChildOf(ids.gutter),
                        children![text(
                            fonts.as_ref(),
                            format_value(v, major),
                            TextStyle::MonoDim
                        )],
                    ))
                    .id();
                view.labels.push(l);
            }
        }

        // Fields: the selected key and the range (not under the user's typing).
        let i = editor.selected.min(keys.len() - 1);
        if let Ok(mut t) = texts.get_mut(ids.key_label) {
            let s = format!("key {}/{}", i + 1, keys.len());
            if t.0 != s {
                t.0 = s;
            }
        }
        let key = keys[i];
        if view.shown_key != Some(key) {
            view.shown_key = Some(key);
            if focus.get() != Some(ids.key_t) {
                commands
                    .entity(ids.key_t)
                    .insert(NumberInputValue::F32(round4(key.0)));
            }
            if focus.get() != Some(ids.key_value) {
                commands
                    .entity(ids.key_value)
                    .insert(NumberInputValue::F32(round4(key.1)));
            }
        }
        if view.shown_range != Some((lo, hi)) {
            view.shown_range = Some((lo, hi));
            if focus.get() != Some(ids.range_min) {
                commands
                    .entity(ids.range_min)
                    .insert(NumberInputValue::F32(round4(lo)));
            }
            if focus.get() != Some(ids.range_max) {
                commands
                    .entity(ids.range_max)
                    .insert(NumberInputValue::F32(round4(hi)));
            }
        }
        if keys.len() <= 1 {
            commands.entity(ids.delete).insert(InteractionDisabled);
        } else {
            commands.entity(ids.delete).remove::<InteractionDisabled>();
        }
        // The segment after the selected key and the key's tangents.
        let has_segment = sel + 1 < keys.len();
        if let Ok(mut t) = texts.get_mut(ids.seg_label) {
            let s = if has_segment {
                let how = editor
                    .curve
                    .segment_interpolation(sel)
                    .name()
                    .to_lowercase();
                let kind = if editor.curve.segment_override(sel).is_some() {
                    "own"
                } else {
                    "default"
                };
                format!("segment {}→{}: {how} ({kind})", sel + 1, sel + 2)
            } else {
                "last key: no segment".to_string()
            };
            if t.0 != s {
                t.0 = s;
            }
        }
        for b in ids.segments {
            if has_segment {
                commands.entity(b).remove::<InteractionDisabled>();
            } else {
                commands.entity(b).insert(InteractionDisabled);
            }
        }
        if view.shown_tangents != Some((tin, tout)) {
            view.shown_tangents = Some((tin, tout));
            if focus.get() != Some(ids.tangent_in) {
                commands
                    .entity(ids.tangent_in)
                    .insert(NumberInputValue::F32(round4(tin)));
            }
            if focus.get() != Some(ids.tangent_out) {
                commands
                    .entity(ids.tangent_out)
                    .insert(NumberInputValue::F32(round4(tout)));
            }
        }
        if editor.curve.explicit_tangents(sel).is_some() {
            commands
                .entity(ids.tangent_auto)
                .remove::<InteractionDisabled>();
        } else {
            commands
                .entity(ids.tangent_auto)
                .insert(InteractionDisabled);
        }
        if editor.history.can_undo() {
            commands.entity(ids.undo).remove::<InteractionDisabled>();
        } else {
            commands.entity(ids.undo).insert(InteractionDisabled);
        }
        if editor.history.can_redo() {
            commands.entity(ids.redo).remove::<InteractionDisabled>();
        } else {
            commands.entity(ids.redo).insert(InteractionDisabled);
        }
        if editor.curve.interpolation() == Interpolation::Smooth {
            commands.entity(ids.smooth).insert(Checked);
        } else {
            commands.entity(ids.smooth).remove::<Checked>();
        }
    }
}

fn round4(v: f32) -> f32 {
    (v * 1e4).round() / 1e4
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(c: &ParticleCurve<f32>) -> Vec<(f32, f32)> {
        keys_of(c)
    }

    fn sorted(k: &[(f32, f32)]) -> bool {
        k.windows(2).all(|w| w[0].0 < w[1].0)
    }

    #[test]
    fn inserting_keeps_the_keys_sorted_and_returns_the_index() {
        let mut k = vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)];
        assert_eq!(insert_key(&mut k, 0.25, 0.5), 1);
        assert_eq!(insert_key(&mut k, 0.75, 0.5), 3);
        assert_eq!(k.len(), 5);
        assert!(sorted(&k), "{k:?}");
        // t is clamped to [0, 1].
        let mut k = vec![(0.2, 1.0), (0.8, 2.0)];
        assert_eq!(insert_key(&mut k, -3.0, 0.0), 0);
        assert_eq!(k[0], (0.0, 0.0));
        let i = insert_key(&mut k, 9.0, 5.0);
        assert_eq!(k[i], (1.0, 5.0));
        assert!(sorted(&k));
    }

    #[test]
    fn inserting_on_an_existing_key_selects_it_instead() {
        let mut k = vec![(0.0, 0.0), (0.5, 1.0)];
        assert_eq!(insert_key(&mut k, 0.5 + MIN_KEY_GAP * 0.5, 9.0), 1);
        assert_eq!(insert_key(&mut k, 0.0, 9.0), 0);
        assert_eq!(k, vec![(0.0, 0.0), (0.5, 1.0)]);
    }

    #[test]
    fn dragging_is_clamped_between_the_neighbours_and_to_the_unit_interval() {
        let mut k = vec![(0.0, 0.0), (0.4, 1.0), (0.6, 2.0), (1.0, 0.0)];
        move_key(&mut k, 1, 0.9, 5.0); // past the right neighbour
        assert!((k[1].0 - (0.6 - MIN_KEY_GAP)).abs() < 1e-6, "{k:?}");
        assert_eq!(k[1].1, 5.0, "the value is free");
        move_key(&mut k, 1, -4.0, 5.0); // past the left neighbour
        assert!((k[1].0 - MIN_KEY_GAP).abs() < 1e-6, "{k:?}");
        move_key(&mut k, 0, 0.3, 0.0); // the first key is clamped by the second
        assert!(k[0].0 < k[1].0);
        move_key(&mut k, 3, 7.0, 0.0); // the last key stops at 1
        assert_eq!(k[3].0, 1.0);
        move_key(&mut k, 0, -1.0, 0.0);
        assert_eq!(k[0].0, 0.0);
        assert!(sorted(&k), "{k:?}");
        // Out-of-range indices do nothing.
        move_key(&mut k, 9, 0.5, 0.5);
    }

    #[test]
    fn squeezed_keys_stay_put() {
        let k = [
            (0.5, 0.0),
            (0.5 + MIN_KEY_GAP, 0.0),
            (0.5 + 2.0 * MIN_KEY_GAP, 0.0),
        ];
        assert_eq!(clamp_key_t(&k, 1, 0.9), 0.5 + MIN_KEY_GAP);
    }

    #[test]
    fn delete_never_empties_the_curve() {
        let mut k = vec![(0.0, 1.0), (1.0, 0.0)];
        assert!(remove_key(&mut k, 1));
        assert_eq!(k, vec![(0.0, 1.0)]);
        assert!(!remove_key(&mut k, 0), "the last key stays");
        assert_eq!(k.len(), 1);
        assert!(!remove_key(&mut k, 5));
        // The result still makes a valid curve.
        let c = curve_of(&k, Interpolation::Linear);
        assert_eq!(c.sample(0.7), 1.0);
    }

    #[test]
    fn the_plot_mapping_round_trips() {
        let m = PlotMap {
            size: Vec2::new(380.0, 170.0),
            lo: -0.25,
            hi: 3.5,
        };
        for (t, v) in [(0.0, -0.25), (1.0, 3.5), (0.3, 1.0), (0.77, -0.1)] {
            let (rt, rv) = m.from_px(m.to_px(t, v));
            assert!((rt - t).abs() < 1e-5 && (rv - v).abs() < 1e-4, "{t},{v}");
            let (ut, uv) = m.from_unit(m.to_unit(t, v));
            assert!((ut - t).abs() < 1e-6 && (uv - v).abs() < 1e-5);
        }
        // The corners.
        assert_eq!(m.to_px(0.0, 3.5), Vec2::new(0.0, 0.0));
        let br = m.to_px(1.0, -0.25);
        assert!((br - Vec2::new(380.0, 170.0)).length() < 1e-3);
        assert_eq!(m.from_px(Vec2::ZERO), (0.0, 3.5));
    }

    #[test]
    fn the_auto_range_covers_the_keys_and_zero_and_is_never_empty() {
        let (lo, hi) = auto_range(&[(0.0, 0.2), (1.0, 1.0)]);
        assert!(lo < 0.0 && hi > 1.0, "{lo} {hi}");
        let (lo, hi) = auto_range(&[(0.0, -2.0), (1.0, 3.0)]);
        assert!(lo < -2.0 && hi > 3.0);
        let (lo, hi) = auto_range(&[(0.0, 0.0)]);
        assert!(hi - lo >= 1.0, "a flat zero curve still has a range");
    }

    #[test]
    fn the_grid_uses_nice_steps() {
        for (lo, hi, major) in [
            (0.0, 1.0, 0.5),
            (-0.1, 1.1, 0.5),
            (0.0, 10.0, 5.0),
            (0.0, 100.0, 50.0),
            (0.0, 0.1, 0.05),
            (-3.0, 5.0, 2.0),
        ] {
            let (m, minor) = value_grid(lo, hi);
            assert!(
                (m - major).abs() < major * 1e-3,
                "{lo}..{hi}: {m} vs {major}"
            );
            assert!(minor < m && minor > 0.0);
            let v = grid_values(lo, hi, m);
            assert!((3..=8).contains(&v.len()), "{lo}..{hi}: {v:?}");
            assert!(v.iter().all(|x| *x >= lo - 1e-4 && *x <= hi + 1e-4));
        }
        assert_eq!(format_value(0.5, 0.5), "0.5");
        assert_eq!(format_value(2.0, 2.0), "2");
        assert_eq!(format_value(-0.0, 0.25), "0");
        assert_eq!(format_value(0.25, 0.25), "0.25");
        assert_eq!(format_value(0.75, 0.25), "0.75");
        assert_eq!(format_value(1.0, 0.25), "1");
        assert_eq!(format_value(-1.5, 0.5), "-1.5");
        assert_eq!(format_value(0.06, 0.02), "0.06");
        assert_eq!(format_value(50.0, 50.0), "50");
    }

    #[test]
    fn snapping_goes_to_the_nearest_grid_line() {
        assert!((snap(0.337, SNAP_T) - 0.35).abs() < 1e-6);
        assert!((snap(0.31, SNAP_T) - 0.30).abs() < 1e-6);
        assert_eq!(snap(1.7, 0.0), 1.7, "no step: unchanged");
        assert!((snap(-0.12, 0.1) + 0.1).abs() < 1e-6);
    }

    #[test]
    fn the_drawn_line_is_curve_sample() {
        for c in [
            ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (1.0, 0.0)]),
            ParticleCurve::linear(1.0, 0.0).smooth(),
            ParticleCurve::constant(2.0),
            CurvePreset::Pulse.curve(),
        ] {
            let pts = polyline(&c);
            assert!(pts.len() >= 2 && pts.len() <= MAX_POINTS);
            assert!(
                pts.windows(2).all(|w| w[0].0 < w[1].0),
                "sorted, no repeats"
            );
            assert_eq!(pts[0].0, 0.0);
            assert_eq!(pts[pts.len() - 1].0, 1.0);
            for (t, v) in &pts {
                assert_eq!(*v, c.sample(*t), "the point at t = {t}");
            }
            // The keys' own t are in the polyline: a linear curve is exact at its corners.
            for (kt, kv) in c.key_list() {
                assert!(pts.contains(&(*kt, *kv)), "key ({kt}, {kv})");
            }
            // And between points the chord stays close to the curve.
            for w in pts.windows(2) {
                let mid = 0.5 * (w[0].0 + w[1].0);
                let chord = 0.5 * (w[0].1 + w[1].1);
                assert!((chord - c.sample(mid)).abs() < 0.05, "t = {mid}");
            }
        }
    }

    #[test]
    fn the_uniform_carries_the_polyline_and_the_range() {
        let c = ParticleCurve::keys([(0.0, 0.0), (0.5, 2.0), (1.0, 0.0)]);
        let plot = CurvePlot {
            points: polyline(&c),
            lo: -0.5,
            hi: 2.5,
            grid: true,
            preview: Some(0.5),
        };
        let u = plot.uniform();
        assert_eq!(u.params.x as usize, plot.points.len());
        assert_eq!((u.params.y, u.params.z), (-0.5, 2.5));
        assert_eq!(u.marks.x, 0.5);
        let (t, v) = plot.points[3];
        assert_eq!(
            (u.points[1].z, u.points[1].w),
            (t, v),
            "point 3 is the second of vec4 #1"
        );
        let compact = CurvePlot {
            grid: false,
            preview: None,
            ..plot
        };
        let u = compact.uniform();
        assert_eq!(u.grid, Vec4::ZERO);
        assert!(u.marks.x < 0.0);
    }

    #[test]
    fn presets_are_valid_curves_with_the_documented_shape() {
        for p in CurvePreset::ALL {
            let c = p.curve();
            let k = keys(&c);
            assert!(!k.is_empty(), "{p:?}");
            assert!(
                k.iter()
                    .all(|(t, v)| (0.0..=1.0).contains(t) && v.is_finite())
            );
            assert!(k.windows(2).all(|w| w[0].0 < w[1].0), "{p:?} sorted");
            assert!(!p.label().is_empty());
        }
        assert_eq!(CurvePreset::Constant.curve().sample(0.3), 1.0);
        assert_eq!(CurvePreset::RampUp.curve().sample(1.0), 1.0);
        assert_eq!(CurvePreset::RampDown.curve().sample(0.0), 1.0);
        assert_eq!(
            CurvePreset::EaseInOut.curve().interpolation(),
            Interpolation::Smooth
        );
        assert!((CurvePreset::Bell.curve().sample(0.5) - 1.0).abs() < 1e-6);
        assert_eq!(CurvePreset::Bell.curve().sample(0.0), 0.0);
        let pulse = CurvePreset::Pulse.curve();
        assert_eq!(
            (pulse.sample(0.1), pulse.sample(0.5), pulse.sample(0.9)),
            (0.0, 1.0, 0.0)
        );
    }

    #[test]
    fn the_editor_shows_the_source_unless_it_just_edited() {
        let mut e = CurveEditor::new(ParticleCurve::linear(0.0, 1.0));
        let other = ParticleCurve::constant(3.0);
        e.sync(&other);
        assert_eq!(e.curve, other);
        // After an edit the source is ignored for a few frames, then followed again.
        e.hold = 2;
        e.sync(&ParticleCurve::linear(5.0, 6.0));
        e.sync(&ParticleCurve::linear(5.0, 6.0));
        assert_eq!(e.curve, other);
        e.sync(&ParticleCurve::linear(5.0, 6.0));
        assert_eq!(e.curve, ParticleCurve::linear(5.0, 6.0));
        // Never while dragging; the selection stays in range.
        e.drag = Some(Drag {
            index: 0,
            start: (0.0, 0.0),
            range: (0.0, 1.0),
        });
        e.sync(&ParticleCurve::constant(9.0));
        assert_ne!(e.curve, ParticleCurve::constant(9.0));
        e.drag = None;
        e.selected = 1;
        e.sync(&ParticleCurve::constant(9.0));
        assert_eq!(e.selected, 0);
    }

    #[test]
    fn the_view_range_is_frozen_while_dragging() {
        let mut e = CurveEditor::new(ParticleCurve::keys([(0.0, 0.0), (1.0, 1.0)]));
        let before = e.view_range();
        e.drag = Some(Drag {
            index: 1,
            start: (1.0, 1.0),
            range: before,
        });
        e.curve = ParticleCurve::keys([(0.0, 0.0), (1.0, 50.0)]);
        assert_eq!(e.view_range(), before);
        e.drag = None;
        assert!(e.view_range().1 > 50.0);
        e.range = Some((-1.0, 2.0));
        assert_eq!(e.view_range(), (-1.0, 2.0));
    }

    #[test]
    fn a_step_segment_is_drawn_with_a_vertical_edge() {
        let c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])
            .with_segment(0, Interpolation::Step);
        let pts = polyline(&c);
        assert!(pts.len() <= MAX_POINTS);
        // Just before the key at 0.5 the line is still at the first key's value.
        let before = pts
            .iter()
            .rev()
            .find(|p| p.0 < 0.5 && p.0 > 0.4998)
            .expect("a point right before the step");
        assert_eq!(before.1, 0.0);
        assert!(pts.iter().any(|p| p.0 == 0.5 && p.1 == 1.0));
        // A curve with many keys still fits the shader's limit.
        let many = ParticleCurve::keys((0..60).map(|i| (i as f32 / 59.0, (i % 2) as f32)))
            .with_interpolation(Interpolation::Step);
        assert!(polyline(&many).len() <= MAX_POINTS);
    }

    #[test]
    fn a_tangent_handle_sits_along_its_slope_and_dragging_it_gives_the_slope_back() {
        let map = PlotMap {
            size: Vec2::new(400.0, 170.0),
            lo: 0.0,
            hi: 2.0,
        };
        for slope in [-4.0f32, -0.5, 0.0, 0.3, 2.0, 9.0] {
            let out = tangent_offset(&map, slope, true);
            let inn = tangent_offset(&map, slope, false);
            assert!((out.length() - TANGENT_PX).abs() < 1e-3);
            assert_eq!(inn, -out, "the in arm is opposite");
            assert!(out.x > 0.0 && inn.x < 0.0);
            let key = Vec2::new(100.0, 60.0);
            let got = slope_from_handle(&map, key, key + out, true).unwrap();
            assert!(
                (got - slope).abs() < 1e-3 * slope.abs().max(1.0),
                "{slope} -> {got}"
            );
            let got = slope_from_handle(&map, key, key + inn, false).unwrap();
            assert!(
                (got - slope).abs() < 1e-3 * slope.abs().max(1.0),
                "in: {slope} -> {got}"
            );
        }
        // A handle dragged onto or past the key's other side gives no slope.
        let key = Vec2::new(100.0, 60.0);
        assert_eq!(
            slope_from_handle(&map, key, key + Vec2::new(-10.0, 5.0), true),
            None
        );
        assert_eq!(
            slope_from_handle(&map, key, key + Vec2::new(10.0, 5.0), false),
            None
        );
        assert_eq!(slope_from_handle(&map, key, key, true), None);
        // A steeper arm points higher.
        assert!(tangent_offset(&map, 3.0, true).y < tangent_offset(&map, 1.0, true).y);
    }

    #[test]
    fn dragging_a_tangent_moves_both_arms_while_they_are_equal_and_one_once_they_differ() {
        let c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])
            .with_interpolation(Interpolation::Hermite);
        let both = with_dragged_tangent(&c, 1, true, 3.0);
        assert_eq!(both.explicit_tangents(1), Some((3.0, 3.0)));
        let broken = c.clone().with_tangents(1, 1.0, -1.0);
        let out = with_dragged_tangent(&broken, 1, true, 2.0);
        assert_eq!(out.explicit_tangents(1), Some((1.0, 2.0)));
        let inn = with_dragged_tangent(&broken, 1, false, 2.0);
        assert_eq!(inn.explicit_tangents(1), Some((2.0, -1.0)));
    }

    #[test]
    fn adding_a_key_keeps_the_segment_settings_and_the_shape() {
        let mut c =
            ParticleCurve::keys([(0.0, 0.0), (1.0, 1.0)]).with_segment(0, Interpolation::Step);
        let i = add_key(&mut c, 0.4);
        assert_eq!(i, 1);
        assert_eq!(c.segment_override(0), Some(Interpolation::Step));
        assert_eq!(c.segment_override(1), Some(Interpolation::Step));
        assert_eq!(c.sample(0.9), 0.0, "still a step");
        // Near an existing key nothing is added.
        let n = c.key_list().len();
        assert_eq!(add_key(&mut c, 0.4005), 1);
        assert_eq!(c.key_list().len(), n);
        let mut c = ParticleCurve::keys([(0.2, 1.0), (0.8, 2.0)]);
        add_key(&mut c, 5.0);
        assert_eq!(
            c.key_list().last().unwrap().0,
            1.0,
            "t is clamped to [0, 1]"
        );
    }

    #[test]
    fn moving_a_curve_key_keeps_the_order() {
        let mut c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])
            .with_segment(1, Interpolation::Smooth)
            .with_tangents(1, 0.5, 0.5);
        move_curve_key(&mut c, 1, 5.0, 2.0);
        let k = c.key_list()[1];
        assert!(k.0 < 1.0 && k.0 > 0.99 && k.1 == 2.0);
        assert_eq!(
            c.segment_override(1),
            Some(Interpolation::Smooth),
            "settings stay with the key"
        );
        assert_eq!(c.explicit_tangents(1), Some((0.5, 0.5)));
    }
}
