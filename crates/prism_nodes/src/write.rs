//! The canonical `.pgraph` writer (proposal §4.1).
//!
//! The file is machine-owned: nodes sorted by id, one node per line, floats through `write_f32`,
//! positions as integers when they are one, wires on the input side. Parse-then-write of a
//! canonical file is **byte-identical** (a test), and one edit changes one line (moving a node
//! changes only its line; connecting a wire changes only the line of the node that receives it).
//! Comments (`//`) are dropped by a rewrite: the sticky notes are the `comments:` list.

use crate::lit::{Lit, write_f32, write_pos};
use crate::model::*;

/// A string literal with RON escapes.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn opt_str(s: &Option<String>) -> String {
    match s {
        Some(s) => quote(s),
        None => "None".into(),
    }
}

fn pair(p: (f32, f32)) -> String {
    format!("({}, {})", write_pos(p.0), write_pos(p.1))
}

fn model(m: &Model) -> String {
    match m {
        Model::Lit => "Lit".into(),
        Model::Unlit => "Unlit".into(),
        Model::Toon => "Toon".into(),
        Model::Foliage => "Foliage".into(),
        Model::Cloth => "Cloth".into(),
        Model::Custom => "Custom".into(),
        Model::Graph(None) => "Graph".into(),
        Model::Graph(Some(p)) => format!("Graph({})", quote(p)),
    }
}

fn blend(b: Blend) -> String {
    match b {
        Blend::Opaque => "Opaque".into(),
        Blend::Masked(c) => format!("Masked({})", write_f32(c)),
        Blend::AlphaBlend => "AlphaBlend".into(),
        Blend::Premultiplied => "Premultiplied".into(),
        Blend::Additive => "Additive".into(),
        Blend::Multiply => "Multiply".into(),
        Blend::AlphaToCoverage => "AlphaToCoverage".into(),
    }
}

fn settings(s: &Settings) -> String {
    let mut parts = vec![
        format!("model: {}", model(&s.model)),
        format!("blend: {}", blend(s.blend)),
        format!(
            "cull: {}",
            match s.cull {
                Cull::Back => "Back",
                Cull::Front => "Front",
                Cull::None => "None",
            }
        ),
        format!("double_sided: {}", s.double_sided),
        format!("prepass: {}", s.prepass),
        format!("shadows: {}", s.shadows),
    ];
    let d = Settings::default();
    if s.oit != d.oit {
        parts.push(format!("oit: {}", s.oit));
    }
    if s.reads_scene_color != d.reads_scene_color {
        parts.push(format!("reads_scene_color: {}", s.reads_scene_color));
    }
    if s.fog != d.fog {
        parts.push(format!("fog: {}", s.fog));
    }
    if s.depth_write != d.depth_write {
        parts.push(format!("depth_write: {}", s.depth_write));
    }
    if s.depth_test != d.depth_test {
        parts.push(format!("depth_test: {}", s.depth_test));
    }
    if s.render_method != d.render_method {
        parts.push(format!("render_method: {:?}", s.render_method));
    }
    if s.sort_bias != d.sort_bias {
        parts.push(format!("sort_bias: {}", write_f32(s.sort_bias)));
    }
    if s.features != d.features {
        parts.push(format!("features: [{}]", s.features.names().join(", ")));
    }
    if s.normal_space != d.normal_space {
        parts.push("normal_space: World".into());
    }
    if let Some(LightRef::Wesl(p)) = &s.light {
        parts.push(format!("light: Wesl({})", quote(p)));
    }
    format!("({})", parts.join(", "))
}

