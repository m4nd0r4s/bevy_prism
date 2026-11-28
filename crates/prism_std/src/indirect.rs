//! Indirect dispatch arguments from a count that lives on the GPU:
//! [`ArgsFromCount`].

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuBuffer, GpuType};

use crate::kernels::StdArgsFromCount;
use crate::{as_u32, register_core};

/// Writes `(ceil(count[0] / workgroup_size), 1, 1)` to `args`, so that a
/// `Dispatch::indirect(&args, 0)` covers `count[0]` threads.
///
/// - `args` is a `GpuBuffer<DispatchIndirectArgs>` (or `u32` with 3+ elements) with the
///   `INDIRECT` usage (`IndirectAssetsExt::indirect_dispatch_args`/`indirect_counter`).
/// - Above 65,535 workgroups the dispatch is folded into Y (`y = ceil(w / 65535)`,
///   `x = ceil(w / y)`): the consuming kernel must linearize with
///   `bevy_prism::dispatch::linear_index` and check the bound.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { count: GpuBuffer<u32>, args: GpuBuffer<DispatchIndirectArgs> }
/// fn after_compact(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::indirect::ArgsFromCount::new(&b.count, &b.args, 64));
///     // gpu.dispatch(MyKernel { .. }).indirect(&b.args, 0);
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
    /// Arguments in `args[0..3]` for `count[0]` threads in workgroups of `workgroup_size`.
    ///
    /// # Panics
    ///
    /// If `workgroup_size` is 0.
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

    /// Reads the count from `count[index]` (default 0).
    pub fn count_index(mut self, index: u32) -> Self {
        self.count_index = index;
        self
    }

    /// Writes the arguments starting at `u32` index `index` of `args` (default 0; the
    /// `Dispatch::indirect` byte offset is `4 * index`).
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
