//! Dispatch/draw indireto: os tipos dos argumentos ([`DispatchIndirectArgs`],
//! [`DrawIndirectArgs`], [`DrawIndexedIndirectArgs`]), buffers com `INDIRECT`
//! ([`IndirectAssetsExt`]) e o módulo WESL `bevy_prism::dispatch` (índice linear de um dispatch
//! dobrado em Y, ver [`fold_workgroups`](crate::fold_workgroups)).

use bevy::prelude::*;
use prism_bevy_compat::render::BufferUsages;
use prism_gpu::{GpuAssets, GpuBuffer, GpuBufferDesc, GpuType};

/// Argumentos de `dispatch_workgroups_indirect` (módulo WESL `bevy_prism::indirect`).
///
/// Num kernel que **escreve** os argumentos com atômicos, declare o buffer como `u32`
/// (`#[storage(read_write, atomic)] args: GpuBuffer<u32>`, três elementos) e despache o outro
/// kernel com [`Dispatch::indirect`](crate::Dispatch::indirect)`(&args, 0)`; o grafo ordena os
/// dois pelo acesso ao buffer.
#[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq)]
#[gpu(module = "bevy_prism::indirect")]
#[repr(C)]
pub struct DispatchIndirectArgs {
    /// Workgroups em X.
    pub x: u32,
    /// Workgroups em Y.
    pub y: u32,
    /// Workgroups em Z.
    pub z: u32,
}

impl DispatchIndirectArgs {
    /// `(x, y, z)` workgroups.
    pub fn new(x: u32, y: u32, z: u32) -> Self {
        Self { x, y, z }
    }
}

/// Argumentos de `draw_indirect` (módulo WESL `bevy_prism::indirect`).
#[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq)]
#[gpu(module = "bevy_prism::indirect")]
#[repr(C)]
pub struct DrawIndirectArgs {
    /// Vértices por instância.
    pub vertex_count: u32,
    /// Instâncias.
    pub instance_count: u32,
    /// Primeiro vértice.
    pub first_vertex: u32,
    /// Primeira instância.
    pub first_instance: u32,
}

/// Argumentos de `draw_indexed_indirect` (módulo WESL `bevy_prism::indirect`).
#[derive(GpuType, Clone, Copy, Debug, PartialEq, Eq)]
#[gpu(module = "bevy_prism::indirect")]
#[repr(C)]
pub struct DrawIndexedIndirectArgs {
    /// Índices por instância.
    pub index_count: u32,
    /// Instâncias.
    pub instance_count: u32,
    /// Primeiro índice.
    pub first_index: u32,
    /// Somado a cada índice.
    pub base_vertex: i32,
    /// Primeira instância.
    pub first_instance: u32,
}

/// Criação de buffers de argumentos indiretos e contadores atômicos.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// fn setup(mut gpu: GpuAssets) {
///     // Três u32 (x, y, z) = (0, 1, 1): um kernel soma em x com atomicAdd, outro é despachado
///     // com Dispatch::indirect(&args, 0).
///     let args: GpuBuffer<u32> = gpu.indirect_counter();
///     let typed = gpu.indirect_dispatch_args(DispatchIndirectArgs::new(4, 1, 1));
///     # let _ = (args, typed);
/// }
/// ```
pub trait IndirectAssetsExt {
    /// Buffer com `[args]` e usos `STORAGE | INDIRECT | COPY_*`.
    fn indirect_dispatch_args(
        &mut self,
        args: DispatchIndirectArgs,
    ) -> GpuBuffer<DispatchIndirectArgs>;
    /// Buffer com `[args]` para `draw_indirect`.
    fn indirect_draw_args(&mut self, args: DrawIndirectArgs) -> GpuBuffer<DrawIndirectArgs>;
    /// Contador atômico usável como argumentos de dispatch: `[0, 1, 1]` (`u32`), com `INDIRECT`.
    /// No shader: `#[storage(read_write, atomic)]` e `atomicAdd(&args[0], 1u)`.
    fn indirect_counter(&mut self) -> GpuBuffer<u32>;
    /// Buffer qualquer com o uso `INDIRECT` acrescentado.
    fn indirect_buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T>;
}

impl IndirectAssetsExt for GpuAssets<'_> {
    fn indirect_dispatch_args(
        &mut self,
        args: DispatchIndirectArgs,
    ) -> GpuBuffer<DispatchIndirectArgs> {
        self.indirect_buffer(vec![args])
    }

    fn indirect_draw_args(&mut self, args: DrawIndirectArgs) -> GpuBuffer<DrawIndirectArgs> {
        self.indirect_buffer(vec![args])
    }

    fn indirect_counter(&mut self) -> GpuBuffer<u32> {
        self.indirect_buffer(vec![0u32, 1, 1])
    }

    fn indirect_buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T> {
        self.buffer_desc(GpuBufferDesc::from_data(data).add_usage(BufferUsages::INDIRECT))
    }
}

/// Módulo WESL `bevy_prism::dispatch` (registrado pelo `PrismComputePlugin`).
pub(crate) const DISPATCH_MODULE: &str = "bevy_prism::dispatch";

/// Fonte do módulo `bevy_prism::dispatch`.
pub(crate) const DISPATCH_MODULE_SOURCE: &str = "\
// Gerado pelo Prism. Não edite.
// Índice linear de uma thread num dispatch 1D possivelmente dobrado em Y (ver fold_workgroups).
// `workgroup_size_x` = @workgroup_size em X.
fn linear_index(global_id: vec3<u32>, num_workgroups: vec3<u32>, workgroup_size_x: u32) -> u32 {
    return global_id.x + global_id.y * num_workgroups.x * workgroup_size_x;
}
";

/// Registra os tipos e módulos WESL do indireto/dispatch.
pub(crate) fn register(app: &mut App) {
    use prism_gpu::GpuTypeAppExt;
    use prism_shader::GeneratedModulesAppExt;
    if app.world().contains_resource::<Assets<Shader>>() {
        app.register_gpu_type::<DispatchIndirectArgs>()
            .register_gpu_type::<DrawIndirectArgs>()
            .register_gpu_type::<DrawIndexedIndirectArgs>()
            .register_wesl_module(DISPATCH_MODULE, DISPATCH_MODULE_SOURCE);
    }
}
