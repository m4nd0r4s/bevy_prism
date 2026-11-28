//! Readback de GPU do Bevy (ver `docs/spikes/spike-e-readback.md`).
//!
//! O `prism_gpu` constrói o readback tipado (`GpuRead<T>`, `CpuMirror<T>`) sobre estes tipos.
//! ⚠️ O `Readback` do Bevy 0.20 **não** sobrevive a um recover do device (phase-0 §3.4, regra 5).

pub use bevy::render::gpu_readback::{Readback, ReadbackComplete, ReadbackOnce};

/// Plugin do pipelined rendering. Com ele ativo, a latência do readback é de 2 frames;
/// sem ele, 1 frame.
#[cfg(not(target_arch = "wasm32"))]
pub use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;

/// O main world, acessível (mutável) a partir do `ExtractSchedule`. O readback próprio do Prism
/// entrega os dados ao main world por aqui, como o `sync_readbacks` do Bevy.
pub use bevy::render::MainWorld;
