//! GPU dependency graph (proposal §8): the order of a frame's GPU work is derived from the
//! **resources** each node reads and writes, not from the scheduler's incidental order.
//!
//! This crate is pure logic (no GPU), testable on the CPU:
//!
//! - [`GpuNode`]: a node (kernel dispatch, user render system, consumer) with its declared
//!   accesses ([`GpuResource`] + [`Access`]), explicit or inferred stage ([`GpuStage`]),
//!   [`Scope`], explicit order and label constraints ([`GpuOrder`]).
//! - [`PrismGraph::build`]: per-resource RAW/WAR/WAW edges, stage inference ("as late as possible
//!   before the first consumer"), topological order per stage (ties: `JobOrder`, then spawn
//!   order), grouping of independent dispatches into one compute pass, cycle/ambiguity
//!   diagnostics with the full path ([`GraphDiagnostic`]) and a DOT dump
//!   ([`PrismGraph::to_dot`]).
//!
//! Every frame, `prism_compute` builds the nodes from the jobs and the `add_prism_render_system`
//! systems, stores the result as the [`PrismGraph`] resource in the main world (for the
//! inspector) and executes the computed order in the render world.
//!
//! ```
//! use prism_graph::*;
//! # use bevy::asset::AssetId;
//! # let a = GpuResource::Buffer(AssetId::default());
//! // The consumer was created before the producer, but reads what it writes.
//! let nodes = vec![
//!     GpuNode::new("consume", NodeKind::Dispatch).seq(0).reads(a),
//!     GpuNode::new("produce", NodeKind::Dispatch).seq(1).writes(a),
//! ];
//! let g = PrismGraph::build(nodes, &GraphSettings::default());
//! assert_eq!(g.stage_order(GpuStage::FrameStart), &[1, 0]);
//! ```

#![warn(missing_docs)]

mod diagnostic;
mod graph;

use std::borrow::Cow;

use bevy::asset::{AssetId, Handle};
use bevy::ecs::component::Component;
use bevy::ecs::reflect::ReflectComponent;
use bevy::image::Image;
use bevy::reflect::prelude::{Reflect, ReflectDefault};
use prism_bevy_compat::render::ShaderBuffer;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};

pub use diagnostic::{GraphDiagnostic, GraphSeverity};
pub use graph::{
    AmbiguityPolicy, EdgeKind, GpuNode, GraphEdge, GraphSettings, NodeKind, NodePlan, PrismGraph,
};

/// Code of cycle diagnostics.
pub const GPU_CYCLE: &str = "prism::gpu_cycle";
/// Code of ambiguous-write diagnostics.
pub const GPU_AMBIGUITY: &str = "prism::gpu_ambiguity";
/// Code of unknown-label diagnostics in [`GpuOrder`].
pub const GPU_UNKNOWN_LABEL: &str = "prism::gpu_unknown_label";
/// Code of stage diagnostics (e.g. a global node with no valid stage).
pub const GPU_STAGE: &str = "prism::gpu_stage";

/// Where in the render frame a node runs (mapping from `docs/phase-0.md` §3.2).
///
/// | Stage | Schedule | Ordering (strong edges) | Runs |
/// |---|---|---|---|
/// | `FrameStart` | `RenderGraph` | `.before(camera_driver)` | 1×/frame |
/// | `BeforePrepass` | `Core3d`/`Core2d` | `.before(Prepass)` | 1×/camera |
/// | `AfterPrepass` | `Core3d`/`Core2d` | `.after(Prepass).before(MainPass)` | 1×/camera |
/// | `AfterMainPass` | `Core3d`/`Core2d` | `.after(MainPass).before(EarlyPostProcess)` | 1×/camera |
/// | `PostProcess` | `Core3d`/`Core2d` | `.in_set(PostProcess).before(tonemapping)` | 1×/camera |
/// | `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(Render)` | 1×/frame |
///
/// Without the component, the stage is **inferred** by the graph: as late as possible before the
/// first consumer (see [`PrismGraph::build`]); with no consumer, `FrameStart`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Reflect)]
#[reflect(Component, Default)]
pub enum GpuStage {
    /// Before all cameras.
    #[default]
    FrameStart,
    /// Per camera, before the prepass.
    BeforePrepass,
    /// Per camera, between the prepass and the main pass.
    AfterPrepass,
    /// Per camera, between the main pass and post-processing.
    AfterMainPass,
    /// Per camera, in post-processing (before tonemapping).
    PostProcess,
    /// After all cameras, before the submit.
    FrameEnd,
}

