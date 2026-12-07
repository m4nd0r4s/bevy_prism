//! A wire shader that reads `GlobalsUniform` time for flow, with dashes along the Bezier
//! (spike (e) of U0, `docs/spikes/ux.md`; the shader is `shaders/flow_wire.wesl`). The canvas adopts
//! it in U6 (prism-az1.24): the canvas's `WireMaterial` has the same uniform and the same shader,
//! and this module is the material and the test of the shader on its own.

use bevy::asset::embedded_asset;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial, UiMaterialPlugin};
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

/// The uniform of one wire (all in the covering node's local logical px).
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct FlowWireUniform {
    /// Start and end.
    pub pts: Vec4,
    /// Line width, the node's size, the tangent length.
    pub params: Vec4,
    /// Color.
    pub color: Vec4,
    /// Speed (px/s), dash period (px), dash fraction, 1 to animate.
    pub flow: Vec4,
}

/// A wire whose dashes travel along it with the shader's time.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct FlowWireMaterial {
    /// The wire's data; written once when it is spawned.
    #[uniform(0)]
    pub u: FlowWireUniform,
}

impl UiMaterial for FlowWireMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/flow_wire.wesl".into()
    }
}

/// Registers the material and its embedded shader.
pub struct FlowWirePlugin;

impl Plugin for FlowWirePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "shaders/flow_wire.wesl");
        app.add_plugins(UiMaterialPlugin::<FlowWireMaterial>::default());
    }
}

/// Spawns one wire from `from` to `to` (logical px in `parent`'s space) as a node that covers the
/// curve's bounding box. Animated wires get dashes of 12 px every 22 px that travel at 60 px/s.
pub fn spawn_flow_wire(
    commands: &mut Commands,
    materials: &mut Assets<FlowWireMaterial>,
    parent: Entity,
    from: Vec2,
    to: Vec2,
    color: Color,
    animate: bool,
) -> Entity {
    // The tangent of `geom::wire_tangent` (§4.3), and the curve's own bounding box (a backward
    // wire loops outside its two ends).
    let k = super::node_canvas::geom::wire_tangent(from, to);
    let at = |t: f32| {
        let (p1, p2) = (from + Vec2::new(k, 0.0), to - Vec2::new(k, 0.0));
        let u = 1.0 - t;
        from * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + to * (t * t * t)
    };
    let (mut lo, mut hi) = (from.min(to), from.max(to));
    for i in 0..=64 {
        let p = at(i as f32 / 64.0);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let min = lo - Vec2::splat(8.0);
    let max = hi + Vec2::splat(8.0);
    let size = max - min;
    let c = color.to_linear();
    let handle = materials.add(FlowWireMaterial {
        u: FlowWireUniform {
            pts: Vec4::new(from.x - min.x, from.y - min.y, to.x - min.x, to.y - min.y),
            params: Vec4::new(2.0, size.x, size.y, k),
            color: Vec4::new(c.red, c.green, c.blue, c.alpha),
            flow: Vec4::new(60.0, 22.0, 12.0 / 22.0, if animate { 1.0 } else { 0.0 }),
        },
    });
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(min.x),
                top: Val::Px(min.y),
                width: Val::Px(size.x),
                height: Val::Px(size.y),
                ..default()
            },
            MaterialNode(handle),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}
