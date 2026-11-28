//! Nível 3 (proposta §7.4): [`GpuCommands`], dispatches imperativos gravados por qualquer sistema
//! do main world, e [`GpuAlgorithm`], a base dos algoritmos de várias etapas (`prism_std`).

use bevy::ecs::system::SystemParam;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_gpu::{GpuBuffer, GpuType};
use prism_graph::{Access, GpuResource, GpuStage};

use crate::double::{SwapState, Swappable};
use crate::job::{AsImageHandle, Dispatch, JobSeq, PipelinePolicy};
use crate::render::ExtractedStep;
use crate::step::{ComputeStep, IntoComputeStep, StepOptions, hash_key, plan_step};

/// Um comando gravado.
pub(crate) struct RecordedCommand {
    kernel: ComputeStep,
    dispatch: Option<Dispatch>,
    stage: Option<GpuStage>,
    label: Option<String>,
    labels: Vec<String>,
    after: Vec<String>,
    before: Vec<String>,
    order: i32,
    policy: PipelinePolicy,
    seq: u64,
    /// Grupo atômico (`GpuCommands::run`); 0 = comando avulso.
    group: u64,
    /// Frames em que o comando já foi adiado (shader/variante ainda carregando).
    deferred: u32,
}

pub(crate) enum QueueItem {
    Dispatch(Box<RecordedCommand>),
    /// Troca de um recurso duplo (e o grupo atômico a que pertence; 0 = avulsa).
    Swap(SwapState, u64),
}

impl QueueItem {
    fn group(&self) -> u64 {
        match self {
            QueueItem::Dispatch(c) => c.group,
            QueueItem::Swap(_, g) => *g,
        }
    }

    fn set_group(&mut self, group: u64) {
        match self {
            QueueItem::Dispatch(c) => c.group = group,
            QueueItem::Swap(_, g) => *g = group,
        }
    }
}

/// Frames que um comando pode ficar adiado (shader ainda carregando) antes de ser descartado.
pub const MAX_COMMAND_DEFER_FRAMES: u32 = 600;

/// Comandos gravados neste frame (main world), na ordem de gravação.
#[derive(Resource, Default)]
pub struct GpuCommandQueue {
    items: Vec<QueueItem>,
    pub(crate) triggers: Vec<Entity>,
    next_group: u64,
}

impl GpuCommandQueue {
    /// Número de itens gravados ainda não planejados (dispatches e trocas), incluindo os
    /// adiados de frames anteriores porque um shader ainda estava carregando. Depois do
    /// `PostUpdate`, `is_empty()` quer dizer que tudo o que foi gravado foi planejado e roda
    /// neste frame.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` se não há comandos pendentes.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Há itens ou disparos a planejar (atividade do compute, [`crate::activity`]).
    pub(crate) fn has_work(&self) -> bool {
        !self.items.is_empty() || !self.triggers.is_empty()
    }
}

