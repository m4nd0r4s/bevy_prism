//! Particles panel (minimal; the full VFX panel of V6 builds on it): lists the registered
//! `ParticleModule` types with their assets and edits the selected asset **live**.
//!
//! The list comes from the type-erased [`ParticleModuleRegistry`] (every
//! `add_particle_module::<M>()`); for the selected asset each field of the schema gets a widget by
//! type, and every edit is a write by name into `Assets<M>` (`ModuleEntry::set`), so the next
//! frame's simulation step bakes it into the params uniform: never a pipeline rebuild.
//!
//! | Field | Widget |
//! |---|---|
//! | `#[param]` `f32` with a range | slider |
//! | `#[param]` `f32` without one, `u32`, `i32` | number input |
//! | `#[param]` `LinearRgba` (and `Vec4` with `ui = "color"`) | [color picker](crate::widgets::color_picker) |
//! | `#[param]` `Vec2/3/4` | [`vec_input`](crate::widgets::vec_input) |
//! | `#[curve]` | [curve editor](crate::widgets::curve_editor) |
//! | `#[gradient]` | [gradient editor](crate::widgets::gradient_editor) |
//!
//! A "sweep" checkbox moves a preview marker along `t` (0 to 1 over two seconds, looping) in every
//! curve and gradient editor, as a particle ages.
//!
//! Values flow through two small steps so the panel never needs the module's type: a read-only
//! system reads the registry and the selected asset into a [`ParticleSnapshot`] resource, and an
//! ordinary system builds and syncs the widgets from it (one frame behind: the snapshot is inserted
//! with a command). The controls carry a [`ParticleField`]
//! (module name, asset, field name). Not shown yet (V6): save-back, the timeline, solo/mute.

use bevy::asset::UntypedAssetId;
use bevy::feathers::controls::NumberInputValue;
use bevy::prelude::*;
use bevy::ui::{Checked, Pressed};
use bevy::ui_widgets::{SliderValue, ValueChange};
use prism_material::fields::{MatType, MatValue};
use prism_particles::fields::{
    FieldInfo, FieldType, FieldValue, ModuleEntry, ParticleModuleRegistry,
};

use super::materials::Part;
use super::{InspectorUi, Panel, clear, fill_list, kv};
use crate::widgets::color_picker::{ColorChange, ColorPicker, spawn_color_picker};
use crate::widgets::controls::{checkbox, number, slider};
use crate::widgets::curve_editor::{CurveChange, CurveEditor, spawn_curve_editor};
use crate::widgets::gradient_editor::{GradientChange, GradientEditor, spawn_gradient_editor};
use crate::widgets::style::{InspectorFonts, TextStyle, column, row, text};
use crate::widgets::vec_input::{VecChange, VecInput, spawn_vec_input};
use crate::widgets::{VirtualTable, VirtualTableData};

/// Seconds the preview marker takes to go from `t = 0` to `t = 1`.
pub const SWEEP_SECONDS: f32 = 2.0;

/// A control of a field of the selected module asset.
#[derive(Component, Clone, Debug)]
pub struct ParticleField {
    /// `ParticleModule::NAME` of the module type.
    pub module: &'static str,
    /// The module asset.
    pub asset: UntypedAssetId,
    /// The field.
    pub name: &'static str,
    /// Which part of the value the control edits.
    pub part: Part,
}

/// One asset in the list.
#[derive(Clone, Debug)]
pub struct ParticleRow {
    /// `ParticleModule::NAME`.
    pub module: &'static str,
    /// The Rust type.
    pub type_path: &'static str,
    /// The asset.
    pub id: UntypedAssetId,
    /// Its path, or `(code) #n`.
    pub label: String,
}

/// What the panel reads each frame (written by a system of the panel).
#[derive(Resource, Default, Debug)]
pub struct ParticleSnapshot {
    /// Every asset of every registered module type.
    pub rows: Vec<ParticleRow>,
    /// The selected asset's fields and their current values.
    pub fields: Vec<(FieldInfo, Option<FieldValue>)>,
    /// The selected module type's registry entry.
    pub entry: Option<ModuleEntry>,
}

