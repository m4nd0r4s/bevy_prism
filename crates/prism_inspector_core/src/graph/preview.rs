//! Previews of the graph editor (session G7, proposal §4.2): the thumbnail atlas and "Preview this
//! node" on the material's sphere. No UI here: the canvas and the Nodes tab read [`GraphPreviews`]
//! and send [`PreviewCommand`]s, so a script drives it the same way.
//!
//! # The thumbnails
//!
//! **One pipeline per graph.** `prism_nodes::Mode::Preview(nodes)` is a module whose `surface()`
//! is one `switch` over `in.tag`; this module registers it as the `Unlit` material
//! `<name>__preview` ([`DynamicSurfaceDef::as_preview`]), which has the graph's own layout and the
//! values and textures of the material that follows the graph. An orthographic camera on its own
//! render layer ([`ATLAS_LAYER`]) looks at an 8 by 8 atlas of tiles, one small mesh (a quad, or a
//! sphere with a backdrop) per node in view, each with `MeshTag(tag)`, so Bevy batches them as one
//! draw per mesh. A node's box shows its tile with an `ImageNode` and a `rect` into the atlas
//! image ([`GraphPreviews::slot`]).
//!
//! | Edit | What it costs |
//! |---|---|
//! | a value (a param, a texture, the light) | a uniform write: the atlas is drawn again, no compile |
//! | the text of a node (a wire, a `Const`, a label) | one compile of the preview, **debounced** ([`GraphPreviews::debounce_secs`], 200 ms), one pipeline |
//! | moving a node, selecting | a compile when the debounce ends, no new text: no pipeline |
//! | panning to nodes that have no tile | one compile, once the view has been still for the debounce |
//!
//! Only the nodes **in view** get a tile (the canvas sends them with [`PreviewCommand::SetView`]),
//! at most [`GraphPreviews::cap`] **ready** ones (64: a node that has no picture by design, such as
//! a triplanar sample that needs screen derivatives, takes none of the budget, prism-az1.81), and
//! nothing is drawn while the canvas is closed ([`PreviewCommand::SetActive`]): the camera is
//! inactive, but the tiles and the atlas **stay** (the image keeps its pixels), so closing the
//! canvas or switching tabs and coming back shows the same pictures at once, with no compile and no
//! draw when nothing changed (the cache is the atlas itself, keyed by graph, node and the compiled
//! text). The atlas is drawn for a few frames after anything changed and then left alone: Bevy's
//! view targets do not keep their contents between frames, so it is redrawn **whole** when any
//! tile is dirty.
//!
//! # "Preview this node"
//!
//! [`PreviewCommand::PreviewNode`] compiles `Mode::PreviewNode(id)` into a second preview
//! material, `<name>__node`, and [`GraphPreviews::sphere_target`] names the asset the material
//! sphere of the Nodes tab should show: that one, or the graph's own material when nothing is
//! previewed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bevy::asset::UntypedAssetId;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, ImageRenderTarget, RenderTarget, ScalingMode, Viewport};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use bevy::render::view::{DebandDither, Msaa};
use prism_asset::dynamic::{GraphSeed, build_dynamic_with_graph};
use prism_asset::{
    DynamicMaterial3d, DynamicSurfaceDef, DynamicSurfaceMaterial, MatValue, NodeLibrary,
    register_preview,
};
use prism_bevy_compat::pipelines::{SpecializedMaterialPipelineCache, meshes_drawable_in_view};
use prism_bevy_compat::render::PipelineCache;
use prism_bevy_compat::schedule::{Render, RenderApp, RenderSystems};
use prism_gpu::TextureFormat;
use prism_nodes::{
    ATLAS_TILES, Kind, Mode, NodePreview, Op, PREVIEW_LIGHT_PARAM, PreviewChain, PreviewState,
    TILE_PX,
};

use super::editor::{EditEnv, GraphEditor};
use super::{PgraphIndex, edit_env};

/// The render layer of the atlas (the material preview uses 30).
pub const ATLAS_LAYER: usize = 29;

/// What the render world tells the editor about the atlas (prism-c9z.82): whether its tiles can be
/// drawn **now**. The atlas camera cannot be switched off after a fixed number of frames, because
/// when a pipeline becomes ready is not up to the editor (a first open, a debug build, shaders
/// compiling, a texture still loading): it stays on until the tiles are drawable, and then for a
/// few frames more (`SETTLE_FRAMES`).
///
/// The main world publishes the atlas camera and its tile entities; a system in the render world
/// (`RenderSystems::Cleanup`) counts the consecutive frames in which every tile has a specialized
/// pipeline for that view and the pipeline is `Ok`
/// ([`meshes_drawable_in_view`]). Shared, like [`PrismPipelines`](crate::PrismPipelines).
#[derive(Resource, Clone, Default)]
pub struct AtlasProbe(Arc<ProbeShared>);

#[derive(Default)]
struct ProbeShared {
    /// The atlas camera and its tiles, written by the main world.
    watch: Mutex<Option<(Entity, Vec<Entity>)>>,
    /// Consecutive render frames in which every tile was drawable, written by the render world.
    streak: AtomicU32,
    /// There is no render world (a test without a GPU): nothing can be drawn, nothing to wait for.
    headless: AtomicBool,
}

impl AtlasProbe {
    fn watch(&self, camera: Entity, tiles: Vec<Entity>) {
        if let Ok(mut w) = self.0.watch.lock() {
            *w = Some((camera, tiles));
        }
    }

    /// Consecutive render frames in which every tile of the atlas was drawable.
    pub fn streak(&self) -> u32 {
        self.0.streak.load(Ordering::Relaxed)
    }

    fn headless(&self) -> bool {
        self.0.headless.load(Ordering::Relaxed)
    }
}

/// Render world: counts the frames in which the atlas's tiles are drawable.
fn probe_atlas(
    probe: Res<AtlasProbe>,
    cache: Option<Res<PipelineCache>>,
    specialized: Option<Res<SpecializedMaterialPipelineCache>>,
) {
    let watch = probe.0.watch.lock().ok().and_then(|w| w.clone());
    let ready = match (&watch, &cache, &specialized) {
        (Some((camera, tiles)), Some(cache), Some(specialized)) => {
            meshes_drawable_in_view(specialized, cache, *camera, tiles)
        }
        _ => false,
    };
    if ready {
        let n = probe.0.streak.load(Ordering::Relaxed);
        probe.0.streak.store(n.saturating_add(1), Ordering::Relaxed);
    } else {
        probe.0.streak.store(0, Ordering::Relaxed);
    }
}

/// Tiles in the atlas.
pub const MAX_TILES: usize = (ATLAS_TILES * ATLAS_TILES) as usize;

/// How many ready nodes get a tile at most, by default (a setting): the whole atlas.
pub const DEFAULT_CAP: usize = MAX_TILES;

/// How long the canvas must be still, in seconds, before a structural edit (or a new set of nodes
/// in view) compiles the preview.
pub const DEBOUNCE_SECS: f32 = 0.2;

/// Frames the atlas camera stays on **after** its tiles were seen drawn with a ready pipeline
/// (see [`AtlasProbe`]): the last of them draw what the final text and values say.
const SETTLE_FRAMES: u32 = 4;

/// Consecutive render frames in which every tile must be drawable (its material prepared and its
/// pipeline `Ok`) before the atlas counts as drawn. Bevy renders a frame behind the main world
/// when rendering is pipelined, so a report can lag the change that asked for it by a frame.
const READY_STREAK: u32 = 3;

/// The camera is on for at least this many frames after a change before readiness is believed: a
/// streak counted before the change (an old pipeline that was `Ok`) cannot end it early.
const MIN_DRAW_FRAMES: u32 = READY_STREAK + 2;

/// The safety cap, in seconds of the editor's clock: if the tiles are still not drawable after
/// this long, the camera goes off and the reason is logged (a broken pipeline, a texture that
/// never loads), so it cannot stay on forever. The next change of the graph starts again.
pub const READY_TIMEOUT_SECS: f32 = 8.0;

/// The size of a thumbnail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThumbSize {
    /// 64 logical px.
    #[default]
    Small,
    /// 160 logical px, to inspect a texture effect: drawn from a 128 px tile.
    Large,
}

impl ThumbSize {
    /// The name in the file (`Large`).
    pub fn name(self) -> &'static str {
        match self {
            ThumbSize::Small => "Small",
            ThumbSize::Large => "Large",
        }
    }

    /// The size a file names.
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "Small" => Some(ThumbSize::Small),
            "Large" => Some(ThumbSize::Large),
            _ => None,
        }
    }

    /// The side of the thumbnail in the node box, in logical px.
    pub fn logical_px(self) -> f32 {
        match self {
            ThumbSize::Small => 64.0,
            ThumbSize::Large => 160.0,
        }
    }

    /// The other size.
    pub fn toggled(self) -> Self {
        match self {
            ThumbSize::Small => ThumbSize::Large,
            ThumbSize::Large => ThumbSize::Small,
        }
    }
}

