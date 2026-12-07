//! What an editor needs to draw and edit a graph (session G5, proposal §4.1): the ports of every
//! node (with the variants of a `StaticSwitchEnum` and the ports of subgraphs), the types of the
//! wires, the palette (every node a graph can add, with search words) and a fuzzy search over it.
//!
//! All of it is a pure function of a [`Graph`], the [`NodeLibrary`] and the [`GraphStore`], so the
//! editor model and its tests need no UI.

pub mod layout;

use std::collections::BTreeMap;

use crate::catalog;
use crate::contract;
use crate::library::{NodeLibrary, PortUi};
use crate::lit::Lit;
use crate::model::*;
use crate::ops::{self, PK};
use crate::store::GraphStore;
use crate::ty::{Conv, Dim, Scalar, Ty, convert};

/// The types of every output of every node, by node id (what [`node_types`](crate::node_types) returns).
pub type Types = BTreeMap<String, Vec<(String, Ty)>>;

/// What a node's input port takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accepts {
    /// A number: a float or integer scalar or vector (the polymorphic ports of the intrinsics).
    Number,
    /// Whatever is connected.
    Any,
    /// This type, with the implicit conversions of §2.2.
    Fixed(Ty),
}

/// An input port, as the editor shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct InPort {
    /// The name.
    pub name: String,
    /// What it takes.
    pub accepts: Accepts,
    /// What an unconnected port uses.
    pub default: Option<Lit>,
    /// May stay unconnected without a default.
    pub optional: bool,
    /// Not shown (a library port that keeps its default).
    pub hidden: bool,
    /// The range of the control.
    pub range: Option<(f32, f32)>,
    /// The control.
    pub ui: Option<PortUi>,
}

/// An output port.
#[derive(Clone, Debug, PartialEq)]
pub struct OutPort {
    /// The name (`out` for a node with one value).
    pub name: String,
    /// The type when it is known: from the type pass, or fixed by the node.
    pub ty: Option<Ty>,
}

impl Accepts {
    /// The conversion a wire of type `from` goes through to fit, or `None` if it does not fit.
    pub fn conv(self, from: Ty) -> Option<Conv> {
        match self {
            Accepts::Any => Some(Conv::NONE),
            Accepts::Number => {
                let ok = from.width().is_some()
                    && matches!(from.scalar(), Some(Scalar::F32 | Scalar::I32 | Scalar::U32));
                ok.then(|| Conv {
                    shape: crate::ty::Shape::None,
                    to_float: from.scalar() != Some(Scalar::F32),
                })
            }
            Accepts::Fixed(t) => convert(from, t).ok(),
        }
    }
}

fn is_output_op(op: &Op) -> bool {
    op.is_output()
}

/// The input ports of `node` in `graph`. A `StaticSwitchEnum` has one per variant of its
/// property (prism-c9z.49); a node the library or the store does not know has none.
pub fn input_ports(
    graph: &Graph,
    node: &Node,
    lib: &NodeLibrary,
    store: &GraphStore,
) -> Vec<InPort> {
    let plain = |name: &str, accepts: Accepts| InPort {
        name: name.to_string(),
        accepts,
        default: None,
        optional: false,
        hidden: false,
        range: None,
        ui: None,
    };
    if let Op::StaticSwitchEnum(prop) = &node.op {
        return match graph.property(prop) {
            Some(Property::Variant { values, .. }) => {
                values.iter().map(|v| plain(v, Accepts::Any)).collect()
            }
            _ => Vec::new(),
        };
    }
    let Some(decls) = ops::ports(&node.op, lib, store, Some(&graph.kind)) else {
        return Vec::new();
    };
    let sig = match &node.op {
        Op::Call(path) => lib.get(path),
        _ => None,
    };
    decls
        .into_iter()
        .map(|d| {
            let mut p = plain(
                &d.name,
                match d.kind {
                    PK::Arith | PK::T | PK::TOrScalar => Accepts::Number,
                    PK::Fixed(t) => Accepts::Fixed(t),
                    PK::Any => Accepts::Any,
                },
            );
            p.default = d.default;
            p.optional = d.optional;
            if let Some(i) = sig.and_then(|s| s.inputs.iter().find(|i| i.name == d.name)) {
                p.hidden = i.hidden;
                p.range = i.range;
                p.ui = i.ui;
            }
            p
        })
        .collect()
}

