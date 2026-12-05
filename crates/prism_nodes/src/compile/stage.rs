//! Pass 4 for the chains of G3: what the `light()`, `ambient()` and subgraph chains can read, and
//! the `graph::stage` and `graph::subgraph` errors of a node in the wrong one (proposal §3.3,
//! §3.5). The surface and vertex chains keep their own checks (`emit::check_stages`); this module
//! adds what the light chains changed for them (a `LightInput` in `surface()`, a subgraph that
//! cannot run there).

use std::collections::HashMap;

use super::ir::{Ir, op_title};
use crate::diag::{GraphDiagnostic, code};
use crate::library::{Implicit, NodeLibrary, StageReq};
use crate::model::*;

// What a node reads from the function it sits in.
/// `in`: the `SurfaceInput` of `surface()` (or the `VertexInput` of `vertex()`).
pub(crate) const IN: u8 = 1;
/// `v`: the `Varyings` of `surface()`.
pub(crate) const VARYING: u8 = 2;
/// The material's generated module (`<name>::params`, its textures).
pub(crate) const MODULE: u8 = 4;
/// `l`, the `LightInput` of `light()`.
pub(crate) const LIGHT: u8 = 8;
/// `a`, the `AmbientInput` of `ambient()`.
pub(crate) const AMBIENT: u8 = 16;
/// `s`, the `Surface` of `light()` and `ambient()`.
pub(crate) const SURFACE: u8 = 32;

/// The chain (the function) a set of nodes becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chain {
    /// `surface()`.
    Fragment,
    /// `vertex()`.
    Vertex,
    /// `light()`.
    Light,
    /// `ambient()`.
    Ambient,
    /// The function of a subgraph.
    Sub,
}

impl Chain {
    /// What the function may read.
    fn may_read(self) -> u8 {
        match self {
            Chain::Fragment => IN | VARYING | MODULE,
            Chain::Vertex => IN | MODULE,
            Chain::Light => MODULE | LIGHT | SURFACE,
            Chain::Ambient => MODULE | AMBIENT | SURFACE,
            Chain::Sub => 0,
        }
    }

    /// The function's name in a message.
    fn function(self) -> &'static str {
        match self {
            Chain::Fragment => "`surface()`",
            Chain::Vertex => "`vertex()`",
            Chain::Light => "`light()`",
            Chain::Ambient => "`ambient()`",
            Chain::Sub => "a subgraph",
        }
    }
}

/// A set of chains a node can be in (a subgraph's stage is the intersection of its nodes').
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Where(u8);

impl Where {
    pub(crate) const ALL: Where = Where(0b1111);
    pub(crate) const FRAGMENT: Where = Where(0b0001);
    pub(crate) const VERTEX: Where = Where(0b0010);
    pub(crate) const LIGHT: Where = Where(0b0100);
    pub(crate) const AMBIENT: Where = Where(0b1000);
    pub(crate) const LIGHTING: Where = Where(0b1100);
    pub(crate) const NONE: Where = Where(0);

    fn bit(c: Chain) -> u8 {
        match c {
            Chain::Fragment => 1,
            Chain::Vertex => 2,
            Chain::Light => 4,
            Chain::Ambient => 8,
            Chain::Sub => 0,
        }
    }

    /// `true` if a node with this stage may sit in `c` (a subgraph chain asks for nothing).
    pub(crate) fn has(self, c: Chain) -> bool {
        c == Chain::Sub || self.0 & Self::bit(c) != 0
    }

    pub(crate) fn and(self, o: Where) -> Where {
        Where(self.0 & o.0)
    }

    pub(crate) fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// `fragment (`surface()`)`, `light() or ambient()`, ..
    pub(crate) fn describe(self) -> String {
        let names: Vec<&str> = [
            (1, "`surface()`"),
            (2, "`vertex()`"),
            (4, "`light()`"),
            (8, "`ambient()`"),
        ]
        .into_iter()
        .filter(|(b, _)| self.0 & b != 0)
        .map(|(_, n)| n)
        .collect();
        if names.is_empty() {
            "no chain".to_string()
        } else {
            names.join(" and ")
        }
    }
}

