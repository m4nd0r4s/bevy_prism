//! Loaders do `.mat.ron` (`docs/phase-4-design.md` §2.2).
//!
//! - [`MatLoader<M>`]: um por tipo de material, **sem extensão**. O `AssetServer` escolhe o
//!   loader primeiro pelo tipo pedido (B8), então `asset_server.load::<Rock>("x.mat.ron")` cai
//!   aqui. Lê a cadeia `parent` ([`crate::chain`]), parte de `M::default()` e aplica do ancestral
//!   mais antigo para o arquivo. Se `type` existir e não designar `M`, é erro.
//! - [`MatFileLoader`]: extensão `mat.ron`, sem construir material: [`MatFile`] (tipo declarado,
//!   cadeia e texto). Serve ao inspector, ao glTF e ao save-back.

use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use prism_material::SurfaceMaterial;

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

/// Loader tipado de `.mat.ron` para o material `M` (sem extensão; escolhido pelo tipo).
#[derive(TypePath)]
pub struct MatLoader<M: TypePath>(PhantomData<fn() -> M>, Option<LoadLog>);

impl<M: TypePath> Default for MatLoader<M> {
    fn default() -> Self {
        Self(PhantomData, None)
    }
}

impl<M: TypePath> MatLoader<M> {
    /// Loader que anota os textos carregados em `log` (hot reload: ignorar o próprio save).
    pub fn with_log(log: LoadLog) -> Self {
        Self(PhantomData, Some(log))
    }
}

/// Monta `M` a partir de uma cadeia já lida (filho primeiro), verificando o `type`.
pub fn build_typed<M>(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
) -> Result<M, MatError>
where
    M: SurfaceMaterial + MatFields + Default,
{
    if let Some(t) = chain::chain_type(chain)? {
        let schema = M::mat_schema();
        if !chain::type_matches(&t, M::type_path(), M::NAME) {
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
                "`type: \"{t}\"`, mas o asset foi pedido como `{}` (aceitos: \"{}\" ou \"{}\")",
                schema.type_path,
                M::type_path(),
                M::NAME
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
    M: SurfaceMaterial + MatFields + Default + TypePath,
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

/// Um `.mat.ron` sem construir o material (loader [`MatFileLoader`]).
#[derive(Asset, TypePath, Clone, Debug)]
pub struct MatFile {
    /// O `type` declarado na cadeia (ou `None`).
    pub type_name: Option<String>,
    /// O `shader` declarado na cadeia (material dinâmico).
    pub shader: Option<String>,
    /// A cadeia (o arquivo primeiro, depois os pais).
    pub chain: Vec<AssetPath<'static>>,
    /// O texto do arquivo.
    pub doc: Arc<str>,
}

/// Loader não tipado de `.mat.ron` (extensão `mat.ron`).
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
            if let Some(s) = d.string("shader").map_err(|e| MatError::doc(&f, e))? {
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
