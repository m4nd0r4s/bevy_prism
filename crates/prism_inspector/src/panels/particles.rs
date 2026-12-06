//! Particles panel on the Details control set (`docs/ux-overhaul-proposal.md` §5.9, session U4,
//! prism-az1.6): lists the registered `ParticleModule` types with their assets and edits the
//! selected asset **live**.
//!
//! The list comes from the type-erased [`ParticleModuleRegistry`] (every
//! `add_particle_module::<M>()`); for the selected asset each field of the schema gets a kit
//! control in a **category** (`#[param(group = "..")]`, else *Parameters*, *Colors*, *Over life*,
//! *Textures*), with its doc comment as the tooltip, a reset arrow where `M::default()` has a
//! value to go back to, and a dot that says whether the value is edited, from the effect's file or
//! from code. Every edit is a write by name into `Assets<M>` (`ModuleEntry::set`), so the next
//! frame's simulation step bakes it into the params uniform: never a pipeline rebuild.
//!
//! | Field | Control |
//! |---|---|
//! | `#[param]` `f32`, `u32`, `i32` | number field (a range draws the fill) |
//! | `#[param]` `LinearRgba` (and `Vec4` with `ui = "color"`) | color field |
//! | `#[param]` `Vec2/3/4` | vector field |
//! | `#[param]` `bool` | switch |
//! | `#[curve]` | [curve editor](crate::widgets::curve_editor) (folds under its row until U11) |
//! | `#[gradient]` | [gradient editor](crate::widgets::gradient_editor) (the same) |
//!
//! A "sweep" switch moves a preview marker along `t` (0 to 1 over two seconds, looping) in every
//! curve and gradient editor, as a particle ages.
//!
//! Values flow through two small steps so the panel never needs the module's type: a read-only
//! system reads the registry and the selected asset into a [`ParticleSnapshot`] resource, and an
//! ordinary system builds and syncs the controls from it (one frame behind: the snapshot is
//! inserted with a command). The controls carry a [`ParticleField`] (module name, asset, field
//! name); one global observer per message answers them.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_inspector_core::{UndoOp, UndoScope, UndoStack};
use prism_material::fields::{MatType, MatValue};
use prism_particles::fields::{
    FieldInfo, FieldType, FieldValue, ModuleEntry, ParticleModuleRegistry,
};

use super::fields::{
    Ctl, FieldRow, FieldSync, Pushed, RowState, RowSync, Tag, color_of, number_of, number_spec,
    vec_of,
};
use super::materials::Part;
use super::{InspectorUi, InspectorUiCommand, Panel, clear, save_as};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, UiPrefs, token};
use crate::widgets::color_picker::ColorChange;
use crate::widgets::curve_editor::{CurveChange, CurveEditor, spawn_curve_editor};
use crate::widgets::gradient_editor::{GradientChange, GradientEditor, spawn_gradient_editor};
use crate::widgets::kit::details::{CategorySpec, DetailsSpec, RowKey, RowSpec};
use crate::widgets::kit::row::RowAction;
use crate::widgets::kit::tooltip::Tooltip;
use crate::widgets::kit::{
    ButtonKind, ChipTone, DetailsPanel, Ellipsis, ItemChip, ItemList, ItemRow, ValueSource,
    spawn_button, spawn_chip, spawn_details_panel, spawn_toggle_field,
};

/// Seconds the preview marker takes to go from `t = 0` to `t = 1`.
pub const SWEEP_SECONDS: f32 = 2.0;

/// The pillar of this panel.
const PILLAR: Pillar = Pillar::Vfx;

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

