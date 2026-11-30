//! Device recovery (bead E2_REC; spike F and phase-0 §3.4).
//!
//! [`PrismGpuPlugin`](crate::PrismGpuPlugin) installs a **wrapper** over Bevy's
//! `RenderErrorHandler`:
//!
//! - the handler that was installed (the user's, or Bevy's default, which exits the app) moves
//!   to the [`UserRenderErrorHandler`] resource and keeps deciding the policy. If the user
//!   inserts a new `RenderErrorHandler` later (for example in `Startup`), Prism moves it there
//!   and reinstalls the wrapper on the next frame;
//! - when the decision is `Recover`, Prism emits [`GpuStateLost`] in the main world (with the
//!   list of GPU-only buffers, which come back empty), counts the recovery in
//!   [`GpuRecoveryState`] and opens a tolerance window: **residual** errors from the old device
//!   delivered right after (rule 4) become another silent `Recover`, instead of stopping the
//!   app;
//! - a non-blocking device `poll` per frame (rule 3) makes the `DeviceLost` noticed on the next
//!   frame, not ~140 frames later.
//!
//! What comes back on its own after the recover: every Prism `init_gpu_resource` resource
//! (kernel pipelines and bind groups, the readback ring), and `GpuBuffer`s with `keep_cpu_copy`
//! (Bevy re-uploads `ShaderBuffer`s with `RenderAssetUsages::MAIN_WORLD`). GPU-only buffers
//! come back zeroed: `RunOnce` jobs marked with `RerunOnRecovery` (in `prism_compute`) run
//! again.
//!
//! To recover, the user's handler must return `Recover`. There are two ready-made ones:
//! [`recover_on_device_lost`] and [`always_recover`].
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_gpu::recovery::{GpuStateLost, RenderErrorHandler, recover_on_device_lost};
//! use prism_gpu::PrismGpuPlugin;
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismGpuPlugin))
//!     .insert_resource(RenderErrorHandler(recover_on_device_lost))
//!     .add_systems(Update, |mut lost: MessageReader<GpuStateLost>| {
//!         for ev in lost.read() {
//!             warn!("GPU lost ({:?}); {} GPU-only buffers zeroed", ev.error, ev.gpu_only_buffers.len());
//!         }
//!     })
//!     .run();
//! ```

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bevy::app::AppExit;
use bevy::asset::RenderAssetUsages;
use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
/// Bevy's error handling types (re-exported from `prism_bevy_compat`).
pub use prism_bevy_compat::error::{
    ErrorType, RenderCreation, RenderError, RenderErrorHandler, RenderErrorPolicy, WgpuSettings,
};
use prism_bevy_compat::error::{RenderDevice, poll_device};
use prism_bevy_compat::render::ShaderBuffer;
use prism_bevy_compat::schedule::{Render, RenderApp, RenderStartup, RenderSystems};

/// Signature of a Bevy `RenderErrorHandler` (`(error, main world, render world)`).
pub type RenderErrorHandlerFn =
    for<'a> fn(&'a RenderError, &'a mut World, &'a mut World) -> RenderErrorPolicy;

/// Recovery settings (main world).
#[derive(Resource, Clone)]
pub struct GpuRecoverySettings {
    /// Frames, after a recover completes, during which a new error is still treated as
    /// residual from the old device (rule 4). Errors while the recover hasn't finished are
    /// always residual. Default: 3.
    pub residual_window_frames: u32,
    /// Max recoveries (residuals don't count). Above that the wrapper returns `StopRendering`
    /// and sends `AppExit::error()`, so as not to loop on a persistent error. Default: 8.
    pub max_recoveries: u32,
    /// New device settings used by [`recover_on_device_lost`], [`always_recover`] and the
    /// residual `Recover`s. Default: `WgpuSettings::default()`.
    pub wgpu_settings: WgpuSettings,
}

impl Default for GpuRecoverySettings {
    fn default() -> Self {
        Self {
            residual_window_frames: 3,
            max_recoveries: 8,
            wgpu_settings: WgpuSettings::default(),
        }
    }
}

