//! "Save as" path dialog (prism-0cz.25): a modal box with an editable path (a Feathers text
//! input), a line saying whether the file already exists, and Save / Cancel. It replaces the fixed
//! `materials/<name>_inspector.mat.ron` of v0.4: the path is only a default now.
//!
//! The dialog sends [`InspectorCommand::SaveAs`] with the typed path (`.mat.ron` is appended when
//! missing) and closes. `Esc` and Cancel close it without saving. It is a root UI node above the
//! inspector panels (`GlobalZIndex`), so it also covers the scene while open.

use bevy::asset::UntypedAssetId;
use bevy::feathers::theme::ThemeBackgroundColor;
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use prism_asset::MatSaveStore;
use prism_inspector_core::InspectorCommand;

use crate::theme::token;
use crate::widgets::controls::{button, text_input};
use crate::widgets::style::{InspectorFonts, TextStyle, bg, border, column, row, text};

/// Extension every saved material has.
pub const MAT_EXT: &str = ".mat.ron";
/// Extension of a saved particle module (a one-emitter `.vfx.ron`).
pub const VFX_EXT: &str = ".vfx.ron";
/// Extension of a saved shader graph.
pub const GRAPH_EXT: &str = ".pgraph";

/// What the dialog saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveKind {
    /// A material (`.mat.ron`).
    Material,
    /// A particle module built in code (a `.vfx.ron`, `prism_vfx::save::save_module_as`).
    VfxModule,
    /// The open shader graph, written to a new path (a `.pgraph`).
    Graph,
    /// A new, empty shader graph at that path (a `.pgraph`).
    NewGraph,
}

impl SaveKind {
    fn ext(self) -> &'static str {
        match self {
            Self::Material => MAT_EXT,
            Self::VfxModule => VFX_EXT,
            Self::Graph | Self::NewGraph => GRAPH_EXT,
        }
    }
}

/// The dialog (root entity).
#[derive(Component, Clone, Debug)]
pub struct SaveAsDialog {
    /// The material (or module asset) being saved.
    pub material: UntypedAssetId,
    /// What it is.
    pub kind: SaveKind,
}

/// The path field (the entity with `EditableText`).
#[derive(Component, Clone, Copy, Debug)]
pub struct SavePathInput(pub Entity);

/// The line under the field (exists / will be created / error).
#[derive(Component)]
pub struct SavePathStatus;

/// The dialog's Save button.
#[derive(Component)]
pub struct SaveAsConfirm;

/// The dialog's Cancel button.
#[derive(Component)]
pub struct SaveAsCancel;

/// The asset path to write for what the user typed: trimmed, `.mat.ron` appended when missing.
/// `None` when the field is empty.
pub fn normalize_path(typed: &str) -> Option<String> {
    normalize_path_for(SaveKind::Material, typed)
}

/// [`normalize_path`] for any [`SaveKind`] (its extension is appended when missing).
pub fn normalize_path_for(kind: SaveKind, typed: &str) -> Option<String> {
    let ext = kind.ext();
    let t = typed.trim().trim_start_matches('/');
    if t.is_empty() || t == ext {
        return None;
    }
    Some(if t.ends_with(ext) {
        t.to_string()
    } else {
        format!("{t}{ext}")
    })
}

/// Opens the dialog for `material` with `default_path` in the field. Only one at a time: another
/// open dialog is replaced.
pub fn open(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    existing: &Query<Entity, With<SaveAsDialog>>,
    material: UntypedAssetId,
    default_path: &str,
    kind: SaveKind,
) -> Entity {
    for e in existing.iter() {
        commands.entity(e).despawn();
    }
    spawn_dialog(commands, fonts, material, default_path, kind)
}

/// The dialog itself (the caller has removed any other).
pub fn spawn_dialog(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    material: UntypedAssetId,
    default_path: &str,
    kind: SaveKind,
) -> Entity {
    let barrier = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            ThemeBackgroundColor(token::SCRIM),
            // Above the inspector (1000) and the Feathers menu layer.
            GlobalZIndex(crate::theme::layer::DIALOG),
            SaveAsDialog { material, kind },
            Name::new("prism_inspector: save as dialog"),
        ))
        .id();
    let boxed = commands
        .spawn((
            Node {
                width: Val::Px(440.0),
                padding: UiRect::all(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..column(8.0)
            },
            bg(tokens::DIALOG_BG),
            border(tokens::DIALOG_BORDER),
            ChildOf(barrier),
        ))
        .id();
    commands.spawn((
        text(
            fonts,
            match kind {
                SaveKind::Material => "Save material as",
                SaveKind::VfxModule => "Save module as",
                SaveKind::Graph => "Save graph as",
                SaveKind::NewGraph => "New graph",
            },
            TextStyle::Header,
        ),
        ChildOf(boxed),
    ));
    commands.spawn((
        text(
            fonts,
            format!(
                "Asset path (relative to assets/); `{}` is added if missing",
                kind.ext()
            ),
            TextStyle::Dim,
        ),
        ChildOf(boxed),
    ));
    let input = text_input(commands, boxed, default_path);
    commands.entity(barrier).insert(SavePathInput(input));
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        SavePathStatus,
        ChildOf(boxed),
    ));
    let buttons = commands
        .spawn((
            Node {
                justify_content: JustifyContent::FlexEnd,
                ..row(8.0)
            },
            ChildOf(boxed),
        ))
        .id();
    button(commands, buttons, "Cancel", false)
        .insert(SaveAsCancel)
        .observe(on_cancel);
    button(commands, buttons, "Save", true)
        .insert(SaveAsConfirm)
        .observe(on_confirm);
    barrier
}

