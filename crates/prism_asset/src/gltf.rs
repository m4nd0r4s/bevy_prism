//! Remapeamento de materiais de glTF para materiais Prism (`docs/phase-4-design.md` §2.7,
//! prism-sjr.4).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_asset::gltf::{GltfRemap, GltfRemapAppExt, GltfTex, MaterialRef};
//! # use prism_material::prelude::*;
//! # #[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
//! # #[material(shader = "materials/rock.wesl")]
//! # struct Rock { #[param] tint: LinearRgba, #[texture] albedo: Option<Handle<Image>> }
//!
//! fn main() {
//!     App::new()
//!         .add_plugins(DefaultPlugins)
//!         .add_gltf_material_remap(
//!             GltfRemap::new()
//!                 .by_name(
//!                     "rock*",
//!                     MaterialRef::of::<Rock>("materials/rock.mat.ron")
//!                         .texture_from_gltf("albedo", GltfTex::BaseColor),
//!                 )
//!                 // extras: { "prism_material": "materials/x.mat.ron" }
//!                 .by_extras("prism_material", MaterialRef::path)
//!                 // regras em arquivo (recarregam com o hot reload)
//!                 .file("gltf_material_map.ron"),
//!         )
//!         .run();
//! }
//! ```
//!
//! ```ron
//! // gltf_material_map.ron
//! ( rules: [
//!     ( name: "rock*", material: "materials/rock.mat.ron", textures: ( albedo: BaseColor ) ),
//!     ( extras_key: "prism_material" ),
//! ] )
//! ```
//!
//! **Como funciona (B11, só API pública):** o `StandardMaterial` do glTF é criado pelo
//! `bevy_pbr` com o label `<material>/std`. Um sistema no `PostUpdate` acha as entidades com
//! `MeshMaterial3d<StandardMaterial>` desse label, aplica as regras na ordem (nome do material
//! com `*`, chave dos extras, arquivo) e carrega o material Prism (tipado pelo registro, ou
//! dinâmico se o `.mat.ron` tiver `shader:`). Com texturas tiradas do glTF, cria um material
//! derivado (o do arquivo + as texturas), um por `(material do glTF, regra)`, partilhado por todas
//! as entidades. A entidade continua com o `/std` (fallback visível) até o material Prism estar
//! carregado; então troca (no `Update` seguinte, antes de o Bevy marcar as especializações
//! sujas) e ganha [`GltfRemapped`]. Sem regra que case, fica o `/std`.
//!
//! Um `.file(..)` é um asset: com hot reload, mudar o arquivo desfaz os remapeamentos e reaplica
//! as regras a todas as entidades de glTF.

use std::any::TypeId;
use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, LoadContext, UntypedAssetId};
use bevy::gltf::{GltfMaterial, GltfMaterialExtras, GltfMaterialName};
use bevy::prelude::*;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::dynamic::{DynamicMaterial3d, DynamicSurfaceMaterial};
use crate::error::MatError;
use crate::loader::MatFile;
use crate::registry::{RegistryEntry, SurfaceMaterialRegistry};
use crate::value::MatValue;

/// Uma textura do `GltfMaterial`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
pub enum GltfTex {
    /// `base_color_texture`.
    BaseColor,
    /// `normal_map_texture`.
    Normal,
    /// `metallic_roughness_texture`.
    MetallicRoughness,
    /// `occlusion_texture`.
    Occlusion,
    /// `emissive_texture`.
    Emissive,
}

impl GltfTex {
    fn get(self, m: &GltfMaterial) -> Option<Handle<Image>> {
        match self {
            Self::BaseColor => m.base_color_texture.clone(),
            Self::Normal => m.normal_map_texture.clone(),
            Self::MetallicRoughness => m.metallic_roughness_texture.clone(),
            Self::Occlusion => m.occlusion_texture.clone(),
            Self::Emissive => m.emissive_texture.clone(),
        }
    }
}

