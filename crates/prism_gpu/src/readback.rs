//! Readback tipado: `commands.readback(&buf).once()/.every_frame()` → [`GpuRead<T>`] e o
//! componente [`CpuMirror<T>`].
//!
//! # Caminho próprio do Prism (padrão, bead RBREC)
//!
//! O `Readback` do Bevy 0.20 não sobrevive a um recover do device (spike F, regra 5): o pool de
//! staging guarda buffers do device antigo e o callback do `map_async` entra em pânico em
//! `DeviceLost`. Por isso o Prism tem um readback próprio ([`ReadbackBackend::Prism`]):
//!
//! 1. **Extract:** os pedidos (entidades com o componente interno de readback) vão para o render
//!    world.
//! 2. **`RenderSystems::Cleanup`** (depois do `render_system` ter submetido o frame): para cada
//!    pedido, `copy_buffer_to_buffer` do `GpuShaderBuffer` para um staging `MAP_READ` livre do
//!    **ring** do pedido (até [`READBACK_RING_SLOTS`] por pedido), um `submit` próprio e
//!    `map_async`. O ring é um recurso `init_gpu_resource`: nasce de novo no `RenderStartup`
//!    depois de um recover, e os stagings do device antigo são simplesmente descartados.
//! 3. **Extract do frame seguinte:** `poll` não bloqueante do device; cada staging já mapeado é
//!    copiado **direto** para o destino no main world (o `Vec<T>` do `CpuMirror<T>` é
//!    reaproveitado; o `GpuRead<T>` é disparado no `PreUpdate`) e desmapeado. O callback do
//!    `map_async` só grava um estado atômico: nunca chama `get_mapped_range`, então um
//!    `DeviceLost` vira um "falhou" silencioso, não um pânico.
//!
//! # Latência medida (`frame_age`)
//!
//! Cada cópia é etiquetada com o frame do main world cujo estado foi renderizado (o
//! `FrameCount` extraído para o render world, menos 1). Na entrega,
//! `frame_age = FrameCount do main world que vê os dados − frame etiquetado`. É a idade **real**
//! (bug prism-qzi.25: a estimativa fixa de 2 frames do Bevy era 3 na prática). Com o caminho
//! do Prism, a idade típica é 2 com ou sem pipelined rendering (3 se a GPU ainda não terminou a
//! cópia quando o frame seguinte é extraído). O recurso [`ReadbackLatency`] guarda a última idade
//! medida.
//!
//! # Caminho do Bevy ([`ReadbackBackend::Bevy`])
//!
//! Continua disponível para comparação: usa `Readback`/`ReadbackOnce` do Bevy e o `frame_age`
//! é só a estimativa do [`ReadbackLatency`]. Não sobrevive a recover.

use std::any::TypeId;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use bevy::diagnostic::FrameCount;
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_bevy_compat::error::poll_device;
use prism_bevy_compat::readback::{MainWorld, Readback, ReadbackComplete, ReadbackOnce};
use prism_bevy_compat::render::render_resource::{
    BufferDescriptor, CommandEncoderDescriptor, MapMode,
};
use prism_bevy_compat::render::{
    Buffer, BufferUsages, Extract, GpuResourceAppExt, GpuShaderBuffer, RenderAssets, RenderDevice,
    RenderQueue, ShaderBuffer,
};
use prism_bevy_compat::schedule::{ExtractSchedule, Render, RenderApp, RenderSystems};

use crate::{GpuBuffer, GpuType};

/// Stagings por pedido de readback no ring do Prism. Com todos em voo, o pedido pula a cópia
/// daquele frame (a GPU está atrasada; o próximo frame tenta de novo).
pub const READBACK_RING_SLOTS: usize = 3;

/// Idade, em frames do main world, do último readback entregue (medida no caminho do Prism;
/// estimativa no caminho do Bevy: 3, medida com e sem pipelined rendering).
///
/// Inicializado pelo [`PrismGpuPlugin`](crate::PrismGpuPlugin) em `finish`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadbackLatency(pub u32);

impl Default for ReadbackLatency {
    fn default() -> Self {
        Self(2)
    }
}

