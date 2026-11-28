//! Device: erros, recovery e capacidades (ver `docs/spikes/spike-f-recovery.md` e
//! `docs/phase-2-design.md`, "Leva 1 — Robustez").
//!
//! O [`RenderErrorHandler`] é um ponteiro de função sem captura: o estado do wrapper do Prism
//! tem de vir de recursos dos mundos.
//!
//! Também ficam aqui os tipos de adapter/device usados pelas capacidades (`GpuCapabilities`)
//! e as operações de device que o Prism precisa fora do render graph: `poll` por frame
//! (regra 3 da phase-0 §3.4), sondar se existe adapter (testes que fazem `SKIP`) e destruir o
//! device (testes de recovery com um `DeviceLost` real).

pub use bevy::render::error_handler::{
    ErrorType, RenderError, RenderErrorHandler, RenderErrorPolicy,
};
pub use bevy::render::renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice};
pub use bevy::render::settings::{RenderCreation, WgpuSettings};

pub use bevy::render::render_resource::{
    DownlevelFlags, TextureFormatFeatureFlags, WgpuAdapterInfo, WgpuFeatures, WgpuLimits,
};

/// Capacidades "downlevel" do adapter (WebGL2/GLES não têm compute, por exemplo).
pub use wgpu::DownlevelCapabilities;

/// Faz um `poll` **não bloqueante** do device: entrega callbacks de `map_async` e, sobretudo,
/// o callback de `DeviceLost` (sem isso o Bevy só percebe a perda ~140 frames depois; spike F,
/// regra 3). Erros do `poll` são ignorados (o `DeviceErrorHandler` do Bevy já os reporta).
pub fn poll_device(device: &RenderDevice) {
    let _ = device.poll(bevy::render::render_resource::PollType::Poll);
}

/// Destrói o device de verdade (`wgpu::Device::destroy`), provocando um
/// [`ErrorType::DeviceLost`] real. **Só para testes de recovery.**
pub fn destroy_device(device: &RenderDevice) {
    device.wgpu_device().destroy();
}

/// Capacidades downlevel do adapter em uso.
pub fn downlevel_capabilities(adapter: &RenderAdapter) -> DownlevelCapabilities {
    adapter.get_downlevel_capabilities()
}

/// Flags de suporte do `format` neste adapter (`STORAGE_READ_WRITE`, ...) e os usos permitidos.
pub fn texture_format_features(
    adapter: &RenderAdapter,
    format: bevy::render::render_resource::TextureFormat,
) -> bevy::render::render_resource::TextureFormatFeatures {
    adapter.get_texture_format_features(format)
}

/// Sonda (sem criar device) se existe um adapter de GPU com os backends padrão do Bevy.
/// Devolve o nome e o backend do adapter, ou `None`.
///
/// Usado pelo `prism_test` para imprimir `SKIP` em máquinas sem GPU em vez de entrar em pânico
/// dentro do `RenderPlugin`.
pub fn probe_adapter() -> Option<String> {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        bevy::tasks::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .ok()?;
    let info = adapter.get_info();
    Some(format!("{} ({:?})", info.name, info.backend))
}