/// The "real" handler (the user's or Bevy's default), called by Prism's wrapper.
#[derive(Resource, Clone, Copy)]
pub struct UserRenderErrorHandler(pub RenderErrorHandlerFn);

/// Message (main world): the device was lost and will be recreated (`Recover`).
///
/// Written in the extract in which Prism decided to recover, before the new device exists;
/// `RenderStartup` runs again before the next rendered frame.
#[derive(Message, Debug, Clone)]
pub struct GpuStateLost {
    /// Type of the error that caused the loss.
    pub error: ErrorType,
    /// wgpu's description.
    pub description: String,
    /// Number of this recovery (1, 2, ...).
    pub recovery: u32,
    /// `ShaderBuffer`s without a CPU copy (`RenderAssetUsages` without `MAIN_WORLD`): they come
    /// back **zeroed** from the recover and must be recomputed (e.g. jobs with `RerunOnRecovery`).
    pub gpu_only_buffers: Vec<AssetId<ShaderBuffer>>,
}

/// Recovery state (main world). Read-only for the user.
#[derive(Resource, Debug, Default, Clone)]
pub struct GpuRecoveryState {
    recoveries: u32,
    residual: u32,
    pending: bool,
    last_completed_frame: Option<u32>,
    seen_generation: u64,
}

impl GpuRecoveryState {
    /// Recoveries requested so far (not counting residuals).
    pub fn recoveries(&self) -> u32 {
        self.recoveries
    }

    /// Residual errors absorbed (rule 4).
    pub fn residual_errors(&self) -> u32 {
        self.residual
    }

    /// `true` between the `Recover` and the end of `RenderStartup` with the new device.
    pub fn is_recovering(&self) -> bool {
        self.pending
    }
}

/// Device generation: incremented on every `RenderStartup` run (1 at initialization, +1 per
/// completed recover). The same counter in both worlds.
#[derive(Resource, Clone, Default, Debug)]
pub struct GpuDeviceGeneration(Arc<AtomicU64>);

impl GpuDeviceGeneration {
    /// Current generation.
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

fn bump_generation(generation: Res<GpuDeviceGeneration>) {
    generation.0.fetch_add(1, Ordering::AcqRel);
}

/// Non-blocking `poll` per frame (rule 3 of phase-0 §3.4).
fn poll_every_frame(device: Res<RenderDevice>) {
    poll_device(&device);
}

/// Ready-made handler: `Recover` on `DeviceLost`; for other errors, Bevy's default behavior
/// (logs and exits the app).
pub fn recover_on_device_lost(
    error: &RenderError,
    main_world: &mut World,
    render_world: &mut World,
) -> RenderErrorPolicy {
    if error.ty == ErrorType::DeviceLost {
        RenderErrorPolicy::Recover(creation(main_world))
    } else {
        (RenderErrorHandler::default().0)(error, main_world, render_world)
    }
}

/// Ready-made handler: `Recover` for any error (`DeviceLost`, `Validation`, `OutOfMemory`,
/// `Internal`). Useful in tests and in apps that prefer to keep going at any cost;
/// [`GpuRecoverySettings::max_recoveries`] prevents an infinite loop.
pub fn always_recover(
    _error: &RenderError,
    main_world: &mut World,
    _render_world: &mut World,
) -> RenderErrorPolicy {
    RenderErrorPolicy::Recover(creation(main_world))
}

fn creation(main_world: &World) -> RenderCreation {
    let settings = main_world
        .get_resource::<GpuRecoverySettings>()
        .map(|s| s.wgpu_settings.clone())
        .unwrap_or_default();
    RenderCreation::Automatic(Box::new(settings))
}

/// A GPU error seen by Prism's handler (`docs/phase-4-design.md` §4.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuErrorRecord {
    /// Type.
    pub ty: ErrorType,
    /// wgpu's description.
    pub description: String,
    /// Owner by label: `prism_kernel_<name>`, `prism_material_<name>_<pass>`, `prism_job_..`;
    /// `None` = no owner (a Bevy error or no label).
    pub owner: Option<String>,
    /// Main world `FrameCount`.
    pub frame: u32,
    /// The owner was quarantined and the error ignored (the app keeps going without recreating
    /// the device).
    pub quarantined: bool,
}

