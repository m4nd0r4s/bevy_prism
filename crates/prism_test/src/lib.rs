//! Prism's headless GPU test harness (bead E2_TEST, `docs/proposal.md` §14).
//!
//! - [`GpuTestContext`]: a Bevy `App` **without a window**, with Prism's plugins, that the test
//!   advances frame by frame. It creates buffers ([`GpuTestContext::buffer`],
//!   [`GpuTestContext::buffer_uninit`]), runs a kernel until it has executed once
//!   ([`GpuTestContext::run`]) and reads buffers back ([`GpuTestContext::read`]).
//! - `#[prism_test]`: turns `fn t(gpu: &mut GpuTestContext)` into a `#[test]` that prints
//!   `SKIP` and passes when there is no GPU adapter (or with `PRISM_SKIP_GPU=1`).
//! - `#[prism_test(shuffle_seeds = N)]`: runs the test N times, each with a new context and a
//!   different `ScheduleBuildSettings::shuffle_seed` seed in **all** schedules (main and render
//!   world). Requires the `shuffle` feature (which enables `bevy_ecs`'s `debug` feature and
//!   recompiles Bevy; see `docs/phase-2-design.md`). Without it, runs once and warns.
//!
//! ```no_run
//! use prism_compute::prelude::*;
//! use prism_gpu::GpuBuffer;
//! use prism_test::{GpuTestContext, prism_test};
//!
//! #[derive(Kernel, Clone)]
//! #[kernel(shader = "shaders/double.wesl")]
//! struct Double {
//!     #[storage(read)] input: GpuBuffer<u32>,
//!     #[storage(write)] output: GpuBuffer<u32>,
//! }
//!
//! #[prism_test]
//! fn double_matches_cpu(gpu: &mut GpuTestContext) {
//!     let input = gpu.buffer((0..4096u32).collect());
//!     let output = gpu.buffer_uninit::<u32>(4096);
//!     gpu.run(Double { input, output: output.clone() }, Dispatch::per_element(&output));
//!     assert_eq!(gpu.read(&output), (0..4096u32).map(|x| 2 * x).collect::<Vec<_>>());
//! }
//! ```
//!
//! Tests in the same binary are serialized (one GPU `App` at a time). Shaders are loaded from
//! `<crate>/assets/` (the `CARGO_MANIFEST_DIR` of the crate under test).
//!
//! Golden images (Phase 3, `docs/phase-3-design.md` §6): [`preview`] renders fixed scenes without
//! a window ([`GpuTestContext::render_material_preview`],
//! [`GpuTestContext::render_preview_with`]) and [`golden`] compares images
//! ([`GpuTestContext::assert_images_match`], [`GpuTestContext::assert_golden`]) with
//! [`Tolerance`] tolerances. With the `2d` feature, `preview2d` does the same with a `Camera2d`
//! (`GpuTestContext::render_preview_2d`); [`PreviewSettings::post`] puts post-processing effects
//! on the preview camera (Phase 5 §6.1).
//!
//! [`ParticleSim`] ([`particles`], V6) steps a particle module for N fixed steps, headless, and
//! reads the particles back as the module's layout (`docs/guide/vfx.md`, "Testing a module").

#![warn(missing_docs)]

use std::fmt::Debug;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bevy::app::PluginsState;
use bevy::ecs::system::SystemState;
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use prism_bevy_compat::readback::PipelinedRenderingPlugin;
use prism_bevy_compat::schedule::RenderApp;
use prism_compute::{
    Dispatch, JobStatus, Kernel, KernelAppExt, Paused, PipelinePolicy, PrismComputePlugin, RunOnce,
};
use prism_gpu::{
    GpuAssets, GpuBuffer, GpuBufferDesc, GpuRead, GpuReadbackCommandsExt, GpuType, PrismGpuPlugin,
};
use prism_shader::{PrismShaderPlugin, PrismShaderSettings};

pub use prism_macros::prism_test;

pub mod golden;
pub mod hot;
pub mod logs;
pub mod particles;
pub mod preview;
#[cfg(feature = "2d")]
pub mod preview2d;
pub mod vfx_sim;