/// Qual implementação de readback o `GpuRead`/`CpuMirror` usam. Lido quando o readback é
/// criado (mudar o recurso não afeta readbacks já existentes).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadbackBackend {
    /// Ring de staging próprio, tolerante a recovery, com `frame_age` medido (padrão).
    #[default]
    Prism,
    /// `Readback` do Bevy (para comparação). Não sobrevive a um recover do device; o
    /// `frame_age` é só a estimativa do [`ReadbackLatency`].
    Bevy,
}

/// Evento de entidade com o conteúdo de um [`GpuBuffer<T>`] lido da GPU.
///
/// Disparado na entidade criada por `commands.readback(&buf)`. Observe-o com
/// `.observe(|ev: On<GpuRead<T>>| ..)`.
#[derive(EntityEvent, Debug)]
pub struct GpuRead<T: GpuType> {
    /// Entidade de readback.
    pub entity: Entity,
    data: Vec<T>,
    /// Quantos frames do main world se passaram desde o frame cujo estado a GPU leu:
    /// `FrameCount` atual − [`Self::frame`]. Medido no caminho do Prism; estimativa
    /// ([`ReadbackLatency`]) no do Bevy.
    pub frame_age: u32,
    /// `FrameCount` do frame do main world cujos dados foram lidos (no caminho do Bevy,
    /// estimado a partir do `frame_age`).
    pub frame: u32,
}

impl<T: GpuType> GpuRead<T> {
    /// Os elementos lidos.
    pub fn data(&self) -> &[T] {
        &self.data
    }

    /// Consome o evento e devolve os elementos.
    pub fn into_data(self) -> Vec<T> {
        self.data
    }
}

/// Copia os bytes para um `Vec<T>` alinhado (o `Vec<u8>` do Bevy não garante o alinhamento de
/// `T`). Bytes que sobram no fim (menos que `T::SIZE`) são ignorados.
fn bytes_to_vec<T: GpuType>(bytes: &[u8]) -> Vec<T> {
    let mut out = Vec::new();
    copy_into(&mut out, bytes);
    out
}

/// Copia `bytes` para `out` (redimensionado, reaproveitando a alocação).
fn copy_into<T: GpuType>(out: &mut Vec<T>, bytes: &[u8]) {
    let n = bytes.len() / size_of::<T>();
    out.resize(n, <T as bytemuck::Zeroable>::zeroed());
    bytemuck::cast_slice_mut::<T, u8>(out).copy_from_slice(&bytes[..n * size_of::<T>()]);
}

/// Idade de dados etiquetados com `produced` vistos no frame `now` (`FrameCount`).
fn age(now: u32, produced: u32) -> u32 {
    now.saturating_sub(produced)
}

// ---------------------------------------------------------------------------
// Caminho do Prism: main world
// ---------------------------------------------------------------------------

/// Entrega os bytes de um readback ao destino no main world: `(world, entidade, bytes, frame
/// etiquetado)`. Um `fn` por tipo/destino (monomorfizado), guardado no pedido.
type Sink = fn(&mut World, Entity, &[u8], u32);

/// Pedido de readback do caminho do Prism (componente interno, extraído para o render world).
#[derive(Component, Clone)]
struct PrismReadback {
    buffer: Handle<ShaderBuffer>,
    once: bool,
    sink: Sink,
    /// Faixa em bytes (`None` = o buffer inteiro).
    range: Option<(u64, u64)>,
}

/// `GpuRead<T>` recebidos no extract, disparados no `PreUpdate`.
#[derive(Resource, Default)]
struct PendingReads(Vec<PendingRead>);

type PendingRead = Box<dyn FnOnce(&mut World) + Send + Sync>;

fn now(world: &World) -> u32 {
    world.get_resource::<FrameCount>().map_or(0, |f| f.0)
}

fn record_latency(world: &mut World, frame_age: u32) {
    if let Some(mut l) = world.get_resource_mut::<ReadbackLatency>() {
        l.set_if_neq(ReadbackLatency(frame_age));
    }
}