/// The output ports of `node`: the types the type pass found when it found any, what the node
/// declares otherwise (a library function, a subgraph, a property), and a bare `out` for the rest.
pub fn output_ports(
    graph: &Graph,
    node: &Node,
    lib: &NodeLibrary,
    store: &GraphStore,
    types: &Types,
) -> Vec<OutPort> {
    if is_output_op(&node.op) {
        return Vec::new();
    }
    if let Some(outs) = types.get(&node.id) {
        return outs
            .iter()
            .map(|(n, t)| OutPort {
                name: n.clone(),
                ty: Some(*t),
            })
            .collect();
    }
    let one = |ty: Option<Ty>| {
        vec![OutPort {
            name: "out".into(),
            ty,
        }]
    };
    match &node.op {
        Op::Split => ["x", "y", "z", "w"]
            .iter()
            .map(|n| OutPort {
                name: (*n).into(),
                ty: None,
            })
            .collect(),
        Op::SplitMatrix => (0..4)
            .map(|c| OutPort {
                name: format!("c{c}"),
                ty: None,
            })
            .collect(),
        Op::Const(l) => one(Some(l.ty())),
        Op::Call(path) => match lib.get(path) {
            Some(sig) => sig
                .outputs
                .iter()
                .map(|o| OutPort {
                    name: o.name.clone(),
                    ty: Some(o.ty),
                })
                .collect(),
            None => one(None),
        },
        Op::Subgraph(path) => match store.get(path).map(|g| &g.kind) {
            Some(Kind::Subgraph { outputs, .. }) => outputs
                .iter()
                .map(|o| OutPort {
                    name: o.name.clone(),
                    ty: Some(o.ty),
                })
                .collect(),
            _ => one(None),
        },
        Op::Property(name) => match graph.property(name) {
            Some(Property::Param { ty: Ty::Color, .. }) => vec![
                OutPort {
                    name: "rgba".into(),
                    ty: Some(Ty::VEC4),
                },
                OutPort {
                    name: "rgb".into(),
                    ty: Some(Ty::VEC3),
                },
                OutPort {
                    name: "a".into(),
                    ty: Some(Ty::F32),
                },
            ],
            Some(Property::Param { ty, .. } | Property::Instance { ty, .. }) => one(Some(*ty)),
            Some(Property::Texture { dim, .. }) => one(Some(Ty::Texture(*dim))),
            Some(Property::Global { fields, .. }) => fields
                .iter()
                .map(|(n, t)| OutPort {
                    name: n.clone(),
                    ty: Some(*t),
                })
                .collect(),
            _ => one(None),
        },
        Op::SubInput(name) => match &graph.kind {
            Kind::Subgraph { inputs, .. } => {
                one(inputs.iter().find(|p| &p.name == name).map(|p| p.ty))
            }
            _ => one(None),
        },
        Op::Input(f) => one(match &graph.kind {
            Kind::Post => contract::field(contract::POST_INPUT, f),
            Kind::Particle { .. } => contract::field(contract::SPAWN_INPUT, f)
                .or_else(|| contract::field(contract::UPDATE_INPUT, f)),
            _ => contract::field(contract::SURFACE_INPUT, f)
                .or_else(|| contract::field(contract::VERTEX_INPUT, f)),
        }),
        Op::Attribute(name) => one(match &graph.kind {
            Kind::Particle { attributes, .. } => {
                attributes.iter().find(|a| &a.name == name).map(|a| a.ty)
            }
            _ => None,
        }),
        Op::Curve(name) => one(match graph.property(name) {
            Some(Property::Curve { ty, .. }) => Some(*ty),
            _ => None,
        }),
        Op::Gradient(_) => one(Some(Ty::VEC4)),
        Op::PlayerParam(name) => one(match graph.property(name) {
            Some(Property::Param { ty, .. }) => Some(*ty),
            _ => None,
        }),
        Op::SurfaceValue(f) => one(contract::field(contract::SURFACE_OUTPUT, f)),
        Op::LightInput(f) => one(contract::field(contract::LIGHT_INPUT, f)),
        Op::AmbientInput(f) => one(contract::field(contract::AMBIENT_INPUT, f)),
        Op::Pi | Op::Tau | Op::E | Op::Golden | Op::Time | Op::SinTime => one(Some(Ty::F32)),
        _ => one(None),
    }
}

/// The wire that reads output `out` of `node`: `From("n")` for a node with one output, `From("n",
/// "port")` for a node with several.
pub fn wire_from(node: &str, outs: &[OutPort], out: &str) -> Wire {
    if outs.len() <= 1 {
        Wire::From(node.to_string(), None)
    } else {
        Wire::From(node.to_string(), Some(out.to_string()))
    }
}

/// The output of `src` a `From(src, port)` wire reads: `port`, or the only one.
pub fn wire_output<'a>(outs: &'a [OutPort], port: &Option<String>) -> Option<&'a OutPort> {
    match port {
        Some(p) => outs.iter().find(|o| &o.name == p),
        None => outs.first(),
    }
}

/// `true` if connecting `from` to an input of `to` would close a wire loop (`to` already feeds
/// `from`, or they are the same node).
pub fn would_cycle(graph: &Graph, from: &str, to: &str) -> bool {
    if from == to {
        return true;
    }
    // Does `from` (transitively) read `to`?
    let mut seen: Vec<&str> = Vec::new();
    let mut stack: Vec<&str> = vec![from];
    while let Some(n) = stack.pop() {
        if n == to {
            return true;
        }
        if seen.contains(&n) {
            continue;
        }
        seen.push(n);
        if let Some(node) = graph.node(n) {
            for p in &node.inputs.0 {
                if let Wire::From(src, _) = &p.wire {
                    stack.push(src);
                }
            }
        }
    }
    false
}

/// A short type name for a badge (`f32`, `vec3`, `color`).
pub fn short_ty(t: Ty) -> String {
    match t {
        Ty::Scalar(s) => s.wgsl().to_string(),
        Ty::Vec(n, Scalar::F32) => format!("vec{n}"),
        Ty::Vec(n, Scalar::I32) => format!("ivec{n}"),
        Ty::Vec(n, Scalar::U32) => format!("uvec{n}"),
        Ty::Vec(n, Scalar::Bool) => format!("bvec{n}"),
        Ty::Mat(n) => format!("mat{n}"),
        Ty::Texture(_) => "texture".into(),
        Ty::Color => "color".into(),
    }
}

/// What a palette entry creates.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A node of this op (the ops with arguments start with these arguments).
    Op(Op),
    /// A library function (`Call(path)`).
    Call(String),
    /// A subgraph (`Subgraph(path)`), with its ports from the store.
    Subgraph(String),
}

/// One entry of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct PaletteItem {
    /// A unique key (`op:Mul`, `call:bevy_prism::noise::fbm3`, `prop:gain`).
    pub key: String,
    /// The title.
    pub title: String,
    /// The group.
    pub category: String,
    /// Search words.
    pub keywords: String,
    /// The tooltip.
    pub description: String,
    /// What it creates.
    pub item: Item,
    /// The label a new node starts with, when the entry is one flavor of a general node (a
    /// color).
    pub label: Option<String>,
    /// The input ports (names and what they take), for the type filter.
    pub inputs: Vec<(String, Accepts)>,
    /// The type of the first output when the entry fixes it.
    pub output: Option<Ty>,
    /// A compile warning will say why.
    pub deprecated: bool,
    /// The input a wire connects to when several fit (M2: `@node(default_input = ..)`, or the
    /// catalog's table for an intrinsic).
    pub default_input: Option<String>,
    /// The signature the docs pane and the docs popup show: the inputs with what they take and
    /// their defaults.
    pub signature: Vec<SigIn>,
    /// The outputs, with their types when the entry fixes them.
    pub outs: Vec<(String, Option<Ty>)>,
}

