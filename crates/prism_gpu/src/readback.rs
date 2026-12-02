//! Typed readback: `commands.readback(&buf).once()/.every_frame()` → [`GpuRead<T>`] and the
//! [`CpuMirror<T>`] component.
//!
//! # Prism's own path (default, bead RBREC)
//!
//! Bevy 0.20's `Readback` doesn't survive a device recover (spike F, rule 5): the staging pool
//! keeps buffers from the old device and the `map_async` callback panics on `DeviceLost`. That's
//! why Prism has its own readback ([`ReadbackBackend::Prism`]):
//!
//! 1. **Extract:** the requests (entities with the internal readback component) go to the render
//!    world.
//! 2. **`RenderSystems::Cleanup`** (after `render_system` has submitted the frame): for each
//!    request, `copy_buffer_to_buffer` from the `GpuShaderBuffer` to a free `MAP_READ` staging
//!    buffer in the request's **ring** (up to [`READBACK_RING_SLOTS`] per request), a separate
//!    `submit` and `map_async`. The ring is an `init_gpu_resource` resource: it is recreated in
//!    `RenderStartup` after a recover, and the old device's staging buffers are simply dropped.
//! 3. **Next frame's extract:** non-blocking device `poll`; each staging buffer already mapped
//!    is copied **directly** to its destination in the main world (the `CpuMirror<T>`'s `Vec<T>`
//!    is reused; the `GpuRead<T>` is triggered in `PreUpdate`) and unmapped. The `map_async`
//!    callback only stores an atomic state: it never calls `get_mapped_range`, so a
//!    `DeviceLost` becomes a silent "failed", not a panic.
//!
//! # Measured latency (`frame_age`)
//!
//! Each copy is tagged with the main world frame whose state was rendered (the `FrameCount`
//! extracted to the render world, minus 1). On delivery,
//! `frame_age = FrameCount of the main world that sees the data − tagged frame`. It is the
//! **real** age (bug prism-qzi.25: Bevy's fixed 2-frame estimate was 3 in practice). With
//! Prism's path, the typical age is 2 with or without pipelined rendering (3 if the GPU hasn't
//! finished the copy yet when the next frame is extracted). The [`ReadbackLatency`] resource
//! holds the last measured age.
//!
//! # Bevy's path ([`ReadbackBackend::Bevy`])
//!
//! Still available for comparison: it uses Bevy's `Readback`/`ReadbackOnce` and `frame_age` is
//! only the [`ReadbackLatency`] estimate. It doesn't survive a recover.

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

/// Staging buffers per readback request in Prism's ring. With all of them in flight, the
/// request skips that frame's copy (the GPU is behind; the next frame tries again).
pub const READBACK_RING_SLOTS: usize = 3;

/// Age, in main world frames, of the last delivered readback (measured on Prism's path; an
/// estimate on Bevy's path: 3, measured with and without pipelined rendering).
///
/// Initialized by [`PrismGpuPlugin`](crate::PrismGpuPlugin) in `finish`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadbackLatency(pub u32);

impl Default for ReadbackLatency {
    fn default() -> Self {
        Self(2)
    }
}

/// Which readback implementation `GpuRead`/`CpuMirror` use. Read when the readback is created
/// (changing the resource doesn't affect existing readbacks).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadbackBackend {
    /// Prism's own staging ring, recovery-tolerant, with measured `frame_age` (default).
    #[default]
    Prism,
    /// Bevy's `Readback` (for comparison). Doesn't survive a device recover; `frame_age` is
    /// only the [`ReadbackLatency`] estimate.
    Bevy,
}

/// Why a readback request cannot be served. Inserted (once) on the readback entity, so a
/// `CpuMirror`/`GpuBytesMirror`/`GpuRead` consumer can show it instead of waiting forever. The
/// readback never encodes a copy it knows would fail validation (a validation error quits the
/// app in Bevy 0.20).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadbackError {
    /// The source buffer was created without `BufferUsages::COPY_SRC`.
    NoCopySrc,
}

impl std::fmt::Display for ReadbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoCopySrc => f.write_str("not readable (no COPY_SRC)"),
        }
    }
}

