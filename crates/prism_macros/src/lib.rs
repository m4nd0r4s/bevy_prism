//! Prism's procedural macros: `GpuType`, `gpu_type`, `Kernel`, `SurfaceMaterial`,
//! `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial`, `ParticleModule`,
//! `ParticleLayout`, the deprecated `VfxModule` and `prism_test`.
//!
//! This crate only wires the entry points (`#[proc_macro_*]`) to the implementation modules.
//! The usage documentation lives on the reexports in `prism_gpu` and `prism_compute`.

use proc_macro::TokenStream;

// The field attribute vocabulary is shared by every derive below (`fields.rs`): each derive
// registers all the names so that an unsupported one gets Prism's uniform error instead of
// rustc's "cannot find attribute".
mod fields;
mod globals;
mod gpu_type;
mod kernel;
mod mat_fields;
mod particle_fields;
mod particle_layout;
mod particle_module;
mod paths;
mod post_material;
mod prism_test;
mod sprite_surface;
mod surface_material;
mod surface_material_2d;
mod wgsl_names;

/// Derives `GpuType` for a `#[repr(C)]` struct; see `prism_gpu::GpuType`.
#[proc_macro_derive(GpuType, attributes(gpu))]
pub fn derive_gpu_type(input: TokenStream) -> TokenStream {
    gpu_type::derive(input.into()).into()
}

/// The `#[gpu_type(module = "...", auto_pad, uniform)]` attribute; see `prism_gpu::gpu_type`.
#[proc_macro_attribute]
pub fn gpu_type(attr: TokenStream, item: TokenStream) -> TokenStream {
    gpu_type::attribute(attr.into(), item.into()).into()
}

/// Derives `Kernel` (and `Component`) for a struct; see `prism_compute::Kernel`.
#[proc_macro_derive(
    Kernel,
    attributes(
        kernel,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        uniform
    )
)]
pub fn derive_kernel(input: TokenStream) -> TokenStream {
    kernel::derive(input.into()).into()
}

/// Derives `MaterialGlobals` (a global resource on the GPU); see `prism_gpu::globals`.
#[proc_macro_derive(MaterialGlobals, attributes(globals))]
pub fn derive_material_globals(input: TokenStream) -> TokenStream {
    globals::derive(input.into()).into()
}

/// Derives `SurfaceMaterial` (+ `AsBindGroup` and `bevy::pbr::Material`); see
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
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        mesh_sampler
    )
)]
pub fn derive_surface_material(input: TokenStream) -> TokenStream {
    surface_material::derive(input.into()).into()
}

/// Derives `SurfaceMaterial2d` (+ `AsBindGroup` and `Material2d`); see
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
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        mesh_sampler
    )
)]
pub fn derive_surface_material_2d(input: TokenStream) -> TokenStream {
    surface_material_2d::derive(input.into()).into()
}

/// Derives `SpriteSurface` (+ `AsBindGroup` and `MaterialExtension2d`); see
/// `prism_material::sprite` (feature `2d`).
#[proc_macro_derive(
    SpriteSurface,
    attributes(
        sprite,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        mesh_sampler
    )
)]
pub fn derive_sprite_surface(input: TokenStream) -> TokenStream {
    sprite_surface::derive(input.into()).into()
}

/// Derives `PostProcessMaterial` (+ the post-processing executor's `PostEffect`); see
/// `prism_material::post`.
#[proc_macro_derive(
    PostProcessMaterial,
    attributes(
        post,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        mesh_sampler
    )
)]
pub fn derive_post_process_material(input: TokenStream) -> TokenStream {
    post_material::derive(input.into()).into()
}

/// Derives `ParticleModule` (a `prism_particles` simulation type):
/// `#[particles(layout, shader, capacity, collide, name, integrate)]` (`#[vfx(..)]` is the old
/// spelling) and `#[param]`, `#[curve]`, `#[gradient]` and `#[mesh_sampler]` fields; see
/// `prism_particles`.
#[proc_macro_derive(
    ParticleModule,
    attributes(
        particles,
        vfx,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        mesh_sampler
    )
)]
pub fn derive_particle_module(input: TokenStream) -> TokenStream {
    particle_module::derive(input.into()).into()
}

/// Derives `ParticleLayout` (the attributes of a particle): `#[particle(position)]`,
/// `#[particle(velocity)]`, `age`, `lifetime`, `size`, `color`, `rotation` on fields (the rest are
/// custom attributes) and `#[layout(name = "..")]`; see `prism_particles`.
#[proc_macro_derive(ParticleLayout, attributes(particle, layout))]
pub fn derive_particle_layout(input: TokenStream) -> TokenStream {
    particle_layout::derive(input.into()).into()
}

/// The v1 name of `ParticleModule`, kept for one release: expands to the same code (`#[vfx(..)]`
/// is accepted as `#[particles(..)]`) and warns that it is deprecated.
#[deprecated(
    note = "renamed to `ParticleModule` (`#[derive(ParticleModule)]`, `#[particles(..)]`)"
)]
#[proc_macro_derive(
    VfxModule,
    attributes(
        vfx,
        particles,
        param,
        texture,
        storage,
        storage_texture,
        variant,
        blend,
        instance,
        view,
        weight,
        order,
        curve,
        gradient,
        mesh_sampler
    )
)]
pub fn derive_vfx_module(input: TokenStream) -> TokenStream {
    particle_module::derive(input.into()).into()
}

/// Headless GPU test: `#[prism_test] fn t(gpu: &mut GpuTestContext) { .. }`, with an automatic
/// `SKIP` when there is no adapter; `#[prism_test(shuffle_seeds = N)]` repeats the test with N
/// schedule-shuffle seeds. See the `prism_test` crate.
#[proc_macro_attribute]
pub fn prism_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    prism_test::attribute(attr.into(), item.into()).into()
}
