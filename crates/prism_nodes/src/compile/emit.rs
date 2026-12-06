//! Passes 4 to 10 of the compiler: stages, static conditions, schedule, common subexpressions,
//! inlining, emission and the source map.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::Span;
use super::cond::Cond;
use super::ir::{Arg, Ir, OutDecl};
use super::names::Names;
use crate::diag::{GraphDiagnostic, code};
use crate::library::StageReq;
use crate::lit::write_f32;
use crate::model::*;
use crate::ops::{self, PK};
use crate::ty::{Conv, Shape, Ty};

// ---------------------------------------------------------------------------
// Canonical DAG: reroutes removed, common subexpressions merged
// ---------------------------------------------------------------------------

/// The graph after pass 7: `args[i]` are the inputs of node `i` with every edge pointing at a
/// canonical node (no `Reroute`, one node per distinct expression).
pub(crate) struct Dag {
    pub args: Vec<Vec<Arg>>,
    /// The node that stands for each node (itself unless it was merged into an equal one).
    pub canon: Vec<usize>,
}

/// Follows reroutes and merges nodes with the same op and inputs (hash-consing). A labeled node
/// keeps its identity: the label is a name the author asked for. `order` is producers first.
pub(crate) fn canonicalize(ir: &Ir<'_>, order: &[usize]) -> Dag {
    let mut args: Vec<Vec<Arg>> = ir.nodes.iter().map(|n| n.args.clone()).collect();
    let mut canon: Vec<usize> = (0..ir.nodes.len()).collect();
    let mut seen: HashMap<String, usize> = HashMap::with_capacity(order.len());
    for &i in order {
        let node = &ir.nodes[i];
        // Rewrite the edges.
        for k in 0..args[i].len() {
            let a = args[i][k].clone();
            let Arg::Wire { src, out, conv } = a else {
                continue;
            };
            let src = canon[src];
            args[i][k] = if matches!(ir.nodes[src].n.op, Op::Reroute) {
                // A reroute emits nothing: the edge goes to what the reroute reads.
                match &args[src][0] {
                    Arg::Wire {
                        src: s2, out: o2, ..
                    } => Arg::Wire {
                        src: *s2,
                        out: *o2,
                        conv,
                    },
                    Arg::Lit { lit, .. } => Arg::Lit {
                        lit: lit.clone(),
                        conv,
                    },
                    Arg::None => Arg::None,
                }
            } else {
                Arg::Wire { src, out, conv }
            };
        }
        if matches!(node.n.op, Op::Reroute) || node.n.op.is_output() {
            continue;
        }
        let key = if node.n.label.is_some() {
            format!("#{i}")
        } else {
            format!("{:?}|{:?}", node.n.op, args[i])
        };
        match seen.get(&key) {
            Some(&rep) => canon[i] = rep,
            None => {
                seen.insert(key, i);
            }
        }
    }
    Dag { args, canon }
}

// ---------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------

/// A node's text inside an expression, as byte offsets of the expression.
struct Sp {
    start: usize,
    end: usize,
    node: usize,
    port: Option<String>,
}

/// An expression: text, where each node's text sits, and its operator precedence
/// (3 comparison, 4 `+ -`, 5 `* / %`, 6 unary, 10 call, member or name, 0 needs parentheses
/// anywhere but at the top).
struct Ex {
    text: String,
    spans: Vec<Sp>,
    prec: u8,
}

impl Ex {
    fn new(text: impl Into<String>, prec: u8) -> Self {
        Self {
            text: text.into(),
            spans: Vec::new(),
            prec,
        }
    }

    fn push_str(&mut self, s: &str) {
        self.text.push_str(s);
    }

    /// Appends `child`, in parentheses if `paren`.
    fn push(&mut self, child: Ex, paren: bool) {
        if paren {
            self.text.push('(');
        }
        let off = self.text.len();
        self.text.push_str(&child.text);
        self.spans.extend(child.spans.into_iter().map(|s| Sp {
            start: s.start + off,
            end: s.end + off,
            ..s
        }));
        if paren {
            self.text.push(')');
        }
    }

    fn wrap(mut self, node: usize) -> Ex {
        self.spans.insert(
            0,
            Sp {
                start: 0,
                end: self.text.len(),
                node,
                port: None,
            },
        );
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Only,
}

/// Does `child` need parentheses as an operand of an operator of precedence `parent`? The right
/// operand of an operator of the same precedence does (`a - (b - c)`): the tree is exactly the
/// graph's, never re-associated.
fn needs_paren(child: u8, parent: u8, side: Side) -> bool {
    if parent >= 10 {
        return false;
    }
    child < parent || (child == parent && side == Side::Right && parent > 0)
}

// ---------------------------------------------------------------------------
// Transform: every conversion goes through world space
// ---------------------------------------------------------------------------

/// One step of a `Transform`: a space to world space or back (`Transform(from, to)` is the steps
/// of `from` to world and of world to `to`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hop {
    ObjectToWorld,
    WorldToObject,
    ViewToWorld,
    WorldToView,
    ClipToWorld,
    WorldToClip,
    TangentToWorld,
    WorldToTangent,
}

impl Hop {
    /// The library function the step calls, if any (the contract's `local_to_world*` are imported
    /// with the contract, and the world-to-object normal is written inline).
    pub(crate) fn helper(self, kind: XKind) -> Option<&'static str> {
        let position = kind == XKind::Position;
        Some(match self {
            Hop::ObjectToWorld => return None,
            Hop::WorldToObject => match kind {
                XKind::Position => "bevy_prism::math::inverse_transform_point",
                XKind::Direction => "bevy_prism::math::inverse_transform_direction",
                XKind::Normal => return None,
            },
            Hop::ViewToWorld if position => "bevy_prism::scene::view_to_world",
            Hop::ViewToWorld => "bevy_prism::scene::view_to_world_dir",
            Hop::WorldToView if position => "bevy_prism::scene::world_to_view",
            Hop::WorldToView => "bevy_prism::scene::world_to_view_dir",
            Hop::ClipToWorld => "bevy_prism::scene::clip_to_world",
            Hop::WorldToClip => "bevy_prism::scene::world_to_clip",
            Hop::TangentToWorld | Hop::WorldToTangent => "bevy_prism::math::tangent_basis",
        })
    }
}

/// The steps of `from` to `to` (none when they are the same space).
pub(crate) fn hops(from: Space, to: Space) -> Vec<Hop> {
    if from == to {
        return Vec::new();
    }
    let mut v = Vec::new();
    match from {
        Space::Object => v.push(Hop::ObjectToWorld),
        Space::View => v.push(Hop::ViewToWorld),
        Space::Clip => v.push(Hop::ClipToWorld),
        Space::Tangent => v.push(Hop::TangentToWorld),
        Space::World => {}
    }
    match to {
        Space::Object => v.push(Hop::WorldToObject),
        Space::View => v.push(Hop::WorldToView),
        Space::Clip => v.push(Hop::WorldToClip),
        Space::Tangent => v.push(Hop::WorldToTangent),
        Space::World => {}
    }
    v
}

// ---------------------------------------------------------------------------
// Shared state: imports and varyings
// ---------------------------------------------------------------------------