/// The sweeping preview marker.
#[derive(Resource, Default, Debug)]
pub struct ParticleSweep {
    /// The marker moves.
    pub on: bool,
}

/// The "sweep the preview marker" checkbox.
#[derive(Component)]
pub struct SweepCheck;

fn short(t: &str) -> &str {
    t.rsplit("::").next().unwrap_or(t)
}

/// Reads the registry and the selected asset into [`ParticleSnapshot`] (the registry's functions
/// take the `World`, so this system only reads it and inserts the snapshot with a command: it is
/// not an exclusive system, which would add a sync point to the other panels' systems).
pub(crate) fn collect(world: &World, mut commands: Commands) {
    let Some(registry) = world.get_resource::<ParticleModuleRegistry>() else {
        commands.insert_resource(ParticleSnapshot::default());
        return;
    };
    let mut rows = Vec::new();
    for entry in registry.entries() {
        let mut ids = entry.assets(world);
        ids.sort_by_key(|i| format!("{i:?}"));
        for (n, id) in ids.into_iter().enumerate() {
            let label = world
                .get_resource::<AssetServer>()
                .and_then(|s| s.get_path(id))
                .map_or_else(|| format!("(code) #{n}"), |p| p.to_string());
            rows.push(ParticleRow {
                module: entry.name,
                type_path: entry.type_path,
                id,
                label,
            });
        }
    }
    let selected = world.resource::<InspectorUi>().particle;
    let row = selected
        .and_then(|id| rows.iter().find(|r| r.id == id))
        .or(rows.first());
    let (entry, fields) = match row {
        Some(r) => {
            let entry = registry.find(r.module).cloned();
            let fields = entry
                .iter()
                .flat_map(|e| {
                    e.fields
                        .iter()
                        .map(|f| (f.clone(), e.get(world, r.id, f.name)))
                })
                .collect();
            (entry, fields)
        }
        None => (None, Vec::new()),
    };
    commands.insert_resource(ParticleSnapshot {
        rows,
        fields,
        entry,
    });
}

