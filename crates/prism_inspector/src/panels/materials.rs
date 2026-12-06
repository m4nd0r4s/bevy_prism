//! Materials panel: the list (typed and dynamic, with path and `*` = unsaved) and, for the
//! selected one, the params with a widget by type (`f32` with a range → slider; color → a color
//! picker ([`crate::widgets::color_picker`]); `vecN` → `vec_input`; `bool` → checkbox; enum and
//! `blend` → drop-down, with a cutoff slider for `Masked`), the source of each value (file, inherited, default, code) with "inherit"
//! to go back to the inherited value, the textures, the pipelines and **Save** (the `.mat.ron`
//! save-back; for a material created in code, "Save as…" opens a path dialog,
//! [`save_as`]).

use bevy::asset::UntypedAssetId;
use bevy::feathers::controls::OptionIndex;
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui::widget::ViewportNode;
use bevy::ui::{Checked, Pressed};
use bevy::ui_widgets::{Activate, SliderValue, ValueChange};
use prism_inspector_core::{
    InspectorCommand, InspectorModel, MaterialEntry, MaterialPreview, ParamInfo, PipelineStatus,
    PreviewStatus, UiHint, ValueSource,
};
use prism_material::Blend;
use prism_material::fields::{MatType, MatValue};

use super::{InspectorUi, Panel, clear, fill_list, kv, save_as};
use crate::widgets::color_picker::{ColorChange, ColorPicker, ColorPopups, spawn_color_picker};
use crate::widgets::controls::{button, checkbox, number, select, selected_index, slider};
use crate::widgets::style::{InspectorFonts, TextStyle, border, column, row, text};
use crate::widgets::vec_input::{VecChange, spawn_vec_input};
use crate::widgets::{VirtualTable, VirtualTableData};

/// A control for a field of the selected material.
#[derive(Component, Clone, Debug)]
pub struct ParamWidget {
    /// The material.
    pub material: UntypedAssetId,
    /// The field.
    pub name: String,
    /// Which part of the value the control edits.
    pub part: Part,
}

/// Which part of the value a control edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The whole value (`f32`, `bool`, `vecN`, a color).
    Whole,
    /// One linear channel of a color (0 = R): the number inputs of the color picker's linear row.
    Channel(usize),
    /// The kind of a `Blend` (the drop-down; the options are [`BLEND_NAMES`]).
    BlendKind,
    /// The cutoff of a `Blend::Masked`.
    BlendCutoff,
}

/// The `Blend` kinds, in the order of the drop-down.
pub const BLEND_NAMES: [&str; 7] = [
    "Opaque",
    "Masked",
    "AlphaBlend",
    "Premultiplied",
    "Additive",
    "Multiply",
    "AlphaToCoverage",
];

/// Cutoff a `Masked` blend gets when picked in the drop-down.
pub const DEFAULT_CUTOFF: f32 = 0.5;

/// Index in [`BLEND_NAMES`].
pub fn blend_index(b: Blend) -> usize {
    match b {
        Blend::Opaque => 0,
        Blend::Masked(_) => 1,
        Blend::AlphaBlend => 2,
        Blend::Premultiplied => 3,
        Blend::Additive => 4,
        Blend::Multiply => 5,
        Blend::AlphaToCoverage => 6,
    }
}

/// The `Blend` of drop-down option `i` (`Masked` keeps `cutoff`).
pub fn blend_from_index(i: usize, cutoff: f32) -> Option<Blend> {
    Some(match i {
        0 => Blend::Opaque,
        1 => Blend::Masked(cutoff),
        2 => Blend::AlphaBlend,
        3 => Blend::Premultiplied,
        4 => Blend::Additive,
        5 => Blend::Multiply,
        6 => Blend::AlphaToCoverage,
        _ => return None,
    })
}

/// The drop-down of an enum or blend field: the option names, in order.
#[derive(Component, Clone, Debug)]
pub struct ParamSelect {
    /// Option names.
    pub options: Vec<String>,
}

