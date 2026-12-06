//! What a typed host offers a graph (proposal §3.4, session G8): the Rust type that owns the
//! layout of a `kind: Post` or `kind: Particle` graph, as plain data.
//!
//! A [`HostSchema`] is read from the registries of the host crates (`PostEffectRegistry`,
//! `ParticleModuleRegistry`) by `prism_asset`; this module is Bevy-free, so the check that runs
//! at registration is a pure function ([`check`]) with text-level tests:
//!
//! - the graph's declared properties exist in the host with the same type;
//! - a `Post` graph's nodes only need prepass textures the effect declares in `#[post(reads(..))]`
//!   (a node that `@requires(reads = depth)` in an effect without `reads(depth)` is an error that
//!   names the node);
//! - a `Particle` graph's layout and attributes are the module's (an attribute the Rust type lacks
//!   is an error on the node that writes it, and, if it still gets through, a naga error that the
//!   source map turns back into the same node);
//! - a `PlayerParam` names a param a `Vfx` can bind.
//!
//! [`HostSchema::fill`] is what the editor does when it opens a hosted graph: it declares what the
//! host offers (the properties, the layout), so the palette lists it.

use crate::diag::{GraphDiagnostic, code, did_you_mean};
use crate::edit::default_lit;
use crate::library::{NodeLibrary, Requirement};
use crate::model::*;
use crate::ty::{Dim, Ty};

/// Which contract a host implements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    /// A `PostProcessMaterial`.
    Post,
    /// A `ParticleModule`.
    Particle,
}

impl HostKind {
    /// The `Kind` name a graph of this host has (`Post`).
    pub fn graph_kind(self) -> &'static str {
        match self {
            HostKind::Post => "Post",
            HostKind::Particle => "Particle",
        }
    }

    /// The Rust trait's name, for messages.
    pub fn trait_name(self) -> &'static str {
        match self {
            HostKind::Post => "PostProcessMaterial",
            HostKind::Particle => "ParticleModule",
        }
    }
}

/// A `#[param]` of the host.
#[derive(Clone, Debug, PartialEq)]
pub struct HostParam {
    /// The field's name.
    pub name: String,
    /// Its type.
    pub ty: Ty,
    /// `range = a..=b`.
    pub range: Option<(f32, f32)>,
}

/// The layout of a particle host.
#[derive(Clone, Debug, PartialEq)]
pub struct HostLayout {
    /// The WESL path of its struct (`prism_generated::ember::Ember`, `bevy_prism::vfx::Particle`).
    pub path: String,
    /// Its attributes, in the order of `LayoutDesc::attributes()`.
    pub attributes: Vec<(String, Ty)>,
}

/// A host: the Rust type a graph is written for.
#[derive(Clone, Debug, PartialEq)]
pub struct HostSchema {
    /// Post or particle.
    pub kind: HostKind,
    /// The host's module name (`vignette`, `embers`): what a graph's `host:` says.
    pub name: String,
    /// The Rust type (`game::Vignette`), for messages.
    pub type_path: String,
    /// The `#[param]` fields.
    pub params: Vec<HostParam>,
    /// The `#[texture]` fields (name, optional).
    pub textures: Vec<(String, bool)>,
    /// The `#[variant]` fields of a scalar type.
    pub variants: Vec<(String, Ty)>,
    /// The `#[curve]` fields and the type of each.
    pub curves: Vec<(String, Ty)>,
    /// The `#[gradient]` fields.
    pub gradients: Vec<String>,
    /// The params a `Vfx` can bind per instance.
    pub bindable: Vec<String>,
    /// Post: the prepass textures `#[post(reads(..))]` declares (`depth`, `normal`, `motion`).
    pub reads: Vec<String>,
    /// Particle: the layout.
    pub layout: Option<HostLayout>,
}

impl HostSchema {
    /// A host with nothing declared.
    pub fn new(kind: HostKind, name: &str, type_path: &str) -> Self {
        Self {
            kind,
            name: name.to_string(),
            type_path: type_path.to_string(),
            params: Vec::new(),
            textures: Vec::new(),
            variants: Vec::new(),
            curves: Vec::new(),
            gradients: Vec::new(),
            bindable: Vec::new(),
            reads: Vec::new(),
            layout: None,
        }
    }