/// Row `row` of the list activated: selects that asset.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let id = world
        .get_resource::<ParticleSnapshot>()
        .and_then(|s| s.rows.get(row as usize))
        .map(|r| r.id);
    if let Some(id) = id {
        world.write_message(super::InspectorUiCommand::SelectParticle(id));
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    snapshot: Res<ParticleSnapshot>,
    fonts: Res<InspectorFonts>,
    sweep: Res<ParticleSweep>,
    time: Res<Time<Real>>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut built: Local<Option<(Option<UntypedAssetId>, Vec<&'static str>)>>,
    sliders: Query<(Entity, &ParticleField, &SliderValue, Has<Pressed>)>,
    numbers: Query<(Entity, &ParticleField, &NumberInputValue)>,
    mut pickers: Query<(Entity, &ParticleField, &mut ColorPicker)>,
    mut curves: Query<(&ParticleField, &mut CurveEditor)>,
    mut gradients: Query<(&ParticleField, &mut GradientEditor)>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Particles), ui.details(Panel::Particles))
    else {
        return;
    };
    let rows = snapshot
        .rows
        .iter()
        .map(|r| {
            vec![
                r.module.to_string(),
                short(r.type_path).to_string(),
                r.label.clone(),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    // Only write when it changes: a `ResMut` write marks `InspectorUi` changed, and other panels
    // rebuild themselves on that.
    let valid = ui
        .particle
        .is_some_and(|id| snapshot.rows.iter().any(|r| r.id == id));
    let first = snapshot.rows.first().map(|r| r.id);
    if !valid && ui.particle != first {
        ui.particle = first;
    }
    let row = ui
        .particle
        .and_then(|id| snapshot.rows.iter().find(|r| r.id == id));
    let names: Vec<&'static str> = snapshot.fields.iter().map(|(f, _)| f.name).collect();
    let key = (row.map(|r| r.id), names);
    if built.as_ref() != Some(&key) {
        clear(&mut commands, &children, detail);
        match (row, &snapshot.entry) {
            (Some(row), Some(entry)) => {
                build_detail(&mut commands, &fonts, detail, row, entry, &snapshot.fields);
            }
            _ => {
                commands.spawn((
                    text(
                        &fonts,
                        "No particle modules: register one with `add_particle_module::<M>()` \
                         (or `add_vfx_module`) and add an asset.",
                        TextStyle::Dim,
                    ),
                    ChildOf(detail),
                ));
            }
        }
        *built = Some(key);
        return;
    }
    let Some(row) = row else { return };

    // Model values -> controls, without fighting a drag in progress.
    for (info, value) in &snapshot.fields {
        let Some(value) = value else { continue };
        for (e, w, s, pressed) in &sliders {
            if w.name == info.name
                && w.asset == row.id
                && !pressed
                && let FieldValue::Param(MatValue::F32(v)) = value
                && (s.0 - v).abs() > 1e-6
            {
                commands.entity(e).insert(SliderValue(*v));
            }
        }
        for (e, w, n) in &numbers {
            if w.name != info.name || w.asset != row.id {
                continue;
            }
            if let (FieldValue::Param(v), NumberInputValue::F32(shown)) = (value, n)
                && let Some(v) = as_f32(v)
                && (shown - round3(v)).abs() > 1e-6
            {
                commands.entity(e).insert(NumberInputValue::F32(round3(v)));
            }
        }
        for (e, w, mut p) in &mut pickers {
            if w.name == info.name
                && w.asset == row.id
                && let FieldValue::Param(v) = value
                && let Some(c) = color_of(v)
            {
                p.sync(&mut commands, e, c);
            }
        }
        for (w, mut ed) in &mut curves {
            if w.name == info.name
                && w.asset == row.id
                && let FieldValue::Curve(c) = value
                && ed.is_stale(c)
            {
                ed.sync(c);
            }
        }
        for (w, mut ed) in &mut gradients {
            if w.name == info.name
                && w.asset == row.id
                && let FieldValue::Gradient(g) = value
                && ed.is_stale(g)
            {
                ed.sync(g);
            }
        }
    }
    // The preview marker.
    let t = sweep
        .on
        .then(|| (time.elapsed_secs() / SWEEP_SECONDS).fract());
    let quantized = t.map(|t| (t * 200.0).round() / 200.0);
    for (_, mut ed) in &mut curves {
        if ed.preview != quantized {
            ed.preview = quantized;
        }
    }
    for (_, mut ed) in &mut gradients {
        if ed.preview != quantized {
            ed.preview = quantized;
        }
    }
}

fn round3(v: f32) -> f32 {
    (v * 1e3).round() / 1e3
}

fn as_f32(v: &MatValue) -> Option<f32> {
    match v {
        MatValue::F32(x) => Some(*x),
        MatValue::U32(x) => Some(*x as f32),
        MatValue::I32(x) => Some(*x as f32),
        _ => None,
    }
}

fn color_of(v: &MatValue) -> Option<LinearRgba> {
    match v {
        MatValue::Color(c) => Some(*c),
        MatValue::Vec4(v) => Some(LinearRgba::from_vec4(*v)),
        _ => None,
    }
}

fn build_detail(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    row: &ParticleRow,
    entry: &ModuleEntry,
    fields: &[(FieldInfo, Option<FieldValue>)],
) {
    let head = commands.spawn((row_node(8.0), ChildOf(parent))).id();
    commands.spawn((
        text(fonts, row.module.to_string(), TextStyle::Header),
        ChildOf(head),
    ));
    commands.spawn((
        text(fonts, row.label.clone(), TextStyle::MonoDim),
        ChildOf(head),
    ));
    kv(commands, fonts, parent, "type", row.type_path);
    kv(commands, fonts, parent, "shader", entry.info.shader);
    kv(
        commands,
        fonts,
        parent,
        "capacity",
        entry.info.capacity.to_string(),
    );
    let sweep = commands.spawn((row_node(8.0), ChildOf(parent))).id();
    checkbox(
        commands,
        sweep,
        "sweep the preview marker (t = life fraction)",
        false,
    )
    .insert(SweepCheck)
    .observe(on_sweep);
    commands.spawn((
        Node {
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        text(fonts, "fields", TextStyle::Normal),
        ChildOf(parent),
    ));
    for (info, value) in fields {
        field(commands, fonts, parent, row, info, value.as_ref());
    }
}

fn row_node(gap: f32) -> Node {
    Node {
        width: Val::Percent(100.0),
        ..row(gap)
    }
}

fn on_sweep(ev: On<ValueChange<bool>>, mut sweep: ResMut<ParticleSweep>, mut commands: Commands) {
    sweep.on = ev.value;
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
}

fn field(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    row: &ParticleRow,
    info: &FieldInfo,
    value: Option<&FieldValue>,
) {
    let w = |part| ParticleField {
        module: row.module,
        asset: row.id,
        name: info.name,
        part,
    };
    let wide = matches!(info.ty, FieldType::Curve | FieldType::Gradient);
    let line = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..if wide { column(2.0) } else { row_node(6.0) }
            },
            ChildOf(parent),
        ))
        .id();
    let label = commands
        .spawn((
            Node {
                width: if wide { Val::Auto } else { Val::Px(120.0) },
                ..if wide { row_node(8.0) } else { column(0.0) }
            },
            ChildOf(line),
        ))
        .id();
    commands.spawn((
        text(fonts, info.name.to_string(), TextStyle::Normal),
        ChildOf(label),
    ));
    commands.spawn((
        text(fonts, info.ty.describe().to_string(), TextStyle::MonoDim),
        ChildOf(label),
    ));
    let host = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                ..column(2.0)
            },
            ChildOf(line),
        ))
        .id();
    match (&info.ty, value) {
        (FieldType::Curve, Some(FieldValue::Curve(c))) => {
            let ids = spawn_curve_editor(commands, fonts, host, c.clone());
            commands
                .entity(ids.root)
                .insert(w(Part::Whole))
                .observe(on_curve);
        }
        (FieldType::Gradient, Some(FieldValue::Gradient(g))) => {
            let ids = spawn_gradient_editor(commands, fonts, host, g.clone());
            commands
                .entity(ids.root)
                .insert(w(Part::Whole))
                .observe(on_gradient);
        }
        (FieldType::Param(MatType::F32), Some(FieldValue::Param(MatValue::F32(v)))) => {
            match info.range {
                Some((a, b)) if info.ui != Some("drag") => {
                    slider(commands, host, a as f32, b as f32, *v)
                        .insert(w(Part::Whole))
                        .observe(on_slider);
                }
                _ => {
                    number(commands, host, *v)
                        .insert(w(Part::Whole))
                        .observe(on_number);
                }
            }
        }
        (FieldType::Param(MatType::U32 | MatType::I32), Some(FieldValue::Param(v))) => {
            number(commands, host, as_f32(v).unwrap_or(0.0))
                .insert(w(Part::Whole))
                .observe(on_number);
        }
        (FieldType::Param(ty @ (MatType::Color | MatType::Vec4)), Some(FieldValue::Param(v)))
            if *ty == MatType::Color || info.ui == Some("color") =>
        {
            let c = color_of(v).unwrap_or(LinearRgba::BLACK);
            let ids = spawn_color_picker(commands, fonts, host, c);
            commands
                .entity(ids.root)
                .insert(w(Part::Whole))
                .observe(on_color);
            for (i, e) in ids.channels.into_iter().enumerate() {
                commands.entity(e).insert(w(Part::Channel(i)));
            }
        }
        (
            FieldType::Param(MatType::Vec2 | MatType::Vec3 | MatType::Vec4),
            Some(FieldValue::Param(v)),
        ) => {
            let (vec, n) = match v {
                MatValue::Vec2(x) => (x.extend(0.0).extend(0.0), 2),
                MatValue::Vec3(x) => (x.extend(0.0), 3),
                MatValue::Vec4(x) => (*x, 4),
                _ => (Vec4::ZERO, 0),
            };
            if n > 0 {
                let e = spawn_vec_input(commands, host, vec, n);
                commands.entity(e).insert(w(Part::Whole)).observe(on_vec);
            }
        }
        (_, v) => {
            commands.spawn((
                text(fonts, format!("{v:?}"), TextStyle::Mono),
                ChildOf(host),
            ));
        }
    }
}

