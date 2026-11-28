//! `u32` histogram with atomic bins: [`Histogram`].

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::GpuBuffer;

use crate::kernels::{StdHistClear, StdHistogram};
use crate::{SLOT_HIST, TILE, args_buf, args_offset, info_buf, record_setup, register_core};

/// Counts how many values of `data` fall into each bin: `bins[data[i] >> shift] += 1`. Values
/// whose bin is past the length of `bins` are ignored.
///
/// - By default the bins are cleared first; [`Self::accumulate`] adds to what was already there.
/// - Up to 4096 bins, each workgroup counts in shared memory (local atomics) and adds into the
///   buffer at the end; with more bins, global atomics.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { data: GpuBuffer<u32>, bins: GpuBuffer<u32> }
/// fn hist(mut gpu: GpuCommands, b: Res<Bufs>) {
///     // 256 bins from the top 8 bits of each value.
///     gpu.run(prism_std::histogram::Histogram::new(&b.data, &b.bins).shift(24));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Histogram {
    data: GpuBuffer<u32>,
    bins: GpuBuffer<u32>,
    shift: u32,
    clear: bool,
}

impl Histogram {
    /// Histogram of `data` into `bins` (the number of bins is the length of `bins`).
    pub fn new(data: &GpuBuffer<u32>, bins: &GpuBuffer<u32>) -> Self {
        Self {
            data: data.clone(),
            bins: bins.clone(),
            shift: 0,
            clear: true,
        }
    }

    /// Bin of each value = `value >> shift` (default 0).
    pub fn shift(mut self, shift: u32) -> Self {
        self.shift = shift.min(31);
        self
    }

    /// Does not clear the bins before counting.
    pub fn accumulate(mut self) -> Self {
        self.clear = false;
        self
    }
}

impl GpuAlgorithm for Histogram {
    fn record(self, gpu: &mut GpuCommands) {
        let label = "prism_std::histogram";
        if self.clear {
            gpu.dispatch(StdHistClear {
                bins: self.bins.clone(),
            })
            .per_element(&self.bins)
            .label(format!("{label}/clear"));
        }
        record_setup(gpu, label, &self.data, TILE, SLOT_HIST, 0, 0);
        gpu.dispatch(StdHistogram {
            data: self.data,
            bins: self.bins,
            info: info_buf(),
            p: UVec4::new(self.shift, SLOT_HIST, 0, 0),
        })
        .indirect(&args_buf(), args_offset(SLOT_HIST, 0))
        .label(format!("{label}/count"));
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}