    /// The properties a graph declares to read every field of the host, in the host's order
    /// (params, textures, variants, curves, gradients).
    pub fn properties(&self) -> Vec<Property> {
        let src = Src::default();
        let mut v = Vec::new();
        for p in &self.params {
            v.push(Property::Param {
                name: p.name.clone(),
                ty: p.ty,
                default: default_lit(p.ty),
                ui: p.range.map(|(a, b)| Ui::Range(a, b)),
                src,
            });
        }
        for (name, optional) in &self.textures {
            v.push(Property::Texture {
                name: name.clone(),
                dim: Dim::D2,
                optional: *optional,
                src,
            });
        }
        for (name, ty) in &self.variants {
            v.push(Property::Variant {
                name: name.clone(),
                ty: *ty,
                values: Vec::new(),
                default: default_lit(*ty),
                src,
            });
        }
        for (name, ty) in &self.curves {
            v.push(Property::Curve {
                name: name.clone(),
                ty: *ty,
                src,
            });
        }
        for name in &self.gradients {
            v.push(Property::Gradient {
                name: name.clone(),
                src,
            });
        }
        v
    }

    /// Declares in `graph` what the host offers: the properties it does not have yet and, for a
    /// particle graph, the host's layout and attributes (a graph that has a layout already keeps
    /// it: [`check`] reports a difference). Returns the number of things added.
    pub fn fill(&self, graph: &mut Graph) -> usize {
        let mut added = 0;
        for p in self.properties() {
            if graph.property(p.name()).is_none() {
                graph.properties.push(p);
                added += 1;
            }
        }
        if let (Kind::Particle { layout, attributes }, Some(l)) = (&mut graph.kind, &self.layout) {
            if attributes.is_empty() {
                *attributes = l
                    .attributes
                    .iter()
                    .map(|(n, t)| SubPort {
                        name: n.clone(),
                        ty: *t,
                    })
                    .collect();
                added += attributes.len();
            }
            if layout.is_none() && l.path != STANDARD_PARTICLE {
                *layout = Some(l.path.clone());
                added += 1;
            }
        }
        added
    }
}

/// The type of a WGSL spelling (`vec3<f32>`), for the types a layout's attributes have.
pub fn ty_from_wgsl(wgsl: &str) -> Option<Ty> {
    Ty::all()
        .into_iter()
        .filter(|t| !matches!(t, Ty::Color | Ty::Texture(_)))
        .find(|t| t.wgsl() == wgsl)
}

fn what_is(p: &Property) -> &'static str {
    match p {
        Property::Param { .. } => "param",
        Property::Texture { .. } => "texture",
        Property::Variant { .. } => "variant",
        Property::Instance { .. } => "instance",
        Property::Global { .. } => "global",
        Property::Curve { .. } => "curve",
        Property::Gradient { .. } => "gradient",
    }
}

/// Checks `graph` against the host it names. `library` gives what the `Call` nodes require.
/// Returns errors (and warnings) in the order of the file.
pub fn check(graph: &Graph, library: &NodeLibrary, host: &HostSchema) -> Vec<GraphDiagnostic> {
    let mut out: Vec<GraphDiagnostic> = Vec::new();
    let here = format!("`{}` (`{}`)", host.name, host.type_path);
    // The graph and the host implement the same contract.
    let graph_kind = match graph.kind {
        Kind::Post => Some(HostKind::Post),
        Kind::Particle { .. } => Some(HostKind::Particle),
        _ => None,
    };
    if graph_kind != Some(host.kind) {
        out.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!(
                    "the graph is `kind: {}`, but its host {here} is a `{}`",
                    graph.kind.name(),
                    host.kind.trait_name()
                ),
            )
            .at(Src::default())
            .help(format!(
                "a `{}` host takes a `kind: {}` graph",
                host.kind.trait_name(),
                host.kind.graph_kind()
            )),
        );
        return out;
    }
    properties(graph, host, &here, &mut out);
    match host.kind {
        HostKind::Post => post(graph, library, host, &here, &mut out),
        HostKind::Particle => particle(graph, host, &here, &mut out),
    }
    out.sort_by_key(|d| (d.line, d.col));
    out
}

