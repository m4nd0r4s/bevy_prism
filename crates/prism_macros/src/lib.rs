//! Macros procedurais do Prism: `GpuType`, `gpu_type`, `Kernel`, `SurfaceMaterial`,
//! `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial` e `prism_test`.
//!
//! Esta crate só faz a ligação entre os pontos de entrada (`#[proc_macro_*]`) e os módulos
//! de implementação. A documentação de uso está nos reexports de `prism_gpu` e `prism_compute`.

use proc_macro::TokenStream;

mod globals;
mod gpu_type;
mod kernel;
mod mat_fields;
mod paths;
mod post_material;
mod prism_test;
mod sprite_surface;
mod surface_material;
mod surface_material_2d;
mod vfx_module;
mod wgsl_names;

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

/// Deriva `MaterialGlobals` (recurso global na GPU); ver `prism_gpu::globals`.
#[proc_macro_derive(MaterialGlobals, attributes(globals))]
pub fn derive_material_globals(input: TokenStream) -> TokenStream {
    globals::derive(input.into()).into()
}

/// Deriva `SurfaceMaterial` (+ `AsBindGroup` e `bevy::pbr::Material`); ver
/// `prism_material::material`.
#[proc_macro_derive(
    SurfaceMaterial,
    attributes(
        material,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance
    )
)]
pub fn derive_surface_material(input: TokenStream) -> TokenStream {
    surface_material::derive(input.into()).into()
}

/// Deriva `SurfaceMaterial2d` (+ `AsBindGroup` e `Material2d`); ver
/// `prism_material::material2d` (feature `2d`).
#[proc_macro_derive(
    SurfaceMaterial2d,
    attributes(
        material2d,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance
    )
)]
pub fn derive_surface_material_2d(input: TokenStream) -> TokenStream {
    surface_material_2d::derive(input.into()).into()
}

/// Deriva `SpriteSurface` (+ `AsBindGroup` e `MaterialExtension2d`); ver
/// `prism_material::sprite` (feature `2d`).
#[proc_macro_derive(
    SpriteSurface,
    attributes(
        sprite,
        param,
        texture,
        variant,
        storage,
        storage_texture,
        blend,
        instance
    )
)]
pub fn derive_sprite_surface(input: TokenStream) -> TokenStream {
    sprite_surface::derive(input.into()).into()
}

/// Deriva `PostProcessMaterial` (+ o `PostEffect` do executor de pós); ver
/// `prism_material::post`.
#[proc_macro_derive(
    PostProcessMaterial,
    attributes(post, param, texture, variant, weight, order)
)]
pub fn derive_post_process_material(input: TokenStream) -> TokenStream {
    post_material::derive(input.into()).into()
}

/// Deriva `VfxModule` (um tipo de efeito do `prism_vfx`): `#[vfx(shader, capacity, collide, name)]`
/// e campos `#[param]`; ver `prism_vfx`.
#[proc_macro_derive(VfxModule, attributes(vfx, param))]
pub fn derive_vfx_module(input: TokenStream) -> TokenStream {
    vfx_module::derive(input.into()).into()
}

/// Teste de GPU headless: `#[prism_test] fn t(gpu: &mut GpuTestContext) { .. }`, com `SKIP`
/// automático sem adapter; `#[prism_test(shuffle_seeds = N)]` repete o teste com N sementes de
/// shuffle dos schedules. Ver a crate `prism_test`.
#[proc_macro_attribute]
pub fn prism_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    prism_test::attribute(attr.into(), item.into()).into()
}