/// Writes `value` into the field by name (the registry erases the module type).
fn write(commands: &mut Commands, w: &ParticleField, value: FieldValue) {
    let (module, asset, name) = (w.module, w.asset, w.name);
    commands.queue(move |world: &mut World| {
        let Some(entry) = world
            .get_resource::<ParticleModuleRegistry>()
            .and_then(|r| r.find(module))
            .cloned()
        else {
            return;
        };
        if let Err(e) = entry.set(world, asset, name, &value) {
            warn!("Particles panel: {module}.{name}: {e}");
        }
    });
}

fn on_slider(ev: On<ValueChange<f32>>, fields: Query<&ParticleField>, mut commands: Commands) {
    let Ok(w) = fields.get(ev.source) else { return };
    commands.entity(ev.source).insert(SliderValue(ev.value));
    write(&mut commands, w, FieldValue::param(ev.value));
}

fn on_number(
    ev: On<ValueChange<f32>>,
    fields: Query<&ParticleField>,
    snapshot: Res<ParticleSnapshot>,
    mut commands: Commands,
) {
    let Ok(w) = fields.get(ev.source) else { return };
    let ty = snapshot
        .fields
        .iter()
        .find(|(f, _)| f.name == w.name)
        .map(|(f, _)| f.ty.clone());
    let value = match ty {
        Some(FieldType::Param(MatType::U32)) => MatValue::U32(ev.value.max(0.0).round() as u32),
        Some(FieldType::Param(MatType::I32)) => MatValue::I32(ev.value.round() as i32),
        _ => MatValue::F32(ev.value),
    };
    write(&mut commands, w, FieldValue::Param(value));
}

