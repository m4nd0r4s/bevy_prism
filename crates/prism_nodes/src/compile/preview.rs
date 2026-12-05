//! Thumbnails and the node preview (proposal §4.2, session G7): what a preview compile writes.
//!
//! Two modes, one machinery:
//!
//! - [`Mode::Preview`](super::Mode::Preview) (**the atlas**): the module's `surface()` is an
//!   `Unlit` material that draws the value of one node in each tile of an atlas. It is **one
//!   `switch` over `in.tag`**: tile `k` carries `MeshTag(k)` and is node `k` of the request, and
//!   each `case` evaluates that node's expression (with its own common subexpressions) and stores
//!   it in `pv_rgb` (and `pv_a`, `pv_mode`). One pipeline serves every node of the graph; a
//!   thumbnail is a uniform write away from a new value.
//! - [`Mode::PreviewNode`](super::Mode::PreviewNode): the same case for **one** node, written
//!   straight into `emissive`, for the material's own sphere ("Preview this node").
//!
//! A node is previewed in the chain it belongs to: a surface node on the tile's `SurfaceInput`
//! (its `uv` is the tile's, `world_position` is made relative to the tile, so a thumbnail does
//! not depend on where its tile sits), a light node with one fixed directional light and the
//! sphere's normal (`l` and `a`, as §3.5 says), with `s` the graph's own surface when the chain
//! reads it. A node nothing can be drawn for has a reason, in [`Compiled::previews`].

use std::collections::HashSet;

use super::emit::{ChainKind, Gen, Root, RootShape, Shared};
use super::ir::Arg;
use super::unit::Prepared;
use super::{Lines, Span};
use crate::contract::{SURFACE_INPUT, field};
use crate::library::{NodeLibrary, StageReq};
use crate::model::{Op, Wire};
use crate::ty::{Dim, Scalar, Ty};

/// Tiles along each side of the atlas.
pub const ATLAS_TILES: u32 = 8;

/// Pixels along each side of a tile.
pub const TILE_PX: u32 = 64;

/// The preview's default light: a directional light from up and to the right of the camera.
pub const PREVIEW_LIGHT_DIR: &str = "normalize(vec3<f32>(0.5, 0.8, 0.4))";

/// The param of a preview material that holds the light's direction (a unit `vec3<f32>`) when
/// [`CompileOptions::preview_light`](super::CompileOptions::preview_light) is on: the editor's
/// "rotate the light" control writes it, a uniform write that costs no compile.
pub const PREVIEW_LIGHT_PARAM: &str = "pv_light";

/// How a node's value is drawn in its thumbnail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    /// An `f32`: gray.
    Scalar,
    /// A `vec2<f32>`: `rg`.
    Vec2,
    /// A `vec3<f32>`: `rgb`.
    Vec3,
    /// A `vec4<f32>` (or a color): `rgb` over a checkerboard, by its alpha.
    Vec4,
    /// An `i32` or `u32`: a color for each value (ids), dark for 0.
    Int,
    /// A `bool`: black or white.
    Bool,
    /// A vector of integers of this width, as floats.
    IntVec(u8),
    /// A vector of bools of this width, as floats.
    BoolVec(u8),
    /// A texture: read at the tile's `uv`, over a checkerboard.
    Texture,
}

impl PreviewKind {
    /// A short phrase for the editor (`rgb`, `gray`).
    pub fn describe(self) -> String {
        match self {
            PreviewKind::Scalar => "gray".into(),
            PreviewKind::Vec2 => "rg".into(),
            PreviewKind::Vec3 => "rgb".into(),
            PreviewKind::Vec4 => "rgba over a checkerboard".into(),
            PreviewKind::Int => "a color per value".into(),
            PreviewKind::Bool => "black or white".into(),
            PreviewKind::IntVec(n) => format!("{n} integers as floats"),
            PreviewKind::BoolVec(n) => format!("{n} booleans as floats"),
            PreviewKind::Texture => "the texture at its `uv`".into(),
        }
    }

    /// The `pv_mode` of the display function: 0 plain, 1 alpha over a checkerboard, 2 ids.
    fn mode(self) -> u32 {
        match self {
            PreviewKind::Vec4 | PreviewKind::Texture => 1,
            PreviewKind::Int => 2,
            _ => 0,
        }
    }

