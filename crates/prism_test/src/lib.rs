//! Harness de testes de GPU headless do Prism (bead E2_TEST, `docs/proposal.md` §14).
//!
//! - [`GpuTestContext`]: um `App` do Bevy **sem janela**, com os plugins do Prism, que o teste
//!   avança frame a frame. Cria buffers ([`GpuTestContext::buffer`],
//!   [`GpuTestContext::buffer_uninit`]), roda um kernel até ele ter executado uma vez
//!   ([`GpuTestContext::run`]) e lê buffers de volta ([`GpuTestContext::read`]).
//! - `#[prism_test]`: transforma `fn t(gpu: &mut GpuTestContext)` num `#[test]` que imprime
//!   `SKIP` e passa quando não há adapter de GPU (ou com `PRISM_SKIP_GPU=1`).
//! - `#[prism_test(shuffle_seeds = N)]`: roda o teste N vezes, cada uma com um contexto novo e
//!   uma semente de `ScheduleBuildSettings::shuffle_seed` diferente em **todos** os schedules
//!   (main e render world). Exige a feature `shuffle` (que liga a feature `debug` do
//!   `bevy_ecs` e recompila o Bevy; ver `docs/phase-2-design.md`). Sem ela, roda uma vez e avisa.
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
//! Os testes do mesmo binário são serializados (um `App` de GPU por vez). Os shaders são
//! carregados de `<crate>/assets/` (o `CARGO_MANIFEST_DIR` da crate testada).
//!
//! Golden images (Fase 3, `docs/phase-3-design.md` §6): [`preview`] renderiza cenas fixas sem
//! janela ([`GpuTestContext::render_material_preview`],
//! [`GpuTestContext::render_preview_with`]) e [`golden`] compara imagens
//! ([`GpuTestContext::assert_images_match`], [`GpuTestContext::assert_golden`]) com as
//! tolerâncias [`Tolerance`]. Com a feature `2d`, `preview2d` faz o mesmo numa `Camera2d`
//! (`GpuTestContext::render_preview_2d`); [`PreviewSettings::post`] põe efeitos de
//! pós-processamento na câmera do preview (Fase 5 §6.1).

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
pub mod preview;
#[cfg(feature = "2d")]
pub mod preview2d;

pub use golden::{ImageDiff, Rgba8Image, Tolerance};
pub use hot::HotAssets;
pub use logs::CapturedLog;
pub use preview::{
    PrepassSet, PreviewAnchors, PreviewPost, PreviewScene, PreviewSession, PreviewSettings,
    row_materials,
};
#[cfg(feature = "2d")]
pub use preview2d::{PreviewAnchors2d, PreviewScene2d, PreviewSettings2d};

/// Frames máximos que [`GpuTestContext::run`]/[`GpuTestContext::read`] esperam por padrão.
pub const DEFAULT_FRAME_BUDGET: u32 = 600;

/// Tempo máximo (real) que uma espera aguarda, além do limite de frames.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// Configuração do [`GpuTestContext`].
#[derive(Clone, Debug, Default)]
pub struct GpuTestConfig {
    /// Mantém o `PipelinedRenderingPlugin` (padrão: desligado, para o render de cada
    /// `update()` terminar dentro dele e a latência ser mínima e determinística).
    pub pipelined: bool,
    /// Semente de `ScheduleBuildSettings::shuffle_seed` para todos os schedules (só com a
    /// feature `shuffle`; sem ela é ignorada).
    pub shuffle_seed: Option<u64>,
    /// Fonte de assets `Default` em memória com watcher falso ([`hot`], Fase 4 §6.1): os
    /// arquivos de `<crate>/assets/` são copiados para a memória e
    /// [`GpuTestContext::hot_assets`] os modifica como um editor.
    pub hot_reload: bool,
}

/// Um teste de GPU por vez no mesmo processo.
static GPU_LOCK: Mutex<()> = Mutex::new(());
/// O `LogPlugin` só pode ser inicializado uma vez por processo.
static LOG_INIT: AtomicBool = AtomicBool::new(false);

