//! `NumberField`: the one number control of the inspector (`docs/ux-overhaul-proposal.md` §5.1) and
//! the **field behavior contract** of §6.4, implemented once.
//!
//! A 26 px field (the density's field height) shows `value unit`. **Drag** scrubs, **click** edits
//! as text, a faint fill bar shows where the value sits in a meaningful range (never for an
//! unbounded field). The contract, one row per gesture, every row with a pointer and a keyboard
//! form:
//!
//! | Gesture | Pointer | Keyboard (field focused) |
//! |---|---|---|
//! | Scrub | drag horizontally past 3 px: a step is [`NumberSpec::effective_step`] per 4 px; `Shift` x0.1, `Alt` x10, `Ctrl/Cmd` snaps to the step; one undo step on release (`is_final`) | `Up` / `Down`: plus or minus a step (same modifiers) |
//! | Edit as text | click without moving over 3 px: the text opens with the value selected | `Enter`, `F2`, or typing a character |
//! | Commit, move on, cancel | `Enter` commits, `Tab` or a click elsewhere commits and moves on, `Esc` restores | the same |
//! | Step in the text | `Up` / `Down` in the text | the same |
//! | Wheel | `Ctrl/Cmd` + wheel over the field steps it and does not scroll | |
//! | Reset | `Backspace` over a hovered field; the reset arrow; the menu | `Backspace` or `Delete` |
//! | Copy, paste | `Cmd+C` and `Cmd+V` over a hovered field (`1.5`) | `Cmd+C`, `Cmd+V` |
//! | Expressions | `2*pi`, `1/3`, `90deg`, `50%`, `0.5 + prev`, `0.18ms` ([`super::expr`]); an invalid one keeps the text and shows why | |
//!
//! The change reaches the host as a [`ValueChange<f32>`] on the field (`is_final` false while a
//! scrub is in progress, true on release, on `Enter`, on a step key). The host writes the model
//! and shows what the model holds with [`NumberField::sync`]; a field being scrubbed or edited
//! ignores a sync, so a round trip never fights the user.
//!
//! Entities: a field is 3 (the box, the value, the fill), 4 with a unit and 5 with a tick; the
//! text input exists only while editing (a child of the box, 2 more). Every observer is global and
//! keyed on [`NumberField`], none is per instance (prism-az1.19).

use std::borrow::Cow;

use bevy::feathers::theme::ThemeToken;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusLost, FocusedInput, InputFocus};
use bevy::picking::cursor::{EntityCursor, OverrideCursor};
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerDragEnd, PointerPress, PointerScroll,
};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle, TextEdit};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{TextInput, ValueChange};
use bevy::window::SystemCursorIcon;

use super::common::Look;
use super::common::{
    BAR_W, FIELD_RADIUS, FieldError, KitClipboard, Modified, Mods, ResetValue, focusable, inert,
    set, tid,
};
use super::expr::{self, EvalContext};
use crate::theme::{Pillar, PrismTheme, TextRole, token};

/// A drag shorter than this (UI px) is a click.
pub const CLICK_SLOP: f32 = 3.0;
/// UI px of drag per step.
pub const PX_PER_STEP: f32 = 4.0;

/// What a number field edits: limits, range, step, unit and default.
#[derive(Clone, Debug, PartialEq)]
pub struct NumberSpec {
    /// Hard limits: the value is clamped to them.
    pub min: Option<f32>,
    /// Hard limits: the value is clamped to them.
    pub max: Option<f32>,
    /// The meaningful range: draws the fill bar and is what `50%` means. Never set for an
    /// unbounded field.
    pub range: Option<(f32, f32)>,
    /// One step: the arrow keys, the wheel and four pixels of drag. `None`: a tenth of the range,
    /// else 0.01.
    pub step: Option<f32>,
    /// Decimals shown.
    pub precision: usize,
    /// The unit shown after the value (`"s"`, `"ms"`, `"m"`), and the family a typed unit may
    /// belong to.
    pub unit: Option<&'static str>,
    /// An angle: stored in radians, shown and typed in degrees.
    pub angle: bool,
    /// The default: what reset restores. A field without one has no reset arrow.
    pub default: Option<f32>,
    /// Whole numbers only.
    pub integer: bool,
    /// The pillar whose accent colors the fill and the scrub border.
    pub pillar: Pillar,
    /// A colored tick on the left edge (an axis of a vector).
    pub tick: Option<ThemeToken>,
}

impl Default for NumberSpec {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            range: None,
            step: None,
            precision: 2,
            unit: None,
            angle: false,
            default: None,
            integer: false,
            pillar: Pillar::Graph,
            tick: None,
        }
    }
}

