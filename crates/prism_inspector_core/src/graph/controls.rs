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
use prism_nodes::edit::{InPort, PARAM_TYPES};
use prism_nodes::{Blend, Dim, Lit, Model, Op, Property, Ty, Ui, Wire};

use super::editor::{NodesPanelCommand, Session};
use super::properties::{
    BLENDS, CULLS, MODELS, NORMAL_SPACES, PortList, PropertyPart, RENDER_METHODS, SettingsPart,
    VARIANT_TYPES, blend_index, default_control, edit_property, edit_settings, format_named_types,
    model_index,
};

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
    /// Whether the node is muted (bypassed, M1).
    Mute {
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
    /// A part of a property of the graph (its default, its range, its type, ..).
    Prop {
        /// The property.
        name: String,
        /// The part.
        part: PropertyPart,
    },
    /// The name of a property (a rename).
    PropName {
        /// The property.
        name: String,
    },
    /// A graph setting.
    Setting {
        /// Which one.
        part: SettingsPart,
    },
    /// The graph's name.
    GraphName,
    /// A list of the graph's `kind` (the ports of a subgraph, the attributes of a particle graph),
    /// as text: `base: Vec3, roughness: F32`.
    Ports {
        /// Which list.
        list: PortList,
    },
    /// The title of a group.
    GroupTitle {
        /// The group's index.
        index: usize,
    },
    /// The color of a group (a choice of [`GROUP_COLORS`]).
    GroupColor {
        /// The group's index.
        index: usize,
    },
    /// The text of a sticky note.
    CommentText {
        /// The note's index.
        index: usize,
    },
}

/// The colors a group can have: name and `#rrggbb`.
pub const GROUP_COLORS: [(&str, &str); 6] = [
    ("blue", "#5b8def"),
    ("green", "#58b368"),
    ("amber", "#e0a43a"),
    ("red", "#e05a5a"),
    ("violet", "#9a6fe0"),
    ("grey", "#8a8f99"),
];

impl ControlTarget {
    /// The node the control belongs to (empty for a control of the graph, a group or a note).
    pub fn node(&self) -> &str {
        match self {
            ControlTarget::Const { node }
            | ControlTarget::Input { node, .. }
            | ControlTarget::Label { node }
            | ControlTarget::Mute { node }
            | ControlTarget::Mask { node }
            | ControlTarget::Condition { node }
            | ControlTarget::Property { node } => node,
            _ => "",
        }
    }

    /// The control edits a node (and its widget lives in a node box or the node's panel).
    pub fn is_node(&self) -> bool {
        !self.node().is_empty()
    }
}

/// The files the pickers of the settings list (read from the index of `.pgraph` files and the
/// hand-written light modules).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pickers {
    /// The `kind: Light` graphs (`model: Graph("path")`).
    pub light_graphs: Vec<String>,
    /// The hand-written light modules (`light: Wesl("path")`).
    pub light_modules: Vec<String>,
}