/// Contexto de teste de GPU headless (sem janela). Ver o [módulo](self).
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
    /// Contexto com a configuração padrão, ou `None` sem adapter de GPU (ou com
    /// `PRISM_SKIP_GPU`).
    pub fn new() -> Option<Self> {
        Self::with_config(GpuTestConfig::default())
    }

    /// Contexto com `config`, ou `None` sem adapter de GPU (ou com `PRISM_SKIP_GPU`).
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
            // Avisos e erros capturados para `GpuTestContext::logs` (Fase 5 §5.7).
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
        // Sem render world (o `RenderPlugin` não achou backend): trata como sem GPU.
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

    /// A pasta de assets em memória (só com [`GpuTestConfig::hot_reload`]).
    pub fn hot_assets(&self) -> Option<&HotAssets> {
        self.hot.as_ref()
    }

    /// Nome e backend do adapter em uso.
    pub fn adapter_name(&self) -> &str {
        &self.adapter
    }

    /// Semente de shuffle aplicada (só com a feature `shuffle`).
    pub fn shuffle_seed(&self) -> Option<u64> {
        if cfg!(feature = "shuffle") {
            self.shuffle_seed
        } else {
            None
        }
    }

    /// O `App` (para adicionar sistemas, recursos e plugins; plugins só antes do primeiro
    /// frame).
    pub fn app(&mut self) -> &mut App {
        &mut self.app
    }

    /// O main world.
    pub fn world(&self) -> &World {
        self.app.world()
    }

    /// O main world (mutável).
    pub fn world_mut(&mut self) -> &mut World {
        self.app.world_mut()
    }

    /// Frames máximos das esperas de [`Self::run`]/[`Self::read`] (padrão
    /// [`DEFAULT_FRAME_BUDGET`]).
    pub fn set_frame_budget(&mut self, frames: u32) {
        self.frame_budget = frames;
    }

    /// Registra o kernel `K` (idempotente). [`Self::run`] já faz isso; chame antes quando o
    /// kernel for spawnado à mão. Funciona também depois do primeiro frame.
    pub fn add_kernel<K: Kernel>(&mut self) -> &mut Self {
        self.app.add_kernel::<K>();
        if self.started {
            prism_compute::init_kernel_render_resources::<K>(&mut self.app);
        }
        self
    }

    /// Acesso ao `SystemParam` [`GpuAssets`].
    pub fn assets<R>(&mut self, f: impl FnOnce(&mut GpuAssets) -> R) -> R {
        let world = self.app.world_mut();
        let mut state = SystemState::<GpuAssets>::new(world);
        let mut gpu = state
            .get_mut(world)
            .expect("GpuAssets: faltam Assets<ShaderBuffer>/Assets<Image>");
        let r = f(&mut gpu);
        state.apply(world);
        r
    }

    /// Buffer com dados iniciais (com cópia na CPU).
    pub fn buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T> {
        self.assets(|g| g.buffer(data))
    }

    /// Buffer só-GPU de `len` elementos, sem dados iniciais.
    pub fn buffer_uninit<T: GpuType>(&mut self, len: u64) -> GpuBuffer<T> {
        self.assets(|g| g.buffer_uninit::<T>(len))
    }

    /// Buffer a partir de um [`GpuBufferDesc`].
    pub fn buffer_desc<T: GpuType>(&mut self, desc: GpuBufferDesc<T>) -> GpuBuffer<T> {
        self.assets(|g| g.buffer_desc(desc))
    }

    /// Spawna uma entidade no main world.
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

    /// Roda um frame (inicializa o app no primeiro).
    pub fn update(&mut self) {
        self.ensure_started();
        self.app.update();
    }

    /// Roda `n` frames.
    pub fn update_n(&mut self, n: u32) {
        for _ in 0..n {
            self.update();
        }
    }

    /// Roda frames até `done(world)` (verificado depois de cada frame) ou entra em pânico
    /// depois de `max_frames` frames (ou [`DEFAULT_TIMEOUT`]). Devolve quantos frames rodou.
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
                    "prism_test: o app pediu para sair ({exit:?}) esperando {what}; em geral é um \
                     erro de render (ver o log `Caught rendering error`)"
                );
            }
            if start.elapsed() > DEFAULT_TIMEOUT {
                break;
            }
        }
        panic!(
            "prism_test: timeout esperando {what} ({max_frames} frames / {:?})",
            DEFAULT_TIMEOUT
        );
    }

    /// Roda `kernel` uma vez com `dispatch` (`RunOnce` + `PipelinePolicy::BlockOnFirstUse`) e
    /// espera até o dispatch ter executado. Entra em pânico com a mensagem do `JobStatus` se o
    /// kernel falhar a validação ou a criação do pipeline.
    pub fn run<K: Kernel>(&mut self, kernel: K, dispatch: Dispatch) {
        self.add_kernel::<K>();
        let job = self.spawn((kernel, dispatch, RunOnce, PipelinePolicy::BlockOnFirstUse));
        let mut error = None;
        let budget = self.frame_budget;
        self.update_until(&format!("o kernel {}", K::NAME), budget, |w| {
            let e = w.entity(job);
            if let Some(JobStatus::Error(msg)) = e.get::<JobStatus>() {
                error = Some(msg.clone());
                return true;
            }
            e.contains::<Paused>() && !e.contains::<RunOnce>()
        });
        self.app.world_mut().despawn(job);
        if let Some(msg) = error {
            panic!("prism_test: o kernel {} falhou: {msg}", K::NAME);
        }
    }

    /// Lê `buffer` de volta da GPU (readback do Prism) e devolve o conteúdo.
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
        self.update_until("o readback", budget, |_| {
            slot.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
        });
        let data = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
        data.unwrap_or_default()
    }
}

/// Aplica a semente de shuffle a todos os schedules do main e do render world.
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

/// Caminhos usados pelo código gerado por `#[prism_test]`. Não é API pública.
#[doc(hidden)]
pub mod __private {
    use super::*;

    /// Resultado aceito no corpo de um `#[prism_test]`: `()` ou `Result<(), E: Debug>`.
    pub trait IntoTestResult {
        /// Converte para `Result<(), String>`.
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

    /// Primeira semente de shuffle (as seguintes são consecutivas).
    pub const SHUFFLE_SEED_BASE: u64 = 0x5052_4953_4d00;

    /// Executa um `#[prism_test]`: `seeds == 0` → uma vez sem shuffle.
    pub fn run(name: &str, seeds: u64, body: impl Fn(&mut GpuTestContext) -> Result<(), String>) {
        let shuffle = cfg!(feature = "shuffle");
        let runs = if seeds > 0 && !shuffle {
            println!(
                "prism_test {name}: shuffle_seeds = {seeds} ignorado (feature `shuffle` do \
                 prism_test desligada); rodando 1 vez"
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
                println!("SKIP {name}: sem adapter de GPU (ou PRISM_SKIP_GPU)");
                return;
            };
            if let Err(e) = body(&mut gpu) {
                panic!("{name} (shuffle_seed {seed:?}): {e}");
            }
            if let Some(s) = seed {
                println!("prism_test {name}: ok com shuffle_seed {s:#x}");
            }
        }
    }
}