fn read_sink<T: GpuType>(world: &mut World, entity: Entity, bytes: &[u8], produced: u32) {
    let frame_age = age(now(world), produced);
    record_latency(world, frame_age);
    let once = world.get::<PrismReadback>(entity).is_some_and(|r| r.once);
    let ev = GpuRead::<T> {
        entity,
        data: bytes_to_vec::<T>(bytes),
        frame_age,
        frame: produced,
    };
    world
        .get_resource_or_init::<PendingReads>()
        .0
        .push(Box::new(move |world: &mut World| {
            world.trigger(ev);
            if once && let Ok(e) = world.get_entity_mut(entity) {
                e.despawn();
            }
        }));
}

fn mirror_sink<T: GpuType>(world: &mut World, entity: Entity, bytes: &[u8], produced: u32) {
    let frame_age = age(now(world), produced);
    record_latency(world, frame_age);
    if let Some(mut m) = world.get_mut::<CpuMirror<T>>(entity) {
        let m = &mut *m;
        copy_into(m.latest.get_or_insert_with(Vec::new), bytes);
        m.frame_age = frame_age;
        m.frame = produced;
        m.updates += 1;
    }
}

/// `PreUpdate`: dispara os `GpuRead<T>` recebidos no extract.
fn deliver_pending_reads(world: &mut World) {
    let Some(mut pending) = world.get_resource_mut::<PendingReads>() else {
        return;
    };
    if pending.0.is_empty() {
        return;
    }
    for f in std::mem::take(&mut pending.0) {
        f(world);
    }
}

// ---------------------------------------------------------------------------
// Caminho do Prism: render world
// ---------------------------------------------------------------------------

const IDLE: u8 = 0;
const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

/// Um pedido extraído: `(entidade do main world, buffer, once, faixa em bytes)`.
type ExtractedReadback = (Entity, AssetId<ShaderBuffer>, bool, Option<(u64, u64)>);

/// Pedidos extraídos neste frame.
#[derive(Resource, Default)]
struct ExtractedReadbacks(Vec<ExtractedReadback>);

struct Slot {
    buffer: Buffer,
    size: u64,
    state: Arc<AtomicU8>,
    produced: u32,
}

struct Stream {
    source: AssetId<ShaderBuffer>,
    slots: Vec<Slot>,
    once_done: bool,
}

/// Ring de staging por pedido. `init_gpu_resource` (via `Default`): recriado (vazio) no `RenderStartup` depois
/// de um recover, então nenhum staging do device antigo é reutilizado (regra 1 da phase-0 §3.4).
#[derive(Resource, Default)]
struct ReadbackRing {
    streams: HashMap<Entity, Stream>,
}

fn extract_readbacks(
    mut extracted: ResMut<ExtractedReadbacks>,
    requests: Extract<Query<(Entity, &PrismReadback)>>,
) {
    extracted.0.clear();
    extracted.0.extend(
        requests
            .iter()
            .map(|(e, r)| (e, r.buffer.id(), r.once, r.range)),
    );
}

/// `ExtractSchedule`: `poll` não bloqueante e entrega dos stagings já mapeados ao main world.
fn deliver_readbacks(
    mut main_world: ResMut<MainWorld>,
    ring: Option<ResMut<ReadbackRing>>,
    device: Option<Res<RenderDevice>>,
) {
    let (Some(mut ring), Some(device)) = (ring, device) else {
        return;
    };
    if ring.streams.is_empty() {
        return;
    }
    poll_device(&device);
    let world: &mut World = &mut main_world;
    for (&entity, stream) in ring.streams.iter_mut() {
        stream
            .slots
            .retain(|s| s.state.load(Ordering::Acquire) != FAILED);
        // Entrega na ordem de produção (o `CpuMirror` fica com o mais recente).
        stream.slots.sort_by_key(|s| s.produced);
        for slot in &mut stream.slots {
            if slot.state.load(Ordering::Acquire) != READY {
                continue;
            }
            let sink = world.get::<PrismReadback>(entity).map(|r| r.sink);
            // Se o device foi perdido entre o callback e aqui, `get_mapped_range` devolve erro
            // (ou, no pior caso, entra em pânico: contido). O staging é então descartado
            // (phase-0 §3.4, regra 5).
            let ok = catch_unwind(AssertUnwindSafe(|| {
                let mapped = match slot.buffer.slice(..).get_mapped_range() {
                    Ok(view) => {
                        if let Some(sink) = sink {
                            sink(world, entity, &view, slot.produced);
                        }
                        true
                    }
                    Err(_) => false,
                };
                slot.buffer.unmap();
                mapped
            }));
            slot.state.store(
                if ok.unwrap_or(false) { IDLE } else { FAILED },
                Ordering::Release,
            );
        }
    }
}