/// GPU errors seen by the handler (main world). The inspector and the error overlay read from
/// here; it keeps the last 256.
#[derive(Resource, Default, Debug, Clone)]
pub struct GpuErrorLog {
    /// From oldest to newest.
    pub entries: Vec<GpuErrorRecord>,
    /// Total since the start (including the discarded ones).
    pub total: u64,
}

/// Quarantine (§4.6, only with the `debug` feature or the inspector): a **validation** error
/// whose owner is found by label is ignored (`RenderErrorPolicy::Ignore`) instead of going to
/// the user's policy, and the owner is disabled by `prism_compute` (job: `Paused` + error).
/// Without this, the policy stays Phase 2's.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuErrorQuarantine {
    /// Enables quarantine.
    pub enabled: bool,
}

/// The last dispatches recorded by Prism (`(node name, workgroups)`), shared between the render
/// world (which records) and the error handler (which reads): wgpu 30 without the `debug`
/// feature doesn't put labels in a dispatch's validation messages (`<Enable the debug feature
/// to see the name>`), but it does put the workgroups (`[70000, 2, 1]`). It is the attribution
/// fallback plan (§4.6, R7).
#[derive(Resource, Clone, Default)]
pub struct RecentDispatches(Arc<std::sync::Mutex<std::collections::VecDeque<DispatchRecord>>>);

/// `(node name, workgroups)`.
type DispatchRecord = (String, [u32; 3]);

impl RecentDispatches {
    /// How many it keeps (the newest).
    pub const CAP: usize = 512;

    /// Records a direct dispatch of node `name`.
    pub fn record(&self, name: &str, workgroups: [u32; 3]) {
        if let Ok(mut v) = self.0.lock() {
            if v.back().is_some_and(|(n, w)| n == name && *w == workgroups) {
                return;
            }
            if v.len() >= Self::CAP {
                v.pop_front();
            }
            v.push_back((name.to_string(), workgroups));
        }
    }

    /// The node of the most recent dispatch with `workgroups`.
    pub fn find(&self, workgroups: [u32; 3]) -> Option<String> {
        let v = self.0.lock().ok()?;
        v.iter()
            .rev()
            .find(|(_, w)| *w == workgroups)
            .map(|(n, _)| n.clone())
    }
}

/// The `[x, y, z]` workgroups quoted in a wgpu message ("dimension ([70000, 2, 1])").
pub fn workgroups_in(description: &str) -> Option<[u32; 3]> {
    let mut rest = description;
    while let Some(p) = rest.find('[') {
        let tail = &rest[p + 1..];
        if let Some(end) = tail.find(']') {
            let nums: Vec<u32> = tail[..end]
                .split(',')
                .filter_map(|n| n.trim().parse().ok())
                .collect();
            if nums.len() == 3 && tail[..end].split(',').count() == 3 {
                return Some([nums[0], nums[1], nums[2]]);
            }
        }
        rest = tail;
    }
    None
}

/// An error's owner by the label in wgpu's description: the first
/// `prism_(material|kernel|job|post)_[a-z0-9_]+` (auxiliary labels such as `prism_kernel_bind_group`,
/// `prism_kernel_uniform`, `prism_kernel_empty`, `prism_kernel_debug_*` and
/// `prism_kernel_view_bind_group` don't count as owners).
pub fn attribute_owner(description: &str) -> Option<String> {
    const AUX: &[&str] = &[
        "prism_kernel_bind_group",
        "prism_kernel_uniform",
        "prism_kernel_empty",
        "prism_kernel_view_bind_group",
    ];
    let mut rest = description;
    while let Some(p) = rest.find("prism_") {
        let tail = &rest[p..];
        let end = tail
            .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .unwrap_or(tail.len());
        let word = tail[..end].trim_end_matches('_');
        let kind_ok = [
            "prism_material_",
            "prism_kernel_",
            "prism_job_",
            "prism_post_",
        ]
        .iter()
        .any(|k| word.starts_with(k) && word.len() > k.len());
        if kind_ok && !AUX.contains(&word) {
            return Some(match word.strip_prefix("prism_kernel_debug_") {
                Some(n) => format!("prism_kernel_{n}"),
                None => word.to_string(),
            });
        }
        rest = &tail[end.max(1)..];
    }
    None
}

