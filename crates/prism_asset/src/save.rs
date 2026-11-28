//! Save-back de materiais (`docs/phase-4-design.md` §2.5).
//!
//! [`save_material`] grava no `.mat.ron` de onde o material veio **só** os campos cujo valor
//! difere do valor efetivo do pai (ou do `Default` do tipo, sem pai), editando o texto com
//! [`MatDocEdit`]: comentários, ordem e formatação ficam; um campo já presente no arquivo é
//! atualizado no lugar (não é apagado, mesmo se igualar o herdado) e só é reescrito se o valor
//! mudou. Sem edição, o arquivo fica byte a byte igual.
//!
//! [`save_material_as`] (decisão P2): para um material criado em código (sem arquivo), gera um
//! `.mat.ron` novo com todos os campos. A UI ("Salvar como") vem na leva 4.
//!
//! A escrita passa por um [`MatStore`] (recurso [`MatSaveStore`]); o padrão ([`FileStore`])
//! grava `<arquivo>.tmp` e renomeia, na pasta de assets. O hash do texto salvo fica em
//! [`SavedHashes`], para o hot reload (leva 2) ignorar o `Modified` do próprio save.

use std::any::TypeId;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;

use crate::chain::{self, ChainFile};
use crate::doc::MatDoc;
use crate::dynamic::{DynamicSurfaceMaterial, build_dynamic};
use crate::error::MatError;
use crate::registry::SurfaceMaterialRegistry;
use crate::ron_doc::MatDocEdit;
use crate::value::{self, Lit, MatType, MatValue, Section};
use prism_material::material::Blend;

/// Onde o save-back lê e grava os `.mat.ron`.
pub trait MatStore: Send + Sync + 'static {
    /// Texto de `path`.
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String>;
    /// Grava `text` em `path` (atomicamente, se der).
    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String>;
}

/// Arquivos numa pasta (a raiz da fonte de assets `Default`).
#[derive(Clone, Debug)]
pub struct FileStore {
    /// A pasta de assets.
    pub root: PathBuf,
}

impl FileStore {
    /// A pasta `assets/` do app (a mesma base do `FileAssetReader` do Bevy).
    pub fn default_assets() -> Self {
        Self {
            root: bevy::asset::io::file::FileAssetReader::get_base_path().join("assets"),
        }
    }

    fn file(&self, path: &AssetPath<'_>) -> PathBuf {
        self.root.join(path.path())
    }
}