impl GpuStage {
    /// All stages, in frame order.
    pub const ALL: [GpuStage; 6] = [
        GpuStage::FrameStart,
        GpuStage::BeforePrepass,
        GpuStage::AfterPrepass,
        GpuStage::AfterMainPass,
        GpuStage::PostProcess,
        GpuStage::FrameEnd,
    ];

    /// `true` for the stages that run once per camera.
    pub fn is_per_view(self) -> bool {
        !matches!(self, GpuStage::FrameStart | GpuStage::FrameEnd)
    }

    /// Position in the frame (`0..6`).
    pub fn index(self) -> usize {
        self as usize
    }

    /// Stage by position.
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// Stage name (`"FrameStart"`).
    pub fn name(self) -> &'static str {
        match self {
            GpuStage::FrameStart => "FrameStart",
            GpuStage::BeforePrepass => "BeforePrepass",
            GpuStage::AfterPrepass => "AfterPrepass",
            GpuStage::AfterMainPass => "AfterMainPass",
            GpuStage::PostProcess => "PostProcess",
            GpuStage::FrameEnd => "FrameEnd",
        }
    }
}

/// How many times per frame a node runs (proposal §7.3). Only used for stage **inference**: a
/// `Global` node without a stage goes to `FrameStart`/`FrameEnd`, a `PerView` one to a per-camera
/// stage. An explicit stage always wins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Once per frame.
    #[default]
    Global,
    /// Once per camera (the node receives the view; e.g. kernels with `#[view]`).
    PerView,
}

/// Declared access to a GPU resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    /// Read only.
    Read,
    /// Write only (overwrites without reading).
    Write,
    /// Read and write.
    ReadWrite,
}

impl Access {
    /// Reads the resource.
    pub fn reads(self) -> bool {
        !matches!(self, Access::Write)
    }

    /// Writes the resource.
    pub fn writes(self) -> bool {
        !matches!(self, Access::Read)
    }

    /// Union of two accesses to the same resource.
    pub fn union(self, other: Access) -> Access {
        if self == other {
            self
        } else if !self.writes() && !other.writes() {
            Access::Read
        } else if !self.reads() && !other.reads() {
            Access::Write
        } else {
            Access::ReadWrite
        }
    }
}

/// A GPU resource tracked by the graph: buffers by `AssetId<ShaderBuffer>`, images by
/// `AssetId<Image>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GpuResource {
    /// Buffer (`GpuBuffer<T>`/`ShaderBuffer`).
    Buffer(AssetId<ShaderBuffer>),
    /// Image/texture (`GpuTexture`/`Handle<Image>`).
    Image(AssetId<Image>),
}