/// The `RenderErrorHandler` Prism installs. Reads its state from resources (the handler is a
/// non-capturing `fn`).
pub fn prism_error_handler(
    error: &RenderError,
    main_world: &mut World,
    render_world: &mut World,
) -> RenderErrorPolicy {
    let frame = main_world.get_resource::<FrameCount>().map_or(0, |f| f.0);
    // §4.6: attribution by label and quarantine (before the user's policy).
    // By label; without a label, by the workgroups of a dispatch recorded by Prism.
    let owner = attribute_owner(&error.description).or_else(|| {
        let w = workgroups_in(&error.description)?;
        let name = main_world.get_resource::<RecentDispatches>()?.find(w)?;
        Some(format!("prism_job_{name}"))
    });
    let quarantine = owner.is_some()
        && error.ty == ErrorType::Validation
        && main_world
            .get_resource::<GpuErrorQuarantine>()
            .is_some_and(|q| q.enabled);
    {
        let mut log = main_world.get_resource_or_init::<GpuErrorLog>();
        log.total += 1;
        if log.entries.len() >= 256 {
            log.entries.remove(0);
        }
        log.entries.push(GpuErrorRecord {
            ty: error.ty,
            description: error.description.clone(),
            owner: owner.clone(),
            frame,
            quarantined: quarantine,
        });
    }
    if quarantine {
        warn!(
            "prism: GPU error attributed to `{}` ({:?}); quarantined, the app keeps running",
            owner.as_deref().unwrap_or_default(),
            error.ty
        );
        return RenderErrorPolicy::Ignore;
    }
    let settings = main_world
        .get_resource::<GpuRecoverySettings>()
        .cloned()
        .unwrap_or_default();
    let mut state = main_world
        .get_resource::<GpuRecoveryState>()
        .cloned()
        .unwrap_or_default();
    let residual = state.pending
        || state
            .last_completed_frame
            .is_some_and(|f| frame.saturating_sub(f) <= settings.residual_window_frames);
    if residual && state.recoveries > 0 {
        state.residual += 1;
        warn!(
            "prism: residual error from the previous device ignored ({:?}: {}); recreating the device",
            error.ty, error.description
        );
        state.pending = true;
        main_world.insert_resource(state);
        return RenderErrorPolicy::Recover(RenderCreation::Automatic(Box::new(
            settings.wgpu_settings,
        )));
    }
    let user = main_world
        .get_resource::<UserRenderErrorHandler>()
        .map_or(RenderErrorHandler::default().0, |u| u.0);
    let policy = user(error, main_world, render_world);
    if let RenderErrorPolicy::Recover(_) = &policy {
        if state.recoveries >= settings.max_recoveries {
            error!(
                "prism: {} device recoveries; giving up ({:?}: {})",
                state.recoveries, error.ty, error.description
            );
            main_world.write_message(AppExit::error());
            return RenderErrorPolicy::StopRendering;
        }
        state.recoveries += 1;
        state.pending = true;
        let gpu_only_buffers = main_world
            .get_resource::<Assets<ShaderBuffer>>()
            .map(|assets| {
                assets
                    .iter()
                    .filter(|(_, b)| !b.asset_usage.contains(RenderAssetUsages::MAIN_WORLD))
                    .map(|(id, _)| id)
                    .collect()
            })
            .unwrap_or_default();
        warn!(
            "prism: recovering the device (#{}) after {:?}",
            state.recoveries, error.ty
        );
        main_world.write_message(GpuStateLost {
            error: error.ty,
            description: error.description.clone(),
            recovery: state.recoveries,
            gpu_only_buffers,
        });
    }
    main_world.insert_resource(state);
    policy
}

fn is_prism_handler(f: RenderErrorHandlerFn) -> bool {
    f as usize == prism_error_handler as RenderErrorHandlerFn as usize
}