pub(crate) struct Varying {
    pub node: usize,
    pub name: String,
    pub ty: Ty,
}

/// How a `Subgraph` node calls its function.
#[derive(Clone, Debug)]
pub(crate) struct SubCall {
    /// The function's name in the module.
    pub name: String,
}

/// The imports of the user module and the `Varyings` struct.
pub(crate) struct Shared {
    /// `module -> [(function, alias)]`.
    pub calls: BTreeMap<String, BTreeSet<(String, Option<String>)>>,
    /// `path -> the name the module calls it`.
    pub alias: HashMap<String, String>,
    /// `function name -> the path that owns it` (`<generated>` for what the module defines): a
    /// second function of the same name is imported under an alias.
    taken: HashMap<String, String>,
    /// The subgraph functions the module defines, by the graph's path.
    pub subs: HashMap<String, SubCall>,
    pub varyings: Vec<Varying>,
    vnames: Names,
    pub uses_world_position: bool,
    pub uses_world_normal: bool,
    /// The `MaterialGlobals` the live nodes read: each is imported from
    /// `bevy_prism::globals::<name>`.
    pub globals: BTreeSet<String>,
}

impl Shared {
    pub(crate) fn new() -> Self {
        Self {
            calls: BTreeMap::new(),
            alias: HashMap::new(),
            // What the module defines itself: an imported function of the same name (`light` of
            // `shading::toon`) is imported under an alias.
            taken: [
                "surface", "vertex", "light", "ambient", "post", "spawn", "update",
            ]
            .into_iter()
            .map(|f| (f.to_string(), "<generated>".to_string()))
            .collect(),
            subs: HashMap::new(),
            varyings: Vec::new(),
            vnames: Names::new([]),
            uses_world_position: false,
            uses_world_normal: false,
            globals: BTreeSet::new(),
        }
    }

    /// Reserves `name` for a function the module defines (a subgraph's).
    pub(crate) fn define_function(&mut self, path: &str, name: &str) {
        self.taken
            .insert(name.to_string(), "<generated>".to_string());
        self.subs.insert(
            path.to_string(),
            SubCall {
                name: name.to_string(),
            },
        );
    }

    /// Registers the import of one library function, so that no variable can be named like it.
    fn import(&mut self, path: &str) {
        let Some((module, func)) = path.rsplit_once("::") else {
            return;
        };
        if self.alias.contains_key(path) {
            return;
        }
        let (name, alias) = match self.taken.get(func) {
            Some(p) if p != path => {
                let m = module.rsplit("::").next().unwrap_or("m");
                (format!("{m}_{func}"), Some(format!("{m}_{func}")))
            }
            _ => (func.to_string(), None),
        };
        self.taken.insert(func.to_string(), path.to_string());
        self.alias.insert(path.to_string(), name);
        self.calls
            .entry(module.to_string())
            .or_default()
            .insert((func.to_string(), alias));
    }

