//! Scan (prefix sum) of `u32`: [`ExclusiveSum`] and [`InclusiveSum`].
//!
//! Three-level scan over blocks of 1024 elements (256 threads × 4): block sums, scan of the
//! sums (recursive, up to 2²⁸ elements) and scan of each block with its offset. Six dispatches,
//! with the sizes computed on the GPU. The workgroup scan uses subgroups when the device has
//! them (`@if(SUBGROUPS)`), otherwise shared memory.
//!
//! The sum is modulo 2³² (like `u32::wrapping_add`).

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::GpuBuffer;

use crate::{BLOCK, SLOT_MAIN, record_scan, record_setup, register_core, use_subgroups};

/// Exclusive scan: `output[i] = input[0] + .. + input[i-1]` (`output[0] = 0`).
///
/// `output` needs at least `input.len()` elements and must be a different buffer.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { counts: GpuBuffer<u32>, offsets: GpuBuffer<u32> }
/// fn offsets(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::scan::ExclusiveSum::new(&b.counts, &b.offsets));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct ExclusiveSum {
    input: GpuBuffer<u32>,
    output: GpuBuffer<u32>,
    subgroups: Option<bool>,
}

impl ExclusiveSum {
    /// Exclusive scan of `input` into `output`.
    pub fn new(input: &GpuBuffer<u32>, output: &GpuBuffer<u32>) -> Self {
        Self {
            input: input.clone(),
            output: output.clone(),
            subgroups: None,
        }
    }

    /// Forces (or forbids) the subgroups path (default: `GpuCapabilities::subgroups`).
    pub fn subgroups(mut self, on: bool) -> Self {
        self.subgroups = Some(on);
        self
    }
}

impl GpuAlgorithm for ExclusiveSum {
    fn record(self, gpu: &mut GpuCommands) {
        record(gpu, &self.input, &self.output, false, self.subgroups);
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}

/// Inclusive scan: `output[i] = input[0] + .. + input[i]`.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { a: GpuBuffer<u32>, b: GpuBuffer<u32> }
/// fn prefix(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::scan::InclusiveSum::new(&b.a, &b.b));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct InclusiveSum {
    input: GpuBuffer<u32>,
    output: GpuBuffer<u32>,
    subgroups: Option<bool>,
}

impl InclusiveSum {
    /// Inclusive scan of `input` into `output`.
    pub fn new(input: &GpuBuffer<u32>, output: &GpuBuffer<u32>) -> Self {
        Self {
            input: input.clone(),
            output: output.clone(),
            subgroups: None,
        }
    }

    /// Forces (or forbids) the subgroups path (default: `GpuCapabilities::subgroups`).
    pub fn subgroups(mut self, on: bool) -> Self {
        self.subgroups = Some(on);
        self
    }
}

impl GpuAlgorithm for InclusiveSum {
    fn record(self, gpu: &mut GpuCommands) {
        record(gpu, &self.input, &self.output, true, self.subgroups);
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}

fn record(
    gpu: &mut GpuCommands,
    input: &GpuBuffer<u32>,
    output: &GpuBuffer<u32>,
    inclusive: bool,
    subgroups: Option<bool>,
) {
    let label = "prism_std::scan";
    record_setup(gpu, label, input, BLOCK, SLOT_MAIN, 0, 0);
    record_scan(
        gpu,
        label,
        input,
        output,
        SLOT_MAIN,
        inclusive,
        use_subgroups(subgroups),
    );
}