/// Moves the current handler to [`UserRenderErrorHandler`] and installs the wrapper.
fn install(world: &mut World) {
    let Some(current) = world.get_resource::<RenderErrorHandler>().map(|h| h.0) else {
        return;
    };
    if is_prism_handler(current) {
        return;
    }
    world.insert_resource(UserRenderErrorHandler(current));
    world.insert_resource(RenderErrorHandler(prism_error_handler));
}

/// `First`: reinstalls the wrapper if the user swapped the `RenderErrorHandler`; marks the end
/// of a recover when the device generation advances.
fn maintain(world: &mut World) {
    if world
        .get_resource_ref::<RenderErrorHandler>()
        .is_some_and(|h| h.is_changed() && !is_prism_handler(h.0))
    {
        install(world);
    }
    let generation = world
        .get_resource::<GpuDeviceGeneration>()
        .map_or(0, GpuDeviceGeneration::get);
    let frame = world.get_resource::<FrameCount>().map_or(0, |f| f.0);
    let Some(mut state) = world.get_resource_mut::<GpuRecoveryState>() else {
        return;
    };
    if state.seen_generation != generation {
        let first = state.seen_generation == 0;
        state.seen_generation = generation;
        if state.pending {
            state.pending = false;
            state.last_completed_frame = Some(frame);
            info!("prism: device recreated (generation {generation})");
        } else if !first {
            state.last_completed_frame = Some(frame);
        }
    }
}

pub(crate) fn build(app: &mut App) {
    let generation = GpuDeviceGeneration::default();
    app.init_resource::<GpuRecoverySettings>()
        .init_resource::<GpuRecoveryState>()
        .init_resource::<GpuErrorLog>()
        .init_resource::<RecentDispatches>()
        .init_resource::<GpuErrorQuarantine>()
        .insert_resource(generation.clone())
        .add_message::<GpuStateLost>()
        .add_systems(First, maintain);
    let recent = app.world().resource::<RecentDispatches>().clone();
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .insert_resource(recent)
            .insert_resource(generation)
            .add_systems(RenderStartup, bump_generation)
            .add_systems(Render, poll_every_frame.in_set(RenderSystems::Cleanup));
    }
}

