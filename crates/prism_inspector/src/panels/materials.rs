//! Materials panel on the Details control set (`docs/ux-overhaul-proposal.md` §5.1 and §5.2, session
//! U4, prism-az1.6): a filterable list (an icon, the name, the file, a type badge and a dot when
//! the material has unsaved edits), a **header card** (the preview with orbit, a mesh picker and
//! light presets; the name, "modified", the type and the file; one primary **Save** in the
//! pillar's amber and `Save as…`), and the **fields in categories** built from the schema
//! (`#[param(group = "Wind")]`, else by type: Colors, Surface, Textures; the pipelines are a
//! collapsed category with a state chip each).
//!
//! Every control is a kit field (`NumberField`, `VectorField`, `ColorField`, `EnumField`,
//! `ToggleField`, `AssetField`) tagged with a [`ParamWidget`]; one global observer per message
//! answers them and the panel sends the same `InspectorCommand`s as before (`SetParam`,
//! `SetVariant`, `Save`, `SaveAs`), so the example scripts and tests drive it with the same
//! `ValueChange` and `ColorChange` messages. The model's values flow back into the live rows
//! without a rebuild ([`FieldSync`], [`RowSync`]); the panel is rebuilt only when its structure
//! changes (another material, a pipeline changed state, a texture was swapped).

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::UntypedAssetId;
use bevy::picking::events::{PointerClick, PointerDrag};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui::widget::ViewportNode;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_inspector_core::{
    InspectorCommand, InspectorModel, MaterialEntry, MaterialPreview, ParamInfo, PipelineStatus,
    PreviewLight, PreviewScene, PreviewStatus, UiHint,
};
use prism_material::Blend;
use prism_material::fields::{MatType, MatValue};

use super::fields::{
    Ctl, FieldRow, FieldSync, Pushed, RowState, RowSync, Tag, color_of, number_of, number_spec,
    source_of, vec_of,
};
use super::{InspectorUi, Panel, clear, save_as};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, UiPrefs, token};
use crate::widgets::color_picker::ColorChange;
use crate::widgets::kit::details::{CategorySpec, DetailsSpec, RowSpec};
use crate::widgets::kit::menu::{self, MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec};
use crate::widgets::kit::tooltip::{Tooltip, screen_rect};
use crate::widgets::kit::{
    ButtonKind, ChipTone, DetailsPanel, Ellipsis, EnumSpec, ItemChip, ItemList, ItemRow,
    spawn_button, spawn_chip, spawn_details_panel, spawn_skeleton,
};

/// The pillar of this panel.
const PILLAR: Pillar = Pillar::Materials;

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
    /// One linear channel of a color (0 = R): the numbers of the color field's linear row.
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

/// The primary button of the selected material: **Save**, or **Save as…** for a material that has
/// no file (or comes from a graph).
#[derive(Component, Clone, Debug)]
pub struct SaveButton {
    /// The material.
    pub material: UntypedAssetId,
    /// `Some(default_path)` = "Save as": the button opens the path dialog
    /// ([`save_as`]) with this default.
    pub save_as: Option<String>,
}

/// The secondary **Save as…** next to a **Save** (a material with a file).
#[derive(Component, Clone, Debug)]
pub struct SaveAsButton {
    /// The material.
    pub material: UntypedAssetId,
    /// The default path in the dialog.
    pub default_path: String,
}

/// The text with the result of the last command (save, error).
#[derive(Component)]
pub struct OutcomeText;

/// The node that holds the [`OutcomeText`] (hidden while there is nothing to say).
#[derive(Component)]
pub struct OutcomeHolder;

/// The `ViewportNode` that shows the material preview.
#[derive(Component)]
pub struct PreviewNode;

/// The three small controls over the preview.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassChip {
    /// The mesh picker.
    Mesh,
    /// The light preset.
    Light,
    /// Bigger or smaller preview.
    Expand,
    /// The background picker (the graph workspace's main preview).
    Background,
    /// The size of the main preview: small, medium, large.
    Size,
}

/// The text with the number of modified fields in the header card.
#[derive(Component)]
pub struct ModifiedChip;

/// Side (logical px) of the preview in the header card, and of the expanded one.
pub const PREVIEW_PX: f32 = 96.0;
/// Side of the expanded preview.
pub const PREVIEW_BIG_PX: f32 = 240.0;

/// What the panel built.
#[derive(Resource, Default, Debug)]
pub struct MaterialsPanel {
    epoch: u32,
    parts: Option<Parts>,
    key: Option<StructKey>,
    card_key: Option<CardKey>,
    /// The preview is shown big (the expand button).
    pub preview_big: bool,
    /// The widgets of the header card, for the sync.
    card: Option<CardParts>,
    /// The filter text and chip of the list are remembered across a page rebuild.
    last_save_disabled: Option<bool>,
}

#[derive(Clone, Copy, Debug)]
struct Parts {
    card_host: Entity,
    panel: Entity,
}

#[derive(Clone, Copy, Debug)]
struct CardParts {
    /// The node that holds the "n modified" chip (hidden at zero).
    modified_holder: Entity,
    /// The chip's pill (its `Chip` knows the label's `Text`).
    modified_pill: Entity,
    save: Option<Entity>,
}

/// What the Details panel was built from: when it changes, the panel is rebuilt.
#[derive(Clone, Debug, PartialEq)]
struct StructKey {
    material: UntypedAssetId,
    path: Option<String>,
    fields: Vec<String>,
    pipelines: Vec<String>,
}

/// What the header card was built from.
#[derive(Clone, Debug, PartialEq)]
struct CardKey {
    material: UntypedAssetId,
    name: String,
    type_name: &'static str,
    path: Option<String>,
    preview: String,
    big: bool,
    scene: PreviewScene,
    light: PreviewLight,
    save_as: Option<String>,
}

fn short_type(t: &str) -> &str {
    t.rsplit("::").next().unwrap_or(t)
}

fn file_of(m: &MaterialEntry) -> String {
    match &m.path {
        Some(p) => p.to_string(),
        None => "(code)".into(),
    }
}

/// The chips of the list: All, Surface, Standard, Modified.
const TAG_SURFACE: u32 = 1;
const TAG_STANDARD: u32 = 2;
const TAG_MODIFIED: u32 = 4;

/// The chips of the list: All, Surface, Standard, Modified.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "surface",
            label: "Surface",
            tag: Some(TAG_SURFACE),
        },
        ItemChip {
            id: "standard",
            label: "Standard",
            tag: Some(TAG_STANDARD),
        },
        ItemChip {
            id: "modified",
            label: "Modified",
            tag: Some(TAG_MODIFIED),
        },
    ]
}