/// `RenderSystems::Cleanup` (depois do submit do frame): cópias para o ring e `map_async`.
fn copy_readbacks(
    extracted: Res<ExtractedReadbacks>,
    mut ring: ResMut<ReadbackRing>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    frame: Option<Res<FrameCount>>,
) {
    let live: HashSet<Entity> = extracted.0.iter().map(|(e, ..)| *e).collect();
    ring.streams.retain(|e, _| live.contains(e));
    // O render world renderiza o estado do frame `FrameCount − 1` do main world (o `FrameCount`
    // é incrementado no `Last`, antes do extract).
    let produced = frame.map_or(0, |f| f.0.saturating_sub(1));
    let mut encoder = None;
    let mut to_map = Vec::new();
    for &(entity, id, once, range) in &extracted.0 {
        let stream = ring.streams.entry(entity).or_insert_with(|| Stream {
            source: id,
            slots: Vec::new(),
            once_done: false,
        });
        if stream.source != id {
            *stream = Stream {
                source: id,
                slots: Vec::new(),
                once_done: false,
            };
        }
        if once && stream.once_done {
            continue;
        }
        let Some(gpu) = buffers.get(id) else { continue };
        // Cópias têm de ser múltiplas de 4 bytes (`COPY_BUFFER_ALIGNMENT`).
        let full = gpu.buffer.size() & !3;
        let (offset, size) = match range {
            None => (0, full),
            Some((start, end)) => {
                let start = (start & !3).min(full);
                (start, (end.min(full).max(start) - start + 3) & !3)
            }
        };
        let size = size.min(full - offset);
        if size == 0 {
            continue;
        }
        stream
            .slots
            .retain(|s| s.size == size || s.state.load(Ordering::Acquire) != IDLE);
        let idx = match stream
            .slots
            .iter()
            .position(|s| s.size == size && s.state.load(Ordering::Acquire) == IDLE)
        {
            Some(i) => i,
            None if stream.slots.len() < READBACK_RING_SLOTS => {
                stream.slots.push(Slot {
                    buffer: device.create_buffer(&BufferDescriptor {
                        label: Some("prism_readback_staging"),
                        size,
                        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    size,
                    state: Arc::new(AtomicU8::new(IDLE)),
                    produced: 0,
                });
                stream.slots.len() - 1
            }
            None => continue,
        };
        let slot = &mut stream.slots[idx];
        encoder
            .get_or_insert_with(|| {
                device.create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("prism_readback"),
                })
            })
            .copy_buffer_to_buffer(&gpu.buffer, offset, &slot.buffer, 0, Some(size));
        slot.state.store(PENDING, Ordering::Release);
        slot.produced = produced;
        to_map.push((slot.buffer.clone(), slot.state.clone()));
        if once {
            stream.once_done = true;
        }
    }
    let Some(encoder) = encoder else { return };
    queue.submit([encoder.finish()]);
    for (buffer, state) in to_map {
        buffer.slice(..).map_async(MapMode::Read, move |r| {
            state.store(if r.is_ok() { READY } else { FAILED }, Ordering::Release);
        });
    }
}

/// Registra o caminho do Prism (main e render world). Chamado pelo `PrismGpuPlugin`.
pub(crate) fn build(app: &mut App) {
    app.init_resource::<ReadbackBackend>()
        .init_resource::<PendingReads>()
        .add_systems(PreUpdate, deliver_pending_reads);
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .init_resource::<ExtractedReadbacks>()
            .init_gpu_resource::<ReadbackRing>()
            .add_systems(
                ExtractSchedule,
                (deliver_readbacks, extract_readbacks).chain(),
            )
            .add_systems(Render, copy_readbacks.in_set(RenderSystems::Cleanup));
    }
}