/// What a thumbnail is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThumbShape {
    /// A flat quad: UV, noise, textures and everything that is a 2D pattern.
    Quad,
    /// A sphere: normals, lighting, anything that depends on the surface.
    Sphere,
}

impl ThumbShape {
    /// The name in the file (`Sphere`).
    pub fn name(self) -> &'static str {
        match self {
            ThumbShape::Quad => "Quad",
            ThumbShape::Sphere => "Sphere",
        }
    }

    /// The shape a file names.
    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "Quad" => Some(ThumbShape::Quad),
            "Sphere" => Some(ThumbShape::Sphere),
            _ => None,
        }
    }

    /// The other shape.
    pub fn toggled(self) -> Self {
        match self {
            ThumbShape::Quad => ThumbShape::Sphere,
            ThumbShape::Sphere => ThumbShape::Quad,
        }
    }
}

/// Per-node choices (what the eye and the size and shape buttons set).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NodeOpts {
    /// `Some(false)` hides the thumbnail, `Some(true)` shows it, `None` is the node's default.
    pub visible: Option<bool>,
    /// `None` is [`GraphPreviews::default_size`].
    pub size: Option<ThumbSize>,
    /// `None` is the node's default shape ([`default_shape`]).
    pub shape: Option<ThumbShape>,
}

/// What the main preview of the graph workspace remembers about one graph (M5 of the proposal):
/// saved in the file's `preview: (..)`, read back when the graph is first looked at, applied to the
/// shared preview scene by the workspace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MainPrefs {
    /// The mesh.
    pub mesh: Option<crate::preview::PreviewScene>,
    /// The light preset.
    pub lighting: Option<crate::preview::PreviewLight>,
    /// The background.
    pub background: Option<crate::preview::PreviewBackground>,
    /// The node pinned on the preview ("Previewing node"); `None` shows the material.
    pub pin: Option<String>,
}

/// What a node's box shows in its preview slot.
#[derive(Clone, Debug, PartialEq)]
pub enum NodeSlot {
    /// No slot: the node's eye is closed (or the node has no value to show).
    Off,
    /// Wanted, but not compiled yet (or not in the cap).
    Pending,
    /// The tile: `rect` of the atlas image, in its pixels.
    Tile {
        /// The part of the atlas image.
        rect: Rect,
        /// The picture is older than the graph (the text changed and the atlas has not been
        /// compiled and drawn for it yet): the box shows it dimmed.
        stale: bool,
    },
    /// No thumbnail, and why.
    Unavailable(String),
}

/// Why a node has no thumbnail, in the words of the tooltip: by design (the compiler cannot draw
/// it), or because of a budget (more nodes than tiles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyKind {
    /// The node cannot be drawn: a property of the node and its graph.
    ByDesign,
    /// It could be drawn, but there is no tile for it now.
    Budget,
}

impl WhyKind {
    /// The kind of a reason: the budget's own text, or the compiler's.
    pub fn of(why: &str) -> Self {
        if why == OVER_BUDGET {
            WhyKind::Budget
        } else {
            WhyKind::ByDesign
        }
    }
}

/// The first words of a reason the compiler gave, short enough for the node box ("screen
/// derivatives", "no value", "vertex value").
pub fn why_short(why: &str) -> &'static str {
    if why.contains("derivatives") {
        "screen derivatives"
    } else if why.contains("output node") {
        "no value of its own"
    } else if why.contains("Varying") || why.contains("vertex()") || why.contains("vertex value") {
        "a vertex value"
    } else if why.contains("not connected") {
        "not connected"
    } else if why.contains("has an error") {
        "the node has an error"
    } else if why == OVER_BUDGET {
        "over the tile budget"
    } else {
        "cannot be drawn"
    }
}

/// The reason of a node that could be drawn but has no tile now.
pub const OVER_BUDGET: &str = "not drawn: there are more thumbnails in view than the atlas holds. \
Zoom in, close the eye of some nodes, or raise the tile cap";

/// What the canvas draws for a node's preview: the eye, the slot, the size and the shape.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeLook {
    /// The eye in the title bar: `None` for a node with no value (an output, a reroute), else
    /// whether it is open.
    pub eye: Option<bool>,
    /// What the slot under the ports shows.
    pub slot: NodeSlot,
    /// The size of the thumbnail.
    pub size: ThumbSize,
    /// What the thumbnail is drawn on.
    pub shape: ThumbShape,
}

/// Whether the thumbnails work for the open graph.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ThumbStatus {
    /// The previews are off, the canvas is closed or no graph is open.
    #[default]
    Off,
    /// Compiling, drawing or idle: the tiles are what [`GraphPreviews::slot`] says.
    On,
    /// This graph has no thumbnails, and why (a `Post` or `Particle` graph, a typed host, ...).
    Unsupported(String),
    /// The graph has errors: the last good preview stays.
    Error(String),
}

/// Requests to the previews (the canvas, the Nodes tab, a script).
#[derive(Message, Clone, Debug, PartialEq)]
pub enum PreviewCommand {
    /// The canvas is open (thumbnails are wanted) or closed (nothing runs).
    SetActive(bool),
    /// Draws the atlas every frame while there are tiles, not only after a change. A screenshot of
    /// the atlas image only sees what a camera draws while it is taken, so the tests that read
    /// the atlas back (and the screenshots of the examples) turn this on.
    SetContinuous(bool),
    /// The Nodes tab is shown, so its material sphere has a target (the graph's material, or the
    /// node being previewed); hidden, nothing is made for it.
    SetSphere(bool),
    /// The global on/off of the thumbnails.
    SetEnabled(bool),
    /// How many nodes get a tile at most.
    SetCap(usize),
    /// The size a node has unless it chose its own.
    SetDefaultSize(ThumbSize),
    /// Shows or hides one node's thumbnail (the eye).
    SetNodeVisible {
        /// The graph's asset path.
        path: String,
        /// The node.
        node: String,
        /// Visible or not.
        visible: bool,
    },
    /// One node's size.
    SetNodeSize {
        /// The graph's asset path.
        path: String,
        /// The node.
        node: String,
        /// The size.
        size: ThumbSize,
    },
    /// One node's shape.
    SetNodeShape {
        /// The graph's asset path.
        path: String,
        /// The node.
        node: String,
        /// The shape.
        shape: ThumbShape,
    },
    /// The nodes in view of the canvas, most important first (the selection, then the nearest to
    /// the center): the ones that may get a tile.
    SetView {
        /// The graph's asset path.
        path: String,
        /// The node ids.
        nodes: Vec<String>,
    },
    /// Records the main preview's mesh, light preset, background and pinned node for the graph
    /// `path` (what the next save writes). The scene itself is changed by the `InspectorCommand`s.
    SetMain {
        /// The graph's asset path.
        path: String,
        /// The state.
        prefs: MainPrefs,
    },
    /// Rotates the light of the light nodes' thumbnails and previews (degrees).
    SetLight {
        /// Around the vertical axis.
        azimuth: f32,
        /// Above the horizon.
        elevation: f32,
    },
    /// "Preview this node": the material sphere shows this node's value until `None` clears it.
    PreviewNode {
        /// The node (of the open graph).
        node: Option<String>,
    },
}

/// What the previews did (for the measurements and the tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewStats {
    /// Atlas compiles.
    pub compiles: u64,
    /// Times the text of the atlas module changed (each one is a pipeline).
    pub text_changes: u64,
    /// Frames the atlas camera was on.
    pub draws: u64,
    /// Compiles of "Preview this node".
    pub node_compiles: u64,
    /// Tile entities now.
    pub tiles: usize,
    /// Times the safety cap ([`READY_TIMEOUT_SECS`]) switched the atlas camera off because the
    /// tiles never became drawable.
    pub timeouts: u64,
}

/// The state of one graph's previews.
#[derive(Default)]
struct GraphState {
    opts: BTreeMap<String, NodeOpts>,
    /// The main preview's state, as the file held it and as it was changed.
    main: MainPrefs,
    in_view: Vec<String>,
    /// The choices the file holds were read (a graph whose file was never read keeps its own on
    /// save: nothing here is the author's yet).
    imported: bool,
}

/// A preview material and what it was built from.
#[derive(Default)]
struct PreviewMat {
    handle: Option<Handle<DynamicSurfaceMaterial>>,
    /// The text last registered.
    text: u64,
    /// The definition last registered.
    def: u64,
    /// The values last copied from the source (a source that did not change is not read again).
    seen: Vec<(String, MatValue)>,
    /// The light last written.
    light: Option<Vec3>,
}

/// The compile the atlas is drawn from.
struct AtlasCompile {
    path: String,
    ids: Vec<String>,
    previews: Vec<NodePreview>,
}