    /// Registers the import of every library call of the live nodes (and of the library helpers
    /// the `Transform`s use), so that no variable can be named like an imported function.
    pub(crate) fn scan(&mut self, ir: &Ir<'_>, live: &[usize]) {
        for &i in live {
            match &ir.nodes[i].n.op {
                Op::Call(path) => self.import(path),
                Op::Property(name)
                    if matches!(ir.g.property(name), Some(Property::Global { .. })) =>
                {
                    self.globals.insert(name.clone());
                }
                Op::Transform(from, to, kind) => {
                    for hop in hops(*from, *to) {
                        if let Some(path) = hop.helper(*kind) {
                            self.import(path);
                        }
                        match hop {
                            Hop::ObjectToWorld if *kind == XKind::Position => {
                                self.uses_world_position = true
                            }
                            Hop::ObjectToWorld if *kind == XKind::Normal => {
                                self.uses_world_normal = true
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Every name the module imports or defines (a variable must not shadow one).
    pub(crate) fn imported_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.alias.values().cloned().collect();
        v.extend(self.subs.values().map(|s| s.name.clone()));
        v.extend(self.globals.iter().cloned());
        v.sort();
        v
    }

    fn varying(&mut self, ir: &Ir<'_>, node: usize) -> String {
        if let Some(v) = self.varyings.iter().find(|v| v.node == node) {
            return v.name.clone();
        }
        let n = ir.nodes[node].n;
        let base = n.label.clone().unwrap_or_else(|| ops::base_name(&n.op));
        let name = self.vnames.fresh(&base);
        self.varyings.push(Varying {
            node,
            name: name.clone(),
            ty: ir.nodes[node].outs[0].ty,
        });
        name
    }
}

// ---------------------------------------------------------------------------
// One chain (one function)
// ---------------------------------------------------------------------------

/// Which function a chain becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChainKind {
    Fragment,
    Vertex,
    /// `light()`.
    Light,
    /// `ambient()`.
    Ambient,
    /// The function of a subgraph.
    Sub,
    /// `post()`.
    Post,
    /// `spawn()`.
    Spawn,
    /// `update()`.
    Update,
}

/// `target = value;` at the end of a function (`return value;` when `target` is `return`).
pub(crate) struct Root {
    pub target: String,
    pub arg: Arg,
    pub node: usize,
    pub port: String,
    /// How the value is shaped into the target's type (a preview's `vec3<f32>`).
    pub shape: RootShape,
}

/// What a root does to the value it stores.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RootShape {
    /// As it is.
    Keep,
    /// A scalar as a `vec3<f32>`.
    Splat,
    /// A `vec2<f32>` as a `vec3<f32>` with a zero third component.
    PadZ,
    /// The first three components of a `vec4<f32>`.
    Xyz,
    /// The fourth component of a `vec4<f32>` (a thumbnail's alpha).
    W,
    /// An `i32` or `u32` scalar as an `f32` splatted into a `vec3<f32>`.
    SplatInt,
    /// A `bool` as 0.0 or 1.0 splatted into a `vec3<f32>`.
    SplatBool,
    /// An integer or boolean vector of this width as a `vec3<f32>` (padded with zeros, cut).
    CastVec(u8),
    /// A texture read at the fragment's `uv`, its `rgb` (a thumbnail of a texture node).
    TexelRgb,
    /// The same read, its alpha.
    TexelA,
}

struct Line {
    text: String,
    /// `(start, end)` bytes of `text` and the node (and port) they came from, outermost first.
    spans: Vec<Sp>,
    owner: (usize, Option<String>),
}

/// A statement and where it belongs. `reads` are the bound nodes whose name the statement
/// mentions, `defines` the node it binds, `writes` the switch variable it assigns.
struct Item {
    path: Vec<Cond>,
    decl: bool,
    line: Line,
    defines: Option<usize>,
    reads: Vec<usize>,
    writes: Option<usize>,
}

pub(crate) struct Gen<'a, 'b> {
    ir: &'b Ir<'a>,
    args: &'b [Vec<Arg>],
    module: &'b str,
    shared: &'b mut Shared,
    kind: ChainKind,
    uses: Vec<u32>,
    stmt_uses: Vec<u32>,
    paths: Vec<Option<Vec<Cond>>>,
    /// The deepest block a node may live in (lowered when a block would not see its variable).
    caps: Vec<usize>,
    extra: Vec<String>,
    names: Names,
    bound: Vec<Option<String>>,
    cur_reads: Vec<usize>,
    /// The module is a thumbnail atlas's (`Mode::Preview`): the chain runs inside a `switch` on
    /// `in.tag`, where implicit derivatives are undefined (a sample takes a level), a tile's
    /// position is subtracted from `world_position`, and an `Instance` property is its default.
    atlas: bool,
}

type Printed = Vec<(String, Vec<Span>)>;

impl<'a, 'b> Gen<'a, 'b> {
    /// The names this function's variables took.
    pub(crate) fn used_names(&self) -> Vec<String> {
        self.names.used_names()
    }

    /// Names a variable of this function must not take (the parameters of a subgraph's function).
    pub(crate) fn reserve(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.extra.extend(names);
        self.names = Names::new(self.extra.clone());
        self
    }

    pub(crate) fn new(
        ir: &'b Ir<'a>,
        dag: &'b Dag,
        module: &'b str,
        shared: &'b mut Shared,
        kind: ChainKind,
    ) -> Self {
        let n = ir.nodes.len();
        let mut extra = shared.imported_names();
        extra.push(module.to_string());
        Self {
            ir,
            args: &dag.args,
            module,
            shared,
            kind,
            uses: vec![0; n],
            stmt_uses: vec![0; n],
            paths: vec![None; n],
            caps: vec![usize::MAX; n],
            names: Names::new(extra.clone()),
            extra,
            bound: vec![None; n],
            cur_reads: Vec::new(),
            atlas: false,
        }
    }

    /// The chain is a case of a thumbnail atlas's `switch` (see the field).
    pub(crate) fn atlas(mut self) -> Self {
        self.atlas = true;
        self
    }

    /// The nodes the roots read, producers first (the schedule): depth first, inputs in the
    /// node's declared port order. A `Varying` is a leaf of the fragment chain.
    fn schedule(&self, roots: &[Root]) -> Vec<usize> {
        let mut seen = vec![false; self.ir.nodes.len()];
        let mut out = Vec::new();
        for r in roots {
            self.visit(&r.arg, &mut seen, &mut out);
        }
        out
    }

    fn visit(&self, a: &Arg, seen: &mut [bool], out: &mut Vec<usize>) {
        let Arg::Wire { src, .. } = a else { return };
        if seen[*src] {
            return;
        }
        seen[*src] = true;
        let leaf =
            matches!(self.ir.nodes[*src].n.op, Op::Varying) && self.kind == ChainKind::Fragment;
        if !leaf {
            for k in 0..self.args[*src].len() {
                let child = self.args[*src][k].clone();
                self.visit(&child, seen, out);
            }
        }
        out.push(*src);
    }

    fn is_switch(&self, n: usize) -> bool {
        matches!(self.ir.nodes[n].n.op, Op::StaticSwitch(_))
    }

    /// How many times each node is read, and how many of those reads are a statement's value.
    fn count_uses(&mut self, roots: &[Root], order: &[usize]) {
        for r in roots {
            if let Arg::Wire { src, .. } = &r.arg {
                self.uses[*src] += 1;
                self.stmt_uses[*src] += 1;
            }
        }
        for &n in order {
            if self.is_leaf(n) {
                continue;
            }
            for (k, a) in self.args[n].iter().enumerate() {
                if let Arg::Wire { src, .. } = a {
                    self.uses[*src] += 1;
                    if self.is_switch(n) && k < 2 {
                        self.stmt_uses[*src] += 1;
                    }
                }
            }
        }
    }

    fn is_leaf(&self, n: usize) -> bool {
        matches!(self.ir.nodes[n].n.op, Op::Varying) && self.kind == ChainKind::Fragment
    }

    /// Pass 5 (static conditions): each node lives in the deepest block that holds all its uses
    /// (the longest common prefix of the conditions of its uses), at most as deep as its cap.
    fn analyze_paths(&mut self, roots: &[Root], order: &[usize]) {
        self.paths.iter_mut().for_each(|p| *p = None);
        for r in roots {
            if let Arg::Wire { src, .. } = &r.arg {
                merge_path(&mut self.paths[*src], &[]);
            }
        }
        // Consumers first: a node's own block is final before its inputs are visited.
        for &n in order.iter().rev() {
            if self.is_leaf(n) {
                continue;
            }
            let mut base = self.paths[n].clone().unwrap_or_default();
            base.truncate(self.caps[n]);
            self.paths[n] = Some(base.clone());
            let cond = self.ir.nodes[n].cond.clone();
            for (k, a) in self.args[n].iter().enumerate() {
                let Arg::Wire { src, .. } = a else { continue };
                let mut p = base.clone();
                if let (Some(c), true) = (&cond, k < 2) {
                    p.push(if k == 0 { c.clone() } else { c.negated() });
                }
                merge_path(&mut self.paths[*src], &p);
            }
        }
        for &n in order {
            if let Some(p) = &mut self.paths[n] {
                p.truncate(self.caps[n]);
            }
        }
    }

    /// Does node `n` become a variable (`let`, or `var` for a switch)?
    fn binds(&self, n: usize) -> bool {
        let node = &self.ir.nodes[n];
        let op = &node.n.op;
        if self.is_switch(n) {
            return true;
        }
        if node.outs.first().is_some_and(|o| o.ty.is_texture()) || matches!(op, Op::Varying) {
            return false;
        }
        if node.n.label.is_some() {
            return true;
        }
        if matches!(
            op,
            Op::Const(_)
                | Op::Input(_)
                | Op::Property(_)
                | Op::LightInput(_)
                | Op::AmbientInput(_)
                | Op::SurfaceValue(_)
                | Op::SubInput(_)
                | Op::Attribute(_)
        ) {
            return false;
        }
        if self.uses[n] > 1 {
            return true;
        }
        let call_like = op.sample().is_some()
            || matches!(
                op,
                Op::Call(_)
                    | Op::Subgraph(_)
                    | Op::Expression(..)
                    | Op::Curve(_)
                    | Op::Gradient(_)
                    | Op::PlayerParam(_)
            );
        // A call used once, right where a value is stored, is assigned directly.
        call_like && !(self.uses[n] == 1 && self.stmt_uses[n] == 1)
    }

    /// The statements of the function in schedule order, each with its block.
    fn build_items(&mut self, roots: &[Root], order: &[usize]) -> Vec<Item> {
        self.names = Names::new(self.extra.clone());
        self.bound.iter_mut().for_each(|b| *b = None);
        self.cur_reads.clear();
        let mut items: Vec<Item> = Vec::new();
        for &n in order {
            let node = &self.ir.nodes[n];
            if let Op::Varying = node.n.op
                && self.kind == ChainKind::Fragment
            {
                self.shared.varying(self.ir, n);
                continue;
            }
            if !self.binds(n) {
                continue;
            }
            let path = self.paths[n].clone().unwrap_or_default();
            let base = node
                .n
                .label
                .clone()
                .unwrap_or_else(|| ops::base_name(&node.n.op));
            let name = self.names.fresh(&base);
            if self.is_switch(n) {
                let cond = node.cond.clone().expect("a switch has its condition");
                let ty = node.outs[0].ty;
                items.push(Item {
                    path: path.clone(),
                    decl: true,
                    line: Line {
                        text: format!("var {name}: {};", ty.wgsl()),
                        spans: Vec::new(),
                        owner: (n, None),
                    },
                    defines: Some(n),
                    reads: Vec::new(),
                    writes: None,
                });
                // The variable is bound from here: the branches assign it, they never read it.
                for (k, (label, c)) in [("on", cond.clone()), ("off", cond.negated())]
                    .into_iter()
                    .enumerate()
                {
                    let ex = self.arg(&self.args[n][k].clone(), 0, Side::Only);
                    let head = format!("{name} = ");
                    let mut p = path.clone();
                    p.push(c);
                    let mut reads = std::mem::take(&mut self.cur_reads);
                    reads.push(n);
                    items.push(Item {
                        path: p,
                        decl: false,
                        line: line_of(&head, ex, (n, Some(label.to_string()))),
                        defines: None,
                        reads,
                        writes: Some(n),
                    });
                }
            } else {
                let ex = self.node_expr(n, 0, Side::Only);
                let head = format!("let {name} = ");
                // `bound` is set after the expression: the node's own text must not name itself.
                items.push(Item {
                    path,
                    decl: false,
                    line: line_of(&head, ex, (n, None)),
                    defines: Some(n),
                    reads: std::mem::take(&mut self.cur_reads),
                    writes: None,
                });
            }
            self.bound[n] = Some(name);
        }
        for r in roots {
            let ex = if matches!(r.shape, RootShape::TexelRgb | RootShape::TexelA) {
                self.texel(&r.arg)
            } else {
                self.arg(&r.arg, 0, Side::Only)
            };
            let ex = shape_root(ex, r.shape);
            let head = if r.target == "return" {
                "return ".to_string()
            } else {
                format!("{} = ", r.target)
            };
            items.push(Item {
                path: Vec::new(),
                decl: false,
                line: line_of(&head, ex, (r.node, Some(r.port.clone()))),
                defines: None,
                reads: std::mem::take(&mut self.cur_reads),
                writes: None,
            });
        }
        items
    }

    /// Generates the function body: the variables and blocks in schedule order, then the roots.
    ///
    /// A node's block is the deepest one that holds all its uses, but two blocks with the same
    /// condition can end up apart (so a variable of one is out of scope in the other): the
    /// result is checked, the node that is read from outside its block moves up to the block both
    /// can see, and the statements are built again. The caps only go down, so it ends; the
    /// fallback (every variable at the top) is always valid.
    pub(crate) fn body(&mut self, roots: &[Root]) -> Printed {
        let order = self.schedule(roots);
        self.count_uses(roots, &order);
        let mut rounds = 0;
        let tree = loop {
            self.analyze_paths(roots, &order);
            let items = self.build_items(roots, &order);
            let tree = structure(items, 0);
            let bad = scope_violations(&tree);
            if bad.is_empty() {
                break tree;
            }
            rounds += 1;
            if rounds > 8 {
                self.caps.iter_mut().for_each(|c| *c = 0);
            } else {
                for (node, cap) in bad {
                    self.caps[node] = self.caps[node].min(cap);
                }
            }
        };
        let mut out = Vec::new();
        print(&tree, 0, self.ir, &mut out);
        out
    }

    // ----- Expressions -----

    fn arg(&mut self, a: &Arg, parent: u8, side: Side) -> Ex {
        match a {
            Arg::None => Ex::new("0.0", 10),
            Arg::Lit { lit, conv } => {
                let base = Ex::new(lit.wesl(), if lit.wesl().starts_with('-') { 6 } else { 10 });
                self.convert(base, lit.ty(), *conv, parent, side)
            }
            Arg::Wire { src, out, conv } => {
                let ty = self.ir.nodes[*src].outs[*out].ty;
                let ex = self.wire(*src, *out);
                self.convert(ex, ty, *conv, parent, side)
            }
        }
    }

    /// The value of output `out` of node `src`.
    fn wire(&mut self, src: usize, out: usize) -> Ex {
        let o: OutDecl = self.ir.nodes[src].outs[out].clone();
        let bound = self.bound[src].clone();
        let mut ex = match bound {
            Some(name) => {
                self.cur_reads.push(src);
                Ex::new(name, 10).wrap(src)
            }
            None => self.node_expr(src, 10, Side::Only),
        };
        if let Some(m) = &o.member {
            let paren = ex.prec < 10;
            let mut e = Ex::new("", 10);
            e.push(ex, paren);
            // A member (`.x`) or a column (`[0]`).
            if m.starts_with('[') {
                e.push_str(m);
            } else {
                e.push_str(&format!(".{m}"));
            }
            ex = e;
        }
        ex
    }

    /// Applies an implicit conversion (shape first, then `f32(..)`).
    fn convert(&mut self, ex: Ex, from: Ty, conv: Conv, parent: u8, side: Side) -> Ex {
        let mut ex = ex;
        match conv.shape {
            Shape::None => {}
            Shape::Truncate(n) => {
                let paren = ex.prec < 10;
                let mut e = Ex::new("", 10);
                e.push(ex, paren);
                e.push_str(&format!(".{}", &"xyzw"[..n as usize]));
                ex = e;
            }
            Shape::Splat(n) => {
                let scalar = if conv.to_float {
                    "f32"
                } else {
                    from.scalar().map_or("f32", |s| s.wgsl())
                };
                let inner = if conv.to_float {
                    let mut e = Ex::new(format!("{scalar}("), 10);
                    e.push(ex, false);
                    e.push_str(")");
                    e
                } else {
                    ex
                };
                let mut e = Ex::new(format!("vec{n}<{scalar}>("), 10);
                e.push(inner, false);
                e.push_str(")");
                return e;
            }
        }
        if conv.to_float {
            let w = match conv.shape {
                Shape::Truncate(n) => n,
                _ => from.width().unwrap_or(1),
            };
            let to = Ty::float(w);
            let mut e = Ex::new(format!("{}(", to.wgsl()), 10);
            e.push(ex, false);
            e.push_str(")");
            ex = e;
        }
        let _ = (parent, side);
        ex
    }

    /// An operand with the parentheses its place needs.
    fn operand(&mut self, e: &mut Ex, a: &Arg, parent: u8, side: Side) {
        let child = self.arg(a, parent, side);
        let paren = needs_paren(child.prec, parent, side);
        e.push(child, paren);
    }

    /// The text of node `n`'s own expression, ignoring whether it is bound.
    fn node_expr(&mut self, n: usize, parent: u8, side: Side) -> Ex {
        let _ = (parent, side);
        let node = &self.ir.nodes[n];
        let op = node.n.op.clone();
        let args = self.args[n].clone();
        let module = self.module.to_string();
        let ex = match &op {
            // A thumbnail does not depend on where its tile sits in the atlas.
            Op::Input(f) if self.atlas && f == "world_position" => {
                Ex::new("(in.world_position - pv_center(in.tag))", 10)
            }
            // `life01(p)` is the layout's helper, not a field.
            Op::Input(f) if f == "life01" && self.kind == ChainKind::Spawn => {
                Ex::new("life01(in.particle)", 10)
            }
            Op::Input(f) if f == "life01" => Ex::new("life01(p)", 10),
            Op::Input(f) => Ex::new(format!("in.{f}"), 10),
            // The particle as the hook found it: `in.particle` in `spawn()`, `p` in `update()`
            // (the result is `p` and `q`, written at the end, so a read never sees a write).
            Op::Attribute(f) if self.kind == ChainKind::Spawn => {
                Ex::new(format!("in.particle.{f}"), 10)
            }
            Op::Attribute(f) => Ex::new(format!("p.{f}"), 10),
            Op::PlayerParam(f) => Ex::new(format!("{module}::{f}_for(in.instance)"), 10),
            Op::Curve(f) | Op::Gradient(f) => {
                let mut e = Ex::new(format!("{module}::{f}("), 10);
                let t = self.arg(&args[0], 0, Side::Only);
                e.push(t, false);
                e.push_str(")");
                e
            }
            Op::LightInput(f) => Ex::new(format!("l.{f}"), 10),
            Op::AmbientInput(f) => Ex::new(format!("a.{f}"), 10),
            Op::SurfaceValue(f) => Ex::new(format!("s.{f}"), 10),
            Op::SubInput(name) => Ex::new(name.clone(), 10),
            Op::Property(name) => match self.ir.g.property(name) {
                // A tile's tag is its place in the atlas, not an instance slot: a thumbnail reads
                // the default.
                Some(Property::Instance { default, .. }) if self.atlas => {
                    Ex::new(default.wesl(), 10)
                }
                Some(Property::Instance { .. }) => {
                    Ex::new(format!("{module}::instance_at(in.tag).{name}"), 10)
                }
                Some(Property::Texture { .. }) => Ex::new(format!("{module}::{name}"), 10),
                // The module `bevy_prism::globals::<name>` declares the variable of that name.
                Some(Property::Global { .. }) => Ex::new(name.clone(), 10),
                _ => Ex::new(format!("{module}::params.{name}"), 10),
            },
            Op::Const(l) => {
                let t = l.wesl();
                let prec = if t.starts_with('-') { 6 } else { 10 };
                Ex::new(t, prec)
            }
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod => {
                let (sym, prec) = match op {
                    Op::Add => ("+", 4),
                    Op::Sub => ("-", 4),
                    Op::Mul => ("*", 5),
                    Op::Div => ("/", 5),
                    _ => ("%", 5),
                };
                let mut e = Ex::new("", prec);
                self.operand(&mut e, &args[0], prec, Side::Left);
                e.push_str(&format!(" {sym} "));
                self.operand(&mut e, &args[1], prec, Side::Right);
                e
            }
            Op::Neg => {
                let mut e = Ex::new("-", 6);
                self.operand(&mut e, &args[0], 6, Side::Right);
                e
            }
            Op::Compare(c) => {
                let mut e = Ex::new("", 3);
                self.operand(&mut e, &args[0], 3, Side::Left);
                e.push_str(&format!(" {} ", c.symbol()));
                self.operand(&mut e, &args[1], 3, Side::Right);
                e
            }
            Op::Swizzle(mask) => {
                // A member access binds tighter than any operator: `(a * b).xyz`.
                let mut e = Ex::new("", 10);
                let child = self.arg(&args[0], 10, Side::Only);
                let paren = child.prec < 10;
                e.push(child, paren);
                e.push_str(&format!(".{mask}"));
                e
            }
            // The components are read as members of the vector.
            Op::Split => self.arg(&args[0], 0, Side::Only),
            Op::Combine => {
                let w = args.len();
                let mut e = Ex::new(format!("vec{w}<f32>("), 10);
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        e.push_str(", ");
                    }
                    let c = self.arg(a, 0, Side::Only);
                    e.push(c, false);
                }
                e.push_str(")");
                e
            }
            Op::ToInt | Op::Cast(_) => {
                let to = node.outs[0].ty;
                let mut e = Ex::new(format!("{}(", to.wgsl()), 10);
                let c = self.arg(&args[0], 0, Side::Only);
                e.push(c, false);
                e.push_str(")");
                e
            }
            o if o.sample().is_some() => {
                let (tex, sampler) = self.texture(&args[0]);
                let (dim, level) = o.sample().expect("a sampling op");
                // The light loop and a thumbnail atlas's `switch` are non-uniform control flow,
                // where `textureSample`'s implicit derivatives are undefined: a sample there is
                // of a level (mip 0 in a light chain; in an atlas the level a 64 px tile reads).
                let lit_chain = matches!(self.kind, ChainKind::Light | ChainKind::Ambient);
                let lod = self.atlas && !level && dim == crate::ty::Dim::D2;
                let explicit = lit_chain || self.atlas;
                let mut e = Ex::new(
                    if level || explicit {
                        "textureSampleLevel("
                    } else {
                        "textureSample("
                    },
                    10,
                );
                let tex_text = tex.text.clone();
                e.push(tex, false);
                e.push_str(", ");
                e.push(sampler, false);
                e.push_str(", ");
                let uv = self.arg(&args[1], 0, Side::Only);
                e.push(uv, false);
                // The layer of an array texture goes after the coordinates.
                let mut next = 2;
                if dim == crate::ty::Dim::D2Array {
                    e.push_str(", ");
                    let layer = self.arg(&args[2], 0, Side::Only);
                    e.push(layer, false);
                    next = 3;
                }
                if level {
                    e.push_str(", ");
                    let l = self.arg(&args[next], 0, Side::Only);
                    e.push(l, false);
                } else if lod {
                    e.push_str(&format!(", pv_lod({tex_text})"));
                } else if explicit {
                    e.push_str(", 0.0");
                }
                e.push_str(")");
                e
            }
            Op::Varying => {
                let name = self.shared.varying(self.ir, n);
                Ex::new(format!("v.{name}"), 10)
            }
            Op::Call(path) => {
                let name = self
                    .shared
                    .alias
                    .get(path)
                    .cloned()
                    .unwrap_or_else(|| path.clone());
                let sig = self.ir.lib.get(path).expect("typed");
                let implicit = sig.implicit.clone();
                let mut e = Ex::new(format!("{name}("), 10);
                let mut first = true;
                for k in 0..=args.len() {
                    for imp in implicit.iter().filter(|i| i.before == k) {
                        if !first {
                            e.push_str(", ");
                        }
                        first = false;
                        e.push_str(imp.kind.param());
                    }
                    let Some(a) = args.get(k) else { continue };
                    if !first {
                        e.push_str(", ");
                    }
                    first = false;
                    if sig.inputs[k].ty.is_texture() {
                        let (t, s) = self.texture(a);
                        e.push(t, false);
                        e.push_str(", ");
                        e.push(s, false);
                    } else {
                        let c = self.arg(a, 0, Side::Only);
                        e.push(c, false);
                    }
                }
                e.push_str(")");
                e
            }
            Op::Subgraph(path) => {
                let name = self
                    .shared
                    .subs
                    .get(path)
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| path.clone());
                let decls = self.ir.nodes[n].decls.clone();
                let mut e = Ex::new(format!("{name}("), 10);
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        e.push_str(", ");
                    }
                    if matches!(decls[k].kind, PK::Fixed(t) if t.is_texture()) {
                        let (t, s) = self.texture(a);
                        e.push(t, false);
                        e.push_str(", ");
                        e.push(s, false);
                    } else {
                        let c = self.arg(a, 0, Side::Only);
                        e.push(c, false);
                    }
                }
                e.push_str(")");
                e
            }
            Op::Expression(code, _) => self.expression(n, code, &args),
            Op::OneMinus => {
                let mut e = Ex::new("1.0 - ", 4);
                self.operand(&mut e, &args[0], 4, Side::Right);
                e
            }
            Op::Reciprocal => {
                let mut e = Ex::new("1.0 / ", 5);
                self.operand(&mut e, &args[0], 5, Side::Right);
                e
            }
            Op::Pi => Ex::new(write_f32(std::f32::consts::PI), 10),
            Op::Tau => Ex::new(write_f32(std::f32::consts::TAU), 10),
            Op::E => Ex::new(write_f32(std::f32::consts::E), 10),
            Op::Golden => Ex::new(write_f32(std::f32::consts::GOLDEN_RATIO), 10),
            Op::Time => Ex::new("in.time", 10),
            Op::SinTime => Ex::new("sin(in.time)", 10),
            Op::ViewDirection => Ex::new("in.view_dir", 10),
            Op::ScreenPosition => Ex::new("in.screen_uv", 10),
            Op::Fresnel => {
                let mut e = Ex::new("pow(1.0 - saturate(dot(", 10);
                let n_ = self.arg(&args[0], 0, Side::Only);
                e.push(n_, false);
                e.push_str(", ");
                let v_ = self.arg(&args[1], 0, Side::Only);
                e.push(v_, false);
                e.push_str(")), ");
                let p_ = self.arg(&args[2], 0, Side::Only);
                e.push(p_, false);
                e.push_str(")");
                e
            }
            Op::MakeMatrix => {
                let w = args.len();
                let mut e = Ex::new(format!("mat{w}x{w}<f32>("), 10);
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        e.push_str(", ");
                    }
                    let c = self.arg(a, 0, Side::Only);
                    e.push(c, false);
                }
                e.push_str(")");
                e
            }
            Op::SplitMatrix => self.arg(&args[0], 0, Side::Only),
            Op::Append => {
                let to = node.outs[0].ty;
                let mut e = Ex::new(format!("{}(", to.wgsl()), 10);
                let a = self.arg(&args[0], 0, Side::Only);
                e.push(a, false);
                e.push_str(", ");
                let b = self.arg(&args[1], 0, Side::Only);
                e.push(b, false);
                e.push_str(")");
                e
            }
            Op::Bitcast(_) => {
                let to = node.outs[0].ty;
                let mut e = Ex::new(format!("bitcast<{}>(", to.wgsl()), 10);
                let c = self.arg(&args[0], 0, Side::Only);
                e.push(c, false);
                e.push_str(")");
                e
            }
            Op::And | Op::Or => {
                // `&&` and `||` over scalars (never mixed without parentheses), `&` and `|`
                // over bool vectors.
                let vector = node.outs[0].ty.width().is_some_and(|w| w > 1);
                let (sym, prec, min) = match (&op, vector) {
                    (Op::And, false) => ("&&", 2, 3),
                    (Op::Or, false) => ("||", 2, 3),
                    (Op::And, true) => ("&", 1, 6),
                    _ => ("|", 1, 6),
                };
                let mut e = Ex::new("", prec);
                for (k, a) in args.iter().enumerate() {
                    if k > 0 {
                        e.push_str(&format!(" {sym} "));
                    }
                    let c = self.arg(a, 0, Side::Only);
                    let paren = c.prec < min;
                    e.push(c, paren);
                }
                e
            }
            Op::Not => {
                let mut e = Ex::new("!", 6);
                self.operand(&mut e, &args[0], 6, Side::Right);
                e
            }
            Op::Transform(from, to, kind) => {
                let mut ex = self.arg(&args[0], 0, Side::Only);
                for hop in hops(*from, *to) {
                    ex = self.hop(hop, *kind, ex);
                }
                ex
            }
            other => match ops::builtin_name(other) {
                Some(name) => {
                    let mut e = Ex::new(format!("{name}("), 10);
                    for (k, a) in args.iter().enumerate() {
                        if k > 0 {
                            e.push_str(", ");
                        }
                        let c = self.arg(a, 0, Side::Only);
                        e.push(c, false);
                    }
                    e.push_str(")");
                    e
                }
                None => unreachable!("{other:?} has no expression"),
            },
        };
        ex.wrap(n)
    }

    /// One step of a `Transform` applied to the text `x`.
    fn hop(&mut self, hop: Hop, kind: XKind, x: Ex) -> Ex {
        let helper = |this: &Self, path: &str| {
            this.shared
                .alias
                .get(path)
                .cloned()
                .unwrap_or_else(|| path.to_string())
        };
        let wrap = |name: String, mut args: Vec<Ex>| {
            let mut e = Ex::new(format!("{name}("), 10);
            for (k, a) in args.drain(..).enumerate() {
                if k > 0 {
                    e.push_str(", ");
                }
                e.push(a, false);
            }
            e.push_str(")");
            e
        };
        // `m * x` with `m` as text, and `normalize(..)` around it for a normal.
        let times = |m: &str, x: Ex, normalize: bool| {
            let mut e = Ex::new(
                if normalize { "normalize(" } else { "" },
                if normalize { 10 } else { 5 },
            );
            e.push_str(m);
            e.push_str(" * ");
            let paren = needs_paren(x.prec, 5, Side::Right);
            e.push(x, paren);
            if normalize {
                e.push_str(")");
            }
            e
        };
        let basis = "tangent_basis(in.world_normal, in.world_tangent)";
        let normal = kind == XKind::Normal;
        match hop {
            Hop::ObjectToWorld => match kind {
                XKind::Position => wrap("local_to_world".into(), vec![Ex::new("in", 10), x]),
                XKind::Normal => wrap("local_to_world_normal".into(), vec![Ex::new("in", 10), x]),
                XKind::Direction => {
                    let mut e = Ex::new("(in.world_from_local * vec4<f32>(", 10);
                    e.push(x, false);
                    e.push_str(", 0.0)).xyz");
                    e
                }
            },
            Hop::WorldToObject => match kind {
                XKind::Position => wrap(
                    helper(self, "bevy_prism::math::inverse_transform_point"),
                    vec![Ex::new("in.world_from_local", 10), x],
                ),
                XKind::Direction => wrap(
                    helper(self, "bevy_prism::math::inverse_transform_direction"),
                    vec![Ex::new("in.world_from_local", 10), x],
                ),
                // The inverse transpose of the inverse is the transpose.
                XKind::Normal => times(
                    "transpose(mat3x3<f32>(in.world_from_local[0].xyz, in.world_from_local[1].xyz, in.world_from_local[2].xyz))",
                    x,
                    true,
                ),
            },
            Hop::ViewToWorld => {
                let f = if kind == XKind::Position {
                    "bevy_prism::scene::view_to_world"
                } else {
                    "bevy_prism::scene::view_to_world_dir"
                };
                wrap(helper(self, f), vec![x])
            }
            Hop::WorldToView => {
                let f = if kind == XKind::Position {
                    "bevy_prism::scene::world_to_view"
                } else {
                    "bevy_prism::scene::world_to_view_dir"
                };
                wrap(helper(self, f), vec![x])
            }
            Hop::ClipToWorld => wrap(helper(self, "bevy_prism::scene::clip_to_world"), vec![x]),
            Hop::WorldToClip => wrap(helper(self, "bevy_prism::scene::world_to_clip"), vec![x]),
            Hop::TangentToWorld => {
                let b = helper(self, "bevy_prism::math::tangent_basis");
                times(&basis.replacen("tangent_basis", &b, 1), x, normal)
            }
            Hop::WorldToTangent => {
                let b = helper(self, "bevy_prism::math::tangent_basis");
                times(
                    &format!("transpose({})", basis.replacen("tangent_basis", &b, 1)),
                    x,
                    normal,
                )
            }
        }
    }

    /// `(texture, sampler)` of a texture argument (a texture property).
    fn texture(&mut self, a: &Arg) -> (Ex, Ex) {
        let Arg::Wire { src, .. } = a else {
            unreachable!("a texture port is always wired from a property")
        };
        let node = &self.ir.nodes[*src];
        match &node.n.op {
            Op::Property(name) => {
                let m = self.module;
                (
                    Ex::new(format!("{m}::{name}"), 10).wrap(*src),
                    Ex::new(format!("{m}::{name}_sampler"), 10).wrap(*src),
                )
            }
            // A texture input of a subgraph is two parameters: the texture and its sampler.
            Op::SubInput(name) => (
                Ex::new(name.clone(), 10).wrap(*src),
                Ex::new(format!("{name}_sampler"), 10).wrap(*src),
            ),
            other => {
                unreachable!("only properties and subgraph inputs are textures, not {other:?}")
            }
        }
    }

    /// A texture node read at the fragment's `uv`, at the level a 64 px tile reads (a thumbnail of
    /// a texture).
    fn texel(&mut self, a: &Arg) -> Ex {
        let (tex, sampler) = self.texture(a);
        let t = tex.text.clone();
        let mut e = Ex::new("textureSampleLevel(", 10);
        e.push(tex, false);
        e.push_str(", ");
        e.push(sampler, false);
        e.push_str(&format!(", in.uv, pv_lod({t}))"));
        e
    }

    /// `Expression`: the user's text with the words `a`..`d` replaced by the inputs.
    fn expression(&mut self, _n: usize, code: &str, args: &[Arg]) -> Ex {
        let ports = ["a", "b", "c", "d"];
        let mut e = Ex::new("", 0);
        let mut word = String::new();
        let flush = |this: &mut Self, e: &mut Ex, word: &mut String| {
            if word.is_empty() {
                return;
            }
            match ports.iter().position(|p| *p == word) {
                Some(k) if !matches!(args[k], Arg::None) => {
                    let c = this.arg(&args[k], 0, Side::Only);
                    let paren = c.prec < 10;
                    e.push(c, paren);
                }
                _ => e.push_str(word),
            }
            word.clear();
        };
        for c in code.chars() {
            if c.is_ascii_alphanumeric() || c == '_' {
                word.push(c);
            } else {
                flush(self, &mut e, &mut word);
                e.text.push(c);
            }
        }
        flush(self, &mut e, &mut word);
        e
    }
}