/// The names the list and the card show: two materials with one name (four `StandardMaterial`s)
/// are told apart by a number, in the model's order.
fn display_names(model: &InspectorModel) -> Vec<String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    model
        .materials
        .iter()
        .map(|m| {
            let n = seen.entry(m.name.as_str()).or_insert(0);
            *n += 1;
            let total = model.materials.iter().filter(|o| o.name == m.name).count();
            if total > 1 {
                format!("{} #{n}", m.name)
            } else {
                m.name.clone()
            }
        })
        .collect()
}

fn list_rows(model: &InspectorModel) -> Vec<ItemRow> {
    let names = display_names(model);
    model
        .materials
        .iter()
        .zip(names)
        .map(|(m, name)| {
            let standard = m.type_name == "StandardMaterial";
            let modified = m.unsaved;
            ItemRow {
                label: name,
                path: file_of(m),
                badge: short_type(m.type_name).replace("StandardMaterial", "Standard"),
                dirty: modified,
                icon: if m.kind.is_2d() {
                    Icon::Grid
                } else {
                    Icon::Materials
                },
                tags: if standard { TAG_STANDARD } else { TAG_SURFACE }
                    | if modified { TAG_MODIFIED } else { 0 },
            }
        })
        .collect()
}

// ---- the schema into categories ----------------------------------------------------------------

/// The category of a field: `#[param(group = "..")]`, else by type (§5.2).
fn group_of(p: &ParamInfo) -> String {
    if let Some(g) = p.group {
        return g.trim().to_string();
    }
    match (&p.ty, p.ui) {
        (MatType::Color, _) | (MatType::Vec4, UiHint::Color) => "Colors".into(),
        (MatType::Texture { .. }, _) => "Textures".into(),
        _ => "Surface".into(),
    }
}

fn cat_id(title: &str) -> String {
    title.to_lowercase().replace(' ', "_")
}

/// The pipelines category label: the label without `prism_material_<name>_`.
fn pipeline_label(m: &MaterialEntry, label: &str) -> String {
    let prefix = format!("prism_material_{}_", m.name);
    label.strip_prefix(&prefix).unwrap_or(label).to_string()
}

fn tag_for(material: UntypedAssetId, name: &str, part: Part, options: Option<Vec<String>>) -> Tag {
    let name = name.to_string();
    Arc::new(move |commands: &mut Commands, e: Entity| {
        let mut c = commands.entity(e);
        c.try_insert(ParamWidget {
            material,
            name: name.clone(),
            part,
        });
        if let Some(o) = &options {
            c.try_insert(ParamSelect { options: o.clone() });
        }
    })
}

/// The row of a field (a blend becomes two: the kind and its cutoff).
fn field_rows(
    theme: &PrismTheme,
    material: UntypedAssetId,
    p: &ParamInfo,
) -> Vec<(String, RowSpec)> {
    let modified = p.is_modified();
    let source = Some(source_of(&p.source, modified));
    let doc = (!p.doc.is_empty()).then(|| p.doc.to_string());
    let mk = |id: &str, label: &str, ctl: Ctl, modified: bool, disabled: Option<String>| FieldRow {
        id: id.to_string(),
        label: label.to_string(),
        doc: doc.clone(),
        modified,
        source,
        disabled,
        wide: false,
        ctl,
    };
    let group = group_of(p);
    let whole = |opts: Option<Vec<String>>| tag_for(material, &p.name, Part::Whole, opts);
    let one = |r: FieldRow, tag: Tag| vec![(group.clone(), r.spec(theme, tag))];
    match (&p.ty, &p.value) {
        (ty @ (MatType::F32 | MatType::U32 | MatType::I32), v) => {
            let value = number_of(v).unwrap_or(0.0);
            let default = p.default.as_ref().and_then(number_of);
            let soft = p.ui == UiHint::Number;
            let spec = number_spec(ty, p.range, soft, default, PILLAR);
            one(
                mk(
                    &p.name,
                    &p.name,
                    Ctl::Number { spec, value },
                    modified,
                    None,
                ),
                whole(None),
            )
        }
        (MatType::Color, _) | (MatType::Vec4, MatValue::Vec4(_))
            if p.ty == MatType::Color || p.ui == UiHint::Color =>
        {
            let value = color_of(&p.value).unwrap_or(LinearRgba::BLACK);
            let default = p.default.as_ref().and_then(color_of);
            one(
                mk(
                    &p.name,
                    &p.name,
                    Ctl::Color { value, default },
                    modified,
                    None,
                ),
                whole(None),
            )
        }
        (MatType::Vec2 | MatType::Vec3 | MatType::Vec4, v) => {
            let Some((value, n)) = vec_of(v) else {
                return Vec::new();
            };
            let default = p.default.as_ref().and_then(vec_of).map(|d| d.0);
            let spec = number_spec(&MatType::F32, p.range, p.ui == UiHint::Number, None, PILLAR);
            one(
                mk(
                    &p.name,
                    &p.name,
                    Ctl::Vector {
                        n,
                        spec,
                        value,
                        default,
                    },
                    modified,
                    None,
                ),
                whole(None),
            )
        }
        (MatType::Enum(opts), MatValue::Enum(name)) => {
            let names: Vec<String> = opts.iter().map(|(n, _)| (*n).to_string()).collect();
            let selected = names.iter().position(|n| n == name).unwrap_or(0);
            let default = match &p.default {
                Some(MatValue::Enum(d)) => names.iter().position(|n| n == d),
                _ => None,
            };
            let mut spec = EnumSpec::new(names.clone());
            spec.default = default;
            spec.pillar = PILLAR;
            one(
                mk(
                    &p.name,
                    &p.name,
                    Ctl::Choice { spec, selected },
                    modified,
                    None,
                ),
                whole(Some(names)),
            )
        }
        (MatType::Bool, MatValue::Bool(b)) => {
            let default = match p.default {
                Some(MatValue::Bool(d)) => Some(d),
                _ => None,
            };
            one(
                mk(
                    &p.name,
                    &p.name,
                    Ctl::Toggle { value: *b, default },
                    modified,
                    None,
                ),
                whole(None),
            )
        }
        (MatType::Blend, MatValue::Blend(b)) => {
            let names: Vec<String> = BLEND_NAMES.iter().map(|n| (*n).to_string()).collect();
            let default_kind = match p.default {
                Some(MatValue::Blend(d)) => Some(blend_index(d)),
                _ => None,
            };
            let mut spec = EnumSpec::new(names.clone());
            spec.default = default_kind;
            spec.pillar = PILLAR;
            let kind_modified = default_kind.is_some_and(|d| d != blend_index(*b));
            let cutoff = match b {
                Blend::Masked(c) => *c,
                _ => DEFAULT_CUTOFF,
            };
            let default_cutoff = match p.default {
                Some(MatValue::Blend(Blend::Masked(d))) => d,
                _ => DEFAULT_CUTOFF,
            };
            let cutoff_modified =
                matches!(b, Blend::Masked(c) if (*c - default_cutoff).abs() > 1e-6);
            let kind = mk(
                &p.name,
                &p.name,
                Ctl::Choice {
                    spec,
                    selected: blend_index(*b),
                },
                kind_modified,
                None,
            );
            let mut cut = mk(
                "blend.cutoff",
                "cutoff",
                Ctl::Number {
                    spec: number_spec(
                        &MatType::F32,
                        Some((0.0, 1.0)),
                        false,
                        Some(default_cutoff),
                        PILLAR,
                    ),
                    value: cutoff,
                },
                cutoff_modified,
                (!matches!(b, Blend::Masked(_)))
                    .then(|| "Only the Masked blend uses a cutoff".to_string()),
            );
            cut.doc = Some("Pixels with alpha under this are not drawn (the Masked blend).".into());
            vec![
                (
                    group.clone(),
                    kind.spec(
                        theme,
                        tag_for(material, &p.name, Part::BlendKind, Some(names)),
                    ),
                ),
                (
                    group.clone(),
                    cut.spec(theme, tag_for(material, &p.name, Part::BlendCutoff, None)),
                ),
            ]
        }
        (_, MatValue::Texture(t)) => {
            let path = match t {
                Some(h) => h
                    .path()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("{:?}", h.id())),
                None => "(no texture)".into(),
            };
            let mut r = mk(&p.name, &p.name, Ctl::Asset { path }, false, None);
            r.source = None;
            let tag: Tag = Arc::new(|_, _| {});
            one(r, tag)
        }
        (_, v) => {
            let text = format!("{v:?}");
            let theme2 = theme.clone();
            let r = mk(
                &p.name,
                &p.name,
                Ctl::Custom(Arc::new(
                    move |c: &mut Commands, slot: Entity, _id: &str| {
                        c.spawn((
                            Text::new(text.clone()),
                            theme2.text(TextRole::MonoSmall),
                            TextColor(theme2.color(token::TEXT_SECONDARY)),
                            Ellipsis::new(text.clone()),
                            Node {
                                min_width: Val::Px(0.0),
                                flex_grow: 1.0,
                                ..default()
                            },
                            TextLayout {
                                linebreak: LineBreak::NoWrap,
                                ..default()
                            },
                            ChildOf(slot),
                        ));
                    },
                )),
                false,
                Some("Edited in the .mat.ron".to_string()),
            );
            let tag: Tag = Arc::new(|_, _| {});
            vec![(group.clone(), r.spec(theme, tag))]
        }
    }
}

