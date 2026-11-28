//! Modelo de dados do inspector, sem UI (`docs/phase-4-design.md` §5.1, prism-sjr.13).
//!
//! - [`InspectorCorePlugin`]: registra o modelo, os comandos e a coleta de erros. Sem UI, sem
//!   Feathers, sem janela: os testes usam o mesmo caminho que a UI.
//! - [`Inspector`]: `SystemParam` de leitura (materiais, jobs, buffers, texturas, grafo, erros e
//!   os relatórios de pixel/thread/NaN do `prism_debug`).
//! - [`InspectorCommand`]: os pedidos da UI e dos testes (set/save de materiais, pausa de jobs,
//!   seleção de pixel/thread, leitura de buffer, ..), aplicados no `Update`.
//!
//! O modelo é atualizado no `Last` só com o inspector ligado ([`InspectorEnabled`]) ou quando um
//! teste pede ([`refresh_now`]). Os erros são coletados sempre ([`ErrorLog`]): o overlay de erros
//! do `prism_inspector` lê daqui com o inspector fechado.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_inspector_core::{Inspector, InspectorCorePlugin, InspectorEnabled};
//!
//! fn report(inspector: Inspector) {
//!     for m in inspector.materials() {
//!         info!("{} ({} params, salvo: {})", m.name, m.params.len(), !m.unsaved);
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

pub mod command;
pub mod errors;
pub mod layout;
pub mod model;
pub mod pipelines;
mod refresh;
pub mod standard;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use bevy::asset::{AssetPath, UntypedAssetId};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_debug::{DebugReports, NanReport, PixelReport, ThreadReport};

pub use command::{CommandOutcome, InspectorCommand, InspectorPaused, editor_command, set_field};
pub use errors::{ErrorLog, owner_of_label};
pub use model::*;
pub use pipelines::PrismPipelines;
pub use refresh::HISTORY;

/// Liga o inspector: o modelo é atualizado todo frame, os timings de GPU do Prism ficam ligados
/// e os pipelines são copiados do render world todo frame.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InspectorEnabled(pub bool);

/// Conjuntos de sistemas do inspector.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InspectorSystems {
    /// `Update`: aplica os [`InspectorCommand`].
    Commands,
    /// `Last`: coleta erros e atualiza o modelo.
    Refresh,
}

/// O modelo (ver o [módulo](self)); leia pelo [`Inspector`].
#[derive(Resource, Default, Debug, Clone)]
pub struct InspectorModel {
    /// Materiais.
    pub materials: Vec<MaterialEntry>,
    /// Jobs.
    pub jobs: Vec<JobEntry>,
    /// Buffers.
    pub buffers: Vec<BufferEntry>,
    /// Texturas.
    pub textures: Vec<TextureEntry>,
    /// Grafo.
    pub graph: GraphSnapshot,
    /// Erros (cópia do [`ErrorLog`]).
    pub errors: Vec<ErrorEntry>,
    /// `FrameCount` da última atualização.
    pub frame: u32,
    /// Cresce a cada atualização.
    pub generation: u64,
}

/// Estado interno dos comandos (edições não salvas, leituras de buffer, ..).
#[derive(Resource, Default)]
pub struct InspectorState {
    unsaved: HashSet<UntypedAssetId>,
    sources: HashMap<AssetPath<'static>, HashMap<String, ValueSource>>,
    reads: HashMap<AssetId<ShaderBuffer>, (Range<u64>, Entity)>,
    stepping: Vec<Entity>,
    history: refresh::History,
    timing_frame: u64,
    texel: Option<TexelValue>,
    last: Option<CommandOutcome>,
}

impl InspectorState {
    /// Resultado do último comando que pode falhar.
    pub fn last_outcome(&self) -> Option<&CommandOutcome> {
        self.last.as_ref()
    }

    /// O último texel lido.
    pub fn texel(&self) -> Option<&TexelValue> {
        self.texel.as_ref()
    }
}

/// Leitura do modelo do inspector (ver o [módulo](self)).
#[derive(SystemParam)]
pub struct Inspector<'w> {
    model: Res<'w, InspectorModel>,
    state: Res<'w, InspectorState>,
    reports: Option<Res<'w, DebugReports>>,
}

