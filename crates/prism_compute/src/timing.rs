//! GPU timings per graph node (proposal §8.8): timestamp queries at the start/end of each
//! compute pass (`TIMESTAMP_QUERY`) and, for the user's render systems, in the encoder
//! (`TIMESTAMP_QUERY_INSIDE_ENCODERS`). Without support, nothing is measured
//! ([`PrismTimings::supported`] = `Some(false)`).
//!
//! With timings enabled ([`PrismTimingSettings::enabled`]), each dispatch gets its own compute
//! pass (batches are undone) so that the time is per node.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement, DiagnosticPath, DiagnosticsStore};
use bevy::platform::collections::HashMap;
use bevy::platform::time::Instant;
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{
    BufferDescriptor, BufferUsages, MapMode, PollType, WgpuFeatures,
};
use prism_bevy_compat::render::wgpu_extra::{QuerySet, QuerySetDescriptor, QueryType};
use prism_bevy_compat::render::{Buffer, Extract, RenderContext, RenderDevice, RenderQueue};
use prism_graph::GpuStage;

/// Turns GPU timings on/off (main-world resource; off by default).
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct PrismTimingSettings {
    /// Measures each node's GPU time (when the device supports timestamp queries).
    pub enabled: bool,
    /// Also publishes to Bevy's `DiagnosticsStore` (`prism/gpu/<node>`, in ms), if present.
    pub diagnostics: bool,
}

/// GPU time of one node in one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeTiming {
    /// Node name (as in `PrismGraph`).
    pub name: String,
    /// Stage.
    pub stage: GpuStage,
    /// GPU time summed over all runs in the frame (per camera, in per-view stages),
    /// in milliseconds.
    pub gpu_ms: f64,
    /// Runs measured in the frame.
    pub runs: u32,
}

/// Most recent GPU timings (main world). They arrive a few frames late (asynchronous map).
#[derive(Resource, Clone, Debug, Default)]
pub struct PrismTimings {
    /// `None` before the render world reports; `Some(false)` without `TIMESTAMP_QUERY`.
    pub supported: Option<bool>,
    /// The device also measures inside encoders (the user's render systems).
    pub inside_encoders: bool,
    /// Nodes measured in the last resolved frame, in execution order.
    pub nodes: Vec<NodeTiming>,
    /// Frames resolved so far.
    pub frames: u64,
}

impl PrismTimings {
    /// Time of node `name` in the last resolved frame.
    pub fn get(&self, name: &str) -> Option<&NodeTiming> {
        self.nodes.iter().find(|n| n.name == name)
    }

    /// Sum of all nodes, in ms.
    pub fn total_ms(&self) -> f64 {
        self.nodes.iter().map(|n| n.gpu_ms).sum()
    }
}

#[derive(Default)]
struct SharedInner {
    supported: Option<bool>,
    inside_encoders: bool,
    latest: Option<Vec<NodeTiming>>,
}

/// Render world → main world channel.
#[derive(Resource, Clone, Default)]
pub(crate) struct TimingShared(Arc<Mutex<SharedInner>>);

