//! Stable LSD radix sort of `u32` keys, optionally with values: [`RadixSort`].
//!
//! Four 8-bit passes. In each pass: a histogram of the digit per tile of 4096 keys
//! (`hist[digit * tiles + tile]`), an exclusive scan of that histogram (the same scan as
//! [`scan`](crate::scan)) and a stable scatter — each tile sorts chunks of 256 keys by digit
//! in shared memory (1-bit splits with the workgroup scan) and writes each key to its digit's
//! global offset. The keys go back and forth between the user's buffer and the
//! [`SortScratch`]; after 4 passes the result is in the original buffer.
//!
//! Performance (M4 Pro): ≈ 1 Gkey/s at 16M (`docs/perf/prism_std.md`). TODO: the scatter's 1-bit
//! splits are the bottleneck; a per-subgroup multisplit (ballot, Onesweep style) should yield
//! 3–5×.

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuAssets, GpuBuffer, GpuType};

use crate::kernels::{StdSortCount, StdSortScatter};
use crate::{
    SLOT_SORT_HIST, SLOT_SORT_KEYS, TILE, args_buf, args_offset, as_u32, dummy_bufs, info_buf,
    record_scan, record_setup, register_core, use_subgroups,
};

/// Temporaries of [`RadixSort`] for up to `capacity` keys: a copy of the keys (and of the
/// values) and two histograms of `256 × ceil(capacity / 4096)` counters. Create once and reuse
/// (≈ `4 × capacity` bytes per key/value buffer, plus `≈ capacity / 8` bytes of histogram).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_gpu::GpuAssets;
/// fn setup(mut assets: GpuAssets, mut commands: Commands) {
///     let scratch = prism_std::sort::SortScratch::new(&mut assets, 1 << 20, true);
///     # let _ = scratch;
/// }
/// ```
#[derive(Clone, Debug)]
pub struct SortScratch {
    keys: GpuBuffer<u32>,
    values: Option<GpuBuffer<u32>>,
    hist: GpuBuffer<u32>,
    hist_scan: GpuBuffer<u32>,
    capacity: u64,
}

impl SortScratch {
    /// Temporaries for up to `capacity` keys (`with_values`: also for the values).
    pub fn new(assets: &mut GpuAssets, capacity: u64, with_values: bool) -> Self {
        let capacity = capacity.max(1);
        let hist_len = 256 * capacity.div_ceil(u64::from(TILE));
        Self {
            keys: assets.buffer_uninit::<u32>(capacity),
            values: with_values.then(|| assets.buffer_uninit::<u32>(capacity)),
            hist: assets.buffer_uninit::<u32>(hist_len),
            hist_scan: assets.buffer_uninit::<u32>(hist_len),
            capacity,
        }
    }

    /// Maximum number of keys.
    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Has room for values.
    pub fn has_values(&self) -> bool {
        self.values.is_some()
    }
}

/// Sorts `keys` (ascending, stable) in place; with [`Self::values`], the values come along.
///
/// `keys` (and `values`) must fit in the [`SortScratch`] (the length is that of the `keys`
/// buffer).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # use prism_std::sort::SortScratch;
/// # #[derive(Resource)] struct Bufs { keys: GpuBuffer<u32>, ids: GpuBuffer<u32>, scratch: SortScratch }
/// fn sort(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::sort::RadixSort::new(&b.keys, &b.scratch).values(&b.ids));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct RadixSort {
    keys: GpuBuffer<u32>,
    values: Option<GpuBuffer<u32>>,
    scratch: SortScratch,
    subgroups: Option<bool>,
    /// Sort only the first `count[index]` keys (`(buffer, index)`).
    count: Option<(GpuBuffer<u32>, u32)>,
}

impl RadixSort {
    /// Sorts `keys` using the temporaries in `scratch`.
    pub fn new(keys: &GpuBuffer<u32>, scratch: &SortScratch) -> Self {
        Self {
            keys: keys.clone(),
            values: None,
            scratch: scratch.clone(),
            subgroups: None,
            count: None,
        }
    }

    /// Sorts only the first `count[index]` keys, where `count` is a buffer the GPU fills in (an
    /// earlier dispatch of the same frame): the dispatches are sized from it, so the cost follows
    /// the number of live keys, not the length of the `keys` buffer. The keys after the count are
    /// not touched, and a count of 0 sorts nothing that matters (it is read as 1 to keep the
    /// dispatch arguments valid). The count must not exceed the length of `keys`.
    pub fn count(mut self, count: &GpuBuffer<u32>, index: u32) -> Self {
        self.count = Some((count.clone(), index));
        self
    }

    /// Values (any 4-byte `GpuType`: `u32`, `f32`, `i32`, ..) reordered along with the keys.
    ///
    /// # Panics
    ///
    /// If `T` is not 4 bytes or if the `SortScratch` was created without values.
    pub fn values<T: GpuType>(mut self, values: &GpuBuffer<T>) -> Self {
        assert_eq!(T::SIZE, 4, "RadixSort::values: the value must be 4 bytes");
        assert!(
            self.scratch.has_values(),
            "RadixSort::values: create the SortScratch with with_values = true"
        );
        self.values = Some(as_u32(values));
        self
    }

    /// Forces (or forbids) the subgroups path.
    pub fn subgroups(mut self, on: bool) -> Self {
        self.subgroups = Some(on);
        self
    }
}

impl GpuAlgorithm for RadixSort {
    fn record(self, gpu: &mut GpuCommands) {
        let label = "prism_std::sort";
        let sg = use_subgroups(self.subgroups);
        let s = &self.scratch;
        match &self.count {
            Some((count, index)) => {
                record_setup(gpu, label, count, TILE, SLOT_SORT_KEYS, 2, *index);
            }
            None => record_setup(gpu, label, &self.keys, TILE, SLOT_SORT_KEYS, 0, 0),
        }
        record_setup(
            gpu,
            label,
            &self.keys,
            1024,
            SLOT_SORT_HIST,
            1,
            SLOT_SORT_KEYS,
        );
        let (dummy_a, dummy_b) = dummy_bufs();
        let has_values = self.values.is_some();
        let keys = [self.keys.clone(), s.keys.clone()];
        let vals = match (&self.values, &s.values) {
            (Some(v), Some(t)) => [v.clone(), t.clone()],
            _ => [dummy_a, dummy_b],
        };
        let args = args_buf();
        for pass in 0..4u32 {
            let (i, o) = ((pass % 2) as usize, ((pass + 1) % 2) as usize);
            let shift = pass * 8;
            gpu.dispatch(StdSortCount {
                keys: keys[i].clone(),
                hist: s.hist.clone(),
                info: info_buf(),
                p: UVec4::new(shift, SLOT_SORT_KEYS, 0, 0),
            })
            .indirect(&args, args_offset(SLOT_SORT_KEYS, 0))
            .label(format!("{label}/count"));
            record_scan(gpu, label, &s.hist, &s.hist_scan, SLOT_SORT_HIST, false, sg);
            gpu.dispatch(StdSortScatter {
                keys_in: keys[i].clone(),
                vals_in: vals[i].clone(),
                keys_out: keys[o].clone(),
                vals_out: vals[o].clone(),
                offsets: s.hist_scan.clone(),
                info: info_buf(),
                p: UVec4::new(shift, SLOT_SORT_KEYS, 0, 0),
                values: has_values,
                subgroups: sg,
            })
            .indirect(&args, args_offset(SLOT_SORT_KEYS, 0))
            .label(format!("{label}/scatter"));
        }
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}