/// A value shaped into the `vec3<f32>` (or the `f32` alpha) a preview stores.
fn shape_root(ex: Ex, shape: RootShape) -> Ex {
    fn wrap(pre: &str, ex: Ex, post: &str) -> Ex {
        let mut e = Ex::new(pre, 10);
        e.push(ex, false);
        e.push_str(post);
        e
    }
    fn member(ex: Ex, m: &str) -> Ex {
        let paren = ex.prec < 10;
        let mut e = Ex::new("", 10);
        e.push(ex, paren);
        e.push_str(m);
        e
    }
    match shape {
        RootShape::Keep => ex,
        RootShape::Splat => wrap("vec3<f32>(", ex, ")"),
        RootShape::PadZ => wrap("vec3<f32>(", ex, ", 0.0)"),
        RootShape::Xyz | RootShape::TexelRgb => member(ex, ".xyz"),
        RootShape::W | RootShape::TexelA => member(ex, ".w"),
        RootShape::SplatInt => wrap("vec3<f32>(f32(", ex, "))"),
        RootShape::SplatBool => wrap("vec3<f32>(select(0.0, 1.0, ", ex, "))"),
        RootShape::CastVec(n) => match n {
            2 => wrap("vec3<f32>(vec2<f32>(", ex, "), 0.0)"),
            3 => wrap("vec3<f32>(", ex, ")"),
            _ => member(wrap("vec4<f32>(", ex, ")"), ".xyz"),
        },
    }
}