impl NumberSpec {
    /// An unbounded field, two decimals.
    pub fn new() -> Self {
        Self::default()
    }

    /// With a meaningful range (the fill bar) that is also the hard limit.
    pub fn bounded(mut self, lo: f32, hi: f32) -> Self {
        self.range = Some((lo, hi));
        self.min = Some(lo);
        self.max = Some(hi);
        self
    }

    /// With a meaningful range that is not a limit (the fill bar only).
    pub fn soft(mut self, lo: f32, hi: f32) -> Self {
        self.range = Some((lo, hi));
        self
    }

    /// With a default.
    pub fn default_value(mut self, v: f32) -> Self {
        self.default = Some(v);
        self
    }

    /// With a unit.
    pub fn unit(mut self, unit: &'static str) -> Self {
        self.unit = Some(unit);
        self
    }

    /// An angle in radians, shown in degrees.
    pub fn angle(mut self) -> Self {
        self.angle = true;
        self.unit = Some("°");
        self.precision = 1;
        self
    }

    /// With a step.
    pub fn step(mut self, step: f32) -> Self {
        self.step = Some(step);
        self
    }

    /// With a number of decimals.
    pub fn precision(mut self, p: usize) -> Self {
        self.precision = p;
        self
    }

    /// Whole numbers.
    pub fn integer(mut self) -> Self {
        self.integer = true;
        self.precision = 0;
        self
    }

    /// With the pillar whose accent it uses.
    pub fn pillar(mut self, pillar: Pillar) -> Self {
        self.pillar = pillar;
        self
    }

    /// With a tick on the left edge.
    pub fn tick(mut self, tick: ThemeToken) -> Self {
        self.tick = Some(tick);
        self
    }

    /// One step, in stored units: [`NumberSpec::step`], else a tenth of the range, else 0.01 (1
    /// for an integer field).
    pub fn effective_step(&self) -> f32 {
        let s = self.step.unwrap_or_else(|| match self.range {
            Some((lo, hi)) if hi > lo => (hi - lo) / 10.0,
            _ => 0.01,
        });
        if self.integer { s.round().max(1.0) } else { s }
    }

    /// How much a pixel of drag changes the value.
    pub fn per_px(&self) -> f32 {
        self.effective_step() / PX_PER_STEP
    }

    /// `v` inside the hard limits (and whole, for an integer field).
    pub fn clamp(&self, v: f32) -> f32 {
        let v = if self.integer { v.round() } else { v };
        v.clamp(self.min.unwrap_or(f32::MIN), self.max.unwrap_or(f32::MAX))
    }

    /// `v` rounded to a multiple of the step.
    pub fn snap(&self, v: f32) -> f32 {
        let s = self.effective_step();
        (v / s).round() * s
    }

    fn context(&self, prev: f32) -> EvalContext<'_> {
        EvalContext {
            prev: f64::from(prev),
            range: self.range.map(|(a, b)| (f64::from(a), f64::from(b))),
            unit: if self.angle { None } else { self.unit },
            angle: self.angle,
        }
    }

    /// Evaluates what the user typed against this field, returning the stored value.
    ///
    /// # Errors
    ///
    /// The text is not an expression this field accepts (the reason is a sentence).
    pub fn parse(&self, text: &str, prev: f32) -> Result<f32, expr::ExprError> {
        expr::eval(text, self.context(prev)).map(|v| self.clamp(v as f32))
    }

    /// The text the field shows.
    pub fn display(&self, v: f32) -> String {
        expr::format_display(f64::from(v), self.precision, self.angle)
    }

    /// The text an edit opens with.
    pub fn edit_text(&self, v: f32) -> String {
        expr::format_edit(f64::from(v), self.angle)
    }
}

/// The state of a press on a field.
#[derive(Clone, Copy, Debug)]
struct Press {
    /// The value when the press began (the readout shows the change since).
    start: f32,
    /// The value being built by the drag, unclamped, so that a clamp does not eat movement.
    raw: f32,
    /// The drag's horizontal distance at the last event (UI px), so a step is the difference.
    last_x: f32,
    /// The drag passed [`CLICK_SLOP`]: it is a scrub and not a click.
    scrubbing: bool,
}

/// The text of an edit in progress.
#[derive(Clone, Debug)]
struct EditState {
    /// The `EditableText` child.
    text: Entity,
    /// The value when the edit began (`prev`, and what `Esc` restores).
    original: f32,
}