/// O material Prism de uma regra: um `.mat.ron` (com o tipo, ou o tipo lido do `type:`/
/// `shader:` do arquivo) e as texturas a tirar do glTF.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MaterialRef {
    path: String,
    type_id: Option<TypeId>,
    textures: Vec<(String, GltfTex)>,
}

impl MaterialRef {
    /// `.mat.ron` do material tipado `M`.
    pub fn of<M: Asset>(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            type_id: Some(TypeId::of::<M>()),
            textures: Vec::new(),
        }
    }

    /// `.mat.ron` com o tipo declarado no arquivo (`type:` de um tipo registrado ou `shader:`,
    /// dinâmico).
    pub fn path(path: &str) -> Self {
        Self {
            path: path.to_string(),
            type_id: None,
            textures: Vec::new(),
        }
    }

    /// O campo de textura `field` do material vem da textura `tex` do `GltfMaterial`.
    pub fn texture_from_gltf(mut self, field: impl Into<String>, tex: GltfTex) -> Self {
        self.textures.push((field.into(), tex));
        self
    }
}

type ExtrasFn = Arc<dyn Fn(&str) -> MaterialRef + Send + Sync>;

#[derive(Clone)]
enum Rule {
    Name(String, MaterialRef),
    Extras(String, ExtrasFn),
    File(String),
}

/// Regras de remapeamento (aplicadas na ordem; a primeira que casa vence).
#[derive(Clone, Default)]
pub struct GltfRemap {
    rules: Vec<Rule>,
}

impl GltfRemap {
    /// Sem regras.
    pub fn new() -> Self {
        Self::default()
    }

    /// Materiais do glTF com nome casando `pattern` (`*` = qualquer sequência).
    pub fn by_name(mut self, pattern: impl Into<String>, material: MaterialRef) -> Self {
        self.rules.push(Rule::Name(pattern.into(), material));
        self
    }

    /// Materiais com a chave `key` (string) nos extras; `f` recebe o valor.
    pub fn by_extras(
        mut self,
        key: impl Into<String>,
        f: impl Fn(&str) -> MaterialRef + Send + Sync + 'static,
    ) -> Self {
        self.rules.push(Rule::Extras(key.into(), Arc::new(f)));
        self
    }

    /// Regras de um arquivo `gltf_material_map.ron` (asset; recarrega com o hot reload),
    /// nesta posição da ordem.
    pub fn file(mut self, path: impl Into<String>) -> Self {
        self.rules.push(Rule::File(path.into()));
        self
    }
}

// ---------------------------------------------------------------------------
// Arquivo de regras
// ---------------------------------------------------------------------------

/// Texturas de uma regra em arquivo: `( campo: BaseColor, .. )` (struct anônimo, B15).
#[derive(Clone, Debug, Default, PartialEq)]
struct TexMap(Vec<(String, GltfTex)>);

impl<'de> Deserialize<'de> for TexMap {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = TexMap;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("( campo: BaseColor, .. )")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<TexMap, A::Error> {
                let mut out = Vec::new();
                while let Some(k) = m.next_key::<String>()? {
                    out.push((k, m.next_value::<GltfTex>()?));
                }
                Ok(TexMap(out))
            }
        }
        d.deserialize_struct("TexMap", &[], V)
    }
}

#[derive(Clone, Debug, Deserialize)]
struct FileRule {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    extras_key: Option<String>,
    #[serde(default)]
    material: Option<String>,
    #[serde(default)]
    textures: Option<TexMap>,
}

/// Um `gltf_material_map.ron` (loader [`GltfMaterialMapLoader`], escolhido pelo tipo).
#[derive(Asset, TypePath, Clone, Debug, Deserialize)]
pub struct GltfMaterialMap {
    rules: Vec<FileRule>,
}