/// The Details spec of `m`: categories from the groups (Colors first, the author's groups in
/// declaration order, then Surface, Textures and Advanced), the pipelines last.
fn details_spec(theme: &PrismTheme, m: &MaterialEntry) -> Arc<DetailsSpec> {
    let mut by_group: Vec<(String, Vec<RowSpec>)> = Vec::new();
    for p in m.params.iter().chain(&m.textures).chain(&m.variants) {
        for (group, row) in field_rows(theme, m.id, p) {
            // Case-insensitive: "advanced" and "Advanced" are one category.
            match by_group
                .iter_mut()
                .find(|(g, _)| g.eq_ignore_ascii_case(&group))
            {
                Some((_, rows)) => rows.push(row),
                None => by_group.push((group, vec![row])),
            }
        }
    }
    let rank = |g: &str| match g.to_ascii_lowercase().as_str() {
        "colors" => 0,
        "surface" => 2,
        "textures" => 3,
        "advanced" => 4,
        _ => 1,
    };
    // A stable sort: the author's groups keep their declaration order inside rank 1.
    by_group.sort_by_key(|(g, _)| rank(g));
    let mut categories: Vec<CategorySpec> = by_group
        .into_iter()
        .map(|(title, rows)| CategorySpec {
            id: cat_id(&title),
            title,
            rows,
            advanced: Vec::new(),
        })
        .collect();
    // The pipelines: a collapsed category with a state chip each.
    // The label without the common prefix, unless that leaves two alike (a variant per pass).
    let short: Vec<String> = m
        .pipelines
        .iter()
        .map(|p| pipeline_label(m, &p.label))
        .collect();
    let unique = short
        .iter()
        .enumerate()
        .all(|(i, l)| !short[..i].contains(l));
    let pipelines: Vec<RowSpec> = m
        .pipelines
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let label = if unique {
                short[i].clone()
            } else {
                p.label.clone()
            };
            let (text, tone, detail) = match &p.state {
                PipelineStatus::Ok => ("ok", ChipTone::Ok, None),
                PipelineStatus::Pending => ("compiling", ChipTone::Warn, None),
                PipelineStatus::Err(e) => (
                    "error",
                    ChipTone::Err,
                    Some(e.lines().next().unwrap_or_default().to_string()),
                ),
            };
            let theme2 = theme.clone();
            let wide = detail.is_some();
            let build: crate::widgets::kit::details::RowBuilder =
                Arc::new(move |c: &mut Commands, slot: Entity, _id: &str| {
                    spawn_chip(c, &theme2, slot, text, tone, None);
                    if let Some(d) = &detail {
                        c.spawn((
                            Text::new(d.clone()),
                            theme2.text(TextRole::Small),
                            TextColor(theme2.color(token::STATUS_ERROR)),
                            TextLayout {
                                linebreak: LineBreak::WordBoundary,
                                ..default()
                            },
                            Node {
                                width: Val::Percent(100.0),
                                min_width: Val::Px(0.0),
                                ..default()
                            },
                            ChildOf(slot),
                        ));
                    }
                });
            RowSpec {
                id: format!("pipeline.{i}"),
                label,
                doc: Some(format!(
                    "The pipeline `{}`: ok, compiling or the compiler's error.",
                    p.label
                )),
                modified: false,
                source: None,
                disabled: None,
                wide,
                build,
            }
        })
        .collect();
    if pipelines.is_empty() {
        let theme2 = theme.clone();
        let build: crate::widgets::kit::details::RowBuilder =
            Arc::new(move |c: &mut Commands, slot: Entity, _id: &str| {
                c.spawn((
                    Text::new("Not drawn yet"),
                    theme2.text(TextRole::Small),
                    TextColor(theme2.color(token::TEXT_TERTIARY)),
                    TextLayout {
                        linebreak: LineBreak::NoWrap,
                        ..default()
                    },
                    ChildOf(slot),
                ));
            });
        categories.push(CategorySpec {
            id: "pipelines".into(),
            title: "Pipelines".into(),
            rows: vec![RowSpec {
                id: "pipeline.none".into(),
                label: "pipelines".into(),
                doc: Some("A pipeline is built the first time the material is drawn.".into()),
                modified: false,
                source: None,
                disabled: None,
                wide: false,
                build,
            }],
            advanced: Vec::new(),
        });
    } else {
        categories.push(CategorySpec {
            id: "pipelines".into(),
            title: "Pipelines".into(),
            rows: pipelines,
            advanced: Vec::new(),
        });
    }
    Arc::new(DetailsSpec {
        key: format!("materials.{}", short_type(m.type_name)),
        pillar: PILLAR,
        categories,
    })
}