/// Which module assets differ from where they came from (the "unsaved" marker), refreshed a few
/// times a second and after an edit.
#[derive(Resource, Default, Debug)]
pub struct ParticleDirty {
    /// The fields that differ, per asset (an asset with none is clean).
    pub unsaved: HashMap<UntypedAssetId, Vec<String>>,
    /// The values of a code-built module when the panel first saw it (or when it was saved as): a
    /// module has no file to compare with, so it is dirty against this.
    baselines: HashMap<UntypedAssetId, Vec<(&'static str, FieldValue)>>,
    /// Where a code-built module was saved as.
    pub saved_as: HashMap<UntypedAssetId, String>,
    /// The result of the last save.
    pub status: String,
    /// An edit was made: refresh now.
    stale: bool,
}

impl ParticleDirty {
    /// Has the asset unsaved edits?
    pub fn is_dirty(&self, id: UntypedAssetId) -> bool {
        self.unsaved.get(&id).is_some_and(|u| !u.is_empty())
    }
}

/// What the panel reads each frame (written by a system of the panel).
#[derive(Resource, Default, Debug)]
pub struct ParticleSnapshot {
    /// Every asset of every registered module type.
    pub rows: Vec<ParticleRow>,
    /// The asset `fields`, `entry`, `users` and `unsaved` belong to (the snapshot is one frame
    /// behind a selection).
    pub selected: Option<UntypedAssetId>,
    /// The selected asset's fields and their current values.
    pub fields: Vec<(FieldInfo, Option<FieldValue>)>,
    /// The selected module type's registry entry.
    pub entry: Option<ModuleEntry>,
    /// Who uses the selected asset: `(text, the player or entity to select)`.
    pub users: Vec<(String, Option<Entity>)>,
    /// The selected asset comes from a `.vfx.ron` effect (it is saved with it).
    pub from_file: bool,
    /// The fields of the selected asset that differ from its file or its baseline.
    pub unsaved: Vec<String>,
    /// Live particles of the selected module's types and the budget of their arenas, from
    /// `ParticleDiagnostics`: `(alive, budget)`.
    pub live: Option<(u32, u32)>,
}

/// The header's module name (it carries the `*` of unsaved edits).
#[derive(Component)]
pub struct ParticleHeader;

/// The line with the unsaved fields and the result of the last save.
#[derive(Component)]
pub struct ParticleSaveText;

/// The **Save** or **Save as...** button of the selected module asset.
#[derive(Component, Clone, Copy, Debug)]
pub struct ParticleSaveButton {
    /// The module asset.
    pub asset: UntypedAssetId,
    /// The asset has no file: the button asks for a path.
    pub save_as: bool,
}

/// The sweeping preview marker.
#[derive(Resource, Default, Debug)]
pub struct ParticleSweep {
    /// The marker moves.
    pub on: bool,
}

/// The "sweep the preview marker" switch.
#[derive(Component)]
pub struct SweepCheck;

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
            let mut label = world
                .get_resource::<AssetServer>()
                .and_then(|s| s.get_path(id))
                .map_or_else(|| format!("(code) #{n}"), |p| p.to_string());
            if world
                .get_resource::<ParticleDirty>()
                .is_some_and(|d| d.is_dirty(id))
            {
                label.insert_str(0, "* ");
            }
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
    let users = match (row, world.get_resource::<super::vfx::VfxSnapshot>()) {
        (Some(r), Some(v)) => super::vfx::usage_lines(&v.model, r.id),
        _ => Vec::new(),
    };
    let from_file = row.is_some_and(|r| prism_vfx::save::vfx_of_module(world, r.id).is_some());
    let unsaved = row
        .and_then(|r| world.get_resource::<ParticleDirty>().map(|d| (r.id, d)))
        .and_then(|(id, d)| d.unsaved.get(&id).cloned())
        .unwrap_or_default();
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
    // The numbers of the module's arena types (a derived type is `<module>#<hash>`).
    let live = row.and_then(|r| {
        let d = world.get_resource::<prism_particles::ParticleDiagnostics>()?;
        let mine: Vec<_> = d
            .types
            .iter()
            .filter(|t| t.name == r.module || t.name.starts_with(&format!("{}#", r.module)))
            .collect();
        (!mine.is_empty()).then(|| {
            (
                mine.iter().map(|t| t.alive).sum::<u32>(),
                mine.iter().map(|t| t.budget).sum::<u32>(),
            )
        })
    });
    commands.insert_resource(ParticleSnapshot {
        selected: row.map(|r| r.id),
        rows,
        fields,
        entry,
        users,
        from_file,
        unsaved,
        live,
    });
}

/// The control of field `name` of a particle module asset in the Particles panel, for a script or
/// a test (like [`materials::param_widget`](super::materials::param_widget): it opens the
/// categories when the control is not there, and answers `None` until the next frame).
pub fn particle_widget(world: &mut World, asset: UntypedAssetId, name: &str) -> Option<Entity> {
    let mut q = world.query::<(Entity, &ParticleField)>();
    let found = q
        .iter(world)
        .find(|(_, w)| w.asset == asset && w.name == name)
        .map(|(e, _)| e);
    if found.is_none() {
        super::apply_details(world, super::DetailsCommand::ExpandAll);
    }
    found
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

/// What the panel built.
#[derive(Resource, Default, Debug)]
pub struct ParticlesPanel {
    epoch: u32,
    parts: Option<Parts>,
    key: Option<StructKey>,
    card_key: Option<CardKey>,
    card: Option<CardParts>,
    save_disabled: Option<bool>,
}

#[derive(Clone, Copy, Debug)]
struct Parts {
    card_host: Entity,
    panel: Entity,
}

#[derive(Clone, Copy, Debug)]
struct CardParts {
    unsaved_holder: Entity,
    unsaved_pill: Entity,
    strip: Entity,
    save: Entity,
}

/// What the Details panel was built from.
#[derive(Clone, Debug, PartialEq)]
struct StructKey {
    asset: UntypedAssetId,
    fields: Vec<String>,
}

/// What the header card was built from.
#[derive(Clone, Debug, PartialEq)]
struct CardKey {
    asset: UntypedAssetId,
    module: &'static str,
    from_file: bool,
    users: Vec<String>,
}

/// The line with the live count under the module's name.
#[derive(Component)]
pub struct ParticleStrip;

const TAG_UNSAVED: u32 = 1;

/// The chips of the list: All and Unsaved.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "unsaved",
            label: "Unsaved",
            tag: Some(TAG_UNSAVED),
        },
    ]
}

fn list_rows(snapshot: &ParticleSnapshot) -> Vec<ItemRow> {
    snapshot
        .rows
        .iter()
        .map(|r| {
            let dirty = r.label.starts_with("* ");
            ItemRow {
                label: r.module.to_string(),
                path: r.label.trim_start_matches("* ").to_string(),
                badge: short(r.type_path).to_string(),
                dirty,
                icon: Icon::Vfx,
                tags: if dirty { TAG_UNSAVED } else { 0 },
            }
        })
        .collect()
}

// ---- the schema into categories ------------------------------------------------------------------

fn group_of(info: &FieldInfo) -> String {
    if let Some(g) = info.group {
        return g.trim().to_string();
    }
    match (&info.ty, info.ui) {
        (
            FieldType::Curve | FieldType::CurveVec2 | FieldType::CurveVec3 | FieldType::Gradient,
            _,
        ) => "Over life".into(),
        (FieldType::Param(MatType::Color), _)
        | (FieldType::Param(MatType::Vec4), Some("color")) => "Colors".into(),
        (FieldType::Param(MatType::Texture { .. }), _) => "Textures".into(),
        _ => "Parameters".into(),
    }
}

fn tag_for(module: &'static str, asset: UntypedAssetId, name: &'static str) -> Tag {
    Arc::new(move |commands: &mut Commands, e: Entity| {
        commands.entity(e).try_insert(ParticleField {
            module,
            asset,
            name,
            part: Part::Whole,
        });
    })
}

