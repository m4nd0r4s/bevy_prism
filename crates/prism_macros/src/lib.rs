//! Macros procedurais do Prism: `GpuType`, `gpu_type` e (futuro) `Kernel`.
//!
//! Esta crate só faz a ligação entre os pontos de entrada (`#[proc_macro_*]`) e os módulos
//! de implementação. A documentação de uso está nos reexports de `prism_gpu`.

use proc_macro::TokenStream;

mod gpu_type;
mod paths;

/// Deriva `GpuType` para um struct `#[repr(C)]`; ver `prism_gpu::GpuType`.
#[proc_macro_derive(GpuType, attributes(gpu))]
pub fn derive_gpu_type(input: TokenStream) -> TokenStream {
    gpu_type::derive(input.into()).into()
}

/// Atributo `#[gpu_type(module = "...", auto_pad, uniform)]`; ver `prism_gpu::gpu_type`.
#[proc_macro_attribute]
pub fn gpu_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    gpu_type::attribute(attr.into(), item.into()).into()
}