/// The atlas camera is on: since when, for how many frames, and whether the tiles were seen
/// drawable (then it settles).
struct Drawing {
    /// The editor's clock when the last change started this.
    since: f32,
    /// Frames the camera has been on since the last change.
    frames: u32,
    /// Frames since the tiles were drawable.
    settled: Option<u32>,
}

struct Scene {
    camera: Entity,
    image: Handle<Image>,
    quad: Handle<Mesh>,
    sphere: Handle<Mesh>,
    /// The tile entities and what each shows `(entity, node, tag, shape)`.
    tiles: Vec<(Entity, String, u32, ThumbShape)>,
}

/// The previews of the graph editor (see the [module](self)).
#[derive(Resource)]
pub struct GraphPreviews {
    /// The global on/off of the thumbnails.
    pub enabled: bool,
    /// How many nodes get a tile at most (at most [`MAX_TILES`]).
    pub cap: usize,
    /// The size a node has unless it chose its own.
    pub default_size: ThumbSize,
    /// How long the canvas must be still before a structural edit compiles the preview.
    pub debounce_secs: f32,
    /// The light of the light nodes' previews: azimuth and elevation, in degrees.
    pub light: Vec2,
    /// The node whose value the material sphere shows ("Preview this node").
    pub sphere_node: Option<String>,
    /// What the previews did.
    pub stats: PreviewStats,
    /// Grows whenever what a node box draws for its preview can have changed (the canvas
    /// rebuilds its boxes on it).
    pub generation: u64,
    look_key: u64,
    active: bool,
    continuous: bool,
    sphere_wanted: bool,
    graphs: HashMap<String, GraphState>,
    status: ThumbStatus,
    scene: Option<Scene>,
    atlas: PreviewMat,
    compiled: Option<AtlasCompile>,
    /// The path and revision the atlas was compiled for.
    compiled_for: Option<(String, u64)>,
    seen_rev: Option<(String, u64, f32)>,
    seen_ids: Option<(Vec<String>, f32)>,
    /// The atlas camera is on until the tiles are drawn (a change starts it).
    drawing: Option<Drawing>,
    probe: AtlasProbe,
    tile_px: u32,
    node_mat: PreviewMat,
    node_compiled_for: Option<(String, String, u64)>,
    node_seen: Option<(String, String, u64, f32)>,
    sphere: Option<UntypedAssetId>,
    sphere_error: Option<String>,
    own: HashMap<String, Handle<DynamicSurfaceMaterial>>,
    /// The nodes the previous tags were given to (a tag stays with its node while panning).
    last_assigned: Vec<String>,
    /// The open graph as the previews saw it last: cloned when its revision changes, not on every
    /// frame (a 200-node graph is a lot of strings to clone 60 times a second).
    open_cache: Option<Arc<Open>>,
    /// What `bump_if_changed` last hashed: when none of it moved, nothing is formatted.
    quick_key: Option<(u64, u64, u32, bool, ThumbStatus)>,
    /// The compiled text (`Session::key`) the atlas was compiled for: when the session's is
    /// another, the pictures are older than the graph (stale).
    compiled_key: Option<u64>,
    /// The pictures are older than the graph.
    stale: bool,
    /// The nodes in view that could have a thumbnail and have none because of the budget.
    over_budget: BTreeSet<String>,
    /// Grows whenever the atlas's tiles are replaced (a different set, or none).
    tiles_rev: u64,
    /// What the tiles were last worked out for: when it is the same the work is skipped.
    tiles_key: Option<u64>,
    /// Grows when a canvas reports another set of nodes in view.
    view_gen: u64,
    /// The tiles the atlas camera has drawn with a ready pipeline: a box shows a tile only when it
    /// is in here, and a skeleton until then (a tile that was only placed holds the atlas's clear
    /// color, a black square: prism-c9z.82's class of bug, guarded in the box and not only in the
    /// camera).
    drawn: BTreeSet<(String, u32)>,
    /// Grows whenever `drawn` changes.
    drawn_rev: u64,
    /// The nodes that want a tile, with the key they were worked out for (one pass over the
    /// nodes in view is 200 lookups in the graph; it is done again only when the key moves).
    wanted_cache: Mutex<Option<(u64, Arc<Vec<String>>)>>,
}

impl Default for GraphPreviews {
    fn default() -> Self {
        Self {
            enabled: true,
            cap: DEFAULT_CAP,
            default_size: ThumbSize::Small,
            debounce_secs: DEBOUNCE_SECS,
            light: Vec2::splat(51.3),
            sphere_node: None,
            stats: PreviewStats::default(),
            generation: 0,
            look_key: 0,
            active: false,
            continuous: false,
            sphere_wanted: false,
            graphs: HashMap::new(),
            status: ThumbStatus::Off,
            scene: None,
            atlas: PreviewMat::default(),
            compiled: None,
            compiled_for: None,
            seen_rev: None,
            seen_ids: None,
            drawing: None,
            probe: AtlasProbe::default(),
            tile_px: TILE_PX,
            node_mat: PreviewMat::default(),
            node_compiled_for: None,
            node_seen: None,
            sphere: None,
            sphere_error: None,
            own: HashMap::new(),
            last_assigned: Vec::new(),
            open_cache: None,
            quick_key: None,
            compiled_key: None,
            stale: false,
            over_budget: BTreeSet::new(),
            tiles_rev: 0,
            tiles_key: None,
            view_gen: 0,
            drawn: BTreeSet::new(),
            drawn_rev: 0,
            wanted_cache: Mutex::new(None),
        }
    }
}

/// The default shape of a node's thumbnail: a sphere for what depends on the surface (a light or
/// ambient node, anything that reads the normal, the tangent or the view direction) and a quad
/// for everything else (UV, noise, textures).
pub fn default_shape(
    graph: &prism_nodes::Graph,
    node: &prism_nodes::Node,
    chain: PreviewChain,
) -> ThumbShape {
    if chain != PreviewChain::Surface {
        return ThumbShape::Sphere;
    }
    fn reads_surface(graph: &prism_nodes::Graph, id: &str, seen: &mut BTreeSet<String>) -> bool {
        if !seen.insert(id.to_string()) {
            return false;
        }
        let Some(n) = graph.node(id) else {
            return false;
        };
        let here = match &n.op {
            Op::Input(f) => matches!(f.as_str(), "world_normal" | "world_tangent" | "view_dir"),
            Op::ViewDirection | Op::Fresnel => true,
            Op::Transform(..) => true,
            _ => false,
        };
        here || n.inputs.0.iter().any(|p| match &p.wire {
            prism_nodes::Wire::From(src, _) => reads_surface(graph, src, seen),
            _ => false,
        })
    }
    if reads_surface(graph, &node.id, &mut BTreeSet::new()) {
        ThumbShape::Sphere
    } else {
        ThumbShape::Quad
    }
}

/// `true` for the nodes whose eye is open until the author says otherwise: what has a value worth
/// a picture (not the output nodes, constants, reroutes and the properties that are one number).
pub fn eye_default(graph: &prism_nodes::Graph, node: &prism_nodes::Node) -> bool {
    match &node.op {
        op if op.is_output() => false,
        Op::Const(_) | Op::Reroute => false,
        Op::Property(name) => matches!(
            graph.property(name),
            Some(prism_nodes::Property::Texture { .. })
        ),
        _ => true,
    }
}

/// The direction of a light given by azimuth and elevation (degrees): toward the light.
pub fn light_dir(light: Vec2) -> Vec3 {
    let (az, el) = (light.x.to_radians(), light.y.to_radians());
    Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos()).normalize()
}

impl GraphPreviews {
    /// Whether the thumbnails work for the open graph.
    pub fn status(&self) -> &ThumbStatus {
        &self.status
    }

    /// Reads the choices a graph's file holds (the eye, size and shape of each node, the light and
    /// the default size: prism-c9z.68) the first time the graph is looked at. Later calls do
    /// nothing, so the choices made since are not overwritten.
    pub fn import_looks(&mut self, path: &str, graph: &prism_nodes::Graph) {
        if self.graphs.get(path).is_some_and(|g| g.imported) {
            return;
        }
        let mut opts = BTreeMap::new();
        for n in &graph.nodes {
            if let Some(v) = &n.look {
                opts.insert(
                    n.id.clone(),
                    NodeOpts {
                        visible: v.eye,
                        size: v.size.as_deref().and_then(ThumbSize::from_name),
                        shape: v.shape.as_deref().and_then(ThumbShape::from_name),
                    },
                );
            }
        }
        // What was chosen before the file was looked at (a command, a script) wins over the file.
        if let Some(p) = &graph.preview {
            let main = MainPrefs {
                mesh: p
                    .mesh
                    .as_deref()
                    .and_then(crate::preview::PreviewScene::from_name),
                lighting: p
                    .lighting
                    .as_deref()
                    .and_then(crate::preview::PreviewLight::from_name),
                background: p
                    .background
                    .as_deref()
                    .and_then(crate::preview::PreviewBackground::from_name),
                pin: p.pin.clone(),
            };
            let st = self.state(path);
            if st.main == MainPrefs::default() {
                st.main = main;
            }
            if let Some((az, el)) = p.light
                && self.light == Vec2::splat(51.3)
            {
                self.light = Vec2::new(az, el);
            }
            if let Some(s) = p.size.as_deref().and_then(ThumbSize::from_name)
                && self.default_size == ThumbSize::Small
            {
                self.default_size = s;
            }
        }
        let st = self.state(path);
        for (id, o) in opts {
            st.opts.entry(id).or_insert(o);
        }
        st.imported = true;
    }