/// The Save (or "Save as") button of the selected material.
#[derive(Component, Clone, Debug)]
pub struct SaveButton {
    /// The material.
    pub material: UntypedAssetId,
    /// `Some(default_path)` = "Save as": the button opens the path dialog
    /// ([`save_as`]) with this default.
    pub save_as: Option<String>,
}

/// The text with the result of the last command (save, error).
#[derive(Component)]
pub struct OutcomeText;

fn source_tag(s: &ValueSource) -> String {
    match s {
        ValueSource::File => "file".into(),
        ValueSource::Inherited(p) => format!("inherited from {p}"),
        ValueSource::Default => "default".into(),
        ValueSource::Code => "code".into(),
    }
}

fn file_of(m: &MaterialEntry) -> String {
    let star = if m.unsaved { "* " } else { "" };
    match &m.path {
        Some(p) => format!("{star}{p}"),
        None => format!("{star}(code)"),
    }
}

fn short_type(t: &str) -> &str {
    t.rsplit("::").next().unwrap_or(t)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    fonts: Res<InspectorFonts>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut built: Local<Option<(UntypedAssetId, Vec<String>, Option<String>)>>,
    mut epoch: Local<u32>,
    widgets: Query<(Entity, &ParamWidget, Option<&SliderValue>, Has<Pressed>)>,
    mut pickers: Query<(Entity, &ParamWidget, &mut ColorPicker)>,
    popups: ColorPopups,
    mut outcome: Query<&mut Text, With<OutcomeText>>,
    state: Res<prism_inspector_core::InspectorState>,
    preview: Res<MaterialPreview>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Materials), ui.details(Panel::Materials))
    else {
        return;
    };
    // The page was built again (the density changed, the inspector was reopened): what this
    // system built is gone.
    if ui.rebuilt(Panel::Materials, &mut epoch) {
        *built = None;
    }
    let rows = model
        .materials
        .iter()
        .map(|m| {
            vec![
                m.name.clone(),
                short_type(m.type_name).to_string(),
                file_of(m),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    if ui.material.is_none() {
        ui.material = model.materials.first().map(|m| m.id);
    }
    let Some(m) = ui
        .material
        .and_then(|id| model.materials.iter().find(|m| m.id == id))
    else {
        return;
    };
    let names: Vec<String> = m
        .params
        .iter()
        .chain(&m.textures)
        .chain(&m.variants)
        .map(|p| {
            // Drop-downs and the blend cutoff are rebuilt when the value changes (a drop-down
            // has no "set selected" path, and a `Masked` blend adds a cutoff slider).
            let choice = match &p.value {
                MatValue::Enum(n) => format!(" [{n}]"),
                MatValue::Blend(b) => format!(" [{}]", blend_index(*b)),
                _ => String::new(),
            };
            format!("{}={}{choice}", p.name, source_tag(&p.source))
        })
        .collect();
    // The preview node needs the preview camera; the detail is rebuilt when it appears, or when
    // the preview becomes (un)supported for this material.
    let preview_key = match (
        preview.material == Some(m.id),
        &preview.status,
        preview.camera(),
    ) {
        (true, PreviewStatus::Showing, Some(c)) => format!("preview:{c}"),
        (true, PreviewStatus::Unsupported(w), _) => format!("preview:{w}"),
        _ => "preview:none".to_string(),
    };
    let mut names = names;
    names.push(preview_key);
    let key = (m.id, names, m.path.as_ref().map(ToString::to_string));
    // A rebuild would close an open color popup (the first edit changes a field's source tag),
    // so it waits for the popup to close.
    let popup_pending = built.as_ref().is_some_and(|b| b.0 == m.id) && popups.is_open();
    if built.as_ref() != Some(&key) && !popup_pending {
        clear(&mut commands, &children, detail);
        build_detail(&mut commands, &fonts, detail, m, &preview);
        *built = Some(key);
        return;
    }
    // Model values → controls (without fighting a drag in progress).
    for (e, w, slider, pressed) in &widgets {
        if w.material != m.id || pressed {
            continue;
        }
        let Some(p) = m.field(&w.name) else { continue };
        if let Some(s) = slider {
            let v = match (&p.value, w.part) {
                (MatValue::F32(v), Part::Whole) => *v,
                (MatValue::Blend(Blend::Masked(c)), Part::BlendCutoff) => *c,
                _ => continue,
            };
            if (s.0 - v).abs() > 1e-6 {
                commands.entity(e).insert(SliderValue(v));
            }
        }
    }
    for (e, w, mut picker) in &mut pickers {
        if w.material == m.id
            && let Some(c) = m.field(&w.name).and_then(|p| color_of(&p.value))
        {
            picker.sync(&mut commands, e, c);
        }
    }
    if let Some(o) = state.last_outcome()
        && let Ok(mut t) = outcome.single_mut()
    {
        let s = format!("{} {}", if o.ok { "ok:" } else { "error:" }, o.message);
        if t.0 != s {
            t.0 = s;
        }
    }
}

/// Side (logical px) of the preview.
pub const PREVIEW_PX: f32 = 180.0;

/// The preview of `m`: the preview camera's image in a `ViewportNode`, or why there is none.
fn build_preview(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    m: &MaterialEntry,
    preview: &MaterialPreview,
) {
    if preview.material != Some(m.id) {
        return;
    }
    match (&preview.status, preview.camera()) {
        (PreviewStatus::Showing, Some(camera)) => {
            commands.spawn((
                Node {
                    width: Val::Px(PREVIEW_PX),
                    height: Val::Px(PREVIEW_PX),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                ViewportNode::new(camera),
                border(tokens::FOCUS_RING),
                PreviewNode,
                Name::new("prism_inspector: material preview"),
                ChildOf(parent),
            ));
        }
        (PreviewStatus::Unsupported(why), _) => {
            commands.spawn((text(fonts, why.clone(), TextStyle::Dim), ChildOf(parent)));
        }
        _ => {}
    }
}

/// The `ViewportNode` that shows the material preview.
#[derive(Component)]
pub struct PreviewNode;

/// Keeps the preview on the material selected in the Materials panel, and hides it (the camera
/// goes inactive, so it costs nothing) when the panel or the inspector is not visible.
pub(crate) fn preview_sync(
    ui: Res<InspectorUi>,
    model: Res<InspectorModel>,
    previews: Res<prism_inspector_core::graph::GraphPreviews>,
    mut sent: Local<Option<Option<UntypedAssetId>>>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let want = match (ui.open, ui.panel) {
        (true, Panel::Materials) => ui
            .material
            // Only a material the model lists (the selection can outlive the asset).
            .filter(|id| model.materials.iter().any(|m| m.id == *id)),
        // The Nodes tab shares the scene: the graph's material, or the node being previewed
        // (a preview material is not in the model, and does not need to be).
        (true, Panel::Nodes) => previews.sphere_target(),
        _ => None,
    };
    if *sent != Some(want) {
        *sent = Some(want);
        out.write(InspectorCommand::PreviewMaterial(want));
    }
}

fn build_detail(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    m: &MaterialEntry,
    preview: &MaterialPreview,
) {
    let head = commands.spawn((row(8.0), ChildOf(parent))).id();
    commands.spawn((
        text(fonts, m.name.clone(), TextStyle::Header),
        ChildOf(head),
    ));
    commands.spawn((text(fonts, file_of(m), TextStyle::MonoDim), ChildOf(head)));
    kv(commands, fonts, parent, "type", m.type_name);
    kv(commands, fonts, parent, "shader", m.shader.clone());
    if let Some(model) = m.model {
        kv(commands, fonts, parent, "model", model.name());
    }
    if m.kind.is_2d() {
        kv(commands, fonts, parent, "draws as", m.kind.label());
    }
    build_preview(commands, fonts, parent, m, preview);
    // Save / Save as (`StandardMaterial` has no `.mat.ron`).
    // Line wrap: with the result of the last save next to it, the "Save as <path>" button
    // shrank and its text spilled over the neighboring rows.
    let actions = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(4.0),
                ..row(8.0)
            },
            ChildOf(parent),
        ))
        .id();
    if m.type_name == "StandardMaterial" {
        commands.spawn((
            text(fonts, "Bevy material: editable, no save", TextStyle::Dim),
            ChildOf(actions),
        ));
        commands.spawn((
            text(fonts, "", TextStyle::MonoDim),
            OutcomeText,
            ChildOf(actions),
        ));
    }
    if m.type_name != "StandardMaterial" {
        // A material from a shader graph has its defaults in the `.pgraph` (the Nodes tab edits
        // and saves that): the button saves an instance of it, a `.mat.ron` with `graph:`.
        let from_graph = m
            .path
            .as_ref()
            .is_some_and(|p| p.path().extension().is_some_and(|e| e == "pgraph"));
        let save_as = (m.path.is_none() || from_graph)
            .then(|| format!("materials/{}_inspector.mat.ron", m.name));
        let label = match &save_as {
            // The path is only a default: the dialog lets the user edit it.
            Some(_) if from_graph => "Save as instance…".to_string(),
            Some(_) => "Save as…".to_string(),
            None => "Save".into(),
        };
        button(commands, actions, &label, true)
            .insert(SaveButton {
                material: m.id,
                save_as,
            })
            .observe(on_save);
        commands.spawn((
            text(fonts, "", TextStyle::MonoDim),
            OutcomeText,
            ChildOf(actions),
        ));
    }
    section(commands, fonts, parent, "params");
    for p in &m.params {
        field(commands, fonts, parent, m.id, p);
    }
    if !m.textures.is_empty() {
        section(commands, fonts, parent, "textures");
        for p in &m.textures {
            field(commands, fonts, parent, m.id, p);
        }
    }
    if !m.variants.is_empty() {
        section(commands, fonts, parent, "variants");
        for p in &m.variants {
            field(commands, fonts, parent, m.id, p);
        }
    }
    section(commands, fonts, parent, "pipelines");
    if m.pipelines.is_empty() {
        commands.spawn((
            text(
                fonts,
                "(none: the material has not been drawn yet)",
                TextStyle::Dim,
            ),
            ChildOf(parent),
        ));
    }
    for p in &m.pipelines {
        let st = match &p.state {
            PipelineStatus::Ok => "ok".to_string(),
            PipelineStatus::Pending => "compiling".to_string(),
            PipelineStatus::Err(e) => format!("error: {}", e.lines().next().unwrap_or_default()),
        };
        kv(commands, fonts, parent, &p.label, st);
    }
}