/// `SystemParam` para gravar dispatches de compute de qualquer sistema do main world.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/burst.wesl")]
/// struct SpawnBurst {
///     #[storage(read_write)] particles: GpuBuffer<Vec4>,
///     #[uniform] origin: Vec4,
/// }
///
/// #[derive(Component)]
/// struct Emitter { buffer: GpuBuffer<Vec4>, pos: Vec3 }
///
/// fn explode(mut gpu: GpuCommands, q: Query<&Emitter>, keys: Res<ButtonInput<KeyCode>>) {
///     if keys.just_pressed(KeyCode::Space) {
///         for e in &q {
///             gpu.dispatch(SpawnBurst { particles: e.buffer.clone(), origin: e.pos.extend(1.0) })
///                 .threads(500)
///                 .stage(GpuStage::FrameStart)
///                 .label("burst");
///         }
///     }
/// }
/// ```
///
/// - Os comandos de um frame são planejados no `PostUpdate` ([`PrismComputeSystems::PlanDynamic`]),
///   viram nós do grafo da GPU (acessos tirados do kernel) e rodam **uma vez**, naquele frame.
///   Grave em `Update` (ou antes do `PrismComputeSystems::PlanDynamic`); o que for gravado depois
///   roda no frame seguinte.
/// - **Ordem**: dentro do mesmo estágio (explícito ou inferido), os comandos rodam na ordem de
///   gravação (restrição dura, mesmo entre sistemas diferentes: vale a ordem em que os sistemas
///   rodaram). Os dados ainda ordenam os comandos em relação aos jobs.
/// - **Pipeline**: por padrão `PipelinePolicy::BlockOnFirstUse` (um comando é um evento: no
///   primeiro uso o frame espera o pipeline compilar). Um comando cujo shader (ou variante)
///   ainda não carregou é **adiado** para o frame seguinte, junto com tudo o que foi gravado
///   depois dele (a fila é FIFO: a ordem de gravação se mantém); depois de
///   [`MAX_COMMAND_DEFER_FRAMES`] frames é descartado com aviso. Um comando com erro é
///   descartado (com log). Os comandos de um [`GpuAlgorithm`] são atômicos ([`Self::run`]).
/// - Recursos duplos (`ping_pong`) trocam depois de cada comando (auto-swap); [`Self::swap`]
///   troca explicitamente entre dois comandos.
/// - Kernels tipados têm de estar registrados (`add_kernel`); `#[view]` não é aceito.
///
/// [`PrismComputeSystems::PlanDynamic`]: crate::PrismComputeSystems::PlanDynamic
#[derive(SystemParam)]
pub struct GpuCommands<'w> {
    queue: ResMut<'w, GpuCommandQueue>,
}

impl GpuCommands<'_> {
    /// Grava um dispatch de `kernel` (um `#[derive(Kernel)]` ou um `ComputeJob`). Diga o tamanho
    /// com `.threads(n)`, `.workgroups(..)`, `.per_element(..)`, `.per_pixel(..)`,
    /// `.indirect(..)` ou `.with(Dispatch)`.
    pub fn dispatch(&mut self, kernel: impl IntoComputeStep) -> DispatchBuilder<'_> {
        self.queue
            .items
            .push(QueueItem::Dispatch(Box::new(RecordedCommand {
                kernel: kernel.into_compute_step(),
                dispatch: None,
                stage: None,
                label: None,
                labels: Vec::new(),
                after: Vec::new(),
                before: Vec::new(),
                order: 0,
                policy: PipelinePolicy::BlockOnFirstUse,
                seq: JobSeq::default().0,
                group: 0,
                deferred: 0,
            })));
        let Some(QueueItem::Dispatch(cmd)) = self.queue.items.last_mut() else {
            unreachable!()
        };
        DispatchBuilder { cmd }
    }

    /// Troca os lados de um recurso duplo entre o comando anterior e o próximo.
    pub fn swap(&mut self, double: &impl Swappable) {
        self.queue
            .items
            .push(QueueItem::Swap(double.swap_state().clone(), 0));
    }

    /// Grava um algoritmo (um ou mais dispatches). O [`RecordedRange`] devolvido aplica estágio,
    /// rótulo e ordem a todos os comandos que o algoritmo gravou.
    ///
    /// Os comandos de um algoritmo são **atômicos**: rodam todos no mesmo frame ou nenhum. Se
    /// um deles ainda espera o shader (ou uma variante nova) carregar, o algoritmo inteiro é
    /// adiado para o frame seguinte (ver [`GpuCommands`]); se um deles tem erro, nenhum roda.
    pub fn run(&mut self, algorithm: impl GpuAlgorithm) -> RecordedRange<'_> {
        let start = self.queue.items.len();
        algorithm.record(self);
        self.queue.next_group += 1;
        let group = self.queue.next_group;
        for item in &mut self.queue.items[start..] {
            item.set_group(group);
        }
        RecordedRange {
            items: &mut self.queue.items[start..],
        }
    }

    /// Comandos ainda na fila: os adiados de frames anteriores (shader ou variante ainda
    /// carregando) mais os gravados neste frame. Um sistema que grava o mesmo trabalho todo
    /// frame pode esperar `pending() == 0` antes de gravar, para não empilhar cópias enquanto
    /// os shaders carregam (elas rodariam todas juntas no primeiro frame pronto).
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_compute::prelude::*;
    /// fn every_frame(mut gpu: GpuCommands) {
    ///     if gpu.pending() > 0 {
    ///         return; // o trabalho do frame anterior ainda não rodou
    ///     }
    ///     // gpu.run(..);
    /// }
    /// ```
    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Dispara um job com [`RunManual`](crate::RunManual) (ou uma `ComputeSequence` com ele):
    /// uma execução por disparo, no próximo frame em que o pipeline estiver pronto.
    pub fn trigger(&mut self, entity: Entity) {
        self.queue.triggers.push(entity);
    }
}