    /// Writes the choices into `graph` before it is saved (the counterpart of
    /// [`import_looks`](Self::import_looks)): a node's eye, size and shape when it has its own,
    /// the light and the default size when they are not the defaults. A graph whose file was
    /// never read here is left as it is.
    pub fn export_looks(&self, path: &str, graph: &mut prism_nodes::Graph) {
        if !self.graphs.get(path).is_some_and(|g| g.imported) {
            return;
        }
        for n in &mut graph.nodes {
            let o = self.opts(path, &n.id);
            n.look = (o.visible.is_some() || o.size.is_some() || o.shape.is_some()).then(|| {
                prism_nodes::NodeView {
                    eye: o.visible,
                    size: o.size.map(|s| s.name().to_string()),
                    shape: o.shape.map(|s| s.name().to_string()),
                }
            });
        }
        let default_light = Vec2::splat(51.3);
        let main = self.main(path);
        let prefs = prism_nodes::PreviewPrefs {
            light: (self.light != default_light).then_some((self.light.x, self.light.y)),
            size: (self.default_size != ThumbSize::Small)
                .then(|| self.default_size.name().to_string()),
            // What is not the default is written; the defaults are the absence of a field.
            mesh: main
                .mesh
                .filter(|m| *m != crate::preview::PreviewScene::default())
                .map(|m| m.label().to_string()),
            lighting: main
                .lighting
                .filter(|l| *l != crate::preview::PreviewLight::default())
                .map(|l| l.label().to_string()),
            background: main
                .background
                .filter(|b| *b != crate::preview::PreviewBackground::default())
                .map(|b| b.label().to_string()),
            pin: main.pin.clone(),
        };
        graph.preview = (!prefs.is_empty()).then_some(prefs);
    }

    /// The file's choices for `path` were read ([`import_looks`](Self::import_looks)).
    pub fn imported(&self, path: &str) -> bool {
        self.graphs.get(path).is_some_and(|g| g.imported)
    }

    /// The main preview's state for the graph `path`.
    pub fn main(&self, path: &str) -> MainPrefs {
        self.graphs
            .get(path)
            .map(|g| g.main.clone())
            .unwrap_or_default()
    }

    /// The choices made for `node` of the graph `path`.
    pub fn opts(&self, path: &str, node: &str) -> NodeOpts {
        self.graphs
            .get(path)
            .and_then(|g| g.opts.get(node))
            .copied()
            .unwrap_or_default()
    }

    /// The node's eye is open: its own choice, else the default for the node.
    pub fn eye(&self, path: &str, graph: &prism_nodes::Graph, node: &prism_nodes::Node) -> bool {
        self.opts(path, &node.id)
            .visible
            .unwrap_or_else(|| eye_default(graph, node))
    }

    /// The size of the node's thumbnail.
    pub fn size(&self, path: &str, node: &str) -> ThumbSize {
        self.opts(path, node).size.unwrap_or(self.default_size)
    }

    /// The shape of the node's thumbnail.
    pub fn shape(
        &self,
        path: &str,
        graph: &prism_nodes::Graph,
        node: &prism_nodes::Node,
        chain: PreviewChain,
    ) -> ThumbShape {
        self.opts(path, &node.id)
            .shape
            .unwrap_or_else(|| default_shape(graph, node, chain))
    }

    /// The image the tiles are drawn into (after the first thumbnail).
    pub fn image(&self) -> Option<&Handle<Image>> {
        self.scene.as_ref().map(|s| &s.image)
    }

    /// The atlas camera (after the first thumbnail).
    pub fn camera(&self) -> Option<Entity> {
        self.scene.as_ref().map(|s| s.camera)
    }

    /// The side of a tile in the atlas image, in pixels (64, or 128 when a large thumbnail is
    /// shown).
    pub fn tile_px(&self) -> u32 {
        self.tile_px
    }

    /// The rectangle of tile `tag` in the atlas image.
    pub fn tile_rect(&self, tag: u32) -> Rect {
        let n = ATLAS_TILES;
        let (col, row) = ((tag % n) as f32, (tag / n) as f32);
        let px = self.tile_px as f32;
        Rect::new(col * px, row * px, (col + 1.0) * px, (row + 1.0) * px)
    }

    /// What the box of `node` shows: nothing, a placeholder, its tile, or why it has none.
    pub fn slot(
        &self,
        path: &str,
        graph: &prism_nodes::Graph,
        node: &prism_nodes::Node,
    ) -> NodeSlot {
        if let ThumbStatus::Unsupported(why) = &self.status {
            return NodeSlot::Unavailable(why.clone());
        }
        if !self.enabled || !self.eye(path, graph, node) {
            return NodeSlot::Off;
        }
        let Some(c) = self.compiled.as_ref().filter(|c| c.path == path) else {
            return NodeSlot::Pending;
        };
        if self.over_budget.contains(&node.id) {
            return NodeSlot::Unavailable(OVER_BUDGET.to_string());
        }
        match c.previews.iter().find(|p| p.node == node.id) {
            Some(p) => match &p.state {
                PreviewState::Ready { .. } => {
                    // Placed is not drawn: until the atlas camera has drawn the tile with a
                    // ready pipeline it holds the clear color, and the box shows a skeleton.
                    let drawn = self.scene.as_ref().is_some_and(|s| {
                        s.tiles
                            .iter()
                            .any(|(_, n, t, _)| *n == node.id && *t == p.tag)
                    }) && self.drawn.contains(&(node.id.clone(), p.tag));
                    if drawn {
                        NodeSlot::Tile {
                            rect: self.tile_rect(p.tag),
                            stale: self.stale,
                        }
                    } else {
                        NodeSlot::Pending
                    }
                }
                PreviewState::Unavailable(why) => NodeSlot::Unavailable(why.clone()),
            },
            None => NodeSlot::Pending,
        }
    }

    /// The nodes of the open graph that currently have a tile, with their tags.
    pub fn tiles(&self) -> Vec<(String, u32)> {
        self.scene
            .as_ref()
            .map(|s| s.tiles.iter().map(|(_, n, t, _)| (n.clone(), *t)).collect())
            .unwrap_or_default()
    }

    /// What the atlas compile found out about each node it holds.
    pub fn previews(&self) -> &[NodePreview] {
        self.compiled.as_ref().map_or(&[], |c| &c.previews)
    }

    /// The material asset the material sphere should show in the Nodes tab: the preview of one
    /// node when [`sphere_node`](Self::sphere_node) is set and compiles, else the material that
    /// follows the open graph.
    pub fn sphere_target(&self) -> Option<UntypedAssetId> {
        self.sphere
    }

    /// Why "Preview this node" shows nothing, when it does not.
    pub fn sphere_error(&self) -> Option<&str> {
        self.sphere_error.as_deref()
    }

    /// [`look`](Self::look) of the node `id` of `graph`, `None` when it has no such node.
    pub fn look_of(&self, path: &str, graph: &prism_nodes::Graph, id: &str) -> Option<NodeLook> {
        graph.node(id).map(|n| self.look(path, graph, n))
    }

    /// Everything the canvas draws for `node`'s preview.
    pub fn look(
        &self,
        path: &str,
        graph: &prism_nodes::Graph,
        node: &prism_nodes::Node,
    ) -> NodeLook {
        let has_eye = !node.op.is_output() && !matches!(node.op, Op::Reroute);
        let chain = self
            .compiled
            .as_ref()
            .filter(|c| c.path == path)
            .and_then(|c| c.previews.iter().find(|p| p.node == node.id))
            .and_then(|p| match &p.state {
                PreviewState::Ready { chain, .. } => Some(*chain),
                PreviewState::Unavailable(_) => None,
            })
            .unwrap_or(PreviewChain::Surface);
        let slot = if has_eye {
            self.slot(path, graph, node)
        } else {
            NodeSlot::Off
        };
        // A graph with no thumbnails says why once (in the tab), not on every node.
        let slot = match slot {
            NodeSlot::Unavailable(_) if matches!(self.status, ThumbStatus::Unsupported(_)) => {
                NodeSlot::Off
            }
            other => other,
        };
        NodeLook {
            eye: (has_eye && !matches!(self.status, ThumbStatus::Unsupported(_)))
                .then(|| self.enabled && self.eye(path, graph, node)),
            slot,
            size: self.size(path, &node.id),
            shape: self.shape(path, graph, node, chain),
        }
    }

