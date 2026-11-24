//! Argumentos de dispatch indireto a partir de uma contagem que está na GPU:
//! [`ArgsFromCount`].

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuBuffer, GpuType};

use crate::kernels::StdArgsFromCount;
use crate::{as_u32, register_core};

/// Escreve `(ceil(count[0] / workgroup_size), 1, 1)` em `args`, para um
/// `Dispatch::indirect(&args, 0)` cobrir `count[0]` threads.
///
/// - `args` é um `GpuBuffer<DispatchIndirectArgs>` (ou `u32` com 3+ elementos) com o uso
///   `INDIRECT` (`IndirectAssetsExt::indirect_dispatch_args`/`indirect_counter`).
/// - Acima de 65 535 workgroups o dispatch é dobrado em Y (`y = ceil(w / 65535)`,
///   `x = ceil(w / y)`): o kernel consumidor tem de linearizar com
///   `bevy_prism::dispatch::linear_index` e testar o limite.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { count: GpuBuffer<u32>, args: GpuBuffer<DispatchIndirectArgs> }
/// fn after_compact(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::indirect::ArgsFromCount::new(&b.count, &b.args, 64));
///     // gpu.dispatch(MeuKernel { .. }).indirect(&b.args, 0);
/// }
/// ```
#[derive(Clone, Debug)]
pub struct ArgsFromCount {
    count: GpuBuffer<u32>,
    args: GpuBuffer<u32>,
    workgroup_size: u32,
    count_index: u32,
    args_index: u32,
}

impl ArgsFromCount {
    /// Argumentos em `args[0..3]` para `count[0]` threads em workgroups de `workgroup_size`.
    ///
    /// # Panics
    ///
    /// Se `workgroup_size` for 0.
    pub fn new<A: GpuType>(
        count: &GpuBuffer<u32>,
        args: &GpuBuffer<A>,
        workgroup_size: u32,
    ) -> Self {
        assert!(workgroup_size > 0, "ArgsFromCount: workgroup_size = 0");
        Self {
            count: count.clone(),
            args: as_u32(args),
            workgroup_size,
            count_index: 0,
            args_index: 0,
        }
    }

    /// Lê a contagem de `count[index]` (padrão 0).
    pub fn count_index(mut self, index: u32) -> Self {
        self.count_index = index;
        self
    }

    /// Escreve os argumentos a partir de `args` como `u32` no índice `index` (padrão 0; o byte
    /// do `Dispatch::indirect` é `4 * index`).
    pub fn args_index(mut self, index: u32) -> Self {
        self.args_index = index;
        self
    }
}

impl GpuAlgorithm for ArgsFromCount {
    fn record(self, gpu: &mut GpuCommands) {
        gpu.dispatch(StdArgsFromCount {
            count: self.count,
            args: self.args,
            p: UVec4::new(self.workgroup_size, self.count_index, self.args_index, 0),
        })
        .workgroups(UVec3::ONE)
        .label("prism_std::args_from_count");
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}