fn field_row(
    theme: &PrismTheme,
    entry: &ModuleEntry,
    row: &ParticleRow,
    snapshot: &ParticleSnapshot,
    info: &FieldInfo,
    value: Option<&FieldValue>,
) -> Option<(String, RowSpec)> {
    let default_value = entry.default_field(info.name);
    let modified = match (&default_value, value) {
        (Some(d), Some(v)) => d != v,
        _ => false,
    };
    let unsaved = snapshot.unsaved.iter().any(|n| n == info.name);
    let source = Some(if unsaved || modified {
        ValueSource::Overridden
    } else if snapshot.from_file {
        ValueSource::File
    } else if default_value.is_some() {
        ValueSource::Default
    } else {
        ValueSource::Code
    });
    let doc = (!info.doc.is_empty()).then(|| info.doc.to_string());
    let mut r = FieldRow {
        id: info.name.to_string(),
        label: info.name.to_string(),
        doc,
        modified,
        source,
        disabled: None,
        wide: false,
        ctl: Ctl::Number {
            spec: Default::default(),
            value: 0.0,
        },
    };
    let tag = tag_for(row.module, row.id, info.name);
    let default_param = match &default_value {
        Some(FieldValue::Param(v)) => Some(v.clone()),
        _ => None,
    };
    match (&info.ty, value) {
        (FieldType::Curve, Some(FieldValue::Curve(c))) => {
            let c = c.clone();
            let (module, asset, name) = (row.module, row.id, info.name);
            let theme2 = theme.clone();
            r.wide = true;
            r.ctl = Ctl::Custom(Arc::new(move |commands: &mut Commands, slot, _id| {
                let ids = spawn_curve_editor(commands, &theme2, slot, c.clone());
                commands.entity(ids.root).try_insert(ParticleField {
                    module,
                    asset,
                    name,
                    part: Part::Whole,
                });
            }));
        }
        (FieldType::Gradient, Some(FieldValue::Gradient(g))) => {
            let g = g.clone();
            let (module, asset, name) = (row.module, row.id, info.name);
            let theme2 = theme.clone();
            r.wide = true;
            r.ctl = Ctl::Custom(Arc::new(move |commands: &mut Commands, slot, _id| {
                let ids = spawn_gradient_editor(commands, &theme2, slot, g.clone());
                commands.entity(ids.root).try_insert(ParticleField {
                    module,
                    asset,
                    name,
                    part: Part::Whole,
                });
            }));
        }
        (
            FieldType::Param(ty @ (MatType::F32 | MatType::U32 | MatType::I32)),
            Some(FieldValue::Param(v)),
        ) => {
            let spec = number_spec(
                ty,
                info.range,
                info.ui == Some("drag"),
                default_param.as_ref().and_then(number_of),
                PILLAR,
            );
            r.ctl = Ctl::Number {
                spec,
                value: number_of(v).unwrap_or(0.0),
            };
        }
        (FieldType::Param(ty @ (MatType::Color | MatType::Vec4)), Some(FieldValue::Param(v)))
            if *ty == MatType::Color || info.ui == Some("color") =>
        {
            r.ctl = Ctl::Color {
                value: color_of(v).unwrap_or(LinearRgba::BLACK),
                default: default_param.as_ref().and_then(color_of),
            };
        }
        (
            FieldType::Param(MatType::Vec2 | MatType::Vec3 | MatType::Vec4),
            Some(FieldValue::Param(v)),
        ) => {
            let (value, n) = vec_of(v)?;
            r.ctl = Ctl::Vector {
                n,
                spec: number_spec(
                    &MatType::F32,
                    info.range,
                    info.ui == Some("drag"),
                    None,
                    PILLAR,
                ),
                value,
                default: default_param.as_ref().and_then(vec_of).map(|d| d.0),
            };
        }
        (FieldType::Param(MatType::Bool), Some(FieldValue::Param(MatValue::Bool(b)))) => {
            r.ctl = Ctl::Toggle {
                value: *b,
                default: match default_param {
                    Some(MatValue::Bool(d)) => Some(d),
                    _ => None,
                },
            };
        }
        (_, v) => {
            // A struct, a vector curve, a texture: read-only here (edited in the `.vfx.ron`).
            let text = match v {
                Some(FieldValue::Param(MatValue::Texture(t))) => t
                    .as_ref()
                    .and_then(|h| h.path().map(ToString::to_string))
                    .unwrap_or_else(|| "(no texture)".into()),
                _ => describe(&info.ty),
            };
            r.disabled = Some("Edited in the .vfx.ron".to_string());
            r.modified = false;
            let theme2 = theme.clone();
            r.ctl = Ctl::Custom(Arc::new(
                move |c: &mut Commands, slot: Entity, _id: &str| {
                    c.spawn((
                        Text::new(text.clone()),
                        theme2.text(TextRole::MonoSmall),
                        TextColor(theme2.color(token::TEXT_SECONDARY)),
                        Ellipsis::new(text.clone()),
                        TextLayout {
                            linebreak: LineBreak::NoWrap,
                            ..default()
                        },
                        Node {
                            min_width: Val::Px(0.0),
                            flex_grow: 1.0,
                            ..default()
                        },
                        ChildOf(slot),
                    ));
                },
            ));
        }
    }
    let group = group_of(info);
    Some((group, r.spec(theme, tag)))
}

