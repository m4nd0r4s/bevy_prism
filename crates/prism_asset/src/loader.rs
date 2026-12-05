//! `.mat.ron` loaders (`docs/phase-4-design.md` §2.2).
//!
//! - [`MatLoader<M>`]: one per material type, **with no extension**. The `AssetServer` picks the
//!   loader by the requested type first (B8), so `asset_server.load::<Rock>("x.mat.ron")` lands
//!   here. Reads the `parent` chain ([`crate::chain`]), starts from `M::default()` and applies from
//!   the oldest ancestor down to the file. If `type` is present and does not name `M`, it is an
//!   error.
//! - [`MatFileLoader`]: extension `mat.ron`, without building a material: [`MatFile`] (declared
//!   type, chain and text). Used by the inspector, glTF and save-back.

use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;

use crate::chain::{self, ChainFile};
use crate::doc::MatDoc;
use crate::error::MatError;
use crate::hot::LoadLog;
use crate::value::MatFields;

async fn read_text(
    reader: &mut dyn Reader,
    ctx: &LoadContext<'_>,
) -> Result<(AssetPath<'static>, String), MatError> {
    let path = ctx.path().clone_owned();
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| MatError::Io {
            file: path.to_string(),
            message: e.to_string(),
        })?;
    let src = String::from_utf8(bytes).map_err(|e| MatError::Io {
        file: path.to_string(),
        message: e.to_string(),
    })?;
    Ok((path, src))
}

/// Typed `.mat.ron` loader for material `M` (no extension; picked by type). `M` is any
/// registered material type: a `SurfaceMaterial`, a `SurfaceMaterial2d` or a `SpriteSurface`.
#[derive(TypePath)]
pub struct MatLoader<M: TypePath>(PhantomData<fn() -> M>, Option<LoadLog>);

impl<M: TypePath> Default for MatLoader<M> {
    fn default() -> Self {
        Self(PhantomData, None)
    }
}

impl<M: TypePath> MatLoader<M> {
    /// Loader that records the loaded texts in `log` (hot reload: ignore our own save).
    pub fn with_log(log: LoadLog) -> Self {
        Self(PhantomData, Some(log))
    }
}

/// Builds `M` from an already-read chain (child first), checking the `type` (the Rust path or
/// the material's name).
pub fn build_typed<M>(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
) -> Result<M, MatError>
where
    M: MatFields + Default + TypePath,
{
    if let Some(t) = chain::chain_type(chain)? {
        let schema = M::mat_schema();
        if !chain::type_matches(&t, M::type_path(), schema.name) {
            let file = chain
                .iter()
                .find(|c| {
                    MatDoc::parse(&c.src)
                        .ok()
                        .and_then(|d| d.string("type").ok().flatten())
                        .is_some()
                })
                .map(|c| (c.path.to_string(), c.src.clone()));
            let msg = format!(
                "`type: \"{t}\"`, but the asset was requested as `{}` (accepted: \"{}\" or \"{}\")",
                schema.type_path,
                M::type_path(),
                schema.name
            );
            return Err(match file {
                Some((f, src)) => {
                    let d = MatDoc::parse(&src).map_err(|e| MatError::doc(&f, e))?;
                    let off = d.get("type").map_or(0, |e| e.span.start);
                    MatError::doc(&f, d.error_at(off, msg))
                }
                None => MatError::Other(msg),
            });
        }
    }
    let mut m = M::default();
    chain::apply_chain(&mut m, chain, load_image)?;
    Ok(m)
}

impl<M> AssetLoader for MatLoader<M>
where
    M: Asset + MatFields + Default + TypePath,
{
    type Asset = M;
    type Settings = ();
    type Error = MatError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<M, MatError> {
        let (path, src) = read_text(reader, ctx).await?;
        if let Some(log) = &self.1 {
            log.push(&path, &src);
        }
        let chain = chain::read_chain(ctx, path, src).await?;
        build_typed::<M>(&chain, &mut |p| ctx.load(p))
    }
}

/// A `.mat.ron` without building the material (loader [`MatFileLoader`]).
#[derive(Asset, TypePath, Clone, Debug)]
pub struct MatFile {
    /// The `type` declared in the chain (or `None`).
    pub type_name: Option<String>,
    /// The `shader` declared in the chain (dynamic material).
    pub shader: Option<String>,
    /// The chain (the file first, then the parents).
    pub chain: Vec<AssetPath<'static>>,
    /// The file's text.
    pub doc: Arc<str>,
}

/// Untyped `.mat.ron` loader (extension `mat.ron`).
#[derive(TypePath, Default)]
pub struct MatFileLoader;

impl AssetLoader for MatFileLoader {
    type Asset = MatFile;
    type Settings = ();
    type Error = MatError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<MatFile, MatError> {
        let (path, src) = read_text(reader, ctx).await?;
        let chain = chain::read_chain(ctx, path, src.clone()).await?;
        let type_name = chain::chain_type(&chain)?;
        let mut shader = None;
        for c in &chain {
            let f = c.path.to_string();
            let d = MatDoc::parse(&c.src).map_err(|e| MatError::doc(&f, e))?;
            // A graph is a shader source: `graph:` is the dynamic material's shader too.
            let declared = match d.string("shader").map_err(|e| MatError::doc(&f, e))? {
                Some(s) => Some(s),
                None => d.string("graph").map_err(|e| MatError::doc(&f, e))?,
            };
            if let Some(s) = declared {
                shader = Some(s);
                break;
            }
        }
        Ok(MatFile {
            type_name,
            shader,
            chain: chain.into_iter().map(|c| c.path).collect(),
            doc: src.into(),
        })
    }

    fn extensions(&self) -> &[&str] {
        &["mat.ron"]
    }
}