/// What a compiled subgraph tells its callers.
#[derive(Clone, Debug)]
pub(crate) struct SubInfo {
    /// Where its function may be called.
    pub stage: Where,
    /// Why it is not allowed everywhere (the first node that restricts it).
    pub why: Option<String>,
    /// The name of its function.
    pub name: String,
}

/// The compiled subgraphs by path (what `Subgraph` nodes look up).
pub(crate) type Subs = HashMap<String, SubInfo>;

/// What the node reads from the function it sits in.
pub(crate) fn reads(op: &Op, lib: &NodeLibrary) -> u8 {
    match op {
        Op::Input(_) | Op::Time | Op::SinTime | Op::ViewDirection | Op::ScreenPosition => IN,
        Op::Transform(from, to, _) => {
            let uses_in = |s: Space| matches!(s, Space::Object | Space::Tangent);
            if uses_in(*from) || uses_in(*to) {
                IN
            } else {
                0
            }
        }
        Op::Varying => VARYING,
        Op::Property(_) => MODULE,
        Op::LightInput(_) => LIGHT,
        Op::AmbientInput(_) => AMBIENT,
        Op::SurfaceValue(_) => SURFACE,
        Op::Call(p) => lib.get(p).map_or(0, |sig| {
            sig.implicit.iter().fold(0, |acc, i| {
                acc | match i.kind {
                    Implicit::Light => LIGHT,
                    Implicit::Ambient => AMBIENT,
                    Implicit::Surface => SURFACE,
                }
            })
        }),
        _ => 0,
    }
}

/// The chains `i` can sit in (a node of a light chain is not allowed where it reads what the
/// chain does not have; this is only the stage: derivatives, `textureSample`, vertex and fragment
/// functions).
pub(crate) fn allowed(ir: &Ir<'_>, i: usize, subs: &Subs) -> (Where, Option<String>) {
    let n = ir.nodes[i].n;
    let title = op_title(&n.op);
    match &n.op {
        Op::Subgraph(path) => match subs.get(path) {
            Some(s) => (s.stage, s.why.clone()),
            None => (Where::ALL, None),
        },
        Op::LightInput(_) => (Where::LIGHT, None),
        Op::AmbientInput(_) => (Where::AMBIENT, None),
        Op::SurfaceValue(_) => (Where::LIGHTING, None),
        Op::Call(p) => {
            let Some(sig) = ir.lib.get(p) else {
                return (Where::ALL, None);
            };
            match sig.stage {
                StageReq::Any => (Where::ALL, None),
                StageReq::Fragment => {
                    (Where::FRAGMENT, Some(format!("`{title}` is fragment-only")))
                }
                StageReq::Vertex => (Where::VERTEX, Some(format!("`{title}` is vertex-only"))),
                StageReq::Compute => (Where::NONE, Some(format!("`{title}` is for compute"))),
                // A shading function works in the chain whose input it takes; without one (a BRDF
                // term) in either light chain.
                StageReq::Light | StageReq::Ambient => {
                    let w = match (sig.needs_light(), sig.needs_ambient()) {
                        (true, false) => Where::LIGHT,
                        (false, true) => Where::AMBIENT,
                        (true, true) => Where::NONE,
                        (false, false) => Where::LIGHTING,
                    };
                    (w, Some(format!("`{title}` shades light")))
                }
            }
        }
        op => match ir.stage_of(i) {
            Some((StageReq::Fragment, _)) => (
                Where::FRAGMENT,
                Some(format!("`{}` is fragment-only", op.name())),
            ),
            Some((StageReq::Vertex, _)) => (
                Where::VERTEX,
                Some(format!("`{}` is vertex-only", op.name())),
            ),
            _ => (Where::ALL, None),
        },
    }
}

/// The stage of a subgraph: the intersection of its live nodes' (and the first reason it shrank).
pub(crate) fn sub_stage(ir: &Ir<'_>, live: &[usize], subs: &Subs) -> (Where, Option<String>) {
    let mut w = Where::ALL;
    let mut why = None;
    for &i in live {
        let (a, r) = allowed(ir, i, subs);
        let next = w.and(a);
        if next != w && why.is_none() {
            why = r;
        }
        w = next;
    }
    (w, why)
}

