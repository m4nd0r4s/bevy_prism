//! Inheritance (`parent`) and applying a `.mat.ron` chain to a typed material
//! (`docs/phase-4-design.md` §2.3).
//!
//! The loader reads each parent with `LoadContext::read_asset_bytes` (it becomes a
//! `loader_dependency`, B6: editing the parent with the watcher enabled reloads the children). A
//! repeated path is [`MatError::Cycle`] with the whole chain in the text; more than [`MAX_DEPTH`]
//! files is [`MatError::TooDeep`]. Values are applied from the oldest ancestor down to the
//! requested file, on top of the type's `Default`.

use bevy::asset::{AssetPath, LoadContext};
use bevy::prelude::*;

use crate::doc::{MAX_DEPTH, MatDoc};
use crate::error::MatError;
use crate::value::{self, MatFields, MatType, MatValue, Section};

/// A file in the chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainFile {
    /// Asset path.
    pub path: AssetPath<'static>,
    /// Text.
    pub src: String,
}

/// Resolves the path `p` written in `base`: `./x`/`../x` relative to the directory of `base`; the
/// rest from the root of the asset source (like `asset_server.load`).
pub fn resolve_path(base: &AssetPath<'_>, p: &str) -> AssetPath<'static> {
    if p.starts_with("./") || p.starts_with("../") {
        let dir = base.parent().unwrap_or_else(|| base.clone_owned());
        dir.resolve_str(p)
            .map(|x| x.into_owned())
            .unwrap_or_else(|_| AssetPath::parse(p).into_owned())
    } else {
        AssetPath::parse(p).into_owned()
    }
}

/// The `parent` declared in `src` (already resolved).
pub fn parent_of(path: &AssetPath<'_>, src: &str) -> Result<Option<AssetPath<'static>>, MatError> {
    let file = path.to_string();
    let doc = MatDoc::parse(src).map_err(|e| MatError::doc(&file, e))?;
    Ok(doc
        .string("parent")
        .map_err(|e| MatError::doc(&file, e))?
        .map(|p| resolve_path(path, &p)))
}

fn describe(chain: &[ChainFile], extra: &AssetPath<'_>) -> String {
    chain
        .iter()
        .map(|c| c.path.to_string())
        .chain(std::iter::once(extra.to_string()))
        .collect::<Vec<_>>()
        .join(" → ")
}

/// Checks the next parent against the current chain (cycle and depth).
fn check_next(chain: &[ChainFile], next: &AssetPath<'_>) -> Result<(), MatError> {
    if chain
        .iter()
        .any(|c| c.path.path() == next.path() && c.path.source() == next.source())
    {
        return Err(MatError::Cycle {
            chain: describe(chain, next),
        });
    }
    if chain.len() >= MAX_DEPTH {
        return Err(MatError::TooDeep {
            chain: describe(chain, next),
        });
    }
    Ok(())
}

/// Chain of `path` (the file first, then the parents), reading the parents via the `LoadContext`.
pub async fn read_chain(
    ctx: &mut LoadContext<'_>,
    path: AssetPath<'static>,
    src: String,
) -> Result<Vec<ChainFile>, MatError> {
    let mut chain = vec![ChainFile { path, src }];
    loop {
        let last = chain.last().expect("not empty");
        let Some(next) = parent_of(&last.path, &last.src)? else {
            return Ok(chain);
        };
        check_next(&chain, &next)?;
        let bytes = ctx
            .read_asset_bytes(next.clone())
            .await
            .map_err(|e| MatError::Io {
                file: next.to_string(),
                message: format!("parent of {}: {e}", last.path),
            })?;
        let src = String::from_utf8(bytes).map_err(|e| MatError::Io {
            file: next.to_string(),
            message: e.to_string(),
        })?;
        chain.push(ChainFile { path: next, src });
    }
}

/// Like [`read_chain`], with a synchronous read function (save-back, tests).
pub fn read_chain_with(
    path: AssetPath<'static>,
    src: String,
    mut read: impl FnMut(&AssetPath<'static>) -> Result<String, String>,
) -> Result<Vec<ChainFile>, MatError> {
    let mut chain = vec![ChainFile { path, src }];
    loop {
        let last = chain.last().expect("not empty");
        let Some(next) = parent_of(&last.path, &last.src)? else {
            return Ok(chain);
        };
        check_next(&chain, &next)?;
        let src = read(&next).map_err(|message| MatError::Io {
            file: next.to_string(),
            message,
        })?;
        chain.push(ChainFile { path: next, src });
    }
}

/// The chain's `type`: the one from the first file that declares it (child first). Different types
/// in the same chain are an error (§2.3).
pub fn chain_type(chain: &[ChainFile]) -> Result<Option<String>, MatError> {
    let mut found: Option<(String, String)> = None;
    for c in chain {
        let file = c.path.to_string();
        let doc = MatDoc::parse(&c.src).map_err(|e| MatError::doc(&file, e))?;
        if let Some(t) = doc.string("type").map_err(|e| MatError::doc(&file, e))? {
            match &found {
                None => found = Some((t, file)),
                Some((first, first_file)) if *first != t => {
                    let e = doc.get("type").expect("read above");
                    return Err(MatError::doc(
                        &file,
                        doc.error_at(
                            e.span.start,
                            format!("`type: \"{t}\"` differs from `\"{first}\"` in {first_file}"),
                        ),
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(found.map(|(t, _)| t))
}

/// `true` if `name` (the file's `type:`) names `M`: the Rust path (`TypePath`) or the material name
/// (`#[material(name)]`) — Phase 4 decision P1.
pub fn type_matches(name: &str, type_path: &str, material_name: &str) -> bool {
    name == type_path || name == material_name
}

/// Applies a file (`src`, from `path`) to `m`. `load_image` resolves texture paths into handles
/// (in the loader, `LoadContext::load`).
pub fn apply_file<M: MatFields>(
    m: &mut M,
    path: &AssetPath<'_>,
    src: &str,
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
) -> Result<(), MatError> {
    let file = path.to_string();
    let doc = MatDoc::parse(src).map_err(|e| MatError::doc(&file, e))?;
    let schema = M::mat_schema();
    let at = |off: usize, msg: String| MatError::doc(&file, doc.error_at(off, msg));
    for key in [
        "shader",
        "graph",
        "model",
        "cull",
        "name",
        "reads_scene_color",
        "prepass",
        "shadows",
        "oit",
        "depth_bias",
        "double_sided",
        "fog",
        "depth_write",
        "depth_test",
        "render_method",
        "sort_bias",
        "features",
        "globals",
        "instances",
    ] {
        if let Some(e) = doc.get(key) {
            return Err(at(
                e.key_span.start,
                format!(
                    "`{key}` is only valid in a dynamic material (`shader: \"..\"`); `{}` is a Rust type",
                    schema.type_path
                ),
            ));
        }
    }
    for (section, key) in [
        (Section::Params, "params"),
        (Section::Textures, "textures"),
        (Section::Variants, "variants"),
    ] {
        let Some(sec) = doc.section(key) else {
            continue;
        };
        for e in &sec.fields {
            let Some(f) = schema.field(e.key).filter(|f| f.section == section) else {
                let known: Vec<&str> = schema.section(section).map(|f| f.name).collect();
                let mut msg = format!("`{key}`: unknown field `{}`", e.key);
                if let Some(s) = prism_shader::did_you_mean(e.key, known.iter().copied()) {
                    msg.push_str(&format!(" (did you mean `{s}`?)"));
                }
                if let Some(other) = schema.field(e.key) {
                    msg.push_str(&format!(
                        "; `{}` exists, but in `{}`",
                        e.key,
                        other.section.key().unwrap_or("blend")
                    ));
                } else if !known.is_empty() {
                    msg.push_str(&format!("; fields: {}", known.join(", ")));
                }
                return Err(at(e.key_span.start, msg));
            };
            let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
            let value = if let MatType::Texture { optional } = f.ty {
                match value::texture_path(&lit).map_err(|v| at(e.span.start, v.0))? {
                    Some(p) => MatValue::Texture(Some(load_image(resolve_path(path, &p)))),
                    None if optional => MatValue::Texture(None),
                    None => {
                        return Err(at(
                            e.span.start,
                            format!("`{}` is not `Option`: it needs a path", e.key),
                        ));
                    }
                }
            } else {
                value::to_typed(&lit, &f.ty)
                    .map_err(|v| at(e.span.start, format!("`{}`: {}", e.key, v.0)))?
            };
            m.mat_set(e.key, &value)
                .map_err(|x| at(e.span.start, x.to_string()))?;
        }
    }
    if let Some(e) = doc.get("blend") {
        let Some(f) = schema.field("blend").filter(|f| f.section == Section::Root) else {
            return Err(at(
                e.key_span.start,
                format!(
                    "`blend` is only valid if `{}` has a `#[blend]` field (the type's blend comes \
                     from #[material(blend = ..)])",
                    schema.type_path
                ),
            ));
        };
        let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
        let v = value::to_typed(&lit, &f.ty).map_err(|v| at(e.span.start, v.0))?;
        m.mat_set("blend", &v)
            .map_err(|x| at(e.span.start, x.to_string()))?;
    }
    Ok(())
}

/// Applies the chain (child first) to `m`, from the oldest ancestor down to the file.
pub fn apply_chain<M: MatFields>(
    m: &mut M,
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
) -> Result<(), MatError> {
    for c in chain.iter().rev() {
        apply_file(m, &c.path, &c.src, load_image)?;
    }
    Ok(())
}