pub use golden::{ImageDiff, Rgba8Image, Tolerance};
pub use hot::HotAssets;
pub use logs::CapturedLog;
pub use particles::{ParticleSim, SimStats};
pub use preview::{
    PrepassSet, PreviewAnchors, PreviewPost, PreviewScene, PreviewSession, PreviewSettings,
    row_materials,
};
#[cfg(feature = "2d")]
pub use preview2d::{PreviewAnchors2d, PreviewScene2d, PreviewSettings2d};
pub use vfx_sim::VfxSim;

/// Maximum frames [`GpuTestContext::run`]/[`GpuTestContext::read`] wait by default.
pub const DEFAULT_FRAME_BUDGET: u32 = 600;

/// Maximum (real) time a wait lasts, in addition to the frame limit.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// Configuration of the [`GpuTestContext`].
#[derive(Clone, Debug, Default)]
pub struct GpuTestConfig {
    /// Keeps the `PipelinedRenderingPlugin` (default: off, so each `update()`'s rendering
    /// finishes inside it and latency is minimal and deterministic).
    pub pipelined: bool,
    /// `ScheduleBuildSettings::shuffle_seed` seed for all schedules (only with the `shuffle`
    /// feature; ignored without it).
    pub shuffle_seed: Option<u64>,
    /// In-memory `Default` asset source with a fake watcher ([`hot`], Phase 4 §6.1): the files in
    /// `<crate>/assets/` are copied into memory and [`GpuTestContext::hot_assets`] modifies them
    /// like an editor.
    pub hot_reload: bool,
}

/// One GPU test at a time in the same process.
static GPU_LOCK: Mutex<()> = Mutex::new(());
/// The `LogPlugin` can only be initialized once per process.
static LOG_INIT: AtomicBool = AtomicBool::new(false);

/// Headless (windowless) GPU test context. See the [module](self).
pub struct GpuTestContext {
    app: App,
    started: bool,
    adapter: String,
    shuffle_seed: Option<u64>,
    frame_budget: u32,
    hot: Option<HotAssets>,
    log_mark: usize,
    _lock: MutexGuard<'static, ()>,
}

impl GpuTestContext {
    /// Context with the default configuration, or `None` without a GPU adapter (or with
    /// `PRISM_SKIP_GPU`).
    pub fn new() -> Option<Self> {
        Self::with_config(GpuTestConfig::default())
    }