fn section(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, title: &str) {
    commands.spawn((
        Node {
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        text(fonts, title, TextStyle::Normal),
        ChildOf(parent),
    ));
}

fn field(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    material: UntypedAssetId,
    p: &ParamInfo,
) {
    let line = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    let label = commands
        .spawn((
            Node {
                width: Val::Px(120.0),
                ..column(0.0)
            },
            ChildOf(line),
        ))
        .id();
    commands.spawn((
        text(fonts, p.name.clone(), TextStyle::Normal),
        ChildOf(label),
    ));
    commands.spawn((
        text(fonts, source_tag(&p.source), TextStyle::MonoDim),
        ChildOf(label),
    ));
    let value = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                ..column(2.0)
            },
            ChildOf(line),
        ))
        .id();
    let w = |part| ParamWidget {
        material,
        name: p.name.clone(),
        part,
    };
    match (&p.ty, &p.value) {
        (MatType::F32, MatValue::F32(v)) => match (p.range, p.ui) {
            (Some((a, b)), UiHint::Auto | UiHint::Slider) => {
                slider(commands, value, a as f32, b as f32, *v)
                    .insert(w(Part::Whole))
                    .observe(on_slider);
            }
            _ => {
                number(commands, value, *v)
                    .insert(w(Part::Whole))
                    .observe(on_number);
            }
        },
        (MatType::Color, MatValue::Color(_)) | (MatType::Vec4, MatValue::Vec4(_))
            if p.ty == MatType::Color || p.ui == UiHint::Color =>
        {
            let c = color_of(&p.value).unwrap_or(LinearRgba::BLACK);
            let ids = spawn_color_picker(commands, fonts, value, c);
            commands
                .entity(ids.root)
                .insert(w(Part::Whole))
                .observe(on_color);
            // The linear number inputs are findable by field and channel (like the old sliders).
            for (i, e) in ids.channels.into_iter().enumerate() {
                commands.entity(e).insert(w(Part::Channel(i)));
            }
        }
        (MatType::Vec2 | MatType::Vec3 | MatType::Vec4, v) => {
            let (vec, n) = match v {
                MatValue::Vec2(x) => (x.extend(0.0).extend(0.0), 2),
                MatValue::Vec3(x) => (x.extend(0.0), 3),
                MatValue::Vec4(x) => (*x, 4),
                _ => (Vec4::ZERO, 0),
            };
            if n > 0 {
                let e = spawn_vec_input(commands, value, vec, n);
                commands.entity(e).insert(w(Part::Whole)).observe(on_vec);
            }
        }
        (MatType::Enum(opts), MatValue::Enum(name)) => {
            let names: Vec<String> = opts.iter().map(|(n, _)| (*n).to_string()).collect();
            let sel = names.iter().position(|n| n == name).unwrap_or(0);
            select(commands, value, &names, sel)
                .insert((w(Part::Whole), ParamSelect { options: names }))
                .observe(on_select);
        }
        (MatType::Blend, MatValue::Blend(b)) => {
            let names: Vec<String> = BLEND_NAMES.iter().map(|n| (*n).to_string()).collect();
            select(commands, value, &names, blend_index(*b))
                .insert((w(Part::BlendKind), ParamSelect { options: names }))
                .observe(on_select);
            if let Blend::Masked(c) = b {
                let r = commands.spawn((row(4.0), ChildOf(value))).id();
                commands.spawn((text(fonts, "cutoff", TextStyle::MonoDim), ChildOf(r)));
                slider(commands, r, 0.0, 1.0, *c)
                    .insert(w(Part::BlendCutoff))
                    .observe(on_slider);
            }
        }
        (MatType::Bool, MatValue::Bool(b)) => {
            checkbox(commands, value, "", *b)
                .insert(w(Part::Whole))
                .observe(on_check);
        }
        (_, MatValue::Texture(t)) => {
            let s = match t {
                Some(h) => h
                    .path()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("{:?}", h.id())),
                None => "(no texture)".into(),
            };
            commands.spawn((text(fonts, s, TextStyle::Mono), ChildOf(value)));
        }
        (_, v) => {
            commands.spawn((
                text(fonts, format!("{v:?}"), TextStyle::Mono),
                ChildOf(value),
            ));
        }
    }
    if matches!(p.source, ValueSource::File | ValueSource::Code) && !p.name.is_empty() {
        let name = p.name.clone();
        button(commands, line, "inherit", false).observe(
            move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::ResetParam {
                    material,
                    name: name.clone(),
                });
            },
        );
    }
}