fn kind(k: &Kind) -> String {
    match k {
        Kind::Subgraph { inputs, outputs } if !(inputs.is_empty() && outputs.is_empty()) => {
            let ports = |v: &[SubPort]| {
                v.iter()
                    .map(|p| format!("(name: {}, ty: {})", quote(&p.name), p.ty.name()))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!(
                "Subgraph(inputs: [{}], outputs: [{}])",
                ports(inputs),
                ports(outputs)
            )
        }
        Kind::Particle { layout, attributes } if layout.is_some() || !attributes.is_empty() => {
            let mut parts: Vec<String> = Vec::new();
            if let Some(l) = layout {
                parts.push(format!("layout: {}", quote(l)));
            }
            if !attributes.is_empty() {
                let ports = attributes
                    .iter()
                    .map(|p| format!("(name: {}, ty: {})", quote(&p.name), p.ty.name()))
                    .collect::<Vec<_>>()
                    .join(", ");
                parts.push(format!("attributes: [{ports}]"));
            }
            format!("Particle({})", parts.join(", "))
        }
        k => k.name().to_string(),
    }
}

fn property(p: &Property) -> String {
    match p {
        Property::Param {
            name,
            ty,
            default,
            ui,
            ..
        } => {
            let mut s = format!(
                "Param(name: {}, ty: {}, default: {}",
                quote(name),
                ty.name(),
                default.ron()
            );
            if let Some(Ui::Range(a, b)) = ui {
                s.push_str(&format!(
                    ", ui: Range({}, {})",
                    write_f32(*a),
                    write_f32(*b)
                ));
            }
            s.push(')');
            s
        }
        Property::Texture {
            name,
            dim,
            optional,
            ..
        } => {
            let mut s = format!("Texture(name: {}, dim: {}", quote(name), dim.name());
            if *optional {
                s.push_str(", optional: true");
            }
            s.push(')');
            s
        }
        Property::Variant {
            name,
            values,
            default: Lit::U32(i),
            ..
        } if !values.is_empty() => format!(
            "Variant(name: {}, values: [{}], default: {})",
            quote(name),
            values
                .iter()
                .map(|v| quote(v))
                .collect::<Vec<_>>()
                .join(", "),
            values.get(*i as usize).map_or("", String::as_str)
        ),
        Property::Variant {
            name, ty, default, ..
        } => format!(
            "Variant(name: {}, ty: {}, default: {})",
            quote(name),
            ty.name(),
            default.ron()
        ),
        Property::Instance {
            name, ty, default, ..
        } => format!(
            "Instance(name: {}, ty: {}, default: {})",
            quote(name),
            ty.name(),
            default.ron()
        ),
        Property::Global { name, fields, .. } if fields.is_empty() => {
            format!("Global(name: {})", quote(name))
        }
        Property::Global { name, fields, .. } => format!(
            "Global(name: {}, fields: [{}])",
            quote(name),
            fields
                .iter()
                .map(|(n, t)| format!("(name: {}, ty: {})", quote(n), t.name()))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Property::Curve { name, ty, .. } => {
            format!("Curve(name: {}, ty: {})", quote(name), ty.name())
        }
        Property::Gradient { name, .. } => format!("Gradient(name: {})", quote(name)),
    }
}

fn op(o: &Op) -> String {
    match o {
        Op::Input(s)
        | Op::Property(s)
        | Op::Swizzle(s)
        | Op::StaticSwitch(s)
        | Op::StaticSwitchEnum(s)
        | Op::Call(s)
        | Op::SurfaceValue(s)
        | Op::LightInput(s)
        | Op::AmbientInput(s)
        | Op::Subgraph(s)
        | Op::SubInput(s)
        | Op::SubOutput(s)
        | Op::Attribute(s)
        | Op::Curve(s)
        | Op::Gradient(s)
        | Op::PlayerParam(s) => format!("{}({})", o.name(), quote(s)),
        Op::Const(l) => format!("Const({})", l.ron()),
        Op::Cast(t) => format!("Cast({})", t.name()),
        Op::Compare(c) => format!("Compare({})", c.name()),
        Op::Bitcast(t) => format!("Bitcast({})", t.name()),
        Op::Transform(f, t, k) => format!("Transform({}, {}, {})", f.name(), t.name(), k.name()),
        Op::Expression(code, t) => format!("Expression({}, {})", quote(code), t.name()),
        other => other.name().to_string(),
    }
}

fn wire(w: &Wire) -> String {
    match w {
        Wire::From(n, None) => format!("From({})", quote(n)),
        Wire::From(n, Some(p)) => format!("From({}, {})", quote(n), quote(p)),
        Wire::Const(l) => format!("Const({})", l.ron()),
    }
}

fn node(n: &Node) -> String {
    let mut s = format!("(id: {}, op: {}", quote(&n.id), op(&n.op));
    if let Some(l) = &n.label {
        s.push_str(&format!(", label: {}", quote(l)));
    }
    if !n.inputs.is_empty() {
        let ports: Vec<String> = n
            .inputs
            .0
            .iter()
            .map(|p| format!("{}: {}", p.name, wire(&p.wire)))
            .collect();
        s.push_str(&format!(", in: ({})", ports.join(", ")));
    }
    if let Some(v) = &n.look {
        let mut parts: Vec<String> = Vec::new();
        if let Some(e) = v.eye {
            parts.push(format!("eye: {e}"));
        }
        if let Some(x) = &v.size {
            parts.push(format!("size: {x}"));
        }
        if let Some(x) = &v.shape {
            parts.push(format!("shape: {x}"));
        }
        if !parts.is_empty() {
            s.push_str(&format!(", look: ({})", parts.join(", ")));
        }
    }
    if n.mute {
        s.push_str(", mute: true");
    }
    s.push_str(&format!(", at: {})", pair(n.at)));
    s
}

/// Writes `g` in canonical form (always with the current format version and a final newline).
pub fn write(g: &Graph) -> String {
    let mut out = String::new();
    let mut line = |s: String| {
        out.push_str(&s);
        out.push('\n');
    };
    line("Graph(".into());
    line(format!("    version: {CURRENT_VERSION},"));
    line(format!("    kind: {},", kind(&g.kind)));
    line(format!("    contract: {},", quote(&g.contract)));
    if !g.name.is_empty() {
        line(format!("    name: {},", quote(&g.name)));
    }
    line(format!("    host: {},", opt_str(&g.host)));
    line(format!("    settings: {},", settings(&g.settings)));
    if g.properties.is_empty() {
        line("    properties: [],".into());
    } else {
        line("    properties: [".into());
        for p in &g.properties {
            line(format!("        {},", property(p)));
        }
        line("    ],".into());
    }
    if g.nodes.is_empty() {
        line("    nodes: [],".into());
    } else {
        line("    nodes: [".into());
        let mut nodes: Vec<&Node> = g.nodes.iter().collect();
        nodes.sort_by(|a, b| a.id.cmp(&b.id));
        for n in nodes {
            line(format!("        {},", node(n)));
        }
        line("    ],".into());
    }
    if !g.groups.is_empty() {
        line("    groups: [".into());
        for gr in &g.groups {
            let mut members: Vec<&String> = gr.nodes.iter().collect();
            members.sort();
            let list: Vec<String> = members.iter().map(|m| quote(m)).collect();
            let mut s = format!("(title: {}, nodes: [{}]", quote(&gr.title), list.join(", "));
            if let Some(c) = &gr.color {
                s.push_str(&format!(", color: Hex({})", quote(c)));
            }
            s.push(')');
            line(format!("        {s},"));
        }
        line("    ],".into());
    }
    if !g.comments.is_empty() {
        line("    comments: [".into());
        for c in &g.comments {
            line(format!(
                "        (text: {}, at: {}, size: {}),",
                quote(&c.text),
                pair(c.at),
                pair(c.size)
            ));
        }
        line("    ],".into());
    }
    if let Some(p) = &g.preview {
        let mut parts: Vec<String> = Vec::new();
        if let Some(l) = p.light {
            parts.push(format!("light: ({}, {})", write_f32(l.0), write_f32(l.1)));
        }
        if let Some(x) = &p.size {
            parts.push(format!("size: {x}"));
        }
        if let Some(x) = &p.mesh {
            parts.push(format!("mesh: {x}"));
        }
        if let Some(x) = &p.lighting {
            parts.push(format!("lighting: {x}"));
        }
        if let Some(x) = &p.background {
            parts.push(format!("background: {x}"));
        }
        if let Some(x) = &p.pin {
            parts.push(format!("pin: {}", quote(x)));
        }
        if !parts.is_empty() {
            line(format!("    preview: ({}),", parts.join(", ")));
        }
    }
    line(")".into());
    out
}