/// One input of a palette entry's signature (the docs pane, proposal §4.5).
#[derive(Clone, Debug, PartialEq)]
pub struct SigIn {
    /// The port name.
    pub name: String,
    /// What it takes.
    pub accepts: Accepts,
    /// What an unconnected port uses.
    pub default: Option<Lit>,
}

impl PaletteItem {
    /// The input port a wire of type `ty` connects to: the entry's `default_input` when the wire
    /// fits it (M2), else the first one it fits, preferring an exact type.
    pub fn first_input_for(&self, ty: Ty) -> Option<usize> {
        if let Some(d) = &self.default_input
            && let Some(i) = self.inputs.iter().position(|(n, _)| n == d)
            && self.inputs[i].1.conv(ty).is_some()
        {
            return Some(i);
        }
        let exact = self
            .inputs
            .iter()
            .position(|(_, a)| *a == Accepts::Fixed(ty.value()));
        exact.or_else(|| self.inputs.iter().position(|(_, a)| a.conv(ty).is_some()))
    }
}

#[allow(clippy::too_many_arguments)]
fn item(
    key: String,
    title: &str,
    category: &str,
    keywords: &str,
    description: &str,
    op: Op,
    output: Option<Ty>,
    graph: &Graph,
    lib: &NodeLibrary,
    store: &GraphStore,
) -> PaletteItem {
    let node = Node::new("_", op.clone());
    let ports = input_ports(graph, &node, lib, store);
    let signature = ports
        .iter()
        .filter(|p| !p.hidden)
        .map(|p| SigIn {
            name: p.name.clone(),
            accepts: p.accepts,
            default: p.default.clone(),
        })
        .collect();
    let inputs = ports.into_iter().map(|p| (p.name, p.accepts)).collect();
    let outs = output_ports(graph, &node, lib, store, &Types::new())
        .into_iter()
        .map(|o| (o.name, o.ty))
        .collect();
    PaletteItem {
        default_input: catalog::default_input(op.name()).map(String::from),
        signature,
        outs,
        key,
        title: title.to_string(),
        category: category.to_string(),
        keywords: keywords.to_string(),
        description: description.to_string(),
        item: Item::Op(op),
        label: None,
        inputs,
        output,
        deprecated: false,
    }
}

/// Title case of a file stem: `wet_grade` is `Wet Grade`.
fn stem_title(path: &str) -> String {
    let stem = path
        .rsplit('/')
        .next()
        .and_then(|f| f.strip_suffix(".pgraph"))
        .unwrap_or(path);
    crate::scan::title_case(stem)
}