impl Pickers {
    /// What the index of files offers.
    pub fn of(index: &super::PgraphIndex) -> Self {
        Self {
            light_graphs: index
                .files
                .iter()
                .filter(|f| {
                    f.graph
                        .as_ref()
                        .is_some_and(|g| matches!(g.kind, prism_nodes::Kind::Light))
                })
                .map(|f| f.path.clone())
                .collect(),
            light_modules: index.light_modules.keys().cloned().collect(),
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

pub(super) fn kind_of(lit: &Lit, range: Option<(f32, f32)>) -> Option<ControlKind> {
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
    // An output node cannot be muted; every other has the switch.
    if !node.op.is_output() {
        out.push(Control {
            target: ControlTarget::Mute { node: node_id() },
            label: "mute".into(),
            kind: ControlKind::Bool { value: node.mute },
            dimmed: !node.mute,
        });
    }
    out
}

/// The constant `v` as a literal of the same type as `like` (a number edits an `f32` into an
/// `f32` and an `i32` into an `i32`, a vector keeps its width).
pub(super) fn lit_like(like: &Lit, v: &ControlValue) -> Option<Lit> {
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
    control_command_with(s, target, ins, &Pickers::default(), v, is_final)
}

/// [`control_command`] with the pickers of the settings (the light graphs and light modules).
pub fn control_command_with(
    s: &Session,
    target: &ControlTarget,
    ins: &[InPort],
    pickers: &Pickers,
    v: ControlValue,
    is_final: bool,
) -> Option<NodesPanelCommand> {
    if !target.is_node() {
        return panel_command(s, target, pickers, v, is_final);
    }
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
        ControlTarget::Mute { node: id } => match v {
            ControlValue::Bool(b) => Some(NodesPanelCommand::SetMute {
                nodes: vec![id.clone()],
                mute: b,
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
        _ => None,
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

fn choice(options: Vec<String>, selected: usize) -> ControlKind {
    ControlKind::Choice {
        options,
        selected: Some(selected),
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn number(value: f32) -> ControlKind {
    ControlKind::Number {
        value,
        int: false,
        range: None,
    }
}

/// The control for a part of a property, for a graph-level target (not a node's).
fn prop_control(s: &Session, name: &str, part: &PropertyPart) -> Option<ControlKind> {
    let p = s.graph.property(name)?;
    Some(match (part, p) {
        (PropertyPart::Default, p) => default_control(p)?,
        (PropertyPart::Min | PropertyPart::Max, Property::Param { ty, ui, .. })
            if *ty == Ty::F32 =>
        {
            let Ui::Range(a, b) = ui.unwrap_or(Ui::Range(0.0, 1.0));
            number(if *part == PropertyPart::Min { a } else { b })
        }
        (PropertyPart::Type, Property::Param { ty, .. } | Property::Instance { ty, .. }) => choice(
            PARAM_TYPES.iter().map(|t| t.name()).collect(),
            PARAM_TYPES.iter().position(|t| t == ty).unwrap_or(0),
        ),
        (PropertyPart::Type, Property::Variant { ty, .. }) => choice(
            VARIANT_TYPES.iter().map(|t| t.name()).collect(),
            VARIANT_TYPES.iter().position(|t| t == ty).unwrap_or(0),
        ),
        (PropertyPart::Dim, Property::Texture { dim, .. }) => choice(
            Dim::ALL.iter().map(|d| d.name().to_string()).collect(),
            Dim::ALL.iter().position(|d| d == dim).unwrap_or(0),
        ),
        (PropertyPart::Optional, Property::Texture { optional, .. }) => {
            ControlKind::Bool { value: *optional }
        }
        (PropertyPart::Values, Property::Variant { values, .. }) => ControlKind::Text {
            value: values.join(", "),
        },
        (PropertyPart::Members, Property::Global { fields, .. }) => ControlKind::Text {
            value: format_named_types(fields.iter().map(|(n, t)| (n.as_str(), *t))),
        },
        _ => return None,
    })
}

/// The control a graph-level target is, with its current value; `None` when it does not apply now
/// (a cutoff of a blend that is not `Masked`, a property that is gone).
pub fn panel_control(s: &Session, t: &ControlTarget, pickers: &Pickers) -> Option<Control> {
    let g = &s.graph;
    let set = &g.settings;
    let flag = |label: &str, v: bool| (label.to_string(), ControlKind::Bool { value: v });
    let (label, kind) = match t {
        ControlTarget::Prop { name, part } => (
            format!("{part:?}").to_lowercase(),
            prop_control(s, name, part)?,
        ),
        ControlTarget::PropName { name } => (
            "name".to_string(),
            ControlKind::Text {
                value: name.clone(),
            },
        ),
        ControlTarget::GraphName => (
            "name".into(),
            ControlKind::Text {
                value: g.name.clone(),
            },
        ),
        ControlTarget::Ports { list } => (
            list.label().into(),
            ControlKind::Text {
                value: format_named_types(list.items(&g.kind)?),
            },
        ),
        ControlTarget::GroupTitle { index } => (
            "title".into(),
            ControlKind::Text {
                value: g.groups.get(*index)?.title.clone(),
            },
        ),
        ControlTarget::GroupColor { index } => {
            let c = g.groups.get(*index)?.color.as_deref();
            (
                "color".into(),
                ControlKind::Choice {
                    options: GROUP_COLORS.iter().map(|(n, _)| n.to_string()).collect(),
                    selected: GROUP_COLORS.iter().position(|(_, h)| Some(*h) == c),
                },
            )
        }
        ControlTarget::CommentText { index } => (
            "text".into(),
            ControlKind::Text {
                value: g.comments.get(*index)?.text.clone(),
            },
        ),
        ControlTarget::Setting { part } => match part {
            SettingsPart::Model => (
                "model".into(),
                choice(names(&MODELS), model_index(&set.model)),
            ),
            SettingsPart::LightGraph => {
                if !matches!(set.model, Model::Graph(_)) {
                    return None;
                }
                let mut options = vec!["(this graph's own chains)".to_string()];
                options.extend(pickers.light_graphs.iter().cloned());
                let selected = match &set.model {
                    Model::Graph(Some(p)) => pickers
                        .light_graphs
                        .iter()
                        .position(|x| x == p)
                        .map(|i| i + 1),
                    _ => Some(0),
                };
                (
                    "light graph".into(),
                    ControlKind::Choice { options, selected },
                )
            }
            SettingsPart::LightModule => {
                if set.model != Model::Custom {
                    return None;
                }
                let mut options = vec!["(none)".to_string()];
                options.extend(pickers.light_modules.iter().cloned());
                let selected = match &set.light {
                    Some(prism_nodes::LightRef::Wesl(p)) => pickers
                        .light_modules
                        .iter()
                        .position(|x| x == p)
                        .map(|i| i + 1),
                    None => Some(0),
                };
                (
                    "light module".into(),
                    ControlKind::Choice { options, selected },
                )
            }
            SettingsPart::Blend => (
                "blend".into(),
                choice(names(&BLENDS), blend_index(&set.blend)),
            ),
            SettingsPart::Cutoff => match set.blend {
                Blend::Masked(c) => ("cutoff".into(), number(c)),
                _ => return None,
            },
            SettingsPart::Cull => (
                "cull".into(),
                choice(
                    names(&CULLS),
                    match set.cull {
                        prism_nodes::Cull::Back => 0,
                        prism_nodes::Cull::Front => 1,
                        prism_nodes::Cull::None => 2,
                    },
                ),
            ),
            SettingsPart::DoubleSided => flag("double sided", set.double_sided),
            SettingsPart::Prepass => flag("prepass", set.prepass),
            SettingsPart::Shadows => flag("shadows", set.shadows),
            SettingsPart::Oit => flag("oit", set.oit),
            SettingsPart::ReadsSceneColor => flag("reads scene color", set.reads_scene_color),
            SettingsPart::Fog => flag("fog", set.fog),
            SettingsPart::DepthWrite => flag("depth write", set.depth_write),
            SettingsPart::DepthTest => flag("depth test", set.depth_test),
            SettingsPart::RenderMethod => (
                "render method".into(),
                choice(
                    names(&RENDER_METHODS),
                    match set.render_method {
                        prism_nodes::RenderMethod::Auto => 0,
                        prism_nodes::RenderMethod::Forward => 1,
                        prism_nodes::RenderMethod::Deferred => 2,
                    },
                ),
            ),
            SettingsPart::SortBias => ("sort bias".into(), number(set.sort_bias)),
            SettingsPart::Feature(f) => flag(f, set.features.has(f)),
            SettingsPart::NormalSpace => (
                "normal space".into(),
                choice(
                    names(&NORMAL_SPACES),
                    match set.normal_space {
                        prism_nodes::NormalSpace::Tangent => 0,
                        prism_nodes::NormalSpace::World => 1,
                    },
                ),
            ),
        },
        _ => return None,
    };
    Some(Control {
        target: t.clone(),
        label,
        kind,
        dimmed: false,
    })
}

/// The command a graph-level control's new value is.
pub fn panel_command(
    s: &Session,
    t: &ControlTarget,
    pickers: &Pickers,
    v: ControlValue,
    is_final: bool,
) -> Option<NodesPanelCommand> {
    match t {
        ControlTarget::Prop { name, part } => {
            let p = s.graph.property(name)?;
            let property = edit_property(p, part.clone(), v)?;
            Some(NodesPanelCommand::SetProperty {
                name: name.clone(),
                property: Box::new(property),
                is_final,
            })
        }
        ControlTarget::PropName { name } => match v {
            ControlValue::Text(to) => Some(NodesPanelCommand::RenameProperty {
                from: name.clone(),
                to: to.trim().to_string(),
            }),
            _ => None,
        },
        ControlTarget::GraphName => match v {
            ControlValue::Text(n) => Some(NodesPanelCommand::SetName {
                name: n.trim().to_string(),
            }),
            _ => None,
        },
        ControlTarget::Ports { list } => match v {
            ControlValue::Text(t) => Some(NodesPanelCommand::SetKind {
                kind: Box::new(list.edit(&s.graph.kind, &t)?),
            }),
            _ => None,
        },
        ControlTarget::GroupTitle { index } => match v {
            ControlValue::Text(t) => Some(NodesPanelCommand::SetGroup {
                index: *index,
                title: Some(t),
                color: None,
            }),
            _ => None,
        },
        ControlTarget::GroupColor { index } => match v {
            ControlValue::Choice(i) => Some(NodesPanelCommand::SetGroup {
                index: *index,
                title: None,
                color: Some(Some(GROUP_COLORS.get(i)?.1.to_string())),
            }),
            _ => None,
        },
        ControlTarget::CommentText { index } => match v {
            ControlValue::Text(t) => Some(NodesPanelCommand::SetComment {
                index: *index,
                text: Some(t),
                at: None,
                size: None,
                is_final: true,
            }),
            _ => None,
        },
        ControlTarget::Setting { part } => {
            let settings = edit_settings(
                &s.graph.settings,
                part.clone(),
                v,
                &pickers.light_graphs,
                &pickers.light_modules,
            )?;
            Some(NodesPanelCommand::SetSettings {
                settings: Box::new(settings),
                is_final,
            })
        }
        _ => None,
    }
}

/// The control `t` is now, with its current value (what a widget syncs to).
pub fn current_control(
    s: &Session,
    t: &ControlTarget,
    ins: &[InPort],
    pickers: &Pickers,
) -> Option<Control> {
    if t.is_node() {
        node_controls(s, t.node(), ins)
            .into_iter()
            .find(|c| &c.target == t)
    } else {
        panel_control(s, t, pickers)
    }
}
