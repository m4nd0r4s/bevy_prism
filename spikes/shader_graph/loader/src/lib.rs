//! Spike G0 (a) of the shader graph (prism-c9z.12): `.pgraph` as a `Shader` and as a
//! `DynamicSurfaceMaterial`. Throwaway code; see `docs/spikes/shader-graph.md`.
//!
//! - [`graph`]: a minimal reader and graph-to-WESL compiler with a column-level source map.
//! - [`PgraphPlugin`]: the two loaders (one extension, two asset types, picked by the requested
//!   type like `MatLoader<M>` and `MatFileLoader`), a registry that remembers each graph's source
//!   map and counts loads, and the system that turns a `ShaderError` of a generated shader back
//!   into a node.

pub mod graph;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, LoadContext};
use bevy::prelude::*;
use graph::{Compiled, Graph, GraphError, Lit, Property, SourceMap, Ty};
use prism_asset::{DynamicSurfaceDef, DynamicSurfaceMaterial, MatError, MatType, MatValue};
use prism_shader::{ShaderDiagnostic, ShaderError};

/// What the loaders remember about each `.pgraph` they read (shared with the load tasks).
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// The graph's text.
    pub text: Arc<str>,
    /// Source map of the last successful compile.
    pub map: Arc<SourceMap>,
    /// `Compiled::key` of the last successful compile.
    pub key: u64,
    /// Times the file was read by the `Shader` loader.
    pub shader_loads: u32,
    /// Times the file was read by the `DynamicSurfaceMaterial` loader.
    pub material_loads: u32,
}

/// A problem found in a graph, with the node it belongs to (the `GraphDiagnostic` of the
/// proposal, reduced to what the spike needs).
#[derive(Clone, Debug, PartialEq)]
pub struct GraphDiagnostic {
    /// Where it was found: the compiler (`graph::*`), the gate (`gate`) or the binding validation.
    pub origin: &'static str,
    /// The graph file.
    pub file: String,
    /// The node.
    pub node: String,
    /// The port, when known.
    pub port: Option<String>,
    /// Line of the node in the `.pgraph`, when the text has it.
    pub graph_line: Option<u32>,
    /// The message.
    pub message: String,
}

/// Shared state of the loaders. A resource, cloned into each loader.
#[derive(Resource, Clone, Default)]
pub struct PgraphRegistry(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    seen: HashMap<String, Seen>,
    diagnostics: Vec<GraphDiagnostic>,
    /// Hashes of texts the editor just saved, one set per loader: the watcher's echo of an own
    /// save (see [`PgraphRegistry::expect_echo`]).
    shader_echo: std::collections::HashSet<u64>,
    material_echo: std::collections::HashSet<u64>,
    /// Echoes vetoed so far.
    vetoed: u32,
    /// `Modified` events of `.pgraph` shaders dropped because the text was unchanged.
    dropped: u32,
}

fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

impl PgraphRegistry {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// What was last read of `path`.
    pub fn seen(&self, path: &str) -> Option<Seen> {
        self.with(|i| i.seen.get(path).cloned())
    }

    /// The editor saved `text`: the next read of exactly that text by each loader is the file
    /// watcher's echo and is vetoed (the loader returns [`PgraphError::Echo`], so Bevy keeps the
    /// asset it has and sends no `AssetEvent::Modified`).
    pub fn expect_echo(&self, text: &str) {
        let h = text_hash(text);
        self.with(|i| {
            i.shader_echo.insert(h);
            i.material_echo.insert(h);
        });
    }

    /// Echoes vetoed so far.
    pub fn vetoed(&self) -> u32 {
        self.with(|i| i.vetoed)
    }

    /// `Modified` events dropped by the no-op guard so far.
    pub fn dropped(&self) -> u32 {
        self.with(|i| i.dropped)
    }