/// The number control. The value is the host's to set ([`NumberField::sync`]).
#[derive(Component, Clone, Debug)]
pub struct NumberField {
    /// The value shown.
    pub value: f32,
    /// What it edits.
    pub spec: NumberSpec,
    value_text: Entity,
    unit_text: Option<Entity>,
    fill: Entity,
    press: Option<Press>,
    /// The last press moved past the slop: the click that follows is not a click.
    moved: bool,
    edit: Option<EditState>,
}

impl NumberField {
    /// Shows `value` (what the model holds) unless the user is scrubbing or typing. Returns
    /// whether it changed. Call it every frame with the model's value; it writes only on change.
    pub fn sync(&mut self, value: f32) -> bool {
        if self.press.is_some_and(|p| p.scrubbing) || self.edit.is_some() {
            return false;
        }
        if (self.value - value).abs() <= 1e-6 * value.abs().max(1.0) {
            return false;
        }
        self.value = value;
        true
    }

    /// Whether the text input is open.
    pub fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Whether a scrub is in progress.
    pub fn is_scrubbing(&self) -> bool {
        self.press.is_some_and(|p| p.scrubbing)
    }

    /// The text input while editing.
    pub fn edit_entity(&self) -> Option<Entity> {
        self.edit.as_ref().map(|e| e.text)
    }

    /// Whether the value differs from its default.
    pub fn is_modified(&self) -> bool {
        self.spec
            .default
            .is_some_and(|d| (d - self.value).abs() > 1e-6 * d.abs().max(1.0))
    }
}

/// Marks the text input of an edit: it knows its field.
#[derive(Component, Clone, Copy, Debug)]
pub struct NumberEditText {
    /// The field.
    pub field: Entity,
}

/// Spawns a number field of `value` under `parent`, with `id` as its `TestId`.
pub fn spawn_number_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    spec: NumberSpec,
    value: f32,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let m = theme.metrics();
    let ticked = spec.tick.is_some();
    let root = commands
        .spawn((
            Node {
                height: Val::Px(m.field),
                min_width: Val::Px(64.0),
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(if ticked { 9.0 } else { 8.0 }), Val::Px(0.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(FIELD_RADIUS)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(token::FIELD_BG)),
            BorderColor::all(Color::NONE),
            BoxShadow::default(),
            EntityCursor::System(SystemCursorIcon::ColResize),
            focusable(),
            tid(id.clone()),
            ChildOf(parent),
            Name::new("number field"),
        ))
        .id();
    let fill = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Percent(0.0),
                border: UiRect::right(Val::Px(1.0)),
                border_radius: BorderRadius::left(Val::Px(FIELD_RADIUS - 1.0)),
                display: if spec.range.is_some() {
                    Display::Flex
                } else {
                    Display::None
                },
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
            inert(),
            ChildOf(root),
        ))
        .id();
    if let Some(tick) = &spec.tick {
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                width: Val::Px(BAR_W),
                ..default()
            },
            BackgroundColor(theme.color(tick)),
            inert(),
            ChildOf(root),
        ));
    }
    let value_text = commands
        .spawn((
            Text::new(spec.display(value)),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(root),
        ))
        .id();
    let unit_text = spec.unit.map(|u| {
        commands
            .spawn((
                Text::new(u),
                theme.text(TextRole::Caption),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                inert(),
                ChildOf(root),
            ))
            .id()
    });
    commands.entity(root).try_insert((
        NumberField {
            value: spec.clamp(value),
            spec,
            value_text,
            unit_text,
            fill,
            press: None,
            moved: false,
            edit: None,
        },
        super::keys::KitField,
    ));
    root
}

// ---- changes ------------------------------------------------------------------------------------

fn emit(commands: &mut Commands, source: Entity, value: f32, is_final: bool) {
    commands.trigger(ValueChange {
        source,
        value,
        is_final,
    });
}

/// Sets the value and tells the host. No event when it does not change.
fn change(
    commands: &mut Commands,
    root: Entity,
    field: &mut NumberField,
    value: f32,
    is_final: bool,
) -> bool {
    let value = field.spec.clamp(value);
    if (value - field.value).abs() <= f32::EPSILON * value.abs().max(1.0) {
        return false;
    }
    field.value = value;
    emit(commands, root, value, is_final);
    true
}

// ---- pointer ------------------------------------------------------------------------------------

pub(super) fn on_press(
    mut ev: On<PointerPress>,
    mut fields: Query<(&mut NumberField, Has<InteractionDisabled>)>,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok((mut field, disabled)) = fields.get_mut(ev.entity) else {
        return;
    };
    if disabled || field.edit.is_some() {
        return;
    }
    let raw = field.value;
    field.press = Some(Press {
        start: raw,
        raw,
        last_x: 0.0,
        scrubbing: false,
    });
    field.moved = false;
    ev.propagate(false);
}

