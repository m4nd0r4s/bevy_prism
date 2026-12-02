//! From the merged tree of a `.vfx.ron` to a [`Vfx`]: types every field, resolves modules and
//! materials, and reports errors with file, line, column and the field path.

use std::collections::HashMap;
use std::fmt;

use bevy::asset::{AssetPath, LoadContext};
use bevy::prelude::*;
use prism_asset::chain::{self, ChainFile};
use prism_material::fields::MatType;
use prism_particles::curve::CurveValue;
use prism_particles::fields::{FieldInfo, FieldType, FieldValue};
use prism_particles::{
    Bounds, BudgetPolicy, Collide, Emitter, Interpolation, ModuleEntry, ParticleCollision,
    ParticleCurve, ParticleGradient, ParticleLayers, ParticleShape, ParticleSort, Spawn, Stretch,
};

use super::MaterialEntry;
use super::doc::{self, Kind, Node, Source, line_col};
use crate::params::{self, ParamDef, ParamType, ParamValue};
use crate::quality::{Lod, QualityLevel};
use crate::tracks::{
    CameraShakeTrack, ColorSource, DecalTrack, EventTrack, FlashParam, FlashShape, LightTrack,
    MeshFlashTrack, PostPulseTrack, Scalar, Track,
};
use crate::vfx::{Vfx, VfxEmitter};

/// What a curve key can carry besides `(t, v)`: the segment it starts and its explicit tangents.
type KeyExtras<T> = (Option<Interpolation>, Option<(T, T)>);

/// Deepest `inherits:` chain.
pub const MAX_INHERIT_DEPTH: usize = 16;

/// A `.vfx.ron` error. The message starts with `file:line:column` and the field path when there is
/// a position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VfxError {
    /// A problem at a point of a file.
    At {
        /// The file (asset path).
        file: String,
        /// Line (1-based).
        line: usize,
        /// Column (1-based).
        col: usize,
        /// The field, as a path (`emitters.sparks.module.params.speed`); empty for a syntax error.
        field: String,
        /// What is wrong.
        message: String,
    },
    /// `inherits:` goes back to a file it already went through.
    Cycle {
        /// The chain.
        chain: String,
    },
    /// `inherits:` chain deeper than [`MAX_INHERIT_DEPTH`].
    TooDeep {
        /// The chain up to the cutoff.
        chain: String,
    },
    /// A file could not be read.
    Io {
        /// The file.
        file: String,
        /// Why.
        message: String,
    },
}

impl fmt::Display for VfxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::At {
                file,
                line,
                col,
                field,
                message,
            } if field.is_empty() => write!(f, "{file}:{line}:{col}: {message}"),
            Self::At {
                file,
                line,
                col,
                field,
                message,
            } => write!(f, "{file}:{line}:{col}: `{field}`: {message}"),
            Self::Cycle { chain } => write!(f, "cycle in `inherits:` / `parent:` {chain}"),
            Self::TooDeep { chain } => {
                write!(
                    f,
                    "`inherits:` / `parent:` deeper than {MAX_INHERIT_DEPTH} levels: {chain}"
                )
            }
            Self::Io { file, message } => write!(f, "{file}: {message}"),
        }
    }
}

impl std::error::Error for VfxError {}

/// The merged tree and the files it came from.
pub struct Tree {
    pub(crate) sources: Vec<Source>,
    pub(crate) root: Node,
}

fn at(
    sources: &[Source],
    file: usize,
    offset: usize,
    field: &str,
    message: impl Into<String>,
) -> VfxError {
    let s = &sources[file];
    let (line, col) = line_col(&s.text, offset);
    VfxError::At {
        file: s.path.clone(),
        line,
        col,
        field: field.to_string(),
        message: message.into(),
    }
}

/// Reads the file and its `inherits:` chain and merges them (the oldest ancestor first, the file
/// last).
pub async fn read_tree(
    ctx: &mut LoadContext<'_>,
    path: AssetPath<'static>,
    text: String,
) -> Result<Tree, VfxError> {
    let mut sources = vec![Source {
        path: path.to_string(),
        text,
    }];
    let mut paths = vec![path.clone()];
    let mut roots: Vec<Node> = Vec::new();
    let mut i = 0;
    loop {
        let root = doc::parse(&sources[i].text, i)
            .map_err(|e| at(&sources, e.file, e.offset, "", e.message))?;
        let parent = match root.field("inherits") {
            None => None,
            Some(n) => match &n.kind {
                Kind::Str(p) => Some((chain::resolve_path(&paths[i], p), n.clone())),
                _ => {
                    return Err(at(
                        &sources,
                        i,
                        n.span.start,
                        "inherits",
                        format!(
                            "`inherits` must be a path in quotes, found {}",
                            n.describe()
                        ),
                    ));
                }
            },
        };
        roots.push(root);
        let Some((next, node)) = parent else { break };
        if paths
            .iter()
            .any(|p| p.path() == next.path() && p.source() == next.source())
        {
            let mut c: Vec<String> = paths.iter().map(ToString::to_string).collect();
            c.push(next.to_string());
            return Err(VfxError::Cycle {
                chain: c.join(" → "),
            });
        }
        if paths.len() >= MAX_INHERIT_DEPTH {
            let mut c: Vec<String> = paths.iter().map(ToString::to_string).collect();
            c.push(next.to_string());
            return Err(VfxError::TooDeep {
                chain: c.join(" → "),
            });
        }
        let bytes = ctx.read_asset_bytes(next.clone()).await.map_err(|e| {
            at(
                &sources,
                i,
                node.span.start,
                "inherits",
                format!("cannot read `{next}`: {e}"),
            )
        })?;
        let text = String::from_utf8(bytes).map_err(|e| VfxError::Io {
            file: next.to_string(),
            message: e.to_string(),
        })?;
        sources.push(Source {
            path: next.to_string(),
            text,
        });
        paths.push(next);
        i += 1;
    }
    // `roots[0]` is the file, the last is the oldest ancestor: the ancestor goes first.
    let mut it = roots.into_iter().rev();
    let mut merged = it.next().expect("at least the file");
    for over in it {
        merged = doc::merge(merged, over);
    }
    Ok(Tree {
        sources,
        root: merged,
    })
}

