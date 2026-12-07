//! The two `UiMaterial`s of the canvas: a wire (one Bezier curve per node, `wire.wesl`) and the dot
//! grid behind everything (`canvas_grid.wesl`).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::UiMaterial;
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

use crate::widgets::flow_wire::FlowWireUniform;

/// What a wire looks like (`flow.w` of its uniform; the shader is `flow_wire.wesl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireLook {
    /// A plain line.
    Solid,
    /// Dashes that travel along it with the shader's time: the value changes in time (§4.3).
    Flow,
    /// Dashes that stand still: a muted node's pass-through, or a flow above the cap.
    Dashed,
}

impl WireLook {
    fn code(self) -> f32 {
        match self {
            WireLook::Solid => 0.0,
            WireLook::Flow => 1.0,
            WireLook::Dashed => 2.0,
        }
    }
}

/// The uniform of one wire (the same one the spike's `FlowWireMaterial` has).
pub(super) type WireUniform = FlowWireUniform;

/// A wire's uniform from its parts: the curve's end points and the node's size (all in the node's
/// local logical px), the width, the tangent, the color and the look.
pub(super) fn wire_uniform(
    pts: Vec4,
    size: Vec2,
    width: f32,
    tangent: f32,
    color: Vec4,
    look: WireLook,
) -> WireUniform {
    let (period, on) = match look {
        // Dashes of 3 px every 15 px, 62 px/s: the mockup's `3 12` pattern.
        WireLook::Flow | WireLook::Solid => (15.0, 3.0 / 15.0),
        // 6 on, 5 off.
        WireLook::Dashed => (11.0, 6.0 / 11.0),
    };
    FlowWireUniform {
        pts,
        params: Vec4::new(width, size.x, size.y, tangent),
        color,
        flow: Vec4::new(62.0, period, on, look.code()),
    }
}

/// One wire: a cubic Bezier from an output to an input, drawn in the fragment shader of the node
/// that covers its bounding box. The node is `Pickable::IGNORE`: the canvas hit-tests wires on the
/// CPU with the same curve. Its shader is the spike's flow wire (U0 (e)), adopted by U6
/// (prism-az1.24): a solid line, a flow of dashes on `GlobalsUniform` time, or a still dashed line.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct WireMaterial {
    #[uniform(0)]
    pub(super) u: WireUniform,
}

impl UiMaterial for WireMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/flow_wire.wesl".into()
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
    pub major: Vec4,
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