fn send(out: &mut MessageWriter<InspectorCommand>, w: &ParamWidget, value: MatValue) {
    let c = match value {
        MatValue::Bool(_) | MatValue::Enum(_) | MatValue::Blend(_) => {
            InspectorCommand::SetVariant {
                material: w.material,
                name: w.name.clone(),
                value,
            }
        }
        _ => InspectorCommand::SetParam {
            material: w.material,
            name: w.name.clone(),
            value,
        },
    };
    out.write(c);
}

fn on_slider(
    ev: On<ValueChange<f32>>,
    widgets: Query<&ParamWidget>,
    mut out: MessageWriter<InspectorCommand>,
    mut commands: Commands,
) {
    let Ok(w) = widgets.get(ev.source) else {
        return;
    };
    commands.entity(ev.source).insert(SliderValue(ev.value));
    let value = match w.part {
        Part::Whole => MatValue::F32(ev.value),
        Part::BlendCutoff => MatValue::Blend(Blend::Masked(ev.value)),
        // The channels are number inputs (the color picker handles them), the kind a drop-down.
        Part::Channel(_) | Part::BlendKind => return,
    };
    send(&mut out, w, value);
}

/// The linear color a `Color` param (or a `vec4` with `ui = "color"`) holds.
fn color_of(v: &MatValue) -> Option<LinearRgba> {
    match v {
        MatValue::Color(c) => Some(*c),
        MatValue::Vec4(v) => Some(LinearRgba::from_vec4(*v)),
        _ => None,
    }
}