/// Why a module's `parent:` could not be merged (yet).
pub(crate) enum ParentRead {
    /// The file is not read yet: read it, and try again. The error is what to report if it cannot
    /// be read (its message is empty: the reader says why).
    Need(Box<(AssetPath<'static>, VfxError)>),
    /// A real error.
    Err(Box<VfxError>),
}

/// Replaces the `module:` of every emitter that has a `parent:` file by the parent's fields with the
/// module's own merged over them (the parent's `parent:` first, field by field, as `inherits:` does
/// for a whole file): a studio keeps `smoke_base.vfx-module.ron` (`( type: "smoke", params: (..) )`)
/// and each effect says only what differs. `texts` is what is already read; a file it does not have
/// is [`ParentRead::Need`].
pub(crate) fn merge_module_parents(
    root: &mut Node,
    sources: &mut Vec<Source>,
    texts: &dyn Fn(&AssetPath<'static>) -> Option<String>,
) -> Result<(), ParentRead> {
    let Kind::Struct(fields) = &mut root.kind else {
        return Ok(());
    };
    let Some((_, emitters)) = fields.iter_mut().find(|(k, _)| k.name == "emitters") else {
        return Ok(());
    };
    let Kind::Map(entries) = &mut emitters.kind else {
        return Ok(());
    };
    for (_, em) in entries {
        let Kind::Struct(ef) = &mut em.kind else {
            continue;
        };
        let Some((_, module)) = ef.iter_mut().find(|(k, _)| k.name == "module") else {
            continue;
        };
        if module.field("parent").is_none() {
            continue;
        }
        let node = std::mem::replace(
            module,
            Node {
                file: module.file,
                span: module.span.clone(),
                kind: Kind::Struct(Vec::new()),
            },
        );
        *module = resolve_module_parent(node, sources, texts, &mut Vec::new())?;
    }
    Ok(())
}

fn resolve_module_parent(
    node: Node,
    sources: &mut Vec<Source>,
    texts: &dyn Fn(&AssetPath<'static>) -> Option<String>,
    chain: &mut Vec<String>,
) -> Result<Node, ParentRead> {
    let Some(p) = node.field("parent") else {
        return Ok(node);
    };
    let fail = |sources: &[Source], n: &Node, msg: String| {
        ParentRead::Err(Box::new(at(
            sources,
            n.file,
            n.span.start,
            "module.parent",
            msg,
        )))
    };
    let Kind::Str(rel) = &p.kind else {
        return Err(fail(
            sources,
            p,
            format!("`parent` must be a path in quotes, found {}", p.describe()),
        ));
    };
    let from = AssetPath::parse(&sources[node.file].path).into_owned();
    let path = chain::resolve_path(&from, rel);
    let shown = |chain: &[String]| {
        let mut c: Vec<String> = chain.to_vec();
        c.push(path.to_string());
        c.join(" → ")
    };
    if chain.contains(&path.to_string()) {
        return Err(ParentRead::Err(Box::new(VfxError::Cycle {
            chain: shown(chain),
        })));
    }
    if chain.len() >= MAX_INHERIT_DEPTH {
        return Err(ParentRead::Err(Box::new(VfxError::TooDeep {
            chain: shown(chain),
        })));
    }
    let Some(text) = texts(&path) else {
        let why = at(
            sources,
            p.file,
            p.span.start,
            "module.parent",
            String::new(),
        );
        return Err(ParentRead::Need(Box::new((path, why))));
    };
    let idx = sources.len();
    sources.push(Source {
        path: path.to_string(),
        text,
    });
    let parsed = doc::parse(&sources[idx].text, idx)
        .map_err(|e| ParentRead::Err(Box::new(at(sources, e.file, e.offset, "", e.message))))?;
    if !matches!(parsed.kind, Kind::Struct(_)) {
        return Err(fail(
            sources,
            &parsed,
            format!(
                "a module file is a struct `( type: \"name\", params: (..) )`, found {}",
                parsed.describe()
            ),
        ));
    }
    chain.push(path.to_string());
    let base = resolve_module_parent(parsed, sources, texts, chain)?;
    chain.pop();
    Ok(doc::merge(base, node))
}

/// Merges the module `parent:` files into `tree`, reading them through the loader's context (so
/// editing a parent reloads the effect).
pub async fn read_module_parents(
    ctx: &mut LoadContext<'_>,
    tree: &mut Tree,
) -> Result<(), VfxError> {
    let mut cache: HashMap<String, String> = HashMap::new();
    loop {
        let mut root = tree.root.clone();
        let mut sources = tree.sources.clone();
        let done = merge_module_parents(&mut root, &mut sources, &|p| {
            cache.get(&p.to_string()).cloned()
        });
        match done {
            Ok(()) => {
                tree.root = root;
                tree.sources = sources;
                return Ok(());
            }
            Err(ParentRead::Err(e)) => return Err(*e),
            Err(ParentRead::Need(need)) => {
                let (path, why) = *need;
                let bytes = ctx
                    .read_asset_bytes(path.clone())
                    .await
                    .map_err(|e| with_message(why.clone(), format!("cannot read `{path}`: {e}")))?;
                let text = String::from_utf8(bytes).map_err(|e| VfxError::Io {
                    file: path.to_string(),
                    message: e.to_string(),
                })?;
                cache.insert(path.to_string(), text);
            }
        }
    }
}

/// `err` (an [`VfxError::At`]) with `message`.
pub(crate) fn with_message(err: VfxError, message: String) -> VfxError {
    match err {
        VfxError::At {
            file,
            line,
            col,
            field,
            ..
        } => VfxError::At {
            file,
            line,
            col,
            field,
            message,
        },
        other => other,
    }
}

type ChainKey = (usize, usize);

/// A material's chain and whether it is an inline `.mat.ron` body (positions inside it are then
/// relative to its start).
pub struct MatChain {
    chain: Vec<ChainFile>,
    inline_at: Option<(usize, usize)>,
}

/// Reads the `.mat.ron` of every emitter's `render: ..(material: ..)` (and the chain of their
/// `parent:`s) so the build itself needs no `await`. Reading goes through the loader context, so
/// editing a material reloads the effect.
pub async fn read_material_chains(
    ctx: &mut LoadContext<'_>,
    tree: &Tree,
) -> Result<HashMap<ChainKey, MatChain>, VfxError> {
    let mut out = HashMap::new();
    let Some(emitters) = tree.root.field("emitters") else {
        return Ok(out);
    };
    let Kind::Map(entries) = &emitters.kind else {
        return Ok(out); // the build reports it
    };
    for (key, em) in entries {
        let Kind::Str(name) = &key.kind else { continue };
        let Some(render) = em.field("render") else {
            continue;
        };
        let Kind::Named(_, body) = &render.kind else {
            continue;
        };
        let Some(mat) = body.field("material") else {
            continue;
        };
        let field = format!("emitters.{name}.render.material");
        let sources = &tree.sources;
        let (chain, inline_at) = match &mat.kind {
            Kind::Str(s) if looks_like_path(s) => {
                let from = AssetPath::parse(&sources[mat.file].path).into_owned();
                let p = chain::resolve_path(&from, s);
                let bytes = ctx.read_asset_bytes(p.clone()).await.map_err(|e| {
                    at(
                        sources,
                        mat.file,
                        mat.span.start,
                        &field,
                        format!("cannot read `{p}`: {e}"),
                    )
                })?;
                let text = String::from_utf8(bytes).map_err(|e| VfxError::Io {
                    file: p.to_string(),
                    message: e.to_string(),
                })?;
                (chain::read_chain(ctx, p, text).await, None)
            }
            Kind::Str(s) => (
                Ok(vec![ChainFile {
                    path: AssetPath::parse(&sources[mat.file].path).into_owned(),
                    src: format!("( type: \"{s}\" )"),
                }]),
                None,
            ),
            Kind::Struct(_) => {
                let from = AssetPath::parse(&sources[mat.file].path).into_owned();
                let text = sources[mat.file].text[mat.span.clone()].to_string();
                (
                    chain::read_chain(ctx, from, text).await,
                    Some((mat.file, mat.span.start)),
                )
            }
            _ => continue, // the build reports the wrong kind
        };
        let chain = chain.map_err(|e| mat_error(sources, mat, &field, &e, inline_at))?;
        out.insert((mat.file, mat.span.start), MatChain { chain, inline_at });
    }
    Ok(out)
}

fn looks_like_path(s: &str) -> bool {
    s.ends_with(".ron") || s.contains('/')
}

/// A `.mat.ron` error as a `.vfx.ron` one: positions inside an inline body are moved to where the
/// body is in the file.
fn mat_error(
    sources: &[Source],
    node: &Node,
    field: &str,
    e: &prism_asset::MatError,
    inline_at: Option<(usize, usize)>,
) -> VfxError {
    use prism_asset::MatError as M;
    match (e, inline_at) {
        (
            M::At {
                line, col, message, ..
            },
            Some((file, start)),
        ) => {
            let (l0, c0) = line_col(&sources[file].text, start);
            VfxError::At {
                file: sources[file].path.clone(),
                line: l0 + line - 1,
                col: if *line == 1 { c0 + col - 1 } else { *col },
                field: field.to_string(),
                message: message.clone(),
            }
        }
        (
            M::At {
                file,
                line,
                col,
                message,
            },
            None,
        ) => VfxError::At {
            file: file.clone(),
            line: *line,
            col: *col,
            field: field.to_string(),
            message: message.clone(),
        },
        (other, _) => at(
            sources,
            node.file,
            node.span.start,
            field,
            other.to_string(),
        ),
    }
}

// ------------------------------------------------------------------------------------------------
// Typing
// ------------------------------------------------------------------------------------------------

struct B<'a, 'c> {
    sources: &'a [Source],
    /// `None` for a reader that only turns text into values (save-back): it cannot load assets.
    ctx: Option<&'a mut LoadContext<'c>>,
    chains: HashMap<ChainKey, MatChain>,
    modules: &'a [ModuleEntry],
    materials: &'a [MaterialEntry],
    params: Vec<ParamDef>,
}

type R<T> = Result<T, VfxError>;

fn did_you_mean<'a>(name: &str, known: impl IntoIterator<Item = &'a str> + Clone) -> String {
    let list: Vec<&str> = known.clone().into_iter().collect();
    let mut msg = String::new();
    if let Some(s) = prism_shader::did_you_mean(name, known) {
        msg.push_str(&format!(" (did you mean `{s}`?)"));
    }
    if !list.is_empty() {
        msg.push_str(&format!("; expected: {}", list.join(", ")));
    }
    msg
}

impl<'c> B<'_, 'c> {
    /// The loader's context. Only the builders of assets call it; a reader has none.
    fn ctx(&mut self) -> &mut LoadContext<'c> {
        self.ctx
            .as_deref_mut()
            .expect("a Vfx reader that only parses values cannot load assets")
    }
}

/// Reads the value a `.vfx.ron` writes for the module field `info` (a `Float`, a `Keys([..])`
/// curve, a color, ..), the way the loader does, without a load context (save-back compares what
/// the file says with the live value).
pub(crate) fn read_field_value(
    sources: &[Source],
    info: &FieldInfo,
    node: &Node,
    path: &str,
) -> Result<FieldValue, VfxError> {
    let mut b = B {
        sources,
        ctx: None,
        chains: HashMap::new(),
        modules: &[],
        materials: &[],
        params: Vec::new(),
    };
    b.field_value(info, node, path)
}

/// Reads an emitter's `spawn: [..]` list the way the loader does (save-back compares it with the
/// live spawners).
pub(crate) fn read_spawns(
    sources: &[Source],
    node: &Node,
    path: &str,
) -> Result<Vec<Spawn>, VfxError> {
    let b = B {
        sources,
        ctx: None,
        chains: HashMap::new(),
        modules: &[],
        materials: &[],
        params: Vec::new(),
    };
    let Kind::List(items) = &node.kind else {
        return Err(b.err(node, path, "expected a list `[Burst(..), Rate(..)]`"));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, s)| b.spawn(s, &format!("{path}[{i}]")))
        .collect()
}

/// Reads a parameter's default (`Float(..)`, `Color(..)`, ..) the way the loader does.
pub(crate) fn read_param_value(
    sources: &[Source],
    node: &Node,
    path: &str,
) -> Result<ParamValue, VfxError> {
    let b = B {
        sources,
        ctx: None,
        chains: HashMap::new(),
        modules: &[],
        materials: &[],
        params: Vec::new(),
    };
    b.param_value(node, path)
}

impl B<'_, '_> {
    fn err(&self, n: &Node, field: &str, message: impl Into<String>) -> VfxError {
        at(self.sources, n.file, n.span.start, field, message)
    }

    fn key_err(&self, k: &doc::Key, field: &str, message: impl Into<String>) -> VfxError {
        at(self.sources, k.file, k.span.start, field, message)
    }