/// Loader de [`GltfMaterialMap`] (sem extensão: `server.load::<GltfMaterialMap>(..)`).
#[derive(TypePath, Default)]
pub struct GltfMaterialMapLoader;

impl AssetLoader for GltfMaterialMapLoader {
    type Asset = GltfMaterialMap;
    type Settings = ();
    type Error = MatError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<GltfMaterialMap, MatError> {
        let file = ctx.path().to_string();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| MatError::Io {
                file: file.clone(),
                message: e.to_string(),
            })?;
        let text = String::from_utf8(bytes).map_err(|e| MatError::Io {
            file: file.clone(),
            message: e.to_string(),
        })?;
        let map: GltfMaterialMap = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(&text)
            .map_err(|e| MatError::At {
                file: file.clone(),
                line: e.span.start.line,
                col: e.span.start.col,
                message: e.code.to_string(),
            })?;
        for (i, r) in map.rules.iter().enumerate() {
            let ok = match (&r.name, &r.extras_key, &r.material) {
                (Some(_), None, Some(_)) => true,
                (None, Some(_), None) => r.textures.is_none(),
                _ => false,
            };
            if !ok {
                return Err(MatError::Other(format!(
                    "{file}: regra {i}: use `( name: .., material: .., textures: (..) )` ou \
                     `( extras_key: .. )`"
                )));
            }
        }
        Ok(map)
    }
}

// ---------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------

/// Entidade de glTF remapeada para um material Prism.
#[derive(Component, Clone, Debug)]
pub struct GltfRemapped {
    /// O `StandardMaterial` original (`<material>/std`).
    pub std: Handle<StandardMaterial>,
    /// O material Prism (tipado ou [`DynamicSurfaceMaterial`]).
    pub material: UntypedHandle,
}

/// Uma entidade com material de glTF que o remapeamento acompanha.
#[derive(Component, Clone, Debug)]
pub struct GltfMaterialSlot {
    std: Handle<StandardMaterial>,
    gltf: Handle<GltfMaterial>,
    state: SlotState,
}

#[derive(Clone, Debug)]
enum SlotState {
    /// Esperando as regras (arquivos) ou o `GltfMaterial`.
    New,
    /// Nenhuma regra casou: fica o `/std`.
    NoMatch,
    /// Lendo o tipo do `.mat.ron`.
    Resolving(MaterialRef, Handle<MatFile>),
    /// Carregando o material (e criando o derivado).
    Loading(MaterialRef, Kind, UntypedHandle),
    /// Trocado.
    Done,
}

#[derive(Clone, Debug)]
enum Kind {
    Typed(TypeId),
    Dynamic,
}

/// Regras e cache (recurso).
#[derive(Resource, Default)]
pub struct GltfRemapState {
    rules: Vec<Rule>,
    files: HashMap<String, Handle<GltfMaterialMap>>,
    derived: HashMap<(AssetId<GltfMaterial>, MaterialRef), UntypedHandle>,
    warned_no_std: bool,
}

impl GltfRemapState {
    /// Quantos materiais derivados (material de arquivo + texturas do glTF) existem.
    pub fn derived_count(&self) -> usize {
        self.derived.len()
    }
}

/// Extensão do [`App`].
pub trait GltfRemapAppExt {
    /// Acrescenta `remap` às regras de remapeamento de glTF (registra o sistema na primeira
    /// vez). Os tipos usados pelas regras têm de estar registrados com
    /// [`add_surface_material_asset`](crate::SurfaceMaterialAssetExt::add_surface_material_asset)
    /// (ou o [`DynamicSurfaceMaterialPlugin`](crate::DynamicSurfaceMaterialPlugin), para
    /// `shader:`).
    fn add_gltf_material_remap(&mut self, remap: GltfRemap) -> &mut Self;
}

