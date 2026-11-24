//! Umbrella crate: re-exporta todas as crates do Prism atrás de feature flags.
//!
//! Ver `docs/proposta.md` na raiz do repositório.

extern crate self as bevy_prism;

/// Caminhos usados pelo código gerado pelas macros do Prism (`prism_macros`). Não é API pública.
///
/// Numa crate que depende de `bevy_prism`, o derive usa estes caminhos:
///
/// ```
/// use bevy_prism::__private::gpu::{GpuLayout, GpuType};
///
/// #[derive(GpuType, Clone, Copy)]
/// #[repr(C)]
/// struct S { x: f32, y: u32 }
///
/// assert_eq!(<S as GpuLayout>::SIZE, 8);
/// ```
#[doc(hidden)]
pub mod __private {
    pub use prism_gpu as gpu;
}