    fn bump_if_changed(&mut self) {
        use std::hash::{Hash, Hasher};
        // Nothing here changes but through a compile, a new set of tiles, the status, the tile
        // size or the switch: when none of them moved there is nothing to format and hash.
        let quick = (
            self.stats.compiles,
            self.tiles_rev + self.drawn_rev + u64::from(self.stale),
            self.tile_px,
            self.enabled,
            self.status.clone(),
        );
        if self.quick_key.as_ref() == Some(&quick) {
            return;
        }
        self.quick_key = Some(quick);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!(
            "{:?}{:?}{:?}{}{}{:?}{}{:?}",
            self.status,
            self.tiles(),
            self.previews(),
            self.tile_px,
            self.enabled,
            self.drawn,
            self.stale,
            self.over_budget
        )
        .hash(&mut h);
        let key = h.finish();
        if key != self.look_key {
            self.look_key = key;
            self.generation += 1;
        }
    }

    /// Something the atlas shows changed: draw it again, and keep drawing until the tiles are
    /// drawable and settled.
    fn redraw(&mut self, now: f32) {
        self.drawing = Some(Drawing {
            since: now,
            frames: 0,
            settled: None,
        });
    }

    /// The graph the atlas was compiled for, for messages.
    fn atlas_graph(&self) -> String {
        self.compiled
            .as_ref()
            .map_or_else(|| "(none)".to_string(), |c| c.path.clone())
    }

    fn state(&mut self, path: &str) -> &mut GraphState {
        self.graphs.entry(path.to_string()).or_default()
    }

    fn apply(&mut self, cmd: PreviewCommand) {
        if matches!(
            cmd,
            PreviewCommand::SetEnabled(_)
                | PreviewCommand::SetCap(_)
                | PreviewCommand::SetDefaultSize(_)
                | PreviewCommand::SetNodeVisible { .. }
                | PreviewCommand::SetNodeSize { .. }
                | PreviewCommand::SetNodeShape { .. }
        ) {
            self.generation += 1;
        }
        match cmd {
            PreviewCommand::SetActive(a) => self.active = a,
            PreviewCommand::SetSphere(w) => self.sphere_wanted = w,
            PreviewCommand::SetContinuous(c) => self.continuous = c,
            PreviewCommand::SetEnabled(e) => self.enabled = e,
            PreviewCommand::SetCap(c) => self.cap = c.clamp(1, MAX_TILES),
            PreviewCommand::SetDefaultSize(s) => self.default_size = s,
            PreviewCommand::SetNodeVisible {
                path,
                node,
                visible,
            } => self.state(&path).opts.entry(node).or_default().visible = Some(visible),
            PreviewCommand::SetNodeSize { path, node, size } => {
                self.state(&path).opts.entry(node).or_default().size = Some(size);
            }
            PreviewCommand::SetNodeShape { path, node, shape } => {
                self.state(&path).opts.entry(node).or_default().shape = Some(shape);
            }
            PreviewCommand::SetView { path, nodes } => {
                self.view_gen += 1;
                self.state(&path).in_view = nodes;
            }
            PreviewCommand::SetMain { path, prefs } => self.state(&path).main = prefs,
            PreviewCommand::SetLight { azimuth, elevation } => {
                self.light = Vec2::new(azimuth, elevation);
            }
            PreviewCommand::PreviewNode { node } => self.sphere_node = node,
        }
    }
}

// ---------------------------------------------------------------------------
// The scene
// ---------------------------------------------------------------------------

/// A sphere (radius 0.46) with a backdrop quad behind it (the atlas is drawn whole each time, and
/// a sphere does not cover its cell).
fn sphere_tile_mesh() -> Mesh {
    let mut sphere = crate::preview::upright(Sphere::new(0.46).mesh().uv(32, 16));
    let back = Rectangle::new(1.0, 1.0)
        .mesh()
        .build()
        .translated_by(Vec3::new(0.0, 0.0, -0.45));
    let _ = sphere.merge(&back);
    sphere
}

fn spawn_scene(world: &mut World) -> Scene {
    let layers = RenderLayers::layer(ATLAS_LAYER);
    let side = ATLAS_TILES * TILE_PX * 2;
    let image = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            side,
            side,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(1.0, 1.0).mesh().build());
    let sphere = world.resource_mut::<Assets<Mesh>>().add(sphere_tile_mesh());
    let camera = world
        .spawn((
            Camera3d::default(),
            Camera {
                // Before the cameras of the game, the UI and the material preview.
                order: -110,
                clear_color: ClearColorConfig::Custom(
                    world
                        .get_resource::<crate::preview::PreviewStyle>()
                        .copied()
                        .unwrap_or_default()
                        .clear,
                ),
                is_active: false,
                viewport: Some(Viewport {
                    physical_position: UVec2::ZERO,
                    physical_size: UVec2::splat(ATLAS_TILES * TILE_PX),
                    ..default()
                }),
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget {
                handle: image.clone(),
                scale_factor: 1.0,
            }),
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::Fixed {
                    width: ATLAS_TILES as f32,
                    height: ATLAS_TILES as f32,
                },
                ..OrthographicProjection::default_3d()
            }),
            Msaa::Off,
            DebandDither::Disabled,
            Tonemapping::None,
            prism_compute::NoPrismViewJobs,
            layers,
            // Tile `k` is centered on `(k % 8 + 0.5, 7.5 - k / 8)`: the camera looks at the middle.
            Transform::from_xyz(ATLAS_TILES as f32 * 0.5, ATLAS_TILES as f32 * 0.5, 10.0),
            Name::new("prism_inspector: thumbnail atlas camera"),
        ))
        .id();
    Scene {
        camera,
        image,
        quad,
        sphere,
        tiles: Vec::new(),
    }
}

/// Despawns the tiles and turns the camera off: what a closed canvas costs.
fn teardown(world: &mut World, p: &mut GraphPreviews) {
    p.drawing = None;
    if let Some(scene) = &mut p.scene {
        for (e, ..) in scene.tiles.drain(..) {
            if let Ok(ent) = world.get_entity_mut(e) {
                ent.despawn();
            }
        }
        if let Some(mut c) = world.get_mut::<Camera>(scene.camera)
            && c.is_active
        {
            c.is_active = false;
        }
    }
    p.stats.tiles = 0;
    p.tiles_rev += 1;
    p.tiles_key = None;
    if !p.drawn.is_empty() {
        p.drawn.clear();
        p.drawn_rev += 1;
    }
}

/// Turns the atlas camera off and stops the drawing, keeping the tiles, the atlas image and what
/// was drawn: what a closed canvas costs (nothing), and what makes coming back free.
fn suspend(world: &mut World, p: &mut GraphPreviews) {
    p.drawing = None;
    if let Some(scene) = &p.scene
        && let Some(mut c) = world.get_mut::<Camera>(scene.camera)
        && c.is_active
    {
        c.is_active = false;
    }
}

// ---------------------------------------------------------------------------
// The material
// ---------------------------------------------------------------------------

fn text_key(text: &str) -> u64 {
    prism_nodes::text_key(text)
}

/// The dynamic material that follows `path` (a `.pgraph` loaded as a material, or a `.mat.ron` with
/// `graph:`), if there is one. A preview material is not one.
fn live_material(
    world: &World,
    path: &str,
) -> Option<(AssetId<DynamicSurfaceMaterial>, DynamicSurfaceMaterial)> {
    world
        .get_resource::<Assets<DynamicSurfaceMaterial>>()?
        .iter()
        .find(|(_, m)| m.def().shader == path)
        .map(|(id, m)| (id, m.clone()))
}

/// The values of `src` into `dst`, by name (what does not exist in `dst`, or does not fit, is
/// left), and the light. `true` if anything changed.
fn sync_values(
    dst: &mut DynamicSurfaceMaterial,
    src: &DynamicSurfaceMaterial,
    light: Vec3,
) -> bool {
    use prism_asset::Changed;
    let mut changed = false;
    for (name, section, value) in src.read() {
        if name == PREVIEW_LIGHT_PARAM || matches!(section, prism_asset::Section::Root) {
            continue;
        }
        if let Ok(Changed::Yes) = dst.set(&name, value) {
            changed = true;
        }
    }
    if let Ok(Changed::Yes) = dst.set(PREVIEW_LIGHT_PARAM, MatValue::Vec3(light)) {
        changed = true;
    }
    changed
}

/// The material a graph's seed describes (its layout and defaults), as the loader builds it.
fn seed_material(seed: &GraphSeed) -> Option<DynamicSurfaceMaterial> {
    let chain = [prism_asset::chain::ChainFile {
        path: bevy::asset::AssetPath::from(seed.path.clone()),
        src: format!("( graph: {:?} )", seed.path),
    }];
    build_dynamic_with_graph(&chain, &mut |_| Handle::default(), seed).ok()
}

