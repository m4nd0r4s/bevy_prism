//! `tree`: a tree by composition (nested structs of the pixel/thread inspector): each node is a
//! row with a `+`/`-` marker that shows/hides the children.

use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use super::style::{InspectorFonts, TextStyle, column, row, text};

/// A tree item (to build with [`spawn_tree`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeItem {
    /// Row text.
    pub label: String,
    /// Value (on the right, monospaced).
    pub value: String,
    /// Children.
    pub children: Vec<TreeItem>,
}

impl TreeItem {
    /// Leaf `label = value`.
    pub fn leaf(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            children: Vec::new(),
        }
    }

    /// Node with children.
    pub fn node(label: impl Into<String>, children: Vec<TreeItem>) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            children,
        }
    }
}

/// A node with children.
#[derive(Component, Clone, Copy, Debug)]
pub struct TreeNode {
    /// Expanded.
    pub expanded: bool,
    /// The children container.
    pub children: Entity,
    /// The marker text.
    pub marker: Entity,
}

/// Spawns the tree of `items` as a child of `parent` (nodes collapsed, unless `expanded`).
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