impl TimingShared {
    fn lock(&self) -> std::sync::MutexGuard<'_, SharedInner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

const MAX_QUERIES: u32 = 512;
const SLOTS: usize = 3;

enum SlotState {
    Free,
    /// Resolved and copied in the frame; still needs mapping (after submit).
    Pending,
    Mapping(Arc<AtomicBool>),
}

struct Slot {
    resolve: Buffer,
    read: Buffer,
    state: SlotState,
    spans: Vec<(String, GpuStage)>,
}

/// Timer state in the render world. Recreated in `RenderStartup` (recovery).
#[derive(Resource)]
pub(crate) struct GpuTimer {
    supported: bool,
    inside_encoders: bool,
    period_ns: f64,
    enabled: bool,
    active: Option<usize>,
    query_set: Option<QuerySet>,
    spans: Vec<(String, GpuStage)>,
    slots: Vec<Slot>,
}

impl FromWorld for GpuTimer {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>().clone();
        let period = f64::from(world.resource::<RenderQueue>().get_timestamp_period());
        let features = device.features();
        let supported = features.contains(WgpuFeatures::TIMESTAMP_QUERY);
        let inside_encoders =
            supported && features.contains(WgpuFeatures::TIMESTAMP_QUERY_INSIDE_ENCODERS);
        let (query_set, slots) = if supported {
            let qs = device.wgpu_device().create_query_set(&QuerySetDescriptor {
                label: Some("prism_timings"),
                ty: QueryType::Timestamp,
                count: MAX_QUERIES,
            });
            let size = u64::from(MAX_QUERIES) * 8;
            let slots = (0..SLOTS)
                .map(|_| Slot {
                    resolve: device.create_buffer(&BufferDescriptor {
                        label: Some("prism_timings_resolve"),
                        size,
                        usage: BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC,
                        mapped_at_creation: false,
                    }),
                    read: device.create_buffer(&BufferDescriptor {
                        label: Some("prism_timings_read"),
                        size,
                        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    state: SlotState::Free,
                    spans: Vec::new(),
                })
                .collect();
            (Some(qs), slots)
        } else {
            (None, Vec::new())
        };
        if let Some(shared) = world.get_resource::<TimingShared>() {
            let mut s = shared.lock();
            s.supported = Some(supported);
            s.inside_encoders = inside_encoders;
        }
        Self {
            supported,
            inside_encoders,
            period_ns: period,
            enabled: false,
            active: None,
            query_set,
            spans: Vec::new(),
            slots,
        }
    }
}

impl GpuTimer {
    /// Timings are active this frame.
    pub fn active(&self) -> bool {
        self.active.is_some()
    }

    pub fn inside_encoders(&self) -> bool {
        self.inside_encoders && self.active()
    }

    /// Reserves a pair of queries (begin, end) for `name`.
    pub fn span(&mut self, name: &str, stage: GpuStage) -> Option<(&QuerySet, u32)> {
        self.active?;
        let k = self.spans.len() as u32;
        if (k + 1) * 2 > MAX_QUERIES {
            return None;
        }
        self.spans.push((name.to_string(), stage));
        Some((self.query_set.as_ref()?, k * 2))
    }