/// Configura o último dispatch gravado por [`GpuCommands::dispatch`].
pub struct DispatchBuilder<'a> {
    cmd: &'a mut RecordedCommand,
}

impl DispatchBuilder<'_> {
    /// Tamanho do dispatch.
    pub fn with(self, dispatch: Dispatch) -> Self {
        self.cmd.dispatch = Some(dispatch);
        self
    }

    /// `n` threads em X.
    pub fn threads(self, n: u32) -> Self {
        self.with(Dispatch::threads(n))
    }

    /// Threads em 3D.
    pub fn threads_3d(self, v: UVec3) -> Self {
        self.with(Dispatch::threads_3d(v))
    }

    /// Workgroups fixos.
    pub fn workgroups(self, v: UVec3) -> Self {
        self.with(Dispatch::workgroups(v))
    }

    /// Uma thread por elemento de `buffer`.
    pub fn per_element<T: GpuType>(self, buffer: &GpuBuffer<T>) -> Self {
        self.with(Dispatch::per_element(buffer))
    }

    /// Uma thread por pixel de `image`.
    pub fn per_pixel(self, image: impl AsImageHandle) -> Self {
        self.with(Dispatch::per_pixel(image))
    }

    /// Workgroups lidos pela GPU de `args` no byte `offset`.
    pub fn indirect<T: GpuType>(self, args: &GpuBuffer<T>, offset: u64) -> Self {
        self.with(Dispatch::indirect(args, offset))
    }

    /// Estágio explícito (sem ele, inferido pelo grafo).
    pub fn stage(self, stage: GpuStage) -> Self {
        self.cmd.stage = Some(stage);
        self
    }

    /// Nome do nó (diagnósticos, timings, `GpuOrder`).
    pub fn label(self, label: impl Into<String>) -> Self {
        self.cmd.label = Some(label.into());
        self
    }

    /// Roda depois dos nós com o rótulo `label`.
    pub fn after(self, label: impl Into<String>) -> Self {
        self.cmd.after.push(label.into());
        self
    }

    /// Roda antes dos nós com o rótulo `label`.
    pub fn before(self, label: impl Into<String>) -> Self {
        self.cmd.before.push(label.into());
        self
    }

    /// Ordem explícita (como o `JobOrder`).
    pub fn order(self, order: i32) -> Self {
        self.cmd.order = order;
        self
    }

    /// Política de pipeline (padrão: `BlockOnFirstUse`).
    pub fn policy(self, policy: PipelinePolicy) -> Self {
        self.cmd.policy = policy;
        self
    }
}

/// Os comandos gravados por um [`GpuAlgorithm`] (ver [`GpuCommands::run`]).
pub struct RecordedRange<'a> {
    items: &'a mut [QueueItem],
}