    fn veto(&self, text: &str, shader: bool) -> bool {
        let h = text_hash(text);
        self.with(|i| {
            let hit = if shader {
                i.shader_echo.remove(&h)
            } else {
                i.material_echo.remove(&h)
            };
            i.vetoed += u32::from(hit);
            hit
        })
    }

    /// Diagnostics so far (graph errors and mapped shader errors).
    pub fn diagnostics(&self) -> Vec<GraphDiagnostic> {
        self.with(|i| i.diagnostics.clone())
    }

    fn report(&self, path: &str, text: &str, e: &GraphError, origin: &'static str) {
        let d = GraphDiagnostic {
            origin,
            file: path.to_string(),
            node: e.node.clone().unwrap_or_default(),
            port: e.port.clone(),
            graph_line: e.node.as_deref().and_then(|n| node_line(text, n)),
            message: e.to_string(),
        };
        self.with(|i| i.diagnostics.push(d));
    }
}

/// Line (1-based) of the node `id` in the graph text. G1 does this with `RawValue` offsets.
fn node_line(text: &str, id: &str) -> Option<u32> {
    let needle = format!("id: \"{id}\"");
    text.lines()
        .position(|l| l.contains(&needle))
        .map(|i| i as u32 + 1)
}

async fn read(
    reader: &mut dyn Reader,
    ctx: &LoadContext<'_>,
) -> Result<(String, String), PgraphError> {
    let path = ctx
        .path()
        .to_string()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| PgraphError::Io(e.to_string()))?;
    let text = String::from_utf8(bytes).map_err(|e| PgraphError::Io(e.to_string()))?;
    Ok((path, text))
}

/// Loader error.
#[derive(Debug)]
pub enum PgraphError {
    /// Reading the file.
    Io(String),
    /// The graph (syntax or compile).
    Graph(GraphError),
    /// The dynamic definition.
    Material(MatError),
    /// The text is what the editor just saved: nothing to reload.
    Echo,
}

impl std::fmt::Display for PgraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Graph(e) => write!(f, "{e}"),
            Self::Material(e) => write!(f, "{e}"),
            Self::Echo => write!(f, "own save (echo ignored)"),
        }
    }
}
impl std::error::Error for PgraphError {}

fn read_graph(
    reg: &PgraphRegistry,
    path: &str,
    text: &str,
    compile: bool,
) -> Result<(Graph, Option<Compiled>), PgraphError> {
    let g = graph::parse(text).inspect_err(|e| reg.report(path, text, e, "graph::syntax"))?;
    if !compile {
        return Ok((g, None));
    }
    let c = graph::compile(&g, path).inspect_err(|e| reg.report(path, text, e, e.code))?;
    Ok((g, Some(c)))
}

impl From<GraphError> for PgraphError {
    fn from(e: GraphError) -> Self {
        Self::Graph(e)
    }
}

/// `.pgraph` as a `Shader`: the graph compiled to the text of a user module. The `Shader` is
/// `Shader::from_wesl(text, path)`, so its import path comes out as `/materials/stone` (Bevy
/// strips the extension) and the file is a shader source like a `.wesl`.
#[derive(TypePath)]
pub struct PgraphShaderLoader(pub PgraphRegistry);

impl AssetLoader for PgraphShaderLoader {
    type Asset = Shader;
    type Settings = ();
    type Error = PgraphError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<Shader, PgraphError> {
        let (path, text) = read(reader, ctx).await?;
        if self.0.veto(&text, true) {
            return Err(PgraphError::Echo);
        }
        let (_, c) = read_graph(&self.0, &path, &text, true)?;
        let c = c.expect("compiled");
        self.0.with(|i| {
            let s = i.seen.entry(path.clone()).or_default();
            s.text = text.as_str().into();
            s.map = Arc::new(c.map.clone());
            s.key = c.key;
            s.shader_loads += 1;
        });
        Ok(Shader::from_wesl(c.wesl, path))
    }

    fn extensions(&self) -> &[&str] {
        &["pgraph"]
    }
}