/// Every node `graph` can add (prism-c9z.39, c9z.46): the compiler's intrinsics, the library's
/// `@node` functions, the subgraphs of the store with their own ports, one entry per property the
/// graph declares, per field of the contract's inputs, the constants (with a color), and the
/// output nodes the graph's kind allows and does not have yet. Sorted by category and title.
pub fn palette_items(graph: &Graph, lib: &NodeLibrary, store: &GraphStore) -> Vec<PaletteItem> {
    let mut v: Vec<PaletteItem> = Vec::new();
    let subgraph = matches!(graph.kind, Kind::Subgraph { .. });
    // Intrinsics (the sources with arguments are listed below, one entry per argument).
    for i in catalog::intrinsics() {
        let name = i.op.name();
        if matches!(
            name,
            "Input"
                | "Property"
                | "Const"
                | "StaticSwitch"
                | "StaticSwitchEnum"
                | "SurfaceValue"
                | "LightInput"
                | "AmbientInput"
        ) {
            continue;
        }
        let out = match i.op {
            Op::Pi | Op::Tau | Op::E | Op::Golden | Op::Time | Op::SinTime => Some(Ty::F32),
            Op::ViewDirection => Some(Ty::VEC3),
            Op::ScreenPosition => Some(Ty::VEC2),
            Op::Cross => Some(Ty::VEC3),
            _ => None,
        };
        let mut it = item(
            format!("op:{name}"),
            name,
            i.category,
            i.keywords,
            i.description,
            i.op.clone(),
            out,
            graph,
            lib,
            store,
        );
        it.title = crate::scan::title_case(&camel_to_snake(name));
        v.push(it);
    }
    // Constants.
    let consts: [(&str, &str, Lit, Option<&str>); 7] = [
        ("Float", "number, scalar, value", Lit::F32(0.0), None),
        ("Vec2", "vector, xy, value", Lit::Vec(vec![0.0; 2]), None),
        ("Vec3", "vector, xyz, value", Lit::Vec(vec![0.0; 3]), None),
        ("Vec4", "vector, xyzw, value", Lit::Vec(vec![0.0; 4]), None),
        ("Int", "integer, whole number, value", Lit::I32(0), None),
        ("Bool", "true, false, flag, value", Lit::Bool(false), None),
        (
            "Color",
            "swatch, rgb, rgba, tint, colour",
            Lit::Rgba([0.5, 0.5, 0.5, 1.0]),
            Some("Color"),
        ),
    ];
    for (title, kw, lit, label) in consts {
        let ty = lit.ty();
        let mut it = item(
            format!("const:{title}"),
            title,
            "Constants",
            kw,
            "A constant value.",
            Op::Const(lit),
            Some(ty),
            graph,
            lib,
            store,
        );
        it.label = label.map(String::from);
        v.push(it);
    }
    // Library functions.
    for s in lib.iter() {
        if lib.is_hidden(&s.path) {
            continue;
        }
        v.push(PaletteItem {
            key: format!("call:{}", s.path),
            title: s.meta.title.clone(),
            category: s.meta.category.clone(),
            keywords: s.meta.keywords.join(", "),
            description: s.meta.description.clone(),
            item: Item::Call(s.path.clone()),
            label: None,
            inputs: s
                .inputs
                .iter()
                .filter(|i| !i.hidden)
                .map(|i| (i.name.clone(), Accepts::Fixed(i.ty)))
                .collect(),
            output: (s.outputs.len() == 1).then(|| s.outputs[0].ty),
            deprecated: s.meta.deprecated.is_some(),
            default_input: s.meta.default_input.clone(),
            signature: s
                .inputs
                .iter()
                .filter(|i| !i.hidden)
                .map(|i| SigIn {
                    name: i.name.clone(),
                    accepts: Accepts::Fixed(i.ty),
                    default: i.default.clone(),
                })
                .collect(),
            outs: s
                .outputs
                .iter()
                .map(|o| (o.name.clone(), Some(o.ty)))
                .collect(),
        });
    }
    // Subgraphs (c9z.46).
    for (path, g) in store.graphs() {
        let Kind::Subgraph { inputs, outputs } = &g.kind else {
            continue;
        };
        v.push(PaletteItem {
            key: format!("sub:{path}"),
            title: if g.name.is_empty() {
                stem_title(path)
            } else {
                crate::scan::title_case(&g.name)
            },
            category: "Subgraphs".into(),
            keywords: format!("subgraph, function, {path}"),
            description: format!("The subgraph `{path}`."),
            item: Item::Subgraph(path.to_string()),
            label: None,
            inputs: inputs
                .iter()
                .map(|p| (p.name.clone(), Accepts::Fixed(p.ty)))
                .collect(),
            output: (outputs.len() == 1).then(|| outputs[0].ty),
            deprecated: false,
            default_input: None,
            signature: inputs
                .iter()
                .map(|p| SigIn {
                    name: p.name.clone(),
                    accepts: Accepts::Fixed(p.ty),
                    default: None,
                })
                .collect(),
            outs: outputs
                .iter()
                .map(|o| (o.name.clone(), Some(o.ty)))
                .collect(),
        });
    }
    // The graph's own properties.
    for p in &graph.properties {
        match p {
            Property::Param { name, ty, .. } | Property::Instance { name, ty, .. } => {
                let kind = if matches!(p, Property::Instance { .. }) {
                    "instance"
                } else {
                    "param"
                };
                v.push(item(
                    format!("prop:{name}"),
                    name,
                    "Properties",
                    &format!("{kind}, property, material, {name}"),
                    &format!("Reads the {kind} `{name}`."),
                    Op::Property(name.clone()),
                    Some(*ty),
                    graph,
                    lib,
                    store,
                ));
            }
            Property::Texture { name, dim, .. } => v.push(item(
                format!("prop:{name}"),
                name,
                "Properties",
                &format!("texture, image, property, {name}"),
                &format!("Reads the texture `{name}`."),
                Op::Property(name.clone()),
                Some(Ty::Texture(*dim)),
                graph,
                lib,
                store,
            )),
            Property::Global { name, .. } => v.push(item(
                format!("prop:{name}"),
                name,
                "Properties",
                &format!("global, property, {name}"),
                &format!("Reads the global `{name}`."),
                Op::Property(name.clone()),
                None,
                graph,
                lib,
                store,
            )),
            Property::Curve { name, ty, .. } => v.push(item(
                format!("curve:{name}"),
                &format!("Curve: {name}"),
                "Particle Curves",
                &format!("curve, over life, table, {name}"),
                &format!("Samples the `#[curve]` `{name}` of the module at `t` (0 to 1)."),
                Op::Curve(name.clone()),
                Some(*ty),
                graph,
                lib,
                store,
            )),
            Property::Gradient { name, .. } => v.push(item(
                format!("gradient:{name}"),
                &format!("Gradient: {name}"),
                "Particle Curves",
                &format!("gradient, color, over life, table, {name}"),
                &format!("Samples the `#[gradient]` `{name}` of the module at `t` (0 to 1)."),
                Op::Gradient(name.clone()),
                Some(Ty::VEC4),
                graph,
                lib,
                store,
            )),
            Property::Variant {
                name, values, ty, ..
            } => {
                if values.is_empty() {
                    if *ty == Ty::BOOL {
                        let flag = crate::compile::shader_def_name(name);
                        v.push(item(
                            format!("switch:{name}"),
                            &format!("Switch: {name}"),
                            "Static",
                            &format!("variant, shader def, switch, {name}"),
                            &format!("Picks `on` or `off` by the variant `{name}`."),
                            Op::StaticSwitch(flag),
                            None,
                            graph,
                            lib,
                            store,
                        ));
                    }
                } else {
                    v.push(item(
                        format!("switch_enum:{name}"),
                        &format!("Switch: {name}"),
                        "Static",
                        &format!("variant, enum, switch, {name}"),
                        &format!(
                            "Picks the input named like the current value of `{name}` ({}).",
                            values.join(", ")
                        ),
                        Op::StaticSwitchEnum(name.clone()),
                        None,
                        graph,
                        lib,
                        store,
                    ));
                }
            }
        }
    }
    // The post and particle targets (G8): what the host's contract gives the hooks.
    match &graph.kind {
        Kind::Post => {
            for (name, ty) in contract::POST_INPUT {
                v.push(item(
                    format!("input:{name}"),
                    &format!("Input: {name}"),
                    "Inputs",
                    &format!("post input, {name}"),
                    "A field of `PostInput`.",
                    Op::Input((*name).into()),
                    Some(*ty),
                    graph,
                    lib,
                    store,
                ));
            }
        }
        Kind::Particle { attributes, .. } => {
            let mut seen: Vec<&str> = Vec::new();
            for (name, ty) in contract::SPAWN_INPUT.iter().chain(contract::UPDATE_INPUT) {
                if seen.contains(name) {
                    continue;
                }
                seen.push(name);
                v.push(item(
                    format!("input:{name}"),
                    &format!("Input: {name}"),
                    "Inputs",
                    &format!("spawn input, update input, particle, {name}"),
                    "A field of `SpawnInput` or `UpdateInput` (`life01` is the particle's age over its life).",
                    Op::Input((*name).into()),
                    Some(*ty),
                    graph,
                    lib,
                    store,
                ));
            }
            for a in attributes {
                v.push(item(
                    format!("attribute:{}", a.name),
                    &format!("Attribute: {}", a.name),
                    "Particle",
                    &format!("attribute, layout, particle, {}", a.name),
                    "The attribute of the particle being spawned or updated, as the hook found it.",
                    Op::Attribute(a.name.clone()),
                    Some(a.ty),
                    graph,
                    lib,
                    store,
                ));
            }
            for p in &graph.properties {
                if let Property::Param { name, ty, .. } = p
                    && matches!(*ty, Ty::F32 | Ty::VEC2 | Ty::VEC3 | Ty::VEC4 | Ty::Color)
                {
                    v.push(item(
                        format!("player_param:{name}"),
                        &format!("Player param: {name}"),
                        "Particle",
                        &format!("param, per instance, vfx, player, {name}"),
                        &format!("The `#[param]` `{name}` as a `Vfx` binds it per instance."),
                        Op::PlayerParam(name.clone()),
                        Some(if *ty == Ty::Color { Ty::VEC4 } else { *ty }),
                        graph,
                        lib,
                        store,
                    ));
                }
            }
        }
        _ => {}
    }
    // The fields the chains read.
    if !subgraph && matches!(graph.kind, Kind::Surface | Kind::Light) {
        let mut seen: Vec<&str> = Vec::new();
        for (name, ty) in contract::SURFACE_INPUT.iter().chain(contract::VERTEX_INPUT) {
            if seen.contains(name) {
                continue;
            }
            seen.push(name);
            v.push(item(
                format!("input:{name}"),
                &format!("Input: {name}"),
                "Inputs",
                &format!("fragment input, vertex input, {name}"),
                "A field of `SurfaceInput` (or `VertexInput` in the vertex chain).",
                Op::Input((*name).into()),
                Some(*ty),
                graph,
                lib,
                store,
            ));
        }
    }
    let light_chains = graph.kind == Kind::Light || matches!(graph.settings.model, Model::Graph(_));
    if light_chains {
        for (name, ty) in contract::LIGHT_INPUT {
            v.push(item(
                format!("light_input:{name}"),
                &format!("Light: {name}"),
                "Light",
                &format!("light input, {name}"),
                "A field of the light the chain is called for.",
                Op::LightInput((*name).into()),
                Some(*ty),
                graph,
                lib,
                store,
            ));
        }
        for (name, ty) in contract::AMBIENT_INPUT {
            v.push(item(
                format!("ambient_input:{name}"),
                &format!("Ambient: {name}"),
                "Light",
                &format!("ambient input, {name}"),
                "A field of the ambient light the chain is called for.",
                Op::AmbientInput((*name).into()),
                Some(*ty),
                graph,
                lib,
                store,
            ));
        }
        for (name, ty) in contract::SURFACE_OUTPUT {
            v.push(item(
                format!("surface_value:{name}"),
                &format!("Surface: {name}"),
                "Light",
                &format!("surface value, {name}"),
                "A field of the surface the light chain shades.",
                Op::SurfaceValue((*name).into()),
                Some(*ty),
                graph,
                lib,
                store,
            ));
        }
    }
    // The output nodes the kind allows and the graph does not have yet.
    let has = |f: fn(&Op) -> bool| graph.nodes.iter().any(|n| f(&n.op));
    let mut outputs: Vec<(&str, Op, bool)> = Vec::new();
    match &graph.kind {
        Kind::Surface => {
            outputs.push((
                "Surface Output",
                Op::SurfaceOutput,
                has(|o| matches!(o, Op::SurfaceOutput)),
            ));
            outputs.push((
                "Vertex Output",
                Op::VertexOutput,
                has(|o| matches!(o, Op::VertexOutput)),
            ));
            if matches!(graph.settings.model, Model::Graph(None)) {
                outputs.push((
                    "Light Output",
                    Op::LightOutput,
                    has(|o| matches!(o, Op::LightOutput)),
                ));
                outputs.push((
                    "Ambient Output",
                    Op::AmbientOutput,
                    has(|o| matches!(o, Op::AmbientOutput)),
                ));
            }
        }
        Kind::Light => {
            outputs.push((
                "Light Output",
                Op::LightOutput,
                has(|o| matches!(o, Op::LightOutput)),
            ));
            outputs.push((
                "Ambient Output",
                Op::AmbientOutput,
                has(|o| matches!(o, Op::AmbientOutput)),
            ));
        }
        Kind::Post => outputs.push((
            "Post Output",
            Op::PostOutput,
            has(|o| matches!(o, Op::PostOutput)),
        )),
        Kind::Particle { .. } => {
            outputs.push((
                "Spawn Output",
                Op::SpawnOutput,
                has(|o| matches!(o, Op::SpawnOutput)),
            ));
            outputs.push((
                "Update Output",
                Op::UpdateOutput,
                has(|o| matches!(o, Op::UpdateOutput)),
            ));
        }
        _ => {}
    }
    for (title, op, exists) in outputs {
        if !exists {
            v.push(item(
                format!("op:{}", op.name()),
                title,
                "Outputs",
                "output, result, master",
                "The graph's output.",
                op,
                None,
                graph,
                lib,
                store,
            ));
        }
    }
    if let Kind::Subgraph { inputs, outputs } = &graph.kind {
        for p in inputs {
            v.push(item(
                format!("sub_input:{}", p.name),
                &format!("Subgraph input: {}", p.name),
                "Subgraph",
                "input, argument, parameter",
                "The value a caller passes in.",
                Op::SubInput(p.name.clone()),
                Some(p.ty),
                graph,
                lib,
                store,
            ));
        }
        for p in outputs {
            v.push(item(
                format!("sub_output:{}", p.name),
                &format!("Subgraph output: {}", p.name),
                "Subgraph",
                "output, result, return",
                "A value the subgraph returns.",
                Op::SubOutput(p.name.clone()),
                None,
                graph,
                lib,
                store,
            ));
        }
    }
    v.sort_by(|a, b| (&a.category, &a.title).cmp(&(&b.category, &b.title)));
    v
}

