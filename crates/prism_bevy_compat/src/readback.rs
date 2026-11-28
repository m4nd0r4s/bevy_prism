//! Bevy's GPU readback (see `docs/spikes/spike-e-readback.md`).
//!
//! `prism_gpu` builds the typed readback (`GpuRead<T>`, `CpuMirror<T>`) on top of these types.
//! ⚠️ Bevy 0.20's `Readback` does **not** survive a device recover (phase-0 §3.4, rule 5).

pub use bevy::render::gpu_readback::{Readback, ReadbackComplete, ReadbackOnce};

/// The pipelined rendering plugin. With it active, readback latency is 2 frames;
/// without it, 1 frame.
#[cfg(not(target_arch = "wasm32"))]
pub use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;

/// The main world, accessible (mutably) from the `ExtractSchedule`. Prism's own readback
/// delivers data to the main world through it, like Bevy's `sync_readbacks`.
pub use bevy::render::MainWorld;
