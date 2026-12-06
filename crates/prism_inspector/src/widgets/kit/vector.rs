//! `VectorField`: two to four [`NumberField`]s in one row with axis ticks (`X` red, `Y` green, `Z`
//! blue, `W` gray), a **link** toggle that applies a change of one component to all of them
//! (Blender's multi-edit) and a copy of the whole vector.
//!
//! A component is a full `NumberField`, so every gesture of §6.4 works on it. On top of that:
//!
//! | Gesture | Pointer | Keyboard |
//! |---|---|---|
//! | Link | the link button | `Space` or `Enter` on the focused button |
//! | Copy the whole vector | `Cmd+Alt+C` over a component: `(1, 0.5, 0)` | the same on a focused component |
//! | Paste a whole vector | `Cmd+V` of `(1, 0.5, 0)`, `1 0.5 0` or a hex color | the same |
//! | Reset the vector | the reset arrow, the menu | |
//!
//! The change reaches the host as a [`ValueChange<Vec4>`] on the vector (components beyond `n`
//! stay 0); [`VectorField::sync`] shows what the model holds.

use std::borrow::Cow;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::ValueChange;
use bevy::window::SystemCursorIcon;

use super::common::{KitClipboard, Modified, ResetValue, focusable, inert, set, tid};
use super::keys::{CopyValue, KitField, PasteValue};
use super::number::{NumberField, NumberSpec, spawn_number_field};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, token};

/// A row of number fields.
#[derive(Component, Clone, Debug)]
pub struct VectorField {
    /// The value (components beyond `n` are 0).
    pub value: Vec4,
    /// How many components: 2, 3 or 4.
    pub n: usize,
    /// What reset restores; none, no reset arrow.
    pub default: Option<Vec4>,
    /// A change of one component applies to all.
    pub linked: bool,
    /// The number field of each component (`Entity::PLACEHOLDER` beyond `n`).
    pub parts: [Entity; 4],
    link: Entity,
}

impl VectorField {
    /// Shows `value` (what the model holds). Returns whether it changed; the components follow in
    /// the next frame (a component being scrubbed or edited keeps what it shows).
    pub fn sync(&mut self, value: Vec4) -> bool {
        let same =
            (0..self.n).all(|i| (self.value[i] - value[i]).abs() <= 1e-6 * value[i].abs().max(1.0));
        if same {
            return false;
        }
        for i in 0..self.n {
            self.value[i] = value[i];
        }
        true
    }

    /// Whether the value differs from its default.
    pub fn is_modified(&self) -> bool {
        self.default.is_some_and(|d| {
            (0..self.n).any(|i| (d[i] - self.value[i]).abs() > 1e-6 * d[i].abs().max(1.0))
        })
    }
}

/// A component of a vector.
#[derive(Component, Clone, Copy, Debug)]
pub struct VectorPart {
    /// The vector.
    pub vector: Entity,
    /// 0 is X.
    pub index: usize,
}

/// The link button.
#[derive(Component, Clone, Copy, Debug)]
pub struct VectorLink {
    vector: Entity,
}