pub(super) fn on_drag(
    mut ev: On<PointerDrag>,
    mut fields: Query<&mut NumberField>,
    keys: Res<ButtonInput<KeyCode>>,
    ui_scale: Res<UiScale>,
    mut cursor: ResMut<OverrideCursor>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(mut field) = fields.get_mut(ev.entity) else {
        return;
    };
    let Some(mut press) = field.press else {
        return;
    };
    ev.propagate(false);
    let mods = Mods::read(&keys);
    // The drag's distance is in the target's logical px: UI px times `UiScale`. The step is the
    // difference of two distances, so the movement before the first event is not lost.
    let x = ev.distance.x / ui_scale.0;
    let dx = x - press.last_x;
    press.last_x = x;
    press.raw += dx * field.spec.per_px() * mods.step_scale();
    if !press.scrubbing {
        if ev.distance.length() / ui_scale.0 <= CLICK_SLOP {
            field.press = Some(press);
            return;
        }
        press.scrubbing = true;
        field.moved = true;
        cursor.0 = Some(EntityCursor::System(SystemCursorIcon::ColResize));
    }
    field.press = Some(press);
    let mut v = field.spec.clamp(press.raw);
    if mods.command {
        v = field.spec.clamp(field.spec.snap(press.raw));
    }
    let root = ev.entity;
    change(&mut commands, root, &mut field, v, false);
}

pub(super) fn on_drag_end(
    mut ev: On<PointerDragEnd>,
    mut fields: Query<&mut NumberField>,
    mut cursor: ResMut<OverrideCursor>,
    mut commands: Commands,
) {
    let Ok(mut field) = fields.get_mut(ev.entity) else {
        return;
    };
    ev.propagate(false);
    if field.press.is_some_and(|p| p.scrubbing) {
        cursor.0 = None;
        // One undo step: the value as it stands, final.
        emit(&mut commands, ev.entity, field.value, true);
    }
    field.press = None;
}