/// The color picker changed: sets the param (linear, like every param).
fn on_color(
    ev: On<ColorChange>,
    widgets: Query<&ParamWidget>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok(w) = widgets.get(ev.entity) else {
        return;
    };
    let is_vec4 = model
        .materials
        .iter()
        .find(|m| m.id == w.material)
        .and_then(|m| m.field(&w.name))
        .is_some_and(|p| p.ty == MatType::Vec4);
    let value = if is_vec4 {
        MatValue::Vec4(ev.value.to_vec4())
    } else {
        MatValue::Color(ev.value)
    };
    send(&mut out, w, value);
}

fn on_number(
    ev: On<ValueChange<f32>>,
    widgets: Query<&ParamWidget>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if let Ok(w) = widgets.get(ev.source) {
        send(&mut out, w, MatValue::F32(ev.value));
    }
}

fn on_vec(
    ev: On<VecChange>,
    widgets: Query<(&ParamWidget, &crate::widgets::VecInput)>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok((w, vi)) = widgets.get(ev.entity) else {
        return;
    };
    let v = ev.value;
    let value = match vi.n {
        2 => MatValue::Vec2(v.truncate().truncate()),
        3 => MatValue::Vec3(v.truncate()),
        _ => MatValue::Vec4(v),
    };
    send(&mut out, w, value);
}

