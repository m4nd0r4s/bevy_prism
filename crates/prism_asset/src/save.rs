//! Material save-back (`docs/phase-4-design.md` §2.5).
//!
//! [`save_material`] writes to the `.mat.ron` the material came from **only** the fields whose
//! value differs from the parent's effective value (or from the type's `Default`, without a
//! parent), editing the text with [`MatDocEdit`]: comments, order and formatting are kept; a field
//! already present in the file is updated in place (it is not deleted, even if it equals the
//! inherited value) and is only rewritten if the value changed. Without edits, the file stays
//! byte-for-byte identical.
//!
//! [`save_material_as`] (decision P2): for a material created in code (no file), generates a new
//! `.mat.ron` with every field. The UI ("Save as") comes in wave 4.
//!
//! Writing goes through a [`MatStore`] (resource [`MatSaveStore`]); the default ([`FileStore`])
//! writes `<file>.tmp` and renames it, in the assets folder. The hash of the saved text is kept in
//! [`SavedHashes`], so hot reload (wave 2) ignores the `Modified` from our own save.

use std::any::TypeId;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::prelude::*;

use crate::chain::{self, ChainFile};
use crate::doc::MatDoc;
use crate::dynamic::{DynamicAsset, DynamicSurfaceMaterial, TextureDecl, build_dynamic_for};
use crate::error::MatError;
use crate::registry::SurfaceMaterialRegistry;
use crate::ron_doc::MatDocEdit;
use crate::value::{self, Lit, MatType, MatValue, Section};
use prism_material::MaterialKind;
use prism_material::material::Blend;

/// Where save-back reads and writes the `.mat.ron` files.
pub trait MatStore: Send + Sync + 'static {
    /// Text of `path`.
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String>;
    /// Writes `text` to `path` (atomically, if possible).
    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String>;
}

/// Files in a folder (the root of the `Default` asset source).
#[derive(Clone, Debug)]
pub struct FileStore {
    /// The assets folder.
    pub root: PathBuf,
}

impl FileStore {
    /// The app's `assets/` folder (the same base as Bevy's `FileAssetReader`).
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
        // `<file>.tmp` next to it (a `.pgraph` is written the same way as a `.mat.ron`).
        let mut tmp = file.clone().into_os_string();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &file).map_err(|e| e.to_string())
    }
}

/// The save-back [`MatStore`] (default: [`FileStore::default_assets`]).
#[derive(Resource, Clone)]
pub struct MatSaveStore(pub Arc<dyn MatStore>);

/// Hash of the last saved text per file (hot reload ignores the `Modified` that brings it back).
#[derive(Resource, Default, Debug)]
pub struct SavedHashes(pub HashMap<AssetPath<'static>, u64>);

/// Hash of a saved text.
pub fn text_hash(text: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// Result of a save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveReport {
    /// File written.
    pub path: AssetPath<'static>,
    /// Fields written (empty = nothing changed and the file was not touched).
    pub written: Vec<String>,
    /// The final text.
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

/// A field to save: name, section and value.
struct Field {
    name: String,
    section: Section,
    value: MatValue,
    /// The texture's declaration in a dynamic material (cube, 3D, array and storage textures are
    /// written around their path: `Cube("textures/sky.ktx2")`).
    texture: Option<TextureDecl>,
    /// The variants of an enum variant of a dynamic material: the file that declares it writes
    /// `Enum(Medium, (Low, Medium, High))`.
    variants: Option<&'static [(&'static str, u32)]>,
}

impl Field {
    fn new(name: String, section: Section, value: MatValue) -> Self {
        Self {
            name,
            section,
            value,
            texture: None,
            variants: None,
        }
    }

    /// `Enum(value, (variants..))` around `value`, if the field is an enum of a dynamic material.
    fn wrap_enum(&self, value: String) -> String {
        match self.variants {
            Some(vs) => format!(
                "Enum({value}, ({}))",
                vs.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
            ),
            None => value,
        }
    }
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
                "texture `{name}`: the image did not come from a file (no path); cannot save it"
            ))),
        },
        _ => Ok(None),
    }
}

fn write_value(server: &AssetServer, f: &Field, explicit_ints: bool) -> Result<String, MatError> {
    if let Some(d) = &f.texture
        && let Some(format) = d.storage
    {
        // A storage texture is written by a kernel: the file only declares it.
        let wrap = if d.dim == crate::dynamic::SurfaceTextureDim::D3 {
            "Storage3d"
        } else {
            "Storage"
        };
        return Ok(format!("{wrap}({format:?})"));
    }
    let p = texture_path(server, &f.value, &f.name)?;
    let text = value::write(&f.value, explicit_ints, p.as_deref());
    Ok(match f.texture.as_ref().and_then(TextureDecl::ron_wrap) {
        Some(w) => format!("{w}({text})"),
        None => text,
    })
}