    fn has_alpha(self) -> bool {
        self.mode() == 1
    }
}

/// The chain a previewed node is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewChain {
    /// `surface()` (or a node nothing reads, which is previewed as one).
    Surface,
    /// `light()`.
    Light,
    /// `ambient()`.
    Ambient,
}

/// What a preview compile found out about one requested node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewState {
    /// The node has a tile.
    Ready {
        /// How the value is drawn.
        kind: PreviewKind,
        /// The chain it is evaluated in.
        chain: PreviewChain,
    },
    /// The node has no thumbnail; the text says why.
    Unavailable(String),
}

/// One requested node of a preview compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodePreview {
    /// The node.
    pub node: String,
    /// Its tile: the index in the request (`MeshTag`).
    pub tag: u32,
    /// What it shows, or why not.
    pub state: PreviewState,
}

impl NodePreview {
    /// The node has a tile.
    pub fn ready(&self) -> bool {
        matches!(self.state, PreviewState::Ready { .. })
    }
}

/// A node a preview will draw.
pub(super) struct Plan {
    pub idx: usize,
    pub chain: ChainKind,
    pub kind: PreviewKind,
    /// The chain reads the graph's own surface (`s`): the light chain nodes that do.
    pub needs_surface: bool,
}

/// What each chain of a unit reads (node indices).
struct Cones {
    frag: HashSet<usize>,
    light: HashSet<usize>,
    ambient: HashSet<usize>,
    vertex: HashSet<usize>,
}

fn cones(p: &Prepared<'_>) -> Cones {
    let set = |roots: Vec<usize>| -> HashSet<usize> {
        p.ir.post_order(&roots, false).into_iter().collect()
    };
    let mut vroots: Vec<usize> = p.vertex.into_iter().collect();
    for &v in &p.live {
        if matches!(p.ir.nodes[v].n.op, Op::Varying)
            && let Some(Wire::From(s, _)) = p.ir.nodes[v].n.inputs.get("v").map(|x| &x.wire)
            && let Some(&j) = p.ir.index.get(s.as_str())
        {
            vroots.push(j);
        }
    }
    Cones {
        frag: set(p.surface.into_iter().collect()),
        light: set(p.light.into_iter().collect()),
        ambient: set(p.ambient.into_iter().collect()),
        vertex: set(vroots),
    }
}

/// The kind of preview a value of this type gets.
fn kind_of(ty: Ty) -> Result<PreviewKind, String> {
    Ok(match ty {
        Ty::Scalar(Scalar::F32) => PreviewKind::Scalar,
        Ty::Scalar(Scalar::I32 | Scalar::U32) => PreviewKind::Int,
        Ty::Scalar(Scalar::Bool) => PreviewKind::Bool,
        Ty::Vec(2, Scalar::F32) => PreviewKind::Vec2,
        Ty::Vec(3, Scalar::F32) => PreviewKind::Vec3,
        Ty::Vec(4, Scalar::F32) | Ty::Color => PreviewKind::Vec4,
        Ty::Vec(n, Scalar::I32 | Scalar::U32) => PreviewKind::IntVec(n),
        Ty::Vec(n, Scalar::Bool) => PreviewKind::BoolVec(n),
        Ty::Mat(_) => return Err("a matrix has no thumbnail".into()),
        Ty::Texture(Dim::D2) => PreviewKind::Texture,
        Ty::Texture(d) => {
            return Err(format!(
                "a `{}` texture has no thumbnail: sample it to see a value",
                d.name()
            ));
        }
        Ty::Vec(..) => return Err("this value has no thumbnail".into()),
    })
}

