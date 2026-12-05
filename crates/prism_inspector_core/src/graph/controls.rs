//! The controls of a node (session G6, proposal §4.1): what the canvas puts inside the node box
//! and the Nodes tab shows for the selected node, as **data**, with the command each edit becomes.
//! The UI only draws [`Control`]s and turns what the user does into a [`ControlValue`]; this file
//! says which controls a node has and what [`NodesPanelCommand`] a value is, so the same rules
//! hold for the box, the panel and a test with no UI.
//!
//! | Node | Controls |
//! |---|---|
//! | `Const` | its value: a number, a vector, a color or a checkbox |
//! | any input that is not wired | the inline constant (or the default the port uses, dimmed): editing it sets the constant |
//! | `Swizzle` | the mask |
//! | `StaticSwitch` | the condition |
//! | `StaticSwitchEnum`, `Property` | which property |
//! | every node | its label |

use bevy::color::ColorToComponents;
use bevy::math::Vec4;
use bevy::prelude::LinearRgba;
use prism_nodes::edit::InPort;
use prism_nodes::{Lit, Op, Property, Ty, Wire};

use super::editor::{NodesPanelCommand, Session};

/// What a control edits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ControlTarget {
    /// The value of a `Const` node.
    Const {
        /// The node.
        node: String,
    },
    /// The inline constant of an input.
    Input {
        /// The node.
        node: String,
        /// The input.
        port: String,
    },
    /// The label of a node.
    Label {
        /// The node.
        node: String,
    },
    /// The mask of a `Swizzle`.
    Mask {
        /// The node.
        node: String,
    },
    /// The condition of a `StaticSwitch`.
    Condition {
        /// The node.
        node: String,
    },
    /// The property a `StaticSwitchEnum` or a `Property` node names.
    Property {
        /// The node.
        node: String,
    },
}

impl ControlTarget {
    /// The node the control belongs to.
    pub fn node(&self) -> &str {
        match self {
            ControlTarget::Const { node }
            | ControlTarget::Input { node, .. }
            | ControlTarget::Label { node }
            | ControlTarget::Mask { node }
            | ControlTarget::Condition { node }
            | ControlTarget::Property { node } => node,
        }
    }
}

/// The widget a control wants and its current value.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlKind {
    /// A number (`F32`, or an integer when `int`).
    Number {
        /// The value.
        value: f32,
        /// `I32` or `U32`: the input rounds.
        int: bool,
        /// The range a slider would take, when the library gives one.
        range: Option<(f32, f32)>,
    },
    /// A `vec2`, `vec3` or `vec4`.
    Vec {
        /// The value (components beyond `n` are 0).
        value: Vec4,
        /// How many components.
        n: usize,
    },
    /// A linear color.
    Color {
        /// The value.
        value: LinearRgba,
    },
    /// A checkbox.
    Bool {
        /// The value.
        value: bool,
    },
    /// A line of text, committed on Enter or on leaving the field.
    Text {
        /// The value.
        value: String,
    },
    /// A choice among `options`.
    Choice {
        /// The options.
        options: Vec<String>,
        /// The selected one, when the current value is among them.
        selected: Option<usize>,
    },
}

/// One control of a node.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// What it edits.
    pub target: ControlTarget,
    /// The name next to it (the port, `value`, `label`, `mask`, ..).
    pub label: String,
    /// The widget and its value.
    pub kind: ControlKind,
    /// The value shown is the port's default (nothing is set yet): the control is dimmed and
    /// the first edit sets an inline constant.
    pub dimmed: bool,
}

/// What the user gave a control.
#[derive(Clone, Debug, PartialEq)]
pub enum ControlValue {
    /// A number.
    Number(f32),
    /// A vector.
    Vec(Vec4),
    /// A linear color.
    Color(LinearRgba),
    /// A checkbox.
    Bool(bool),
    /// Text.
    Text(String),
    /// The index of the chosen option.
    Choice(usize),
}

