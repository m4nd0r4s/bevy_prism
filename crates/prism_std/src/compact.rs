//! Stream compaction: [`Compact`] copies, in order, the elements of `src` whose flag is
//! non-zero to the start of `dst` and writes how many there were to `count[0]`.
//!
//! Uses the block scan (the sums of each block's flags, then their scan) and a last pass that
//! redoes the scan of the flags within the block and copies: there is no temporary buffer the
//! size of the input. Combine with [`ArgsFromCount`](crate::indirect::ArgsFromCount) to
//! dispatch a kernel over only the remaining elements.

use std::marker::PhantomData;

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuBuffer, GpuType};

use crate::kernels::StdCompactScatter;
use crate::{
    BLOCK, SLOT_MAIN, args_buf, args_offset, as_u32, info_buf, record_scan_upsweep, record_setup,
    register_core, sums_buf, use_subgroups,
};

/// Compaction of `src` by `flags` (`flags[i] != 0` keeps `src[i]`).
///
/// - `T` is any `GpuType` whose size is a multiple of 4 bytes (`u32`, `f32`, `Vec4`, structs);
///   the elements are copied as 32-bit words.
/// - `n` is the length of `flags`; `src` needs at least `n` elements and `dst` at least as many
///   as there are set flags.
/// - `count[0]` receives the number of kept elements (the buffer may be an
///   `indirect_counter`; the rest of it is not touched).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)]
/// # struct Bufs { all: GpuBuffer<Vec4>, visible: GpuBuffer<u32>, out: GpuBuffer<Vec4>, count: GpuBuffer<u32> }
/// fn cull(mut gpu: GpuCommands, b: Res<Bufs>) {
///     gpu.run(prism_std::compact::Compact::new(&b.all, &b.visible, &b.out, &b.count));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Compact<T: GpuType> {
    src: GpuBuffer<u32>,
    flags: GpuBuffer<u32>,
    dst: GpuBuffer<u32>,
    count: GpuBuffer<u32>,
    subgroups: Option<bool>,
    _t: PhantomData<T>,
}

impl<T: GpuType> Compact<T> {
    /// Compacts `src` by `flags` into `dst`; the count goes to `count[0]`.
    ///
    /// # Panics
    ///
    /// If the size of `T` is not a multiple of 4 bytes.
    pub fn new(
        src: &GpuBuffer<T>,
        flags: &GpuBuffer<u32>,
        dst: &GpuBuffer<T>,
        count: &GpuBuffer<u32>,
    ) -> Self {
        assert!(
            T::SIZE % 4 == 0 && T::SIZE > 0,
            "Compact: the element size ({} bytes) must be a multiple of 4",
            T::SIZE
        );
        Self {
            src: as_u32(src),
            flags: flags.clone(),
            dst: as_u32(dst),
            count: count.clone(),
            subgroups: None,
            _t: PhantomData,
        }
    }

    /// Forces (or forbids) the subgroups path.
    pub fn subgroups(mut self, on: bool) -> Self {
        self.subgroups = Some(on);
        self
    }
}

impl<T: GpuType> GpuAlgorithm for Compact<T> {
    fn record(self, gpu: &mut GpuCommands) {
        let label = "prism_std::compact";
        let sg = use_subgroups(self.subgroups);
        record_setup(gpu, label, &self.flags, BLOCK, SLOT_MAIN, 0, 0);
        // The upsweep's `dst` is not written (only the level-0 scan would write it).
        record_scan_upsweep(gpu, label, &self.flags, &self.dst, SLOT_MAIN, true, sg);
        gpu.dispatch(StdCompactScatter {
            flags: self.flags,
            src: self.src,
            dst: self.dst,
            count: self.count,
            sums: sums_buf(),
            info: info_buf(),
            p: UVec4::new((T::SIZE / 4) as u32, SLOT_MAIN, 0, 0),
            subgroups: sg,
        })
        .indirect(&args_buf(), args_offset(SLOT_MAIN, 0))
        .label(format!("{label}/scatter"));
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}