/// Entity event with the contents of a [`GpuBuffer<T>`] read from the GPU.
///
/// Triggered on the entity created by `commands.readback(&buf)`. Observe it with
/// `.observe(|ev: On<GpuRead<T>>| ..)`.
#[derive(EntityEvent, Debug)]
pub struct GpuRead<T: GpuType> {
    /// Readback entity.
    pub entity: Entity,
    data: Vec<T>,
    /// How many main world frames have passed since the frame whose state the GPU read:
    /// current `FrameCount` − [`Self::frame`]. Measured on Prism's path; an estimate
    /// ([`ReadbackLatency`]) on Bevy's.
    pub frame_age: u32,
    /// `FrameCount` of the main world frame whose data was read (on Bevy's path, estimated
    /// from `frame_age`).
    pub frame: u32,
}

impl<T: GpuType> GpuRead<T> {
    /// The elements read.
    pub fn data(&self) -> &[T] {
        &self.data
    }

    /// Consumes the event and returns the elements.
    pub fn into_data(self) -> Vec<T> {
        self.data
    }
}

/// Copies the bytes into an aligned `Vec<T>` (Bevy's `Vec<u8>` doesn't guarantee `T`'s
/// alignment). Leftover bytes at the end (fewer than `T::SIZE`) are ignored.
fn bytes_to_vec<T: GpuType>(bytes: &[u8]) -> Vec<T> {
    let mut out = Vec::new();
    copy_into(&mut out, bytes);
    out
}

/// Copies `bytes` into `out` (resized, reusing the allocation).
fn copy_into<T: GpuType>(out: &mut Vec<T>, bytes: &[u8]) {
    let n = bytes.len() / size_of::<T>();
    out.resize(n, <T as bytemuck::Zeroable>::zeroed());
    bytemuck::cast_slice_mut::<T, u8>(out).copy_from_slice(&bytes[..n * size_of::<T>()]);
}

/// Age of data tagged with `produced` seen at frame `now` (`FrameCount`).
fn age(now: u32, produced: u32) -> u32 {
    now.saturating_sub(produced)
}

// ---------------------------------------------------------------------------
// Prism's path: main world
// ---------------------------------------------------------------------------

/// Delivers a readback's bytes to its destination in the main world: `(world, entity, bytes,
/// tagged frame)`. One `fn` per type/destination (monomorphized), stored in the request.
type Sink = fn(&mut World, Entity, &[u8], u32);

/// Readback request on Prism's path (internal component, extracted to the render world).
#[derive(Component, Clone)]
struct PrismReadback {
    buffer: Handle<ShaderBuffer>,
    once: bool,
    sink: Sink,
    /// Byte range (`None` = the whole buffer).
    range: Option<(u64, u64)>,
}

/// `GpuRead<T>`s received in extract, triggered in `PreUpdate`.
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

/// `PreUpdate`: triggers the `GpuRead<T>`s received in extract.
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
// Prism's path: render world
// ---------------------------------------------------------------------------

const IDLE: u8 = 0;
const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

/// An extracted request: `(main world entity, buffer, once, byte range)`.
type ExtractedReadback = (Entity, AssetId<ShaderBuffer>, bool, Option<(u64, u64)>);

/// Requests extracted this frame.
#[derive(Resource, Default)]
struct ExtractedReadbacks(Vec<ExtractedReadback>);

/// A part of a batch as extracted: `(key, buffer, start byte, end byte)`.
type ExtractedPart = (u64, AssetId<ShaderBuffer>, u64, u64);

/// The [`BatchMirror`]s extracted this frame.
#[derive(Resource, Default)]
struct ExtractedBatches(Vec<(Entity, Vec<ExtractedPart>)>);

struct Slot {
    buffer: Buffer,
    size: u64,
    state: Arc<AtomicU8>,
    produced: u32,
    /// A batch's parts in the staging buffer, `(key, bytes)` in order (empty for a plain request).
    layout: Vec<(u64, u64)>,
}

struct Stream {
    source: AssetId<ShaderBuffer>,
    slots: Vec<Slot>,
    once_done: bool,
    /// The source lacks `COPY_SRC`: nothing is encoded and the error was already reported.
    unreadable: bool,
}