fn camel_to_snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// A node id not used in `graph`: `base`, then `base_2`, `base_3`, ..
pub fn fresh_id(graph: &Graph, base: &str) -> String {
    let base = if base.is_empty() { "node" } else { base };
    let mut id = base.to_string();
    let mut k = 2;
    while graph.node(&id).is_some() {
        id = format!("{base}_{k}");
        k += 1;
    }
    id
}

/// A new node for `item` at `at`, with an id that is free in `graph`.
pub fn new_node(graph: &Graph, item: &PaletteItem, at: (f32, f32)) -> Node {
    let op = match &item.item {
        Item::Op(op) => op.clone(),
        Item::Call(path) => Op::Call(path.clone()),
        Item::Subgraph(path) => Op::Subgraph(path.clone()),
    };
    node_for_op(graph, op, item.label.clone(), at)
}

/// A new node of `op` at `at`, with an id that is free in `graph`: named after the op (`mul`,
/// `fbm3`, the property it reads, `out` for an output).
pub fn node_for_op(graph: &Graph, op: Op, label: Option<String>, at: (f32, f32)) -> Node {
    let base = match &op {
        Op::SurfaceOutput
        | Op::LightOutput
        | Op::AmbientOutput
        | Op::VertexOutput
        | Op::PostOutput => "out".to_string(),
        Op::SpawnOutput => "spawn".to_string(),
        Op::UpdateOutput => "update".to_string(),
        Op::SubOutput(n) => format!("out_{n}"),
        Op::Const(_) => label
            .as_ref()
            .map_or("value".into(), |l| l.to_ascii_lowercase()),
        Op::Property(n) => n.clone(),
        Op::StaticSwitchEnum(n) => format!("pick_{n}"),
        other => ops::base_name(other),
    };
    let mut n = Node::new(&fresh_id(graph, &base), op);
    n.label = label;
    n.at = at;
    n
}