fn struct_key(m: &MaterialEntry) -> StructKey {
    StructKey {
        material: m.id,
        path: m.path.as_ref().map(ToString::to_string),
        fields: m
            .params
            .iter()
            .chain(&m.textures)
            .chain(&m.variants)
            .map(|p| {
                // A texture swap changes the row's text; a blend or an enum keeps its row.
                let t = match &p.value {
                    MatValue::Texture(t) => t
                        .as_ref()
                        .map(|h| format!("{:?}", h.id()))
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                format!("{}:{:?}:{}:{}", p.name, p.ty, p.group.unwrap_or(""), t)
            })
            .collect(),
        pipelines: m
            .pipelines
            .iter()
            .map(|p| format!("{}={:?}", p.label, p.state))
            .collect(),
    }
}

// ---- the header card -----------------------------------------------------------------------------

/// A one-line text of the card that shortens itself.
fn line_text(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    text: &str,
    role: TextRole,
    color: bevy::feathers::theme::ThemeToken,
) -> Entity {
    commands
        .spawn((
            Text::new(text),
            theme.text(role),
            TextColor(theme.color(color)),
            Ellipsis::new(text),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                min_width: Val::Px(0.0),
                flex_shrink: 1.0,
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

/// The glass chip over the preview: a small dark pill with an icon and a label.
#[allow(clippy::too_many_arguments)]
pub(crate) fn glass_chip(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    kind: GlassChip,
    id: &str,
    icon: Icon,
    label: Option<&str>,
    corner: (Option<f32>, Option<f32>, Option<f32>, Option<f32>),
    tip: Tooltip,
) -> Entity {
    let e = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: corner.0.map_or(Val::Auto, Val::Px),
                right: corner.1.map_or(Val::Auto, Val::Px),
                bottom: corner.2.map_or(Val::Auto, Val::Px),
                left: corner.3.map_or(Val::Auto, Val::Px),
                // The density's hit target: the glass is drawn over a picture, not a toolbar.
                height: Val::Px(theme.metrics().hit.max(20.0)),
                min_width: Val::Px(theme.metrics().hit.max(20.0)),
                padding: UiRect::axes(Val::Px(5.0), Val::Px(0.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                column_gap: Val::Px(4.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(theme.color_a(token::SURFACE_BASE, 0.78)),
            BorderColor::all(theme.color_a(token::TEXT_PRIMARY, 0.08)),
            bevy::picking::cursor::EntityCursor::System(bevy::window::SystemCursorIcon::Pointer),
            crate::widgets::kit::common::focusable(),
            tip,
            kind,
            ChildOf(parent),
            Name::new("preview chip"),
        ))
        .id();
    #[cfg(any(test, feature = "testing"))]
    commands
        .entity(e)
        .try_insert(crate::testing::TestId::new(id.to_string()));
    #[cfg(not(any(test, feature = "testing")))]
    let _ = id;
    commands.spawn((
        Text::new(icon.glyph().to_string()),
        theme.icon(if label.is_some() { 11.0 } else { 12.0 }),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_PRIMARY)),
        Pickable::IGNORE,
        ChildOf(e),
    ));
    if let Some(l) = label {
        commands.spawn((
            Text::new(l),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(e),
        ));
    }
    e
}

pub(crate) fn mesh_icon(s: PreviewScene) -> Icon {
    match s {
        PreviewScene::Sphere => Icon::Sphere,
        PreviewScene::Cube => Icon::Cube,
        PreviewScene::Plane => Icon::Frame,
        PreviewScene::Torus => Icon::Chip,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_card(
    commands: &mut Commands,
    theme: &PrismTheme,
    host: Entity,
    m: &MaterialEntry,
    preview: &MaterialPreview,
    name: &str,
    big: bool,
    save_as: &Option<String>,
) -> CardParts {
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_direction: if big {
                    FlexDirection::Column
                } else {
                    FlexDirection::Row
                },
                column_gap: Val::Px(12.0),
                row_gap: Val::Px(10.0),
                padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(10.0), Val::Px(10.0)),
                ..default()
            },
            ChildOf(host),
            Name::new("material card"),
        ))
        .id();
    // The preview box.
    let side = if big { PREVIEW_BIG_PX } else { PREVIEW_PX };
    let boxed = commands
        .spawn((
            Node {
                width: Val::Px(side),
                height: Val::Px(side),
                flex_shrink: 0.0,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(12.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_RAISED)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            ChildOf(card),
            Name::new("preview box"),
        ))
        .id();
    let showing = preview.material == Some(m.id)
        && preview.status == PreviewStatus::Showing
        && preview.camera().is_some();
    if let (true, Some(camera)) = (showing, preview.camera()) {
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            ViewportNode::new(camera),
            PreviewNode,
            Name::new("prism_inspector: material preview"),
            ChildOf(boxed),
        ));
        glass_chip(
            commands,
            theme,
            boxed,
            GlassChip::Mesh,
            "materials.preview.mesh",
            mesh_icon(preview.scene),
            None,
            (Some(6.0), None, None, Some(6.0)),
            Tooltip::new("Preview mesh").body(format!(
                "Now {}. Drag the preview to orbit.",
                preview.scene.label()
            )),
        );
        glass_chip(
            commands,
            theme,
            boxed,
            GlassChip::Expand,
            "materials.preview.expand",
            if big { Icon::Minimize } else { Icon::Maximize },
            None,
            (Some(6.0), Some(6.0), None, None),
            Tooltip::new(if big {
                "Smaller preview"
            } else {
                "Bigger preview"
            }),
        );
        glass_chip(
            commands,
            theme,
            boxed,
            GlassChip::Light,
            "materials.preview.light",
            Icon::Bolt,
            Some(preview.light.label()),
            (None, None, Some(6.0), Some(6.0)),
            Tooltip::new("Preview light").body("Studio, Sun or Rim."),
        );
    } else if matches!(&preview.status, PreviewStatus::Unsupported(_))
        && preview.material == Some(m.id)
    {
        // No preview for this material: a still tile with the reason in the note below, not a
        // shimmering skeleton that promises one.
        commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                ChildOf(boxed),
            ))
            .with_child((
                Text::new(Icon::EyeOff.glyph().to_string()),
                theme.icon(24.0),
                ICON_LINE_HEIGHT,
                TextColor(theme.color(token::TEXT_DISABLED)),
            ));
    } else {
        spawn_skeleton(
            commands,
            theme,
            boxed,
            "materials.preview.skeleton",
            Val::Percent(100.0),
            side,
        );
    }
    // The info column.
    let info = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                row_gap: Val::Px(3.0),
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    let title = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(info),
        ))
        .id();
    line_text(
        commands,
        theme,
        title,
        name,
        TextRole::Title,
        token::TEXT_PRIMARY,
    );
    let modified_holder = commands
        .spawn((
            Node {
                display: Display::None,
                flex_shrink: 0.0,
                ..default()
            },
            ModifiedChip,
            ChildOf(title),
        ))
        .id();
    let modified_pill = spawn_chip(
        commands,
        theme,
        modified_holder,
        "0 modified",
        ChipTone::Warn,
        None,
    );
    let ty = format!(
        "{}{}{}",
        m.type_name,
        m.model
            .map(|x| format!(" · {}", x.name()))
            .unwrap_or_default(),
        if m.kind.is_2d() {
            format!(" · draws as {}", m.kind.label())
        } else {
            String::new()
        }
    );
    let ty_e = line_text(
        commands,
        theme,
        info,
        &ty,
        TextRole::MonoSmall,
        token::TEXT_TERTIARY,
    );
    if !m.shader.is_empty() {
        commands
            .entity(ty_e)
            .try_insert(Tooltip::new("Shader").body(m.shader.clone()));
    }
    let file = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(info),
        ))
        .id();
    commands.spawn((
        Text::new(Icon::File.glyph().to_string()),
        theme.icon(12.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::TEXT_SECONDARY)),
        Node {
            flex_shrink: 0.0,
            ..default()
        },
        ChildOf(file),
    ));
    line_text(
        commands,
        theme,
        file,
        &file_of(m),
        TextRole::MonoSmall,
        token::TEXT_SECONDARY,
    );
    // The buttons.
    let buttons = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                margin: UiRect::top(Val::Px(7.0)),
                ..default()
            },
            ChildOf(info),
        ))
        .id();
    let mut save = None;
    if m.type_name == "StandardMaterial" {
        commands.spawn((
            Text::new("A Bevy material: editable here, with no .mat.ron to save"),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            Node {
                width: Val::Percent(100.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(buttons),
        ));
    } else {
        let from_graph = m
            .path
            .as_ref()
            .is_some_and(|p| p.path().extension().is_some_and(|e| e == "pgraph"));
        let (label, shortcut) = match save_as {
            Some(_) if from_graph => ("Save as instance…", None),
            Some(_) => ("Save as…", None),
            None => ("Save", Some("⌘S")),
        };
        let b = spawn_button(
            commands,
            theme,
            buttons,
            "materials.save",
            label,
            Some(Icon::Save),
            shortcut,
            ButtonKind::Primary,
            PILLAR,
        );
        commands.entity(b).try_insert((
            SaveButton {
                material: m.id,
                save_as: save_as.clone(),
            },
            Tooltip::new(label).body(match (&m.path, save_as) {
                (Some(p), None) => format!("Writes {p}"),
                (_, Some(path)) => format!("Asks where to write; starts at {path}"),
                _ => "Writes the material's file".into(),
            }),
        ));
        save = Some(b);
        if save_as.is_none() {
            let default = format!("materials/{}_inspector.mat.ron", m.name);
            let b2 = spawn_button(
                commands,
                theme,
                buttons,
                "materials.save_as",
                "Save as…",
                None,
                None,
                ButtonKind::Secondary,
                PILLAR,
            );
            commands.entity(b2).try_insert(SaveAsButton {
                material: m.id,
                default_path: default,
            });
        }
    }
    // Undo and redo: the active scope is this material's (§3.7).
    for (id, icon, kind, tip) in [
        (
            "materials.undo",
            Icon::Undo,
            crate::shell::history::HistoryButton::Undo,
            "Undo",
        ),
        (
            "materials.redo",
            Icon::Redo,
            crate::shell::history::HistoryButton::Redo,
            "Redo",
        ),
    ] {
        let b = spawn_button(
            commands,
            theme,
            buttons,
            id,
            "",
            Some(icon),
            None,
            ButtonKind::Ghost,
            PILLAR,
        );
        commands.entity(b).try_insert((kind, Tooltip::new(tip)));
    }
    // The shader as a link, who uses the material and the drag that assigns it (prism-az1.57).
    super::material_links::spawn_links(commands, theme, host, m.id, &m.shader, name);
    CardParts {
        modified_holder,
        modified_pill,
        save,
    }
}

/// The control of field `name` (a [`Part`] of it) of `material` in the Materials panel, for a
/// script or a test. A category that is closed does not spawn its rows (§5.1), so when the control
/// is not there the panel is asked to open every category (asking again changes nothing); the
/// answer is `None` until the next frame, so a script calls it each frame.
pub fn param_widget(
    world: &mut World,
    material: UntypedAssetId,
    name: &str,
    part: Part,
) -> Option<Entity> {
    let mut q = world.query::<(Entity, &ParamWidget)>();
    let found = q
        .iter(world)
        .find(|(_, w)| w.material == material && w.name == name && w.part == part)
        .map(|(e, _)| e);
    if found.is_none() {
        super::apply_details(world, super::DetailsCommand::ExpandAll);
    }
    found
}

// ---- systems -------------------------------------------------------------------------------------

/// Builds and updates the panel's structure: the list, the card, the Details panel.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    prefs: Res<UiPrefs>,
    preview: Res<MaterialPreview>,
    mut st: ResMut<MaterialsPanel>,
    mut lists: Query<&mut ItemList>,
    mut panels: Query<&mut DetailsPanel>,
    children: Query<&Children>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Materials), ui.details(Panel::Materials))
    else {
        return;
    };
    let mut epoch = st.epoch;
    if ui.rebuilt(Panel::Materials, &mut epoch) {
        let st = st.bypass_change_detection();
        st.epoch = epoch;
        st.parts = None;
        st.key = None;
        st.card_key = None;
        st.card = None;
    }
    let rows = list_rows(&model);
    if ui.material.is_none() {
        ui.material = model.materials.first().map(|m| m.id);
    }
    // A selection that outlived its asset falls back to the first material.
    let selected = ui
        .material
        .and_then(|id| model.materials.iter().position(|m| m.id == id));
    if selected.is_none() && !model.materials.is_empty() {
        ui.material = model.materials.first().map(|m| m.id);
    }
    if let Ok(mut l) = lists.get_mut(list) {
        l.pillar = PILLAR;
        l.set(&rows, selected);
    }
    let Some(m) = selected
        .or(if model.materials.is_empty() {
            None
        } else {
            Some(0)
        })
        .and_then(|i| model.materials.get(i))
    else {
        // Nothing to show: the page's empty state takes over.
        if st.parts.is_some() {
            clear(&mut commands, &children, detail);
            let st = st.bypass_change_detection();
            st.parts = None;
            st.key = None;
            st.card_key = None;
        }
        return;
    };
    let key = struct_key(m);
    let preview_key = match (
        preview.material == Some(m.id),
        &preview.status,
        preview.camera(),
    ) {
        (true, PreviewStatus::Showing, Some(c)) => format!("showing:{c}"),
        (true, PreviewStatus::Unsupported(w), _) => format!("unsupported:{w}"),
        _ => "none".to_string(),
    };
    let from_graph = m
        .path
        .as_ref()
        .is_some_and(|p| p.path().extension().is_some_and(|e| e == "pgraph"));
    let save_as = (m.type_name != "StandardMaterial" && (m.path.is_none() || from_graph))
        .then(|| format!("materials/{}_inspector.mat.ron", m.name));
    let card_key = CardKey {
        material: m.id,
        name: display_names(&model)
            .into_iter()
            .nth(
                model
                    .materials
                    .iter()
                    .position(|x| x.id == m.id)
                    .unwrap_or(0),
            )
            .unwrap_or_else(|| m.name.clone()),
        type_name: m.type_name,
        path: m.path.as_ref().map(ToString::to_string),
        preview: preview_key,
        big: st.preview_big,
        scene: preview.scene,
        light: preview.light,
        save_as: save_as.clone(),
    };
    let pending_build = st.parts.is_none();
    if pending_build {
        clear(&mut commands, &children, detail);
        let card_host = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                ChildOf(detail),
                Name::new("materials card host"),
            ))
            .id();
        // The padding is on a holder, and the text is as wide as the holder's content box: a
        // padded text, or one that stretches, is measured in another width than it is shaped in
        // and comes out a line taller than its box.
        let holder = commands
            .spawn((
                Node {
                    display: Display::None,
                    padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(0.0), Val::Px(8.0)),
                    ..default()
                },
                OutcomeHolder,
                ChildOf(detail),
            ))
            .id();
        commands.spawn((
            Text::new(""),
            OutcomeText,
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            Node {
                width: Val::Percent(100.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(holder),
        ));
        let spec = details_spec(&theme, m);
        let panel = spawn_details_panel(
            &mut commands,
            &theme,
            detail,
            "materials.details",
            spec,
            &prefs,
        );
        let card = build_card(
            &mut commands,
            &theme,
            card_host,
            m,
            &preview,
            &card_key.name,
            st.preview_big,
            &save_as,
        );
        let st = st.bypass_change_detection();
        st.parts = Some(Parts { card_host, panel });
        st.key = Some(key);
        st.card_key = Some(card_key);
        st.card = Some(card);
        return;
    }
    let parts = st.parts.expect("built above");
    if st.key.as_ref() != Some(&key)
        && let Ok(mut p) = panels.get_mut(parts.panel)
    {
        p.set_spec(details_spec(&theme, m), &prefs);
        st.bypass_change_detection().key = Some(key);
    }
    if st.card_key.as_ref() != Some(&card_key) {
        clear(&mut commands, &children, parts.card_host);
        let card = build_card(
            &mut commands,
            &theme,
            parts.card_host,
            m,
            &preview,
            &card_key.name,
            st.preview_big,
            &save_as,
        );
        let st = st.bypass_change_detection();
        st.card_key = Some(card_key);
        st.card = Some(card);
        st.last_save_disabled = None;
    }
}

