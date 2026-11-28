//! Painel Buffers: os `ShaderBuffer` de storage (nome, tipo do elemento, tamanho, quem usa) e, para
//! o escolhido, a tabela **por campo** (pela declaração WGSL do `GpuType`), virtualizada (só as
//! linhas visíveis são lidas da GPU, com `InspectorCommand::ReadBuffer`), a contagem de NaN/Inf
//! nas linhas lidas e um gráfico de barras do primeiro campo `f32`. A leitura só existe com a
//! aba Buffers visível: escondê-la (ou fechar o inspector) manda `StopReadBuffer` (prism-0cz.29).

use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_inspector_core::layout::format_field;
use prism_inspector_core::{BufferEntry, InspectorCommand, InspectorModel};

use super::{InspectorUi, Panel, clear, fill_list, kv};
use crate::widgets::plot::{Plot, PlotMode, spawn_plot};
use crate::widgets::style::{InspectorFonts, TextStyle, text};
use crate::widgets::virtual_table::{TableScrolled, spawn_virtual_table};
use crate::widgets::{VirtualTable, VirtualTableData};

/// Linhas visíveis da tabela de um buffer.
pub const BUFFER_ROWS: usize = 16;

/// A tabela do buffer escolhido.
#[derive(Component)]
pub struct BufferTable(pub AssetId<ShaderBuffer>);

/// O texto de NaN/estado da leitura.
#[derive(Component)]
pub struct BufferInfoText;

/// O gráfico do primeiro campo `f32`.
#[derive(Component)]
pub struct BufferPlot;

fn human(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MiB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KiB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    fonts: Res<InspectorFonts>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    buffer_tables: Query<(Entity, &BufferTable)>,
    children: Query<&Children>,
    mut info: Query<&mut Text, With<BufferInfoText>>,
    mut plots: Query<&mut Plot, With<BufferPlot>>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Buffers), ui.details(Panel::Buffers)) else {
        return;
    };
    let rows = model
        .buffers
        .iter()
        .map(|b| {
            vec![
                b.name.clone(),
                b.element
                    .as_ref()
                    .map_or_else(|| "?".into(), |e| e.type_name.to_string()),
                b.len.to_string(),
                b.consumers.join(", "),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    if ui.panel != Panel::Buffers {
        return;
    }
    if ui
        .buffer
        .is_none_or(|id| !model.buffers.iter().any(|b| b.id == id))
    {
        ui.buffer = model.buffers.first().map(|b| b.id);
    }
    let Some(b) = ui
        .buffer
        .and_then(|id| model.buffers.iter().find(|b| b.id == id))
    else {
        return;
    };
    if ui.buffer_read != Some(b.id) {
        if let Some(old) = ui.buffer_read {
            out.write(InspectorCommand::StopReadBuffer { buffer: old });
        }
        clear(&mut commands, &children, detail);
        build_detail(&mut commands, &fonts, detail, b);
        out.write(InspectorCommand::ReadBuffer {
            buffer: b.id,
            rows: 0..(BUFFER_ROWS as u64).min(b.len),
        });
        ui.buffer_read = Some(b.id);
        return;
    }
    // Células da janela lida.
    let Some((table, _)) = buffer_tables.iter().find(|(_, t)| t.0 == b.id) else {
        return;
    };
    let Ok((t, mut data)) = tables.get_mut(table) else {
        return;
    };
    let Some(view) = &b.view else { return };
    let stride = b.element.as_ref().map_or(4, |e| e.size.max(1)) as usize;
    if let Some(bytes) = &view.bytes {
        let cells: Vec<Vec<String>> = (0..(view.rows.end - view.rows.start) as usize)
            .filter(|i| (i + 1) * stride <= bytes.len())
            .map(|i| {
                let mut r = vec![(view.rows.start + i as u64).to_string()];
                r.extend(b.fields.iter().map(|f| format_field(bytes, i * stride, f)));
                r
            })
            .collect();
        let new = VirtualTableData {
            first: view.rows.start,
            cells,
        };
        if *data != new && view.rows.start == t.first {
            *data = new;
        }
        if let Ok(mut p) = plots.single_mut()
            && let Some(f) = b.fields.iter().find(|f| f.ty == "f32")
        {
            let samples: Vec<f32> = (0..bytes.len() / stride)
                .filter_map(|i| {
                    let at = i * stride + f.offset as usize;
                    bytes
                        .get(at..at + 4)
                        .map(|w| f32::from_le_bytes([w[0], w[1], w[2], w[3]]))
                })
                .map(|v| if v.is_finite() { v.abs() } else { 0.0 })
                .collect();
            if p.samples != samples {
                p.samples = samples;
            }
        }
    }
    if let Ok(mut t) = info.single_mut() {
        let s = format!(
            "linhas {}..{} de {} · frame {} · NaN/Inf nas linhas lidas: {}",
            view.rows.start, view.rows.end, b.len, view.frame, view.nan_count
        );
        if t.0 != s {
            t.0 = s;
        }
    }
}

/// Aba Buffers escondida ou inspector fechado: para a leitura (o detalhe é remontado, com um
/// `ReadBuffer` novo, quando a aba volta).
pub(crate) fn stop_when_hidden(
    mut ui: ResMut<InspectorUi>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if ui.open && ui.panel == Panel::Buffers {
        return;
    }
    if let Some(old) = ui.buffer_read.take() {
        out.write(InspectorCommand::StopReadBuffer { buffer: old });
    }
}

fn build_detail(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity, b: &BufferEntry) {
    commands.spawn((
        text(fonts, b.name.clone(), TextStyle::Header),
        ChildOf(parent),
    ));
    kv(
        commands,
        fonts,
        parent,
        "elemento",
        b.element.as_ref().map_or_else(
            || "desconhecido (buffer fora do GpuAssets)".into(),
            |e| format!("{} ({} B)", e.wgsl, e.size),
        ),
    );
    kv(
        commands,
        fonts,
        parent,
        "tamanho",
        format!(
            "{} · {} elementos{}",
            human(b.size),
            b.len,
            if b.cpu_copy { " · cópia na CPU" } else { "" }
        ),
    );
    commands.spawn((
        text(fonts, "", TextStyle::MonoDim),
        BufferInfoText,
        ChildOf(parent),
    ));
    let mut cols: Vec<&str> = vec!["#"];
    cols.extend(b.fields.iter().map(|f| f.name.as_str()));
    let mut widths = vec![60.0];
    widths.extend(b.fields.iter().map(|f| match f.ty.as_str() {
        t if t.starts_with("vec4") => 150.0,
        t if t.starts_with("vec3") => 130.0,
        t if t.starts_with("vec2") => 100.0,
        _ => 64.0,
    }));
    let table = spawn_virtual_table(commands, fonts, parent, &cols, &widths, b.len, BUFFER_ROWS);
    let id = b.id;
    commands.entity(table).insert(BufferTable(id)).observe(
        move |ev: On<TableScrolled>,
              tables: Query<&VirtualTable>,
              mut out: MessageWriter<InspectorCommand>| {
            if let Ok(t) = tables.get(ev.entity) {
                out.write(InspectorCommand::ReadBuffer {
                    buffer: id,
                    rows: t.window(),
                });
            }
        },
    );
    if b.fields.iter().any(|f| f.ty == "f32") {
        let p = spawn_plot(
            commands,
            parent,
            Plot {
                mode: PlotMode::Bars,
                ..default()
            },
            440.0,
            50.0,
        );
        commands.entity(p).insert(BufferPlot);
    }
}