/// Puts the text and the layout of a preview into the app: registers them first (so the module's
/// events and the material's reach the renderer together) and then adds or replaces the asset.
/// `true` if the text or the layout changed (the tiles must be drawn again).
fn install(
    world: &mut World,
    slot: &mut PreviewMat,
    wesl: &str,
    mut material: DynamicSurfaceMaterial,
    text_changes: &mut u64,
) -> Result<bool, String> {
    let def = material.def().clone();
    let key = text_key(wesl);
    let text_new = slot.text != key;
    let def_new = slot.def != def.id();
    if !text_new && !def_new && slot.handle.is_some() {
        return Ok(false);
    }
    register_preview(world, &def, wesl)?;
    if text_new {
        *text_changes += 1;
    }
    slot.text = key;
    slot.def = def.id();
    match slot.handle.clone() {
        // Same layout: only the text changed; the material (and its values) stay.
        Some(_) if !def_new => {}
        Some(h) => {
            if let Some(mut a) = world
                .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                .get_mut(&h)
            {
                std::mem::swap(&mut *a, &mut material);
            }
            slot.seen.clear();
        }
        None => {
            let h = world
                .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                .add(material);
            slot.handle = Some(h);
            slot.seen.clear();
        }
    }
    Ok(true)
}

/// Copies the values of the source material into the preview material when they changed.
fn sync_preview(
    world: &mut World,
    slot: &mut PreviewMat,
    src: &DynamicSurfaceMaterial,
    light: Vec3,
) -> bool {
    let Some(h) = slot.handle.clone() else {
        return false;
    };
    let now: Vec<(String, MatValue)> = src.read().into_iter().map(|(n, _, v)| (n, v)).collect();
    if slot.seen == now && slot.light == Some(light) {
        return false;
    }
    let mut assets = world.resource_mut::<Assets<DynamicSurfaceMaterial>>();
    let Some(mut m) = assets.get_mut(&h) else {
        return false;
    };
    let changed = sync_values(&mut m, src, light);
    slot.seen = now;
    slot.light = Some(light);
    changed
}

// ---------------------------------------------------------------------------
// The update
// ---------------------------------------------------------------------------

/// What the thumbnails need from the open session.
struct Open {
    path: String,
    revision: u64,
    graph: prism_nodes::Graph,
}

/// The open graph, from the cache while its revision is the one that was cloned.
fn session_info(editor: &GraphEditor, cache: &mut Option<Arc<Open>>) -> Option<Arc<Open>> {
    let s = editor.current()?;
    if let Some(o) = cache
        && o.path == s.path
        && o.revision == s.revision
    {
        return Some(o.clone());
    }
    let open = Arc::new(Open {
        path: s.path.clone(),
        revision: s.revision,
        graph: s.graph.clone(),
    });
    *cache = Some(open.clone());
    Some(open)
}

/// Why a graph has no thumbnails, if it has none.
fn unsupported(graph: &prism_nodes::Graph) -> Option<String> {
    match (&graph.kind, &graph.host) {
        (Kind::Post, _) => Some(
            "no thumbnails for a post graph: its nodes work on the pixel of a camera image, not on a surface (a synthetic source is a later bead)"
                .into(),
        ),
        (Kind::Particle { .. }, _) => Some(
            "no thumbnails for a particle graph: its nodes work on the state of a particle, which has no picture of its own"
                .into(),
        ),
        (_, Some(host)) => Some(format!(
            "no thumbnails: this graph has the typed host `{host}`, which owns its layout"
        )),
        (Kind::Subgraph { .. }, _) => {
            Some("no thumbnails for a subgraph on its own: open a material that calls it".into())
        }
        (Kind::Light, _) => Some(
            "no thumbnails for a light graph on its own: its nodes preview through the material that uses it"
                .into(),
        ),
        _ => None,
    }
}

/// The nodes that may have a tile, in priority order: in view, with their eye open, at most `cap`.
/// What the tiles and the wanted list depend on: when it is the same as the frame before, so is
/// the answer.
fn state_key(p: &GraphPreviews, open: &Open) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        open.path.as_str(),
        open.revision,
        p.generation,
        p.view_gen,
        p.cap,
        p.stats.compiles,
    )
        .hash(&mut h);
    h.finish()
}

fn wanted(p: &GraphPreviews, open: &Open) -> Arc<Vec<String>> {
    let key = state_key(p, open);
    {
        let cache = p
            .wanted_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((k, v)) = cache.as_ref()
            && *k == key
        {
            return v.clone();
        }
    }
    let v = Arc::new(compute_wanted(p, open));
    *p.wanted_cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((key, v.clone()));
    v
}

fn compute_wanted(p: &GraphPreviews, open: &Open) -> Vec<String> {
    // The request is as long as the atlas: a node with no picture by design takes a tag and no
    // tile, so the budget (`cap`) is counted over the nodes that turn out ready (`place_tiles`).
    in_view_with_eye(p, open)
        .into_iter()
        .take(MAX_TILES)
        .collect()
}

/// The nodes in view with their eye open, in priority order, however many (what `wanted` takes
/// the first `MAX_TILES` of).
fn in_view_with_eye(p: &GraphPreviews, open: &Open) -> Vec<String> {
    let Some(g) = p.graphs.get(&open.path) else {
        return Vec::new();
    };
    g.in_view
        .iter()
        .filter(|id| {
            open.graph
                .node(id)
                .is_some_and(|n| p.eye(&open.path, &open.graph, n))
        })
        .cloned()
        .collect()
}

/// Gives each wanted node a tag: the one it had before when it is free (so a tag stays with its
/// node while panning), else the first free one. A free tag is an empty id (no node, no case).
fn assign(previous: &[String], wanted: &[String]) -> Vec<String> {
    let len = wanted.len().max(previous.len()).min(MAX_TILES);
    let mut slots: Vec<String> = vec![String::new(); len];
    let want: BTreeSet<&String> = wanted.iter().collect();
    for (i, id) in previous.iter().enumerate() {
        if i < len && want.contains(id) {
            slots[i] = id.clone();
        }
    }
    for id in wanted {
        if slots.iter().any(|s| s == id) {
            continue;
        }
        match slots.iter_mut().find(|s| s.is_empty()) {
            Some(s) => *s = id.clone(),
            None => slots.push(id.clone()),
        }
    }
    slots
}

/// The graph's own defaults as a material (when nothing follows the graph).
fn session_seed_material(world: &World, env: &EditEnv) -> Option<DynamicSurfaceMaterial> {
    let session = world.resource::<GraphEditor>().current()?;
    seed_material(&session.material_seed(env)?)
}

/// The values to preview with: the material that follows the graph, else the graph's defaults.
fn source_material(world: &World, open: &Open, env: &EditEnv) -> Option<DynamicSurfaceMaterial> {
    match live_material(world, &open.path) {
        Some((_, m)) => Some(m),
        None => session_seed_material(world, env),
    }
}

fn thumbnails(world: &mut World, p: &mut GraphPreviews, open: &Open, env: &EditEnv, now: f32) {
    p.import_looks(&open.path, &open.graph);
    if let Some(why) = unsupported(&open.graph) {
        p.status = ThumbStatus::Unsupported(why);
        teardown(world, p);
        return;
    }
    let want = wanted(p, open);
    // A different graph starts over; the same graph waits for the view and the text to settle.
    let new_graph = p.compiled_for.as_ref().map(|c| &c.0) != Some(&open.path);
    // Back from a closed canvas (the status went Off but the tiles stayed): the same graph's
    // pictures are what the boxes show again.
    let have_tiles = p.compiled.as_ref().is_some_and(|c| c.path == open.path);
    if (new_graph || have_tiles)
        && matches!(p.status, ThumbStatus::Unsupported(_) | ThumbStatus::Off)
    {
        p.status = ThumbStatus::On;
    }
    // The pictures are older than the graph while the session's compiled text is not the one the
    // atlas was compiled for (a structural edit the debounce has not caught up with).
    let session_key = world
        .resource::<GraphEditor>()
        .current()
        .and_then(|s| s.key);
    let stale = have_tiles
        && p.compiled_key.is_some()
        && session_key.is_some()
        && p.compiled_key != session_key;
    if stale != p.stale {
        p.stale = stale;
    }
    if p.seen_rev.as_ref().map(|r| (&r.0, r.1)) != Some((&open.path, open.revision)) {
        p.seen_rev = Some((open.path.clone(), open.revision, now));
    }
    let known: BTreeSet<&String> = p
        .compiled
        .as_ref()
        .filter(|c| c.path == open.path)
        .map(|c| c.ids.iter().collect())
        .unwrap_or_default();
    let missing = want.iter().any(|id| !known.contains(id));
    if missing {
        if p.seen_ids.as_ref().map(|s| &s.0) != Some(&*want) {
            p.seen_ids = Some((want.to_vec(), now));
        }
    } else {
        p.seen_ids = None;
    }
    let rev_stale = p
        .compiled_for
        .as_ref()
        .is_none_or(|c| c.0 != open.path || c.1 != open.revision);
    let rev_quiet = p
        .seen_rev
        .as_ref()
        .is_some_and(|r| now - r.2 >= p.debounce_secs);
    let ids_quiet = p
        .seen_ids
        .as_ref()
        .is_some_and(|s| now - s.1 >= p.debounce_secs);
    let compile_now = !want.is_empty()
        && ((rev_stale && (rev_quiet || new_graph)) || (missing && (ids_quiet || new_graph)));
    if compile_now {
        let ids = assign(&p.last_assigned, &want);
        compile_atlas(world, p, open, env, ids, now);
    }

    // The values: the live material's (or the graph's defaults) into the preview's.
    if p.atlas.handle.is_none() {
        teardown(world, p);
        return;
    }
    let light = light_dir(p.light);
    if let Some(src) = source_material(world, open, env) {
        let mut atlas = std::mem::take(&mut p.atlas);
        if sync_preview(world, &mut atlas, &src, light) {
            p.redraw(now);
        }
        p.atlas = atlas;
    }
    update_tiles(world, p, open, now);
}