    /// Context with `config`, or `None` without a GPU adapter (or with `PRISM_SKIP_GPU`).
    pub fn with_config(config: GpuTestConfig) -> Option<Self> {
        if std::env::var_os("PRISM_SKIP_GPU").is_some() {
            return None;
        }
        let lock = GPU_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let log_mark = logs::log_mark();
        let adapter = prism_bevy_compat::error::probe_adapter()?;
        let mut plugins = DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            })
            .disable::<WinitPlugin>();
        if !config.pipelined {
            plugins = plugins.disable::<PipelinedRenderingPlugin>();
        }
        if LOG_INIT.swap(true, Ordering::SeqCst) {
            plugins = plugins.disable::<LogPlugin>();
        } else {
            // Warnings and errors captured for `GpuTestContext::logs` (Phase 5 §5.7).
            plugins = plugins.set(LogPlugin {
                custom_layer: logs::capture_layer,
                ..default()
            });
        }
        if config.hot_reload {
            plugins = plugins.set(AssetPlugin {
                watch_for_changes_override: Some(true),
                use_asset_processor_override: Some(false),
                ..default()
            });
        }
        let mut app = App::new();
        let hot = config.hot_reload.then(|| HotAssets::install(&mut app));
        app.add_plugins(plugins)
            .insert_resource(PrismShaderSettings { mirror_dir: None })
            .add_plugins((PrismShaderPlugin, PrismGpuPlugin, PrismComputePlugin));
        // No render world (the `RenderPlugin` found no backend): treat as no GPU.
        app.get_sub_app(RenderApp)?;
        Some(Self {
            app,
            started: false,
            adapter,
            shuffle_seed: config.shuffle_seed,
            frame_budget: DEFAULT_FRAME_BUDGET,
            hot,
            log_mark,
            _lock: lock,
        })
    }

    /// The in-memory assets folder (only with [`GpuTestConfig::hot_reload`]).
    pub fn hot_assets(&self) -> Option<&HotAssets> {
        self.hot.as_ref()
    }

    /// Name and backend of the adapter in use.
    pub fn adapter_name(&self) -> &str {
        &self.adapter
    }

    /// Shuffle seed applied (only with the `shuffle` feature).
    pub fn shuffle_seed(&self) -> Option<u64> {
        if cfg!(feature = "shuffle") {
            self.shuffle_seed
        } else {
            None
        }
    }

    /// The `App` (to add systems, resources and plugins; plugins only before the first
    /// frame).
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    /// The main world.
    pub fn world(&self) -> &World {
        self.app.world()
    }

    /// The main world (mutable).
    pub fn world_mut(&mut self) -> &mut World {
        self.app.world_mut()
    }

    /// Maximum frames for the waits of [`Self::run`]/[`Self::read`] (default
    /// [`DEFAULT_FRAME_BUDGET`]).
    pub fn set_frame_budget(&mut self, frames: u32) {
        self.frame_budget = frames;
    }

    /// Registers the kernel `K` (idempotent). [`Self::run`] already does this; call it first when
    /// the kernel is spawned by hand. Also works after the first frame.
    pub fn add_kernel<K: Kernel>(&mut self) -> &mut Self {
        self.app.add_kernel::<K>();
        if self.started {
            prism_compute::init_kernel_render_resources::<K>(&mut self.app);
        }
        self
    }

    /// Access to the [`GpuAssets`] `SystemParam`.
    pub fn assets<R>(&mut self, f: impl FnOnce(&mut GpuAssets) -> R) -> R {
        let world = self.app.world_mut();
        let mut state = SystemState::<GpuAssets>::new(world);
        let mut gpu = state
            .get_mut(world)
            .expect("GpuAssets: missing Assets<ShaderBuffer>/Assets<Image>");
        let r = f(&mut gpu);
        state.apply(world);
        r
    }

    /// Buffer with initial data (with a CPU copy).
    pub fn buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T> {
        self.assets(|g| g.buffer(data))
    }

    /// GPU-only buffer of `len` elements, without initial data.
    pub fn buffer_uninit<T: GpuType>(&mut self, len: u64) -> GpuBuffer<T> {
        self.assets(|g| g.buffer_uninit::<T>(len))
    }

    /// Buffer from a [`GpuBufferDesc`].
    pub fn buffer_desc<T: GpuType>(&mut self, desc: GpuBufferDesc<T>) -> GpuBuffer<T> {
        self.assets(|g| g.buffer_desc(desc))
    }

    /// Spawns an entity in the main world.
    pub fn spawn(&mut self, bundle: impl Bundle) -> Entity {
        self.app.world_mut().spawn(bundle).id()
    }

    fn ensure_started(&mut self) {
        if self.started {
            return;
        }
        while self.app.plugins_state() == PluginsState::Adding {
            bevy::tasks::tick_global_task_pools_on_main_thread();
        }
        self.app.finish();
        self.app.cleanup();
        #[cfg(feature = "shuffle")]
        if let Some(seed) = self.shuffle_seed {
            apply_shuffle_seed(&mut self.app, seed);
        }
        self.started = true;
    }

    /// Runs one frame (initializes the app on the first).
    pub fn update(&mut self) {
        self.ensure_started();
        self.app.update();
    }

    /// Runs `n` frames.
    pub fn update_n(&mut self, n: u32) {
        for _ in 0..n {
            self.update();
        }
    }

    /// Runs frames until `done(world)` (checked after each frame), or panics after `max_frames`
    /// frames (or [`DEFAULT_TIMEOUT`]). Returns how many frames it ran.
    pub fn update_until(
        &mut self,
        what: &str,
        max_frames: u32,
        mut done: impl FnMut(&mut World) -> bool,
    ) -> u32 {
        let start = Instant::now();
        for frame in 1..=max_frames {
            self.update();
            if done(self.app.world_mut()) {
                return frame;
            }
            if let Some(exit) = self.app.should_exit() {
                panic!(
                    "prism_test: the app requested exit ({exit:?}) while waiting for {what}; usually a \
                     render error (see the `Caught rendering error` log)"
                );
            }
            if start.elapsed() > DEFAULT_TIMEOUT {
                break;
            }
        }
        panic!(
            "prism_test: timeout waiting for {what} ({max_frames} frames / {:?})",
            DEFAULT_TIMEOUT
        );
    }

    /// Runs `kernel` once with `dispatch` (`RunOnce` + `PipelinePolicy::BlockOnFirstUse`) and
    /// waits until the dispatch has executed. Panics with the `JobStatus` message if the kernel
    /// fails validation or pipeline creation.
    pub fn run<K: Kernel>(&mut self, kernel: K, dispatch: Dispatch) {
        self.add_kernel::<K>();
        let job = self.spawn((kernel, dispatch, RunOnce, PipelinePolicy::BlockOnFirstUse));
        let mut error = None;
        let budget = self.frame_budget;
        self.update_until(&format!("kernel {}", K::NAME), budget, |w| {
            let e = w.entity(job);
            if let Some(JobStatus::Error(msg)) = e.get::<JobStatus>() {
                error = Some(msg.clone());
                return true;
            }
            e.contains::<Paused>() && !e.contains::<RunOnce>()
        });
        self.app.world_mut().despawn(job);
        if let Some(msg) = error {
            panic!("prism_test: kernel {} failed: {msg}", K::NAME);
        }
    }

    /// Reads `buffer` back from the GPU (Prism's readback) and returns its contents.
    pub fn read<T: GpuType>(&mut self, buffer: &GpuBuffer<T>) -> Vec<T> {
        let slot: Arc<Mutex<Option<Vec<T>>>> = Arc::default();
        let sink = slot.clone();
        {
            let world = self.app.world_mut();
            world
                .commands()
                .readback(buffer)
                .once()
                .observe(move |ev: On<GpuRead<T>>| {
                    let data = ev.event().data().to_vec();
                    *sink.lock().unwrap_or_else(PoisonError::into_inner) = Some(data);
                });
            world.flush();
        }
        let budget = self.frame_budget;
        self.update_until("the readback", budget, |_| {
            slot.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
        });
        let data = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
        data.unwrap_or_default()
    }
}

