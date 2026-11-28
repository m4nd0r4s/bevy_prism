//! Widgets próprios sobre o Feathers (`docs/phase-4-design.md` §5.2, prism-sjr.21): o que o
//! Feathers 0.20.1 não tem (B13). Todos usam os tokens do tema ([`style`]).
//!
//! | Widget | Uso |
//! |---|---|
//! | [`tabs`] | abas dos painéis |
//! | [`vec_input`] | `vec2/3/4` (N `FeathersNumberInput`) |
//! | [`virtual_table`] | tabela/lista virtualizada (só as linhas visíveis existem) |
//! | [`tree`] | árvore (structs aninhados) |
//! | [`plot`] | gráfico de linhas/barras (`UiMaterial`) |
//! | [`texture_view`] | textura com canais, mip e exposição (`UiMaterial`) |
//! | [`graph_view`] | DAG somente leitura com pan/zoom |

pub mod controls;
pub mod graph_view;
pub mod plot;
pub mod style;
pub mod tabs;
pub mod texture_view;
pub mod tree;
pub mod vec_input;
pub mod virtual_table;

use bevy::prelude::*;
use bevy::ui_render::prelude::UiMaterialPlugin;

pub use graph_view::{GraphBox, GraphLine, GraphView, spawn_graph_view};
pub use plot::{Plot, PlotMaterial, PlotMode, spawn_plot};
pub use style::{InspectorFonts, TextStyle, text};
pub use tabs::{Tab, TabBar, TabChanged, spawn_tabs};
pub use texture_view::{TextureView, TextureViewMaterial, spawn_texture_view};
pub use tree::{TreeItem, TreeNode, spawn_tree};
pub use vec_input::{VecChange, VecComponent, VecInput, spawn_vec_input};
pub use virtual_table::{
    RowActivated, TableCell, TableRow, TableScrolled, VirtualTable, VirtualTableData,
    spawn_virtual_list, spawn_virtual_table,
};

/// Registra os widgets (materiais, shaders embutidos e sistemas). Precisa do `FeathersPlugins`.
pub struct InspectorWidgetsPlugin;

impl Plugin for InspectorWidgetsPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/plot.wesl");
        bevy::asset::embedded_asset!(app, "shaders/texture_view.wesl");
        app.init_resource::<InspectorFonts>()
            .add_plugins((
                UiMaterialPlugin::<PlotMaterial>::default(),
                UiMaterialPlugin::<TextureViewMaterial>::default(),
            ))
            .add_systems(
                PostUpdate,
                (
                    tabs::style_tabs,
                    virtual_table::fill_cells,
                    plot::sync_plots,
                    texture_view::sync_texture_views,
                    graph_view::sync_graph_views,
                )
                    .before(bevy::ui::UiSystems::Prepare),
            );
    }
}
