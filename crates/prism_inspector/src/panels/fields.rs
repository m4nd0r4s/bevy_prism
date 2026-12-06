//! What the Materials and Particles panels share on the Details control set (§5.1): a field of
//! a schema becomes a [`FieldRow`] (a label, the doc, a control, where the value comes from), the
//! row becomes a [`RowSpec`] the [`DetailsPanel`](crate::widgets::kit::DetailsPanel) builds when
//! its category is open, and the model's values are **pushed into the live rows** ([`FieldSync`],
//! [`RowSync`]) without rebuilding anything, so a drag is never interrupted by the model coming
//! back with the value it just sent.
//!
//! A control is spawned by the kit (`NumberField`, `VectorField`, `ColorField`, `EnumField`,
//! `ToggleField`, `AssetField`); the panel tags it with its own component (`ParamWidget`,
//! `ParticleField`) through a [`Tag`], and one global observer per message answers it: the panels
//! send the same `ValueChange` and `ColorChange` they always did.

use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use prism_inspector_core::ValueSource as ModelSource;
use prism_material::fields::{MatType, MatValue};

use crate::theme::{Pillar, PrismTheme, token};
use crate::widgets::kit::details::{RowBuilder, RowKey, RowSpec};
use crate::widgets::kit::row::PropertyRow;
use crate::widgets::kit::{
    ColorField, EnumField, EnumSpec, NumberField, NumberSpec, ToggleField, ValueSource,
    VectorField, spawn_asset_field, spawn_color_field, spawn_enum_field, spawn_number_field,
    spawn_toggle_field, spawn_vector_field,
};

/// Marks a control with the panel's own component: `(commands, the control's root)`.
pub type Tag = Arc<dyn Fn(&mut Commands, Entity) + Send + Sync + 'static>;