    /// The fields of a struct node, checking the names against `allowed`.
    fn fields<'n>(&self, n: &'n Node, path: &str, allowed: &[&str]) -> R<&'n [(doc::Key, Node)]> {
        let Some(fields) = n.fields() else {
            return Err(self.err(
                n,
                path,
                format!(
                    "expected a struct `( key: value, .. )`, found {}",
                    n.describe()
                ),
            ));
        };
        for (k, _) in fields {
            if !allowed.contains(&k.name.as_str()) {
                return Err(self.key_err(
                    k,
                    &format!("{path}.{}", k.name),
                    format!(
                        "unknown field `{}`{}",
                        k.name,
                        did_you_mean(&k.name, allowed.iter().copied())
                    ),
                ));
            }
        }
        Ok(fields)
    }

    fn f32(&self, n: &Node, path: &str) -> R<f32> {
        match n.kind {
            Kind::Num(v, _) => Ok(v as f32),
            _ => Err(self.err(
                n,
                path,
                format!("expected a number, found {}", n.describe()),
            )),
        }
    }

    fn u32(&self, n: &Node, path: &str) -> R<u32> {
        match n.kind {
            Kind::Num(v, _) if v >= 0.0 && v.fract() == 0.0 && v <= f64::from(u32::MAX) => {
                Ok(v as u32)
            }
            _ => Err(self.err(
                n,
                path,
                format!(
                    "expected a whole number (0 or more), found {}",
                    n.describe()
                ),
            )),
        }
    }

    fn bool(&self, n: &Node, path: &str) -> R<bool> {
        match n.kind {
            Kind::Bool(b) => Ok(b),
            _ => Err(self.err(
                n,
                path,
                format!("expected `true` or `false`, found {}", n.describe()),
            )),
        }
    }

    fn string<'n>(&self, n: &'n Node, path: &str) -> R<&'n str> {
        match &n.kind {
            Kind::Str(s) => Ok(s),
            _ => Err(self.err(
                n,
                path,
                format!("expected a string in quotes, found {}", n.describe()),
            )),
        }
    }

    fn floats(&self, n: &Node, count: usize, path: &str) -> R<Vec<f32>> {
        match &n.kind {
            Kind::Tuple(items) if items.len() == count => {
                items.iter().map(|i| self.f32(i, path)).collect()
            }
            Kind::Tuple(items) => Err(self.err(
                n,
                path,
                format!("expected {count} numbers `(..)`, found {}", items.len()),
            )),
            _ => Err(self.err(
                n,
                path,
                format!("expected {count} numbers `(..)`, found {}", n.describe()),
            )),
        }
    }

    fn vec3(&self, n: &Node, path: &str) -> R<Vec3> {
        let v = self.floats(n, 3, path)?;
        Ok(Vec3::new(v[0], v[1], v[2]))
    }

    /// A color: `Rgba(r, g, b, a)` (linear), `Srgba(..)`, `Srgb(r, g, b)`, `Hex("#rrggbb")` or a
    /// linear tuple `(r, g, b, a)`.
    fn color(&self, n: &Node, path: &str) -> R<LinearRgba> {
        match &n.kind {
            Kind::Named(name, body) => {
                let nums = |c: usize| -> R<Vec<f32>> { self.floats(body, c, path) };
                match name.as_str() {
                    "Rgba" => nums(4).map(|v| LinearRgba::new(v[0], v[1], v[2], v[3])),
                    "Rgb" => nums(3).map(|v| LinearRgba::new(v[0], v[1], v[2], 1.0)),
                    "Srgba" => nums(4).map(|v| Srgba::new(v[0], v[1], v[2], v[3]).into()),
                    "Srgb" => nums(3).map(|v| Srgba::rgb(v[0], v[1], v[2]).into()),
                    "Hex" => {
                        let Kind::Tuple(t) = &body.kind else {
                            return Err(self.err(n, path, "expected `Hex(\"#rrggbb\")`"));
                        };
                        let [h] = t.as_slice() else {
                            return Err(self.err(n, path, "expected `Hex(\"#rrggbb\")`"));
                        };
                        let s = self.string(h, path)?;
                        Srgba::hex(s)
                            .map(LinearRgba::from)
                            .map_err(|e| self.err(h, path, format!("Hex(\"{s}\"): {e}")))
                    }
                    other => Err(self.err(
                        n,
                        path,
                        format!(
                            "unknown color `{other}(..)`{}",
                            did_you_mean(other, ["Rgba", "Rgb", "Srgba", "Srgb", "Hex"])
                        ),
                    )),
                }
            }
            Kind::Tuple(t) if t.len() == 4 || t.len() == 3 => {
                let v = self.floats(n, t.len(), path)?;
                Ok(LinearRgba::new(v[0], v[1], v[2], v.get(3).copied().unwrap_or(1.0)))
            }
            _ => Err(self.err(
                n,
                path,
                format!("expected a color (`Rgba(r, g, b, a)`, `Srgb(..)`, `Hex(\"..\")` or `(r, g, b, a)`), found {}", n.describe()),
            )),
        }
    }

    fn quality(&self, n: &Node, path: &str) -> R<QualityLevel> {
        let Kind::Ident(i) = &n.kind else {
            return Err(self.err(
                n,
                path,
                format!("expected Low, Medium, High or Epic, found {}", n.describe()),
            ));
        };
        QualityLevel::from_name(i).ok_or_else(|| {
            self.err(
                n,
                path,
                format!(
                    "unknown quality `{i}`{}",
                    did_you_mean(i, QualityLevel::ALL.map(QualityLevel::name))
                ),
            )
        })
    }

    /// `Keys([(t, v), ..])`, `Smooth([..])`, `Step([..])`, `Hermite([..])`, `Constant(v)` or
    /// `Linear(a, b)`. A key is `(t, v)`, `(t, v, Segment)` or `(t, v, Segment, (in, out))`.
    fn curve(&self, n: &Node, path: &str) -> R<ParticleCurve<f32>> {
        self.curve_of(n, path, "a number", &|n| self.f32(n, path))
    }

    /// A curve of `vec2`s: `Keys([(t, (x, y)), ..])`, `Constant((x, y))`, ..
    fn curve_vec2(&self, n: &Node, path: &str) -> R<ParticleCurve<Vec2>> {
        self.curve_of(n, path, "a `(x, y)` pair", &|n| {
            let v = self.floats(n, 2, path)?;
            Ok(Vec2::new(v[0], v[1]))
        })
    }

    /// A curve of `vec3`s: `Keys([(t, (x, y, z)), ..])`, `Constant((x, y, z))`, ..
    fn curve_vec3(&self, n: &Node, path: &str) -> R<ParticleCurve<Vec3>> {
        self.curve_of(n, path, "an `(x, y, z)` triple", &|n| self.vec3(n, path))
    }

    /// A curve whose values `value` reads (`what` names them in messages).
    fn curve_of<T: CurveValue>(
        &self,
        n: &Node,
        path: &str,
        what: &str,
        value: &dyn Fn(&Node) -> R<T>,
    ) -> R<ParticleCurve<T>> {
        let Kind::Named(name, body) = &n.kind else {
            return Err(self.err(
                n,
                path,
                format!("expected a curve (`Keys([(t, v), ..])`, `Smooth([..])`, `Step([..])`, `Hermite([..])`, `Constant(v)` or `Linear(a, b)`, where v is {what}), found {}", n.describe()),
            ));
        };
        let one = |i: usize, count: usize| -> R<T> {
            match &body.kind {
                // `Constant(v)` is a one-tuple, but a `(x, y)` value is itself a tuple: a body
                // that is the value (for `count == 1`) is accepted as well.
                Kind::Tuple(t) if t.len() == count => value(&t[i]),
                _ if count == 1 => value(body),
                _ => Err(self.err(n, path, format!("`{name}(..)` takes {count} value(s)"))),
            }
        };
        match name.as_str() {
            "Constant" => Ok(ParticleCurve::constant(one(0, 1)?)),
            "Linear" => Ok(ParticleCurve::linear(one(0, 2)?, one(1, 2)?)),
            "Keys" | "Smooth" | "Step" | "Hermite" => {
                let list = self.single_list(n, body, path)?;
                let mut keys = Vec::new();
                // Per key: the segment it starts (None = the curve's) and its explicit tangents.
                let mut extras: Vec<KeyExtras<T>> = Vec::new();
                for k in list {
                    let Kind::Tuple(kv) = &k.kind else {
                        return Err(self.err(
                            k,
                            path,
                            format!("expected `(t, v)`, found {}", k.describe()),
                        ));
                    };
                    if !(2..=4).contains(&kv.len()) {
                        return Err(self.err(
                            k,
                            path,
                            "a key is `(t, v)`, `(t, v, Segment)` or `(t, v, Segment, (in, out))`",
                        ));
                    }
                    let t = self.f32(&kv[0], path)?;
                    let v = value(&kv[1])?;
                    if !t.is_finite() || !v.is_finite() {
                        return Err(self.err(k, path, "keys must be finite numbers"));
                    }
                    let segment = match kv.get(2) {
                        None => None,
                        Some(sn) => match &sn.kind {
                            Kind::Ident(i) if i == "Default" => None,
                            Kind::Ident(i) => {
                                Some(Interpolation::from_name(i).ok_or_else(|| {
                                    self.err(
                                        sn,
                                        path,
                                        format!(
                                            "unknown segment `{i}`{}",
                                            did_you_mean(
                                                i,
                                                ["Default", "Linear", "Smooth", "Step", "Hermite"]
                                            )
                                        ),
                                    )
                                })?)
                            }
                            _ => {
                                return Err(self.err(
                                    sn,
                                    path,
                                    format!(
                                        "expected a segment (`Default`, `Linear`, `Smooth`, `Step` or `Hermite`), found {}",
                                        sn.describe()
                                    ),
                                ));
                            }
                        },
                    };
                    let tangents = match kv.get(3) {
                        None => None,
                        Some(tn) => match &tn.kind {
                            Kind::Tuple(pair) if pair.len() == 2 => {
                                let (i, o) = (value(&pair[0])?, value(&pair[1])?);
                                if !i.is_finite() || !o.is_finite() {
                                    return Err(self.err(tn, path, "tangents must be finite"));
                                }
                                Some((i, o))
                            }
                            _ => {
                                return Err(self.err(
                                    tn,
                                    path,
                                    format!("tangents are `(in, out)`, found {}", tn.describe()),
                                ));
                            }
                        },
                    };
                    keys.push((t, v));
                    extras.push((segment, tangents));
                }
                if keys.is_empty() {
                    return Err(self.err(n, path, "a curve needs at least one key"));
                }
                // `ParticleCurve::keys` sorts; sort the extras the same way (stable on `t`).
                let mut order: Vec<usize> = (0..keys.len()).collect();
                order.sort_by(|a, b| keys[*a].0.total_cmp(&keys[*b].0));
                let mut c = ParticleCurve::keys(keys);
                c = c.with_interpolation(Interpolation::from_name(name).unwrap_or_default());
                for (i, src) in order.into_iter().enumerate() {
                    let (segment, tangents) = extras[src];
                    c.set_segment(i, segment);
                    c.set_tangents(i, tangents);
                }
                Ok(c)
            }
            other => Err(self.err(
                n,
                path,
                format!(
                    "unknown curve `{other}(..)`{}",
                    did_you_mean(
                        other,
                        ["Keys", "Smooth", "Step", "Hermite", "Constant", "Linear"]
                    )
                ),
            )),
        }
    }

    /// The `[..]` inside `Name([..])`.
    fn single_list<'n>(&self, n: &Node, body: &'n Node, path: &str) -> R<&'n [Node]> {
        match &body.kind {
            Kind::Tuple(t) if t.len() == 1 => match &t[0].kind {
                Kind::List(l) => Ok(l),
                _ => Err(self.err(&t[0], path, "expected a list `[ .. ]`")),
            },
            _ => Err(self.err(n, path, "expected `Name([ .. ])`")),
        }
    }

    /// `Keys([(t, color), ..])`, `Linear(a, b)` or `Constant(c)`.
    fn gradient(&self, n: &Node, path: &str) -> R<ParticleGradient> {
        let Kind::Named(name, body) = &n.kind else {
            return Err(self.err(
                n,
                path,
                format!("expected a gradient (`Keys([(t, color), ..])`, `Linear(a, b)` or `Constant(c)`), found {}", n.describe()),
            ));
        };
        match name.as_str() {
            "Constant" | "Linear" => {
                let Kind::Tuple(t) = &body.kind else {
                    return Err(self.err(n, path, format!("`{name}(..)` takes colors")));
                };
                match (name.as_str(), t.as_slice()) {
                    ("Constant", [c]) => Ok(ParticleGradient::constant(self.color(c, path)?)),
                    ("Linear", [a, b]) => Ok(ParticleGradient::linear(
                        self.color(a, path)?,
                        self.color(b, path)?,
                    )),
                    _ => Err(self.err(
                        n,
                        path,
                        format!(
                            "`{name}(..)` takes {} color(s)",
                            if name == "Constant" { 1 } else { 2 }
                        ),
                    )),
                }
            }
            "Keys" => {
                let list = self.single_list(n, body, path)?;
                let mut keys = Vec::new();
                for k in list {
                    let Kind::Tuple(t) = &k.kind else {
                        return Err(self.err(k, path, "expected `(t, color)`"));
                    };
                    let [t0, c] = t.as_slice() else {
                        return Err(self.err(k, path, "expected `(t, color)`"));
                    };
                    keys.push((self.f32(t0, path)?, self.color(c, path)?));
                }
                if keys.is_empty() {
                    return Err(self.err(n, path, "a gradient needs at least one key"));
                }
                Ok(ParticleGradient::keys(keys))
            }
            other => Err(self.err(
                n,
                path,
                format!(
                    "unknown gradient `{other}(..)`{}",
                    did_you_mean(other, ["Keys", "Linear", "Constant"])
                ),
            )),
        }
    }

    // ---- parameters ----------------------------------------------------------------------

    fn param_value(&self, n: &Node, path: &str) -> R<ParamValue> {
        let Kind::Named(name, body) = &n.kind else {
            return Err(self.err(
                n,
                path,
                format!("expected `Float(..)`, `Vec2(..)`, `Vec3(..)`, `Vec4(..)` or `Color(..)`, found {}", n.describe()),
            ));
        };
        let inner = |count: usize| -> R<Vec<f32>> {
            match &body.kind {
                Kind::Tuple(t) if t.len() == 1 && matches!(t[0].kind, Kind::Tuple(_)) => {
                    self.floats(&t[0], count, path)
                }
                _ => self.floats(body, count, path),
            }
        };
        match name.as_str() {
            "Float" => match &body.kind {
                Kind::Tuple(t) if t.len() == 1 => Ok(ParamValue::Float(self.f32(&t[0], path)?)),
                _ => Err(self.err(n, path, "expected `Float(1.0)`")),
            },
            "Vec2" => inner(2).map(|v| ParamValue::Vec2(Vec2::new(v[0], v[1]))),
            "Vec3" => inner(3).map(|v| ParamValue::Vec3(Vec3::new(v[0], v[1], v[2]))),
            "Vec4" => inner(4).map(|v| ParamValue::Vec4(Vec4::from_slice(&v))),
            "Color" => match &body.kind {
                Kind::Tuple(t) if t.len() == 1 => Ok(ParamValue::Color(self.color(&t[0], path)?)),
                _ => Err(self.err(n, path, "expected `Color(Rgba(r, g, b, a))`")),
            },
            other => Err(self.err(
                n,
                path,
                format!(
                    "unknown parameter type `{other}`{}",
                    did_you_mean(other, ["Float", "Vec2", "Vec3", "Vec4", "Color"])
                ),
            )),
        }
    }

    fn param_def(&self, name: &str) -> Option<&ParamDef> {
        self.params.iter().find(|d| d.name == name)
    }

    /// `Param("name")`, if `n` is one: the parameter's name, checked to exist.
    fn param_ref(&self, n: &Node, path: &str) -> R<Option<(String, ParamType)>> {
        let Kind::Named(name, body) = &n.kind else {
            return Ok(None);
        };
        if name != "Param" {
            return Ok(None);
        }
        let Kind::Tuple(t) = &body.kind else {
            return Err(self.err(n, path, "expected `Param(\"name\")`"));
        };
        let [s] = t.as_slice() else {
            return Err(self.err(n, path, "expected `Param(\"name\")`"));
        };
        let pname = self.string(s, path)?;
        match self.param_def(pname) {
            Some(d) => Ok(Some((pname.to_string(), d.default.ty()))),
            None => Err(self.err(
                s,
                path,
                format!(
                    "the Vfx has no parameter `{pname}`{}",
                    did_you_mean(pname, self.params.iter().map(|d| d.name.as_str()))
                ),
            )),
        }
    }

    fn scalar(&self, n: &Node, path: &str) -> R<Scalar> {
        if let Some((name, ty)) = self.param_ref(n, path)? {
            if ty != ParamType::Float {
                return Err(self.err(
                    n,
                    path,
                    format!(
                        "`{name}` is a {}, a number is needed (a `Float` parameter)",
                        ty.name()
                    ),
                ));
            }
            return Ok(Scalar::Param(name));
        }
        Ok(Scalar::Value(self.f32(n, path)?))
    }

    fn color_source(&self, n: &Node, path: &str) -> R<ColorSource> {
        if let Some((name, ty)) = self.param_ref(n, path)? {
            if !matches!(ty, ParamType::Color | ParamType::Vec3 | ParamType::Vec4) {
                return Err(self.err(n, path, format!("`{name}` is a {}, a color is needed (a `Color`, `Vec3` or `Vec4` parameter)", ty.name())));
            }
            return Ok(ColorSource::Param(name));
        }
        Ok(ColorSource::Value(self.color(n, path)?))
    }
}