impl GltfRemapAppExt for App {
    fn add_gltf_material_remap(&mut self, remap: GltfRemap) -> &mut Self {
        if !self.world().contains_resource::<GltfRemapState>() {
            self.init_resource::<GltfRemapState>()
                .init_asset::<GltfMaterialMap>()
                .register_asset_loader(GltfMaterialMapLoader)
                // A troca de componentes de material roda no `Update`: o Bevy marca as
                // especializações sujas no `PostUpdate` (`check_entities_needing_specialization`);
                // trocar depois dele deixaria um frame com o pipeline do `StandardMaterial` e o
                // bind group do material novo (erro de validação do wgpu).
                .add_systems(Update, (reset_on_map_change, advance_slots).chain())
                .add_systems(
                    PostUpdate,
                    (find_gltf_entities, warn_without_std).after(bevy::asset::AssetEventSystems),
                );
        }
        let files: Vec<String> = remap
            .rules
            .iter()
            .filter_map(|r| match r {
                Rule::File(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        for f in files {
            let h = self
                .world()
                .resource::<AssetServer>()
                .load::<GltfMaterialMap>(f.clone());
            self.world_mut()
                .resource_mut::<GltfRemapState>()
                .files
                .insert(f, h);
        }
        self.world_mut()
            .resource_mut::<GltfRemapState>()
            .rules
            .extend(remap.rules);
        self
    }
}

fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, p) in parts.iter().enumerate() {
        if i == 0 {
            let Some(r) = rest.strip_prefix(p) else {
                return false;
            };
            rest = r;
        } else if i == parts.len() - 1 {
            return rest.ends_with(p);
        } else {
            match rest.find(p) {
                Some(at) => rest = &rest[at + p.len()..],
                None => return false,
            }
        }
    }
    true
}

fn extras_string(extras: &str, key: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(extras).ok()?;
    v.get(key)?.as_str().map(str::to_string)
}

/// A primeira regra que casa (ou `Err(())` se faltam arquivos de regras carregarem).
fn match_rules(
    world: &World,
    name: Option<&str>,
    extras: Option<&str>,
) -> Result<Option<MaterialRef>, ()> {
    let state = world.resource::<GltfRemapState>();
    let maps = world.resource::<Assets<GltfMaterialMap>>();
    let server = world.resource::<AssetServer>();
    for rule in &state.rules {
        match rule {
            Rule::Name(p, m) => {
                if name.is_some_and(|n| glob(p, n)) {
                    return Ok(Some(m.clone()));
                }
            }
            Rule::Extras(key, f) => {
                if let Some(v) = extras.and_then(|e| extras_string(e, key)) {
                    return Ok(Some(f(&v)));
                }
            }
            Rule::File(path) => {
                let h = &state.files[path];
                let Some(map) = maps.get(h) else {
                    if server.load_state(h).is_failed() {
                        continue;
                    }
                    return Err(());
                };
                for r in &map.rules {
                    if let (Some(p), Some(material)) = (&r.name, &r.material) {
                        if name.is_some_and(|n| glob(p, n)) {
                            let mut m = MaterialRef::path(material);
                            for (field, tex) in r.textures.clone().unwrap_or_default().0 {
                                m = m.texture_from_gltf(field, tex);
                            }
                            return Ok(Some(m));
                        }
                    } else if let Some(key) = &r.extras_key
                        && let Some(v) = extras.and_then(|e| extras_string(e, key))
                    {
                        return Ok(Some(MaterialRef::path(&v)));
                    }
                }
            }
        }
    }
    Ok(None)
}

/// Entidades novas com o `/std` de um glTF ganham um [`GltfMaterialSlot`].
#[allow(clippy::type_complexity)]
fn find_gltf_entities(
    mut commands: Commands,
    server: Res<AssetServer>,
    query: Query<
        (Entity, &MeshMaterial3d<StandardMaterial>),
        (
            Added<MeshMaterial3d<StandardMaterial>>,
            Without<GltfMaterialSlot>,
        ),
    >,
) {
    for (e, m) in &query {
        let Some(path) = server.get_path(m.0.id()) else {
            continue;
        };
        let Some(label) = path.label().and_then(|l| l.strip_suffix("/std")) else {
            continue;
        };
        let gltf_path: AssetPath<'static> = path.clone().into_owned().with_label(label.to_string());
        let gltf = server.load::<GltfMaterial>(gltf_path);
        commands.entity(e).insert(GltfMaterialSlot {
            std: m.0.clone(),
            gltf,
            state: SlotState::New,
        });
    }
}

/// Com `PbrPlugin { gltf_enable_standard_materials: false }` não há `/std` para remapear: avisa
/// uma vez.
#[allow(clippy::type_complexity)]
fn warn_without_std(
    mut state: ResMut<GltfRemapState>,
    query: Query<
        (),
        (
            Added<GltfMaterialName>,
            Without<MeshMaterial3d<StandardMaterial>>,
            Without<GltfMaterialSlot>,
            Without<GltfRemapped>,
        ),
    >,
) {
    if !state.warned_no_std && !query.is_empty() {
        state.warned_no_std = true;
        warn!(
            "prism: glTF sem StandardMaterial (`PbrPlugin {{ gltf_enable_standard_materials: \
             false }}`?): o remapeamento de materiais do Prism precisa do `<material>/std`"
        );
    }
}

/// Mudou um arquivo de regras: desfaz os remapeamentos e reavalia todas as entidades de glTF.
fn reset_on_map_change(
    world: &mut World,
    mut cursor: Local<bevy::ecs::message::MessageCursor<AssetEvent<GltfMaterialMap>>>,
) {
    let changed = {
        let Some(events) = world.get_resource::<Messages<AssetEvent<GltfMaterialMap>>>() else {
            return;
        };
        cursor
            .read(events)
            .any(|e| matches!(e, AssetEvent::Modified { .. }))
    };
    if !changed {
        return;
    }
    let slots: Vec<Entity> = world
        .query_filtered::<Entity, With<GltfMaterialSlot>>()
        .iter(world)
        .collect();
    for e in slots {
        restore_std(world, e);
        if let Some(mut s) = world.get_mut::<GltfMaterialSlot>(e) {
            s.state = SlotState::New;
        }
    }
}

fn kind_entry(world: &World, kind: &Kind) -> Option<RegistryEntry> {
    match kind {
        Kind::Typed(t) => world
            .get_resource::<SurfaceMaterialRegistry>()?
            .by_type(*t)
            .cloned(),
        Kind::Dynamic => None,
    }
}

/// Volta a entidade para o `/std` (desfaz um remapeamento feito).
fn restore_std(world: &mut World, e: Entity) {
    let Some(remapped) = world.get::<GltfRemapped>(e).cloned() else {
        return;
    };
    let entry = world
        .get_resource::<SurfaceMaterialRegistry>()
        .and_then(|r| r.by_id(remapped.material.id()).cloned());
    let mut em = world.entity_mut(e);
    match entry {
        Some(entry) => (entry.remove_mesh_material)(&mut em),
        None => {
            em.remove::<DynamicMaterial3d>();
        }
    }
    em.remove::<GltfRemapped>();
    em.insert(MeshMaterial3d(remapped.std));
}

fn advance_slots(world: &mut World) {
    let slots: Vec<(Entity, GltfMaterialSlot)> = world
        .query::<(Entity, &GltfMaterialSlot)>()
        .iter(world)
        .filter(|(_, s)| !matches!(s.state, SlotState::NoMatch | SlotState::Done))
        .map(|(e, s)| (e, s.clone()))
        .collect();
    for (e, slot) in slots {
        let next = step(world, e, &slot);
        if let Some(next) = next
            && let Some(mut s) = world.get_mut::<GltfMaterialSlot>(e)
        {
            s.state = next;
        }
    }
}

/// Um passo da máquina de estados de uma entidade; `None` = continua igual.
fn step(world: &mut World, e: Entity, slot: &GltfMaterialSlot) -> Option<SlotState> {
    match &slot.state {
        SlotState::New => {
            let name = world.get::<GltfMaterialName>(e).map(|n| n.0.clone());
            let extras = world.get::<GltfMaterialExtras>(e).map(|x| x.value.clone());
            let m = match_rules(world, name.as_deref(), extras.as_deref()).ok()?;
            let Some(m) = m else {
                return Some(SlotState::NoMatch);
            };
            Some(start_load(world, m))
        }
        SlotState::Resolving(m, file) => {
            let server = world.resource::<AssetServer>();
            if server.load_state(file).is_failed() {
                error!(
                    "prism: glTF: `{}` não carregou; fica o StandardMaterial",
                    m.path
                );
                return Some(SlotState::NoMatch);
            }
            let f = world.resource::<Assets<MatFile>>().get(file)?.clone();
            let kind = match (&f.type_name, &f.shader) {
                (Some(t), _) => match world
                    .get_resource::<SurfaceMaterialRegistry>()
                    .and_then(|r| r.by_name(t))
                {
                    Some(entry) => Kind::Typed(entry.type_id),
                    None => {
                        error!(
                            "prism: glTF: `{}`: o tipo `{t}` não está registrado \
                             (add_surface_material_asset)",
                            m.path
                        );
                        return Some(SlotState::NoMatch);
                    }
                },
                (None, Some(_)) => Kind::Dynamic,
                (None, None) => {
                    error!(
                        "prism: glTF: `{}` não declara `type:` nem `shader:`",
                        m.path
                    );
                    return Some(SlotState::NoMatch);
                }
            };
            Some(load_kind(world, m.clone(), kind))
        }
        SlotState::Loading(m, kind, base) => {
            let server = world.resource::<AssetServer>();
            if server.load_state(base.id()).is_failed() {
                error!(
                    "prism: glTF: `{}` não carregou; fica o StandardMaterial",
                    m.path
                );
                return Some(SlotState::NoMatch);
            }
            if !server.is_loaded_with_dependencies(base.id())
                || !server.is_loaded_with_dependencies(slot.gltf.id())
            {
                return None;
            }
            let handle = if m.textures.is_empty() {
                base.clone()
            } else {
                derive(world, slot, m, kind, base)?
            };
            swap(world, e, slot, kind, handle);
            Some(SlotState::Done)
        }
        SlotState::NoMatch | SlotState::Done => None,
    }
}

fn start_load(world: &mut World, m: MaterialRef) -> SlotState {
    match m.type_id {
        Some(t) => load_kind(world, m, Kind::Typed(t)),
        None => {
            let h = world
                .resource::<AssetServer>()
                .load::<MatFile>(m.path.clone());
            SlotState::Resolving(m, h)
        }
    }
}

fn load_kind(world: &mut World, m: MaterialRef, kind: Kind) -> SlotState {
    let server = world.resource::<AssetServer>().clone();
    let path = AssetPath::from(m.path.clone());
    let base = match &kind {
        Kind::Typed(_) => match kind_entry(world, &kind) {
            Some(entry) => (entry.load)(&server, path),
            None => {
                error!(
                    "prism: glTF: o tipo de `{}` não está registrado (add_surface_material_asset)",
                    m.path
                );
                return SlotState::NoMatch;
            }
        },
        Kind::Dynamic => server.load::<DynamicSurfaceMaterial>(path).untyped(),
    };
    SlotState::Loading(m, kind, base)
}

/// O material derivado (o do arquivo + as texturas do glTF), em cache por (material do glTF,
/// regra).
fn derive(
    world: &mut World,
    slot: &GltfMaterialSlot,
    m: &MaterialRef,
    kind: &Kind,
    base: &UntypedHandle,
) -> Option<UntypedHandle> {
    let key = (slot.gltf.id(), m.clone());
    if let Some(h) = world.resource::<GltfRemapState>().derived.get(&key) {
        return Some(h.clone());
    }
    let gm = world
        .resource::<Assets<GltfMaterial>>()
        .get(&slot.gltf)?
        .clone();
    let textures: Vec<(String, Option<Handle<Image>>)> = m
        .textures
        .iter()
        .map(|(f, t)| (f.clone(), t.get(&gm)))
        .collect();
    let handle = match kind {
        Kind::Typed(_) => {
            let entry = kind_entry(world, kind)?;
            let copy = (entry.clone_asset)(world, base.id())?;
            let h = (entry.add_asset)(world, copy)?;
            for (field, tex) in textures {
                if let Err(err) = (entry.set)(world, h.id(), &field, &MatValue::Texture(tex)) {
                    error!("prism: glTF: `{}`: {err}", m.path);
                }
            }
            h
        }
        Kind::Dynamic => {
            let id = base.id().try_typed::<DynamicSurfaceMaterial>().ok()?;
            let mut d = world
                .resource::<Assets<DynamicSurfaceMaterial>>()
                .get(id)?
                .clone();
            for (field, tex) in textures {
                if let Err(err) = d.set_texture(&field, tex) {
                    error!("prism: glTF: `{}`: {err}", m.path);
                }
            }
            world
                .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                .add(d)
                .untyped()
        }
    };
    world
        .resource_mut::<GltfRemapState>()
        .derived
        .insert(key, handle.clone());
    Some(handle)
}

fn swap(world: &mut World, e: Entity, slot: &GltfMaterialSlot, kind: &Kind, handle: UntypedHandle) {
    let entry = kind_entry(world, kind);
    let Ok(mut em) = world.get_entity_mut(e) else {
        return;
    };
    match (kind, entry) {
        (Kind::Typed(_), Some(entry)) => (entry.insert_mesh_material)(&mut em, handle.clone()),
        (Kind::Dynamic, _) => {
            em.insert(DynamicMaterial3d(
                handle.clone().typed::<DynamicSurfaceMaterial>(),
            ));
        }
        _ => return,
    }
    em.remove::<MeshMaterial3d<StandardMaterial>>();
    em.insert(GltfRemapped {
        std: slot.std.clone(),
        material: handle,
    });
}

/// `true` se `id` é o material Prism de alguma entidade remapeada.
pub fn is_remapped_material(world: &mut World, id: UntypedAssetId) -> bool {
    world
        .query::<&GltfRemapped>()
        .iter(world)
        .any(|r| r.material.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches() {
        assert!(glob("rock*", "rock_a"));
        assert!(glob("rock*", "rock"));
        assert!(!glob("rock*", "grass"));
        assert!(glob("*_a", "rock_a"));
        assert!(glob("r*k*", "rock_b"));
        assert!(glob("grass", "grass"));
        assert!(!glob("grass", "grass2"));
    }

    #[test]
    fn extras_key() {
        assert_eq!(
            extras_string(
                r#"{"prism_material":"materials/x.mat.ron","n":1}"#,
                "prism_material"
            ),
            Some("materials/x.mat.ron".into())
        );
        assert_eq!(extras_string(r#"{"n":1}"#, "prism_material"), None);
    }

    #[test]
    fn map_file_parses() {
        let m: GltfMaterialMap = ron::Options::default()
            .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
            .from_str(
            r#"( rules: [
                ( name: "rock*", material: "materials/rock.mat.ron", textures: ( albedo: BaseColor ) ),
                ( extras_key: "prism_material" ),
            ] )"#,
        )
        .unwrap();
        assert_eq!(m.rules.len(), 2);
        assert_eq!(
            m.rules[0].textures.clone().unwrap().0,
            vec![("albedo".to_string(), GltfTex::BaseColor)]
        );
    }
}