fn compile_atlas(
    world: &mut World,
    p: &mut GraphPreviews,
    open: &Open,
    env: &EditEnv,
    ids: Vec<String>,
    now: f32,
) {
    let Some(session) = world.resource::<GraphEditor>().current() else {
        return;
    };
    let compiled = session.compile_preview(env, Mode::Preview(ids.clone()), true);
    let seed = session.material_seed(env);
    let session_key = session.key;
    p.stats.compiles += 1;
    p.compiled_for = Some((open.path.clone(), open.revision));
    p.compiled_key = session_key;
    if !compiled.ok() {
        let msg = compiled
            .errors()
            .next()
            .map_or_else(|| "the graph has errors".to_string(), |d| d.message.clone());
        p.status = ThumbStatus::Error(msg);
        return;
    }
    let Some(seed) = seed else {
        p.status = ThumbStatus::Unsupported(
            "no thumbnails: the graph does not define a material layout".into(),
        );
        return;
    };
    let Some(base) = seed_material(&seed) else {
        p.status = ThumbStatus::Error("the graph's material could not be built".into());
        return;
    };
    let m = base.as_preview(DynamicSurfaceDef::PREVIEW_SUFFIX, Some(PREVIEW_LIGHT_PARAM));
    let mut atlas = std::mem::take(&mut p.atlas);
    let mut changes = 0;
    let r = install(world, &mut atlas, &compiled.wesl, m, &mut changes);
    p.atlas = atlas;
    p.stats.text_changes += changes;
    match r {
        Ok(changed) => {
            if changed {
                p.redraw(now);
            }
            p.status = ThumbStatus::On;
        }
        Err(e) => {
            p.status = ThumbStatus::Error(e);
            return;
        }
    }
    p.last_assigned = ids.clone();
    p.compiled = Some(AtlasCompile {
        path: open.path.clone(),
        ids,
        previews: compiled.previews,
    });
    p.seen_ids = None;
}

fn update_tiles(world: &mut World, p: &mut GraphPreviews, open: &Open, now: f32) {
    let Some(handle) = p.atlas.handle.clone() else {
        return;
    };
    if p.scene.is_none() {
        p.scene = Some(spawn_scene(world));
    }
    let key = state_key(p, open);
    if p.tiles_key != Some(key) {
        p.tiles_key = Some(key);
        place_tiles(world, p, open, &handle, now);
    }
    let camera = p.scene.as_ref().expect("scene").camera;
    // The camera: on after a change until the tiles are drawn with a ready pipeline, then for a few
    // frames more, then left alone.
    let tiles: Vec<Entity> = p
        .scene
        .as_ref()
        .expect("scene")
        .tiles
        .iter()
        .map(|t| t.0)
        .collect();
    let any_tiles = !tiles.is_empty();
    p.probe.watch(camera, tiles);
    let on = any_tiles && (p.drawing.is_some() || p.continuous);
    if let Some(mut c) = world.get_mut::<Camera>(camera)
        && c.is_active != on
    {
        c.is_active = on;
    }
    if !any_tiles {
        p.drawing = None;
    } else if on {
        p.stats.draws += 1;
        advance_drawing(p, now);
    }
}

/// Spawns the tiles the atlas shows now (and takes down the ones it no longer does): the shape and
/// the size of each, the tile resolution of the atlas. Called when what they depend on changed.
fn place_tiles(
    world: &mut World,
    p: &mut GraphPreviews,
    open: &Open,
    handle: &Handle<DynamicSurfaceMaterial>,
    now: f32,
) {
    let want = wanted(p, open);
    // The tiles: the first `cap` ready nodes of the request, in priority order (the previews are
    // in tag order, which keeps a tag with its node while panning, not in priority order).
    let want_tiles: Vec<(String, u32, ThumbShape, ThumbSize)> =
        match p.compiled.as_ref().filter(|c| c.path == open.path) {
            Some(c) => want
                .iter()
                .filter_map(|id| c.previews.iter().find(|pv| pv.node == *id && pv.ready()))
                .take(p.cap.clamp(1, MAX_TILES))
                .map(|pv| {
                    let chain = match &pv.state {
                        PreviewState::Ready { chain, .. } => *chain,
                        PreviewState::Unavailable(_) => PreviewChain::Surface,
                    };
                    let shape = open.graph.node(&pv.node).map_or(ThumbShape::Quad, |n| {
                        p.shape(&open.path, &open.graph, n, chain)
                    });
                    (pv.node.clone(), pv.tag, shape, p.size(&open.path, &pv.node))
                })
                .collect(),
            None => Vec::new(),
        };
    // The nodes that could have a picture and have no tile: ready ones beyond the cap, and the
    // ones in view that did not fit in the request.
    let over: BTreeSet<String> = match p.compiled.as_ref().filter(|c| c.path == open.path) {
        Some(c) => {
            let tiled: BTreeSet<&String> = want_tiles.iter().map(|t| &t.0).collect();
            let known: BTreeSet<&String> = c.previews.iter().map(|pv| &pv.node).collect();
            let ready_beyond = want
                .iter()
                .filter(|id| {
                    c.previews.iter().any(|pv| pv.node == **id && pv.ready()) && !tiled.contains(id)
                })
                .cloned();
            let outside = in_view_with_eye(p, open)
                .into_iter()
                .filter(|id| !want.contains(id) && !known.contains(id));
            ready_beyond.chain(outside).collect()
        }
        None => BTreeSet::new(),
    };
    if over != p.over_budget {
        p.over_budget = over;
        p.generation += 1;
    }
    // A large thumbnail needs a 128 px tile for the whole atlas.
    let tile_px = if want_tiles.iter().any(|t| t.3 == ThumbSize::Large) {
        TILE_PX * 2
    } else {
        TILE_PX
    };
    let scene = p.scene.as_mut().expect("spawned above");
    let current: Vec<(String, u32, ThumbShape)> = scene
        .tiles
        .iter()
        .map(|(_, n, t, s)| (n.clone(), *t, *s))
        .collect();
    let wanted_now: Vec<(String, u32, ThumbShape)> = want_tiles
        .iter()
        .map(|(n, t, s, _)| (n.clone(), *t, *s))
        .collect();
    let tiles_changed = current != wanted_now;
    if tiles_changed {
        // A tile that stays (same node, tag and shape) stays drawn; a new one is not yet.
        let kept: BTreeSet<(String, u32)> = current
            .iter()
            .filter(|c| wanted_now.contains(c))
            .map(|(n, t, _)| (n.clone(), *t))
            .collect();
        let before = p.drawn.len();
        p.drawn.retain(|k| kept.contains(k));
        if p.drawn.len() != before {
            p.drawn_rev += 1;
        }
        let scene = p.scene.as_mut().expect("spawned above");
        for (e, ..) in scene.tiles.drain(..) {
            if let Ok(ent) = world.get_entity_mut(e) {
                ent.despawn();
            }
        }
        let layers = RenderLayers::layer(ATLAS_LAYER);
        for (node, tag, shape, _) in &want_tiles {
            let n = ATLAS_TILES;
            let center = Vec3::new(
                (tag % n) as f32 + 0.5,
                n as f32 - 0.5 - (tag / n) as f32,
                0.0,
            );
            let mesh = match shape {
                ThumbShape::Quad => scene.quad.clone(),
                ThumbShape::Sphere => scene.sphere.clone(),
            };
            let e = world
                .spawn((
                    Mesh3d(mesh),
                    DynamicMaterial3d(handle.clone()),
                    MeshTag::new(*tag),
                    Transform::from_translation(center),
                    layers.clone(),
                    Name::new(format!("prism_inspector: thumbnail `{node}`")),
                ))
                .id();
            scene.tiles.push((e, node.clone(), *tag, *shape));
        }
        p.stats.tiles = scene.tiles.len();
        p.tiles_rev += 1;
        p.redraw(now);
    }
    let camera = p.scene.as_ref().expect("scene").camera;
    if tile_px != p.tile_px {
        p.tile_px = tile_px;
        p.redraw(now);
        if let Some(mut c) = world.get_mut::<Camera>(camera) {
            c.viewport = Some(Viewport {
                physical_position: UVec2::ZERO,
                physical_size: UVec2::splat(ATLAS_TILES * tile_px),
                ..default()
            });
        }
    }
}