impl Inspector<'_> {
    /// Materiais (tipados e dinâmicos).
    pub fn materials(&self) -> impl Iterator<Item = &MaterialEntry> + '_ {
        self.model.materials.iter()
    }

    /// Um material pelo id.
    pub fn material(&self, id: UntypedAssetId) -> Option<&MaterialEntry> {
        self.model.materials.iter().find(|m| m.id == id)
    }

    /// Jobs de compute.
    pub fn jobs(&self) -> impl Iterator<Item = &JobEntry> + '_ {
        self.model.jobs.iter()
    }

    /// Buffers (`ShaderBuffer` com `STORAGE`).
    pub fn buffers(&self) -> impl Iterator<Item = &BufferEntry> + '_ {
        self.model.buffers.iter()
    }

    /// Texturas.
    pub fn textures(&self) -> impl Iterator<Item = &TextureEntry> + '_ {
        self.model.textures.iter()
    }

    /// O grafo da GPU do frame.
    pub fn graph(&self) -> &GraphSnapshot {
        &self.model.graph
    }

    /// Erros.
    pub fn errors(&self) -> impl Iterator<Item = &ErrorEntry> + '_ {
        self.model.errors.iter()
    }

    /// Relatório do inspetor de pixel.
    pub fn pixel(&self) -> Option<&PixelReport> {
        self.reports.as_ref()?.pixel.as_ref()
    }

    /// Relatório do inspetor de thread.
    pub fn thread(&self) -> Option<&ThreadReport> {
        self.reports.as_ref()?.thread.as_ref()
    }

    /// Relatório do detector de NaN/Inf.
    pub fn nan(&self) -> Option<&NanReport> {
        self.reports.as_ref()?.nan.as_ref()
    }

    /// O último texel lido ([`InspectorCommand::ReadTexel`]).
    pub fn texel(&self) -> Option<&TexelValue> {
        self.state.texel()
    }

    /// Resultado do último comando que pode falhar (save, set, troca).
    pub fn last_outcome(&self) -> Option<&CommandOutcome> {
        self.state.last_outcome()
    }

    /// O modelo inteiro.
    pub fn model(&self) -> &InspectorModel {
        &self.model
    }
}

/// Atualiza o modelo agora (testes; a UI usa o `Last` com o [`InspectorEnabled`]).
pub fn refresh_now(world: &mut World) {
    refresh::refresh(world);
}

/// Plugin do modelo (ver o [módulo](self)). Adicione depois dos plugins do Prism.
pub struct InspectorCorePlugin;

impl Plugin for InspectorCorePlugin {
    fn build(&self, app: &mut App) {
        prism_debug::install(app);
        app.init_resource::<InspectorModel>()
            .init_resource::<InspectorEnabled>()
            .init_resource::<InspectorState>()
            .init_resource::<ErrorLog>()
            .init_resource::<prism_compute::PrismTimingSettings>()
            .add_message::<InspectorCommand>()
            .configure_sets(Update, InspectorSystems::Commands)
            .configure_sets(Last, InspectorSystems::Refresh)
            .add_systems(
                Update,
                command::apply_commands.in_set(InspectorSystems::Commands),
            )
            // prism-0cz.28: o `*` sai quando o arquivo recarregado iguala o valor em memória.
            .add_systems(
                Last,
                command::clear_unsaved_on_reload.before(InspectorSystems::Refresh),
            )
            .add_systems(
                Last,
                (
                    sync_enabled,
                    errors::collect_errors,
                    refresh::refresh.run_if(|e: Res<InspectorEnabled>| e.0),
                )
                    .chain()
                    .in_set(InspectorSystems::Refresh),
            );
        pipelines::build(app);
        // §4.6: a quarentena só com a feature `debug`.
        #[cfg(feature = "debug")]
        app.insert_resource(prism_gpu::GpuErrorQuarantine { enabled: true });
    }
}

/// Liga/desliga o que custa só com o inspector aberto (timings de GPU, cópia dos pipelines).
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