/// Can the node `idx` be drawn, and in which chain? `Err` is the reason the editor shows.
pub(super) fn plan(
    p: &Prepared<'_>,
    lib: &NodeLibrary,
    idx: usize,
    bad: &[(usize, String)],
) -> Result<Plan, String> {
    let n = &p.ir.nodes[idx];
    if let Some((_, why)) = bad.iter().find(|(i, _)| *i == idx) {
        return Err(why.clone());
    }
    if n.n.op.is_output() {
        return Err("an output node has no value of its own".into());
    }
    if matches!(n.n.op, Op::Varying) {
        return Err("a `Varying` carries a vertex value into the fragment chain".into());
    }
    if !n.ok {
        return Err("the node has an error".into());
    }
    let c = cones(p);
    let chain = if c.frag.contains(&idx) {
        ChainKind::Fragment
    } else if c.light.contains(&idx) {
        ChainKind::Light
    } else if c.ambient.contains(&idx) {
        ChainKind::Ambient
    } else if c.vertex.contains(&idx) {
        return Err(
            "it is in the vertex chain (`vertex()`), which a thumbnail does not draw".into(),
        );
    } else {
        // Nothing reads it: it is previewed as a surface value.
        ChainKind::Fragment
    };
    // What the node's own cone reads.
    let mut needs_surface = false;
    for j in p.ir.post_order(&[idx], false) {
        let node = &p.ir.nodes[j];
        if let Some((_, why)) = bad.iter().find(|(i, _)| *i == j) {
            return Err(why.clone());
        }
        match &node.n.op {
            Op::Varying => return Err("it reads a `Varying` (a vertex value)".into()),
            Op::Ddx | Op::Ddy | Op::Fwidth => {
                return Err("it uses screen-space derivatives, which a thumbnail cannot".into());
            }
            Op::Input(f) if field(SURFACE_INPUT, f).is_none() => {
                return Err(format!("it reads `{f}`, an input of `vertex()`"));
            }
            Op::SurfaceValue(_) => needs_surface = true,
            Op::Call(path) => {
                if let Some(sig) = lib.get(path) {
                    if sig.stage == StageReq::Fragment {
                        return Err(format!(
                            "`{path}` samples with screen-space derivatives, which a thumbnail cannot"
                        ));
                    }
                    if !sig.requires.is_empty() {
                        return Err(format!(
                            "`{path}` reads the scene, which the thumbnails do not have"
                        ));
                    }
                    if sig.implicit.iter().any(|i| i.kind.param() == "s") {
                        needs_surface = true;
                    }
                }
            }
            _ => {}
        }
        if let Some((st, why)) = p.ir.stage_of(j) {
            let allowed = match chain {
                ChainKind::Light => matches!(st, StageReq::Fragment | StageReq::Light),
                ChainKind::Ambient => matches!(st, StageReq::Fragment | StageReq::Ambient),
                _ => st == StageReq::Fragment,
            };
            if !allowed {
                return Err(format!("{why} (a {} node)", st.name()));
            }
        }
    }
    let default_out = n.default_out.unwrap_or(0);
    let ty = match &n.n.op {
        Op::Reroute => match &p.dag.args[idx][0] {
            Arg::Wire { src, out, .. } => p.ir.nodes[*src].outs.get(*out).map(|o| o.ty),
            Arg::Lit { lit, .. } => Some(lit.ty()),
            Arg::None => None,
        },
        _ => n.outs.get(default_out).map(|o| o.ty),
    };
    let Some(ty) = ty else {
        return Err("it has no value to show (not connected)".into());
    };
    if n.outs.len() > 1 && n.default_out.is_none() {
        return Err("it has several outputs: preview the node that reads one".into());
    }
    let kind = kind_of(ty)?;
    if kind == PreviewKind::Texture && !matches!(n.n.op, Op::Property(_)) {
        return Err("only a texture property is drawn as a texture".into());
    }
    Ok(Plan {
        idx,
        chain,
        kind,
        needs_surface,
    })
}