fn on_check(
    ev: On<ValueChange<bool>>,
    widgets: Query<&ParamWidget>,
    mut out: MessageWriter<InspectorCommand>,
    mut commands: Commands,
) {
    let Ok(w) = widgets.get(ev.source) else {
        return;
    };
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
    send(&mut out, w, MatValue::Bool(ev.value));
}

/// A drop-down changed: sends the enum variant or the blend kind.
fn on_select(
    ev: On<ValueChange<Entity>>,
    widgets: Query<(&ParamWidget, &ParamSelect)>,
    rows: Query<&OptionIndex>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok((w, sel)) = widgets.get(ev.source) else {
        return;
    };
    let Some(i) = selected_index(&rows, ev.value) else {
        return;
    };
    let value = match w.part {
        Part::BlendKind => {
            // Keep the cutoff the material already has when it stays `Masked`.
            let cutoff = model
                .materials
                .iter()
                .find(|m| m.id == w.material)
                .and_then(|m| m.field(&w.name))
                .and_then(|p| match p.value {
                    MatValue::Blend(Blend::Masked(c)) => Some(c),
                    _ => None,
                })
                .unwrap_or(DEFAULT_CUTOFF);
            match blend_from_index(i, cutoff) {
                Some(b) => MatValue::Blend(b),
                None => return,
            }
        }
        _ => match sel.options.get(i) {
            Some(n) => MatValue::Enum(n.clone()),
            None => return,
        },
    };
    send(&mut out, w, value);
}

fn on_save(
    ev: On<Activate>,
    buttons: Query<&SaveButton>,
    dialogs: Query<Entity, With<save_as::SaveAsDialog>>,
    fonts: Res<InspectorFonts>,
    mut out: MessageWriter<InspectorCommand>,
    mut commands: Commands,
) {
    let Ok(b) = buttons.get(ev.entity) else {
        return;
    };
    match &b.save_as {
        // A material created in code: the path dialog (the field starts at the default path).
        Some(default_path) => {
            save_as::open(
                &mut commands,
                &fonts,
                &dialogs,
                b.material,
                default_path,
                save_as::SaveKind::Material,
            );
        }
        None => {
            out.write(InspectorCommand::Save {
                material: b.material,
            });
        }
    }
}
