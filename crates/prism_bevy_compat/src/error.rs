//! Tratamento de erros do device (ver `docs/spikes/spike-f-recovery.md`).
//!
//! O [`RenderErrorHandler`] é um ponteiro de função sem captura: o estado do wrapper do Prism
//! tem de vir de recursos dos mundos.

pub use bevy::render::error_handler::{
    ErrorType, RenderError, RenderErrorHandler, RenderErrorPolicy,
};
pub use bevy::render::settings::{RenderCreation, WgpuSettings};