/// The score of `item` for `query`: every whitespace-separated word must match the title, the
/// category, the keywords or the description (in that order of weight). `Some(0)` for an empty
/// query. The matcher is [`crate::fuzzy`], shared with the command palette.
pub fn search_score(item: &PaletteItem, query: &str) -> Option<i32> {
    crate::fuzzy::score_fields(
        &item.title,
        &item.category,
        &item.keywords,
        &item.description,
        query,
    )
}

/// The entries of `items` that match `query` (and, with `accepts`, have an input port a wire of
/// that type fits), best first. An empty query keeps the palette's order.
pub fn search(items: &[PaletteItem], query: &str, accepts: Option<Ty>) -> Vec<usize> {
    let mut hits: Vec<(usize, i32)> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| accepts.is_none_or(|t| it.first_input_for(t).is_some()))
        .filter_map(|(i, it)| search_score(it, query).map(|s| (i, s)))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.into_iter().map(|(i, _)| i).collect()
}

// -- Properties, promotion and reroutes (session G6) ------------------------------------------

/// Words WESL reserves or the generated module would clash with; a property is not named after one.
const RESERVED: &[&str] = &[
    "params",
    "target",
    "fn",
    "let",
    "var",
    "const",
    "struct",
    "if",
    "else",
    "for",
    "while",
    "loop",
    "return",
    "switch",
    "case",
    "default",
    "break",
    "continue",
    "true",
    "false",
    "override",
    "alias",
    "import",
    "super",
    "package",
    "self",
    "enable",
    "diagnostic",
    "requires",
    "discard",
];

/// Is `name` a valid property name (an identifier that is not a keyword)?
pub fn valid_property_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let ok_first = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    if !ok_first || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!(
            "`{name}` is not a valid name: letters, digits and `_`, not starting with a digit"
        ));
    }
    if name == "_" || name.starts_with("__") || RESERVED.contains(&name) {
        return Err(format!("`{name}` is reserved: pick another name"));
    }
    Ok(())
}

/// A name for a new property: `base`, then `base_2`, `base_3`, .. (free in `graph`).
pub fn fresh_property_name(graph: &Graph, base: &str) -> String {
    let base = if valid_property_name(base).is_ok() {
        base
    } else {
        "value"
    };
    let mut name = base.to_string();
    let mut k = 2;
    while graph.property(&name).is_some() {
        name = format!("{base}_{k}");
        k += 1;
    }
    name
}

/// The kinds of property the editor can add, with the labels the UI shows.
pub const PROPERTY_KINDS: [&str; 7] = [
    "Param", "Texture", "Variant", "Instance", "Global", "Curve", "Gradient",
];

/// The types a param or instance can have in a dynamic material's uniform.
pub const PARAM_TYPES: [Ty; 8] = [
    Ty::F32,
    Ty::VEC2,
    Ty::VEC3,
    Ty::VEC4,
    Ty::Color,
    Ty::U32,
    Ty::I32,
    Ty::Mat(4),
];