pub(super) fn on_click(
    mut ev: On<PointerClick>,
    mut fields: Query<(&mut NumberField, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok((mut field, disabled)) = fields.get_mut(ev.entity) else {
        return;
    };
    ev.propagate(false);
    if disabled || field.moved || field.edit.is_some() {
        return;
    }
    // A press that never became a scrub ends here (a scrub ends in `on_drag_end`, which may run
    // before or after this click).
    field.press = None;
    let root = ev.entity;
    commands.queue(move |world: &mut World| begin_edit(world, root, None));
}

pub(super) fn on_scroll(
    mut ev: On<PointerScroll>,
    mut fields: Query<(&mut NumberField, Has<InteractionDisabled>)>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let Ok((mut field, disabled)) = fields.get_mut(ev.entity) else {
        return;
    };
    let mods = Mods::read(&keys);
    if !mods.command {
        return;
    }
    // Over a field with the command key: step it, and do not scroll the panel under it.
    ev.propagate(false);
    if disabled || field.edit.is_some() {
        return;
    }
    let notches = match ev.unit {
        bevy::input::mouse::MouseScrollUnit::Line => ev.y,
        bevy::input::mouse::MouseScrollUnit::Pixel => ev.y / 20.0,
    };
    if notches == 0.0 {
        return;
    }
    let step = field.spec.effective_step()
        * Mods {
            command: false,
            ..mods
        }
        .step_scale();
    let v = field.value + step * notches.signum() * notches.abs().max(1.0).floor();
    change(&mut commands, ev.entity, &mut field, v, true);
}

// ---- reset, copy, paste ---------------------------------------------------------------------------

pub(super) fn on_reset(
    ev: On<ResetValue>,
    mut fields: Query<&mut NumberField>,
    mut commands: Commands,
) {
    let Ok(mut field) = fields.get_mut(ev.entity) else {
        return;
    };
    if let Some(d) = field.spec.default
        && field.edit.is_none()
    {
        change(&mut commands, ev.entity, &mut field, d, true);
    }
}

pub(super) fn on_copy(
    ev: On<super::keys::CopyValue>,
    fields: Query<(&NumberField, Option<&ChildOf>)>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok((field, parent)) = fields.get(ev.entity) else {
        return;
    };
    if ev.whole
        && let Some(p) = parent
    {
        // A component of a vector: the whole vector is the parent's to copy.
        commands.trigger(super::keys::CopyValue {
            entity: p.parent(),
            whole: true,
        });
        return;
    }
    let text = field.spec.edit_text(field.value);
    clip.copy(&text, system.as_deref_mut());
}

pub(super) fn on_paste(
    ev: On<super::keys::PasteValue>,
    mut fields: Query<(&mut NumberField, Option<&ChildOf>)>,
    clip: Res<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok((mut field, parent)) = fields.get_mut(ev.entity) else {
        return;
    };
    let Some(text) = clip.paste(system.as_deref_mut()) else {
        return;
    };
    // A tuple, `(1, 0.5, 0)`, is a whole vector: the parent's to paste.
    if (text.trim_start().starts_with('(') || text.trim_start().starts_with('#'))
        && let Some(p) = parent
    {
        commands.trigger(super::keys::PasteValue {
            entity: p.parent(),
            whole: true,
        });
        return;
    }
    if field.edit.is_some() {
        return;
    }
    let prev = field.value;
    if let Ok(v) = field.spec.parse(&text, prev) {
        change(&mut commands, ev.entity, &mut field, v, true);
    }
}

// ---- keyboard -------------------------------------------------------------------------------------

/// Keys on a focused field and on the text of an edit. The hop is the field's own, so the text
/// input's observer (a hop earlier) has already run and this one is the only one to answer.
pub(super) fn on_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    mut fields: Query<(&mut NumberField, Has<InteractionDisabled>)>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok((mut field, disabled)) = fields.get_mut(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    let key = ev.input.logical_key.clone();
    let typed = ev.input.text.clone();
    let mods = Mods::read(&keys);
    if let Some(edit) = &field.edit {
        // The key came from the text input of the edit.
        let text = edit.text;
        match &key {
            Key::Enter => {
                ev.propagate(false);
                commands.queue(move |w: &mut World| finish_edit(w, hop, Finish::Commit));
            }
            Key::Escape => {
                ev.propagate(false);
                commands.queue(move |w: &mut World| finish_edit(w, hop, Finish::Cancel));
            }
            _ => {}
        }
        let _ = text;
        return;
    }
    if disabled || ev.original_event_target() != hop {
        return;
    }
    let step = field.spec.effective_step() * mods.step_scale();
    match &key {
        Key::ArrowUp | Key::ArrowDown if !mods.command => {
            ev.propagate(false);
            let sign = if key == Key::ArrowUp { 1.0 } else { -1.0 };
            let v = field.value + sign * step;
            let v = if mods.command { field.spec.snap(v) } else { v };
            change(&mut commands, hop, &mut field, v, true);
        }
        Key::Enter | Key::F2 => {
            ev.propagate(false);
            commands.queue(move |w: &mut World| begin_edit(w, hop, None));
        }
        Key::Character(_) if !mods.command && !mods.alt => {
            // Typing on a focused field starts an edit with what was typed.
            if let Some(text) = &typed
                && !text.is_empty()
            {
                ev.propagate(false);
                let seed = text.to_string();
                commands.queue(move |w: &mut World| begin_edit(w, hop, Some(seed)));
            }
        }
        _ => {}
    }
}

/// `Up` and `Down` in the text of an edit. The text input consumes them (they would move a caret
/// between lines), so this runs on the text's own hop and not on the field's.
pub(super) fn on_text_key(
    ev: On<FocusedInput<KeyboardInput>>,
    texts: Query<&NumberEditText>,
    fields: Query<&NumberField>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(t) = texts.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed || ev.original_event_target() != hop {
        return;
    }
    let sign = match ev.input.logical_key {
        Key::ArrowUp => 1.0,
        Key::ArrowDown => -1.0,
        _ => return,
    };
    let mods = Mods::read(&keys);
    if mods.command {
        return;
    }
    let Ok(field) = fields.get(t.field) else {
        return;
    };
    let step = sign * field.spec.effective_step() * mods.step_scale();
    let root = t.field;
    commands.queue(move |w: &mut World| step_text(w, root, hop, step));
}

// ---- the text edit -------------------------------------------------------------------------------

/// How an edit ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    /// `Enter`: apply and keep the keyboard focus on the field.
    Commit,
    /// `Esc`: restore. The text input has already blurred.
    Cancel,
    /// Focus went elsewhere (`Tab`, a click): apply, and focus stays where it went.
    Blur,
}