fn mat_type(ty: Ty) -> MatType {
    match ty {
        Ty::F32 => MatType::F32,
        Ty::Vec2 => MatType::Vec2,
        Ty::Vec3 => MatType::Vec3,
        Ty::Vec4 => MatType::Vec4,
        Ty::Color => MatType::Color,
    }
}

fn mat_value(ty: Ty, l: &Lit) -> Option<MatValue> {
    let v = |i: usize| match l {
        Lit::Vec(v) => v.get(i).copied(),
        _ => None,
    };
    Some(match (ty, l) {
        (Ty::F32, Lit::F32(x)) => MatValue::F32(*x),
        (Ty::Vec2, _) => MatValue::Vec2(Vec2::new(v(0)?, v(1)?)),
        (Ty::Vec3, _) => MatValue::Vec3(Vec3::new(v(0)?, v(1)?, v(2)?)),
        (Ty::Vec4, _) => MatValue::Vec4(Vec4::new(v(0)?, v(1)?, v(2)?, v(3)?)),
        (Ty::Color, _) => MatValue::Color(LinearRgba::new(v(0)?, v(1)?, v(2)?, v(3)?)),
        _ => return None,
    })
}

/// `.pgraph` as a `DynamicSurfaceMaterial`: the graph owns the layout. It only **parses** the
/// graph (the properties are the layout); the `Shader` is loaded by `register_def` from the
/// definition's `shader` path, which is this same file, through [`PgraphShaderLoader`].
#[derive(TypePath)]
pub struct PgraphMaterialLoader(pub PgraphRegistry, pub Option<prism_asset::LoadLog>);

impl AssetLoader for PgraphMaterialLoader {
    type Asset = DynamicSurfaceMaterial;
    type Settings = ();
    type Error = PgraphError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<DynamicSurfaceMaterial, PgraphError> {
        let (path, text) = read(reader, ctx).await?;
        if self.0.veto(&text, false) {
            return Err(PgraphError::Echo);
        }
        // The same record `.mat.ron` loaders keep, so `MatHotReloadPlugin` can tell the echo of an
        // own save from an external edit and give the material its pre-reload value back.
        if let Some(log) = &self.1 {
            log.push(ctx.path(), &text);
        }
        let (g, _) = read_graph(&self.0, &path, &text, false)?;
        self.0
            .with(|i| i.seen.entry(path.clone()).or_default().material_loads += 1);
        let mut def = DynamicSurfaceDef::new(&g.name, &path);
        for p in &g.properties {
            match p {
                Property::Param { name, ty, .. } => def = def.with_param(name, mat_type(*ty)),
                Property::Texture { name, .. } => def = def.with_texture(name),
                Property::Variant { name, .. } => def = def.with_variant(name, MatType::Bool),
            }
        }
        let mut m = DynamicSurfaceMaterial::new(def).map_err(PgraphError::Material)?;
        for p in &g.properties {
            match p {
                Property::Param {
                    name, ty, default, ..
                } => {
                    if let Some(v) = mat_value(*ty, default) {
                        m.set(name, v).map_err(|e| {
                            PgraphError::Material(MatError::Other(format!("{path}: {e:?}")))
                        })?;
                    }
                }
                Property::Variant { name, default, .. } => {
                    let _ = m.set(name, *default);
                }
                Property::Texture { .. } => {}
            }
        }
        Ok(m)
    }

    fn extensions(&self) -> &[&str] {
        &["pgraph"]
    }
}

/// Registers the loaders and the error mapping. Add it **before** the materials that point at a
/// `.pgraph` are registered (their `add_surface_material_asset` loads the shader right away).
pub struct PgraphPlugin;

/// Turns the no-op guard on (an experiment of the spike): a `Modified` of a `.pgraph` shader whose
/// text did not change is removed from the message queue before the shader gate and the render
/// world's `extract_shaders` read it, so Bevy does not re-queue the pipelines.
#[derive(Resource, Default)]
pub struct NoopShaderGuard;

