//! Recovery do device (bead E2_REC; spike F e phase-0 §3.4).
//!
//! O [`PrismGpuPlugin`](crate::PrismGpuPlugin) instala um **wrapper** sobre o
//! `RenderErrorHandler` do Bevy:
//!
//! - o handler que estava instalado (o do usuário, ou o padrão do Bevy, que sai do app) fica no
//!   recurso [`UserRenderErrorHandler`] e continua a decidir a política. Se o usuário inserir um
//!   `RenderErrorHandler` novo depois (por exemplo no `Startup`), o Prism move-o para lá e volta a
//!   instalar o wrapper no frame seguinte;
//! - quando a decisão é `Recover`, o Prism emite [`GpuStateLost`] no main world (com a lista dos
//!   buffers só-GPU, que voltam vazios), conta a recuperação em [`GpuRecoveryState`] e abre uma
//!   janela de tolerância: erros **residuais** do device antigo entregues logo depois (regra 4)
//!   viram outro `Recover` silencioso, em vez de parar o app;
//! - um `poll` não bloqueante do device por frame (regra 3) faz o `DeviceLost` ser percebido no
//!   frame seguinte, e não ~140 frames depois.
//!
//! O que volta sozinho depois do recover: todo recurso `init_gpu_resource` do Prism (pipelines e
//! bind groups dos kernels, o ring de readback), e os `GpuBuffer` com `keep_cpu_copy` (o Bevy
//! re-envia os `ShaderBuffer` com `RenderAssetUsages::MAIN_WORLD`). Buffers só-GPU voltam
//! zerados: jobs `RunOnce` marcados com `RerunOnRecovery` (no `prism_compute`) rodam de novo.
//!
//! Para recuperar, o handler do usuário tem de devolver `Recover`. Há dois prontos:
//! [`recover_on_device_lost`] e [`always_recover`].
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
//!             warn!("GPU perdida ({:?}); {} buffers só-GPU zerados", ev.error, ev.gpu_only_buffers.len());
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
/// Tipos do tratamento de erros do Bevy (reexportados da `prism_bevy_compat`).
pub use prism_bevy_compat::error::{
    ErrorType, RenderCreation, RenderError, RenderErrorHandler, RenderErrorPolicy, WgpuSettings,
};
use prism_bevy_compat::error::{RenderDevice, poll_device};
use prism_bevy_compat::render::ShaderBuffer;
use prism_bevy_compat::schedule::{Render, RenderApp, RenderStartup, RenderSystems};

/// Assinatura de um `RenderErrorHandler` do Bevy (`(erro, main world, render world)`).
pub type RenderErrorHandlerFn =
    for<'a> fn(&'a RenderError, &'a mut World, &'a mut World) -> RenderErrorPolicy;

/// Configuração do recovery (main world).
#[derive(Resource, Clone)]
pub struct GpuRecoverySettings {
    /// Frames, depois de concluído um recover, em que um novo erro ainda é tratado como
    /// residual do device antigo (regra 4). Erros enquanto o recover ainda não terminou são
    /// sempre residuais. Padrão: 3.
    pub residual_window_frames: u32,
    /// Máximo de recuperações (não conta residuais). Acima disso o wrapper devolve
    /// `StopRendering` e envia `AppExit::error()`, para não ficar em laço com um erro
    /// persistente. Padrão: 8.
    pub max_recoveries: u32,
    /// Configuração do device novo usada por [`recover_on_device_lost`], [`always_recover`] e
    /// pelos `Recover` residuais. Padrão: `WgpuSettings::default()`.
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

/// O handler "de verdade" (do usuário ou o padrão do Bevy), chamado pelo wrapper do Prism.
#[derive(Resource, Clone, Copy)]
pub struct UserRenderErrorHandler(pub RenderErrorHandlerFn);

/// Mensagem (main world): o device foi perdido e vai ser recriado (`Recover`).
///
/// Escrita no extract em que o Prism decidiu recuperar, antes do device novo existir; o
/// `RenderStartup` roda de novo antes do próximo frame renderizado.
#[derive(Message, Debug, Clone)]
pub struct GpuStateLost {
    /// Tipo do erro que causou a perda.
    pub error: ErrorType,
    /// Descrição do wgpu.
    pub description: String,
    /// Número desta recuperação (1, 2, ...).
    pub recovery: u32,
    /// `ShaderBuffer`s sem cópia na CPU (`RenderAssetUsages` sem `MAIN_WORLD`): voltam **zerados**
    /// do recover e têm de ser recalculados (ex.: jobs com `RerunOnRecovery`).
    pub gpu_only_buffers: Vec<AssetId<ShaderBuffer>>,
}

/// Estado do recovery (main world). Só leitura para o usuário.
#[derive(Resource, Debug, Default, Clone)]
pub struct GpuRecoveryState {
    recoveries: u32,
    residual: u32,
    pending: bool,
    last_completed_frame: Option<u32>,
    seen_generation: u64,
}

impl GpuRecoveryState {
    /// Recuperações pedidas até agora (sem contar residuais).
    pub fn recoveries(&self) -> u32 {
        self.recoveries
    }

    /// Erros residuais absorvidos (regra 4).
    pub fn residual_errors(&self) -> u32 {
        self.residual
    }