fn merge_path(slot: &mut Option<Vec<Cond>>, p: &[Cond]) {
    match slot {
        None => *slot = Some(p.to_vec()),
        Some(cur) => {
            let k = cur.iter().zip(p).take_while(|(a, b)| a == b).count();
            cur.truncate(k);
        }
    }
}

/// The statement `head` + `ex` + `;`, with the spans of the nodes inside it.
fn line_of(head: &str, ex: Ex, owner: (usize, Option<String>)) -> Line {
    let off = head.len();
    let mut text = String::from(head);
    text.push_str(&ex.text);
    text.push(';');
    Line {
        text,
        spans: ex
            .spans
            .into_iter()
            .map(|s| Sp {
                start: s.start + off,
                end: s.end + off,
                ..s
            })
            .collect(),
        owner,
    }
}

// ---------------------------------------------------------------------------
// Blocks: nested `@if`, fused
// ---------------------------------------------------------------------------

enum Tree {
    Stmt(Item),
    Block(Cond, Vec<Tree>),
}

enum Level {
    Stmt(Item),
    Block(Cond, Vec<Item>),
}

/// Can `item` move back over the block `x` (does either read what the other writes or binds)?
fn independent(x: &[Item], item: &Item) -> bool {
    x.iter().all(|y| {
        let writes = |a: &Item, b: &Item| a.writes.is_some_and(|w| b.reads.contains(&w));
        let defines = |a: &Item, b: &Item| a.defines.is_some_and(|d| b.reads.contains(&d));
        !(writes(y, item)
            || writes(item, y)
            || defines(y, item)
            || (y.writes.is_some() && y.writes == item.writes))
    })
}