/// The roots of one node: its value shaped into `pv_rgb` (and its alpha into `pv_a`) for the
/// atlas, into `s.emissive` for the sphere.
fn roots_of(p: &Prepared<'_>, plan: &Plan, atlas: bool) -> Vec<Root> {
    let node = p.dag.canon[plan.idx];
    let default_out = p.ir.nodes[node].default_out.unwrap_or(0);
    let mut arg = Arg::Wire {
        src: node,
        out: default_out,
        conv: crate::ty::Conv::NONE,
    };
    if matches!(p.ir.nodes[node].n.op, Op::Reroute) {
        arg = p.dag.args[node][0].clone();
    }
    let rgb = match plan.kind {
        PreviewKind::Scalar => RootShape::Splat,
        PreviewKind::Vec2 => RootShape::PadZ,
        PreviewKind::Vec3 => RootShape::Keep,
        PreviewKind::Vec4 => RootShape::Xyz,
        PreviewKind::Int => RootShape::SplatInt,
        PreviewKind::Bool => RootShape::SplatBool,
        PreviewKind::IntVec(n) | PreviewKind::BoolVec(n) => RootShape::CastVec(n),
        PreviewKind::Texture => RootShape::TexelRgb,
    };
    let mut roots = vec![Root {
        target: if atlas { "pv_rgb" } else { "s.emissive" }.into(),
        arg: arg.clone(),
        node: plan.idx,
        port: "out".into(),
        shape: rgb,
    }];
    if atlas && plan.kind.has_alpha() {
        roots.push(Root {
            target: "pv_a".into(),
            arg,
            node: plan.idx,
            port: "out".into(),
            shape: if plan.kind == PreviewKind::Texture {
                RootShape::TexelA
            } else {
                RootShape::W
            },
        });
    }
    roots
}

/// The statements that make `l` or `a`: one fixed directional light and the sphere's normal.
fn synthesized(kind: ChainKind, atlas: bool, light: &str) -> Vec<String> {
    let pos = if atlas {
        "in.world_position - pv_center(in.tag)"
    } else {
        "in.world_position"
    };
    match kind {
        ChainKind::Ambient => vec![
            "    var a: AmbientInput;".into(),
            "    a.N = normalize(in.world_normal);".into(),
            "    a.V = in.view_dir;".into(),
            format!("    a.world_position = {pos};"),
            "    a.diffuse_occlusion = vec3<f32>(1.0);".into(),
            "    a.specular_occlusion = 1.0;".into(),
            "    a.screen_uv = in.screen_uv;".into(),
        ],
        _ => vec![
            "    var l: LightInput;".into(),
            "    l.kind = 0u;".into(),
            "    l.index = 0u;".into(),
            format!("    l.L = {light};"),
            "    l.radiance = vec3<f32>(1.0);".into(),
            "    l.shadow = 1.0;".into(),
            "    l.N = normalize(in.world_normal);".into(),
            "    l.V = in.view_dir;".into(),
            format!("    l.world_position = {pos};"),
        ],
    }
}

/// `lines` indented by `by` more spaces (the spans move with the text).
fn indent(lines: Lines, by: u32) -> Lines {
    let pad = " ".repeat(by as usize);
    lines
        .into_iter()
        .map(|(l, spans)| {
            if l.is_empty() {
                return (l, spans);
            }
            let spans = spans
                .into_iter()
                .map(|s| Span {
                    start: s.start + by,
                    end: s.end.saturating_add(by),
                    ..s
                })
                .collect();
            (format!("{pad}{l}"), spans)
        })
        .collect()
}

/// The surface chain's own statements (`s.base_color = ..;`), what a light node reads as `s`,
/// and the names its variables took.
pub(super) fn surface_body(
    m: &Prepared<'_>,
    shared: &mut Shared,
    module: &str,
    atlas: bool,
    reserve: Vec<String>,
) -> (Lines, Vec<String>) {
    let Some(surface) = m.surface else {
        return (Vec::new(), Vec::new());
    };
    let mut roots = Vec::new();
    for (k, d) in m.ir.nodes[surface].decls.iter().enumerate() {
        if !matches!(m.dag.args[surface][k], Arg::None) {
            roots.push(Root {
                target: format!("s.{}", d.name),
                arg: m.dag.args[surface][k].clone(),
                node: surface,
                port: d.name.clone(),
                shape: RootShape::Keep,
            });
        }
    }
    let mut gen_ = Gen::new(&m.ir, &m.dag, module, shared, ChainKind::Fragment).reserve(reserve);
    if atlas {
        gen_ = gen_.atlas();
    }
    let body = gen_.body(&roots);
    let names = gen_.used_names();
    (body, names)
}