// ------------------------------------------------------------------------------------------------
// The document
// ------------------------------------------------------------------------------------------------

const ROOT_KEYS: &[&str] = &[
    "inherits", "duration", "looping", "params", "emitters", "tracks", "lod",
];
const EMITTER_KEYS: &[&str] = &[
    "module",
    "capacity",
    "budget",
    "emit_slices",
    "on_budget_full",
    "spawn",
    "render",
    "sort",
    "collide",
    "collision",
    "response",
    "collide_layers",
    "field_layers",
    "events",
    "event_capacity",
    "hit_capacity",
    "neighbors",
    "ordered_neighbors",
    "stats",
    "seed",
    "max_lifetime",
    "bounds",
    "simulate_when_culled",
    "max_emits_per_frame",
    "bind",
    "min_quality",
];

/// Builds the [`Vfx`] from the merged tree.
pub fn build_vfx(
    ctx: &mut LoadContext<'_>,
    tree: &Tree,
    chains: HashMap<ChainKey, MatChain>,
    modules: &[ModuleEntry],
    materials: &[MaterialEntry],
) -> Result<Vfx, VfxError> {
    let mut b = B {
        sources: &tree.sources,
        ctx: Some(ctx),
        chains,
        modules,
        materials,
        params: Vec::new(),
    };
    let root = &tree.root;
    b.fields(root, "", ROOT_KEYS)?;
    let mut vfx = Vfx::new();

    if let Some(n) = root.field("duration") {
        vfx = vfx.duration(b.f32(n, "duration")?);
    }
    if let Some(n) = root.field("looping")
        && b.bool(n, "looping")?
    {
        vfx = vfx.looping();
    }

    // Parameters first: tracks and bindings refer to them.
    if let Some(n) = root.field("params") {
        let Kind::Map(entries) = &n.kind else {
            return Err(b.err(
                n,
                "params",
                format!(
                    "expected a map `{{ \"name\": Float(1.0), .. }}`, found {}",
                    n.describe()
                ),
            ));
        };
        let mut decl: Vec<(String, ParamValue)> = Vec::new();
        for (k, v) in entries {
            let name = b.string(k, "params")?.to_string();
            let path = format!("params.{name}");
            decl.push((name, b.param_value(v, &path)?));
        }
        b.params = params::pack(&decl).map_err(|e| {
            let culprit = match &e {
                params::ParamError::Duplicate(c) | params::ParamError::TooMany { name: c, .. } => c,
            };
            let at_node = entries
                .iter()
                .rev()
                .find(|(k, _)| matches!(&k.kind, Kind::Str(s) if s == culprit))
                .map_or(n, |(k, _)| k);
            b.err(at_node, "params", e.to_string())
        })?;
        for d in &b.params {
            vfx = vfx.param(d.name.clone(), d.default);
        }
    }

    if let Some(n) = root.field("emitters") {
        let Kind::Map(entries) = &n.kind else {
            return Err(b.err(
                n,
                "emitters",
                format!(
                    "expected a map `{{ \"name\": (module: .., ..), .. }}`, found {}",
                    n.describe()
                ),
            ));
        };
        for (k, v) in entries {
            let name = b.string(k, "emitters")?.to_string();
            let e = b.emitter(&name, v)?;
            vfx = vfx.emitter(name, e);
        }
    }

    if let Some(n) = root.field("tracks") {
        let mut tracks: Vec<(Option<String>, &Node)> = Vec::new();
        match &n.kind {
            Kind::Map(entries) => {
                for (k, v) in entries {
                    tracks.push((Some(b.string(k, "tracks")?.to_string()), v));
                }
            }
            Kind::List(items) => tracks.extend(items.iter().map(|v| (None, v))),
            _ => {
                return Err(b.err(
                    n,
                    "tracks",
                    format!(
                        "expected a map `{{ \"name\": Light(..), .. }}` or a list, found {}",
                        n.describe()
                    ),
                ));
            }
        }
        for (i, (name, v)) in tracks.into_iter().enumerate() {
            let path = match &name {
                Some(n) => format!("tracks.{n}"),
                None => format!("tracks[{i}]"),
            };
            let mut t = b.track(v, &path)?;
            t.common_mut().name = name;
            vfx = vfx.track(t);
        }
    }

    if let Some(n) = root.field("lod") {
        let f = b.fields(
            n,
            "lod",
            &[
                "cull_distance",
                "reduce_from",
                "min_spawn_scale",
                "radius",
                "cull_below",
                "reduce_below",
            ],
        )?;
        let mut lod = Lod::NONE;
        for (k, v) in f {
            let path = format!("lod.{}", k.name);
            let x = b.f32(v, &path)?;
            match k.name.as_str() {
                "cull_distance" => lod.cull_distance = Some(x),
                "reduce_from" => lod.reduce_from = Some(x),
                "radius" => lod.radius = x.max(0.0),
                "cull_below" => lod.cull_below = Some(x),
                "reduce_below" => lod.reduce_below = Some(x),
                _ => lod.min_spawn_scale = x,
            }
        }
        vfx = vfx.lod(lod);
    }
    Ok(vfx)
}

