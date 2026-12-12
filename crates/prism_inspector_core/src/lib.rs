//! Inspector data model, without UI (`docs/phase-4-design.md` §5.1, prism-sjr.13).
//!
//! - [`InspectorCorePlugin`]: registers the model, the commands and error collection. No UI, no
//!   Feathers, no window: the tests use the same path as the UI.
//! - [`Inspector`]: read-only `SystemParam` (materials, jobs, buffers, textures, graph, errors and
//!   the pixel/thread/NaN reports from `prism_debug`).
//! - [`InspectorCommand`]: the requests from the UI and the tests (material set/save, job pause,
//!   pixel/thread selection, buffer read, ..), applied in `Update`.
//!
//! The model is updated in `Last` only with the inspector enabled ([`InspectorEnabled`]) or when a
//! test asks for it ([`refresh_now`]). Errors are always collected ([`ErrorLog`]): the error overlay
//! of `prism_inspector` reads from here with the inspector closed.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_inspector_core::{Inspector, InspectorCorePlugin, InspectorEnabled};
//!
//! fn report(inspector: Inspector) {
//!     for m in inspector.materials() {
//!         info!("{} ({} params, saved: {})", m.name, m.params.len(), !m.unsaved);
//!     }
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, InspectorCorePlugin))
//!     .insert_resource(InspectorEnabled(true))
//!     .add_systems(Update, report)
//!     .run();
//! ```

#![warn(missing_docs)]

pub mod buffer_table;
pub mod command;
pub mod dag;
pub mod errors;
pub mod frame_strip;
pub mod fuzzy;
pub mod graph;
pub mod history;
pub mod layout;
pub mod model;
pub mod pipelines;
pub mod preview;
pub mod problem_list;
mod refresh;
pub mod standard;
pub mod texel;
pub mod undo;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_debug::{DebugReports, NanReport, PixelReport, ThreadReport};

pub use command::{
    CommandOutcome, ExternalEditor, InspectorCommand, InspectorPaused, editor_command, set_field,
};
pub use errors::{ErrorKey, ErrorLog, Severity as ErrorSeverity, owner_of_label};
pub use graph::{GraphEditor, NodesPanelCommand};
pub use history::{HISTORY_LIMIT, History};
pub use model::*;
pub use pipelines::PrismPipelines;
pub use preview::{
    AWAKE_FRAMES, DISTANCE_RANGE, MAX_PITCH, MaterialPreview, PREVIEW_DISTANCE, PREVIEW_LAYER,
    PreviewBackground, PreviewEntity, PreviewLight, PreviewScene, PreviewStatus, PreviewStyle,
    orbit_transform, orbit_transform_at,
};
pub use refresh::HISTORY;
pub use undo::{
    HistoryView, HostHistories, HostHistory, RegisterHostHistory, UndoOp, UndoScope, UndoStack,
    history_view, view_in,
};

/// Enables the inspector: the model is updated every frame, Prism's GPU timings stay enabled
/// and the pipelines are copied from the render world every frame.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InspectorEnabled(pub bool);

/// The inspector's system sets.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InspectorSystems {
    /// `Update`: applies the [`InspectorCommand`]s.
    Commands,
    /// `Last`: collects errors and updates the model.
    Refresh,
}

/// The model (see the [module](self)); read it through [`Inspector`].
#[derive(Resource, Default, Debug, Clone)]
pub struct InspectorModel {
    /// Materials.
    pub materials: Vec<MaterialEntry>,
    /// Jobs.
    pub jobs: Vec<JobEntry>,
    /// Buffers.
    pub buffers: Vec<BufferEntry>,
    /// Textures.
    pub textures: Vec<TextureEntry>,
    /// Graph.
    pub graph: GraphSnapshot,
    /// Errors (copy of the [`ErrorLog`]).
    pub errors: Vec<ErrorEntry>,
    /// The severity of each of [`errors`](Self::errors), in the same order.
    pub error_severities: Vec<prism_nodes::Severity>,
    /// `FrameCount` of the last update.
    pub frame: u32,
    /// Grows on every update.
    pub generation: u64,
}

/// Internal command state (unsaved edits, buffer reads, ..).
#[derive(Resource, Default)]
pub struct InspectorState {
    unsaved: HashSet<UntypedAssetId>,
    sources: HashMap<AssetPath<'static>, HashMap<String, ValueSource>>,
    /// What each field of a material goes back to on a reset (read once per material, again after
    /// a save: a parent file is read from disk).
    resets:
        HashMap<UntypedAssetId, std::sync::Arc<HashMap<String, prism_material::fields::MatValue>>>,
    reads: HashMap<AssetId<ShaderBuffer>, (Range<u64>, Entity)>,
    stepping: Vec<Entity>,
    history: refresh::History,
    timing_frame: u64,
    texel: Option<TexelValue>,
    /// Serial of the last texel request (an older GPU answer is dropped).
    texel_serial: u64,
    last: Option<CommandOutcome>,
    /// How many outcomes were recorded (the UI turns each into a toast).
    outcomes: u64,
    /// What each edited material's file holds (the values before the first edit, and after each
    /// save): *Reset to file value* and the unsaved mark go by it (session U5).
    baseline: HashMap<UntypedAssetId, HashMap<String, prism_material::fields::MatValue>>,
}

impl InspectorState {
    /// How many outcomes ([`last_outcome`](Self::last_outcome)) were recorded so far.
    pub fn outcome_count(&self) -> u64 {
        self.outcomes
    }