/// Groups the items by their conditions (`path[depth]`). A block moves back over declarations
/// (`var x;` can go anywhere before its first use), over the block of the opposite condition (the
/// two never run together) and over a block or a statement it has no data in common with, to
/// join an earlier block with the same condition: switches with the same condition share their
/// blocks.
fn structure(items: Vec<Item>, depth: usize) -> Vec<Tree> {
    let mut level: Vec<Level> = Vec::new();
    for item in items {
        if item.path.len() == depth {
            level.push(Level::Stmt(item));
            continue;
        }
        let c = item.path[depth].clone();
        let neg = c.negated();
        let mut k = level.len();
        let mut target = None;
        while k > 0 {
            match &level[k - 1] {
                Level::Stmt(i) if i.decl => k -= 1,
                Level::Block(c2, _) if *c2 == c => {
                    target = Some(k - 1);
                    break;
                }
                Level::Block(c2, _) if *c2 == neg => k -= 1,
                Level::Block(_, x) if independent(x, &item) => k -= 1,
                // A statement the block has no data in common with (`let wet = ..`).
                Level::Stmt(i) if independent(std::slice::from_ref(i), &item) => k -= 1,
                _ => break,
            }
        }
        match target {
            Some(t) => {
                // What lies between the target and here is declarations and blocks that commute
                // with this one: the declarations move in front of the target.
                let tail: Vec<Level> = level.drain(t + 1..).collect();
                let (decls, rest): (Vec<Level>, Vec<Level>) = tail
                    .into_iter()
                    .partition(|l| matches!(l, Level::Stmt(i) if i.decl));
                let block = level.pop().expect("target block");
                level.extend(decls);
                let pos = level.len();
                level.push(block);
                level.extend(rest);
                if let Level::Block(_, v) = &mut level[pos] {
                    v.push(item);
                }
            }
            None => level.push(Level::Block(c, vec![item])),
        }
    }
    level
        .into_iter()
        .map(|l| match l {
            Level::Stmt(i) => Tree::Stmt(i),
            Level::Block(c, items) => Tree::Block(c, structure(items, depth + 1)),
        })
        .collect()
}

