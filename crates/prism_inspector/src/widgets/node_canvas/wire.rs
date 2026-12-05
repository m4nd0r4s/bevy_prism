//! The two `UiMaterial`s of the canvas: a wire (one Bezier curve per node, `wire.wesl`) and the dot
//! grid behind everything (`canvas_grid.wesl`).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::UiMaterial;
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub(super) struct WireUniform {
    /// Start and end, in the node's local logical px.
    pub pts: Vec4,
    /// Line width, the node's size, the tangent length.
    pub params: Vec4,
    pub color: Vec4,
}

/// One wire: a cubic Bezier from an output to an input, drawn in the fragment shader of the node
/// that covers its bounding box. The node is `Pickable::IGNORE`: the canvas hit-tests wires on the
/// CPU with the same curve.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct WireMaterial {
    #[uniform(0)]
    pub(super) u: WireUniform,
}

impl UiMaterial for WireMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/wire.wesl".into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub(super) struct GridUniform {
    /// Offset, zoom, spacing.
    pub view: Vec4,
    /// The node's size in logical px.
    pub size: Vec4,
    pub background: Vec4,
    pub dot: Vec4,
}

/// The dot grid behind the canvas: the view is a uniform, so panning and zooming move it without
/// touching the tree.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct GridMaterial {
    #[uniform(0)]
    pub(super) u: GridUniform,
}

impl UiMaterial for GridMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/canvas_grid.wesl".into()
    }
}