impl B<'_, '_> {
    fn emitter(&mut self, name: &str, n: &Node) -> R<VfxEmitter> {
        let path = format!("emitters.{name}");
        let fields = self.fields(n, &path, EMITTER_KEYS)?;
        let get = |k: &str| fields.iter().find(|(key, _)| key.name == k).map(|(_, v)| v);
        let module = get("module").ok_or_else(|| {
            self.err(
                n,
                &path,
                "an emitter needs `module: (type: \"..\", params: (..))`",
            )
        })?;
        let mut emitter = self.module(name, module, &format!("{path}.module"))?;

        if let Some(v) = get("capacity") {
            emitter = emitter.capacity(self.u32(v, &format!("{path}.capacity"))?);
        }
        if let Some(v) = get("budget") {
            emitter = emitter.budget(self.u32(v, &format!("{path}.budget"))?);
        }
        if let Some(v) = get("emit_slices") {
            emitter = emitter.emit_slices(self.u32(v, &format!("{path}.emit_slices"))?);
        }
        if let Some(v) = get("on_budget_full") {
            let p = format!("{path}.on_budget_full");
            emitter = emitter.on_budget_full(match &v.kind {
                Kind::Ident(i) if i == "Skip" => BudgetPolicy::Skip,
                Kind::Ident(i) if i == "Steal" => BudgetPolicy::Steal,
                _ => return Err(self.err(v, &p, "expected `Skip` or `Steal`")),
            });
        }
        if let Some(v) = get("spawn") {
            let p = format!("{path}.spawn");
            let Kind::List(items) = &v.kind else {
                return Err(self.err(
                    v,
                    &p,
                    format!(
                        "expected a list `[Burst(..), Rate(..)]`, found {}",
                        v.describe()
                    ),
                ));
            };
            for (i, s) in items.iter().enumerate() {
                emitter = emitter.spawn(self.spawn(s, &format!("{p}[{i}]"))?);
            }
        }
        if let Some(v) = get("render") {
            emitter = emitter.render(self.render(v, &format!("{path}.render"))?);
        }
        if let Some(v) = get("sort") {
            let p = format!("{path}.sort");
            emitter = emitter.sort(match &v.kind {
                Kind::Ident(i) if i == "None" => ParticleSort::None,
                Kind::Ident(i) if i == "BackToFront" => ParticleSort::BackToFront,
                _ => return Err(self.err(v, &p, "expected `None` or `BackToFront`")),
            });
        }
        // `collision` and `response` are the same settings (the response of the emitter to the
        // scene depth and to the analytic colliders): `collision` is V4's name, `response` the
        // proposal's.
        let mut collision = ParticleCollision::default();
        let mut has_collision = false;
        for key in ["collision", "response"] {
            if let Some(v) = get(key) {
                self.collision_response(v, &format!("{path}.{key}"), &mut collision)?;
                has_collision = true;
            }
        }
        if has_collision {
            emitter = emitter.collision(collision);
        }
        if let Some(v) = get("collide") {
            let p = format!("{path}.collide");
            let Kind::List(items) = &v.kind else {
                return Err(self.err(v, &p, "expected a list `[Depth, Colliders]`"));
            };
            let info = emitter.module_info();
            let mut sources = Vec::new();
            for (i, x) in items.iter().enumerate() {
                let xp = format!("{p}[{i}]");
                match &x.kind {
                    Kind::Ident(s) if s == "Depth" => {
                        if info.collide != prism_particles::ParticleCollide::Depth {
                            return Err(self.err(x, &xp, format!("the module `{}` was not compiled with `collide = Depth`: add it to its `#[particles(..)]`", emitter.module_name())));
                        }
                        sources.push(Collide::Depth);
                    }
                    Kind::Ident(s) if s == "Colliders" => {
                        if !info.colliders {
                            return Err(self.err(x, &xp, format!("the module `{}` was not compiled with `collide = Colliders`: add it to its `#[particles(..)]`", emitter.module_name())));
                        }
                        sources.push(Collide::Colliders);
                    }
                    _ => return Err(self.err(x, &xp, "expected `Depth` or `Colliders`")),
                }
            }
            emitter = emitter.collide(sources);
        }
        for (key, is_collide) in [("collide_layers", true), ("field_layers", false)] {
            if let Some(v) = get(key) {
                let layers = ParticleLayers(self.u32(v, &format!("{path}.{key}"))?);
                emitter = if is_collide {
                    emitter.collide_layers(layers)
                } else {
                    emitter.field_layers(layers)
                };
            }
        }
        if let Some(v) = get("events") {
            let p = format!("{path}.events");
            let Kind::List(items) = &v.kind else {
                return Err(self.err(
                    v,
                    &p,
                    "expected a list of the module's event names `[\"Hit\"]`",
                ));
            };
            let info = emitter.module_info();
            let mut names = Vec::new();
            for (i, x) in items.iter().enumerate() {
                let xp = format!("{p}[{i}]");
                let name = self.string(x, &xp)?;
                if !info.has_event || name != emitter.event_name() {
                    return Err(self.err(
                        x,
                        &xp,
                        if info.has_event {
                            format!("the module `{}` has the event `{}`, not `{name}`", emitter.module_name(), emitter.event_name())
                        } else {
                            format!("the module `{}` has no typed events: add `events(YourEvent)` to its `#[particles(..)]`", emitter.module_name())
                        },
                    ));
                }
                names.push(name.to_string());
            }
            emitter = emitter.events(names);
        }
        if let Some(v) = get("event_capacity") {
            emitter = emitter.event_capacity(self.u32(v, &format!("{path}.event_capacity"))?);
        }
        if let Some(v) = get("hit_capacity") {
            emitter = emitter.hit_capacity(self.u32(v, &format!("{path}.hit_capacity"))?);
        }
        if let Some(v) = get("ordered_neighbors")
            && self.bool(v, &format!("{path}.ordered_neighbors"))?
        {
            emitter = emitter.ordered_neighbors();
        }
        if let Some(v) = get("neighbors") {
            let p = format!("{path}.neighbors");
            if emitter.module_info().neighbors.is_none() {
                return Err(self.err(v, &p, format!("the module `{}` has no neighbours grid: add `neighbors(radius = ..)` to its `#[particles(..)]`", emitter.module_name())));
            }
            emitter = emitter.neighbors(self.f32(v, &p)?);
        }
        if let Some(v) = get("stats")
            && self.bool(v, &format!("{path}.stats"))?
        {
            emitter = emitter.with_stats();
        }
        if let Some(v) = get("seed") {
            emitter = emitter.seed(self.u32(v, &format!("{path}.seed"))?);
        }
        if let Some(v) = get("max_lifetime") {
            emitter = emitter.max_lifetime(self.f32(v, &format!("{path}.max_lifetime"))?);
        }
        if let Some(v) = get("bounds") {
            let p = format!("{path}.bounds");
            emitter = emitter.bounds(match &v.kind {
                Kind::Ident(i) if i == "None" => Bounds::None,
                // Measured on the GPU, with half a meter of slack for new spawns.
                Kind::Ident(i) if i == "Gpu" => Bounds::gpu(0.5),
                Kind::Named(s, body) if s == "Radius" || s == "Speed" || s == "Gpu" => {
                    let Kind::Tuple(t) = &body.kind else {
                        return Err(self.err(v, &p, format!("expected `{s}(number)`")));
                    };
                    let [x] = t.as_slice() else {
                        return Err(self.err(v, &p, format!("expected `{s}(number)`")));
                    };
                    let x = self.f32(x, &p)?;
                    match s.as_str() {
                        "Radius" => Bounds::radius(x),
                        "Gpu" => Bounds::gpu(x),
                        _ => Bounds::speed(x),
                    }
                }
                _ => {
                    return Err(self.err(
                        v,
                        &p,
                        "expected `Radius(m)`, `Speed(m/s)`, `Gpu`, `Gpu(margin_m)` or `None`",
                    ));
                }
            });
        }
        if let Some(v) = get("simulate_when_culled") {
            emitter = emitter
                .simulate_when_culled(self.bool(v, &format!("{path}.simulate_when_culled"))?);
        }
        if let Some(v) = get("max_emits_per_frame") {
            emitter =
                emitter.max_emits_per_frame(self.u32(v, &format!("{path}.max_emits_per_frame"))?);
        }
        let mut out = VfxEmitter::new(emitter);
        if let Some(v) = get("min_quality") {
            out = out.min_quality(self.quality(v, &format!("{path}.min_quality"))?);
        }
        if let Some(v) = get("bind") {
            let p = format!("{path}.bind");
            let Kind::Map(entries) = &v.kind else {
                return Err(self.err(
                    v,
                    &p,
                    format!(
                        "expected a map `{{ \"module field\": \"parameter\" }}`, found {}",
                        v.describe()
                    ),
                ));
            };
            let module_name = out.emitter.module_name();
            let entry = self.modules.iter().find(|e| e.name == module_name);
            for (k, x) in entries {
                let field = self.string(k, &p)?.to_string();
                let param = self.string(x, &format!("{p}.{field}"))?.to_string();
                let bp = format!("{p}.{field}");
                let Some(def) = self.param_def(&param) else {
                    return Err(self.err(
                        x,
                        &bp,
                        format!(
                            "the Vfx has no parameter `{param}`{}",
                            did_you_mean(&param, self.params.iter().map(|d| d.name.as_str()))
                        ),
                    ));
                };
                let ty = def.default.ty();
                if let Some(entry) = entry {
                    match entry.field(&field) {
                        Some(FieldInfo {
                            ty: FieldType::Param(mt),
                            ..
                        }) => {
                            if !ty.binds_to(mt) {
                                return Err(self.err(
                                    x,
                                    &bp,
                                    format!(
                                        "`{param}` is a {} but the field `{field}` of `{}` is a {}",
                                        ty.name(),
                                        entry.name,
                                        mt.describe()
                                    ),
                                ));
                            }
                        }
                        Some(f) => {
                            return Err(self.err(k, &bp, format!(
                                "the field `{field}` of `{}` is a {}, only `#[param]` fields can be bound",
                                entry.name, f.ty.describe()
                            )));
                        }
                        None => {
                            let names: Vec<&str> = entry
                                .fields
                                .iter()
                                .filter(|f| matches!(f.ty, FieldType::Param(_)))
                                .map(|f| f.name)
                                .collect();
                            return Err(self.err(
                                k,
                                &bp,
                                format!(
                                    "`{}` has no `#[param]` field `{field}`{}",
                                    entry.name,
                                    did_you_mean(&field, names.iter().copied())
                                ),
                            ));
                        }
                    }
                }
                out = out.bind(field, param);
            }
        }
        Ok(out)
    }