/// The default value of a type (zero; opaque white for a color).
pub fn default_lit(ty: Ty) -> Lit {
    match ty {
        Ty::Color => Lit::Rgba([1.0, 1.0, 1.0, 1.0]),
        Ty::Scalar(Scalar::F32) => Lit::F32(0.0),
        Ty::Scalar(Scalar::I32) => Lit::I32(0),
        Ty::Scalar(Scalar::U32) => Lit::U32(0),
        Ty::Scalar(Scalar::Bool) => Lit::Bool(false),
        Ty::Vec(n, Scalar::F32) => Lit::Vec(vec![0.0; n as usize]),
        Ty::Vec(n, Scalar::I32) => Lit::IVec(vec![0; n as usize]),
        Ty::Vec(n, Scalar::U32) => Lit::UVec(vec![0; n as usize]),
        Ty::Vec(n, Scalar::Bool) => Lit::BVec(vec![false; n as usize]),
        Ty::Mat(_) => {
            let mut m = [0.0; 16];
            for i in 0..4 {
                m[i * 5] = 1.0;
            }
            Lit::Mat4(m)
        }
        Ty::Texture(_) => Lit::F32(0.0),
    }
}

/// A new property of `kind` (one of [`PROPERTY_KINDS`]) named `name`, with type `ty` where the
/// kind takes one (a `Texture` is `texture_2d`, a `Variant` is a `bool` off, a `Global` has no
/// members yet).
pub fn new_property(kind: &str, name: &str, ty: Ty) -> Option<Property> {
    let src = Src::default();
    Some(match kind {
        "Param" => Property::Param {
            name: name.into(),
            ty,
            default: default_lit(ty),
            ui: None,
            src,
        },
        "Texture" => Property::Texture {
            name: name.into(),
            dim: Dim::D2,
            optional: false,
            src,
        },
        "Variant" => Property::Variant {
            name: name.into(),
            ty: Ty::BOOL,
            values: Vec::new(),
            default: Lit::Bool(false),
            src,
        },
        "Instance" => Property::Instance {
            name: name.into(),
            ty,
            default: default_lit(ty),
            src,
        },
        "Global" => Property::Global {
            name: name.into(),
            fields: Vec::new(),
            src,
        },
        "Curve" => Property::Curve {
            name: name.into(),
            ty: if matches!(ty, Ty::VEC2 | Ty::VEC3) {
                ty
            } else {
                Ty::F32
            },
            src,
        },
        "Gradient" => Property::Gradient {
            name: name.into(),
            src,
        },
        _ => return None,
    })
}

/// The property `p` renamed to `to`.
fn renamed_property(p: &Property, to: &str) -> Property {
    let mut p = p.clone();
    match &mut p {
        Property::Param { name, .. }
        | Property::Texture { name, .. }
        | Property::Variant { name, .. }
        | Property::Instance { name, .. }
        | Property::Global { name, .. }
        | Property::Curve { name, .. }
        | Property::Gradient { name, .. } => *name = to.to_string(),
    }
    p
}

/// Renames the property `from` to `to`: its declaration and every node that names it
/// (`Property`, `StaticSwitchEnum`, and the def of a variant in a `StaticSwitch` condition).
pub fn rename_property(graph: &mut Graph, from: &str, to: &str) -> Result<(), String> {
    valid_property_name(to)?;
    if from == to {
        return Ok(());
    }
    if graph.property(to).is_some() {
        return Err(format!("the graph already has a property `{to}`"));
    }
    let Some(i) = graph.properties.iter().position(|p| p.name() == from) else {
        return Err(format!("the graph has no property `{from}`"));
    };
    let is_variant = matches!(graph.properties[i], Property::Variant { .. });
    graph.properties[i] = renamed_property(&graph.properties[i], to);
    let (old_def, new_def) = (crate::shader_def_name(from), crate::shader_def_name(to));
    for n in &mut graph.nodes {
        match &mut n.op {
            Op::Property(p) | Op::StaticSwitchEnum(p) if p == from => *p = to.to_string(),
            Op::StaticSwitch(cond) if is_variant => {
                *cond = replace_token(cond, &old_def, &new_def);
            }
            _ => {}
        }
    }
    Ok(())
}

/// `text` with every whole-identifier occurrence of `from` replaced by `to`.
fn replace_token(text: &str, from: &str, to: &str) -> String {
    let mut out = String::new();
    let mut tok = String::new();
    let flush = |tok: &mut String, out: &mut String| {
        if tok == from {
            out.push_str(to);
        } else {
            out.push_str(tok);
        }
        tok.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            tok.push(c);
        } else {
            flush(&mut tok, &mut out);
            out.push(c);
        }
    }
    flush(&mut tok, &mut out);
    out
}

/// The property type a constant becomes when promoted, and its default.
fn promoted(lit: &Lit) -> Option<(Ty, Lit)> {
    Some(match lit {
        Lit::F32(_) => (Ty::F32, lit.clone()),
        Lit::I32(_) => (Ty::I32, lit.clone()),
        Lit::U32(_) => (Ty::U32, lit.clone()),
        Lit::Vec(v) if (2..=4).contains(&v.len()) => {
            (Ty::Vec(v.len() as u8, Scalar::F32), lit.clone())
        }
        Lit::Rgba(_) => (Ty::Color, lit.clone()),
        Lit::Mat4(_) => (Ty::Mat(4), lit.clone()),
        _ => return None,
    })
}