fn describe(ty: &FieldType) -> String {
    match ty {
        FieldType::Struct { name, members } => format!(
            "{name} ({})",
            members
                .iter()
                .map(|m| m.name)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        t => t.describe().to_string(),
    }
}

fn details_spec(
    theme: &PrismTheme,
    row: &ParticleRow,
    entry: &ModuleEntry,
    snapshot: &ParticleSnapshot,
) -> Arc<DetailsSpec> {
    let mut by_group: Vec<(String, Vec<RowSpec>)> = Vec::new();
    for (info, value) in &snapshot.fields {
        let Some((group, spec)) = field_row(theme, entry, row, snapshot, info, value.as_ref())
        else {
            continue;
        };
        match by_group
            .iter_mut()
            .find(|(g, _)| g.eq_ignore_ascii_case(&group))
        {
            Some((_, rows)) => rows.push(spec),
            None => by_group.push((group, vec![spec])),
        }
    }
    let rank = |g: &str| match g.to_ascii_lowercase().as_str() {
        "parameters" => 0,
        "colors" => 2,
        "over life" => 3,
        "textures" => 4,
        _ => 1,
    };
    by_group.sort_by_key(|(g, _)| rank(g));
    Arc::new(DetailsSpec {
        key: format!("particles.{}", row.module),
        pillar: PILLAR,
        categories: by_group
            .into_iter()
            .map(|(title, rows)| CategorySpec {
                id: title.to_lowercase().replace(' ', "_"),
                title,
                rows,
                advanced: Vec::new(),
            })
            .collect(),
    })
}

// ---- the header card -----------------------------------------------------------------------------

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

fn build_card(
    commands: &mut Commands,
    theme: &PrismTheme,
    host: Entity,
    row: &ParticleRow,
    entry: &ModuleEntry,
    snapshot: &ParticleSnapshot,
) -> CardParts {
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(10.0), Val::Px(10.0)),
                ..default()
            },
            ChildOf(host),
            Name::new("particles card"),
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
            ChildOf(card),
        ))
        .id();
    let header = line_text(
        commands,
        theme,
        title,
        row.module,
        TextRole::Title,
        token::TEXT_PRIMARY,
    );
    commands.entity(header).try_insert(ParticleHeader);
    let unsaved_holder = commands
        .spawn((
            Node {
                display: Display::None,
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(title),
        ))
        .id();
    let unsaved_pill = spawn_chip(
        commands,
        theme,
        unsaved_holder,
        "unsaved",
        ChipTone::Warn,
        None,
    );
    line_text(
        commands,
        theme,
        card,
        &format!("{} · {}", row.type_path, entry.info.shader),
        TextRole::MonoSmall,
        token::TEXT_TERTIARY,
    );
    let file = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            ChildOf(card),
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
        row.label.trim_start_matches("* "),
        TextRole::MonoSmall,
        token::TEXT_SECONDARY,
    );
    // The live count and cost strip.
    let strip = line_text(
        commands,
        theme,
        card,
        &strip_text(entry, snapshot),
        TextRole::Small,
        token::TEXT_SECONDARY,
    );
    commands.entity(strip).try_insert(ParticleStrip);
    // The buttons and the sweep switch.
    let buttons = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                row_gap: Val::Px(6.0),
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            ChildOf(card),
        ))
        .id();
    let save_as = !snapshot.from_file;
    let label = if save_as { "Save as…" } else { "Save" };
    let save = spawn_button(
        commands,
        theme,
        buttons,
        "particles.save",
        label,
        Some(Icon::Save),
        (!save_as).then_some("⌘S"),
        ButtonKind::Primary,
        PILLAR,
    );
    commands.entity(save).try_insert((
        ParticleSaveButton {
            asset: row.id,
            save_as,
        },
        Tooltip::new(label).body(if save_as {
            "Asks where to write a .vfx.ron for this module".to_string()
        } else {
            "Writes the effect's file".to_string()
        }),
    ));
    let sweep = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                margin: UiRect::left(Val::Px(4.0)),
                ..default()
            },
            ChildOf(buttons),
        ))
        .id();
    let toggle = spawn_toggle_field(
        commands,
        theme,
        sweep,
        "particles.sweep",
        false,
        None,
        PILLAR,
    );
    commands.entity(toggle).try_insert((
        SweepCheck,
        Tooltip::new("Sweep the preview marker")
            .body("Moves a marker along the life fraction t in every curve and gradient."),
    ));
    commands.spawn((
        Text::new("Sweep marker"),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        ChildOf(sweep),
    ));
    // What the last save said, and which fields are unsaved.
    commands.spawn((
        Text::new(""),
        ParticleSaveText,
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
        Node {
            width: Val::Percent(100.0),
            min_width: Val::Px(0.0),
            margin: UiRect::top(Val::Px(4.0)),
            ..default()
        },
        ChildOf(card),
    ));
    // Used by: a count badge and a Select per player.
    if !snapshot.users.is_empty() {
        let used = commands
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    margin: UiRect::top(Val::Px(6.0)),
                    ..default()
                },
                ChildOf(card),
            ))
            .id();
        commands.spawn((
            Text::new("USED BY"),
            theme.text(TextRole::CaptionStrong),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            ChildOf(used),
        ));
        spawn_chip(
            commands,
            theme,
            used,
            &snapshot.users.len().to_string(),
            ChipTone::Neutral,
            None,
        );
        for (l, who) in &snapshot.users {
            let u = commands
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        min_width: Val::Px(0.0),
                        ..default()
                    },
                    ChildOf(card),
                ))
                .id();
            line_text(
                commands,
                theme,
                u,
                l,
                TextRole::MonoSmall,
                token::TEXT_SECONDARY,
            );
            if let Some(w) = *who {
                let b = spawn_button(
                    commands,
                    theme,
                    u,
                    format!("particles.used.{}", w.index()),
                    "Select",
                    None,
                    None,
                    ButtonKind::Ghost,
                    PILLAR,
                );
                commands.entity(b).try_insert(SelectUser(w));
            }
        }
    }
    CardParts {
        unsaved_holder,
        unsaved_pill,
        strip,
        save,
    }
}

/// The "Select" of a player in the "used by" list: opens it in the VFX panel.
#[derive(Component, Clone, Copy, Debug)]
pub struct SelectUser(pub Entity);