fn begin_edit(world: &mut World, root: Entity, seed: Option<String>) {
    let Some(theme) = world.get_resource::<PrismTheme>().cloned() else {
        return;
    };
    let Some(field) = world.get::<NumberField>(root) else {
        return;
    };
    if let Some(edit) = &field.edit {
        let text = edit.text;
        world
            .resource_mut::<InputFocus>()
            .set(text, FocusCause::Navigated);
        return;
    }
    let original = field.value;
    let initial = field.spec.edit_text(original);
    let m = theme.metrics();
    let text = world
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                padding: UiRect::axes(Val::Px(8.0), Val::Px(0.0)),
                ..default()
            },
            TextInput,
            EditableText::new(&initial),
            TabIndex(0),
            theme.text(TextRole::MonoSmall),
            LineHeight::Px(m.field - 2.0),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            TextCursorStyle {
                color: theme.color(token::ACCENT_GRAPH),
                selection_color: theme.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            EntityCursor::System(SystemCursorIcon::Text),
            NumberEditText { field: root },
            ChildOf(root),
            Name::new("number edit"),
        ))
        .id();
    #[cfg(any(test, feature = "testing"))]
    if let Some(id) = world.get::<crate::testing::TestId>(root).cloned() {
        world
            .entity_mut(text)
            .insert(crate::testing::TestId::new(format!("{}.text", id.0)));
    }
    if let Some(mut e) = world.entity_mut(text).get_mut::<EditableText>() {
        match seed {
            // Typing started the edit: what was typed replaces the value.
            Some(s) => {
                e.editor_mut().set_text(&s);
                e.queue_edit(TextEdit::TextEnd(false));
            }
            None => e.queue_edit(TextEdit::SelectAll),
        }
    }
    if let Some(mut field) = world.get_mut::<NumberField>(root) {
        field.edit = Some(EditState { text, original });
        field.press = None;
    }
    // While editing, the text input is the stop in the tab order, not the box around it.
    world.entity_mut(root).insert(TabIndex(-1));
    world
        .resource_mut::<InputFocus>()
        .set(text, FocusCause::Navigated);
}

fn trigger_change(world: &mut World, source: Entity, value: f32, is_final: bool) {
    world.trigger(ValueChange {
        source,
        value,
        is_final,
    });
}

/// Applies or drops the text of an edit.
fn finish_edit(world: &mut World, root: Entity, how: Finish) {
    let Some(field) = world.get::<NumberField>(root) else {
        return;
    };
    let Some(edit) = field.edit.clone() else {
        return;
    };
    let spec = field.spec.clone();
    let live = field.value;
    let typed = world
        .get::<EditableText>(edit.text)
        .map(|t| t.value().to_string())
        .unwrap_or_default();
    let differs = |a: f32, b: f32| (a - b).abs() > 1e-6 * a.abs().max(b.abs()).max(1.0);
    if how == Finish::Cancel {
        // Restore what the field held before the edit (arrow steps in the text moved it live).
        if let Some(mut f) = world.get_mut::<NumberField>(root) {
            f.edit = None;
            f.value = edit.original;
        }
        if differs(live, edit.original) {
            trigger_change(world, root, edit.original, true);
        }
    } else {
        match spec.parse(&typed, edit.original) {
            Ok(v) => {
                if let Some(mut f) = world.get_mut::<NumberField>(root) {
                    f.edit = None;
                    f.value = v;
                }
                // Final when anything moved, a live step included (the host has seen the
                // non-final ones and needs the one that closes the gesture).
                if differs(v, edit.original) || differs(live, edit.original) {
                    trigger_change(world, root, v, true);
                }
            }
            Err(e) => {
                // Keep the text and say why; `Esc` restores.
                world.entity_mut(root).insert(FieldError(e.0));
                return;
            }
        }
    }
    if how == Finish::Commit {
        world
            .resource_mut::<InputFocus>()
            .set(root, FocusCause::Navigated);
    }
    world.entity_mut(root).remove::<FieldError>();
    world.entity_mut(root).insert(TabIndex(0));
    if let Ok(e) = world.get_entity_mut(edit.text) {
        e.despawn();
    }
}

/// `Up` or `Down` in the text of an edit: the number in it moves by `delta` and the field follows.
fn step_text(world: &mut World, root: Entity, text: Entity, delta: f32) {
    let Some(field) = world.get::<NumberField>(root) else {
        return;
    };
    let (spec, original, live) = (
        field.spec.clone(),
        field.edit.as_ref().map_or(field.value, |e| e.original),
        field.value,
    );
    let typed = world
        .get::<EditableText>(text)
        .map(|t| t.value().to_string())
        .unwrap_or_default();
    let current = spec.parse(&typed, original).unwrap_or(live);
    let next = spec.clamp(current + delta);
    if let Some(mut e) = world.get_mut::<EditableText>(text) {
        e.queue_edit(TextEdit::SelectAll);
        e.queue_edit(TextEdit::Insert(spec.edit_text(next).into()));
    }
    // The value follows live (not final): the edit ends with `Enter`.
    if let Some(mut f) = world.get_mut::<NumberField>(root) {
        f.value = next;
    }
    world.entity_mut(root).remove::<FieldError>();
    trigger_change(world, root, next, false);
}