/// Model values into the live rows and the card (every frame; nothing is written when nothing
/// changed).
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    ui: Res<InspectorUi>,
    model: Res<InspectorModel>,
    st: Res<MaterialsPanel>,
    mut fields: FieldSync,
    mut rows: RowSync,
    widgets: Query<(Entity, &ParamWidget)>,
    mut texts: Query<&mut Text, With<OutcomeText>>,
    mut holders: Query<&mut Node, With<OutcomeHolder>>,
    chips: Query<&crate::widgets::kit::Chip>,
    mut chip_texts: Query<&mut Text, Without<OutcomeText>>,
    mut nodes: Query<&mut Node, (Without<OutcomeText>, Without<OutcomeHolder>)>,
    preview: Res<MaterialPreview>,
) {
    if ui.panel != Panel::Materials || st.parts.is_none() {
        return;
    }
    let Some(m) = ui
        .material
        .and_then(|id| model.materials.iter().find(|m| m.id == id))
    else {
        return;
    };
    // Values.
    for (e, w) in &widgets {
        if w.material != m.id {
            continue;
        }
        let Some(p) = m.field(&w.name) else { continue };
        let val = match (&p.value, w.part) {
            (MatValue::Color(_), Part::Whole) => color_of(&p.value).map(Pushed::Color),
            (MatValue::Vec4(_), Part::Whole) if p.ty == MatType::Color || p.ui == UiHint::Color => {
                color_of(&p.value).map(Pushed::Color)
            }
            (MatValue::F32(_) | MatValue::U32(_) | MatValue::I32(_), Part::Whole) => {
                number_of(&p.value).map(Pushed::Number)
            }
            (MatValue::Vec2(_) | MatValue::Vec3(_) | MatValue::Vec4(_), Part::Whole) => {
                vec_of(&p.value).map(|v| Pushed::Vector(v.0))
            }
            (MatValue::Bool(b), Part::Whole) => Some(Pushed::Toggle(*b)),
            (MatValue::Enum(n), Part::Whole) => match &p.ty {
                MatType::Enum(opts) => opts.iter().position(|(o, _)| o == n).map(Pushed::Choice),
                _ => None,
            },
            (MatValue::Blend(b), Part::BlendKind) => Some(Pushed::Choice(blend_index(*b))),
            (MatValue::Blend(Blend::Masked(c)), Part::BlendCutoff) => Some(Pushed::Number(*c)),
            _ => None,
        };
        if let Some(v) = val {
            fields.push(e, &v);
        }
    }
    // Rows: modified, source and why a row is off.
    let mut states: HashMap<String, RowState> = HashMap::new();
    for p in m.params.iter().chain(&m.textures).chain(&m.variants) {
        let modified = p.is_modified();
        let is_texture = matches!(p.value, MatValue::Texture(_));
        let source = (!is_texture).then(|| source_of(&p.source, modified));
        let (kind_modified, cut) = match (&p.value, &p.default) {
            (MatValue::Blend(b), d) => {
                let km = match d {
                    Some(MatValue::Blend(d)) => blend_index(*d) != blend_index(*b),
                    _ => false,
                };
                let dc = match d {
                    Some(MatValue::Blend(Blend::Masked(c))) => *c,
                    _ => DEFAULT_CUTOFF,
                };
                (km, matches!(b, Blend::Masked(c) if (*c - dc).abs() > 1e-6))
            }
            _ => (modified, false),
        };
        states.insert(
            p.name.clone(),
            RowState {
                modified: if is_texture { false } else { kind_modified },
                source,
                disabled: matches!(p.value, MatValue::Mat4(_))
                    .then(|| "Edited in the .mat.ron".to_string()),
                file: p
                    .file_value
                    .as_ref()
                    .map(|v| number_of(v).map(|n| format!("{n:.2}")).unwrap_or_default()),
            },
        );
        if let MatValue::Blend(b) = &p.value {
            states.insert(
                "blend.cutoff".into(),
                RowState {
                    modified: cut,
                    source,
                    disabled: (!matches!(b, Blend::Masked(_)))
                        .then(|| "Only the Masked blend uses a cutoff".to_string()),
                    file: None,
                },
            );
        }
    }
    rows.apply(&states);
    // The card: the count of modified fields and the Save button.
    let n_modified = m
        .params
        .iter()
        .chain(&m.textures)
        .chain(&m.variants)
        .filter(|p| p.is_modified())
        .count();
    if let Some(card) = st.card {
        if let Ok(mut n) = nodes.get_mut(card.modified_holder) {
            let want = if n_modified > 0 {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != want {
                n.display = want;
            }
        }
        if let Ok(chip) = chips.get(card.modified_pill)
            && let Ok(mut t) = chip_texts.get_mut(chip.label)
        {
            let want = format!("{n_modified} modified");
            if t.0 != want {
                t.0 = want;
            }
        }
    }
    // The note under the card: why there is no preview. What a command did (`saved ...`, a
    // refused edit) is a toast, not a line that stays while another material is selected
    // (session U5).
    let mut note = String::new();
    if preview.material == Some(m.id)
        && let PreviewStatus::Unsupported(why) = &preview.status
    {
        note.push_str(why);
    }
    for mut t in &mut texts {
        if t.0 != note {
            t.0.clone_from(&note);
        }
    }
    for mut n in &mut holders {
        let want = if note.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if n.display != want {
            n.display = want;
        }
    }
}

/// Gray out a plain **Save** while nothing is dirty.
pub(crate) fn sync_save(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    model: Res<InspectorModel>,
    mut st: ResMut<MaterialsPanel>,
    buttons: Query<&SaveButton>,
) {
    let Some(card) = st.card else { return };
    let Some(save) = card.save else { return };
    let Ok(b) = buttons.get(save) else { return };
    let Some(m) = ui
        .material
        .and_then(|id| model.materials.iter().find(|m| m.id == id))
    else {
        return;
    };
    let disabled = b.save_as.is_none() && !m.unsaved;
    if st.last_save_disabled != Some(disabled) {
        st.bypass_change_detection().last_save_disabled = Some(disabled);
        if disabled {
            commands.entity(save).try_insert(InteractionDisabled);
        } else {
            commands.entity(save).try_remove::<InteractionDisabled>();
        }
    }
}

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

// ---- messages from the controls -------------------------------------------------------------------

/// Sends the edit as one command of a gesture: a drag is one undo step (`is_final` ends it).
fn send(
    out: &mut MessageWriter<InspectorCommand>,
    w: &ParamWidget,
    value: MatValue,
    is_final: bool,
) {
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
    out.write(InspectorCommand::Gesture {
        command: Box::new(c),
        is_final,
    });
}

fn type_of(model: &InspectorModel, w: &ParamWidget) -> Option<MatType> {
    model
        .materials
        .iter()
        .find(|m| m.id == w.material)
        .and_then(|m| m.field(&w.name))
        .map(|p| p.ty.clone())
}

/// A number field changed: an `f32`, `u32` or `i32` param, or the cutoff of a masked blend.
pub(crate) fn on_number(
    ev: On<ValueChange<f32>>,
    widgets: Query<&ParamWidget>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok(w) = widgets.get(ev.source) else {
        return;
    };
    let value = match w.part {
        Part::Whole => match type_of(&model, w) {
            Some(MatType::U32) => MatValue::U32(ev.value.max(0.0).round() as u32),
            Some(MatType::I32) => MatValue::I32(ev.value.round() as i32),
            _ => MatValue::F32(ev.value),
        },
        Part::BlendCutoff => MatValue::Blend(Blend::Masked(ev.value)),
        // The channels of a color belong to the color field; the kind is an enum.
        Part::Channel(_) | Part::BlendKind => return,
    };
    send(&mut out, w, value, ev.is_final);
}

/// A vector field changed.
pub(crate) fn on_vector(
    ev: On<ValueChange<Vec4>>,
    widgets: Query<&ParamWidget>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok(w) = widgets.get(ev.source) else {
        return;
    };
    let v = ev.value;
    let value = match type_of(&model, w) {
        Some(MatType::Vec2) => MatValue::Vec2(v.truncate().truncate()),
        Some(MatType::Vec3) => MatValue::Vec3(v.truncate()),
        _ => MatValue::Vec4(v),
    };
    send(&mut out, w, value, ev.is_final);
}

/// The color field changed: sets the param (linear, like every param).
pub(crate) fn on_color(
    ev: On<ColorChange>,
    widgets: Query<&ParamWidget>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok(w) = widgets.get(ev.entity) else {
        return;
    };
    let value = if type_of(&model, w) == Some(MatType::Vec4) {
        MatValue::Vec4(ev.value.to_vec4())
    } else {
        MatValue::Color(ev.value)
    };
    send(&mut out, w, value, ev.is_final);
}

/// A switch changed.
pub(crate) fn on_toggle(
    ev: On<ValueChange<bool>>,
    widgets: Query<&ParamWidget>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if let Ok(w) = widgets.get(ev.source) {
        send(&mut out, w, MatValue::Bool(ev.value), true);
    }
}

/// An enum or blend field chose option `ev.value`: sends the variant or the blend kind.
pub(crate) fn on_choice(
    ev: On<ValueChange<usize>>,
    widgets: Query<(&ParamWidget, &ParamSelect)>,
    model: Res<InspectorModel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok((w, sel)) = widgets.get(ev.source) else {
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
            match blend_from_index(ev.value, cutoff) {
                Some(b) => MatValue::Blend(b),
                None => return,
            }
        }
        _ => match sel.options.get(ev.value) {
            Some(n) => MatValue::Enum(n.clone()),
            None => return,
        },
    };
    send(&mut out, w, value, true);
}