/// What a row's value control is.
#[derive(Clone)]
pub enum Ctl {
    /// A number (an `f32`, a `u32`, an `i32`).
    Number {
        /// Range, step, unit, default.
        spec: NumberSpec,
        /// The value.
        value: f32,
    },
    /// Two to four numbers.
    Vector {
        /// How many components.
        n: usize,
        /// The spec of each component.
        spec: NumberSpec,
        /// The value.
        value: Vec4,
        /// What reset restores.
        default: Option<Vec4>,
    },
    /// A color (linear).
    Color {
        /// The value.
        value: LinearRgba,
        /// What reset restores.
        default: Option<LinearRgba>,
    },
    /// One of a few options.
    Choice {
        /// The options.
        spec: EnumSpec,
        /// The selected one.
        selected: usize,
    },
    /// A switch.
    Toggle {
        /// The value.
        value: bool,
        /// What reset restores.
        default: Option<bool>,
    },
    /// A texture: its path, and a Reveal button (read-only until the asset browser of U10).
    Asset {
        /// The path, or `(no texture)`.
        path: String,
    },
    /// Anything else: the closure spawns the control (an editor).
    Custom(Arc<dyn Fn(&mut Commands, Entity, &str) + Send + Sync + 'static>),
}

/// A field of a schema, as the panels describe it to the Details panel.
#[derive(Clone)]
pub struct FieldRow {
    /// A stable id (`roughness`, `blend.cutoff`).
    pub id: String,
    /// The label.
    pub label: String,
    /// The field's doc comment: the tooltip.
    pub doc: Option<String>,
    /// The value differs from its default.
    pub modified: bool,
    /// Where the value comes from.
    pub source: Option<ValueSource>,
    /// Why the row is disabled.
    pub disabled: Option<String>,
    /// The control takes a line of its own (an editor).
    pub wide: bool,
    /// The control.
    pub ctl: Ctl,
}

impl FieldRow {
    /// The row the Details panel builds. `tag` marks each control the row spawns.
    pub fn spec(self, theme: &PrismTheme, tag: Tag) -> RowSpec {
        let theme = theme.clone();
        let ctl = self.ctl.clone();
        let build: RowBuilder = Arc::new(move |commands: &mut Commands, slot: Entity, id: &str| {
            let e = match &ctl {
                Ctl::Number { spec, value } => {
                    spawn_number_field(commands, &theme, slot, id.to_string(), spec.clone(), *value)
                }
                Ctl::Vector {
                    n,
                    spec,
                    value,
                    default,
                } => spawn_vector_field(
                    commands,
                    &theme,
                    slot,
                    id.to_string(),
                    *n,
                    spec.clone(),
                    *value,
                    *default,
                    false,
                ),
                Ctl::Color { value, default } => {
                    spawn_color_field(commands, &theme, slot, id.to_string(), *value, *default)
                }
                Ctl::Choice { spec, selected } => spawn_enum_field(
                    commands,
                    &theme,
                    slot,
                    id.to_string(),
                    spec.clone(),
                    *selected,
                ),
                Ctl::Toggle { value, default } => spawn_toggle_field(
                    commands,
                    &theme,
                    slot,
                    id.to_string(),
                    *value,
                    *default,
                    Pillar::Materials,
                ),
                Ctl::Asset { path } => spawn_asset_field(
                    commands,
                    &theme,
                    slot,
                    id.to_string(),
                    path,
                    (
                        theme.color(token::SURFACE_FLOAT),
                        theme.color(token::SURFACE_HIGH),
                    ),
                ),
                Ctl::Custom(f) => {
                    // The closure spawns under the slot and tags what it spawns itself.
                    f(commands, slot, id);
                    return;
                }
            };
            tag(commands, e);
        });
        RowSpec {
            id: self.id,
            label: self.label,
            doc: self.doc.filter(|d| !d.is_empty()),
            modified: self.modified,
            source: self.source,
            disabled: self.disabled,
            wide: self.wide,
            build,
        }
    }
}

/// The number field a numeric schema field gets: the range draws the fill bar (and is a limit
/// unless `soft`), the step is one percent of it, the default is what reset restores.
pub fn number_spec(
    ty: &MatType,
    range: Option<(f64, f64)>,
    soft: bool,
    default: Option<f32>,
    pillar: Pillar,
) -> NumberSpec {
    let mut s = NumberSpec::new().pillar(pillar);
    if matches!(ty, MatType::U32 | MatType::I32) {
        s = s.integer();
        if *ty == MatType::U32 {
            s.min = Some(0.0);
        }
    }
    if let Some((a, b)) = range
        && b > a
    {
        let (a, b) = (a as f32, b as f32);
        s = if soft { s.soft(a, b) } else { s.bounded(a, b) };
        if !s.integer {
            s = s.step((b - a) / 100.0);
        }
    }
    if let Some(d) = default {
        s = s.default_value(d);
    }
    s
}

/// A `vec2` to `vec4` value as a `Vec4` (the unused components are 0) and its size.
pub fn vec_of(v: &MatValue) -> Option<(Vec4, usize)> {
    match v {
        MatValue::Vec2(x) => Some((x.extend(0.0).extend(0.0), 2)),
        MatValue::Vec3(x) => Some((x.extend(0.0), 3)),
        MatValue::Vec4(x) => Some((*x, 4)),
        _ => None,
    }
}

/// A linear color from a `LinearRgba` or a `vec4` value.
pub fn color_of(v: &MatValue) -> Option<LinearRgba> {
    match v {
        MatValue::Color(c) => Some(*c),
        MatValue::Vec4(v) => Some(LinearRgba::from_vec4(*v)),
        _ => None,
    }
}

/// A number from an `f32`, `u32` or `i32` value.
pub fn number_of(v: &MatValue) -> Option<f32> {
    match v {
        MatValue::F32(x) => Some(*x),
        MatValue::U32(x) => Some(*x as f32),
        MatValue::I32(x) => Some(*x as f32),
        _ => None,
    }
}

/// The dot of a value: where the model says it comes from, with an edited inherited value
/// turning amber (§6.4: `inherited` blue-violet, `overridden` amber).
pub fn source_of(source: &ModelSource, modified: bool) -> ValueSource {
    match (source, modified) {
        (ModelSource::Inherited(_), true) => ValueSource::Overridden,
        (ModelSource::Inherited(_), false) => ValueSource::Inherited,
        (ModelSource::File, _) => ValueSource::File,
        (ModelSource::Code, _) => ValueSource::Code,
        (ModelSource::Default, _) => ValueSource::Default,
    }
}

/// A value to push into a control.
#[derive(Clone, Debug, PartialEq)]
pub enum Pushed {
    /// A `NumberField`.
    Number(f32),
    /// A `VectorField`.
    Vector(Vec4),
    /// A `ColorField`.
    Color(LinearRgba),
    /// An `EnumField`.
    Choice(usize),
    /// A `ToggleField`.
    Toggle(bool),
}

/// Pushes model values into live controls. Each kit field's `sync` leaves a control alone while it
/// is being scrubbed or typed into; the change flag is raised only when the value moved.
#[derive(SystemParam)]
pub struct FieldSync<'w, 's> {
    numbers: Query<'w, 's, &'static mut NumberField>,
    vectors: Query<'w, 's, &'static mut VectorField>,
    colors: Query<'w, 's, &'static mut ColorField>,
    enums: Query<'w, 's, &'static mut EnumField>,
    toggles: Query<'w, 's, &'static mut ToggleField>,
}

impl FieldSync<'_, '_> {
    /// Shows `v` in the control `e`, if it is one of the kinds `v` names.
    pub fn push(&mut self, e: Entity, v: &Pushed) {
        macro_rules! go {
            ($q:expr, $x:expr) => {
                if let Ok(mut f) = $q.get_mut(e) {
                    if f.bypass_change_detection().sync($x) {
                        f.set_changed();
                    }
                }
            };
        }
        match v {
            Pushed::Number(x) => go!(self.numbers, *x),
            Pushed::Vector(x) => go!(self.vectors, *x),
            Pushed::Color(x) => go!(self.colors, *x),
            Pushed::Choice(x) => go!(self.enums, *x),
            Pushed::Toggle(x) => go!(self.toggles, *x),
        }
    }
}

/// Pushes what the model knows about a row (modified, source, disabled) into the live rows.
#[derive(SystemParam)]
pub struct RowSync<'w, 's> {
    rows: Query<'w, 's, (Entity, &'static RowKey, &'static mut PropertyRow)>,
    commands: Commands<'w, 's>,
}

/// What the model says about one row.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct RowState {
    /// The value differs from its default.
    pub modified: bool,
    /// Where it comes from.
    pub source: Option<ValueSource>,
    /// Why the row is disabled.
    pub disabled: Option<String>,
    /// What the field holds in its file (text for the tooltip, empty when it has none), `None`
    /// without a file: the field menu's *Reset to file value* needs it.
    pub file: Option<String>,
}

impl RowSync<'_, '_> {
    /// Updates every live row with the state of its key (a favorite is shown twice); a row the
    /// map does not know keeps what it has.
    pub fn apply(&mut self, states: &std::collections::HashMap<String, RowState>) {
        for (e, k, mut row) in &mut self.rows {
            let Some(s) = states.get(&k.0) else { continue };
            if row.file != s.file {
                crate::widgets::kit::row::set_file(&mut self.commands, e, &mut row, s.file.clone());
            }
            let differs = row.modified != Some(s.modified)
                || row.source != s.source
                || row.disabled != s.disabled;
            if differs {
                row.modified = Some(s.modified);
                row.source = s.source;
                row.disabled.clone_from(&s.disabled);
            }
        }
    }
}