/// Is the value written in the file the same as `f.value`? (textures by resolved path)
fn same_as_file(server: &AssetServer, file: &AssetPath<'_>, text: &str, f: &Field) -> bool {
    let Ok(lit) = Lit::parse(text) else {
        return false;
    };
    if let Some(d) = &f.texture {
        // A declaration is not a value: a storage texture in the file is the same.
        if d.storage.is_some() {
            return matches!(&lit, Lit::Call(n, _) if n.starts_with("Storage"));
        }
    }
    let lit = match (&lit, f.texture.as_ref().and_then(TextureDecl::ron_wrap)) {
        (Lit::Call(n, a), Some(w)) if n == w && a.len() == 1 => a[0].clone(),
        // The declaration of an enum: its value is the first argument.
        (Lit::Call(n, a), _) if n == "Enum" && f.variants.is_some() && a.len() == 2 => a[0].clone(),
        _ => lit,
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
        // A struct param: every member of the value is in the file and equal (a file that lists
        // fewer members is rewritten whole).
        MatValue::Struct(members) => {
            let Lit::Struct(entries) = &lit else {
                return false;
            };
            members.iter().all(|(k, v)| {
                entries
                    .iter()
                    .find(|(name, _)| name == k)
                    .is_some_and(|(_, l)| {
                        value::to_typed(l, &v.natural_type()).is_ok_and(|p| p == *v)
                    })
            })
        }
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
            let mut text = write_value(server, f, explicit_ints)?;
            // The file that declares an enum keeps its declaration around the new value.
            if let Some(t) = in_file
                && matches!(Lit::parse(t), Ok(Lit::Call(n, _)) if n == "Enum")
            {
                text = f.wrap_enum(text);
            }
            edit.set(f.section, &f.name, &text)?;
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
            MatError::Other("no material registered with add_surface_material_asset".into())
        })?;
    let entry = registry.by_id(id).cloned().ok_or_else(|| {
        MatError::Other(format!("{id:?}: type without add_surface_material_asset"))
    })?;
    let schema = (entry.schema)();
    let values = (entry.snapshot)(world, id)
        .ok_or_else(|| MatError::Other(format!("{id:?}: asset does not exist")))?;
    let fields = values
        .into_iter()
        .map(|(name, value)| {
            Field::new(
                name.to_string(),
                schema.field(name).map_or(Section::Params, |f| f.section),
                value,
            )
        })
        .collect();
    Ok((fields, entry))
}

/// Like [`typed_fields`], for any registered surface material (including those without
/// `add_surface_material_asset`, via `SurfaceMaterialTypes`): the "save as" of a code material
/// whose type has no `Default` (e.g. with `#[storage]`).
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
        .ok_or_else(|| MatError::Other(format!("{id:?}: material type not registered")))?;
    let schema = (t.schema)();
    let values = (t.snapshot)(world, id)
        .ok_or_else(|| MatError::Other(format!("{id:?}: asset does not exist")))?;
    let fields = values
        .into_iter()
        .map(|(name, value)| {
            Field::new(
                name.to_string(),
                schema.field(name).map_or(Section::Params, |f| f.section),
                value,
            )
        })
        .collect();
    Ok((fields, t.type_path))
}

/// The kind of dynamic material `id` is (`None` for a typed one or `StandardMaterial`).
fn dynamic_kind(id: UntypedAssetId) -> Option<MaterialKind> {
    if id.type_id() == TypeId::of::<DynamicSurfaceMaterial>() {
        return Some(MaterialKind::Mesh3d);
    }
    #[cfg(feature = "2d")]
    if id.type_id() == TypeId::of::<crate::DynamicSurfaceMaterial2d>() {
        return Some(MaterialKind::Mesh2d);
    }
    None
}

fn dynamic_fields_of<A: DynamicAsset>(
    world: &World,
    id: UntypedAssetId,
    declare: bool,
) -> Option<(Vec<Field>, DynamicSurfaceMaterial)> {
    let id = id.try_typed::<A>().ok()?;
    let m = world.resource::<Assets<A>>().get(id)?.material().clone();
    let def = m.def().clone();
    let fields = m
        .read()
        .into_iter()
        .filter_map(|(name, section, value)| {
            let mut f = Field::new(name, section, value);
            if section == Section::Variants
                && let Some(MatType::Enum(vs)) = def
                    .variants
                    .iter()
                    .find(|v| v.name == f.name)
                    .map(|v| &v.ty)
            {
                f.variants = Some(vs);
            }
            if section == Section::Textures {
                f.texture = def.textures.iter().find(|t| t.name == f.name).cloned();
                // A storage texture has no value to save; only "Save as" declares it.
                if !declare && f.texture.as_ref().is_some_and(|t| t.storage.is_some()) {
                    return None;
                }
            }
            Some(f)
        })
        .collect();
    Some((fields, m))
}