/// The field menu's *Reset to file value*: the material goes back to what its file holds, as one
/// undo step.
pub(crate) fn on_row_action(
    ev: On<crate::widgets::kit::row::RowAction>,
    keys: Query<&crate::widgets::kit::details::RowKey>,
    ui: Res<InspectorUi>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if ev.id != "reset_file" || ui.panel != Panel::Materials {
        return;
    }
    let (Ok(key), Some(material)) = (keys.get(ev.entity), ui.material) else {
        return;
    };
    // A blend's cutoff row is part of the `blend` field.
    let name = key.0.strip_suffix(".cutoff").unwrap_or(&key.0);
    out.write(InspectorCommand::ResetToFile {
        material,
        name: name.to_string(),
    });
}

/// **Save** and **Save as…**.
#[allow(clippy::too_many_arguments)]
pub(crate) fn on_save(
    ev: On<Activate>,
    buttons: Query<&SaveButton>,
    as_buttons: Query<&SaveAsButton>,
    dialogs: Query<Entity, With<save_as::SaveAsDialog>>,
    theme: Res<PrismTheme>,
    mut out: MessageWriter<InspectorCommand>,
    mut commands: Commands,
) {
    let (material, save_as) = if let Ok(b) = buttons.get(ev.entity) {
        (b.material, b.save_as.clone())
    } else if let Ok(b) = as_buttons.get(ev.entity) {
        (b.material, Some(b.default_path.clone()))
    } else {
        return;
    };
    match save_as {
        // A material created in code: the path dialog (the field starts at the default path).
        Some(default_path) => {
            save_as::open(
                &mut commands,
                &theme,
                &dialogs,
                material,
                &default_path,
                save_as::SaveKind::Material,
            );
        }
        None => {
            out.write(InspectorCommand::Save { material });
        }
    }
}