pub(crate) fn finish(app: &mut App) {
    install(app.world_mut());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user_stop(_: &RenderError, _: &mut World, _: &mut World) -> RenderErrorPolicy {
        RenderErrorPolicy::StopRendering
    }

    #[test]
    fn install_wraps_user_handler_once() {
        let mut w = World::new();
        w.insert_resource(RenderErrorHandler(user_stop));
        install(&mut w);
        assert!(is_prism_handler(w.resource::<RenderErrorHandler>().0));
        let user = w.resource::<UserRenderErrorHandler>().0;
        assert!(!is_prism_handler(user));
        assert_eq!(user as usize, user_stop as RenderErrorHandlerFn as usize);
        // Idempotent: doesn't wrap its own wrapper.
        install(&mut w);
        assert_eq!(
            w.resource::<UserRenderErrorHandler>().0 as usize,
            user_stop as RenderErrorHandlerFn as usize
        );
    }

    fn err(ty: ErrorType) -> RenderError {
        RenderError {
            ty,
            description: "test".into(),
            source: None,
        }
    }

    fn user_recover(_: &RenderError, _: &mut World, _: &mut World) -> RenderErrorPolicy {
        RenderErrorPolicy::Recover(RenderCreation::Automatic(Box::default()))
    }

    #[test]
    fn recover_emits_state_lost_and_residual_is_absorbed() {
        let mut main = World::new();
        let mut render = World::new();
        main.init_resource::<Messages<GpuStateLost>>();
        main.init_resource::<Assets<ShaderBuffer>>();
        main.insert_resource(UserRenderErrorHandler(user_recover));
        main.insert_resource(FrameCount(10));
        let gpu_only = main
            .resource_mut::<Assets<ShaderBuffer>>()
            .add(ShaderBuffer::with_size(16, RenderAssetUsages::RENDER_WORLD));
        let _cpu = main
            .resource_mut::<Assets<ShaderBuffer>>()
            .add(ShaderBuffer::new(
                vec![1u8; 16],
                RenderAssetUsages::default(),
            ));

        let p = prism_error_handler(&err(ErrorType::DeviceLost), &mut main, &mut render);
        assert!(matches!(p, RenderErrorPolicy::Recover(_)));
        let msgs: Vec<_> = main
            .resource_mut::<Messages<GpuStateLost>>()
            .drain()
            .collect();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].gpu_only_buffers, vec![gpu_only.id()]);
        assert!(main.resource::<GpuRecoveryState>().is_recovering());

        // 2nd error before the recover finishes: residual, no new message.
        let p = prism_error_handler(&err(ErrorType::Validation), &mut main, &mut render);
        assert!(matches!(p, RenderErrorPolicy::Recover(_)));
        assert_eq!(main.resource::<Messages<GpuStateLost>>().len(), 0);
        let s = main.resource::<GpuRecoveryState>();
        assert_eq!((s.recoveries(), s.residual_errors()), (1, 1));
    }

    #[test]
    fn owner_by_workgroups() {
        let d = "In a dispatch command, indirect:false\n Each current dispatch group size dimension ([70000, 2, 1]) must be less or equal to 65535";
        assert_eq!(workgroups_in(d), Some([70000, 2, 1]));
        assert_eq!(workgroups_in("label = '<x>' [1, 2]"), None);
        let r = RecentDispatches::default();
        r.record("a#1", [1, 1, 1]);
        r.record("boom#7", [70000, 2, 1]);
        r.record("c#2", [4, 1, 1]);
        assert_eq!(r.find([70000, 2, 1]).as_deref(), Some("boom#7"));
        assert_eq!(r.find([9, 9, 9]), None);
    }

    #[test]
    fn owner_by_label() {
        assert_eq!(
            attribute_owner(
                "In a dispatch command, ComputePipeline with 'prism_kernel_cull' label is invalid"
            ),
            Some("prism_kernel_cull".into())
        );
        assert_eq!(
            attribute_owner(
                "BindGroup 'prism_kernel_bind_group' and pipeline 'prism_kernel_debug_step'"
            ),
            Some("prism_kernel_step".into())
        );
        assert_eq!(
            attribute_owner("RenderPipeline 'prism_material_rock_main'"),
            Some("prism_material_rock_main".into())
        );
        assert_eq!(attribute_owner("Buffer 'mesh_uniforms' is invalid"), None);
        assert_eq!(attribute_owner("prism_kernel_"), None);
        // Post-processing pipelines (prism-0cz.46).
        assert_eq!(
            attribute_owner("RenderPipeline 'prism_post_outline' is invalid").as_deref(),
            Some("prism_post_outline")
        );
    }

    #[test]
    fn quarantine_ignores_attributed_validation() {
        let mut main = World::new();
        let mut render = World::new();
        main.insert_resource(UserRenderErrorHandler(user_stop));
        main.insert_resource(GpuErrorQuarantine { enabled: true });
        let e = RenderError {
            ty: ErrorType::Validation,
            description: "pipeline 'prism_kernel_boom' invalid".into(),
            source: None,
        };
        let p = prism_error_handler(&e, &mut main, &mut render);
        assert!(matches!(p, RenderErrorPolicy::Ignore));
        let log = main.resource::<GpuErrorLog>();
        assert_eq!(log.entries.len(), 1);
        assert_eq!(log.entries[0].owner.as_deref(), Some("prism_kernel_boom"));
        assert!(log.entries[0].quarantined);
        // No owner: goes to the user's policy.
        let p = prism_error_handler(&err(ErrorType::Validation), &mut main, &mut render);
        assert!(matches!(p, RenderErrorPolicy::StopRendering));
    }

    #[test]
    fn max_recoveries_stops() {
        let mut main = World::new();
        let mut render = World::new();
        main.init_resource::<Messages<GpuStateLost>>();
        main.init_resource::<Messages<AppExit>>();
        main.insert_resource(UserRenderErrorHandler(user_recover));
        main.insert_resource(GpuRecoverySettings {
            max_recoveries: 0,
            ..default()
        });
        let p = prism_error_handler(&err(ErrorType::DeviceLost), &mut main, &mut render);
        assert!(matches!(p, RenderErrorPolicy::StopRendering));
        assert_eq!(main.resource::<Messages<AppExit>>().len(), 1);
    }
}