/// **Promote to property** (proposal §3.4): the `Const` node `node` becomes a `Param` of the same
/// value. The node stays (same id, label, position and consumers) and reads the property, so only
/// the layout changes, once. With `port`, the inline constant of that input becomes a new
/// `Property` node wired into it. Returns the name of the new property.
pub fn promote(graph: &mut Graph, node: &str, port: Option<&str>) -> Result<String, String> {
    let Some(n) = graph.node(node) else {
        return Err(format!("the graph has no node `{node}`"));
    };
    let (lit, label) = match port {
        None => match &n.op {
            Op::Const(l) => (l.clone(), n.label.clone().unwrap_or_else(|| n.id.clone())),
            _ => return Err(format!("`{node}` is not a `Const` node")),
        },
        Some(p) => match n.inputs.get(p).map(|x| &x.wire) {
            Some(Wire::Const(l)) => (l.clone(), format!("{}_{p}", n.id)),
            _ => return Err(format!("input `{p}` of `{node}` is not a constant")),
        },
    };
    let Some((ty, default)) = promoted(&lit) else {
        return Err(format!(
            "a `{}` constant cannot become a param (a param is a number, a vector, a color or a matrix)",
            lit.ty().name()
        ));
    };
    let name = fresh_property_name(graph, &label.replace([' ', '-'], "_").to_ascii_lowercase());
    graph.properties.push(Property::Param {
        name: name.clone(),
        ty,
        default,
        ui: None,
        src: Src::default(),
    });
    match port {
        None => {
            if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == node) {
                n.op = Op::Property(name.clone());
            }
        }
        Some(p) => {
            let at = graph.node(node).map_or((0.0, 0.0), |n| n.at);
            let mut prop = node_for_op(
                graph,
                Op::Property(name.clone()),
                None,
                (at.0 - 220.0, at.1),
            );
            prop.at = (at.0 - 220.0, at.1);
            let id = prop.id.clone();
            graph.nodes.push(prop);
            if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == node) {
                n.inputs.set(p, Wire::from(&id));
            }
        }
    }
    Ok(name)
}

/// Inserts a `Reroute` at `at` into the wire that ends at input `port` of `node`; returns its id.
pub fn insert_reroute(
    graph: &mut Graph,
    node: &str,
    port: &str,
    at: (f32, f32),
) -> Result<String, String> {
    let Some(n) = graph.node(node) else {
        return Err(format!("the graph has no node `{node}`"));
    };
    let Some(Wire::From(src, sport)) = n.inputs.get(port).map(|p| p.wire.clone()) else {
        return Err(format!("input `{port}` of `{node}` has no wire"));
    };
    let mut r = node_for_op(graph, Op::Reroute, None, at);
    r.inputs.set("v", Wire::From(src, sport));
    let id = r.id.clone();
    graph.nodes.push(r);
    if let Some(n) = graph.nodes.iter_mut().find(|n| n.id == node) {
        n.inputs.set(port, Wire::from(&id));
    }
    Ok(id)
}

/// The hex color of a group (`#5b8def`) as linear-agnostic sRGB bytes; `None` when it is not one.
pub fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<PaletteItem> {
        let g = Graph::new("t", Kind::Surface);
        palette_items(&g, &NodeLibrary::empty(), &GraphStore::new())
    }

    #[test]
    fn the_palette_lists_intrinsics_constants_and_outputs() {
        let v = items();
        for key in [
            "op:Mul",
            "op:Mix",
            "const:Color",
            "op:SurfaceOutput",
            "input:uv",
        ] {
            assert!(v.iter().any(|i| i.key == key), "{key}");
        }
        let mut keys: Vec<&str> = v.iter().map(|i| i.key.as_str()).collect();
        let n = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), n, "keys are unique");
    }

    #[test]
    fn search_is_fuzzy_over_name_category_and_keywords() {
        let v = items();
        let top = |q: &str| {
            let hits = search(&v, q, None);
            hits.first().map(|&i| v[i].key.clone())
        };
        assert_eq!(top("mul").as_deref(), Some("op:Mul"));
        assert_eq!(top("multiply").as_deref(), Some("op:Mul"), "a keyword");
        assert_eq!(top("clmp").as_deref(), Some("op:Clamp"), "letters in order");
        assert!(search(&v, "zzzzqq", None).is_empty());
        // Every word has to match.
        assert!(search(&v, "mul zzzzqq", None).is_empty());
        let empty = search(&v, "", None);
        assert_eq!(empty.len(), v.len());
    }

    #[test]
    fn the_type_filter_keeps_nodes_with_a_fitting_input() {
        let v = items();
        let hits = search(&v, "", Some(Ty::Texture(crate::ty::Dim::D2)));
        let keys: Vec<&str> = hits.iter().map(|&i| v[i].key.as_str()).collect();
        assert!(keys.contains(&"op:SampleTexture2d"));
        assert!(!keys.contains(&"op:Mul"), "a texture is not a number");
    }

    #[test]
    fn cycles_are_found() {
        let mut g = Graph::new("t", Kind::Surface);
        g.nodes.push(Node::new("a", Op::Add));
        g.nodes
            .push(Node::new("b", Op::Mul).with("a", Wire::from("a")));
        assert!(would_cycle(&g, "b", "b"));
        assert!(would_cycle(&g, "b", "a"), "b reads a: b into a would loop");
        assert!(!would_cycle(&g, "a", "b"));
    }

    #[test]
    fn fresh_ids_do_not_collide() {
        let mut g = Graph::new("t", Kind::Surface);
        g.nodes.push(Node::new("mul", Op::Mul));
        assert_eq!(fresh_id(&g, "mul"), "mul_2");
        assert_eq!(fresh_id(&g, "add"), "add");
    }

    #[test]
    fn number_ports_take_numbers_and_convert_integers() {
        assert_eq!(Accepts::Number.conv(Ty::VEC3), Some(Conv::NONE));
        assert!(Accepts::Number.conv(Ty::I32).unwrap().to_float);
        assert!(Accepts::Number.conv(Ty::BOOL).is_none());
        assert!(
            Accepts::Number
                .conv(Ty::Texture(crate::ty::Dim::D2))
                .is_none()
        );
        assert!(Accepts::Fixed(Ty::VEC3).conv(Ty::VEC2).is_none());
        assert!(Accepts::Fixed(Ty::VEC3).conv(Ty::F32).is_some());
    }
}