fn properties(graph: &Graph, host: &HostSchema, here: &str, out: &mut Vec<GraphDiagnostic>) {
    for p in &graph.properties {
        let name = p.name();
        let wrong_kind = |out: &mut Vec<GraphDiagnostic>, have: &str, names: Vec<&str>| {
            let mut d = GraphDiagnostic::error(
                code::PROPERTY,
                format!("the graph declares the {} `{name}`, but the host {here} has no {} of that name", what_is(p), what_is(p)),
            )
            .at(p.src());
            let help = match did_you_mean(name, names.iter().copied()) {
                Some(s) => format!("did you mean `{s}`?"),
                None if names.is_empty() => format!("the host has no {have}"),
                None => format!("the host's {have}: {}", names.join(", ")),
            };
            d = d.help(help);
            out.push(d);
        };
        match p {
            Property::Param { ty, .. } => match host.params.iter().find(|h| h.name == name) {
                None => wrong_kind(
                    out,
                    "params",
                    host.params.iter().map(|h| h.name.as_str()).collect(),
                ),
                Some(h) if h.ty != *ty => out.push(
                    GraphDiagnostic::error(
                        code::PROPERTY,
                        format!(
                            "the graph declares `{name}` as `{}`, but the host {here} has a `{}`",
                            ty.name(),
                            h.ty.name()
                        ),
                    )
                    .at(p.src())
                    .help(format!("declare it `ty: {}`", h.ty.name())),
                ),
                Some(_) => {}
            },
            Property::Texture { .. } => {
                if !host.textures.iter().any(|(n, _)| n == name) {
                    wrong_kind(
                        out,
                        "textures",
                        host.textures.iter().map(|(n, _)| n.as_str()).collect(),
                    );
                }
            }
            Property::Variant { .. } => {
                if !host.variants.iter().any(|(n, _)| n == name) {
                    wrong_kind(
                        out,
                        "variants",
                        host.variants.iter().map(|(n, _)| n.as_str()).collect(),
                    );
                }
            }
            Property::Curve { ty, .. } => match host.curves.iter().find(|(n, _)| n == name) {
                None => wrong_kind(
                    out,
                    "curves",
                    host.curves.iter().map(|(n, _)| n.as_str()).collect(),
                ),
                Some((_, h)) if h != ty => out.push(
                    GraphDiagnostic::error(
                        code::PROPERTY,
                        format!(
                            "the graph declares the curve `{name}` as `{}`, but the host {here} has a `ParticleCurve<{}>`",
                            ty.name(),
                            h.name()
                        ),
                    )
                    .at(p.src())
                    .help(format!("declare it `ty: {}`", h.name())),
                ),
                Some(_) => {}
            },
            Property::Gradient { .. } => {
                if !host.gradients.iter().any(|n| n == name) {
                    wrong_kind(
                        out,
                        "gradients",
                        host.gradients.iter().map(String::as_str).collect(),
                    );
                }
            }
            Property::Instance { .. } | Property::Global { .. } => out.push(
                GraphDiagnostic::error(
                    code::PROPERTY,
                    format!(
                        "a `{}` graph has no {}: `{name}` is a property of a surface material",
                        host.kind.graph_kind(),
                        what_is(p)
                    ),
                )
                .at(p.src()),
            ),
        }
    }
}