impl GpuResource {
    /// Short name for diagnostics and DOT (`buf3`, `img7v1`).
    pub fn short_name(&self) -> String {
        let (prefix, dbg) = match self {
            GpuResource::Buffer(id) => ("buf", format!("{id:?}")),
            GpuResource::Image(id) => ("img", format!("{id:?}")),
        };
        let num = |key: &str| -> Option<u64> {
            let start = dbg.find(key)? + key.len();
            let digits: String = dbg[start..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        };
        match (num("index: "), num("generation: ")) {
            (Some(i), Some(0)) => format!("{prefix}{i}"),
            (Some(i), Some(g)) => format!("{prefix}{i}v{g}"),
            _ => {
                // AssetId::Uuid: first 8 hex digits.
                let hex: Vec<char> = dbg.chars().filter(char::is_ascii_hexdigit).collect();
                let hex: String = hex[hex.len().saturating_sub(8)..].iter().collect();
                format!("{prefix}:{hex}")
            }
        }
    }
}

impl<T: GpuType> From<&GpuBuffer<T>> for GpuResource {
    fn from(b: &GpuBuffer<T>) -> Self {
        GpuResource::Buffer(b.id())
    }
}

impl From<&GpuTexture> for GpuResource {
    fn from(t: &GpuTexture) -> Self {
        GpuResource::Image(t.0.id())
    }
}

impl From<&Handle<Image>> for GpuResource {
    fn from(h: &Handle<Image>) -> Self {
        GpuResource::Image(h.id())
    }
}

impl From<&Handle<ShaderBuffer>> for GpuResource {
    fn from(h: &Handle<ShaderBuffer>) -> Self {
        GpuResource::Buffer(h.id())
    }
}

impl From<AssetId<ShaderBuffer>> for GpuResource {
    fn from(id: AssetId<ShaderBuffer>) -> Self {
        GpuResource::Buffer(id)
    }
}

impl From<AssetId<Image>> for GpuResource {
    fn from(id: AssetId<Image>) -> Self {
        GpuResource::Image(id)
    }
}

/// Label of a GPU node, used by [`GpuOrder`], in diagnostics, in the DOT, in debug groups and in
/// timings. Several nodes may share the same label (the constraint applies to all of them).
///
/// Without `GpuLabel`, a kernel job also matches by the kernel name (`Kernel::NAME`).
#[derive(Component, Clone, Debug, PartialEq, Eq, Hash, Reflect)]
#[reflect(Component)]
pub struct GpuLabel(pub Cow<'static, str>);

impl GpuLabel {
    /// Label `name`.
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self(name.into())
    }
}

/// Explicit order constraints by label ([`GpuLabel`] or kernel name): **hard edges** of the
/// graph, which take precedence over data edges. A cycle between hard constraints (including
/// explicit stages) is a [`GPU_CYCLE`] error with the full path.
///
/// ```
/// use prism_graph::GpuOrder;
/// let o = GpuOrder::after("reset").and_before("present");
/// assert_eq!(o.after, ["reset"]);
/// assert_eq!(o.before, ["present"]);
/// ```
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct GpuOrder {
    /// Labels that run before this node.
    pub after: Vec<String>,
    /// Labels that run after this node.
    pub before: Vec<String>,
}

impl GpuOrder {
    /// Runs after the nodes labeled `label`.
    pub fn after(label: impl Into<String>) -> Self {
        Self::default().and_after(label)
    }

    /// Runs before the nodes labeled `label`.
    pub fn before(label: impl Into<String>) -> Self {
        Self::default().and_before(label)
    }

    /// Adds "after `label`".
    pub fn and_after(mut self, label: impl Into<String>) -> Self {
        self.after.push(label.into());
        self
    }

    /// Adds "before `label`".
    pub fn and_before(mut self, label: impl Into<String>) -> Self {
        self.before.push(label.into());
        self
    }
}

/// A **consumer** of GPU resources that Prism does not execute (e.g. a material or a Phase 3
/// `GpuInstances`, which read buffers in the prepass/main pass). It enters the graph only for
/// stage inference: a job without a [`GpuStage`] that writes what the consumer reads goes to the
/// last stage before it.
///
/// ```
/// use prism_graph::{GpuConsumer, GpuStage};
/// # use bevy::asset::AssetId;
/// # let buf = prism_graph::GpuResource::Buffer(AssetId::default());
/// let c = GpuConsumer::new(GpuStage::BeforePrepass).reads(buf);
/// assert_eq!(c.reads.len(), 1);
/// ```
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct GpuConsumer {
    /// Stage in which the consumption happens (the consumer is treated as a node in that stage).
    pub stage: GpuStage,
    /// Resources read.
    pub reads: Vec<GpuResource>,
}

impl GpuConsumer {
    /// Consumer in stage `stage`.
    pub fn new(stage: GpuStage) -> Self {
        Self {
            stage,
            reads: Vec::new(),
        }
    }

    /// Adds a resource read.
    pub fn reads(mut self, r: impl Into<GpuResource>) -> Self {
        self.reads.push(r.into());
        self
    }
}

/// Declared accesses of an executable node (filled in by Prism; for example, `prism_compute`
/// derives a kernel's from the `#[storage]`/`#[texture]`/.. bindings and from
/// `Dispatch::indirect`). Generic over any node kind (jobs, sequences, commands).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuAccesses {
    /// Resources and accesses.
    pub accesses: Vec<(GpuResource, Access)>,
    /// Scope (for stage inference).
    pub scope: Scope,
    /// Minimum stage (e.g. `AfterPrepass` for nodes that read the prepass depth).
    pub min_stage: Option<GpuStage>,
    /// Name of the node type (e.g. the `Kernel::NAME`), also accepted by [`GpuOrder`].
    pub kind_name: &'static str,
}
