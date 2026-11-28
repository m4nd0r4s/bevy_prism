//! `virtual_table` (e `virtual_list`, uma tabela de uma coluna): altura de linha fixa e **só as
//! linhas visíveis spawnadas** (o `listview` do Feathers instancia todas, B13). Navega 1M de
//! linhas: a rolagem só muda o índice da primeira linha e o texto das células.
//!
//! O dono preenche as células: lê [`VirtualTable::first`]/[`VirtualTable::visible`] (ou observa
//! [`TableScrolled`]) e escreve [`VirtualTableData`] com as linhas da janela visível.

use bevy::feathers::tokens;
use bevy::input::mouse::MouseScrollUnit;
use bevy::picking::events::PointerScroll;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use super::style::{InspectorFonts, TextStyle, bg, column, row, size, text};

/// A tabela.
#[derive(Component, Clone, Debug)]
pub struct VirtualTable {
    /// Total de linhas.
    pub rows: u64,
    /// Índice da primeira linha visível.
    pub first: u64,
    /// Linhas spawnadas (as visíveis).
    pub visible: usize,
    /// Títulos das colunas (vazio: sem cabeçalho).
    pub columns: Vec<String>,
    /// Largura de cada coluna (px); a última estica.
    pub widths: Vec<f32>,
}

impl VirtualTable {
    /// A faixa de linhas visíveis.
    pub fn window(&self) -> std::ops::Range<u64> {
        self.first..(self.first + self.visible as u64).min(self.rows)
    }

    /// Maior `first` possível.
    pub fn max_first(&self) -> u64 {
        self.rows.saturating_sub(self.visible as u64)
    }
}

/// Os textos das células da janela visível (linha × coluna), escritos pelo dono.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct VirtualTableData {
    /// Índice da primeira linha a que `cells` corresponde.
    pub first: u64,
    /// Células.
    pub cells: Vec<Vec<String>>,
}

/// Uma linha spawnada (a `slot`-ésima linha visível).
#[derive(Component, Clone, Copy, Debug)]
pub struct TableRow {
    /// A tabela.
    pub table: Entity,
    /// Posição na janela.
    pub slot: usize,
}

/// Uma célula.
#[derive(Component, Clone, Copy, Debug)]
pub struct TableCell {
    /// A tabela.
    pub table: Entity,
    /// Posição na janela.
    pub slot: usize,
    /// Coluna.
    pub column: usize,
}

/// Disparado na tabela quando a janela visível muda.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct TableScrolled {
    /// A tabela.
    pub entity: Entity,
    /// Primeira linha visível.
    pub first: u64,
}

/// Disparado na tabela quando uma linha é ativada (clique).
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct RowActivated {
    /// A tabela.
    pub entity: Entity,
    /// Índice da linha (absoluto, não a posição na janela).
    pub row: u64,
}

fn on_row_activate(
    ev: On<Activate>,
    rows: Query<&TableRow>,
    tables: Query<&VirtualTable>,
    mut commands: Commands,
) {
    let Ok(r) = rows.get(ev.entity) else { return };
    let Ok(t) = tables.get(r.table) else { return };
    let row = t.first + r.slot as u64;
    if row < t.rows {
        commands.trigger(RowActivated {
            entity: r.table,
            row,
        });
    }
}