impl MatStore for FileStore {
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String> {
        std::fs::read_to_string(self.file(path)).map_err(|e| e.to_string())
    }

    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String> {
        let file = self.file(path);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let tmp = file.with_extension("ron.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &file).map_err(|e| e.to_string())
    }
}

/// O [`MatStore`] do save-back (padrão: [`FileStore::default_assets`]).
#[derive(Resource, Clone)]
pub struct MatSaveStore(pub Arc<dyn MatStore>);

/// Hash do último texto salvo por arquivo (o hot reload ignora o `Modified` que o traz de volta).
#[derive(Resource, Default, Debug)]
pub struct SavedHashes(pub HashMap<AssetPath<'static>, u64>);

/// Hash de um texto salvo.
pub fn text_hash(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// Resultado de um save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveReport {
    /// Arquivo gravado.
    pub path: AssetPath<'static>,
    /// Campos escritos (vazio = nada mudou e o arquivo não foi tocado).
    pub written: Vec<String>,
    /// O texto final.
    pub text: String,
}

pub(crate) fn store(world: &mut World) -> Arc<dyn MatStore> {
    if let Some(s) = world.get_resource::<MatSaveStore>() {
        return s.0.clone();
    }
    let s: Arc<dyn MatStore> = Arc::new(FileStore::default_assets());
    world.insert_resource(MatSaveStore(s.clone()));
    s
}

/// Um campo a salvar: nome, seção, valor e o caminho de textura (se for textura).
struct Field {
    name: String,
    section: Section,
    value: MatValue,
}

fn texture_path(
    server: &AssetServer,
    v: &MatValue,
    name: &str,
) -> Result<Option<String>, MatError> {
    match v {
        MatValue::Texture(Some(h)) => match server.get_path(h.id()) {
            Some(p) => Ok(Some(p.to_string())),
            None => Err(MatError::Other(format!(
                "textura `{name}`: a imagem não veio de um arquivo (sem caminho); não dá para salvar"
            ))),
        },
        _ => Ok(None),
    }
}

fn write_value(server: &AssetServer, f: &Field, explicit_ints: bool) -> Result<String, MatError> {
    let p = texture_path(server, &f.value, &f.name)?;
    Ok(value::write(&f.value, explicit_ints, p.as_deref()))
}

/// O valor escrito no arquivo é o mesmo que `f.value`? (texturas pelo caminho resolvido)
fn same_as_file(server: &AssetServer, file: &AssetPath<'_>, text: &str, f: &Field) -> bool {
    let Ok(lit) = Lit::parse(text) else {
        return false;
    };
    match &f.value {
        MatValue::Texture(h) => match (value::texture_path(&lit), h) {
            (Ok(None), None) => true,
            (Ok(Some(p)), Some(h)) => {
                server.get_path(h.id()).map(|x| x.into_owned())
                    == Some(chain::resolve_path(file, &p))
            }
            _ => false,
        },
        v => {
            let ty = v.natural_type();
            let parsed = match &ty {
                MatType::Enum(_) => match &lit {
                    Lit::Ident(i) => Ok(MatValue::Enum(i.clone())),
                    _ => return false,
                },
                _ => value::to_typed(&lit, &ty),
            };
            parsed.is_ok_and(|p| p == *v)
        }
    }
}

fn texture_eq(a: &MatValue, b: &MatValue) -> bool {
    match (a, b) {
        (MatValue::Texture(x), MatValue::Texture(y)) => {
            x.as_ref().map(Handle::id) == y.as_ref().map(Handle::id)
        }
        _ => a == b,
    }
}

fn edit_file(
    server: &AssetServer,
    path: &AssetPath<'static>,
    text: &str,
    fields: &[Field],
    inherited: &dyn Fn(&str) -> Option<MatValue>,
    explicit_ints: bool,
) -> Result<(String, Vec<String>), MatError> {
    let doc = MatDoc::parse(text).map_err(|e| MatError::doc(&path.to_string(), e))?;
    let mut edit = MatDocEdit::parse(text)?;
    let mut written = Vec::new();
    for f in fields {
        let in_file = match f.section.key() {
            None => doc.get(&f.name).map(|e| e.value),
            Some(k) => doc
                .section(k)
                .and_then(|s| s.fields.iter().find(|e| e.key == f.name))
                .map(|e| e.value),
        };
        let write = match in_file {
            Some(t) => !same_as_file(server, path, t, f),
            None => !inherited(&f.name).is_some_and(|i| texture_eq(&i, &f.value)),
        };
        if write {
            edit.set(f.section, &f.name, &write_value(server, f, explicit_ints)?)?;
            written.push(f.name.clone());
        }
    }
    Ok((edit.text().to_string(), written))
}

fn finish(
    world: &mut World,
    store: &dyn MatStore,
    path: AssetPath<'static>,
    old: Option<&str>,
    text: String,
    written: Vec<String>,
) -> Result<SaveReport, MatError> {
    if old != Some(text.as_str()) {
        store.write(&path, &text).map_err(|message| MatError::Io {
            file: path.to_string(),
            message,
        })?;
        world
            .get_resource_or_init::<SavedHashes>()
            .0
            .insert(path.clone(), text_hash(&text));
    }
    Ok(SaveReport {
        path,
        written,
        text,
    })
}

fn typed_fields(
    world: &World,
    id: UntypedAssetId,
) -> Result<(Vec<Field>, crate::registry::RegistryEntry), MatError> {
    let registry = world
        .get_resource::<SurfaceMaterialRegistry>()
        .ok_or_else(|| {
            MatError::Other("nenhum material registrado com add_surface_material_asset".into())
        })?;
    let entry = registry
        .by_id(id)
        .cloned()
        .ok_or_else(|| MatError::Other(format!("{id:?}: tipo sem add_surface_material_asset")))?;
    let schema = (entry.schema)();
    let values = (entry.snapshot)(world, id)
        .ok_or_else(|| MatError::Other(format!("{id:?}: asset não existe")))?;
    let fields = values
        .into_iter()
        .map(|(name, value)| Field {
            name: name.to_string(),
            section: schema.field(name).map_or(Section::Params, |f| f.section),
            value,
        })
        .collect();
    Ok((fields, entry))
}

/// Como [`typed_fields`], para qualquer surface material registrado (também os sem
/// `add_surface_material_asset`, pelo `SurfaceMaterialTypes`): o "salvar como" de um material de
/// código cujo tipo não tem `Default` (ex.: com `#[storage]`).
fn typed_fields_any(
    world: &World,
    id: UntypedAssetId,
) -> Result<(Vec<Field>, &'static str), MatError> {
    if let Ok((fields, entry)) = typed_fields(world, id) {
        return Ok((fields, entry.type_path));
    }
    let t = world
        .get_resource::<prism_material::SurfaceMaterialTypes>()
        .and_then(|t| t.by_id(id).cloned())
        .ok_or_else(|| MatError::Other(format!("{id:?}: tipo de material não registrado")))?;
    let schema = (t.schema)();
    let values = (t.snapshot)(world, id)
        .ok_or_else(|| MatError::Other(format!("{id:?}: asset não existe")))?;
    let fields = values
        .into_iter()
        .map(|(name, value)| Field {
            name: name.to_string(),
            section: schema.field(name).map_or(Section::Params, |f| f.section),
            value,
        })
        .collect();
    Ok((fields, t.type_path))
}

fn dynamic_fields(
    world: &World,
    id: UntypedAssetId,
) -> Option<(Vec<Field>, DynamicSurfaceMaterial)> {
    let id = id.try_typed::<DynamicSurfaceMaterial>().ok()?;
    let m = world
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(id)?
        .clone();
    let fields = m
        .read()
        .into_iter()
        .map(|(name, section, value)| Field {
            name,
            section,
            value,
        })
        .collect();
    Some((fields, m))
}

/// Grava o material `id` no `.mat.ron` de onde ele veio (ver o [módulo](self)).
pub fn save_material(world: &mut World, id: UntypedAssetId) -> Result<SaveReport, MatError> {
    let (store, path, text, new, written) = plan_save(world, id)?;
    finish(world, store.as_ref(), path, Some(&text), new, written)
}

/// Os campos que [`save_material`] escreveria agora (vazio = o valor em memória é o do
/// arquivo), sem gravar nada. É a comparação do save: o inspector a usa para limpar o "não
/// salvo" quando o arquivo é recarregado (prism-0cz.28).
pub fn unsaved_fields(world: &mut World, id: UntypedAssetId) -> Result<Vec<String>, MatError> {
    plan_save(world, id).map(|(.., written)| written)
}

type SavePlan = (
    Arc<dyn MatStore>,
    AssetPath<'static>,
    String,
    String,
    Vec<String>,
);

/// Lê o arquivo de `id` e calcula o texto novo e os campos escritos.
fn plan_save(world: &mut World, id: UntypedAssetId) -> Result<SavePlan, MatError> {
    let store = store(world);
    let server = world.resource::<AssetServer>().clone();
    let Some(path) = server.get_path(id).map(|p| p.into_owned()) else {
        return Err(MatError::Other(format!(
            "{id:?}: material criado em código (sem arquivo); use save_material_as"
        )));
    };
    let read = |p: &AssetPath<'static>| store.read(p);
    let text = read(&path).map_err(|message| MatError::Io {
        file: path.to_string(),
        message,
    })?;
    let chain = chain::read_chain_with(path.clone(), text.clone(), read)?;
    let (new, written) = if id.type_id() == TypeId::of::<DynamicSurfaceMaterial>() {
        let (fields, _) = dynamic_fields(world, id)
            .ok_or_else(|| MatError::Other(format!("{id:?}: asset não existe")))?;
        let parent = parent_dynamic(&server, &chain)?;
        // Sem pai, o único campo que pode faltar no arquivo é o `blend` (padrão `Opaque`).
        let inherited = |n: &str| match &parent {
            Some(p) if n == "blend" => Some(MatValue::Blend(p.blend())),
            Some(p) => p.get(n),
            None => (n == "blend").then_some(MatValue::Blend(Blend::Opaque)),
        };
        edit_file(&server, &path, &text, &fields, &inherited, true)?
    } else {
        let (fields, entry) = typed_fields(world, id)?;
        let parent = parent_values(&server, &entry, &chain)?;
        let inherited = |n: &str| parent.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone());
        edit_file(&server, &path, &text, &fields, &inherited, false)?
    };
    Ok((store, path, text, new, written))
}

fn parent_values(
    server: &AssetServer,
    entry: &crate::registry::RegistryEntry,
    chain: &[ChainFile],
) -> Result<Vec<(&'static str, MatValue)>, MatError> {
    if chain.len() > 1 {
        (entry.effective)(server, &chain[1..])
    } else {
        Ok((entry.defaults)())
    }
}

fn parent_dynamic(
    server: &AssetServer,
    chain: &[ChainFile],
) -> Result<Option<DynamicSurfaceMaterial>, MatError> {
    if chain.len() < 2 {
        return Ok(None);
    }
    // Um pai pode declarar só valores (sem `shader`): sem definição completa, nada é herdado.
    Ok(build_dynamic(&chain[1..], &mut |p| server.load(p)).ok())
}

/// Grava o material `id` num `.mat.ron` **novo** em `path`, com todos os campos (decisão P2: o
/// "Salvar como" de um material criado em código).
pub fn save_material_as<'a>(
    world: &mut World,
    id: UntypedAssetId,
    path: impl Into<AssetPath<'a>>,
) -> Result<SaveReport, MatError> {
    let path = path.into().into_owned();
    let store = store(world);
    let server = world.resource::<AssetServer>().clone();
    let (head, fields, explicit) = if id.type_id() == TypeId::of::<DynamicSurfaceMaterial>() {
        let (fields, m) = dynamic_fields(world, id)
            .ok_or_else(|| MatError::Other(format!("{id:?}: asset não existe")))?;
        let d = m.def();
        let mut head = format!("    shader: {:?},\n", d.shader);
        let default_name = std::path::Path::new(&d.shader)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if d.name != default_name {
            head.push_str(&format!("    name: {:?},\n", d.name));
        }
        head.push_str(&format!(
            "    model: {:?}, cull: {:?},\n",
            d.info.model, d.info.cull
        ));
        (head, fields, true)
    } else {
        let (fields, type_path) = typed_fields_any(world, id)?;
        (format!("    type: {type_path:?},\n"), fields, false)
    };
    let mut text = format!("(\n{head}");
    for (section, key) in [
        (Section::Params, "params"),
        (Section::Textures, "textures"),
        (Section::Variants, "variants"),
    ] {
        let items: Vec<&Field> = fields.iter().filter(|f| f.section == section).collect();
        if items.is_empty() {
            continue;
        }
        text.push_str(&format!("    {key}: (\n"));
        for f in items {
            text.push_str(&format!(
                "        {}: {},\n",
                f.name,
                write_value(&server, f, explicit)?
            ));
        }
        text.push_str("    ),\n");
    }
    for f in fields.iter().filter(|f| f.section == Section::Root) {
        text.push_str(&format!(
            "    {}: {},\n",
            f.name,
            write_value(&server, f, explicit)?
        ));
    }
    text.push_str(")\n");
    MatDoc::parse(&text).map_err(|e| MatError::doc(&path.to_string(), e))?;
    let written = fields.iter().map(|f| f.name.clone()).collect();
    finish(world, store.as_ref(), path, None, text, written)
}