fn backend(world: &World) -> ReadbackBackend {
    world
        .get_resource::<ReadbackBackend>()
        .copied()
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Caminho do Bevy
// ---------------------------------------------------------------------------

/// Marca uma entidade de readback do caminho do Bevy.
#[derive(Component)]
struct ReadbackTarget<T: GpuType> {
    once: bool,
    _m: PhantomData<fn() -> T>,
}

/// Tipos `T` para os quais o observer global do caminho do Bevy já foi registrado.
#[derive(Resource, Default)]
struct RegisteredReadbacks(HashSet<(TypeId, bool)>);

/// Registra (uma vez por tipo) um observer global que traduz `ReadbackComplete` em algo tipado.
fn ensure_bevy_observer<T: GpuType>(world: &mut World, mirror: bool) {
    let mut reg = world.get_resource_or_init::<RegisteredReadbacks>();
    if !reg.0.insert((TypeId::of::<T>(), mirror)) {
        return;
    }
    if mirror {
        world.add_observer(update_mirror_bevy::<T>);
    } else {
        world.add_observer(forward_read_bevy::<T>);
    }
}

fn estimated_age(latency: Option<Res<ReadbackLatency>>) -> u32 {
    latency.map_or(ReadbackLatency::default().0, |l| l.0)
}

fn forward_read_bevy<T: GpuType>(
    ev: On<ReadbackComplete>,
    targets: Query<&ReadbackTarget<T>>,
    latency: Option<Res<ReadbackLatency>>,
    frame: Option<Res<FrameCount>>,
    mut commands: Commands,
) {
    let entity = ev.event().entity;
    let Ok(target) = targets.get(entity) else {
        return;
    };
    let frame_age = estimated_age(latency);
    commands.trigger(GpuRead::<T> {
        entity,
        data: bytes_to_vec::<T>(&ev.event().data),
        frame_age,
        frame: frame.map_or(0, |f| f.0).saturating_sub(frame_age),
    });
    if target.once {
        commands.entity(entity).despawn();
    }
}

fn update_mirror_bevy<T: GpuType>(
    ev: On<ReadbackComplete>,
    mut mirrors: Query<&mut CpuMirror<T>>,
    latency: Option<Res<ReadbackLatency>>,
    frame: Option<Res<FrameCount>>,
) {
    let Ok(mut m) = mirrors.get_mut(ev.event().entity) else {
        return;
    };
    let m = &mut *m;
    copy_into(m.latest.get_or_insert_with(Vec::new), &ev.event().data);
    m.frame_age = estimated_age(latency);
    m.frame = frame.map_or(0, |f| f.0).saturating_sub(m.frame_age);
    m.updates += 1;
}

// ---------------------------------------------------------------------------
// API
// ---------------------------------------------------------------------------

/// Construtor devolvido por [`GpuReadbackCommandsExt::readback`].
pub struct ReadbackBuilder<'w, 's, 'a, T: GpuType> {
    commands: &'a mut Commands<'w, 's>,
    buffer: GpuBuffer<T>,
}

impl<'w, 's, 'a, T: GpuType> ReadbackBuilder<'w, 's, 'a, T> {
    fn spawn(self, once: bool) -> EntityCommands<'a> {
        let handle = self.buffer.into_handle();
        let mut ec = self.commands.spawn_empty();
        ec.queue(move |mut e: EntityWorldMut| {
            let id = e.id();
            match e.world_scope(|w| backend(w)) {
                ReadbackBackend::Prism => {
                    e.insert(PrismReadback {
                        buffer: handle,
                        once,
                        sink: read_sink::<T>,
                        range: None,
                    });
                }
                ReadbackBackend::Bevy => {
                    e.world_scope(|w| ensure_bevy_observer::<T>(w, false));
                    let target = ReadbackTarget::<T> {
                        once,
                        _m: PhantomData,
                    };
                    if once {
                        e.insert((ReadbackOnce::buffer(handle), target));
                    } else {
                        e.insert((Readback::buffer(handle), target));
                    }
                }
            }
            debug_assert_eq!(e.id(), id);
        });
        ec
    }

    /// Lê o buffer uma vez. A entidade é despawnada depois de disparar o [`GpuRead<T>`].
    pub fn once(self) -> EntityCommands<'a> {
        self.spawn(true)
    }

    /// Lê o buffer todo frame, até a entidade ser despawnada.
    pub fn every_frame(self) -> EntityCommands<'a> {
        self.spawn(false)
    }
}