/// A text input of an edit lost the focus (`Tab`, a click elsewhere): the edit applies.
pub(super) fn on_focus_lost(
    ev: On<FocusLost>,
    texts: Query<&NumberEditText>,
    mut commands: Commands,
) {
    let Ok(t) = texts.get(ev.entity) else {
        return;
    };
    let root = t.field;
    commands.queue(move |w: &mut World| finish_edit(w, root, Finish::Blur));
}

// ---- style ----------------------------------------------------------------------------------------

/// Every frame, writes only what changed: the shown text, the fill, the colors of the state.
#[allow(clippy::too_many_arguments)]
pub(super) fn style(
    theme: Res<PrismTheme>,
    focus: Res<InputFocus>,
    mut fields: Query<(
        Entity,
        &NumberField,
        &Hovered,
        &mut BackgroundColor,
        &mut BorderColor,
        &mut BoxShadow,
        Has<InteractionDisabled>,
        Has<Modified>,
        Option<&FieldError>,
        Option<&Look>,
    )>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut Node), Without<NumberField>>,
    mut nodes: Query<
        (&mut Node, &mut BackgroundColor, &mut BorderColor),
        (Without<NumberField>, Without<Text>),
    >,
    mut commands: Commands,
) {
    for (root, field, hovered, mut bg, mut border, mut shadow, disabled, modified, error, look) in
        &mut fields
    {
        let forced_edit = matches!(look, Some(Look::Edit | Look::Invalid));
        let editing = field.edit.is_some() || forced_edit;
        let scrubbing = field.is_scrubbing() || look == Some(&Look::Scrub);
        let hover = hovered.get() || look == Some(&Look::Hover);
        let focused = focus.get() == Some(root);
        let accent = theme.color(field.spec.pillar.accent());
        let invalid = error.is_some() || look == Some(&Look::Invalid);

        let (want_bg, want_border) = if invalid {
            (
                theme.color(token::FIELD_BG_EDIT),
                theme.color(token::STATUS_ERROR),
            )
        } else if editing {
            (
                theme.color(token::FIELD_BG_EDIT),
                theme.color(token::ACCENT_GRAPH),
            )
        } else if scrubbing {
            (theme.color(token::FIELD_BG), accent)
        } else if hover && !disabled {
            (
                theme.color(token::FIELD_BG),
                theme.color(token::BORDER_STRONG),
            )
        } else {
            (theme.color(token::FIELD_BG), Color::NONE)
        };
        set(&mut bg.0, want_bg);
        set(&mut *border, BorderColor::all(want_border));
        let want_shadow = if invalid {
            glow(theme.color_a(token::STATUS_ERROR, 0.18))
        } else if editing {
            glow(theme.color_a(token::ACCENT_GRAPH, 0.25))
        } else {
            BoxShadow::default()
        };
        if shadow.0 != want_shadow.0 {
            *shadow = want_shadow;
        }
        let _ = (focused, modified);

        // The value and the unit.
        if let Ok((mut text, mut color, mut node)) = texts.get_mut(field.value_text) {
            let shown = match look {
                Some(Look::Edit) => "2*pi|".to_string(),
                Some(Look::Invalid) => "xg".to_string(),
                _ => field.spec.display(field.value),
            };
            if text.0 != shown {
                text.0 = shown;
            }
            let ink = if disabled {
                theme.color(token::TEXT_DISABLED)
            } else {
                theme.color(token::TEXT_PRIMARY)
            };
            set(&mut color.0, ink);
            // The text input of a real edit replaces the value; a forced look keeps it drawn.
            let display = if field.edit.is_some() {
                Display::None
            } else {
                Display::Flex
            };
            set(&mut node.display, display);
        }
        if let Some(u) = field.unit_text
            && let Ok((mut text, mut color, mut node)) = texts.get_mut(u)
        {
            let unit = field.spec.unit.unwrap_or_default();
            if text.0 != unit {
                text.0 = unit.to_string();
            }
            set(&mut color.0, theme.color(token::TEXT_TERTIARY));
            let display = if editing {
                Display::None
            } else {
                Display::Flex
            };
            set(&mut node.display, display);
        }
        // The fill bar, only for a meaningful range.
        if let Ok((mut node, mut fbg, mut fborder)) = nodes.get_mut(field.fill)
            && let Some((lo, hi)) = field.spec.range
            && hi > lo
        {
            let t = ((field.value - lo) / (hi - lo)).clamp(0.0, 1.0);
            let w = Val::Percent(t * 100.0);
            set(&mut node.width, w);
            set(
                &mut node.display,
                if editing {
                    Display::None
                } else {
                    Display::Flex
                },
            );
            let (fa, fb) = if disabled { (0.07, 0.25) } else { (0.13, 0.5) };
            set(&mut fbg.0, accent.with_alpha(fa));
            set(&mut *fborder, BorderColor::all(accent.with_alpha(fb)));
        }
        // The modified marker follows the value (a `PropertyRow` reads it).
        match (field.is_modified(), modified) {
            (true, false) => {
                commands.entity(root).try_insert(Modified);
            }
            (false, true) => {
                commands.entity(root).try_remove::<Modified>();
            }
            _ => {}
        }
    }
}

