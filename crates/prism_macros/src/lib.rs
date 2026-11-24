//! Macros procedurais do Prism: `GpuType`, `gpu_type`, `Kernel` e `prism_test`.
//!
//! Esta crate só faz a ligação entre os pontos de entrada (`#[proc_macro_*]`) e os módulos
//! de implementação. A documentação de uso está nos reexports de `prism_gpu` e `prism_compute`.

use proc_macro::TokenStream;

mod gpu_type;
mod kernel;
mod paths;
mod prism_test;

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

/// Deriva `Kernel` (e `Component`) para um struct; ver `prism_compute::Kernel`.
#[proc_macro_derive(
    Kernel,
    attributes(kernel, storage, uniform, storage_texture, texture, variant, view)
)]
pub fn derive_kernel(input: TokenStream) -> TokenStream {
    kernel::derive(input.into()).into()
}

/// Teste de GPU headless: `#[prism_test] fn t(gpu: &mut GpuTestContext) { .. }`, com `SKIP`
/// automático sem adapter; `#[prism_test(shuffle_seeds = N)]` repete o teste com N sementes de
/// shuffle dos schedules. Ver a crate `prism_test`.
#[proc_macro_attribute]
pub fn prism_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    prism_test::attribute(attr.into(), item.into()).into()
}
