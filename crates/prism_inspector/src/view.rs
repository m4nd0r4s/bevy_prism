//! Modo de visualização da barra Debug e do `F5` (`docs/phase-4-design.md` §4.5, prism-sjr.31):
//! os modos do Prism (`DebugView`, só nos materiais Prism) seguidos dos modos do overlay do
//! `bevy_dev_tools` que alguma câmera suporta (profundidade, normais, motion vectors, deferred),
//! e de volta ao `Lit`.

use bevy::prelude::*;
use prism_bevy_compat::debug_overlay::{self, OverlayMode};
use prism_debug::{DebugCommand, DebugView};

/// Um modo da barra: do Prism ou do overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewSelection {
    /// Modo dos materiais Prism.
    Prism(DebugView),
    /// Overlay de buffers do renderer (as cenas desenham normal por baixo).
    Overlay(OverlayMode),
}

impl ViewSelection {
    /// Nome curto.
    pub fn name(self) -> &'static str {
        match self {
            Self::Prism(v) => v.name(),
            Self::Overlay(m) => m.name(),
        }
    }
}

impl Default for ViewSelection {
    fn default() -> Self {
        Self::Prism(DebugView::Lit)
    }
}

/// O modo atual.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CurrentView(pub ViewSelection);

/// Pedidos de troca de modo (a barra Debug, o `F5`, roteiros).
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewCommand {
    /// Próximo modo do ciclo.
    Cycle,
    /// Um modo específico.
    Set(ViewSelection),
}

/// A lista do ciclo: os modos do Prism e os do overlay suportados agora.
pub fn cycle_list(world: &mut World) -> Vec<ViewSelection> {
    let mut v: Vec<ViewSelection> = DebugView::ALL
        .into_iter()
        .map(ViewSelection::Prism)
        .collect();
    v.extend(
        debug_overlay::supported_modes(world)
            .into_iter()
            .map(ViewSelection::Overlay),
    );
    v
}

fn apply(world: &mut World, sel: ViewSelection) {
    let (prism, overlay) = match sel {
        ViewSelection::Prism(v) => (v, None),
        ViewSelection::Overlay(m) => (DebugView::Lit, Some(m)),
    };
    world.write_message(DebugCommand::ViewMode(prism));
    debug_overlay::set_overlay(world, overlay);
    world.insert_resource(CurrentView(sel));
    info!("prism_inspector: modo {}", sel.name());
}

pub(crate) fn apply_view_commands(world: &mut World) {
    let cmds: Vec<ViewCommand> = world
        .resource_mut::<Messages<ViewCommand>>()
        .drain()
        .collect();
    for c in cmds {
        let sel = match c {
            ViewCommand::Set(s) => s,
            ViewCommand::Cycle => {
                let list = cycle_list(world);
                let cur = world.resource::<CurrentView>().0;
                let i = list.iter().position(|s| *s == cur).map_or(0, |i| i + 1);
                list.get(i).copied().unwrap_or_default()
            }
        };
        apply(world, sel);
    }
}

pub(crate) fn f5(keys: Option<Res<ButtonInput<KeyCode>>>, mut out: MessageWriter<ViewCommand>) {
    if keys.is_some_and(|k| k.just_pressed(KeyCode::F5)) {
        out.write(ViewCommand::Cycle);
    }
}

/// Registra o ciclo (e o overlay do `bevy_dev_tools`).
pub(crate) fn build(app: &mut App) {
    app.add_plugins(debug_overlay::PrismDebugOverlayPlugin)
        .insert_resource(prism_debug::ExternalViewCycle)
        .init_resource::<CurrentView>()
        .add_message::<ViewCommand>()
        .add_systems(
            Update,
            (f5, apply_view_commands)
                .chain()
                .before(prism_inspector_core::InspectorSystems::Commands),
        );
}