/// Extensão de [`Commands`] para ler buffers de volta da GPU.
pub trait GpuReadbackCommandsExt<'w, 's> {
    /// Começa um readback de `buffer`; termine com `.once()` ou `.every_frame()` e observe
    /// [`GpuRead<T>`] na entidade devolvida.
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_gpu::*;
    /// fn read(mut commands: Commands, buf: Res<MyBuf>) {
    ///     commands.readback(&buf.0).once().observe(|ev: On<GpuRead<u32>>| {
    ///         info!("contador = {} ({} frames atrás)", ev.data()[0], ev.frame_age);
    ///     });
    /// }
    /// # #[derive(Resource)] struct MyBuf(GpuBuffer<u32>);
    /// ```
    fn readback<'a, T: GpuType>(
        &'a mut self,
        buffer: &GpuBuffer<T>,
    ) -> ReadbackBuilder<'w, 's, 'a, T>;
}

impl<'w, 's> GpuReadbackCommandsExt<'w, 's> for Commands<'w, 's> {
    fn readback<'a, T: GpuType>(
        &'a mut self,
        buffer: &GpuBuffer<T>,
    ) -> ReadbackBuilder<'w, 's, 'a, T> {
        ReadbackBuilder {
            commands: self,
            buffer: buffer.clone(),
        }
    }
}

/// Componente que mantém uma cópia na CPU, atualizada todo frame, do conteúdo de um
/// [`GpuBuffer<T>`].
///
/// Ao ser inserido, cria o pedido de readback contínuo na mesma entidade (caminho do
/// [`ReadbackBackend`] atual); ao ser removido, remove-o. No caminho do Prism, a memória de
/// [`Self::latest`] é reaproveitada entre atualizações.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_gpu::*;
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let count = gpu.counter();
///     commands.spawn(CpuMirror::new(&count));
/// }
/// fn show(q: Query<&CpuMirror<u32>>) {
///     for m in &q {
///         if let Some(v) = m.latest() {
///             info!("contador = {} (idade {} frames)", v[0], m.frame_age());
///         }
///     }
/// }
/// ```
#[derive(Component)]
#[component(on_insert, on_remove)]
pub struct CpuMirror<T: GpuType> {
    buffer: GpuBuffer<T>,
    latest: Option<Vec<T>>,
    frame_age: u32,
    frame: u32,
    updates: u64,
}

impl<T: GpuType> CpuMirror<T> {
    /// Espelho de `buffer` (ainda sem dados).
    pub fn new(buffer: &GpuBuffer<T>) -> Self {
        Self {
            buffer: buffer.clone(),
            latest: None,
            frame_age: 0,
            frame: 0,
            updates: 0,
        }
    }

    /// O buffer espelhado.
    pub fn buffer(&self) -> &GpuBuffer<T> {
        &self.buffer
    }

    /// O conteúdo mais recente recebido, se já chegou algum.
    pub fn latest(&self) -> Option<&[T]> {
        self.latest.as_deref()
    }

    /// Idade, em frames do main world, dos dados de [`Self::latest`] no frame em que chegaram
    /// (`FrameCount` da chegada − [`Self::frame`]). Medida no caminho do Prism.
    pub fn frame_age(&self) -> u32 {
        self.frame_age
    }

    /// `FrameCount` do frame do main world cujo estado está em [`Self::latest`].
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// Quantas atualizações já chegaram.
    pub fn updates(&self) -> u64 {
        self.updates
    }

    fn on_insert(mut world: DeferredWorld, ctx: HookContext) {
        let Some(handle) = world
            .get::<Self>(ctx.entity)
            .map(|m| m.buffer.handle().clone())
        else {
            return;
        };
        let backend = backend(&world);
        let mut commands = world.commands();
        match backend {
            ReadbackBackend::Prism => {
                commands.entity(ctx.entity).insert(PrismReadback {
                    buffer: handle,
                    once: false,
                    sink: mirror_sink::<T>,
                    range: None,
                });
            }
            ReadbackBackend::Bevy => {
                commands.queue(|w: &mut World| ensure_bevy_observer::<T>(w, true));
                commands.entity(ctx.entity).insert(Readback::buffer(handle));
            }
        }
    }

