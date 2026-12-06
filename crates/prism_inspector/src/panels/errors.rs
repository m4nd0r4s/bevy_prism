//! Errors panel: shader errors (file:line), pipeline errors, GPU errors (with the owner found from
//! the label) and job errors, with counts; the selected one shows the full diagnostic, "open in
//! editor" (`$PRISM_EDITOR`) and "clear".

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use prism_inspector_core::{ErrorEntry, ErrorSource, InspectorCommand, InspectorModel};

use super::{InspectorUi, Panel, clear, fill_list};
use crate::widgets::controls::button;
use crate::widgets::style::{InspectorFonts, TextStyle, column, row, text};
use crate::widgets::{VirtualTable, VirtualTableData};

/// Short name of the source.
pub fn source_name(s: ErrorSource) -> &'static str {
    match s {
        ErrorSource::Shader => "shader",
        ErrorSource::Pipeline => "pipeline",
        ErrorSource::Gpu => "GPU",
        ErrorSource::Job => "job",
        ErrorSource::Asset => "asset",
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    fonts: Res<InspectorFonts>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut built: Local<Option<(usize, u32, usize)>>,
    mut epoch: Local<u32>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Errors), ui.details(Panel::Errors)) else {
        return;
    };
    if ui.rebuilt(Panel::Errors, &mut epoch) {
        *built = None;
    }
    let rows = model
        .errors
        .iter()
        .map(|e| {
            vec![
                source_name(e.source).into(),
                e.owner.clone(),
                match e.location() {
                    Some(l) => format!("{l}: {}", e.message),
                    None => e.message.clone(),
                },
                e.count.to_string(),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    if ui.error.is_none_or(|i| i >= model.errors.len()) {
        ui.error = model.errors.len().checked_sub(1);
    }
    let key = ui.error.and_then(|i| {
        model
            .errors
            .get(i)
            .map(|e| (i, e.count, model.errors.len()))
    });
    if *built == key {
        return;
    }
    *built = key;
    clear(&mut commands, &children, detail);
    match ui.error.and_then(|i| model.errors.get(i)) {
        Some(e) => build_detail(&mut commands, &fonts, detail, e),
        None => {
            commands.spawn((text(&fonts, "No errors.", TextStyle::Dim), ChildOf(detail)));
        }
    }
}

fn build_detail(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, e: &ErrorEntry) {
    commands.spawn((
        text(
            fonts,
            format!("{} · {} · {}×", source_name(e.source), e.owner, e.count),
            TextStyle::Header,
        ),
        ChildOf(parent),
    ));
    if e.quarantined {
        commands.spawn((
            text(
                fonts,
                "owner in quarantine (the app keeps running)",
                TextStyle::Dim,
            ),
            ChildOf(parent),
        ));
    }
    let actions = commands.spawn((row(6.0), ChildOf(parent))).id();
    if let (Some(file), Some(line)) = (e.file.clone(), e.line) {
        let col = e.column.unwrap_or(1);
        let label = format!("Open {file}:{line}");
        button(commands, actions, &label, true).observe(
            move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::OpenInEditor {
                    file: file.clone().into(),
                    line,
                    col,
                });
            },
        );
    }
    // Material in quarantine (Phase 5 §5.6): go back to the original material.
    if e.quarantined
        && let Some(name) = e.owner.strip_prefix("material ")
    {
        let name = name.to_string();
        button(commands, actions, "Restore", false).observe(
            move |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
                out.write(InspectorCommand::RestoreMaterials(Some(name.clone())));
            },
        );
    }
    button(commands, actions, "Clear", false).observe(
        |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::ClearErrors);
        },
    );
    let body = commands.spawn((column(0.0), ChildOf(parent))).id();
    for l in e.detail.lines().take(40) {
        commands.spawn((text(fonts, l, TextStyle::Mono), ChildOf(body)));
    }
}
