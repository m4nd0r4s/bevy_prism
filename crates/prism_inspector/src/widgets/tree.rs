//! `tree`: árvore por composição (structs aninhados do inspetor de pixel/thread): cada nó é uma
//! linha com um marcador `+`/`-` que mostra/esconde os filhos.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use super::style::{InspectorFonts, TextStyle, column, row, text};

/// Um item da árvore (para montar com [`spawn_tree`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeItem {
    /// Texto da linha.
    pub label: String,
    /// Valor (à direita, monoespaçado).
    pub value: String,
    /// Filhos.
    pub children: Vec<TreeItem>,
}

impl TreeItem {
    /// Folha `label = value`.
    pub fn leaf(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            children: Vec::new(),
        }
    }

    /// Nó com filhos.
    pub fn node(label: impl Into<String>, children: Vec<TreeItem>) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            children,
        }
    }
}

/// Um nó com filhos.
#[derive(Component, Clone, Copy, Debug)]
pub struct TreeNode {
    /// Aberto.
    pub expanded: bool,
    /// O contêiner dos filhos.
    pub children: Entity,
    /// O texto do marcador.
    pub marker: Entity,
}

/// Spawna a árvore de `items` como filha de `parent` (nós fechados, salvo `expanded`).
pub fn spawn_tree(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    items: &[TreeItem],
    expanded: bool,
) -> Entity {
    let root = commands.spawn((column(0.0), ChildOf(parent))).id();
    for it in items {
        spawn_item(commands, fonts, root, it, 0, expanded);
    }
    root
}

fn spawn_item(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    it: &TreeItem,
    depth: usize,
    expanded: bool,
) {
    let line = commands
        .spawn((
            Node {
                padding: UiRect::left(Val::Px(12.0 * depth as f32)),
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    if it.children.is_empty() {
        commands.spawn((text(fonts, "  ", TextStyle::Mono), ChildOf(line)));
        commands.spawn((text(fonts, it.label.clone(), TextStyle::Dim), ChildOf(line)));
        commands.spawn((
            text(fonts, it.value.clone(), TextStyle::Mono),
            ChildOf(line),
        ));
        return;
    }
    let marker = commands
        .spawn((
            text(fonts, if expanded { "-" } else { "+" }, TextStyle::Mono),
            ChildOf(line),
        ))
        .id();
    commands.spawn((
        text(fonts, it.label.clone(), TextStyle::Normal),
        ChildOf(line),
    ));
    let kids = commands
        .spawn((
            Node {
                display: if expanded {
                    Display::Flex
                } else {
                    Display::None
                },
                ..column(0.0)
            },
            ChildOf(parent),
        ))
        .id();
    commands.entity(line).insert((
        TreeNode {
            expanded,
            children: kids,
            marker,
        },
        Button,
    ));
    commands.entity(line).observe(on_toggle);
    for c in &it.children {
        spawn_item(commands, fonts, kids, c, depth + 1, expanded);
    }
}

fn on_toggle(
    ev: On<Activate>,
    mut nodes: Query<&mut TreeNode>,
    mut layout: Query<&mut Node>,
    mut texts: Query<&mut Text>,
) {
    let Ok(mut n) = nodes.get_mut(ev.entity) else {
        return;
    };
    n.expanded = !n.expanded;
    if let Ok(mut node) = layout.get_mut(n.children) {
        node.display = if n.expanded {
            Display::Flex
        } else {
            Display::None
        };
    }
    if let Ok(mut t) = texts.get_mut(n.marker) {
        t.0 = if n.expanded { "-" } else { "+" }.into();
    }
}
