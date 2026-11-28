//! `tabs`: barra de abas com os tokens do tema (o `bevy_ui_widgets::tabs` do Bevy 0.20 não tem
//! estilo, B13). Clique (`Activate`) numa aba seleciona-a e dispara [`TabChanged`] na barra.

use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use super::style::{InspectorFonts, TextStyle, bg, row, text};

/// A barra de abas.
#[derive(Component, Clone, Debug, Default)]
pub struct TabBar {
    /// A aba selecionada.
    pub selected: usize,
}

/// Uma aba (filha da [`TabBar`]).
#[derive(Component, Clone, Copy, Debug)]
pub struct Tab {
    /// A barra.
    pub bar: Entity,
    /// Índice na barra.
    pub index: usize,
}

/// Disparado na [`TabBar`] quando a aba selecionada muda.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct TabChanged {
    /// A barra.
    pub entity: Entity,
    /// A aba nova.
    pub index: usize,
}

/// Spawna uma barra com `labels` como filha de `parent`; devolve a barra.
pub fn spawn_tabs(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    labels: &[&str],
    selected: usize,
) -> Entity {
    let bar = commands
        .spawn((
            TabBar { selected },
            Node {
                padding: UiRect::horizontal(Val::Px(4.0)),
                ..row(2.0)
            },
            bg(tokens::PANE_HEADER_BG),
            ChildOf(parent),
            Name::new("prism_inspector: abas"),
        ))
        .id();
    for (index, label) in labels.iter().enumerate() {
        commands
            .spawn((
                Tab { bar, index },
                Button,
                Node {
                    padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
                    border: UiRect::bottom(Val::Px(2.0)),
                    ..default()
                },
                tab_bg(index == selected),
                tab_border(index == selected),
                ChildOf(bar),
            ))
            .with_child(text(fonts, *label, TextStyle::Normal))
            .observe(on_tab_activate);
    }
    bar
}

fn tab_bg(selected: bool) -> impl Bundle {
    bg(if selected {
        tokens::BUTTON_BG
    } else {
        tokens::PANE_HEADER_BG
    })
}

fn tab_border(selected: bool) -> impl Bundle {
    super::style::border(if selected {
        tokens::BUTTON_PRIMARY_BG
    } else {
        tokens::PANE_HEADER_BG
    })
}

fn on_tab_activate(
    ev: On<Activate>,
    tabs: Query<&Tab>,
    mut bars: Query<&mut TabBar>,
    mut commands: Commands,
) {
    let Ok(tab) = tabs.get(ev.entity) else {
        return;
    };
    select_tab(tab.bar, tab.index, &tabs, &mut bars, &mut commands);
}

fn select_tab(
    bar: Entity,
    index: usize,
    tabs: &Query<&Tab>,
    bars: &mut Query<&mut TabBar>,
    commands: &mut Commands,
) {
    let Ok(mut b) = bars.get_mut(bar) else {
        return;
    };
    if b.selected == index {
        return;
    }
    b.selected = index;
    let _ = tabs;
    commands.trigger(TabChanged { entity: bar, index });
}

/// Atualiza o estilo das abas quando a seleção muda.
pub(crate) fn style_tabs(
    bars: Query<(Entity, &TabBar), Changed<TabBar>>,
    tabs: Query<(Entity, &Tab)>,
    mut commands: Commands,
) {
    for (bar, b) in &bars {
        for (e, t) in tabs.iter().filter(|(_, t)| t.bar == bar) {
            let sel = t.index == b.selected;
            commands.entity(e).insert((tab_bg(sel), tab_border(sel)));
        }
    }
}

/// Seleciona a aba `index` de `bar` (o mesmo que clicar nela; para roteiros e atalhos).
pub fn select(world: &mut World, bar: Entity, index: usize) {
    let Some(mut b) = world.get_mut::<TabBar>(bar) else {
        return;
    };
    if b.selected != index {
        b.selected = index;
        world.trigger(TabChanged { entity: bar, index });
    }
}