fn dynamic_fields(
    world: &World,
    id: UntypedAssetId,
    declare: bool,
) -> Option<(Vec<Field>, DynamicSurfaceMaterial)> {
    match dynamic_kind(id)? {
        MaterialKind::Mesh3d => dynamic_fields_of::<DynamicSurfaceMaterial>(world, id, declare),
        #[cfg(feature = "2d")]
        MaterialKind::Mesh2d => {
            dynamic_fields_of::<crate::DynamicSurfaceMaterial2d>(world, id, declare)
        }
        _ => None,
    }
}

/// The layout and defaults of the graph at `graph_path`, read through the store: what a
/// `.mat.ron` with `graph:` inherits (prism-c9z.35: save-back writes only what differs from
/// them, like it does against a `parent`).
#[cfg(feature = "graph")]
fn graph_seed(
    store: &dyn MatStore,
    graph_path: &AssetPath<'static>,
) -> Result<crate::dynamic::GraphSeed, MatError> {
    use prism_nodes::{Dependency, GraphStore};
    let file = crate::graph::path_key(graph_path);
    let io = |f: &str, message: String| MatError::Io {
        file: f.to_string(),
        message,
    };
    let text = store.read(graph_path).map_err(|m| io(&file, m))?;
    let mut graph = prism_nodes::parse(&text)
        .map_err(|e| MatError::Other(e.diagnostic(&file, &text).to_string()))?;
    // The shared light graph's properties join the layout: read what the graph names.
    let mut gs = GraphStore::new();
    let mut tried = std::collections::BTreeSet::new();
    loop {
        let missing: Vec<Dependency> = gs
            .missing(&graph)
            .into_iter()
            .filter(|d| !tried.contains(d))
            .collect();
        if missing.is_empty() {
            break;
        }
        for dep in missing {
            tried.insert(dep.clone());
            if let Dependency::Graph(p) = &dep
                && let Ok(t) = store.read(&AssetPath::from(p.clone()))
                && let Ok(g) = prism_nodes::parse(&t)
            {
                gs.insert(p, g);
            }
        }
    }
    graph.properties = prism_nodes::layout_properties(&graph, &gs, &file)
        .map_err(|d| MatError::Other(d.message.clone()))?;
    crate::dynamic::GraphSeed::from_graph(&graph, &file)
}

/// What a `graph:` chain inherits: the graph's own material, under the parents of the chain.
#[cfg(feature = "graph")]
fn graph_parent(
    server: &AssetServer,
    store: &dyn MatStore,
    chain: &[ChainFile],
    graph_path: &AssetPath<'static>,
) -> Result<DynamicSurfaceMaterial, MatError> {
    let seed = graph_seed(store, graph_path)?;
    let own;
    let parents: &[ChainFile] = if chain.len() > 1 {
        &chain[1..]
    } else {
        own = [ChainFile {
            path: graph_path.clone(),
            src: format!("( graph: {:?} )", seed.path),
        }];
        &own
    };
    crate::dynamic::build_dynamic_with_graph(parents, &mut |p| server.load(p), &seed)
}

/// Writes material `id` to the `.mat.ron` it came from (see the [module](self)).
pub fn save_material(world: &mut World, id: UntypedAssetId) -> Result<SaveReport, MatError> {
    let (store, path, text, new, written) = plan_save(world, id)?;
    finish(world, store.as_ref(), path, Some(&text), new, written)
}

/// The fields [`save_material`] would write now (empty = the in-memory value is the file's),
/// without writing anything. It is the save's comparison: the inspector uses it to clear the
/// "unsaved" mark when the file is reloaded (prism-0cz.28).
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

