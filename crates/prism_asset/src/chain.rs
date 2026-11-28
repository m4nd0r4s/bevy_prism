//! Herança (`parent`) e aplicação de uma cadeia de `.mat.ron` a um material tipado
//! (`docs/phase-4-design.md` §2.3).
//!
//! O loader lê cada pai com `LoadContext::read_asset_bytes` (vira `loader_dependency`, B6:
//! editar o pai com o watcher ligado recarrega os filhos). Um caminho repetido é
//! [`MatError::Cycle`] com a cadeia inteira no texto; mais de [`MAX_DEPTH`] arquivos é
//! [`MatError::TooDeep`]. Os valores são aplicados do ancestral mais antigo para o arquivo pedido,
//! por cima do `Default` do tipo.

use bevy::asset::{AssetPath, LoadContext};
use bevy::prelude::*;

use crate::doc::{MAX_DEPTH, MatDoc};
use crate::error::MatError;
use crate::value::{self, MatFields, MatType, MatValue, Section};

/// Um arquivo da cadeia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainFile {
    /// Caminho de asset.
    pub path: AssetPath<'static>,
    /// Texto.
    pub src: String,
}

/// Resolve o caminho `p` escrito em `base`: `./x`/`../x` relativos ao diretório de `base`; o resto
/// a partir da raiz da fonte de assets (como `asset_server.load`).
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

/// O `parent` declarado em `src` (já resolvido).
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

/// Verifica o próximo pai contra a cadeia atual (ciclo e profundidade).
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

/// Cadeia de `path` (o arquivo primeiro, depois os pais), lendo os pais pelo `LoadContext`.
pub async fn read_chain(
    ctx: &mut LoadContext<'_>,
    path: AssetPath<'static>,
    src: String,
) -> Result<Vec<ChainFile>, MatError> {
    let mut chain = vec![ChainFile { path, src }];
    loop {
        let last = chain.last().expect("não vazia");
        let Some(next) = parent_of(&last.path, &last.src)? else {
            return Ok(chain);
        };
        check_next(&chain, &next)?;
        let bytes = ctx
            .read_asset_bytes(next.clone())
            .await
            .map_err(|e| MatError::Io {
                file: next.to_string(),
                message: format!("pai de {}: {e}", last.path),
            })?;
        let src = String::from_utf8(bytes).map_err(|e| MatError::Io {
            file: next.to_string(),
            message: e.to_string(),
        })?;
        chain.push(ChainFile { path: next, src });
    }
}

/// Como [`read_chain`], com uma função de leitura síncrona (save-back, testes).
pub fn read_chain_with(
    path: AssetPath<'static>,
    src: String,
    mut read: impl FnMut(&AssetPath<'static>) -> Result<String, String>,
) -> Result<Vec<ChainFile>, MatError> {
    let mut chain = vec![ChainFile { path, src }];
    loop {
        let last = chain.last().expect("não vazia");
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

/// O `type` da cadeia: o do primeiro arquivo que o declara (filho primeiro). Tipos diferentes na
/// mesma cadeia são erro (§2.3).
pub fn chain_type(chain: &[ChainFile]) -> Result<Option<String>, MatError> {
    let mut found: Option<(String, String)> = None;
    for c in chain {
        let file = c.path.to_string();
        let doc = MatDoc::parse(&c.src).map_err(|e| MatError::doc(&file, e))?;
        if let Some(t) = doc.string("type").map_err(|e| MatError::doc(&file, e))? {
            match &found {
                None => found = Some((t, file)),
                Some((first, first_file)) if *first != t => {
                    let e = doc.get("type").expect("lido acima");
                    return Err(MatError::doc(
                        &file,
                        doc.error_at(
                            e.span.start,
                            format!("`type: \"{t}\"` difere de `\"{first}\"` em {first_file}"),
                        ),
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(found.map(|(t, _)| t))
}

/// `true` se `name` (o `type:` do arquivo) designa `M`: o caminho Rust (`TypePath`) ou o nome do
/// material (`#[material(name)]`) — decisão P1 da Fase 4.
pub fn type_matches(name: &str, type_path: &str, material_name: &str) -> bool {
    name == type_path || name == material_name
}

/// Aplica um arquivo (`src`, de `path`) a `m`. `load_image` resolve caminhos de textura em
/// handles (no loader, `LoadContext::load`).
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
    for key in ["shader", "model", "cull", "name"] {
        if let Some(e) = doc.get(key) {
            return Err(at(
                e.key_span.start,
                format!(
                    "`{key}` só vale num material dinâmico (`shader: \"..\"`); `{}` é um tipo Rust",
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
                let mut msg = format!("`{key}`: campo desconhecido `{}`", e.key);
                if let Some(s) = prism_shader::did_you_mean(e.key, known.iter().copied()) {
                    msg.push_str(&format!(" (você quis dizer `{s}`?)"));
                }
                if let Some(other) = schema.field(e.key) {
                    msg.push_str(&format!(
                        "; `{}` existe, mas em `{}`",
                        e.key,
                        other.section.key().unwrap_or("blend")
                    ));
                } else if !known.is_empty() {
                    msg.push_str(&format!("; campos: {}", known.join(", ")));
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
                            format!("`{}` não é `Option`: precisa de um caminho", e.key),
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
                    "`blend` só vale se `{}` tiver um campo `#[blend]` (o blend do tipo vem de \
                     #[material(blend = ..)])",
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

/// Aplica a cadeia (filho primeiro) a `m`, do ancestral mais antigo para o arquivo.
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