fn dialog_of(
    mut e: Entity,
    parents: &Query<&ChildOf>,
    dialogs: &Query<(&SaveAsDialog, &SavePathInput)>,
) -> Option<(Entity, SaveAsDialog, Entity)> {
    loop {
        if let Ok((d, i)) = dialogs.get(e) {
            return Some((e, d.clone(), i.0));
        }
        e = parents.get(e).ok()?.parent();
    }
}

fn on_cancel(
    ev: On<Activate>,
    parents: Query<&ChildOf>,
    dialogs: Query<(&SaveAsDialog, &SavePathInput)>,
    mut commands: Commands,
) {
    if let Some((root, ..)) = dialog_of(ev.entity, &parents, &dialogs) {
        commands.entity(root).despawn();
    }
}

fn on_confirm(
    ev: On<Activate>,
    parents: Query<&ChildOf>,
    dialogs: Query<(&SaveAsDialog, &SavePathInput)>,
    inputs: Query<&EditableText>,
    mut out: MessageWriter<InspectorCommand>,
    mut out_graph: MessageWriter<prism_inspector_core::graph::NodesPanelCommand>,
    mut commands: Commands,
) {
    let Some((root, dialog, input)) = dialog_of(ev.entity, &parents, &dialogs) else {
        return;
    };
    let Some(path) = inputs
        .get(input)
        .ok()
        .and_then(|t| normalize_path_for(dialog.kind, &t.value().to_string()))
    else {
        return;
    };
    match dialog.kind {
        SaveKind::Material => {
            out.write(InspectorCommand::SaveAs {
                material: dialog.material,
                path,
            });
        }
        SaveKind::Graph => {
            out_graph.write(prism_inspector_core::graph::NodesPanelCommand::SaveAs { path });
        }
        SaveKind::NewGraph => {
            out_graph.write(prism_inspector_core::graph::NodesPanelCommand::New { path });
        }
        SaveKind::VfxModule => {
            let asset = dialog.material;
            commands.queue(move |world: &mut World| {
                super::particles::save_module_as_path(world, asset, path);
            });
        }
    }
    commands.entity(root).despawn();
}

/// Updates the status line from what is typed (does the file exist?), and closes on `Esc`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    dialogs: Query<(Entity, &SavePathInput)>,
    kinds: Query<&SaveAsDialog>,
    inputs: Query<&EditableText>,
    mut status: Query<&mut Text, With<SavePathStatus>>,
    store: Option<Res<MatSaveStore>>,
    mut default_store: Local<Option<std::sync::Arc<prism_asset::save::FileStore>>>,
) {
    let Ok((root, input)) = dialogs.single() else {
        return;
    };
    let kind = kinds.get(root).map_or(SaveKind::Material, |d| d.kind);
    if keys.is_some_and(|k| k.just_pressed(KeyCode::Escape)) {
        commands.entity(root).despawn();
        return;
    }
    let (Ok(typed), Ok(mut line)) = (inputs.get(input.0), status.single_mut()) else {
        return;
    };
    let s = match normalize_path_for(kind, &typed.value().to_string()) {
        None => "type a path".to_string(),
        Some(p) => {
            let path = bevy::asset::AssetPath::from(p.clone());
            let exists = match &store {
                Some(s) => s.0.read(&path).is_ok(),
                None => prism_asset::MatStore::read(
                    &**default_store.get_or_insert_with(|| {
                        std::sync::Arc::new(prism_asset::save::FileStore::default_assets())
                    }),
                    &path,
                )
                .is_ok(),
            };
            if exists {
                format!("{p}: exists, Save overwrites it")
            } else {
                format!("{p}: new file")
            }
        }
    };
    if line.0 != s {
        line.0 = s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_path_appends_the_extension_and_rejects_empty() {
        assert_eq!(normalize_path(""), None);
        assert_eq!(normalize_path("   "), None);
        assert_eq!(normalize_path(".mat.ron"), None);
        assert_eq!(
            normalize_path(" materials/rock2 "),
            Some("materials/rock2.mat.ron".into())
        );
        assert_eq!(
            normalize_path("materials/rock2.mat.ron"),
            Some("materials/rock2.mat.ron".into())
        );
        assert_eq!(
            normalize_path("/materials/x"),
            Some("materials/x.mat.ron".into())
        );
    }
}