const ROUTE_HELP: &str = "route the value through `SurfaceOutput.custom` and read it with `SurfaceValue(\"custom\")` (the editor's \"Route through custom\" fix does it)";

/// The errors of `nodes` (producers first) in `chain`: reads the chain does not have, and nodes
/// whose stage excludes it.
pub(crate) fn check_chain(
    ir: &Ir<'_>,
    nodes: &[usize],
    chain: Chain,
    subs: &Subs,
) -> Vec<GraphDiagnostic> {
    let mut out = Vec::new();
    for &i in nodes {
        let n = ir.nodes[i].n;
        let title = op_title(&n.op);
        let read = reads(&n.op, ir.lib);
        let func = chain.function();
        let bad = read & !chain.may_read();
        // The surface and vertex chains have their own messages for what they cannot read from
        // `in` and `v`; here only the light chains' values.
        if matches!(chain, Chain::Fragment | Chain::Vertex) {
            if bad & (LIGHT | AMBIENT | SURFACE) != 0 && !matches!(n.op, Op::Call(_)) {
                let what = match &n.op {
                    Op::LightInput(_) => {
                        "the light being shaded (`LightInput`), which only `light()` has"
                    }
                    Op::AmbientInput(_) => {
                        "the indirect light being shaded (`AmbientInput`), which only `ambient()` has"
                    }
                    _ => {
                        "the `Surface` that `surface()` returned, which only `light()` and `ambient()` have"
                    }
                };
                out.push(
                    ir.node_error(
                        i,
                        code::STAGE,
                        format!("`{title}` reads {what}: it is not valid in {func}"),
                    )
                    .help("light nodes go in the chain that ends in `LightOutput` or `AmbientOutput` (`settings.model: Graph`); a value of the surface chain reaches them through `SurfaceOutput.custom`"),
                );
            }
            if let Some(why) = subgraph_problem(ir, i, chain, subs) {
                out.push(why);
            }
            continue;
        }
        if chain == Chain::Sub {
            if bad != 0 {
                out.push(pure_error(ir, i, &title, bad));
            }
            continue;
        }
        // `light()` and `ambient()`.
        if bad != 0 {
            out.push(light_chain_read_error(ir, i, &title, bad, chain));
            continue;
        }
        let (w, why) = allowed(ir, i, subs);
        if w.has(chain) {
            continue;
        }
        // `textureSample` is rewritten as a level 0 sample in a light chain (derivatives are
        // undefined in the light loop's non-uniform control flow).
        if n.op.sample().is_some_and(|(_, level)| !level) {
            continue;
        }
        out.push(light_chain_stage_error(
            ir,
            i,
            &title,
            chain,
            (w, why),
            subs,
        ));
    }
    out
}

/// A `Subgraph` node whose function cannot be called from `chain`.
fn subgraph_problem(ir: &Ir<'_>, i: usize, chain: Chain, subs: &Subs) -> Option<GraphDiagnostic> {
    let n = ir.nodes[i].n;
    let Op::Subgraph(path) = &n.op else {
        return None;
    };
    let s = subs.get(path)?;
    if s.stage.has(chain) {
        return None;
    }
    let help = if s.stage.is_empty() {
        "its nodes never share a chain".to_string()
    } else {
        format!("it can be called from {}", s.stage.describe())
    };
    Some(
        ir.node_error(
            i,
            code::STAGE,
            format!(
                "the subgraph `{}` cannot be called from {}{}",
                s.name,
                chain.function(),
                s.why
                    .as_deref()
                    .map(|w| format!(": {w}"))
                    .unwrap_or_default()
            ),
        )
        .help(help),
    )
}