/// The statements of **one** node for the material's sphere: the node's value in `s.emissive`.
/// A light or ambient node gets the synthesized `l` or `a` (and `s`, from the surface chain the
/// caller wrote before these lines, when the chain reads it).
pub(super) fn node_lines(
    p: &Prepared<'_>,
    plan: &Plan,
    shared: &mut Shared,
    module: &str,
    taken: Vec<String>,
    light: &str,
) -> Lines {
    let id = &p.ir.nodes[plan.idx].n.id;
    let mut out: Lines = Vec::new();
    let mut put = |s: &str| out.push((s.to_string(), Vec::new()));
    match plan.chain {
        ChainKind::Light | ChainKind::Ambient => {
            put(&format!(
                "    // Preview of node `{id}`: one fixed directional light and the sphere's normal."
            ));
            for l in synthesized(plan.chain, false, light) {
                put(&l);
            }
        }
        _ => put(&format!("    // Preview of node `{id}`.")),
    }
    let roots = roots_of(p, plan, false);
    let body = Gen::new(&p.ir, &p.dag, module, shared, plan.chain)
        .reserve(taken)
        .body(&roots);
    out.extend(body);
    // `Unlit` draws `base_color + emissive`: the value must be all there is (a light node's
    // preview runs after the graph's own surface chain, which wrote a base color).
    out.push(("    s.base_color = vec3<f32>(0.0);".to_string(), Vec::new()));
    out
}