impl RecordedRange<'_> {
    fn each(self, mut f: impl FnMut(&mut RecordedCommand)) -> Self {
        for i in self.items.iter_mut() {
            if let QueueItem::Dispatch(c) = i {
                f(c);
            }
        }
        self
    }

    /// Estágio de todos os comandos do algoritmo.
    pub fn stage(self, stage: GpuStage) -> Self {
        self.each(|c| c.stage = Some(stage))
    }

    /// Rótulo extra em todos os comandos (para `GpuOrder`/`.after(..)` de outros nós).
    pub fn label(self, label: impl Into<String>) -> Self {
        let l = label.into();
        self.each(|c| c.labels.push(l.clone()))
    }

    /// Todos os comandos rodam depois dos nós com o rótulo `label`.
    pub fn after(self, label: impl Into<String>) -> Self {
        let l = label.into();
        self.each(|c| c.after.push(l.clone()))
    }

    /// Todos os comandos rodam antes dos nós com o rótulo `label`.
    pub fn before(self, label: impl Into<String>) -> Self {
        let l = label.into();
        self.each(|c| c.before.push(l.clone()))
    }

    /// Número de dispatches gravados.
    pub fn len(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, QueueItem::Dispatch(_)))
            .count()
    }

    /// `true` se o algoritmo não gravou dispatches.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Um algoritmo de GPU que grava um ou mais dispatches (ex.: scan, sort, reduce do `prism_std`).
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/pass_step.wesl")]
/// struct PassStep { #[storage(ping_pong)] data: DoubleBuffer<u32>, #[uniform] step: UVec4 }
///
/// /// `n` passes sobre `data`, cada um lendo o resultado do anterior.
/// struct Passes { data: DoubleBuffer<u32>, n: u32 }
///
/// impl GpuAlgorithm for Passes {
///     fn record(self, gpu: &mut GpuCommands) {
///         for i in 0..self.n {
///             // Cada dispatch troca `data` (auto-swap): o próximo lê o que este escreveu.
///             gpu.dispatch(PassStep { data: self.data.clone(), step: UVec4::splat(i) })
///                 .per_element(self.data.front());
///         }
///     }
///
///     fn register(app: &mut App) {
///         app.add_kernel::<PassStep>();
///     }
/// }
///
/// fn system(mut gpu: GpuCommands, data: Res<MyData>) {
///     gpu.run(Passes { data: data.0.clone(), n: 4 }).stage(GpuStage::FrameStart).label("passes");
/// }
/// # #[derive(Resource)] struct MyData(DoubleBuffer<u32>);
/// // App::new().add_gpu_algorithm::<Passes>()
/// ```
pub trait GpuAlgorithm {
    /// Grava os dispatches (e trocas) do algoritmo.
    fn record(self, gpu: &mut GpuCommands);

    /// Registra o que o algoritmo precisa (kernels, módulos). Chamado por
    /// [`GpuAlgorithmAppExt::add_gpu_algorithm`].
    fn register(_app: &mut App)
    where
        Self: Sized,
    {
    }
}

/// Registro de algoritmos.
pub trait GpuAlgorithmAppExt {
    /// Chama `A::register(app)` (registra os kernels do algoritmo).
    fn add_gpu_algorithm<A: GpuAlgorithm>(&mut self) -> &mut Self;
}

impl GpuAlgorithmAppExt for App {
    fn add_gpu_algorithm<A: GpuAlgorithm>(&mut self) -> &mut Self {
        A::register(self);
        self
    }
}

// ---------------------------------------------------------------------------
// Plano (main world)
// ---------------------------------------------------------------------------

/// Um comando planejado: o nó do grafo e o passo a extrair.
pub(crate) struct PlannedCommand {
    pub name: String,
    pub step: ExtractedStep,
    pub accesses: Vec<(GpuResource, Access)>,
    pub stage: Option<GpuStage>,
    pub order: i32,
    pub seq: u64,
    pub labels: Vec<String>,
    pub after: Vec<String>,
    pub before: Vec<String>,
    /// `(estágio, posição, lote)` do grafo deste frame.
    pub schedule: Option<(GpuStage, u32, u32)>,
}

/// Comandos do frame planejados (main world; lidos pela extração).
#[derive(Resource, Default)]
pub(crate) struct PlannedCommands {
    pub cmds: Vec<PlannedCommand>,
}