    /// Result of the last command that can fail.
    pub fn last_outcome(&self) -> Option<&CommandOutcome> {
        self.last.as_ref()
    }

    /// The last texel read.
    pub fn texel(&self) -> Option<&TexelValue> {
        self.texel.as_ref()
    }
}

/// Read access to the inspector model (see the [module](self)).
#[derive(SystemParam)]
pub struct Inspector<'w> {
    model: Res<'w, InspectorModel>,
    state: Res<'w, InspectorState>,
    reports: Option<Res<'w, DebugReports>>,
}

impl Inspector<'_> {
    /// Materials (typed and dynamic).
    pub fn materials(&self) -> impl Iterator<Item = &MaterialEntry> + '_ {
        self.model.materials.iter()
    }

    /// A material by id.
    pub fn material(&self, id: UntypedAssetId) -> Option<&MaterialEntry> {
        self.model.materials.iter().find(|m| m.id == id)
    }

    /// Compute jobs.
    pub fn jobs(&self) -> impl Iterator<Item = &JobEntry> + '_ {
        self.model.jobs.iter()
    }

    /// Buffers (`ShaderBuffer` with `STORAGE`).
    pub fn buffers(&self) -> impl Iterator<Item = &BufferEntry> + '_ {
        self.model.buffers.iter()
    }

    /// Textures.
    pub fn textures(&self) -> impl Iterator<Item = &TextureEntry> + '_ {
        self.model.textures.iter()
    }

    /// The frame's GPU graph.
    pub fn graph(&self) -> &GraphSnapshot {
        &self.model.graph
    }

    /// Errors.
    pub fn errors(&self) -> impl Iterator<Item = &ErrorEntry> + '_ {
        self.model.errors.iter()
    }

    /// Pixel inspector report.
    pub fn pixel(&self) -> Option<&PixelReport> {
        self.reports.as_ref()?.pixel.as_ref()
    }

    /// Thread inspector report.
    pub fn thread(&self) -> Option<&ThreadReport> {
        self.reports.as_ref()?.thread.as_ref()
    }

    /// NaN/Inf detector report.
    pub fn nan(&self) -> Option<&NanReport> {
        self.reports.as_ref()?.nan.as_ref()
    }

    /// The last texel read ([`InspectorCommand::ReadTexel`]).
    pub fn texel(&self) -> Option<&TexelValue> {
        self.state.texel()
    }

    /// Result of the last command that can fail (save, set, swap).
    pub fn last_outcome(&self) -> Option<&CommandOutcome> {
        self.state.last_outcome()
    }

    /// The whole model.
    pub fn model(&self) -> &InspectorModel {
        &self.model
    }
}

/// Updates the model now (tests; the UI uses `Last` with [`InspectorEnabled`]).
pub fn refresh_now(world: &mut World) {
    refresh::refresh(world);
}

/// The model plugin (see the [module](self)). Add it after the Prism plugins.
pub struct InspectorCorePlugin;

impl Plugin for InspectorCorePlugin {
    fn build(&self, app: &mut App) {
        prism_debug::install(app);
        app.init_resource::<InspectorModel>()
            .init_resource::<InspectorEnabled>()
            .init_resource::<InspectorState>()
            .init_resource::<UndoStack>()
            .init_resource::<HostHistories>()
            .init_resource::<MaterialPreview>()
            .init_resource::<PreviewStyle>()
            .init_resource::<ErrorLog>()
            .init_resource::<prism_compute::PrismTimingSettings>()
            .add_message::<InspectorCommand>()
            .add_message::<prism_asset::PrismAssetReloaded>()
            .configure_sets(Update, InspectorSystems::Commands)
            .configure_sets(Last, InspectorSystems::Refresh)
            .add_systems(
                Update,
                command::apply_commands.in_set(InspectorSystems::Commands),
            )
            .add_systems(PostUpdate, preview::drive_camera)
            // prism-0cz.28: the `*` clears when the reloaded file equals the in-memory value.
            .add_systems(
                Last,
                command::clear_unsaved_on_reload.before(InspectorSystems::Refresh),
            )
            .add_systems(
                Last,
                (
                    sync_enabled,
                    errors::collect_errors,
                    texel::deliver,
                    refresh::refresh.run_if(|e: Res<InspectorEnabled>| e.0),
                )
                    .chain()
                    .in_set(InspectorSystems::Refresh),
            );
        pipelines::build(app);
        texel::build(app);
        graph::build(app);
        // §4.6: quarantine only with the `debug` feature.
        #[cfg(feature = "debug")]
        app.insert_resource(prism_gpu::GpuErrorQuarantine { enabled: true });
    }
}

/// Turns on/off what only costs with the inspector open (GPU timings, pipeline copy).
fn sync_enabled(
    enabled: Res<InspectorEnabled>,
    pipelines: Res<PrismPipelines>,
    timings: Option<ResMut<prism_compute::PrismTimingSettings>>,
    mut was: Local<Option<(bool, bool)>>,
) {
    if !enabled.is_changed() && was.is_some() {
        return;
    }
    pipelines.set_every_frame(enabled.0);
    let Some(mut t) = timings else { return };
    match (enabled.0, *was) {
        (true, _) => {
            if was.is_none_or(|(on, _)| !on) {
                *was = Some((true, t.enabled));
            }
            t.enabled = true;
        }
        (false, Some((true, before))) => {
            t.enabled = before;
            *was = Some((false, before));
        }
        (false, _) => *was = Some((false, t.enabled)),
    }
}