/// Spawna uma tabela de `rows` linhas, `visible` visíveis, como filha de `parent`.
pub fn spawn_virtual_table(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    columns: &[&str],
    widths: &[f32],
    rows: u64,
    visible: usize,
) -> Entity {
    let table = commands
        .spawn((
            VirtualTable {
                rows,
                first: 0,
                visible,
                columns: columns.iter().map(|s| s.to_string()).collect(),
                widths: widths.to_vec(),
            },
            VirtualTableData::default(),
            Node {
                width: Val::Percent(100.0),
                overflow: Overflow::clip(),
                ..column(0.0)
            },
            bg(tokens::SUBPANE_BODY_BG),
            ChildOf(parent),
            Name::new("prism_inspector: tabela virtual"),
        ))
        .observe(on_scroll)
        .id();
    let ncol = columns.len().max(1);
    if !columns.is_empty() {
        let header = commands
            .spawn((
                Node {
                    height: Val::Px(size::ROW),
                    ..row(0.0)
                },
                bg(tokens::SUBPANE_HEADER_BG),
                ChildOf(table),
            ))
            .id();
        for (c, title) in columns.iter().enumerate() {
            commands
                .spawn((cell_node(widths, c, ncol), ChildOf(header)))
                .with_child(text(fonts, *title, TextStyle::MonoDim));
        }
    }
    for slot in 0..visible {
        let r = commands
            .spawn((
                TableRow { table, slot },
                Button,
                Node {
                    height: Val::Px(size::ROW),
                    ..row(0.0)
                },
                ChildOf(table),
            ))
            .observe(on_row_activate)
            .id();
        if slot % 2 == 1 {
            commands.entity(r).insert(bg(tokens::GROUP_BG));
        }
        for column in 0..ncol {
            commands
                .spawn((cell_node(widths, column, ncol), ChildOf(r)))
                .with_child((
                    TableCell {
                        table,
                        slot,
                        column,
                    },
                    text(fonts, "", TextStyle::Mono),
                ));
        }
    }
    table
}

fn cell_node(widths: &[f32], c: usize, n: usize) -> Node {
    let w = widths.get(c).copied().unwrap_or(80.0);
    Node {
        width: if c + 1 == n { Val::Auto } else { Val::Px(w) },
        flex_grow: if c + 1 == n { 1.0 } else { 0.0 },
        // Colunas fixas não encolhem quando a última tem texto longo.
        flex_shrink: if c + 1 == n { 1.0 } else { 0.0 },
        min_width: Val::Px(0.0),
        padding: UiRect::horizontal(Val::Px(4.0)),
        overflow: Overflow::clip(),
        ..default()
    }
}

/// Rola a tabela para que `first` seja a primeira linha (cortado na faixa válida).
pub fn scroll_to(world: &mut World, table: Entity, first: u64) {
    let Some(mut t) = world.get_mut::<VirtualTable>(table) else {
        return;
    };
    let first = first.min(t.max_first());
    if t.first != first {
        t.first = first;
        world.trigger(TableScrolled {
            entity: table,
            first,
        });
    }
}

fn on_scroll(
    mut ev: On<PointerScroll>,
    mut tables: Query<&mut VirtualTable>,
    mut commands: Commands,
) {
    let Ok(mut t) = tables.get_mut(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let lines = match ev.unit {
        MouseScrollUnit::Line => -ev.y * 3.0,
        MouseScrollUnit::Pixel => -ev.y / size::ROW,
    };
    // Rolagem rápida em tabelas enormes: acelera com o tamanho.
    let speed = if t.rows > 100_000 { 50.0 } else { 1.0 };
    let delta = (lines * speed).round() as i64;
    let first = (t.first as i64 + delta).clamp(0, t.max_first() as i64) as u64;
    if first != t.first {
        t.first = first;
        commands.trigger(TableScrolled {
            entity: ev.entity,
            first,
        });
    }
}

/// Copia os textos de [`VirtualTableData`] para as células (só as que mudaram).
pub(crate) fn fill_cells(
    tables: Query<(Entity, &VirtualTable, &VirtualTableData), Changed<VirtualTableData>>,
    mut cells: Query<(&TableCell, &mut Text)>,
) {
    for (table, t, data) in &tables {
        let off = t.first.saturating_sub(data.first) as usize;
        for (cell, mut txt) in cells.iter_mut().filter(|(c, _)| c.table == table) {
            let v = data
                .cells
                .get(off + cell.slot)
                .and_then(|r| r.get(cell.column))
                .map(String::as_str)
                .unwrap_or("");
            if txt.0 != v {
                txt.0 = v.to_string();
            }
        }
    }
}

/// `virtual_list`: uma tabela de uma coluna, sem cabeçalho.
pub fn spawn_virtual_list(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    rows: u64,
    visible: usize,
) -> Entity {
    spawn_virtual_table(commands, fonts, parent, &[], &[], rows, visible)
}