    pub fn query_set(&self) -> Option<&QuerySet> {
        self.query_set.as_ref()
    }
}

/// Extraction: on/off.
pub(crate) fn extract_timing_settings(
    settings: Extract<Option<Res<PrismTimingSettings>>>,
    mut timer: Option<ResMut<GpuTimer>>,
) {
    if let Some(t) = timer.as_deref_mut() {
        t.enabled = settings.as_ref().is_some_and(|s| s.enabled);
    }
}

/// Start of frame: reads the mapped slots and picks a free slot.
pub(crate) fn begin_timing(
    timer: Option<ResMut<GpuTimer>>,
    device: Res<RenderDevice>,
    shared: Res<TimingShared>,
) {
    let Some(mut timer) = timer else { return };
    let timer = &mut *timer;
    timer.active = None;
    timer.spans.clear();
    if !timer.supported {
        return;
    }
    if timer
        .slots
        .iter()
        .any(|s| matches!(s.state, SlotState::Mapping(_)))
    {
        let _ = device.poll(PollType::Poll);
    }
    let period = timer.period_ns;
    for slot in &mut timer.slots {
        let SlotState::Mapping(flag) = &slot.state else {
            continue;
        };
        if !flag.load(Ordering::Acquire) {
            continue;
        }
        let n = slot.spans.len();
        let mut ticks = vec![0u64; n * 2];
        {
            let slice = slot.read.slice(0..(n as u64 * 16));
            if let Ok(view) = slice.get_mapped_range() {
                for (i, c) in view.as_chunks::<8>().0.iter().enumerate().take(n * 2) {
                    ticks[i] = u64::from_le_bytes(*c);
                }
            }
        }
        slot.read.unmap();
        let mut agg: Vec<NodeTiming> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::default();
        for (k, (name, stage)) in slot.spans.drain(..).enumerate() {
            let (b, e) = (ticks[2 * k], ticks[2 * k + 1]);
            let ms = e.saturating_sub(b) as f64 * period / 1.0e6;
            match index.get(&name) {
                Some(&i) => {
                    agg[i].gpu_ms += ms;
                    agg[i].runs += 1;
                }
                None => {
                    index.insert(name.clone(), agg.len());
                    agg.push(NodeTiming {
                        name,
                        stage,
                        gpu_ms: ms,
                        runs: 1,
                    });
                }
            }
        }
        shared.lock().latest = Some(agg);
        slot.state = SlotState::Free;
    }
    if timer.enabled {
        timer.active = timer
            .slots
            .iter()
            .position(|s| matches!(s.state, SlotState::Free));
    }
}

/// End of the executors (RenderGraph, after `FrameEnd`): resolves the queries into the active slot.
pub(crate) fn resolve_timing(mut ctx: RenderContext, timer: Option<ResMut<GpuTimer>>) {
    let Some(mut timer) = timer else { return };
    let timer = &mut *timer;
    let Some(slot_i) = timer.active.take() else {
        return;
    };
    if timer.spans.is_empty() {
        return;
    }
    let Some(qs) = &timer.query_set else { return };
    let n = timer.spans.len() as u32 * 2;
    let slot = &mut timer.slots[slot_i];
    let enc = ctx.command_encoder();
    enc.resolve_query_set(qs, 0..n, &slot.resolve, 0);
    enc.copy_buffer_to_buffer(&slot.resolve, 0, &slot.read, 0, Some(u64::from(n) * 8));
    slot.spans = std::mem::take(&mut timer.spans);
    slot.state = SlotState::Pending;
}

/// After submit (`RenderSystems::Cleanup`): maps the resolved slots.
pub(crate) fn map_timing(timer: Option<ResMut<GpuTimer>>) {
    let Some(mut timer) = timer else { return };
    for slot in &mut timer.slots {
        if !matches!(slot.state, SlotState::Pending) {
            continue;
        }
        let flag = Arc::new(AtomicBool::new(false));
        let f = flag.clone();
        let n = slot.spans.len() as u64 * 16;
        slot.read.slice(0..n).map_async(MapMode::Read, move |r| {
            if r.is_ok() {
                f.store(true, Ordering::Release);
            }
        });
        slot.state = SlotState::Mapping(flag);
    }
}

/// Main world (`PreUpdate`): applies the timings and publishes to the `DiagnosticsStore`.
pub(crate) fn apply_timings(
    shared: Res<TimingShared>,
    settings: Option<Res<PrismTimingSettings>>,
    mut timings: ResMut<PrismTimings>,
    store: Option<ResMut<DiagnosticsStore>>,
) {
    let latest = {
        let mut s = shared.lock();
        if timings.supported != s.supported {
            timings.supported = s.supported;
        }
        timings.inside_encoders = s.inside_encoders;
        s.latest.take()
    };
    let Some(nodes) = latest else { return };
    timings.frames += 1;
    timings.nodes = nodes;
    let publish = settings.is_some_and(|s| s.diagnostics);
    if let (true, Some(mut store)) = (publish, store) {
        let now = Instant::now();
        for n in &timings.nodes {
            let clean: String = n
                .name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let path = DiagnosticPath::new(format!("prism/gpu/{clean}"));
            if store.get(&path).is_none() {
                store.add(Diagnostic::new(path.clone()).with_suffix("ms"));
            }
            if let Some(d) = store.get_mut(&path) {
                d.add_measurement(DiagnosticMeasurement {
                    time: now,
                    value: n.gpu_ms,
                });
            }
        }
    }
}