fn on_color(
    ev: On<ColorChange>,
    fields: Query<&ParticleField>,
    snapshot: Res<ParticleSnapshot>,
    mut commands: Commands,
) {
    let Ok(w) = fields.get(ev.entity) else { return };
    let is_vec4 = snapshot
        .fields
        .iter()
        .any(|(f, _)| f.name == w.name && f.ty == FieldType::Param(MatType::Vec4));
    let value = if is_vec4 {
        MatValue::Vec4(ev.value.to_vec4())
    } else {
        MatValue::Color(ev.value)
    };
    write(&mut commands, w, FieldValue::Param(value));
}

fn on_vec(ev: On<VecChange>, fields: Query<(&ParticleField, &VecInput)>, mut commands: Commands) {
    let Ok((w, vi)) = fields.get(ev.entity) else {
        return;
    };
    let v = ev.value;
    let value = match vi.n {
        2 => MatValue::Vec2(v.truncate().truncate()),
        3 => MatValue::Vec3(v.truncate()),
        _ => MatValue::Vec4(v),
    };
    write(&mut commands, w, FieldValue::Param(value));
}

fn on_curve(ev: On<CurveChange>, fields: Query<&ParticleField>, mut commands: Commands) {
    if let Ok(w) = fields.get(ev.entity) {
        write(&mut commands, w, FieldValue::Curve(ev.curve.clone()));
    }
}

fn on_gradient(ev: On<GradientChange>, fields: Query<&ParticleField>, mut commands: Commands) {
    if let Ok(w) = fields.get(ev.entity) {
        write(&mut commands, w, FieldValue::Gradient(ev.gradient.clone()));
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ParticleSnapshot>()
        .init_resource::<ParticleSweep>();
}