    fn module(&mut self, emitter_name: &str, n: &Node, path: &str) -> R<Emitter> {
        let fields = self.fields(n, path, &["type", "params", "parent"])?;
        let ty_node = fields
            .iter()
            .find(|(k, _)| k.name == "type")
            .map(|(_, v)| v)
            .ok_or_else(|| self.err(n, path, "a module needs `type: \"name\"`"))?;
        let tpath = format!("{path}.type");
        let type_name = self.string(ty_node, &tpath)?;
        let Some(entry) = self.modules.iter().find(|e| e.matches(type_name)) else {
            let known: Vec<&str> = self.modules.iter().map(|e| e.name).collect();
            return Err(self.err(
                ty_node,
                &tpath,
                format!(
                    "no module is registered as `{type_name}`{}{}",
                    did_you_mean(type_name, known.iter().copied()),
                    if known.is_empty() {
                        "; register one with `app.add_vfx_module_data::<M>()` (it needs a `Default`)"
                    } else {
                        ""
                    }
                ),
            ));
        };
        if !entry.can_construct() {
            return Err(self.err(
                ty_node,
                &tpath,
                format!(
                    "the module `{}` was registered without a `Default`: use `add_vfx_module_data::<M>()` to name it from a file",
                    entry.name
                ),
            ));
        }
        let mut values: Vec<(String, FieldValue)> = Vec::new();
        if let Some(pn) = fields
            .iter()
            .find(|(k, _)| k.name == "params")
            .map(|(_, v)| v)
        {
            let ppath = format!("{path}.params");
            let names: Vec<&str> = entry.fields.iter().map(|f| f.name).collect();
            let f = self.fields(pn, &ppath, &names).map_err(|e| match e {
                // A better message for an unknown field: the module's name.
                VfxError::At {
                    file,
                    line,
                    col,
                    field,
                    message,
                } => VfxError::At {
                    file,
                    line,
                    col,
                    field,
                    message: format!("{message} (`{}` fields)", entry.name),
                },
                other => other,
            })?;
            for (k, v) in f {
                let fp = format!("{ppath}.{}", k.name);
                let info = entry.field(&k.name).expect("checked by `fields`");
                values.push((k.name.clone(), self.field_value(info, v, &fp)?));
            }
        }
        let label = format!("module/{emitter_name}");
        match entry.construct(self.ctx(), &label, &values) {
            Some(Ok(e)) => Ok(e),
            Some(Err(e)) => Err(self.err(n, path, e.to_string())),
            None => unreachable!("checked by `can_construct`"),
        }
    }

    fn field_value(&mut self, info: &FieldInfo, n: &Node, path: &str) -> R<FieldValue> {
        match &info.ty {
            FieldType::Curve => Ok(FieldValue::Curve(self.curve(n, path)?)),
            FieldType::CurveVec2 => Ok(FieldValue::CurveVec2(self.curve_vec2(n, path)?)),
            FieldType::CurveVec3 => Ok(FieldValue::CurveVec3(self.curve_vec3(n, path)?)),
            FieldType::Gradient => Ok(FieldValue::Gradient(self.gradient(n, path)?)),
            FieldType::Param(t) => Ok(FieldValue::Param(self.mat_value(t, n, path)?)),
            FieldType::Struct { members, .. } => {
                let fields =
                    self.fields(n, path, &members.iter().map(|m| m.name).collect::<Vec<_>>())?;
                let mut out = Vec::new();
                for (k, v) in fields {
                    let m = members
                        .iter()
                        .find(|m| m.name == k.name)
                        .expect("checked by `fields`");
                    let mp = format!("{path}.{}", k.name);
                    out.push((k.name.clone(), self.mat_value(&m.ty, v, &mp)?));
                }
                Ok(FieldValue::Struct(out))
            }
        }
    }

    /// The value of a scalar, vector, color or bool (`ty`) a `.vfx.ron` writes.
    fn mat_value(
        &mut self,
        ty: &MatType,
        n: &Node,
        path: &str,
    ) -> R<prism_material::fields::MatValue> {
        use prism_material::fields::MatValue as V;
        Ok(match ty {
            MatType::F32 => V::F32(self.f32(n, path)?),
            MatType::U32 => V::U32(self.u32(n, path)?),
            MatType::I32 => match n.kind {
                Kind::Num(v, true) => V::I32(v as i32),
                _ => {
                    return Err(self.err(
                        n,
                        path,
                        format!("expected a whole number, found {}", n.describe()),
                    ));
                }
            },
            MatType::Bool => V::Bool(self.bool(n, path)?),
            MatType::Vec2 => {
                let v = self.floats(n, 2, path)?;
                V::Vec2(Vec2::new(v[0], v[1]))
            }
            MatType::Vec3 => V::Vec3(self.vec3(n, path)?),
            MatType::Vec4 => {
                let v = self.floats(n, 4, path)?;
                V::Vec4(Vec4::from_slice(&v))
            }
            MatType::Color => V::Color(self.color(n, path)?),
            MatType::Mat4 => {
                let v = self.floats(n, 16, path)?;
                V::Mat4(Mat4::from_cols_slice(&v))
            }
            MatType::Texture { .. } => {
                // A module's `#[texture]`: the path of an image, loaded through the loader's
                // context (editing the image reloads the effect).
                let p = self.string(n, path)?.to_string();
                if self.ctx.is_none() {
                    return Err(self.err(
                        n,
                        path,
                        "a texture can only be read while the file loads",
                    ));
                }
                V::Texture(Some(
                    self.ctx().load::<Image>(AssetPath::from(p).into_owned()),
                ))
            }
            other => {
                return Err(self.err(
                    n,
                    path,
                    format!(
                        "a field of type {} cannot be set from a `.vfx.ron` yet",
                        other.describe()
                    ),
                ));
            }
        })
    }

    /// `(bounce, friction, thickness, floor, kill, stick, event_speed, radius)`: the fields that
    /// are there change `c`.
    fn collision_response(&self, v: &Node, p: &str, c: &mut ParticleCollision) -> R<()> {
        let f = self.fields(
            v,
            p,
            &[
                "bounce",
                "friction",
                "thickness",
                "floor",
                "kill",
                "stick",
                "event_speed",
                "radius",
            ],
        )?;
        for (k, x) in f {
            let kp = format!("{p}.{}", k.name);
            match k.name.as_str() {
                "bounce" => c.bounce = self.f32(x, &kp)?,
                "friction" => c.friction = self.f32(x, &kp)?,
                "thickness" => c.thickness = self.f32(x, &kp)?,
                "kill" => c.kill = self.bool(x, &kp)?,
                "stick" => c.stick = self.bool(x, &kp)?,
                "event_speed" => c.event_speed = self.f32(x, &kp)?,
                "radius" => c.radius = self.f32(x, &kp)?,
                _ => {
                    c.floor = match &x.kind {
                        Kind::Ident(i) if i == "None" => None,
                        Kind::Named(s, body) if s == "Some" => match &body.kind {
                            Kind::Tuple(t) if t.len() == 1 => Some(self.f32(&t[0], &kp)?),
                            _ => return Err(self.err(x, &kp, "expected `Some(height)`")),
                        },
                        Kind::Num(v, _) => Some(*v as f32),
                        _ => {
                            return Err(self.err(
                                x,
                                &kp,
                                "expected `None`, `Some(height)` or a number",
                            ));
                        }
                    };
                }
            }
        }
        Ok(())
    }