/// One frame of the atlas camera being on: counts it, notices when the tiles are drawable, and
/// ends the drawing when it has settled, or when the safety cap says the tiles will not come.
fn advance_drawing(p: &mut GraphPreviews, now: f32) {
    let streak = p.probe.streak();
    let headless = p.probe.headless();
    let graph = p.atlas_graph();
    let Some(d) = p.drawing.as_mut() else {
        return;
    };
    d.frames += 1;
    if d.settled.is_none() && (headless || (streak >= READY_STREAK && d.frames >= MIN_DRAW_FRAMES))
    {
        d.settled = Some(0);
    }
    if let Some(s) = d.settled.as_mut() {
        let first = *s == 0;
        *s += 1;
        if *s >= SETTLE_FRAMES {
            p.drawing = None;
        }
        if first {
            // Drawn with a ready pipeline: the tiles that are placed are pictures now.
            let now_drawn: BTreeSet<(String, u32)> = p
                .scene
                .as_ref()
                .map(|s| s.tiles.iter().map(|(_, n, t, _)| (n.clone(), *t)).collect())
                .unwrap_or_default();
            if now_drawn != p.drawn {
                p.drawn = now_drawn;
                p.drawn_rev += 1;
            }
        }
        return;
    }
    if now - d.since >= READY_TIMEOUT_SECS {
        warn!(
            "prism_inspector: the node thumbnails were not drawable after {READY_TIMEOUT_SECS} s \
             ({} frames; {} consecutive frames with every tile's pipeline ready): the atlas camera \
             is switched off and the thumbnails stay as they are until the graph changes. Look for \
             a shader or pipeline error of the preview of `{graph}`, or a texture that never \
             loads.",
            d.frames, streak
        );
        p.drawing = None;
        p.stats.timeouts += 1;
    }
}

/// The material the material sphere shows for the open graph: the live one, else one that follows
/// the graph (made on first need, and kept in step by `ApplyGraph` like any other).
fn own_material(
    world: &mut World,
    p: &mut GraphPreviews,
    open: &Open,
    env: &EditEnv,
) -> Option<UntypedAssetId> {
    if let Some((id, _)) = live_material(world, &open.path) {
        return Some(id.untyped());
    }
    if let Some(h) = p.own.get(&open.path) {
        return Some(h.id().untyped());
    }
    let seed = world
        .resource::<GraphEditor>()
        .current()?
        .material_seed(env)?;
    let m = seed_material(&seed)?;
    let h = world
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .add(m);
    let id = h.id().untyped();
    p.own.insert(open.path.clone(), h);
    Some(id)
}

fn sphere(world: &mut World, p: &mut GraphPreviews, open: Option<&Open>, env: &EditEnv, now: f32) {
    let Some(open) = open else {
        p.sphere = None;
        return;
    };
    if open.graph.host.is_some() || !matches!(open.graph.kind, Kind::Surface) {
        // A typed host previews through the host's material (the Materials panel).
        p.sphere = None;
        p.sphere_error = p
            .sphere_node
            .is_some()
            .then(|| "a node preview needs a graph that owns its material".to_string());
        return;
    }
    let base = own_material(world, p, open, env);
    let Some(node) = p.sphere_node.clone() else {
        p.sphere = base;
        p.sphere_error = None;
        p.node_compiled_for = None;
        return;
    };
    let key = (open.path.clone(), node.clone(), open.revision);
    if p.node_seen.as_ref().map(|s| (&s.0, &s.1, s.2)) != Some((&key.0, &key.1, key.2)) {
        p.node_seen = Some((key.0.clone(), key.1.clone(), key.2, now));
    }
    let quiet = p
        .node_seen
        .as_ref()
        .is_some_and(|s| now - s.3 >= p.debounce_secs);
    let same_node = p
        .node_compiled_for
        .as_ref()
        .is_some_and(|c| c.0 == key.0 && c.1 == key.1);
    if p.node_compiled_for.as_ref() != Some(&key) && (quiet || !same_node) {
        let Some(session) = world.resource::<GraphEditor>().current() else {
            return;
        };
        let compiled = session.compile_preview(env, Mode::PreviewNode(node.clone()), true);
        let seed = session.material_seed(env);
        p.stats.node_compiles += 1;
        p.node_compiled_for = Some(key);
        if !compiled.ok() {
            p.sphere_error = compiled.errors().next().map(|d| d.message.clone());
        } else if let Some(base_m) = seed.as_ref().and_then(seed_material) {
            p.sphere_error = None;
            let m = base_m.as_preview(
                DynamicSurfaceDef::NODE_PREVIEW_SUFFIX,
                Some(PREVIEW_LIGHT_PARAM),
            );
            let mut slot = std::mem::take(&mut p.node_mat);
            let mut n = 0;
            if let Err(e) = install(world, &mut slot, &compiled.wesl, m, &mut n) {
                p.sphere_error = Some(e);
            }
            p.node_mat = slot;
        }
    }
    // Values follow the live material.
    let light = light_dir(p.light);
    if let Some(src) = source_material(world, open, env) {
        let mut slot = std::mem::take(&mut p.node_mat);
        sync_preview(world, &mut slot, &src, light);
        p.node_mat = slot;
    }
    p.sphere = match (&p.sphere_error, &p.node_mat.handle) {
        (None, Some(h)) => Some(h.id().untyped()),
        _ => base,
    };
}

/// Runs the previews every frame: applies the commands, and does nothing else unless the canvas
/// is open (and the thumbnails on) or the Nodes tab wants its sphere.
pub(crate) fn update_previews(world: &mut World) {
    let cmds: Vec<PreviewCommand> = world
        .get_resource_mut::<Messages<PreviewCommand>>()
        .map(|mut m| m.drain().collect())
        .unwrap_or_default();
    let Some(mut p) = world.remove_resource::<GraphPreviews>() else {
        return;
    };
    for c in cmds {
        p.apply(c);
    }
    let wants_thumbs = p.enabled && p.active;
    let sphere_wanted = p.sphere_wanted || p.sphere_node.is_some();
    let have_session = world
        .get_resource::<GraphEditor>()
        .is_some_and(|e| e.current().is_some());
    if !have_session || !(wants_thumbs || sphere_wanted) {
        // A closed canvas (or another tab) does not draw and does not compile, but it keeps the
        // tiles and the atlas: coming back shows the pictures at once. Only the switch being off
        // or no graph being open frees them.
        if !have_session || !p.enabled {
            if p.scene.as_ref().is_some_and(|s| !s.tiles.is_empty()) || p.drawing.is_some() {
                teardown(world, &mut p);
            }
        } else {
            suspend(world, &mut p);
        }
        p.status = ThumbStatus::Off;
        if !have_session {
            p.sphere = None;
        }
        p.bump_if_changed();
        world.insert_resource(p);
        return;
    }
    let open = session_info(world.resource::<GraphEditor>(), &mut p.open_cache);
    // The file's choices (the main preview's too) are read the first time a graph is open, shown
    // or not.
    if let Some(o) = open.as_deref() {
        p.import_looks(&o.path, &o.graph);
    }
    let now = world.resource::<GraphEditor>().clock;
    let env = {
        let editor = world.resource::<GraphEditor>();
        let default_index = PgraphIndex::default();
        let index = world
            .get_resource::<PgraphIndex>()
            .unwrap_or(&default_index);
        edit_env(editor, index, world.get_resource::<NodeLibrary>())
    };
    if let Some(open) = open.as_deref() {
        if wants_thumbs {
            thumbnails(world, &mut p, open, &env, now);
        } else if !p.enabled {
            if p.scene.as_ref().is_some_and(|s| !s.tiles.is_empty()) {
                teardown(world, &mut p);
            }
            p.status = ThumbStatus::Off;
        } else {
            suspend(world, &mut p);
            p.status = ThumbStatus::Off;
        }
    }
    if sphere_wanted {
        sphere(world, &mut p, open.as_deref(), &env, now);
    }
    p.bump_if_changed();
    world.insert_resource(p);
}

/// Registers the previews (added with the graph editor).
pub(crate) fn build(app: &mut App) {
    app.init_resource::<GraphPreviews>()
        .add_message::<PreviewCommand>();
    let probe = app.world().resource::<GraphPreviews>().probe.clone();
    match app.get_sub_app_mut(RenderApp) {
        Some(render) => {
            render
                .insert_resource(probe)
                .add_systems(Render, probe_atlas.in_set(RenderSystems::Cleanup));
        }
        None => probe.0.headless.store(true, Ordering::Relaxed),
    }
}
