//! Device: errors, recovery and capabilities (see `docs/spikes/spike-f-recovery.md` and
//! `docs/phase-2-design.md`, "Wave 1 — Robustness").
//!
//! [`RenderErrorHandler`] is a non-capturing function pointer: the state of Prism's wrapper has
//! to come from world resources.
//!
//! This module also holds the adapter/device types used by the capabilities
//! (`GpuCapabilities`) and the device operations Prism needs outside the render graph: per-frame
//! `poll` (rule 3 of phase-0 §3.4), probing for an adapter (tests that `SKIP`) and destroying
//! the device (recovery tests with a real `DeviceLost`).

pub use bevy::render::error_handler::{
    ErrorType, RenderError, RenderErrorHandler, RenderErrorPolicy,
};
pub use bevy::render::renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice};
pub use bevy::render::settings::{RenderCreation, WgpuSettings};

pub use bevy::render::render_resource::{
    DownlevelFlags, TextureFormatFeatureFlags, WgpuAdapterInfo, WgpuFeatures, WgpuLimits,
};

/// The adapter's "downlevel" capabilities (WebGL2/GLES have no compute, for example).
pub use wgpu::DownlevelCapabilities;

/// Does a **non-blocking** device `poll`: delivers `map_async` callbacks and, above all, the
/// `DeviceLost` callback (without it Bevy only notices the loss ~140 frames later; spike F,
/// rule 3). `poll` errors are ignored (Bevy's `DeviceErrorHandler` already reports them).
pub fn poll_device(device: &RenderDevice) {
    let _ = device.poll(bevy::render::render_resource::PollType::Poll);
}

/// Really destroys the device (`wgpu::Device::destroy`), triggering a real
/// [`ErrorType::DeviceLost`]. **Recovery tests only.**
pub fn destroy_device(device: &RenderDevice) {
    device.wgpu_device().destroy();
}

/// Downlevel capabilities of the adapter in use.
pub fn downlevel_capabilities(adapter: &RenderAdapter) -> DownlevelCapabilities {
    adapter.get_downlevel_capabilities()
}

/// Support flags of `format` on this adapter (`STORAGE_READ_WRITE`, ...) and the allowed usages.
pub fn texture_format_features(
    adapter: &RenderAdapter,
    format: bevy::render::render_resource::TextureFormat,
) -> bevy::render::render_resource::TextureFormatFeatures {
    adapter.get_texture_format_features(format)
}

/// Probes (without creating a device) whether a GPU adapter exists with Bevy's default
/// backends. Returns the adapter's name and backend, or `None`.
///
/// Used by `prism_test` to print `SKIP` on machines without a GPU instead of panicking inside
/// `RenderPlugin`.
pub fn probe_adapter() -> Option<String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .ok()?;
    let info = adapter.get_info();
    Some(format!("{} ({:?})", info.name, info.backend))
}