    fn spawn(&self, n: &Node, path: &str) -> R<Spawn> {
        let (name, body) = match &n.kind {
            Kind::Named(name, body) => (name.as_str(), body.as_ref()),
            _ => {
                return Err(self.err(n, path, format!("expected `Burst(..)`, `Bursts(..)`, `Rate(..)`, `PerMeter(..)`, `OnDeathOf(..)` or `OnCollisionOf(..)`, found {}", n.describe())));
            }
        };
        fn opt<'n>(body: &'n Node, k: &str) -> Option<&'n Node> {
            body.field(k)
        }
        match name {
            "Burst" => {
                let f = self.fields(body, path, &["at", "count"])?;
                let _ = f;
                let at = opt(body, "at").map_or(Ok(0.0), |v| self.f32(v, &format!("{path}.at")))?;
                let count =
                    opt(body, "count").ok_or_else(|| self.err(n, path, "`Burst` needs `count`"))?;
                Ok(Spawn::burst_at(
                    at,
                    self.u32(count, &format!("{path}.count"))?,
                ))
            }
            "Bursts" => {
                let Kind::Tuple(t) = &body.kind else {
                    return Err(self.err(n, path, "expected `Bursts([(time, count), ..])`"));
                };
                let [list] = t.as_slice() else {
                    return Err(self.err(n, path, "expected `Bursts([(time, count), ..])`"));
                };
                let Kind::List(items) = &list.kind else {
                    return Err(self.err(list, path, "expected a list `[(time, count), ..]`"));
                };
                let mut v = Vec::new();
                for it in items {
                    let Kind::Tuple(p) = &it.kind else {
                        return Err(self.err(it, path, "expected `(time, count)`"));
                    };
                    let [t0, c] = p.as_slice() else {
                        return Err(self.err(it, path, "expected `(time, count)`"));
                    };
                    v.push((self.f32(t0, path)?, self.u32(c, path)?));
                }
                Ok(Spawn::bursts(v))
            }
            "Rate" | "PerMeter" => {
                let key = if name == "Rate" {
                    "per_second"
                } else {
                    "per_meter"
                };
                self.fields(body, path, &[key, "at", "until"])?;
                let r = opt(body, key)
                    .ok_or_else(|| self.err(n, path, format!("`{name}` needs `{key}`")))?;
                let r = self.f32(r, &format!("{path}.{key}"))?;
                let mut s = if name == "Rate" {
                    Spawn::rate(r)
                } else {
                    Spawn::per_meter(r)
                };
                let at = opt(body, "at");
                let until = opt(body, "until");
                match (at, until) {
                    (None, None) => {}
                    (a, Some(u)) => {
                        let a = a.map_or(Ok(0.0), |v| self.f32(v, &format!("{path}.at")))?;
                        s = s.window(a, self.f32(u, &format!("{path}.until"))?);
                    }
                    (Some(a), None) => {
                        return Err(self.err(a, &format!("{path}.at"), "`at` needs `until` too (a window is `at` to `until`); leave both out to run for as long as the effect does"));
                    }
                }
                Ok(s)
            }
            "OnCollisionOf" => {
                self.fields(body, path, &["parent", "count"])?;
                let parent = opt(body, "parent").ok_or_else(|| {
                    self.err(n, path, "`OnCollisionOf` needs `parent: \"emitter\"`")
                })?;
                let count = opt(body, "count")
                    .ok_or_else(|| self.err(n, path, "`OnCollisionOf` needs `count`"))?;
                Ok(Spawn::on_collision_of(
                    self.string(parent, &format!("{path}.parent"))?,
                    self.u32(count, &format!("{path}.count"))?,
                ))
            }
            "OnDeathOf" => {
                self.fields(body, path, &["parent", "count"])?;
                let parent = opt(body, "parent")
                    .ok_or_else(|| self.err(n, path, "`OnDeathOf` needs `parent: \"emitter\"`"))?;
                let count = opt(body, "count")
                    .ok_or_else(|| self.err(n, path, "`OnDeathOf` needs `count`"))?;
                Ok(Spawn::on_death_of(
                    self.string(parent, &format!("{path}.parent"))?,
                    self.u32(count, &format!("{path}.count"))?,
                ))
            }
            other => Err(self.err(
                n,
                path,
                format!(
                    "unknown spawner `{other}(..)`{}",
                    did_you_mean(
                        other,
                        [
                            "Burst",
                            "Bursts",
                            "Rate",
                            "PerMeter",
                            "OnDeathOf",
                            "OnCollisionOf"
                        ]
                    )
                ),
            )),
        }
    }

    fn mesh(&mut self, n: &Node, path: &str, label: &str) -> R<Handle<Mesh>> {
        match &n.kind {
            Kind::Str(p) => {
                let from = AssetPath::parse(&self.sources[n.file].path).into_owned();
                Ok(self.ctx().load::<Mesh>(chain::resolve_path(&from, p)))
            }
            Kind::Named(name, body) => {
                let mesh = match (name.as_str(), &body.kind) {
                    ("Cuboid", Kind::Tuple(_)) => {
                        let v = self.floats(body, 3, path)?;
                        Cuboid::new(v[0], v[1], v[2]).mesh().build()
                    }
                    ("Sphere", Kind::Tuple(t)) if t.len() == 1 => {
                        let r = self.f32(&t[0], path)?;
                        Sphere::new(r).mesh().build()
                    }
                    _ => {
                        return Err(self.err(n, path, "expected a path `\"models/a.glb#Mesh0/Primitive0\"`, `Cuboid(x, y, z)` or `Sphere(radius)`"));
                    }
                };
                Ok(self.ctx().add_labeled_asset(label.to_string(), mesh))
            }
            _ => Err(self.err(
                n,
                path,
                format!(
                    "expected a mesh (a path, `Cuboid(..)` or `Sphere(..)`), found {}",
                    n.describe()
                ),
            )),
        }
    }

    fn render(&mut self, n: &Node, path: &str) -> R<prism_particles::ParticleRender> {
        let Kind::Named(kind, body) = &n.kind else {
            return Err(self.err(n, path, format!("expected `Billboard(..)`, `Stretched(..)`, `Oriented(..)`, `Mesh(..)` or `Ribbon(..)`, found {}", n.describe())));
        };
        let shape = match kind.as_str() {
            "Billboard" => ParticleShape::Billboard,
            "Stretched" => ParticleShape::Stretched,
            "Oriented" => ParticleShape::Oriented,
            "Mesh" => ParticleShape::Mesh,
            "Ribbon" => ParticleShape::Ribbon,
            other => {
                return Err(self.err(
                    n,
                    path,
                    format!(
                        "unknown renderer `{other}(..)`{}",
                        did_you_mean(
                            other,
                            ["Billboard", "Stretched", "Oriented", "Mesh", "Ribbon"]
                        )
                    ),
                ));
            }
        };
        let mut allowed = vec!["material"];
        match shape {
            ParticleShape::Stretched => {
                allowed.extend(["velocity_scale", "min_length", "max_length"])
            }
            ParticleShape::Mesh => allowed.extend(["mesh", "meshes"]),
            ParticleShape::Ribbon => allowed.push("flat"),
            _ => {}
        }
        self.fields(body, path, &allowed)?;
        let mut stretch = Stretch::default();
        if shape == ParticleShape::Stretched {
            for (k, v) in [
                ("velocity_scale", &mut stretch.velocity_scale),
                ("min_length", &mut stretch.min_length),
                ("max_length", &mut stretch.max_length),
            ] {
                if let Some(x) = body.field(k) {
                    *v = self.f32(x, &format!("{path}.{k}"))?;
                }
            }
        }
        let mut pieces: Vec<Handle<Mesh>> = Vec::new();
        let mesh = if shape == ParticleShape::Mesh {
            if let Some(list) = body.field("meshes") {
                // Several meshes in one draw: each particle picks one with its `mesh_index`.
                let Kind::List(items) = &list.kind else {
                    return Err(self.err(
                        list,
                        &format!("{path}.meshes"),
                        format!("expected a list of meshes, found {}", list.describe()),
                    ));
                };
                for (k, item) in items.iter().enumerate() {
                    let label = format!("mesh/{}_{k}", path.replace(['.', '[', ']'], "_"));
                    pieces.push(self.mesh(item, &format!("{path}.meshes[{k}]"), &label)?);
                }
                pieces.first().cloned()
            } else {
                let m = body.field("mesh").ok_or_else(|| {
                    self.err(
                        n,
                        path,
                        "`Mesh(..)` needs `mesh:` (a path, `Cuboid(..)` or `Sphere(..)`) or `meshes:` (a list of them)",
                    )
                })?;
                let label = format!("mesh/{}", path.replace(['.', '[', ']'], "_"));
                Some(self.mesh(m, &format!("{path}.mesh"), &label)?)
            }
        } else {
            None
        };
        let flat = shape == ParticleShape::Ribbon
            && match body.field("flat") {
                Some(v) => self.bool(v, &format!("{path}.flat"))?,
                None => false,
            };
        let mp = format!("{path}.material");
        let m = body
            .field("material")
            .ok_or_else(|| self.err(n, path, "a renderer needs `material:` (a `.mat.ron` path, an inline body or a material name)"))?;
        let Some(mc) = self.chains.get(&(m.file, m.span.start)) else {
            return Err(self.err(m, &mp, format!("expected a `.mat.ron` path, a material name or an inline `( type: .. )` body, found {}", m.describe())));
        };
        let chain_type = chain::chain_type(&mc.chain)
            .map_err(|e| mat_error(self.sources, m, &mp, &e, mc.inline_at))?;
        let Some(type_name) = chain_type else {
            return Err(self.err(
                m,
                &mp,
                "the material has no `type:` (the name of a registered particle material)",
            ));
        };
        let Some(entry) = self.materials.iter().find(|e| e.matches(&type_name)) else {
            let known: Vec<&str> = self.materials.iter().map(|e| e.name).collect();
            return Err(self.err(
                m,
                &mp,
                format!(
                    "no particle material is registered as `{type_name}`{}",
                    did_you_mean(&type_name, known.iter().copied())
                ),
            ));
        };
        let render = (entry.build)(
            &mc.chain,
            self.ctx
                .as_deref_mut()
                .expect("a Vfx reader that only parses values cannot load assets"),
            shape,
            stretch,
            mesh,
        )
        .map_err(|e| mat_error(self.sources, m, &mp, &e, mc.inline_at))?;
        // The renderer's identity for hot reload: what it was built from.
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.sources[n.file].text[n.span.clone()].hash(&mut h);
        for c in &mc.chain {
            c.src.hash(&mut h);
        }
        let render = if flat { render.flat() } else { render };
        let render = if pieces.len() > 1 {
            render.with_pieces(pieces)
        } else {
            render
        };
        Ok(render.with_key(h.finish()))
    }

    // ---- tracks --------------------------------------------------------------------------

    fn track(&mut self, n: &Node, path: &str) -> R<Track> {
        let Kind::Named(kind, body) = &n.kind else {
            return Err(self.err(n, path, format!("expected `Light(..)`, `MeshFlash(..)`, `Decal(..)`, `PostPulse(..)`, `CameraShake(..)` or `Event(..)`, found {}", n.describe())));
        };
        let common = ["at", "min_quality"];
        let allow = |extra: &[&'static str]| -> Vec<&'static str> {
            common
                .iter()
                .copied()
                .chain(extra.iter().copied())
                .collect()
        };
        let req = |k: &str, this: &Self| -> R<&Node> {
            body.field(k)
                .ok_or_else(|| this.err(n, path, format!("`{kind}` needs `{k}`")))
        };
        let mut track: Track = match kind.as_str() {
            "Light" => {
                self.fields(
                    body,
                    path,
                    &allow(&[
                        "intensity",
                        "intensity_scale",
                        "color",
                        "range",
                        "radius",
                        "spot_angle",
                        "offset",
                        "shadows",
                        "duration",
                    ]),
                )?;
                let mut t = LightTrack::new(
                    self.curve(req("intensity", self)?, &format!("{path}.intensity"))?,
                );
                if let Some(v) = body.field("intensity_scale") {
                    t.intensity_scale = self.scalar(v, &format!("{path}.intensity_scale"))?;
                }
                if let Some(v) = body.field("color") {
                    t.color = self.color_source(v, &format!("{path}.color"))?;
                }
                if let Some(v) = body.field("range") {
                    t.range = self.f32(v, &format!("{path}.range"))?;
                }
                if let Some(v) = body.field("radius") {
                    t.radius = self.f32(v, &format!("{path}.radius"))?;
                }
                if let Some(v) = body.field("spot_angle") {
                    t.spot_angle = Some(self.f32(v, &format!("{path}.spot_angle"))?);
                }
                if let Some(v) = body.field("offset") {
                    t.offset = self.vec3(v, &format!("{path}.offset"))?;
                }
                if let Some(v) = body.field("shadows") {
                    t.shadows = self.bool(v, &format!("{path}.shadows"))?;
                }
                if let Some(v) = body.field("duration") {
                    t.duration = Some(self.f32(v, &format!("{path}.duration"))?);
                }
                t.into()
            }
            "MeshFlash" => {
                self.fields(
                    body,
                    path,
                    &allow(&[
                        "mesh",
                        "color",
                        "scale",
                        "alpha",
                        "additive",
                        "offset",
                        "duration",
                        "material",
                        "material_params",
                    ]),
                )?;
                let m = req("mesh", self)?;
                let shape = match &m.kind {
                    Kind::Named(s, b) if s == "Sphere" => match &b.kind {
                        Kind::Tuple(t) if t.len() == 1 => {
                            FlashShape::Sphere(self.f32(&t[0], &format!("{path}.mesh"))?)
                        }
                        _ => {
                            return Err(self.err(
                                m,
                                &format!("{path}.mesh"),
                                "expected `Sphere(radius)`",
                            ));
                        }
                    },
                    Kind::Named(s, b) if s == "Cuboid" => {
                        FlashShape::Cuboid(self.vec3(b, &format!("{path}.mesh"))?)
                    }
                    Kind::Str(_) => FlashShape::Mesh(self.mesh(m, &format!("{path}.mesh"), "")?),
                    _ => {
                        return Err(self.err(
                            m,
                            &format!("{path}.mesh"),
                            "expected `Sphere(radius)`, `Cuboid(x, y, z)` or a mesh path",
                        ));
                    }
                };
                let scale = self.curve(req("scale", self)?, &format!("{path}.scale"))?;
                // With a `material:` the material says what it shows: `alpha` is not needed.
                let material = body.field("material");
                let alpha = match (body.field("alpha"), material) {
                    (Some(a), _) => self.curve(a, &format!("{path}.alpha"))?,
                    (None, Some(_)) => ParticleCurve::constant(1.0),
                    (None, None) => self.curve(req("alpha", self)?, &format!("{path}.alpha"))?,
                };
                let mut t = MeshFlashTrack::new(shape, scale, alpha);
                if let Some(m) = material {
                    t = t.surface(self.string(m, &format!("{path}.material"))?);
                    if let Some(ps) = body.field("material_params") {
                        let pp = format!("{path}.material_params");
                        let Kind::Map(entries) = &ps.kind else {
                            return Err(self.err(
                                ps,
                                &pp,
                                format!(
                                    "expected a map `{{ \"field\": curve or color, .. }}`, found {}",
                                    ps.describe()
                                ),
                            ));
                        };
                        for (k, v) in entries {
                            let name = self.string(k, &pp)?.to_string();
                            let vp = format!("{pp}.{name}");
                            let is_curve = matches!(
                                &v.kind,
                                Kind::Named(n, _)
                                    if ["Keys", "Smooth", "Step", "Hermite", "Constant", "Linear"].contains(&n.as_str())
                            );
                            let value = if is_curve {
                                FlashParam::Curve(self.curve(v, &vp)?)
                            } else {
                                FlashParam::Color(self.color_source(v, &vp)?)
                            };
                            if let Some(s) = &mut t.surface {
                                s.params.push((name, value));
                            }
                        }
                    }
                } else if body.field("material_params").is_some() {
                    return Err(self.err(
                        n,
                        path,
                        "`material_params` needs a `material:` to drive",
                    ));
                }
                if let Some(v) = body.field("color") {
                    t.color = self.color_source(v, &format!("{path}.color"))?;
                }
                if let Some(v) = body.field("additive") {
                    t.additive = self.bool(v, &format!("{path}.additive"))?;
                }
                if let Some(v) = body.field("offset") {
                    t.offset = self.vec3(v, &format!("{path}.offset"))?;
                }
                if let Some(v) = body.field("duration") {
                    t.duration = Some(self.f32(v, &format!("{path}.duration"))?);
                }
                t.into()
            }
            "Decal" => {
                self.fields(
                    body,
                    path,
                    &allow(&["size", "color", "texture", "hold", "fade", "offset"]),
                )?;
                let size = self.scalar(req("size", self)?, &format!("{path}.size"))?;
                let mut t = DecalTrack::new(size);
                if let Some(v) = body.field("color") {
                    t.color = self.color_source(v, &format!("{path}.color"))?;
                }
                if let Some(v) = body.field("texture") {
                    let p = self.string(v, &format!("{path}.texture"))?;
                    let from = AssetPath::parse(&self.sources[v.file].path).into_owned();
                    t.texture = Some(self.ctx().load::<Image>(chain::resolve_path(&from, p)));
                }
                if let Some(v) = body.field("hold") {
                    t.hold = self.f32(v, &format!("{path}.hold"))?;
                }
                if let Some(v) = body.field("fade") {
                    t.fade = self.f32(v, &format!("{path}.fade"))?;
                }
                if let Some(v) = body.field("offset") {
                    t.offset = self.vec3(v, &format!("{path}.offset"))?;
                }
                t.into()
            }
            "PostPulse" => {
                self.fields(body, path, &allow(&["effect", "weight", "duration"]))?;
                let mut t = PostPulseTrack::new(
                    self.curve(req("weight", self)?, &format!("{path}.weight"))?,
                );
                if let Some(v) = body.field("effect") {
                    t.effect = Some(self.string(v, &format!("{path}.effect"))?.to_string());
                }
                if let Some(v) = body.field("duration") {
                    t.duration = Some(self.f32(v, &format!("{path}.duration"))?);
                }
                t.into()
            }
            "CameraShake" => {
                self.fields(body, path, &allow(&["amplitude", "duration", "radius"]))?;
                let amp = self.scalar(req("amplitude", self)?, &format!("{path}.amplitude"))?;
                let dur = self.f32(req("duration", self)?, &format!("{path}.duration"))?;
                let mut t = CameraShakeTrack::new(amp, dur);
                if let Some(v) = body.field("radius") {
                    t.radius = Some(self.f32(v, &format!("{path}.radius"))?);
                }
                t.into()
            }
            "Event" => {
                self.fields(body, path, &allow(&["name"]))?;
                let name = self.string(req("name", self)?, &format!("{path}.name"))?;
                EventTrack::new(name).into()
            }
            other => {
                return Err(self.err(
                    n,
                    path,
                    format!(
                        "unknown track `{other}(..)`{}",
                        did_you_mean(
                            other,
                            [
                                "Light",
                                "MeshFlash",
                                "Decal",
                                "PostPulse",
                                "CameraShake",
                                "Event"
                            ]
                        )
                    ),
                ));
            }
        };
        if let Some(v) = body.field("at") {
            track.common_mut().at = self.f32(v, &format!("{path}.at"))?.max(0.0);
        }
        if let Some(v) = body.field("min_quality") {
            track.common_mut().min_quality = self.quality(v, &format!("{path}.min_quality"))?;
        }
        Ok(track)
    }
}
