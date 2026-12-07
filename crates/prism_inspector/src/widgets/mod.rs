//! Custom widgets on top of Feathers (`docs/phase-4-design.md` §5.2, prism-sjr.21): what
//! Feathers 0.20.1 lacks (B13). All of them use the theme tokens ([`style`]).
//!
//! | Widget | Use |
//! |---|---|
//! | [`tabs`] | panel tabs |
//! | [`vec_input`] | `vec2/3/4` (N `FeathersNumberInput`) |
//! | [`color_picker`] | color: swatch + Feathers picker popup, hex field, linear (HDR) numbers |
//! | [`virtual_table`] | virtualized table/list (only the visible rows exist) |
//! | [`tree`] | tree (nested structs) |
//! | [`plot`] | line/bar chart (`UiMaterial`) |
//! | [`curve_editor`] | edits a `ParticleCurve<f32>`: sparkline, plot with grid, draggable keys, presets |
//! | [`gradient_editor`] | edits a `ParticleGradient`: strip over a checkerboard, stops, the color picker |
//! | [`texture_view`] | texture (2D, non-filterable, array, 3D) with channels, mip and exposure (`UiMaterial`) |
//! | [`graph_view`] | read-only DAG with pan/zoom |
//! | [`node_canvas`] | the shader graph editor's canvas: nodes, typed ports, wires, selection, palette |
//! | [`flow_wire`] | the wire shader with flowing dashes (U0 spike (e); adopted by the canvas in U6, prism-az1.24) |
//! | [`kit`] | the primitives of the Details control set and the shell (U2): number, vector, color, enum and toggle fields, rows, categories, the Details panel, tooltip, context menu, toast, split view |

pub mod color_picker;
pub mod controls;
pub mod curve_editor;
pub mod editing;
pub mod flow_wire;
pub mod gradient_editor;
pub mod graph_view;
pub mod kit;
pub mod node_canvas;
pub mod plot;
pub mod style;
pub mod tabs;
pub mod texture_view;
pub mod tree;
pub mod vec_input;
pub mod virtual_table;

use bevy::prelude::*;
use bevy::ui_render::prelude::UiMaterialPlugin;

pub use color_picker::{ColorChange, ColorPicker, ColorPickerIds, ColorPopups, spawn_color_picker};
pub use curve_editor::{
    CurveChange, CurveEditor, CurveEditorIds, CurvePlot, CurvePlotMaterial, CurvePreset, PlotMap,
    spawn_curve_editor,
};
pub use editing::{EditorClipboard, History};
pub use gradient_editor::{
    GradientChange, GradientEditor, GradientEditorIds, GradientPreset, GradientStripMaterial,
    spawn_gradient_editor,
};
pub use graph_view::{GraphBox, GraphLine, GraphView, spawn_graph_view};
pub use node_canvas::{
    GridMaterial, NodeCanvas, NodeCanvasIds, Palette, WireMaterial, spawn_node_canvas,
};
pub use plot::{Plot, PlotMaterial, PlotMode, spawn_plot};
pub use style::{InspectorFonts, TextStyle, text};
pub use tabs::{Tab, TabBar, TabChanged, spawn_tabs};
pub use texture_view::{
    TextureView, TextureViewArrayMaterial, TextureViewLoadMaterial, TextureViewMaterial,
    TextureViewVolumeMaterial, ViewKind, spawn_texture_view,
};
pub use tree::{TreeItem, TreeNode, spawn_tree};
pub use vec_input::{VecChange, VecComponent, VecInput, spawn_vec_input};
pub use virtual_table::{
    RowActivated, TableCell, TableRow, TableScrolled, VirtualScrollbar, VirtualTable,
    VirtualTableData, spawn_virtual_list, spawn_virtual_scrollbar, spawn_virtual_table,
};

/// Registers the widgets (materials, embedded shaders and systems). Requires `FeathersPlugins`.
pub struct InspectorWidgetsPlugin;

impl Plugin for InspectorWidgetsPlugin {
    fn build(&self, app: &mut App) {
        bevy::asset::embedded_asset!(app, "shaders/plot.wesl");
        bevy::asset::embedded_asset!(app, "shaders/curve_plot.wesl");
        bevy::asset::embedded_asset!(app, "shaders/gradient_strip.wesl");
        bevy::asset::embedded_asset!(app, "shaders/texture_view.wesl");
        bevy::asset::embedded_asset!(app, "shaders/texture_view_load.wesl");
        bevy::asset::embedded_asset!(app, "shaders/texture_view_array.wesl");
        bevy::asset::embedded_asset!(app, "shaders/texture_view_volume.wesl");
        bevy::asset::embedded_asset!(app, "shaders/canvas_grid.wesl");
        bevy::asset::embedded_asset!(app, "shaders/minimap.wesl");
        // The design system: the fonts, the Feathers theme and `PrismTheme` (`InspectorFonts`).
        if !app.is_plugin_added::<crate::theme::PrismThemePlugin>() {
            app.add_plugins(crate::theme::PrismThemePlugin::default());
        }
        // The canvas's wires draw with the flow wire shader (U6, prism-az1.24).
        if !app.is_plugin_added::<flow_wire::FlowWirePlugin>() {
            app.add_plugins(flow_wire::FlowWirePlugin);
        }
        if !app.is_plugin_added::<kit::KitPlugin>() {
            app.add_plugins(kit::KitPlugin);
        }
        app.init_resource::<EditorClipboard>()
            .add_plugins((
                UiMaterialPlugin::<PlotMaterial>::default(),
                UiMaterialPlugin::<CurvePlotMaterial>::default(),
                UiMaterialPlugin::<GradientStripMaterial>::default(),
                UiMaterialPlugin::<TextureViewMaterial>::default(),
                UiMaterialPlugin::<TextureViewLoadMaterial>::default(),
                UiMaterialPlugin::<TextureViewArrayMaterial>::default(),
                UiMaterialPlugin::<TextureViewVolumeMaterial>::default(),
                UiMaterialPlugin::<WireMaterial>::default(),
                UiMaterialPlugin::<GridMaterial>::default(),
                UiMaterialPlugin::<node_canvas::MinimapMaterial>::default(),
            ))
            .add_systems(
                PostUpdate,
                (
                    (curve_editor::sync_editors, curve_editor::sync_curve_plots).chain(),
                    curve_editor::hover_handles,
                    curve_editor::focus_rings,
                    (gradient_editor::sync_editors, gradient_editor::sync_strips).chain(),
                    gradient_editor::hover_handles,
                    gradient_editor::focus_rings,
                    tabs::style_tabs,
                    virtual_table::fill_cells,
                    virtual_table::sync_scrollbars,
                    plot::sync_plots,
                    texture_view::sync_view_materials::<TextureViewMaterial>,
                    texture_view::sync_view_materials::<TextureViewLoadMaterial>,
                    texture_view::sync_view_materials::<TextureViewArrayMaterial>,
                    texture_view::sync_view_materials::<TextureViewVolumeMaterial>,
                    graph_view::sync_graph_views,
                    color_picker::refresh,
                )
                    .before(bevy::ui::UiSystems::Prepare),
            );
        node_canvas::build(app);
    }
}