fn kind_of(lit: &Lit, range: Option<(f32, f32)>) -> Option<ControlKind> {
    Some(match lit {
        Lit::F32(v) => ControlKind::Number {
            value: *v,
            int: false,
            range,
        },
        Lit::I32(v) => ControlKind::Number {
            value: *v as f32,
            int: true,
            range,
        },
        Lit::U32(v) => ControlKind::Number {
            value: *v as f32,
            int: true,
            range,
        },
        Lit::Bool(b) => ControlKind::Bool { value: *b },
        Lit::Vec(v) if (2..=4).contains(&v.len()) => {
            let mut a = [0.0; 4];
            a[..v.len()].copy_from_slice(v);
            ControlKind::Vec {
                value: Vec4::from_array(a),
                n: v.len(),
            }
        }
        Lit::Rgba(c) => ControlKind::Color {
            value: LinearRgba::new(c[0], c[1], c[2], c[3]),
        },
        _ => return None,
    })
}

/// The controls of node `id`, in the order a panel lists them. `ins` are the node's input ports
/// (from [`Session::inputs`]).
pub fn node_controls(s: &Session, id: &str, ins: &[InPort]) -> Vec<Control> {
    let Some(node) = s.graph.node(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let node_id = || id.to_string();
    match &node.op {
        Op::Const(l) => {
            if let Some(kind) = kind_of(l, None) {
                out.push(Control {
                    target: ControlTarget::Const { node: node_id() },
                    label: "value".into(),
                    kind,
                    dimmed: false,
                });
            }
        }
        Op::Swizzle(m) => out.push(Control {
            target: ControlTarget::Mask { node: node_id() },
            label: "mask".into(),
            kind: ControlKind::Text { value: m.clone() },
            dimmed: false,
        }),
        Op::StaticSwitch(c) => out.push(Control {
            target: ControlTarget::Condition { node: node_id() },
            label: "if".into(),
            kind: ControlKind::Text { value: c.clone() },
            dimmed: false,
        }),
        Op::StaticSwitchEnum(p) => {
            let options: Vec<String> = s
                .graph
                .properties
                .iter()
                .filter(|q| matches!(q, Property::Variant { values, .. } if !values.is_empty()))
                .map(|q| q.name().to_string())
                .collect();
            out.push(Control {
                target: ControlTarget::Property { node: node_id() },
                label: "enum".into(),
                kind: ControlKind::Choice {
                    selected: options.iter().position(|o| o == p),
                    options,
                },
                dimmed: false,
            });
        }
        Op::Property(p) => {
            let options: Vec<String> = s
                .graph
                .properties
                .iter()
                .map(|q| q.name().to_string())
                .collect();
            out.push(Control {
                target: ControlTarget::Property { node: node_id() },
                label: "property".into(),
                kind: ControlKind::Choice {
                    selected: options.iter().position(|o| o == p),
                    options,
                },
                dimmed: false,
            });
        }
        _ => {}
    }
    for p in ins.iter().filter(|p| !p.hidden) {
        let port = node.inputs.get(&p.name);
        if matches!(port.map(|x| &x.wire), Some(Wire::From(..))) {
            continue;
        }
        let (lit, dimmed) = match port.map(|x| &x.wire) {
            Some(Wire::Const(l)) => (Some(l), false),
            _ => (p.default.as_ref(), true),
        };
        let Some(kind) = lit.and_then(|l| kind_of(l, p.range)) else {
            continue;
        };
        out.push(Control {
            target: ControlTarget::Input {
                node: node_id(),
                port: p.name.clone(),
            },
            label: p.name.clone(),
            kind,
            dimmed,
        });
    }
    out.push(Control {
        target: ControlTarget::Label { node: node_id() },
        label: "label".into(),
        kind: ControlKind::Text {
            value: node.label.clone().unwrap_or_default(),
        },
        dimmed: node.label.is_none(),
    });
    out
}

/// The constant `v` as a literal of the same type as `like` (a number edits an `f32` into an
/// `f32` and an `i32` into an `i32`, a vector keeps its width).
fn lit_like(like: &Lit, v: &ControlValue) -> Option<Lit> {
    Some(match (like, v) {
        (Lit::F32(_), ControlValue::Number(x)) => Lit::F32(*x),
        (Lit::I32(_), ControlValue::Number(x)) => Lit::I32(x.round() as i32),
        (Lit::U32(_), ControlValue::Number(x)) => Lit::U32(x.round().max(0.0) as u32),
        (Lit::Bool(_), ControlValue::Bool(b)) => Lit::Bool(*b),
        (Lit::Vec(old), ControlValue::Vec(x)) => Lit::Vec(x.to_array()[..old.len()].to_vec()),
        (Lit::Rgba(_), ControlValue::Color(c)) => Lit::Rgba(c.to_f32_array()),
        _ => return None,
    })
}

/// The command a control's new value is. `None` when the value does not fit the control (a
/// widget that sent the wrong kind) or the node is gone. `ins` are the node's input ports.
pub fn control_command(
    s: &Session,
    target: &ControlTarget,
    ins: &[InPort],
    v: ControlValue,
    is_final: bool,
) -> Option<NodesPanelCommand> {
    let node = s.graph.node(target.node())?;
    match target {
        ControlTarget::Const { node: id } => {
            let Op::Const(like) = &node.op else {
                return None;
            };
            Some(NodesPanelCommand::SetConst {
                node: id.clone(),
                port: None,
                value: lit_like(like, &v)?,
                is_final,
            })
        }
        ControlTarget::Input { node: id, port } => {
            let like = match node.inputs.get(port).map(|p| &p.wire) {
                Some(Wire::Const(l)) => l.clone(),
                _ => ins.iter().find(|p| &p.name == port)?.default.clone()?,
            };
            Some(NodesPanelCommand::SetConst {
                node: id.clone(),
                port: Some(port.clone()),
                value: lit_like(&like, &v)?,
                is_final,
            })
        }
        ControlTarget::Label { node: id } => match v {
            ControlValue::Text(t) => Some(NodesPanelCommand::SetLabel {
                node: id.clone(),
                label: Some(t),
            }),
            _ => None,
        },
        ControlTarget::Mask { node: id } => match v {
            ControlValue::Text(t) => Some(NodesPanelCommand::SetOp {
                node: id.clone(),
                op: Op::Swizzle(t.trim().to_string()),
            }),
            _ => None,
        },
        ControlTarget::Condition { node: id } => match v {
            ControlValue::Text(t) => Some(NodesPanelCommand::SetOp {
                node: id.clone(),
                op: Op::StaticSwitch(t.trim().to_string()),
            }),
            _ => None,
        },
        ControlTarget::Property { node: id } => {
            let ControlValue::Choice(i) = v else {
                return None;
            };
            let names: Vec<&str> = match &node.op {
                Op::StaticSwitchEnum(_) => s
                    .graph
                    .properties
                    .iter()
                    .filter(|q| matches!(q, Property::Variant { values, .. } if !values.is_empty()))
                    .map(Property::name)
                    .collect(),
                _ => s.graph.properties.iter().map(Property::name).collect(),
            };
            let name = names.get(i)?.to_string();
            let op = match &node.op {
                Op::StaticSwitchEnum(_) => Op::StaticSwitchEnum(name),
                _ => Op::Property(name),
            };
            Some(NodesPanelCommand::SetOp {
                node: id.clone(),
                op,
            })
        }
    }
}

/// The type of an inline constant a control would set (for the panel's labels).
pub fn control_type(kind: &ControlKind) -> Option<Ty> {
    Some(match kind {
        ControlKind::Number { int: false, .. } => Ty::F32,
        ControlKind::Number { int: true, .. } => Ty::I32,
        ControlKind::Vec { n, .. } => Ty::Vec(*n as u8, prism_nodes::Scalar::F32),
        ControlKind::Color { .. } => Ty::Color,
        ControlKind::Bool { .. } => Ty::BOOL,
        _ => return None,
    })
}