fn strip_text(entry: &ModuleEntry, snapshot: &ParticleSnapshot) -> String {
    let cap = thousands(entry.info.capacity as u64);
    match snapshot.live {
        Some((alive, _)) => format!("{cap} capacity · {} live", thousands(u64::from(alive))),
        None => format!("{cap} capacity"),
    }
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn short(t: &str) -> &str {
    t.rsplit("::").next().unwrap_or(t)
}

// ---- systems -------------------------------------------------------------------------------------

/// Builds and updates the panel's structure: the list, the card, the Details panel.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    snapshot: Res<ParticleSnapshot>,
    theme: Res<PrismTheme>,
    prefs: Res<UiPrefs>,
    mut st: ResMut<ParticlesPanel>,
    mut lists: Query<&mut ItemList>,
    mut panels: Query<&mut DetailsPanel>,
    children: Query<&Children>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Particles), ui.details(Panel::Particles))
    else {
        return;
    };
    let mut epoch = st.epoch;
    if ui.rebuilt(Panel::Particles, &mut epoch) {
        let st = st.bypass_change_detection();
        st.epoch = epoch;
        st.parts = None;
        st.key = None;
        st.card_key = None;
        st.card = None;
    }
    // Only write when it changes: a `ResMut` write marks `InspectorUi` changed, and other panels
    // rebuild themselves on that.
    let valid = ui
        .particle
        .is_some_and(|id| snapshot.rows.iter().any(|r| r.id == id));
    let first = snapshot.rows.first().map(|r| r.id);
    if !valid && ui.particle != first {
        ui.particle = first;
    }
    let selected = ui
        .particle
        .and_then(|id| snapshot.rows.iter().position(|r| r.id == id));
    if let Ok(mut l) = lists.get_mut(list) {
        l.pillar = PILLAR;
        l.set(&list_rows(&snapshot), selected);
    }
    let row = selected.and_then(|i| snapshot.rows.get(i));
    let (Some(row), Some(entry)) = (row, &snapshot.entry) else {
        // Nothing registered: the page's empty state (§6.1) says what to do.
        if st.parts.is_some() {
            clear(&mut commands, &children, detail);
            let st = st.bypass_change_detection();
            st.parts = None;
            st.key = None;
            st.card_key = None;
        }
        return;
    };
    // The snapshot is one frame behind a selection: its fields are for another asset until it
    // catches up.
    if snapshot.selected != Some(row.id) {
        return;
    }
    let key = StructKey {
        asset: row.id,
        fields: snapshot
            .fields
            .iter()
            .map(|(f, _)| format!("{}:{:?}:{}", f.name, f.ty, f.group.unwrap_or("")))
            .collect(),
    };
    let card_key = CardKey {
        asset: row.id,
        module: row.module,
        from_file: snapshot.from_file,
        users: snapshot.users.iter().map(|u| u.0.clone()).collect(),
    };
    if st.parts.is_none() {
        clear(&mut commands, &children, detail);
        let card_host = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                ChildOf(detail),
                Name::new("particles card host"),
            ))
            .id();
        let panel = spawn_details_panel(
            &mut commands,
            &theme,
            detail,
            "particles.details",
            details_spec(&theme, row, entry, &snapshot),
            &prefs,
        );
        let card = build_card(&mut commands, &theme, card_host, row, entry, &snapshot);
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
        p.set_spec(details_spec(&theme, row, entry, &snapshot), &prefs);
        st.bypass_change_detection().key = Some(key);
    }
    if st.card_key.as_ref() != Some(&card_key) {
        clear(&mut commands, &children, parts.card_host);
        let card = build_card(
            &mut commands,
            &theme,
            parts.card_host,
            row,
            entry,
            &snapshot,
        );
        let st = st.bypass_change_detection();
        st.card_key = Some(card_key);
        st.card = Some(card);
        st.save_disabled = None;
    }
}

/// The queries the header card's sync reads and writes.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct CardQueries<'w, 's> {
    chips: Query<'w, 's, &'static crate::widgets::kit::Chip>,
    texts: ParamSet<
        'w,
        's,
        (
            Query<'w, 's, &'static mut Text>,
            Query<'w, 's, (&'static mut Text, &'static mut Ellipsis), With<ParticleHeader>>,
            Query<'w, 's, &'static mut Text, With<ParticleSaveText>>,
            Query<'w, 's, (&'static mut Text, &'static mut Ellipsis), With<ParticleStrip>>,
        ),
    >,
    nodes: Query<'w, 's, &'static mut Node>,
    buttons: Query<'w, 's, &'static ParticleSaveButton>,
    sweeps: Query<'w, 's, Entity, With<SweepCheck>>,
}