/// The atlas: `pv_*` variables, one `switch` over `in.tag` with a `case` for each planned node,
/// and the display of the result in `s.emissive`. `plans[k]` is the plan of tag `k` (`None`: a
/// node with no thumbnail, left to `default`).
pub(super) fn atlas_lines(
    p: &Prepared<'_>,
    plans: &[Option<Plan>],
    shared: &mut Shared,
    module: &str,
    light: &str,
) -> Lines {
    let reserve: Vec<String> = ["in", "s", "l", "a", "pv_rgb", "pv_a", "pv_mode"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut out: Lines = Vec::new();
    let put = |out: &mut Lines, s: String| out.push((s, Vec::new()));
    put(&mut out, "    var pv_rgb = vec3<f32>(0.0);".into());
    put(&mut out, "    var pv_a = 1.0;".into());
    put(&mut out, "    var pv_mode = 0u;".into());
    put(&mut out, "    switch in.tag {".into());
    for (tag, plan) in plans.iter().enumerate() {
        let Some(plan) = plan else { continue };
        let id = p.ir.nodes[plan.idx].n.id.clone();
        put(&mut out, format!("        case {tag}u: {{"));
        let mut body: Lines = vec![(format!("    // `{id}`"), Vec::new())];
        let mut taken = reserve.clone();
        if matches!(plan.chain, ChainKind::Light | ChainKind::Ambient) {
            for l in synthesized(plan.chain, true, light) {
                body.push((l, Vec::new()));
            }
            // `s`: the graph's own surface, when the chain reads it.
            body.push(("    var s = default_surface();".into(), Vec::new()));
            if plan.needs_surface {
                let (frag, names) = surface_body(p, shared, module, true, reserve.clone());
                body.extend(frag);
                taken.extend(names);
            }
        }
        let roots = roots_of(p, plan, true);
        let chain = Gen::new(&p.ir, &p.dag, module, shared, plan.chain)
            .atlas()
            .reserve(taken)
            .body(&roots);
        body.extend(chain);
        body.push((format!("    pv_mode = {}u;", plan.kind.mode()), Vec::new()));
        out.extend(indent(body, 8));
        put(&mut out, "        }".into());
    }
    put(&mut out, "        default: {}".into());
    put(&mut out, "    }".into());
    // `Unlit` draws `base_color + emissive`: the value must be all there is.
    put(&mut out, "    s.base_color = vec3<f32>(0.0);".into());
    put(
        &mut out,
        "    s.emissive = pv_show(pv_rgb, pv_a, pv_mode, in.frag_coord.xy);".into(),
    );
    // A sphere tile has a backdrop quad behind it (z = -0.45): the tile is redrawn whole.
    put(&mut out, "    if in.world_position.z < -0.4 {".into());
    put(
        &mut out,
        "        s.emissive = vec3<f32>(0.085, 0.09, 0.105);".into(),
    );
    put(&mut out, "    }".into());
    out
}

/// The functions the atlas's `surface()` calls, written once per module: where tile `tag` is, the
/// mip a 64 px tile reads, and how a value is drawn (clamped to `[0, 1]`, hatched in orange where
/// it was outside, a checkerboard under an alpha, a color per integer, magenta for `NaN`).
pub(super) fn atlas_helpers() -> Lines {
    let text = format!(
        r#"// The center of tile `tag`: tiles are one unit apart, the first at the top left.
fn pv_center(tag: u32) -> vec3<f32> {{
    return vec3<f32>(f32(tag % {n}u) + 0.5, {top:.1} - f32(tag / {n}u), 0.0);
}}

// The mip a {px} px tile reads of a texture (a switch is not uniform: no implicit derivatives).
fn pv_lod(t: texture_2d<f32>) -> f32 {{
    let d = vec2<f32>(textureDimensions(t));
    return max(log2(max(d.x, d.y) / {px}.0), 0.0);
}}

fn pv_id_color(v: f32) -> vec3<f32> {{
    if v == 0.0 {{
        return vec3<f32>(0.1);
    }}
    let h = fract(sin(v * 12.9898 + 4.1414) * 43758.5453);
    return 0.5 + 0.5 * cos(6.2831853 * (vec3<f32>(0.0, 0.33, 0.67) + h));
}}

// Mode 0 draws `rgb`, 1 puts it over a checkerboard by `a`, 2 draws the integer in `rgb.x`.
fn pv_show(rgb: vec3<f32>, a: f32, mode: u32, px: vec2<f32>) -> vec3<f32> {{
    if any(rgb != rgb) || a != a {{
        return vec3<f32>(1.0, 0.0, 1.0);
    }}
    if mode == 2u {{
        return pv_id_color(rgb.x);
    }}
    var c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if mode == 1u {{
        let cell = vec2<i32>(floor(px / 8.0));
        let g = select(0.3, 0.6, (cell.x + cell.y) % 2 == 0);
        c = mix(vec3<f32>(g), c, clamp(a, 0.0, 1.0));
    }}
    var out_of_range = any(rgb != c);
    if mode == 1u {{
        out_of_range = out_of_range || a < 0.0 || a > 1.0;
    }}
    if out_of_range && ((i32(px.x) + i32(px.y)) / 4) % 2 == 0 {{
        c = mix(c, vec3<f32>(1.0, 0.55, 0.1), 0.65);
    }}
    return c;
}}
"#,
        n = ATLAS_TILES,
        top = ATLAS_TILES as f32 - 0.5,
        px = TILE_PX,
    );
    text.lines().map(|l| (l.to_string(), Vec::new())).collect()
}

/// The plans for `ids` in the unit `p` (the open graph): one entry per requested id, with its
/// reason when it has no thumbnail.
pub(super) fn plans_for(
    p: &Prepared<'_>,
    lib: &NodeLibrary,
    ids: &[String],
    bad: &[(usize, String)],
) -> (Vec<Option<Plan>>, Vec<NodePreview>) {
    let mut plans = Vec::with_capacity(ids.len());
    let mut report = Vec::with_capacity(ids.len());
    for (tag, id) in ids.iter().enumerate() {
        let r = match p.ir.index.get(id.as_str()) {
            Some(&i) => plan(p, lib, i, bad),
            None => Err(format!("there is no node `{id}`")),
        };
        match r {
            Ok(pl) => {
                report.push(NodePreview {
                    node: id.clone(),
                    tag: tag as u32,
                    state: PreviewState::Ready {
                        kind: pl.kind,
                        chain: match pl.chain {
                            ChainKind::Light => PreviewChain::Light,
                            ChainKind::Ambient => PreviewChain::Ambient,
                            _ => PreviewChain::Surface,
                        },
                    },
                });
                plans.push(Some(pl));
            }
            Err(why) => {
                report.push(NodePreview {
                    node: id.clone(),
                    tag: tag as u32,
                    state: PreviewState::Unavailable(why),
                });
                plans.push(None);
            }
        }
    }
    (plans, report)
}