    /// `true` entre o `Recover` e o fim do `RenderStartup` com o device novo.
    pub fn is_recovering(&self) -> bool {
        self.pending
    }
}

/// Geração do device: incrementada a cada execução do `RenderStartup` (1 na inicialização,
/// +1 a cada recover concluído). O mesmo contador nos dois mundos.
#[derive(Resource, Clone, Default, Debug)]
pub struct GpuDeviceGeneration(Arc<AtomicU64>);

impl GpuDeviceGeneration {
    /// Geração atual.
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

fn bump_generation(generation: Res<GpuDeviceGeneration>) {
    generation.0.fetch_add(1, Ordering::AcqRel);
}

/// `poll` não bloqueante por frame (regra 3 da phase-0 §3.4).
fn poll_every_frame(device: Res<RenderDevice>) {
    poll_device(&device);
}

/// Handler pronto: `Recover` em `DeviceLost`; para os outros erros, o comportamento padrão do
/// Bevy (loga e sai do app).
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

/// Handler pronto: `Recover` para qualquer erro (`DeviceLost`, `Validation`, `OutOfMemory`,
/// `Internal`). Útil em testes e em apps que preferem continuar a qualquer custo; o
/// [`GpuRecoverySettings::max_recoveries`] evita um laço infinito.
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

/// Um erro de GPU visto pelo handler do Prism (`docs/phase-4-design.md` §4.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuErrorRecord {
    /// Tipo.
    pub ty: ErrorType,
    /// Descrição do wgpu.
    pub description: String,
    /// Dono pelo label: `prism_kernel_<nome>`, `prism_material_<nome>_<pass>`, `prism_job_..`;
    /// `None` = sem dono (erro do Bevy ou sem label).
    pub owner: Option<String>,
    /// `FrameCount` do main world.
    pub frame: u32,
    /// O dono foi posto em quarentena e o erro ignorado (o app segue sem recriar o device).
    pub quarantined: bool,
}

/// Erros de GPU vistos pelo handler (main world). O inspector e o overlay de erros leem daqui;
/// guarda os últimos 256.
#[derive(Resource, Default, Debug, Clone)]
pub struct GpuErrorLog {
    /// Do mais antigo ao mais novo.
    pub entries: Vec<GpuErrorRecord>,
    /// Total desde o início (inclusive os descartados).
    pub total: u64,
}

/// Quarentena (§4.6, só com a feature `debug` ou o inspector): um erro de **validação** cujo
/// dono é achado pelo label é ignorado (`RenderErrorPolicy::Ignore`) em vez de ir para a
/// política do usuário, e o dono é desligado pelo `prism_compute` (job: `Paused` + erro). Sem
/// isto, a política continua a da Fase 2.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuErrorQuarantine {
    /// Liga a quarentena.
    pub enabled: bool,
}

/// Os últimos dispatches gravados pelo Prism (`(nome do nó, workgroups)`), partilhados entre o
/// render world (que grava) e o handler de erros (que lê): o wgpu 30 sem a feature `debug` não
/// põe labels nas mensagens de validação de um dispatch (`<Enable the debug feature to see the
/// name>`), mas põe os workgroups (`[70000, 2, 1]`). É o plano B da atribuição (§4.6, R7).
#[derive(Resource, Clone, Default)]
pub struct RecentDispatches(Arc<std::sync::Mutex<std::collections::VecDeque<DispatchRecord>>>);

/// `(nome do nó, workgroups)`.
type DispatchRecord = (String, [u32; 3]);

impl RecentDispatches {
    /// Quantos guarda (os mais novos).
    pub const CAP: usize = 512;

    /// Registra um dispatch direto do nó `name`.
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

    /// O nó do dispatch mais recente com `workgroups`.
    pub fn find(&self, workgroups: [u32; 3]) -> Option<String> {
        let v = self.0.lock().ok()?;
        v.iter()
            .rev()
            .find(|(_, w)| *w == workgroups)
            .map(|(n, _)| n.clone())
    }
}

/// Os workgroups `[x, y, z]` citados numa mensagem do wgpu ("dimension ([70000, 2, 1])").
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

/// O dono de um erro pelo label na descrição do wgpu: o primeiro
/// `prism_(material|kernel|job)_[a-z0-9_]+` (labels auxiliares como `prism_kernel_bind_group`,
/// `prism_kernel_uniform`, `prism_kernel_empty`, `prism_kernel_debug_*` e
/// `prism_kernel_view_bind_group` não contam como dono).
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
        let kind_ok = ["prism_material_", "prism_kernel_", "prism_job_"]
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

/// O `RenderErrorHandler` que o Prism instala. Lê o estado dos recursos (o handler é um `fn`
/// sem captura).
pub fn prism_error_handler(
    error: &RenderError,
    main_world: &mut World,
    render_world: &mut World,
) -> RenderErrorPolicy {
    let frame = main_world.get_resource::<FrameCount>().map_or(0, |f| f.0);
    // §4.6: atribuição pelo label e quarentena (antes da política do usuário).
    // Pelo label; sem label, pelos workgroups de um dispatch gravado pelo Prism.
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
            "prism: erro de GPU atribuído a `{}` ({:?}); quarentena, o app continua",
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
            "prism: erro residual do device anterior ignorado ({:?}: {}); recriando o device",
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
                "prism: {} recuperações do device; desistindo ({:?}: {})",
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
            "prism: recuperando o device (#{}) depois de {:?}",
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

/// Move o handler atual para [`UserRenderErrorHandler`] e instala o wrapper.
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

/// `First`: reinstala o wrapper se o usuário trocou o `RenderErrorHandler`; marca o fim de um
/// recover quando a geração do device avança.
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
            info!("prism: device recriado (geração {generation})");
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
        // Idempotente: não embrulha o próprio wrapper.
        install(&mut w);
        assert_eq!(
            w.resource::<UserRenderErrorHandler>().0 as usize,
            user_stop as RenderErrorHandlerFn as usize
        );
    }

    fn err(ty: ErrorType) -> RenderError {
        RenderError {
            ty,
            description: "teste".into(),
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

        // 2º erro antes de o recover terminar: residual, sem nova mensagem.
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
        // Sem dono: vai para a política do usuário.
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