// ---- the preview: orbit, mesh, light, size -------------------------------------------------------

/// A drag on the preview orbits the camera around the mesh.
pub(crate) fn on_orbit(
    ev: On<PointerDrag>,
    nodes: Query<(), With<PreviewNode>>,
    preview: Res<MaterialPreview>,
    ui_scale: Res<UiScale>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if !nodes.contains(ev.entity) {
        return;
    }
    let d = ev.delta / ui_scale.0;
    let yaw = preview.orbit.x - d.x * 0.012;
    let pitch = (preview.orbit.y + d.y * 0.012).clamp(
        -prism_inspector_core::MAX_PITCH,
        prism_inspector_core::MAX_PITCH,
    );
    out.write(InspectorCommand::PreviewOrbit { yaw, pitch });
}

/// A click on one of the chips over the preview.
pub(crate) fn on_glass_click(
    mut ev: On<PointerClick>,
    chips: Query<&GlassChip>,
    mut commands: Commands,
) {
    if ev.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    let Ok(kind) = chips.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let (e, kind) = (ev.entity, *kind);
    commands.queue(move |w: &mut World| match kind {
        GlassChip::Expand => {
            let mut st = w.resource_mut::<MaterialsPanel>();
            st.preview_big = !st.preview_big;
        }
        GlassChip::Size => {
            let mut st = w.resource_mut::<super::nodes::main_preview::MainPreviewState>();
            st.size = st.size.next();
        }
        GlassChip::Mesh | GlassChip::Light | GlassChip::Background => {
            open_glass_menu(w, e, kind);
        }
    });
}