/// Per-request staging ring. `init_gpu_resource` (via `Default`): recreated (empty) in
/// `RenderStartup` after a recover, so no staging buffer from the old device is reused (rule 1
/// of phase-0 §3.4).
#[derive(Resource, Default)]
struct ReadbackRing {
    streams: HashMap<Entity, Stream>,
    /// The staging ring of each [`BatchMirror`].
    batches: HashMap<Entity, Vec<Slot>>,
    /// Errors to deliver to the main world in the next extract.
    errors: Vec<(Entity, ReadbackError)>,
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

fn extract_batches(
    mut extracted: ResMut<ExtractedBatches>,
    requests: Extract<Query<(Entity, &BatchMirror)>>,
) {
    extracted.0.clear();
    extracted.0.extend(
        requests
            .iter()
            .filter(|(_, m)| !m.wanted.is_empty())
            .map(|(e, m)| {
                (
                    e,
                    m.wanted
                        .iter()
                        .map(|p| (p.key, p.buffer.id(), p.start, p.end))
                        .collect(),
                )
            }),
    );
}

/// `ExtractSchedule`: non-blocking `poll` and delivery of the already-mapped staging buffers to
/// the main world.
fn deliver_readbacks(
    mut main_world: ResMut<MainWorld>,
    ring: Option<ResMut<ReadbackRing>>,
    device: Option<Res<RenderDevice>>,
) {
    let (Some(mut ring), Some(device)) = (ring, device) else {
        return;
    };
    if ring.streams.is_empty() && ring.batches.is_empty() {
        return;
    }
    poll_device(&device);
    let world: &mut World = &mut main_world;
    for (entity, error) in ring.errors.drain(..) {
        if let Ok(mut e) = world.get_entity_mut(entity) {
            e.insert(error);
        }
    }
    for (&entity, stream) in ring.streams.iter_mut() {
        stream
            .slots
            .retain(|s| s.state.load(Ordering::Acquire) != FAILED);
        // Deliver in production order (the `CpuMirror` ends up with the most recent).
        stream.slots.sort_by_key(|s| s.produced);
        for slot in &mut stream.slots {
            if slot.state.load(Ordering::Acquire) != READY {
                continue;
            }
            let sink = world.get::<PrismReadback>(entity).map(|r| r.sink);
            // If the device was lost between the callback and here, `get_mapped_range` returns
            // an error (or, in the worst case, panics: contained). The staging buffer is then
            // dropped (phase-0 §3.4, rule 5).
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
    for (&entity, slots) in ring.batches.iter_mut() {
        slots.retain(|s| s.state.load(Ordering::Acquire) != FAILED);
        slots.sort_by_key(|s| s.produced);
        for slot in slots.iter_mut() {
            if slot.state.load(Ordering::Acquire) != READY {
                continue;
            }
            let ok = catch_unwind(AssertUnwindSafe(|| {
                let mapped = match slot.buffer.slice(..).get_mapped_range() {
                    Ok(view) => {
                        batch_sink(world, entity, &view, slot.produced, &slot.layout);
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

/// `RenderSystems::Cleanup` (after the frame's submit): copies into the ring and `map_async`.
fn copy_readbacks(
    extracted: Res<ExtractedReadbacks>,
    batches: Res<ExtractedBatches>,
    mut ring: ResMut<ReadbackRing>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    frame: Option<Res<FrameCount>>,
) {
    let ring = &mut *ring;
    let live: HashSet<Entity> = extracted.0.iter().map(|(e, ..)| *e).collect();
    ring.streams.retain(|e, _| live.contains(e));
    // The render world renders the state of main world frame `FrameCount − 1` (`FrameCount` is
    // incremented in `Last`, before extract).
    let produced = frame.map_or(0, |f| f.0.saturating_sub(1));
    let mut encoder = None;
    let mut to_map = Vec::new();
    for &(entity, id, once, range) in &extracted.0 {
        let stream = ring.streams.entry(entity).or_insert_with(|| Stream {
            source: id,
            slots: Vec::new(),
            once_done: false,
            unreadable: false,
        });
        if stream.source != id {
            *stream = Stream {
                source: id,
                slots: Vec::new(),
                once_done: false,
                unreadable: false,
            };
        }
        if once && stream.once_done {
            continue;
        }
        let Some(gpu) = buffers.get(id) else { continue };
        // A copy from a buffer without `COPY_SRC` is a validation error, which quits the app:
        // report it to the main world once and never encode it.
        if !gpu.buffer.usage().contains(BufferUsages::COPY_SRC) {
            if !stream.unreadable {
                stream.unreadable = true;
                warn!(
                    "prism_gpu: readback of buffer {id:?} skipped: {}",
                    ReadbackError::NoCopySrc
                );
                ring.errors.push((entity, ReadbackError::NoCopySrc));
            }
            continue;
        }
        // Copies must be multiples of 4 bytes (`COPY_BUFFER_ALIGNMENT`).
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
                    layout: Vec::new(),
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
    // Batches: every part into one staging buffer, one `map_async` per batch.
    let live_batches: HashSet<Entity> = batches.0.iter().map(|(e, _)| *e).collect();
    ring.batches.retain(|e, _| live_batches.contains(e));
    for (entity, parts) in &batches.0 {
        let mut copies = Vec::with_capacity(parts.len());
        let mut layout = Vec::with_capacity(parts.len());
        let mut total = 0u64;
        for &(key, id, start, end) in parts {
            let Some(gpu) = buffers.get(id) else { continue };
            if !gpu.buffer.usage().contains(BufferUsages::COPY_SRC) {
                continue;
            }
            let full = gpu.buffer.size() & !3;
            let start = (start & !3).min(full);
            let size = ((end.min(full).max(start) - start + 3) & !3).min(full - start);
            if size == 0 {
                continue;
            }
            copies.push((&gpu.buffer, start, total, size));
            layout.push((key, size));
            total += size;
        }
        if total == 0 {
            continue;
        }
        let slots = ring.batches.entry(*entity).or_default();
        slots.retain(|s| s.size == total || s.state.load(Ordering::Acquire) != IDLE);
        let idx = match slots
            .iter()
            .position(|s| s.size == total && s.state.load(Ordering::Acquire) == IDLE)
        {
            Some(i) => i,
            None if slots.len() < READBACK_RING_SLOTS => {
                slots.push(Slot {
                    buffer: device.create_buffer(&BufferDescriptor {
                        label: Some("prism_readback_batch_staging"),
                        size: total,
                        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    size: total,
                    state: Arc::new(AtomicU8::new(IDLE)),
                    produced: 0,
                    layout: Vec::new(),
                });
                slots.len() - 1
            }
            None => continue,
        };
        let slot = &mut slots[idx];
        let enc = encoder.get_or_insert_with(|| {
            device.create_command_encoder(&CommandEncoderDescriptor {
                label: Some("prism_readback"),
            })
        });
        for (src, offset, dst, size) in copies {
            enc.copy_buffer_to_buffer(src, offset, &slot.buffer, dst, Some(size));
        }
        slot.state.store(PENDING, Ordering::Release);
        slot.produced = produced;
        slot.layout = layout;
        to_map.push((slot.buffer.clone(), slot.state.clone()));
    }
    let Some(encoder) = encoder else { return };
    queue.submit([encoder.finish()]);
    for (buffer, state) in to_map {
        buffer.slice(..).map_async(MapMode::Read, move |r| {
            state.store(if r.is_ok() { READY } else { FAILED }, Ordering::Release);
        });
    }
}

/// Registers Prism's path (main and render world). Called by `PrismGpuPlugin`.
pub(crate) fn build(app: &mut App) {
    app.init_resource::<ReadbackBackend>()
        .init_resource::<PendingReads>()
        .add_systems(PreUpdate, deliver_pending_reads);
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .init_resource::<ExtractedReadbacks>()
            .init_resource::<ExtractedBatches>()
            .init_gpu_resource::<ReadbackRing>()
            .add_systems(
                ExtractSchedule,
                (deliver_readbacks, extract_readbacks, extract_batches).chain(),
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
// Bevy's path
// ---------------------------------------------------------------------------

/// Marks a readback entity on Bevy's path.
#[derive(Component)]
struct ReadbackTarget<T: GpuType> {
    once: bool,
    _m: PhantomData<fn() -> T>,
}

/// `T` types for which Bevy's path global observer has already been registered.
#[derive(Resource, Default)]
struct RegisteredReadbacks(HashSet<(TypeId, bool)>);

/// Registers (once per type) a global observer that turns `ReadbackComplete` into something
/// typed.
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

/// Builder returned by [`GpuReadbackCommandsExt::readback`].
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

    /// Reads the buffer once. The entity is despawned after triggering the [`GpuRead<T>`].
    pub fn once(self) -> EntityCommands<'a> {
        self.spawn(true)
    }

    /// Reads the buffer every frame, until the entity is despawned.
    pub fn every_frame(self) -> EntityCommands<'a> {
        self.spawn(false)
    }
}

/// [`Commands`] extension to read buffers back from the GPU.
pub trait GpuReadbackCommandsExt<'w, 's> {
    /// Starts a readback of `buffer`; finish with `.once()` or `.every_frame()` and observe
    /// [`GpuRead<T>`] on the returned entity.
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_gpu::*;
    /// fn read(mut commands: Commands, buf: Res<MyBuf>) {
    ///     commands.readback(&buf.0).once().observe(|ev: On<GpuRead<u32>>| {
    ///         info!("counter = {} ({} frames ago)", ev.data()[0], ev.frame_age);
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

/// Component that keeps a CPU copy, updated every frame, of the contents of a
/// [`GpuBuffer<T>`].
///
/// When inserted, it creates the continuous readback request on the same entity (on the
/// current [`ReadbackBackend`]'s path); when removed, it removes it. On Prism's path, the memory
/// of [`Self::latest`] is reused between updates.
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
///             info!("counter = {} (age {} frames)", v[0], m.frame_age());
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
    /// Mirror of `buffer` (no data yet).
    pub fn new(buffer: &GpuBuffer<T>) -> Self {
        Self {
            buffer: buffer.clone(),
            latest: None,
            frame_age: 0,
            frame: 0,
            updates: 0,
        }
    }

    /// The mirrored buffer.
    pub fn buffer(&self) -> &GpuBuffer<T> {
        &self.buffer
    }

    /// The most recent contents received, if any has arrived.
    pub fn latest(&self) -> Option<&[T]> {
        self.latest.as_deref()
    }

    /// Age, in main world frames, of the data in [`Self::latest`] at the frame it arrived
    /// (arrival `FrameCount` − [`Self::frame`]). Measured on Prism's path.
    pub fn frame_age(&self) -> u32 {
        self.frame_age
    }

    /// `FrameCount` of the main world frame whose state is in [`Self::latest`].
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// How many updates have arrived.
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

/// What a [`BatchMirror`] wants read: `words` of a buffer, tagged with the owner's `key`.
#[derive(Clone, Debug, PartialEq)]
struct BatchPart {
    key: u64,
    buffer: Handle<ShaderBuffer>,
    /// Byte range.
    start: u64,
    end: u64,
}

/// The latest words received for one key of a [`BatchMirror`].
#[derive(Default)]
struct BatchData {
    words: Vec<u32>,
    frame: u32,
    frame_age: u32,
    updates: u64,
}

/// What a [`BatchMirror`] holds for one key (see [`BatchMirror::part`]).
#[derive(Clone, Copy, Debug)]
pub struct BatchRead<'a> {
    words: &'a [u32],
    frame: u32,
    frame_age: u32,
    updates: u64,
}

impl BatchRead<'_> {
    /// The words received (the range asked for, as it was when the copy was made).
    pub fn words(&self) -> &[u32] {
        self.words
    }

    /// `FrameCount` of the main world frame whose state is in [`Self::words`].
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// Frames between that state and its arrival.
    pub fn frame_age(&self) -> u32 {
        self.frame_age
    }

    /// How many times this key has been updated (compare with the last value you saw).
    pub fn updates(&self) -> u64 {
        self.updates
    }
}

/// **Several buffers' word ranges, read back through one staging buffer.** One
/// [`CpuMirror`] costs a staging ring, a copy and a `map_async` per buffer; a game with many named
/// particle types would pay that for each. A `BatchMirror` copies every part into **one** staging
/// buffer and maps it once, so the cost is one request however many parts it has (and only the
/// ranges asked for travel, not the whole buffers).
///
/// The owner calls [`set_parts`](Self::set_parts) every frame with what it wants read (a part is
/// `(key, buffer, word range)`; the key is whatever the owner uses to find it again) and reads
/// the result with [`part`](Self::part). Data arrives with the same latency as a `CpuMirror`'s
/// (about 2 frames). The parts that changed range between the copy and the delivery are
/// delivered as they were copied. Only on Prism's own path ([`ReadbackBackend::Prism`], the
/// default): with Bevy's it does nothing.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_gpu::*;
/// fn feed(mut commands: Commands, mut gpu: GpuAssets, mut once: Local<Option<Entity>>, mut q: Query<&mut BatchMirror>, a: Res<A>, b: Res<B>) {
///     let e = *once.get_or_insert_with(|| commands.spawn(BatchMirror::default()).id());
///     if let Ok(mut m) = q.get_mut(e) {
///         m.set_parts([(1, &a.0, 0..64), (2, &b.0, 0..16)]);
///         if let Some(r) = m.part(1) {
///             info!("a[0] = {} ({} frames old)", r.words()[0], r.frame_age());
///         }
///     }
/// }
/// # #[derive(Resource)] struct A(GpuBuffer<u32>);
/// # #[derive(Resource)] struct B(GpuBuffer<u32>);
/// ```
#[derive(Component, Default)]
pub struct BatchMirror {
    wanted: Vec<BatchPart>,
    got: HashMap<u64, BatchData>,
}

impl BatchMirror {
    /// Sets what the next copies read: `(key, buffer, words)` for each part. The buffers must have
    /// `COPY_SRC` (every `GpuBuffer` does). A range is clamped to its buffer; keys that are no
    /// longer asked for lose their data. Writes only when something changed.
    pub fn set_parts<'a>(
        &mut self,
        parts: impl IntoIterator<Item = (u64, &'a GpuBuffer<u32>, std::ops::Range<u32>)>,
    ) {
        let wanted: Vec<BatchPart> = parts
            .into_iter()
            .map(|(key, buffer, words)| BatchPart {
                key,
                buffer: buffer.handle().clone(),
                start: u64::from(words.start) * 4,
                end: u64::from(words.end) * 4,
            })
            .collect();
        if wanted != self.wanted {
            self.got.retain(|k, _| wanted.iter().any(|p| p.key == *k));
            self.wanted = wanted;
        }
    }

    /// The latest words received for `key`, if any has arrived.
    pub fn part(&self, key: u64) -> Option<BatchRead<'_>> {
        let d = self.got.get(&key)?;
        (d.updates > 0).then_some(BatchRead {
            words: &d.words,
            frame: d.frame,
            frame_age: d.frame_age,
            updates: d.updates,
        })
    }

    /// How many parts are asked for.
    pub fn len(&self) -> usize {
        self.wanted.len()
    }

    /// Is nothing asked for?
    pub fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }
}

/// Splits a delivered batch into its parts.
fn batch_sink(
    world: &mut World,
    entity: Entity,
    bytes: &[u8],
    produced: u32,
    layout: &[(u64, u64)],
) {
    let frame_age = age(now(world), produced);
    record_latency(world, frame_age);
    let Some(mut m) = world.get_mut::<BatchMirror>(entity) else {
        return;
    };
    let mut at = 0usize;
    for &(key, len) in layout {
        let end = at + len as usize;
        let Some(part) = bytes.get(at..end) else {
            break;
        };
        at = end;
        if !m.wanted.iter().any(|p| p.key == key) {
            continue;
        }
        let d = m.got.entry(key).or_default();
        copy_into(&mut d.words, part);
        d.frame = produced;
        d.frame_age = frame_age;
        d.updates += 1;
    }
}

/// **Untyped** mirror of a byte range of a buffer, updated every frame by Prism's path: for
/// code that doesn't know the buffer's `T` (the inspector reads only the visible rows of a
/// 1M-element table). With [`ReadbackBackend::Bevy`] it does nothing.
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
    /// Mirror of bytes `range` of `buffer` (the range is clamped to the buffer size and aligned
    /// to 4 bytes: the start down, the size up).
    pub fn new(buffer: Handle<ShaderBuffer>, range: std::ops::Range<u64>) -> Self {
        Self {
            buffer,
            range,
            latest: None,
            frame: 0,
            updates: 0,
        }
    }

    /// The buffer.
    pub fn buffer(&self) -> &Handle<ShaderBuffer> {
        &self.buffer
    }

    /// The requested range (bytes).
    pub fn range(&self) -> std::ops::Range<u64> {
        self.range.clone()
    }

    /// The most recent bytes (starting at `range.start & !3`).
    pub fn latest(&self) -> Option<&[u8]> {
        self.latest.as_deref()
    }

    /// `FrameCount` of the frame whose state is in [`Self::latest`].
    pub fn frame(&self) -> u32 {
        self.frame
    }

    /// How many updates have arrived.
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
        // Starts at an odd offset to force misalignment.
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