impl Plugin for PgraphPlugin {
    fn build(&self, app: &mut App) {
        let reg = PgraphRegistry::default();
        let log = app
            .world_mut()
            .get_resource_or_init::<prism_asset::LoadLog>()
            .clone();
        app.insert_resource(reg.clone())
            .register_asset_loader(PgraphShaderLoader(reg.clone()))
            .register_asset_loader(PgraphMaterialLoader(reg, Some(log)))
            .add_systems(Last, map_shader_errors)
            .add_systems(
                PostUpdate,
                drop_noop_shader_events
                    .run_if(resource_exists::<NoopShaderGuard>)
                    .after(bevy::asset::AssetEventSystems)
                    .before(prism_shader::ShaderGateSystems),
            );
    }
}

/// Removes the `Modified` events of `.pgraph` shaders whose text equals what the last event we
/// let through carried. Drains the queue and writes back the others in order, so every reader
/// that has not read yet this frame (the gate, the render world's extraction) sees them once.
fn drop_noop_shader_events(
    world: &mut World,
    mut last: Local<HashMap<AssetId<Shader>, u64>>,
    mut cursor: Local<bevy::ecs::message::MessageCursor<AssetEvent<Shader>>>,
) {
    let reg = world.resource::<PgraphRegistry>().clone();
    let events: Vec<AssetEvent<Shader>> = {
        let msgs = world.resource::<Messages<AssetEvent<Shader>>>();
        cursor.read(msgs).cloned().collect()
    };
    if events.is_empty() {
        return;
    }
    let mut keep = Vec::with_capacity(events.len());
    let mut dropped = 0;
    for e in events.iter().cloned() {
        let (AssetEvent::Added { id } | AssetEvent::Modified { id }) = &e else {
            keep.push(e);
            continue;
        };
        let shaders = world.resource::<Assets<Shader>>();
        let Some(h) = shaders
            .get(*id)
            .filter(|s| s.path.ends_with(".pgraph"))
            .map(|s| text_hash(s.source.as_str()))
        else {
            keep.push(e);
            continue;
        };
        let same = last.get(id) == Some(&h);
        last.insert(*id, h);
        if matches!(e, AssetEvent::Modified { .. }) && same {
            dropped += 1;
        } else {
            keep.push(e);
        }
    }
    if dropped == 0 {
        return;
    }
    reg.with(|i| i.dropped += dropped);
    // Remove exactly the messages this system just read (the newest `events.len()`), keep what
    // is older, then write back the survivors.
    let mut msgs = world.resource_mut::<Messages<AssetEvent<Shader>>>();
    let all: Vec<AssetEvent<Shader>> = msgs.drain().collect();
    let older = all.len().saturating_sub(events.len());
    for e in all.into_iter().take(older).chain(keep) {
        msgs.write(e);
    }
    // Our own cursor must not read the survivors again.
    cursor.clear(&msgs);
}

/// A `ShaderError` of a generated shader (the gate's, the binding validation's) back to a node
/// through the source map of the graph that produced the text.
fn map_shader_errors(mut errors: MessageReader<ShaderError>, reg: Res<PgraphRegistry>) {
    for ShaderError(d) in errors.read() {
        let Some(file) = d.file.as_deref().filter(|f| f.ends_with(".pgraph")) else {
            continue;
        };
        let Some(seen) = reg.seen(file) else { continue };
        let Some(line) = d.line else { continue };
        let Some((node, port)) = seen.map.lookup(line, d.column) else {
            continue;
        };
        let origin = origin_of(d);
        let graph_line = node_line(&seen.text, &node);
        reg.with(|i| {
            i.diagnostics.push(GraphDiagnostic {
                origin,
                file: file.to_string(),
                node,
                port,
                graph_line,
                message: d.message.clone(),
            });
        });
    }
}

fn origin_of(d: &ShaderDiagnostic) -> &'static str {
    match d.code.as_deref() {
        Some("prism::binding") => "prism::binding",
        _ => "gate",
    }
}