fn open_glass_menu(world: &mut World, chip: Entity, kind: GlassChip) {
    let (current_scene, current_light, current_bg) = {
        let p = world.resource::<MaterialPreview>();
        (p.scene, p.light, p.background)
    };
    let items: Vec<MenuItem> = match kind {
        GlassChip::Mesh => PreviewScene::ALL
            .iter()
            .enumerate()
            .map(|(i, s)| {
                MenuEntry::new(format!("mesh.{i}"), s.label())
                    .icon(mesh_icon(*s))
                    .checked(*s == current_scene)
                    .into()
            })
            .collect(),
        GlassChip::Background => prism_inspector_core::PreviewBackground::ALL
            .iter()
            .enumerate()
            .map(|(i, b)| {
                MenuEntry::new(format!("bg.{i}"), b.label())
                    .icon(Icon::Frame)
                    .checked(*b == current_bg)
                    .into()
            })
            .collect(),
        _ => PreviewLight::ALL
            .iter()
            .enumerate()
            .map(|(i, l)| {
                MenuEntry::new(format!("light.{i}"), l.label())
                    .icon(Icon::Bolt)
                    .checked(*l == current_light)
                    .into()
            })
            .collect(),
    };
    let rect = {
        let (Some(c), Some(t)) = (
            world.get::<ComputedNode>(chip),
            world.get::<UiGlobalTransform>(chip),
        ) else {
            return;
        };
        screen_rect(c, t)
    };
    menu::open_menu(
        world,
        chip,
        MenuSpec {
            items: Arc::new(items),
            search: false,
        },
        MenuOrigin::Below(rect),
        None,
    );
}

/// An entry of a chip's menu.
pub(crate) fn on_glass_menu(
    ev: On<MenuChosen>,
    chips: Query<&GlassChip>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if chips.get(ev.entity).is_err() {
        return;
    }
    if let Some(i) = ev
        .id
        .strip_prefix("mesh.")
        .and_then(|s| s.parse::<usize>().ok())
        && let Some(s) = PreviewScene::ALL.get(i)
    {
        out.write(InspectorCommand::PreviewScene(*s));
    }
    if let Some(i) = ev
        .id
        .strip_prefix("light.")
        .and_then(|s| s.parse::<usize>().ok())
        && let Some(l) = PreviewLight::ALL.get(i)
    {
        out.write(InspectorCommand::PreviewLight(*l));
    }
    if let Some(i) = ev
        .id
        .strip_prefix("bg.")
        .and_then(|s| s.parse::<usize>().ok())
        && let Some(b) = prism_inspector_core::PreviewBackground::ALL.get(i)
    {
        out.write(InspectorCommand::PreviewBackground(*b));
    }
}