fn glow(color: Color) -> BoxShadow {
    BoxShadow::new(
        color,
        Val::Px(0.0),
        Val::Px(0.0),
        Val::Px(2.0),
        Val::Px(0.0),
    )
}

// ---- the readout above a field being scrubbed ----------------------------------------------------

/// The readout of a scrub: `◂ +0.32 ▸ ⇧ fine · ⌘ snap`, above the field, while it is scrubbed.
#[derive(Component, Clone, Copy, Debug)]
pub struct ScrubBubble {
    field: Entity,
}

/// Spawns the readout while a field is scrubbed (or forced to [`Look::Scrub`]) and despawns it
/// after; it hangs under a root-level anchor that takes the field's box, like the tooltip.
#[allow(clippy::too_many_arguments)]
pub(super) fn scrub_readout(
    theme: Res<PrismTheme>,
    fields: Query<(
        Entity,
        &NumberField,
        Option<&Look>,
        &ComputedNode,
        &UiGlobalTransform,
    )>,
    bubbles: Query<(Entity, &ScrubBubble, &Children)>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    use bevy::ui_widgets::popover::{Popover, PopoverAlign, PopoverPlacement, PopoverSide};
    let active: Vec<_> = fields
        .iter()
        .filter(|(_, f, look, _, _)| f.is_scrubbing() || look == &Some(&Look::Scrub))
        .collect();
    for (anchor, b, _) in &bubbles {
        if !active.iter().any(|(e, ..)| *e == b.field) {
            commands.entity(anchor).try_despawn();
        }
    }
    for (root, field, look, computed, transform) in active {
        let rect = super::tooltip::screen_rect(computed, transform);
        let delta = match (field.press, look) {
            (Some(p), _) => field.value - p.start,
            (None, Some(Look::Scrub)) => 0.32,
            _ => 0.0,
        };
        let text = format!(
            "← {}{} →   ⇧ fine · ⌘ snap",
            if delta >= 0.0 { "+" } else { "−" },
            field.spec.display(delta.abs())
        );
        if let Some((anchor, _, kids)) = bubbles.iter().find(|(_, b, _)| b.field == root) {
            if let Ok(mut n) = nodes.get_mut(anchor) {
                set(&mut n.left, Val::Px(rect.min.x));
                set(&mut n.top, Val::Px(rect.min.y));
                set(&mut n.width, Val::Px(rect.width()));
                set(&mut n.height, Val::Px(rect.height()));
            }
            for k in kids.iter() {
                if let Ok(mut t) = texts.get_mut(k)
                    && t.0 != text
                {
                    t.0 = text.clone();
                }
            }
            continue;
        }
        let anchor = commands
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(rect.min.x),
                    top: Val::Px(rect.min.y),
                    width: Val::Px(rect.width()),
                    height: Val::Px(rect.height()),
                    ..default()
                },
                GlobalZIndex(crate::theme::layer::SCRUB),
                inert(),
                ScrubBubble { field: root },
                Name::new("scrub readout"),
            ))
            .id();
        commands.spawn((
            Text::new(text),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                padding: UiRect::axes(Val::Px(9.0), Val::Px(1.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(12.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::BORDER_STRONG)),
            Popover {
                positions: vec![
                    PopoverPlacement {
                        side: PopoverSide::Top,
                        align: PopoverAlign::Center,
                        gap: 4.0,
                    },
                    PopoverPlacement {
                        side: PopoverSide::Bottom,
                        align: PopoverAlign::Center,
                        gap: 4.0,
                    },
                ],
                window_margin: 6.0,
            },
            inert(),
            ChildOf(anchor),
        ));
    }
}

/// Begins a text edit of a field as if it had been clicked, with `seed` as the text (the gallery
/// and the docs show a field being edited without a pointer).
pub fn start_edit(world: &mut World, field: Entity, seed: Option<&str>) {
    begin_edit(world, field, seed.map(str::to_string));
}

/// Applies the text of a field being edited as if `Enter` had been pressed (an invalid text
/// leaves the field in its error state).
pub fn commit_edit(world: &mut World, field: Entity) {
    finish_edit(world, field, Finish::Commit);
}