/// Applies the shuffle seed to every schedule in the main and render worlds.
#[cfg(feature = "shuffle")]
fn apply_shuffle_seed(app: &mut App, seed: u64) {
    fn apply(world: &mut World, seed: u64) {
        if let Some(mut schedules) = world.get_resource_mut::<Schedules>() {
            for (_, schedule) in schedules.iter_mut() {
                let mut settings = schedule.get_build_settings();
                settings.shuffle_seed = Some(seed);
                schedule.set_build_settings(settings);
            }
        }
    }
    apply(app.world_mut(), seed);
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        apply(render.world_mut(), seed);
    }
}

/// Paths used by the code generated by `#[prism_test]`. Not public API.
#[doc(hidden)]
pub mod __private {
    use super::*;

    /// Result accepted in the body of a `#[prism_test]`: `()` or `Result<(), E: Debug>`.
    pub trait IntoTestResult {
        /// Converts to `Result<(), String>`.
        fn into_test_result(self) -> Result<(), String>;
    }

    impl IntoTestResult for () {
        fn into_test_result(self) -> Result<(), String> {
            Ok(())
        }
    }

    impl<E: Debug> IntoTestResult for Result<(), E> {
        fn into_test_result(self) -> Result<(), String> {
            self.map_err(|e| format!("{e:?}"))
        }
    }

    /// First shuffle seed (the following ones are consecutive).
    pub const SHUFFLE_SEED_BASE: u64 = 0x5052_4953_4d00;

    /// Runs a `#[prism_test]`: `seeds == 0` → once without shuffle.
    pub fn run(name: &str, seeds: u64, body: impl Fn(&mut GpuTestContext) -> Result<(), String>) {
        let shuffle = cfg!(feature = "shuffle");
        let runs = if seeds > 0 && !shuffle {
            println!(
                "prism_test {name}: shuffle_seeds = {seeds} ignored (prism_test's `shuffle` \
                 feature is off); running once"
            );
            1
        } else {
            seeds.max(1)
        };
        for i in 0..runs {
            let seed = (seeds > 0 && shuffle).then_some(SHUFFLE_SEED_BASE + i);
            let config = GpuTestConfig {
                shuffle_seed: seed,
                ..default()
            };
            let Some(mut gpu) = GpuTestContext::with_config(config) else {
                println!("SKIP {name}: no GPU adapter (or PRISM_SKIP_GPU)");
                return;
            };
            if let Err(e) = body(&mut gpu) {
                panic!("{name} (shuffle_seed {seed:?}): {e}");
            }
            if let Some(s) = seed {
                println!("prism_test {name}: ok with shuffle_seed {s:#x}");
            }
        }
    }
}