/// Spawns a vector field of `n` components under `parent`. `spec` is the spec of each component
/// (its tick is set per axis); `default` is the whole vector's default.
#[allow(clippy::too_many_arguments)]
pub fn spawn_vector_field(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    n: usize,
    spec: NumberSpec,
    value: Vec4,
    default_value: Option<Vec4>,
    linked: bool,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let n = n.clamp(2, 4);
    let root = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(3.0),
                ..default()
            },
            tid(id.clone()),
            ChildOf(parent),
            Name::new("vector field"),
        ))
        .id();
    let ticks = [
        token::FIELD_AXIS_X,
        token::FIELD_AXIS_Y,
        token::FIELD_AXIS_Z,
        token::FIELD_AXIS_W,
    ];
    let mut parts = [Entity::PLACEHOLDER; 4];
    for i in 0..n {
        let mut s = spec.clone();
        s.tick = Some(ticks[i].clone());
        s.default = default_value.map(|d| d[i]);
        let e = spawn_number_field(
            commands,
            theme,
            root,
            format!("{id}.{}", ["x", "y", "z", "w"][i]),
            s,
            value[i],
        );
        commands.entity(e).try_insert((
            VectorPart {
                vector: root,
                index: i,
            },
            // Three components and a link button fit a narrow column.
            Node {
                min_width: Val::Px(40.0),
                ..number_node(theme)
            },
        ));
        parts[i] = e;
    }
    let hit = theme.metrics().hit;
    let link = commands
        .spawn((
            Node {
                width: Val::Px(hit),
                height: Val::Px(hit),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
            focusable(),
            VectorLink { vector: root },
            tid(format!("{id}.link")),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        Text::new(Icon::Link.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(link),
    ));
    commands.entity(root).try_insert((
        VectorField {
            value,
            n,
            default: default_value,
            linked,
            parts,
            link,
        },
        KitField,
    ));
    root
}

fn emit(commands: &mut Commands, root: Entity, v: &VectorField, is_final: bool) {
    commands.trigger(ValueChange {
        source: root,
        value: v.value,
        is_final,
    });
}

/// A component changed: the vector follows (and, linked, the others by the same amount).
pub(super) fn on_part_change(
    ev: On<ValueChange<f32>>,
    parts: Query<&VectorPart>,
    mut vectors: Query<&mut VectorField>,
    mut fields: Query<&mut NumberField>,
    mut commands: Commands,
) {
    let Ok(part) = parts.get(ev.source) else {
        return;
    };
    let Ok(mut v) = vectors.get_mut(part.vector) else {
        return;
    };
    let old = v.value[part.index];
    v.value[part.index] = ev.value;
    if v.linked {
        let delta = ev.value - old;
        if delta != 0.0 {
            for i in 0..v.n {
                if i == part.index {
                    continue;
                }
                let Ok(mut f) = fields.get_mut(v.parts[i]) else {
                    continue;
                };
                let next = f.spec.clamp(v.value[i] + delta);
                f.value = next;
                v.value[i] = next;
            }
        }
    }
    emit(&mut commands, part.vector, &v, ev.is_final);
}

/// The host (or a paste, or a reset) set the vector: the components show it.
pub(super) fn push_to_parts(
    vectors: Query<&VectorField, Changed<VectorField>>,
    mut fields: Query<&mut NumberField>,
) {
    for v in &vectors {
        for i in 0..v.n {
            if let Ok(mut f) = fields.get_mut(v.parts[i]) {
                f.sync(v.value[i]);
            }
        }
    }
}

pub(super) fn on_link_click(
    mut ev: On<PointerClick>,
    links: Query<&VectorLink>,
    mut vectors: Query<&mut VectorField>,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(l) = links.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    if let Ok(mut v) = vectors.get_mut(l.vector) {
        v.linked = !v.linked;
    }
}

pub(super) fn on_link_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    links: Query<&VectorLink>,
    mut vectors: Query<&mut VectorField>,
) {
    let hop = ev.event_target();
    let Ok(l) = links.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed
        || ev.original_event_target() != hop
        || !matches!(ev.input.logical_key, Key::Space | Key::Enter)
    {
        return;
    }
    ev.propagate(false);
    if let Ok(mut v) = vectors.get_mut(l.vector) {
        v.linked = !v.linked;
    }
}

pub(super) fn on_reset(
    ev: On<ResetValue>,
    mut vectors: Query<&mut VectorField>,
    mut commands: Commands,
) {
    let Ok(mut v) = vectors.get_mut(ev.entity) else {
        return;
    };
    if let Some(d) = v.default
        && v.is_modified()
    {
        let n = v.n;
        for i in 0..n {
            v.value[i] = d[i];
        }
        emit(&mut commands, ev.entity, &v, true);
    }
}