/// Model values into the live rows and the card, every frame, without fighting a drag.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    snapshot: Res<ParticleSnapshot>,
    dirty: Res<ParticleDirty>,
    sweep: Res<ParticleSweep>,
    time: Res<Time<Real>>,
    mut st: ResMut<ParticlesPanel>,
    mut fields: FieldSync,
    mut rows: RowSync,
    widgets: Query<(Entity, &ParticleField)>,
    mut curves: Query<(&ParticleField, &mut CurveEditor)>,
    mut gradients: Query<(&ParticleField, &mut GradientEditor)>,
    mut cq: CardQueries,
) {
    if ui.panel != Panel::Particles || st.parts.is_none() {
        return;
    }
    let Some(row) = ui
        .particle
        .and_then(|id| snapshot.rows.iter().find(|r| r.id == id))
        .or(snapshot.rows.first())
    else {
        return;
    };
    // Values.
    for (info, value) in &snapshot.fields {
        let Some(value) = value else { continue };
        for (e, _w) in widgets
            .iter()
            .filter(|(_, w)| w.name == info.name && w.asset == row.id)
        {
            let v = match value {
                FieldValue::Param(MatValue::Bool(b)) => Some(Pushed::Toggle(*b)),
                FieldValue::Param(v)
                    if matches!(info.ty, FieldType::Param(MatType::Color))
                        || info.ui == Some("color") =>
                {
                    color_of(v).map(Pushed::Color)
                }
                FieldValue::Param(v) => match &info.ty {
                    FieldType::Param(MatType::F32 | MatType::U32 | MatType::I32) => {
                        number_of(v).map(Pushed::Number)
                    }
                    _ => vec_of(v).map(|v| Pushed::Vector(v.0)),
                },
                _ => None,
            };
            if let Some(v) = v {
                fields.push(e, &v);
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
    // Rows: modified, and where the value comes from.
    if let Some(entry) = &snapshot.entry {
        let mut states: HashMap<String, RowState> = HashMap::new();
        for (info, value) in &snapshot.fields {
            let default = entry.default_field(info.name);
            let modified = match (&default, value) {
                (Some(d), Some(v)) => d != v,
                _ => false,
            };
            let editable = matches!(
                info.ty,
                FieldType::Curve
                    | FieldType::Gradient
                    | FieldType::Param(
                        MatType::F32
                            | MatType::U32
                            | MatType::I32
                            | MatType::Color
                            | MatType::Vec2
                            | MatType::Vec3
                            | MatType::Vec4
                            | MatType::Bool
                    )
            );
            let unsaved = snapshot.unsaved.iter().any(|n| n == info.name);
            states.insert(
                info.name.to_string(),
                RowState {
                    modified: editable && modified,
                    source: Some(if unsaved || modified {
                        ValueSource::Overridden
                    } else if snapshot.from_file {
                        ValueSource::File
                    } else if default.is_some() {
                        ValueSource::Default
                    } else {
                        ValueSource::Code
                    }),
                    disabled: (!editable).then(|| "Edited in the .vfx.ron".to_string()),
                    file: None,
                },
            );
        }
        rows.apply(&states);
    }
    // The sweep switch follows the resource (a command can toggle it).
    for e in &cq.sweeps {
        fields.push(e, &Pushed::Toggle(sweep.on));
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
    // The card: unsaved chip, strip, the line with the save status, the Save button.
    let Some(card) = st.card else { return };
    let is_dirty = dirty.is_dirty(row.id);
    if let Ok(mut n) = cq.nodes.get_mut(card.unsaved_holder) {
        let want = if is_dirty {
            Display::Flex
        } else {
            Display::None
        };
        if n.display != want {
            n.display = want;
        }
    }
    if let Ok(chip) = cq.chips.get(card.unsaved_pill)
        && let Ok(mut t) = cq.texts.p0().get_mut(chip.label)
    {
        let want = format!(
            "{} unsaved",
            snapshot.unsaved.len().max(usize::from(is_dirty))
        );
        if t.0 != want {
            t.0 = want;
        }
    }
    if let Some(entry) = &snapshot.entry {
        let want = strip_text(entry, &snapshot);
        if let Ok((mut t, mut e)) = cq.texts.p3().get_mut(card.strip)
            && e.full != want
        {
            e.set(&want);
            t.0 = want;
        }
    }
    {
        let mut save = cq.texts.p2();
        if let Ok(mut t) = save.single_mut() {
            let s = if !snapshot.unsaved.is_empty() {
                format!("Unsaved: {}", snapshot.unsaved.join(", "))
            } else if let Some(p) = dirty.saved_as.get(&row.id) {
                format!("Saved as {p}")
            } else if snapshot.from_file {
                "Saved: the effect's file is what this module plays".to_string()
            } else {
                "Built in code: Save as… writes a .vfx.ron".to_string()
            };
            if t.0 != s {
                t.0 = s;
            }
        }
    }
    // Save is gray while nothing is unsaved (Save as… is always there).
    if let Ok(b) = cq.buttons.get(card.save) {
        let disabled = !b.save_as && !is_dirty;
        if st.save_disabled != Some(disabled) {
            st.bypass_change_detection().save_disabled = Some(disabled);
            if disabled {
                commands.entity(card.save).try_insert(InteractionDisabled);
            } else {
                commands
                    .entity(card.save)
                    .try_remove::<InteractionDisabled>();
            }
        }
    }
    // The module's name in the header (the `*` of old moved into the chip and the dot).
    if let Ok((mut t, mut e)) = cq.texts.p1().single_mut()
        && e.full != row.module
    {
        e.set(row.module);
        t.0 = row.module.to_string();
    }
}

// ---- messages from the controls -------------------------------------------------------------------

/// Writes `value` into the field by name (the registry erases the module type) and records the
/// undo step (`Set embers.size`; a drag is one step, `is_final` ends it).
fn write(commands: &mut Commands, w: &ParticleField, value: FieldValue, is_final: bool) {
    write_as(commands, w, value, is_final, false, true);
}

fn write_as(
    commands: &mut Commands,
    w: &ParticleField,
    value: FieldValue,
    is_final: bool,
    reset: bool,
    record: bool,
) {
    let (module, asset, name) = (w.module, w.asset, w.name);
    commands.queue(move |world: &mut World| {
        let Some(entry) = world
            .get_resource::<ParticleModuleRegistry>()
            .and_then(|r| r.find(module))
            .cloned()
        else {
            return;
        };
        let reset = reset || entry.default_field(name).as_ref() == Some(&value);
        let scope = UndoScope::Particle(asset);
        let key = format!("{asset:?}/{name}");
        let continuing = record
            && world
                .get_resource::<UndoStack>()
                .is_some_and(|s| s.gesture_open(&scope, &key));
        let old = if continuing || !record {
            None
        } else {
            entry.get(world, asset, name)
        };
        match entry.set(world, asset, name, &value) {
            Ok(prism_material::fields::Changed::Yes) if record && (old.is_some() || continuing) => {
                if let Some(mut stack) = world.get_resource_mut::<UndoStack>() {
                    let label = format!("{} {module}.{name}", if reset { "Reset" } else { "Set" });
                    let prev = old.unwrap_or_else(|| value.clone());
                    let (e1, e2) = (entry.clone(), entry.clone());
                    let (v2, k) = (value.clone(), key);
                    let undo: UndoOp = Arc::new(move |w| {
                        let _ = e1.set(w, asset, name, &prev);
                        mark_stale(w);
                    });
                    let redo: UndoOp = Arc::new(move |w| {
                        let _ = e2.set(w, asset, name, &v2);
                        mark_stale(w);
                    });
                    stack.record_gesture(scope, Some(k), label, undo, redo, is_final);
                }
            }
            Ok(_) => {
                if is_final
                    && record
                    && let Some(mut s) = world.get_resource_mut::<UndoStack>()
                {
                    s.end_gesture(&scope);
                }
            }
            Err(e) => warn!("Particles panel: {module}.{name}: {e}"),
        }
        mark_stale(world);
    });
}

fn mark_stale(world: &mut World) {
    if let Some(mut d) = world.get_resource_mut::<ParticleDirty>() {
        d.stale = true;
    }
}

fn type_of(snapshot: &ParticleSnapshot, w: &ParticleField) -> Option<FieldType> {
    snapshot
        .fields
        .iter()
        .find(|(f, _)| f.name == w.name)
        .map(|(f, _)| f.ty.clone())
}

/// A number field changed.
pub(crate) fn on_number(
    ev: On<ValueChange<f32>>,
    fields: Query<&ParticleField>,
    snapshot: Res<ParticleSnapshot>,
    mut commands: Commands,
) {
    let Ok(w) = fields.get(ev.source) else { return };
    let value = match type_of(&snapshot, w) {
        Some(FieldType::Param(MatType::U32)) => MatValue::U32(ev.value.max(0.0).round() as u32),
        Some(FieldType::Param(MatType::I32)) => MatValue::I32(ev.value.round() as i32),
        _ => MatValue::F32(ev.value),
    };
    write(&mut commands, w, FieldValue::Param(value), ev.is_final);
}

/// A vector field changed.
pub(crate) fn on_vector(
    ev: On<ValueChange<Vec4>>,
    fields: Query<&ParticleField>,
    snapshot: Res<ParticleSnapshot>,
    mut commands: Commands,
) {
    let Ok(w) = fields.get(ev.source) else { return };
    let v = ev.value;
    let value = match type_of(&snapshot, w) {
        Some(FieldType::Param(MatType::Vec2)) => MatValue::Vec2(v.truncate().truncate()),
        Some(FieldType::Param(MatType::Vec3)) => MatValue::Vec3(v.truncate()),
        _ => MatValue::Vec4(v),
    };
    write(&mut commands, w, FieldValue::Param(value), ev.is_final);
}

/// A color field changed.
pub(crate) fn on_color(
    ev: On<ColorChange>,
    fields: Query<&ParticleField>,
    snapshot: Res<ParticleSnapshot>,
    mut commands: Commands,
) {
    let Ok(w) = fields.get(ev.entity) else { return };
    let value = if type_of(&snapshot, w) == Some(FieldType::Param(MatType::Vec4)) {
        MatValue::Vec4(ev.value.to_vec4())
    } else {
        MatValue::Color(ev.value)
    };
    write(&mut commands, w, FieldValue::Param(value), ev.is_final);
}

/// A switch of a `bool` field changed.
pub(crate) fn on_toggle(
    ev: On<ValueChange<bool>>,
    fields: Query<&ParticleField>,
    mut commands: Commands,
) {
    if let Ok(w) = fields.get(ev.source) {
        write(
            &mut commands,
            w,
            FieldValue::Param(MatValue::Bool(ev.value)),
            true,
        );
    }
}

/// The sweep switch.
pub(crate) fn on_sweep(
    ev: On<ValueChange<bool>>,
    marks: Query<(), With<SweepCheck>>,
    mut sweep: ResMut<ParticleSweep>,
) {
    if marks.contains(ev.source) {
        sweep.on = ev.value;
    }
}

pub(crate) fn on_curve(ev: On<CurveChange>, fields: Query<&ParticleField>, mut commands: Commands) {
    if let Ok(w) = fields.get(ev.entity) {
        let value = FieldValue::Curve(ev.curve.clone());
        write_as(&mut commands, w, value, ev.is_final, false, !ev.restored);
    }
}

pub(crate) fn on_gradient(
    ev: On<GradientChange>,
    fields: Query<&ParticleField>,
    mut commands: Commands,
) {
    if let Ok(w) = fields.get(ev.entity) {
        let value = FieldValue::Gradient(ev.gradient.clone());
        write_as(&mut commands, w, value, ev.is_final, false, !ev.restored);
    }
}

/// The reset arrow and the menu's *Reset to default* on a curve or a gradient (the editors are not
/// kit fields): writes `M::default()`'s value.
pub(crate) fn on_row_reset(
    ev: On<RowAction>,
    keys: Query<&RowKey>,
    snapshot: Res<ParticleSnapshot>,
    ui: Res<InspectorUi>,
    mut commands: Commands,
) {
    if ev.id != "reset" {
        return;
    }
    let (Ok(key), Some(entry), Some(asset)) = (keys.get(ev.entity), &snapshot.entry, ui.particle)
    else {
        return;
    };
    let Some((info, _)) = snapshot.fields.iter().find(|(f, _)| f.name == key.0) else {
        return;
    };
    let Some(default) = entry.default_field(info.name) else {
        return;
    };
    let w = ParticleField {
        module: entry.name,
        asset,
        name: info.name,
        part: Part::Whole,
    };
    write_as(&mut commands, &w, default, true, true, true);
}

/// "Select" in the used-by list: shows the player in the VFX panel.
pub(crate) fn on_select_user(
    ev: On<Activate>,
    users: Query<&SelectUser>,
    mut out: MessageWriter<InspectorUiCommand>,
) {
    if let Ok(u) = users.get(ev.entity) {
        out.write(InspectorUiCommand::SelectVfx(u.0));
        out.write(InspectorUiCommand::Show(Panel::Vfx));
    }
}

/// Refreshes which assets are unsaved, a few times a second and right after an edit.
pub(crate) fn refresh_dirty(world: &mut World, mut frame: Local<u32>) {
    *frame += 1;
    let stale = world
        .get_resource::<ParticleDirty>()
        .is_some_and(|d| d.stale);
    if !stale && !(*frame).is_multiple_of(12) {
        return;
    }
    let Some(registry) = world.get_resource::<ParticleModuleRegistry>().cloned() else {
        return;
    };
    let mut unsaved: HashMap<UntypedAssetId, Vec<String>> = HashMap::new();
    let mut seen: Vec<(UntypedAssetId, Vec<(&'static str, FieldValue)>)> = Vec::new();
    for entry in registry.entries() {
        for id in entry.assets(world) {
            if let Some(fields) = prism_vfx::save::unsaved_fields_of(world, id) {
                if !fields.is_empty() {
                    unsaved.insert(id, fields);
                }
                continue;
            }
            // A module built in code: against what it was when the panel first saw it.
            let now: Vec<(&'static str, FieldValue)> = entry
                .fields
                .iter()
                .filter_map(|f| entry.get(world, id, f.name).map(|v| (f.name, v)))
                .collect();
            seen.push((id, now));
        }
    }
    let mut d = world.get_resource_or_init::<ParticleDirty>();
    for (id, now) in seen {
        let base = d.baselines.entry(id).or_insert_with(|| now.clone());
        let changed: Vec<String> = now
            .iter()
            .filter(|(n, v)| {
                base.iter()
                    .find(|(bn, _)| bn == n)
                    .is_some_and(|(_, bv)| bv != v)
            })
            .map(|(n, _)| (*n).to_string())
            .collect();
        if !changed.is_empty() {
            unsaved.insert(id, changed);
        }
    }
    d.stale = false;
    if d.unsaved != unsaved {
        d.unsaved = unsaved;
    }
}

fn on_save(
    ev: On<Activate>,
    buttons: Query<&ParticleSaveButton>,
    dialogs: Query<Entity, With<save_as::SaveAsDialog>>,
    fonts: Res<PrismTheme>,
    snapshot: Res<ParticleSnapshot>,
    mut commands: Commands,
) {
    let Ok(b) = buttons.get(ev.entity).copied() else {
        return;
    };
    if b.save_as {
        let name = snapshot
            .rows
            .iter()
            .find(|r| r.id == b.asset)
            .map_or("module", |r| r.module);
        let default_path = format!("vfx/{name}_saved{}", save_as::VFX_EXT);
        save_as::open(
            &mut commands,
            &fonts,
            &dialogs,
            b.asset,
            &default_path,
            save_as::SaveKind::VfxModule,
        );
    } else {
        commands.queue(move |world: &mut World| save_in_place(world, b.asset));
    }
}

/// **Save**: writes the module's effect file ([`prism_vfx::save::save_vfx`]).
pub fn save_in_place(world: &mut World, asset: UntypedAssetId) {
    let status = match prism_vfx::save::vfx_of_module(world, asset) {
        None => "this module has no file: use Save as...".to_string(),
        Some((id, _)) => match prism_vfx::save::save_vfx(world, id) {
            Ok(r) if r.written.is_empty() => format!("{}: nothing to save", r.path),
            Ok(r) => format!("saved {}: {}", r.path, r.written.join(", ")),
            Err(e) => format!("save failed: {e}"),
        },
    };
    info!("Particles panel: {status}");
    crate::shell::notify::status_toast(world, "Particles", &status);
    let mut d = world.get_resource_or_init::<ParticleDirty>();
    d.status = status;
    d.stale = true;
}

/// **Save as**: writes a code-built module to a new `.vfx.ron` ([`prism_vfx::save::save_module_as`])
/// and takes the saved values as the new baseline (no longer unsaved).
pub fn save_module_as_path(world: &mut World, asset: UntypedAssetId, path: String) {
    let status = match prism_vfx::save::save_module_as(world, asset, path.clone()) {
        Ok(r) => {
            // The values written are the baseline now.
            if let Some(registry) = world.get_resource::<ParticleModuleRegistry>().cloned()
                && let Some(entry) = registry
                    .entries()
                    .iter()
                    .find(|e| e.assets(world).contains(&asset))
            {
                let now: Vec<(&'static str, FieldValue)> = entry
                    .fields
                    .iter()
                    .filter_map(|f| entry.get(world, asset, f.name).map(|v| (f.name, v)))
                    .collect();
                let mut d = world.get_resource_or_init::<ParticleDirty>();
                d.baselines.insert(asset, now);
                d.saved_as.insert(asset, r.path.to_string());
            }
            format!("saved as {}", r.path)
        }
        Err(e) => format!("save as failed: {e}"),
    };
    info!("Particles panel: {status}");
    crate::shell::notify::status_toast(world, "Particles", &status);
    let mut d = world.get_resource_or_init::<ParticleDirty>();
    d.status = status;
    d.stale = true;
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ParticleDirty>()
        .init_resource::<ParticleSnapshot>()
        .init_resource::<ParticleSweep>()
        .init_resource::<ParticlesPanel>()
        .add_observer(on_number)
        .add_observer(on_vector)
        .add_observer(on_color)
        .add_observer(on_toggle)
        .add_observer(on_sweep)
        .add_observer(on_curve)
        .add_observer(on_gradient)
        .add_observer(on_row_reset)
        .add_observer(on_select_user)
        .add_observer(on_save);
}