fn post(
    graph: &Graph,
    library: &NodeLibrary,
    host: &HostSchema,
    here: &str,
    out: &mut Vec<GraphDiagnostic>,
) {
    for n in &graph.nodes {
        let Op::Call(path) = &n.op else { continue };
        let Some(sig) = library.get(path) else {
            continue;
        };
        for r in &sig.requires {
            let Requirement::Reads(what) = r else {
                continue;
            };
            // The source image is always there: `scene::color(uv)` is `sample_source(uv)`.
            if what == "color" || host.reads.iter().any(|h| h == what) {
                continue;
            }
            let title = path.rsplit("::").next().unwrap_or(path);
            out.push(
                GraphDiagnostic::error(
                    code::CONTRACT,
                    format!(
                        "`{title}` reads the prepass {what}, but the effect {here} does not declare `reads({what})`"
                    ),
                )
                .on_node(&n.id, n.src)
                .help(format!(
                    "add `reads({what})` to `#[post(..)]` on `{}` (and `{}Prepass` on the camera), or remove the node",
                    host.type_path.rsplit("::").next().unwrap_or(&host.type_path),
                    {
                        let mut c = what.chars();
                        c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
                    }
                )),
            );
        }
    }
}

fn particle(graph: &Graph, host: &HostSchema, here: &str, out: &mut Vec<GraphDiagnostic>) {
    let Kind::Particle { layout, attributes } = &graph.kind else {
        return;
    };
    let Some(l) = &host.layout else { return };
    let have = layout.as_deref().unwrap_or(STANDARD_PARTICLE);
    if have != l.path {
        out.push(
            GraphDiagnostic::error(
                code::CONTRACT,
                format!(
                    "the graph writes for the layout `{have}`, but the host {here} uses `{}`",
                    l.path
                ),
            )
            .at(Src::default())
            .help(if l.path == STANDARD_PARTICLE {
                "the module uses the standard layout: leave `layout:` out of `kind: Particle(..)`"
                    .to_string()
            } else {
                format!("write `kind: Particle(layout: \"{}\", ..)`", l.path)
            }),
        );
    }
    let names: Vec<&str> = l.attributes.iter().map(|(n, _)| n.as_str()).collect();
    for a in attributes {
        let found = l.attributes.iter().find(|(n, _)| *n == a.name);
        let problem = match found {
            None => Some((
                format!("the layout `{}` has no attribute `{}`", l.path, a.name),
                match did_you_mean(&a.name, names.iter().copied()) {
                    Some(s) => format!(
                        "did you mean `{s}`? the layout's attributes: {}",
                        names.join(", ")
                    ),
                    None => format!("the layout's attributes: {}", names.join(", ")),
                },
            )),
            Some((_, t)) if *t != a.ty => Some((
                format!(
                    "the attribute `{}` is declared `{}`, but the layout `{}` has a `{}`",
                    a.name,
                    a.ty.name(),
                    l.path,
                    t.name()
                ),
                format!("declare it `ty: {}`", t.name()),
            )),
            Some(_) => None,
        };
        let Some((msg, help)) = problem else { continue };
        // On the node that writes it (an output port) or reads it; the kind has no position.
        let mut placed = false;
        for n in &graph.nodes {
            let writes = matches!(n.op, Op::SpawnOutput | Op::UpdateOutput)
                && n.inputs.get(&a.name).is_some();
            let reads = matches!(&n.op, Op::Attribute(x) if *x == a.name);
            if writes {
                out.push(
                    GraphDiagnostic::error(code::PROPERTY, msg.clone())
                        .on_port(&n.id, &a.name, n.src, n.inputs.get(&a.name).map(|p| p.src))
                        .help(help.clone()),
                );
                placed = true;
            } else if reads {
                out.push(
                    GraphDiagnostic::error(code::PROPERTY, msg.clone())
                        .on_node(&n.id, n.src)
                        .help(help.clone()),
                );
                placed = true;
            }
        }
        if !placed {
            out.push(
                GraphDiagnostic::error(code::PROPERTY, msg)
                    .at(Src::default())
                    .help(help),
            );
        }
    }
    for n in &graph.nodes {
        if let Op::PlayerParam(name) = &n.op
            && !host.bindable.iter().any(|b| b == name)
        {
            out.push(
                GraphDiagnostic::error(
                    code::PROPERTY,
                    format!("a `Vfx` cannot bind `{name}` per instance on the host {here}"),
                )
                .on_node(&n.id, n.src)
                .help(format!(
                    "only the first eight `f32`, vector and color `#[param]`s can be bound: {}",
                    host.bindable.join(", ")
                )),
            );
        }
    }
}