/// `(1, 0.5, 0)`.
pub fn format_tuple(v: Vec4, n: usize) -> String {
    let parts: Vec<String> = (0..n)
        .map(|i| {
            let s = format!("{:.6}", v[i]);
            let s = s.trim_end_matches('0').trim_end_matches('.');
            if s.is_empty() || s == "-0" {
                "0".into()
            } else {
                s.to_string()
            }
        })
        .collect();
    format!("({})", parts.join(", "))
}

/// Reads `(1, 0.5, 0)`, `1 0.5 0` or `#ff8800`; the colors are read as linear RGB.
pub fn parse_tuple(text: &str, n: usize) -> Option<(Vec4, bool)> {
    let t = text.trim();
    if t.starts_with('#') {
        let c = crate::widgets::color_picker::parse_hex(t, 1.0)?;
        let a = c.to_f32_array();
        let mut v = Vec4::ZERO;
        for i in 0..n.min(4) {
            v[i] = a[i];
        }
        return Some((v, true));
    }
    let inner = t.trim_start_matches('(').trim_end_matches(')');
    let nums: Vec<f32> = inner
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::parse::<f32>)
        .collect::<Result<_, _>>()
        .ok()?;
    if nums.len() != n {
        return None;
    }
    let mut v = Vec4::ZERO;
    for (i, x) in nums.into_iter().enumerate() {
        v[i] = x;
    }
    Some((v, false))
}

pub(super) fn on_copy(
    ev: On<CopyValue>,
    vectors: Query<&VectorField>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
) {
    if let Ok(v) = vectors.get(ev.entity) {
        clip.copy(&format_tuple(v.value, v.n), system.as_deref_mut());
    }
}

pub(super) fn on_paste(
    ev: On<PasteValue>,
    mut vectors: Query<&mut VectorField>,
    clip: Res<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok(mut v) = vectors.get_mut(ev.entity) else {
        return;
    };
    let Some(text) = clip.paste(system.as_deref_mut()) else {
        return;
    };
    let Some((value, was_color)) = parse_tuple(&text, v.n) else {
        return;
    };
    for i in 0..v.n {
        v.value[i] = value[i];
    }
    emit(&mut commands, ev.entity, &v, true);
    if was_color {
        commands.trigger(super::toast::ShowToast::info(
            "Pasted a color as linear RGB",
            "The hex color was converted to linear values (components 0 to 1)",
        ));
    }
}

pub(super) fn style(
    theme: Res<PrismTheme>,
    vectors: Query<(Entity, &VectorField, Has<Modified>)>,
    links: Query<(&Hovered, &VectorLink, Has<InteractionDisabled>)>,
    mut colors: Query<&mut TextColor>,
    mut backgrounds: Query<&mut BackgroundColor>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    for (root, v, modified) in &vectors {
        if let Ok((hovered, _, _)) = links.get(v.link) {
            let accent = theme.color(Pillar::Materials.accent());
            let ink = if v.linked {
                accent
            } else if hovered.get() {
                theme.color(token::TEXT_SECONDARY)
            } else {
                theme.color(token::TEXT_TERTIARY)
            };
            if let Ok(kids) = children.get(v.link) {
                for k in kids.iter() {
                    if let Ok(mut c) = colors.get_mut(k) {
                        set(&mut c.0, ink);
                    }
                }
            }
            if let Ok(mut bg) = backgrounds.get_mut(v.link) {
                set(
                    &mut bg.0,
                    if hovered.get() {
                        theme.color(token::SURFACE_HIGH)
                    } else {
                        Color::NONE
                    },
                );
            }
        }
        match (v.is_modified(), modified) {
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

/// The node of a vector component: a number field's, with room to shrink.
fn number_node(theme: &PrismTheme) -> Node {
    let m = theme.metrics();
    Node {
        height: Val::Px(m.field),
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        align_items: AlignItems::Center,
        justify_content: JustifyContent::SpaceBetween,
        column_gap: Val::Px(4.0),
        padding: UiRect::axes(Val::Px(9.0), Val::Px(0.0)),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(super::common::FIELD_RADIUS)),
        overflow: Overflow::clip(),
        ..default()
    }
}