    fn on_remove(mut world: DeferredWorld, ctx: HookContext) {
        if let Ok(mut e) = world.commands().get_entity(ctx.entity) {
            e.try_remove::<(Readback, PrismReadback)>();
        }
    }
}

/// Espelho **sem tipo** de uma faixa de um buffer (bytes), atualizado todo frame pelo caminho do
/// Prism: para quem não conhece o `T` do buffer (o inspector lê só as linhas visíveis de uma
/// tabela de 1M elementos). Com o [`ReadbackBackend::Bevy`] não faz nada.
#[derive(Component)]
#[component(on_insert, on_remove)]
pub struct GpuBytesMirror {
    buffer: Handle<ShaderBuffer>,
    range: std::ops::Range<u64>,
    latest: Option<Vec<u8>>,
    frame: u32,
    updates: u64,
}

impl GpuBytesMirror {
    /// Espelho dos bytes `range` de `buffer` (a faixa é cortada no tamanho do buffer e alinhada a
    /// 4 bytes: o início para baixo, o tamanho para cima).
    pub fn new(buffer: Handle<ShaderBuffer>, range: std::ops::Range<u64>) -> Self {
        Self {
            buffer,
            range,
            latest: None,
            frame: 0,
            updates: 0,
        }
    }

    /// O buffer.
    pub fn buffer(&self) -> &Handle<ShaderBuffer> {
        &self.buffer
    }

    /// A faixa pedida (bytes).
    pub fn range(&self) -> std::ops::Range<u64> {
        self.range.clone()
    }

    /// Os bytes mais recentes (a partir de `range.start & !3`).
    pub fn latest(&self) -> Option<&[u8]> {
        self.latest.as_deref()
    }

    /// `FrameCount` do frame cujo estado está em [`Self::latest`].
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// Quantas atualizações já chegaram.
    pub fn updates(&self) -> u64 {
        self.updates
    }

    fn on_insert(mut world: DeferredWorld, ctx: HookContext) {
        let Some((handle, range)) = world
            .get::<Self>(ctx.entity)
            .map(|m| (m.buffer.clone(), (m.range.start, m.range.end)))
        else {
            return;
        };
        if backend(&world) != ReadbackBackend::Prism {
            return;
        }
        world.commands().entity(ctx.entity).insert(PrismReadback {
            buffer: handle,
            once: false,
            sink: bytes_sink,
            range: Some(range),
        });
    }

    fn on_remove(mut world: DeferredWorld, ctx: HookContext) {
        if let Ok(mut e) = world.commands().get_entity(ctx.entity) {
            e.try_remove::<PrismReadback>();
        }
    }
}

fn bytes_sink(world: &mut World, entity: Entity, bytes: &[u8], produced: u32) {
    if let Some(mut m) = world.get_mut::<GpuBytesMirror>(entity) {
        let m = &mut *m;
        let v = m.latest.get_or_insert_with(Vec::new);
        v.clear();
        v.extend_from_slice(bytes);
        m.frame = produced;
        m.updates += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::Vec4;

    #[test]
    fn bytes_to_vec_is_aligned_and_truncates() {
        let src = [Vec4::new(1.0, 2.0, 3.0, 4.0), Vec4::new(5.0, 6.0, 7.0, 8.0)];
        let mut bytes = vec![0u8; 1];
        bytes.extend_from_slice(bytemuck::cast_slice(&src));
        bytes.push(9);
        // Começa num offset ímpar para forçar desalinhamento.
        let v: Vec<Vec4> = bytes_to_vec(&bytes[1..]);
        assert_eq!(v, src);
    }

    #[test]
    fn copy_into_reuses_and_resizes() {
        let mut v = vec![7u32; 10];
        let cap = v.capacity();
        copy_into(&mut v, bytemuck::cast_slice(&[1u32, 2, 3]));
        assert_eq!(v, [1, 2, 3]);
        assert_eq!(v.capacity(), cap);
    }

    #[test]
    fn frame_age_is_delivery_minus_tag() {
        assert_eq!(age(12, 10), 2);
        assert_eq!(age(3, 5), 0);
    }
}