fn pure_error(ir: &Ir<'_>, i: usize, title: &str, bad: u8) -> GraphDiagnostic {
    let (what, help) = if bad & MODULE != 0 {
        (
            "the material's layout, which a function has not",
            "pass the value in through a `SubInput` (a texture is an input too: it becomes the texture and its sampler)",
        )
    } else if bad & VARYING != 0 {
        (
            "a vertex value, which a function has not",
            "pass the value in through a `SubInput`",
        )
    } else if bad & IN != 0 {
        (
            "the fragment or vertex input (`in`), which a function has not",
            "pass the value in through a `SubInput`",
        )
    } else {
        (
            "the light, ambient or surface value of the chain that calls it, which a function has not",
            "pass the value in through a `SubInput`",
        )
    };
    ir.node_error(
        i,
        code::SUBGRAPH,
        format!("a subgraph is pure: `{title}` reads {what}"),
    )
    .help(help)
}

fn light_chain_read_error(
    ir: &Ir<'_>,
    i: usize,
    title: &str,
    bad: u8,
    chain: Chain,
) -> GraphDiagnostic {
    let func = chain.function();
    let (msg, help) = if bad & VARYING != 0 {
        (
            format!(
                "`{title}` carries a vertex value into the fragment chain; {func} is not part of it"
            ),
            ROUTE_HELP.to_string(),
        )
    } else if bad & IN != 0 {
        (
            format!(
                "`{title}` reads the input of `surface()` (`SurfaceInput`), which {func} does not have"
            ),
            ROUTE_HELP.to_string(),
        )
    } else if bad & AMBIENT != 0 {
        (
            format!("`{title}` reads the indirect light (`AmbientInput`), which only `ambient()` has"),
            "`light()` shades one light: use `LightInput`; the indirect light is the `ambient()` chain's".to_string(),
        )
    } else {
        (
            format!(
                "`{title}` reads the light being shaded (`LightInput`), which only `light()` has"
            ),
            "`ambient()` shades the indirect light: use `AmbientInput`".to_string(),
        )
    };
    ir.node_error(i, code::STAGE, msg).help(help)
}

fn light_chain_stage_error(
    ir: &Ir<'_>,
    i: usize,
    title: &str,
    chain: Chain,
    (w, why): (Where, Option<String>),
    subs: &Subs,
) -> GraphDiagnostic {
    let n = ir.nodes[i].n;
    let func = chain.function();
    let derivative = matches!(n.op, Op::Ddx | Op::Ddy | Op::Fwidth);
    let (msg, help) = if derivative {
        (
            format!(
                "`{title}` is not available in {func}: screen-space derivatives are undefined in the light loop, which is non-uniform control flow"
            ),
            ROUTE_HELP.to_string(),
        )
    } else if matches!(n.op, Op::Subgraph(_)) {
        let name = match &n.op {
            Op::Subgraph(p) => subs.get(p).map_or(p.as_str(), |s| s.name.as_str()),
            _ => unreachable!(),
        };
        (
            format!(
                "the subgraph `{name}` cannot be called from {func}{}",
                why.map(|w| format!(": {w}")).unwrap_or_default()
            ),
            if w.is_empty() {
                "its nodes never share a chain".to_string()
            } else {
                format!("it can be called from {}", w.describe())
            },
        )
    } else if w == Where::FRAGMENT {
        (
            format!(
                "`{title}` is fragment-only (it samples with derivatives), and {func} runs in the light loop, which is non-uniform control flow"
            ),
            format!("{ROUTE_HELP}; or use a `Level` sample"),
        )
    } else if w == Where::VERTEX {
        (
            format!("`{title}` is only valid in the vertex chain, not in {func}"),
            "carry the value into the fragment chain with a `Varying`, then route it through `SurfaceOutput.custom`".to_string(),
        )
    } else if w == Where::LIGHT {
        (
            format!(
                "`{title}` shades one light (it takes the `LightInput`), which {func} does not have"
            ),
            "the indirect light has `AmbientInput` and the ambient functions (`StandardAmbient`)"
                .to_string(),
        )
    } else if w == Where::AMBIENT {
        (
            format!(
                "`{title}` shades the indirect light (it takes the `AmbientInput`), which {func} does not have"
            ),
            "a single light has `LightInput` and the light functions (`StandardLight`)".to_string(),
        )
    } else {
        (
            format!("`{title}` cannot be used in {func}"),
            "it belongs to another contract (a particle block is for particle graphs)".to_string(),
        )
    };
    ir.node_error(i, code::STAGE, msg).help(help)
}