/// Reads the file of `id` and computes the new text and the written fields.
fn plan_save(world: &mut World, id: UntypedAssetId) -> Result<SavePlan, MatError> {
    let store = store(world);
    let server = world.resource::<AssetServer>().clone();
    let Some(path) = server.get_path(id).map(|p| p.into_owned()) else {
        return Err(MatError::Other(format!(
            "{id:?}: material created in code (no file); use save_material_as"
        )));
    };
    // A graph is edited as a graph (the Nodes tab, G5/G6): save-back writes values into a
    // `.mat.ron`, and the text of a `.pgraph` is not one.
    if path.path().extension().is_some_and(|e| e == "pgraph") {
        return Err(MatError::Other(format!(
            "{path}: a material loaded from a shader graph is saved by editing the graph (its \
             defaults live in the `.pgraph`); `save_material_as` writes a `.mat.ron` with its values"
        )));
    }
    let read = |p: &AssetPath<'static>| store.read(p);
    let text = read(&path).map_err(|message| MatError::Io {
        file: path.to_string(),
        message,
    })?;
    let chain = chain::read_chain_with(path.clone(), text.clone(), read)?;
    let (new, written) = if let Some(kind) = dynamic_kind(id) {
        let (fields, _) = dynamic_fields(world, id, false)
            .ok_or_else(|| MatError::Other(format!("{id:?}: asset does not exist")))?;
        // A `graph:` chain inherits the graph's defaults; any other, its parent.
        #[cfg(feature = "graph")]
        let parent = match crate::graph::chain_graph(&chain)? {
            Some(g) => Some(graph_parent(&server, store.as_ref(), &chain, &g)?),
            None => parent_dynamic(&server, &chain, kind)?,
        };
        #[cfg(not(feature = "graph"))]
        let parent = parent_dynamic(&server, &chain, kind)?;
        // Without a parent, the only field that can be missing from the file is `blend` (default
        // `Opaque`).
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
    kind: MaterialKind,
) -> Result<Option<DynamicSurfaceMaterial>, MatError> {
    if chain.len() < 2 {
        return Ok(None);
    }
    // A parent may declare only values (no `shader`): without a full definition, nothing is
    // inherited.
    Ok(build_dynamic_for(&chain[1..], &mut |p| server.load(p), kind).ok())
}

/// Writes material `id` to a **new** `.mat.ron` at `path`, with every field (decision P2: the
/// "Save as" of a material created in code).
pub fn save_material_as<'a>(
    world: &mut World,
    id: UntypedAssetId,
    path: impl Into<AssetPath<'a>>,
) -> Result<SaveReport, MatError> {
    let path = path.into().into_owned();
    let store = store(world);
    let server = world.resource::<AssetServer>().clone();
    let (head, fields, explicit) = if let Some(kind) = dynamic_kind(id) {
        let (mut fields, m) = dynamic_fields(world, id, true)
            .ok_or_else(|| MatError::Other(format!("{id:?}: asset does not exist")))?;
        let d = m.def();
        // A material that came from a shader graph is saved as an instance of it (prism-c9z.35):
        // `graph:` and only what differs from the graph's defaults.
        #[cfg(feature = "graph")]
        if d.shader.ends_with(".pgraph")
            && let Ok(base) = graph_parent(
                &server,
                store.as_ref(),
                &[],
                &AssetPath::from(d.shader.clone()),
            )
        {
            fields.retain(|f| match f.section {
                Section::Textures => matches!(f.value, MatValue::Texture(Some(_))),
                Section::Root => matches!(&f.value, MatValue::Blend(b) if *b != base.blend()),
                _ => !base.get(&f.name).is_some_and(|b| texture_eq(&b, &f.value)),
            });
            for f in &mut fields {
                f.variants = None;
                f.texture = None;
            }
            let mut text = format!("(\n    graph: {:?},\n", d.shader);
            for (section, key) in [
                (Section::Params, "params"),
                (Section::Textures, "textures"),
                (Section::Variants, "variants"),
                (Section::Instances, "instances"),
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
                        write_value(&server, f, true)?
                    ));
                }
                text.push_str("    ),\n");
            }
            for f in fields.iter().filter(|f| f.section == Section::Root) {
                text.push_str(&format!(
                    "    {}: {},\n",
                    f.name,
                    write_value(&server, f, true)?
                ));
            }
            text.push_str(")\n");
            MatDoc::parse(&text).map_err(|e| MatError::doc(&path.to_string(), e))?;
            let written = fields.iter().map(|f| f.name.clone()).collect();
            return finish(world, store.as_ref(), path, None, text, written);
        }
        let _ = &mut fields;
        let mut head = format!("    shader: {:?},\n", d.shader);
        let default_name = std::path::Path::new(&d.shader)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if d.name != default_name {
            head.push_str(&format!("    name: {:?},\n", d.name));
        }
        if kind.is_2d() {
            if d.info.sort_bias != 0.0 {
                head.push_str(&format!("    depth_bias: {:?},\n", d.info.sort_bias));
            }
        } else {
            head.push_str(&format!(
                "    model: {:?}, cull: {:?},\n",
                d.info.model, d.info.cull
            ));
            head.push_str(&d.info_flags_ron());
            head.push_str(&d.globals_ron());
        }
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
        (Section::Instances, "instances"),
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
                f.wrap_enum(write_value(&server, f, explicit)?)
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