/// Erros de comandos já reportados.
#[derive(Resource, Default)]
pub(crate) struct CommandErrors(HashSet<String>);

/// Resultado do plano de um comando antes de ser confirmado.
struct TentativeCommand {
    cmd: RecordedCommand,
    name: String,
    step: ExtractedStep,
    accesses: Vec<(GpuResource, Access)>,
}

/// Main world (exclusivo): planeja os comandos gravados.
///
/// Os itens são processados em blocos: um grupo atômico (`GpuCommands::run`) ou um item avulso.
/// Se algum comando do bloco está pendente (shader/variante carregando), o bloco e tudo o que
/// vem depois voltam para a fila (frame seguinte). Se algum tem erro, o bloco inteiro é
/// descartado. Senão, o bloco é confirmado.
pub(crate) fn plan_commands(world: &mut World) {
    let items = std::mem::take(&mut world.resource_mut::<GpuCommandQueue>().items);
    let mut planned: Vec<PlannedCommand> = Vec::new();
    if items.is_empty() {
        world.resource_mut::<PlannedCommands>().cmds = planned;
        return;
    }
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut pending_before: Vec<SwapState> = Vec::new();
    let mut nth: HashMap<String, u32> = HashMap::default();
    // Rótulo oculto do comando anterior com o mesmo estágio (ordem de gravação).
    let mut prev_by_stage: HashMap<Option<GpuStage>, String> = HashMap::default();
    let mut deferred: Vec<QueueItem> = Vec::new();
    let mut iter = items.into_iter().peekable();
    'blocks: while let Some(first) = iter.next() {
        // Monta o bloco: um grupo atômico inteiro ou um item avulso.
        let group = first.group();
        let mut block = vec![first];
        if group != 0 {
            while iter.peek().is_some_and(|i| i.group() == group) {
                block.extend(iter.next());
            }
        }
        // Planeja o bloco sem confirmar.
        let mut tentative: Vec<Option<TentativeCommand>> = Vec::with_capacity(block.len());
        let mut block_error = false;
        let mut block_pending = false;
        for item in &block {
            let QueueItem::Dispatch(cmd) = item else {
                tentative.push(None);
                continue;
            };
            let kind = cmd.kernel.kind_name();
            let name = cmd.label.clone().unwrap_or_else(|| kind.to_string());
            let Some(dispatch) = &cmd.dispatch else {
                errors.push(format!(
                    "GpuCommands::dispatch(`{name}`): falta o tamanho (.threads(n), \
                     .workgroups(..), .per_element(..), .per_pixel(..), .indirect(..) ou \
                     .with(Dispatch))"
                ));
                block_error = true;
                break;
            };
            let opts = StepOptions {
                name: name.clone(),
                dispatch,
                policy: cmd.policy,
                cache_key: 0,
                auto_swap: true,
                swaps_before: Vec::new(),
                swaps_after: Vec::new(),
                allow_view: false,
            };
            match plan_step(world, &cmd.kernel, opts) {
                Ok(p) => tentative.push(Some(TentativeCommand {
                    cmd: RecordedCommand {
                        kernel: cmd.kernel.clone(),
                        dispatch: None,
                        stage: cmd.stage,
                        label: cmd.label.clone(),
                        labels: cmd.labels.clone(),
                        after: cmd.after.clone(),
                        before: cmd.before.clone(),
                        order: cmd.order,
                        policy: cmd.policy,
                        seq: cmd.seq,
                        group: cmd.group,
                        deferred: cmd.deferred,
                    },
                    name,
                    step: p.step,
                    accesses: p.accesses,
                })),
                Err(None) => {
                    if cmd.deferred >= MAX_COMMAND_DEFER_FRAMES {
                        warnings.push(format!(
                            "GpuCommands: `{name}` descartado (shader ainda carregando depois \
                             de {MAX_COMMAND_DEFER_FRAMES} frames)"
                        ));
                        block_error = true;
                    } else {
                        block_pending = true;
                    }
                    break;
                }
                Err(Some((m, true))) => {
                    errors.push(format!("GpuCommands: `{name}`: {m}"));
                    block_error = true;
                    break;
                }
                Err(Some((m, false))) => {
                    debug!("GpuCommands: `{name}` descartado: {m}");
                    block_error = true;
                    break;
                }
            }
        }
        if block_pending {
            // O bloco e tudo o que vem depois esperam o próximo frame (ordem FIFO).
            for mut item in block.into_iter().chain(iter) {
                if let QueueItem::Dispatch(c) = &mut item {
                    c.deferred += 1;
                }
                deferred.push(item);
            }
            break 'blocks;
        }
        if block_error {
            if group != 0 {
                debug!("GpuCommands: algoritmo descartado inteiro (um comando falhou)");
            }
            continue;
        }
        // Confirma o bloco.
        for (item, t) in block.into_iter().zip(tentative) {
            match (item, t) {
                (QueueItem::Swap(s, _), _) => match planned.last_mut() {
                    Some(p) => p.step.swaps_after.push(s),
                    None => pending_before.push(s),
                },
                (QueueItem::Dispatch(_), Some(t)) => {
                    let TentativeCommand {
                        cmd,
                        name,
                        mut step,
                        accesses,
                    } = t;
                    let n = nth.entry(name.clone()).or_insert(0);
                    step.cache_key = hash_key(("prism_gpu_command", &name, *n));
                    *n += 1;
                    step.swaps_before = std::mem::take(&mut pending_before);
                    let hidden = format!("__prism_cmd_{}", cmd.seq);
                    let mut after = cmd.after;
                    if let Some(prev) = prev_by_stage.insert(cmd.stage, hidden.clone()) {
                        after.push(prev);
                    }
                    let mut labels = cmd.labels;
                    labels.push(hidden);
                    if let Some(l) = &cmd.label {
                        labels.push(l.clone());
                    }
                    planned.push(PlannedCommand {
                        name,
                        step,
                        accesses,
                        stage: cmd.stage,
                        order: cmd.order,
                        seq: cmd.seq,
                        labels,
                        after,
                        before: cmd.before,
                        schedule: None,
                    });
                }
                (QueueItem::Dispatch(_), None) => unreachable!("comando sem plano num bloco ok"),
            }
        }
    }
    for w in warnings {
        warn!("{w}");
    }
    if !errors.is_empty() {
        let mut reported = world.resource_mut::<CommandErrors>();
        for e in errors {
            if reported.0.insert(e.clone()) {
                error!("{e}");
            }
        }
    }
    if !deferred.is_empty() {
        let mut queue = world.resource_mut::<GpuCommandQueue>();
        // O que foi gravado depois do plano (ex.: em `Last`) fica atrás dos adiados.
        deferred.append(&mut queue.items);
        queue.items = deferred;
    }
    world.resource_mut::<PlannedCommands>().cmds = planned;
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<GpuCommandQueue>()
        .init_resource::<PlannedCommands>()
        .init_resource::<CommandErrors>();
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::SystemState;
    use prism_gpu::GpuBuffer;

    use super::*;
    use crate::DoubleBuffer;

    #[test]
    fn pending_counts_recorded_items() {
        let mut world = World::new();
        world.init_resource::<GpuCommandQueue>();
        let double = DoubleBuffer::<u32>::new(
            GpuBuffer::from_handle(Handle::default()),
            GpuBuffer::from_handle(Handle::default()),
        );
        let mut state = SystemState::<GpuCommands>::new(&mut world);
        let mut gpu = state.get_mut(&mut world).expect("GpuCommands");
        assert_eq!(gpu.pending(), 0);
        gpu.swap(&double);
        gpu.swap(&double);
        assert_eq!(gpu.pending(), 2);
        state.apply(&mut world);
        assert_eq!(world.resource::<GpuCommandQueue>().len(), 2);
    }
}