/// The nodes read from a block that cannot see them (or before they are bound), each with how
/// many enclosing blocks it must be moved out to (the number of blocks both places share).
fn scope_violations(tree: &[Tree]) -> Vec<(usize, usize)> {
    fn walk(
        tree: &[Tree],
        stack: &mut Vec<u32>,
        next: &mut u32,
        chains: &mut std::collections::HashMap<usize, Vec<u32>>,
        out: &mut Vec<(usize, usize)>,
    ) {
        for t in tree {
            match t {
                Tree::Stmt(item) => {
                    for r in &item.reads {
                        match chains.get(r) {
                            Some(c) if stack.starts_with(c) => {}
                            Some(c) => {
                                let common = c
                                    .iter()
                                    .zip(stack.iter())
                                    .take_while(|(a, b)| a == b)
                                    .count();
                                out.push((*r, common));
                            }
                            None => out.push((*r, 0)),
                        }
                    }
                    if let Some(d) = item.defines {
                        chains.insert(d, stack.clone());
                    }
                }
                Tree::Block(_, inner) => {
                    *next += 1;
                    stack.push(*next);
                    walk(inner, stack, next, chains, out);
                    stack.pop();
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(
        tree,
        &mut Vec::new(),
        &mut 0,
        &mut std::collections::HashMap::new(),
        &mut out,
    );
    out
}

fn print(tree: &[Tree], depth: usize, ir: &Ir<'_>, out: &mut Printed) {
    for t in tree {
        match t {
            Tree::Stmt(item) => {
                let indent = 4 * depth.max(1);
                out.push(render_line(&item.line, indent, ir));
            }
            Tree::Block(c, inner) => {
                let header = 4 * depth;
                out.push((format!("{}@if({c}) {{", " ".repeat(header)), Vec::new()));
                print(inner, depth + 1, ir, out);
                out.push((format!("{}}}", " ".repeat(header)), Vec::new()));
            }
        }
    }
}

fn render_line(line: &Line, indent: usize, ir: &Ir<'_>) -> (String, Vec<Span>) {
    let id = |i: usize| ir.nodes[i].n.id.clone();
    let mut spans = Vec::with_capacity(line.spans.len() + 1);
    spans.push(Span {
        start: 1,
        end: u32::MAX,
        node: id(line.owner.0),
        port: line.owner.1.clone(),
    });
    for s in &line.spans {
        spans.push(Span {
            start: (indent + s.start + 1) as u32,
            end: (indent + s.end + 1) as u32,
            node: id(s.node),
            port: s.port.clone(),
        });
    }
    (format!("{}{}", " ".repeat(indent), line.text), spans)
}

// ---------------------------------------------------------------------------
// Stage check (pass 4)
// ---------------------------------------------------------------------------

/// Checks every node of each chain against what its stage can read. Returns the errors.
pub(crate) fn check_stages(ir: &Ir<'_>, frag: &[usize], vert: &[usize]) -> Vec<GraphDiagnostic> {
    use crate::contract::{SURFACE_INPUT, VERTEX_INPUT, field};
    let mut out = Vec::new();
    for &i in frag {
        let n = ir.nodes[i].n;
        if let Op::Input(f) = &n.op
            && field(SURFACE_INPUT, f).is_none()
        {
            out.push(
                ir.node_error(
                    i,
                    code::STAGE,
                    format!("`{f}` is an input of `vertex()`; the fragment chain (`surface()`) cannot read it"),
                )
                .help("a vertex value reaches the fragment chain through a `Varying`"),
            );
        }
        if let Some((StageReq::Vertex, why)) = ir.stage_of(i) {
            out.push(
                ir.node_error(
                    i,
                    code::STAGE,
                    format!("`{}` is only valid in the vertex chain: {why}", n.op.name()),
                )
                .help("move it into the chain that ends in `VertexOutput`"),
            );
        }
    }
    // Nodes of the light, ambient and compute chains have no place in either of these.
    for &i in frag.iter().chain(vert) {
        if let Some((st @ (StageReq::Compute | StageReq::Light | StageReq::Ambient), why)) =
            ir.stage_of(i)
        {
            let n = ir.nodes[i].n;
            let title = super::ir::op_title(&n.op);
            out.push(
                ir.node_error(
                    i,
                    code::STAGE,
                    format!(
                        "`{title}` belongs to the {} chain, not to `surface()` or `vertex()`: {why}",
                        st.name()
                    ),
                )
                .help(match st {
                    StageReq::Compute => "the particle blocks are for particle graphs (`kind: Particle`)",
                    _ => "light and ambient nodes go in the chains that end in `LightOutput` and `AmbientOutput` (`settings.model: Graph`)",
                }),
            );
        }
    }
    for &i in vert {
        let n = ir.nodes[i].n;
        if let Op::Input(f) = &n.op
            && field(VERTEX_INPUT, f).is_none()
        {
            out.push(
                ir.node_error(
                    i,
                    code::STAGE,
                    format!("`{f}` is a fragment input; it does not exist in `vertex()`"),
                )
                .help("`vertex()` reads `local_position`, `local_normal`, `uv`, ..; use `Transform(Object, World, Position)` for the world position"),
            );
        }
        if matches!(n.op, Op::Varying) {
            out.push(
                ir.node_error(
                    i,
                    code::STAGE,
                    "a `Varying` carries a vertex value to the fragment chain; it cannot feed the vertex chain".into(),
                )
                .help("connect the vertex value itself, not the varying"),
            );
        }
        if let Some((StageReq::Fragment, why)) = ir.stage_of(i) {
            let help = if n.op.sample().is_some() {
                format!("use `{}Level`, which works in any stage", n.op.name())
            } else {
                "use it in the fragment chain, or pass its inputs through a `Varying`".to_string()
            };
            out.push(
                ir.node_error(
                    i,
                    code::STAGE,
                    format!(
                        "`{}` is only valid in the fragment chain: {why}",
                        n.op.name()
                    ),
                )
                .help(help),
            );
        }
    }
    out
}
