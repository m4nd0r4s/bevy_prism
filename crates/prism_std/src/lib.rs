//! Ready-made GPU algorithms (proposal §11): scan, reduce, radix sort, compaction, indirect
//! arguments, histogram and image operations (Gaussian blur, mips, jump flooding).
//!
//! Each algorithm is a [`GpuAlgorithm`]: record it with [`GpuCommands::run`] from any system.
//! The shaders (WESL) are embedded in the crate (`embedded://prism_std/..`), with no dependency
//! on the user's `assets` folder.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_compute::prelude::*;
//! use prism_gpu::prelude::*;
//! use prism_std::PrismStdPlugin;
//!
//! #[derive(Resource)]
//! struct Data { counts: GpuBuffer<u32>, offsets: GpuBuffer<u32>, total: GpuBuffer<u32> }
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets) {
//!     let counts = gpu.buffer((0..1_000_000u32).map(|i| i % 7).collect());
//!     let offsets = gpu.buffer_uninit::<u32>(1_000_000);
//!     let total = gpu.buffer(vec![0u32]);
//!     commands.insert_resource(Data { counts, offsets, total });
//! }
//!
//! fn compute(mut gpu: GpuCommands, data: Res<Data>) {
//!     gpu.run(prism_std::scan::ExclusiveSum::new(&data.counts, &data.offsets));
//!     gpu.run(prism_std::reduce::Sum::new(&data.counts, &data.total));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismComputePlugin, PrismStdPlugin))
//!     .add_systems(Startup, setup)
//!     .add_systems(Update, compute.run_if(run_once))
//!     .run();
//! ```
//!
//! # How it works
//!
//! - **Sizes on the GPU.** The 1D algorithms don't need to know `n` on the CPU: a first
//!   1-thread dispatch reads `arrayLength` of the input buffer and writes the indirect arguments
//!   of the following passes ([`Dispatch::indirect`]). Each algorithm operates on the **whole**
//!   buffer.
//! - **Internal arena.** Block sums, indirect arguments and parameters live in small, fixed
//!   buffers (≈ 2 MB in total) with constant handles, created by the plugin. Algorithms
//!   recorded in the same frame use the arena in sequence: recording order is a hard
//!   constraint between commands, and the GPU graph orders by access.
//! - **O(n) temporaries** are not allocated behind your back: the radix sort takes a
//!   [`sort::SortScratch`] and jump flooding a [`image::JfaScratch`], created once with
//!   [`GpuAssets`]. The Gaussian blur works on a [`DoubleTexture`] (the two textures are used
//!   back and forth) and the mips on an [`image::MipChain`].
//! - **Subgroups.** With `GpuCapabilities::subgroups`, the workgroup scan and reduction use
//!   `subgroupInclusiveAdd`/`subgroupShuffleXor` (shader def `SUBGROUPS`, `@if(SUBGROUPS)`);
//!   without them, shared memory. Each algorithm accepts `.subgroups(bool)` to force one of the
//!   paths.
//! - **Atomic.** An algorithm runs entirely in the same frame or is deferred (shader still
//!   loading); see [`GpuCommands::run`].
//! - **Limits.** Up to [`MAX_ELEMENTS`] (2²⁸) elements per call in the 1D algorithms.
//!
//! The passes show up in the graph and in the timings (`PrismTimings`) as
//! `prism_std::<algorithm>/<pass>`.
//!
//! [`GpuAlgorithm`]: prism_compute::GpuAlgorithm
//! [`GpuCommands::run`]: prism_compute::GpuCommands::run
//! [`Dispatch::indirect`]: prism_compute::Dispatch::indirect
//! [`GpuAssets`]: prism_gpu::GpuAssets
//! [`DoubleTexture`]: prism_compute::DoubleTexture

#![warn(missing_docs)]

use std::sync::atomic::{AtomicBool, Ordering};

use bevy::asset::uuid_handle;
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer};
use prism_compute::prelude::*;
use prism_gpu::{GpuAssets, GpuBuffer, GpuBufferDesc, GpuCapabilities, GpuType};
use prism_shader::GeneratedModulesAppExt;

pub mod compact;
pub mod histogram;
pub mod image;
pub mod indirect;
pub mod reduce;
pub mod scan;
pub mod sort;

mod kernels;

use kernels::{StdScanBlock, StdScanReduce, StdSetup};

/// Largest number of elements accepted by the 1D algorithms (limited by the sums arena).
pub const MAX_ELEMENTS: u32 = 1 << 28;

/// The `prism_std` plugin: registers the WESL module `prism_std::common`, the kernels of all
/// algorithms and the internal arena. Add it after `PrismComputePlugin` (or `PrismPlugins`).
///
/// Equivalent to `add_gpu_algorithm::<A>()` for every algorithm in the crate.
pub struct PrismStdPlugin;

impl Plugin for PrismStdPlugin {
    fn build(&self, app: &mut App) {
        register_core(app);
    }
}

/// Idempotent registration of what every algorithm uses (called by each one's `register`).
pub(crate) fn register_core(app: &mut App) {
    if app.world().contains_resource::<StdRegistered>() {
        return;
    }
    app.insert_resource(StdRegistered);
    app.register_wesl_module(kernels::COMMON_MODULE, kernels::COMMON_SOURCE);
    kernels::register_all(app);
    if app.world().contains_resource::<Assets<ShaderBuffer>>() {
        create_arena(app.world_mut());
    } else {
        app.add_systems(PreStartup, create_arena);
    }
    // Only when the capabilities change (prism-3xc.9: nothing per frame without work).
    app.add_systems(
        First,
        track_subgroups.run_if(resource_exists_and_changed::<GpuCapabilities>),
    );
}

/// Marker: the `prism_std` core has already been registered in this `App`.
#[derive(Resource)]
struct StdRegistered;

// ---------------------------------------------------------------------------
// Subgroups
// ---------------------------------------------------------------------------

/// `GpuCapabilities::subgroups` of the current device (copied by `track_subgroups`; the
/// algorithms pick the variant at record time, without access to the `World`).
static SUBGROUPS: AtomicBool = AtomicBool::new(false);

fn track_subgroups(caps: Option<Res<GpuCapabilities>>) {
    if let Some(caps) = caps {
        SUBGROUPS.store(caps.subgroups, Ordering::Relaxed);
    }
}

/// Do the algorithms use subgroups in this process? (`GpuCapabilities::subgroups` of the last
/// `App` that ran a frame with `PrismStdPlugin`.)
pub fn subgroups_enabled() -> bool {
    SUBGROUPS.load(Ordering::Relaxed)
}

/// `Some(forced)` or the device default.
pub(crate) fn use_subgroups(forced: Option<bool>) -> bool {
    forced.unwrap_or_else(subgroups_enabled)
}

// ---------------------------------------------------------------------------
// Arena
// ---------------------------------------------------------------------------

const ARGS_HANDLE: Handle<ShaderBuffer> = uuid_handle!("8f3f4b0e-5a51-4a8e-9a0c-3d1b2f6e7a01");
const INFO_HANDLE: Handle<ShaderBuffer> = uuid_handle!("8f3f4b0e-5a51-4a8e-9a0c-3d1b2f6e7a02");
const SUMS_HANDLE: Handle<ShaderBuffer> = uuid_handle!("8f3f4b0e-5a51-4a8e-9a0c-3d1b2f6e7a03");
const DUMMY_A_HANDLE: Handle<ShaderBuffer> = uuid_handle!("8f3f4b0e-5a51-4a8e-9a0c-3d1b2f6e7a04");
const DUMMY_B_HANDLE: Handle<ShaderBuffer> = uuid_handle!("8f3f4b0e-5a51-4a8e-9a0c-3d1b2f6e7a05");

/// Arena slots (`info[4s..]`, indirect arguments at bytes `24s` and `24s + 12`).
pub(crate) const SLOT_MAIN: u32 = 0;
pub(crate) const SLOT_SORT_KEYS: u32 = 1;
pub(crate) const SLOT_SORT_HIST: u32 = 2;
pub(crate) const SLOT_HIST: u32 = 3;
const SLOTS: u64 = 8;

/// Elements per workgroup at level 0 of the scan/reduce/compact kernels.
pub(crate) const BLOCK: u32 = 1024;
/// Elements per tile in the radix sort and the histogram.
pub(crate) const TILE: u32 = 4096;
/// Size of the sums buffer (level-0 sums up to `2^19`, level 1 after that).
const SUMS_LEN: u64 = (1 << 19) + 4096;

fn create_arena(world: &mut World) {
    let mut state = SystemState::<GpuAssets>::new(world);
    let mut assets = state.get_mut(world).expect("GpuAssets");
    let mut put = |handle: &Handle<ShaderBuffer>, desc: GpuBufferDesc<u32>| {
        let tmp = assets.buffer_desc(desc);
        let sb = assets
            .shader_buffers()
            .remove(tmp.id())
            .expect("freshly created buffer");
        let _ = assets.shader_buffers().insert(handle.id(), sb);
    };
    put(
        &ARGS_HANDLE,
        GpuBufferDesc::from_data(vec![0u32; (SLOTS * 6) as usize])
            .add_usage(BufferUsages::INDIRECT)
            .label("prism_std::args"),
    );
    put(
        &INFO_HANDLE,
        GpuBufferDesc::from_data(vec![0u32; (SLOTS * 4) as usize]).label("prism_std::info"),
    );
    put(
        &SUMS_HANDLE,
        GpuBufferDesc::uninit(SUMS_LEN).label("prism_std::sums"),
    );
    put(
        &DUMMY_A_HANDLE,
        GpuBufferDesc::from_data(vec![0u32; 4]).label("prism_std::dummy_a"),
    );
    put(
        &DUMMY_B_HANDLE,
        GpuBufferDesc::from_data(vec![0u32; 4]).label("prism_std::dummy_b"),
    );
    state.apply(world);
}

pub(crate) fn args_buf() -> GpuBuffer<u32> {
    GpuBuffer::from_handle(ARGS_HANDLE)
}

pub(crate) fn info_buf() -> GpuBuffer<u32> {
    GpuBuffer::from_handle(INFO_HANDLE)
}

pub(crate) fn sums_buf() -> GpuBuffer<u32> {
    GpuBuffer::from_handle(SUMS_HANDLE)
}

pub(crate) fn dummy_bufs() -> (GpuBuffer<u32>, GpuBuffer<u32>) {
    (
        GpuBuffer::from_handle(DUMMY_A_HANDLE),
        GpuBuffer::from_handle(DUMMY_B_HANDLE),
    )
}

/// Byte offset of the indirect arguments for level `level` (0 or 1) of the slot.
pub(crate) fn args_offset(slot: u32, level: u32) -> u64 {
    u64::from(slot) * 24 + u64::from(level) * 12
}

/// Views a buffer of 4-byte (or multiple-of-4) elements as `u32` (same bytes).
pub(crate) fn as_u32<T: GpuType>(b: &GpuBuffer<T>) -> GpuBuffer<u32> {
    GpuBuffer::from_handle(b.handle().clone())
}

/// Records a slot's setup dispatch: `n = arrayLength(src)` (`mode` 0) or
/// `256 * tiles(from)` (`mode` 1) or `max(src[from], 1)` (`mode` 2, `src` a counter buffer);
/// `block` elements per workgroup at level 0.
pub(crate) fn record_setup(
    gpu: &mut GpuCommands,
    label: &str,
    src: &GpuBuffer<u32>,
    block: u32,
    slot: u32,
    mode: u32,
    from: u32,
) {
    gpu.dispatch(StdSetup {
        src: src.clone(),
        info: info_buf(),
        args: args_buf(),
        p: UVec4::new(block, slot, mode, from),
    })
    .workgroups(UVec3::ONE)
    .label(format!("{label}/setup"));
}

/// Records the scan's upsweep passes (block sums of levels 0 and 1, scan of level 2 and of
/// level 1). After them, `sums[block]` holds the exclusive offset of each level-0 block.
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_scan_upsweep(
    gpu: &mut GpuCommands,
    label: &str,
    src: &GpuBuffer<u32>,
    dst: &GpuBuffer<u32>,
    slot: u32,
    predicate: bool,
    subgroups: bool,
) {
    let reduce = |level: u32| StdScanReduce {
        src: src.clone(),
        dst: dst.clone(),
        sums: sums_buf(),
        info: info_buf(),
        p: UVec4::new(level, slot, u32::from(predicate), 0),
        subgroups,
    };
    let block = |level: u32| StdScanBlock {
        src: src.clone(),
        dst: dst.clone(),
        sums: sums_buf(),
        info: info_buf(),
        p: UVec4::new(level, slot, 0, 0),
        inclusive: false,
        subgroups,
    };
    let args = args_buf();
    gpu.dispatch(reduce(0))
        .indirect(&args, args_offset(slot, 0))
        .label(format!("{label}/reduce0"));
    gpu.dispatch(reduce(1))
        .indirect(&args, args_offset(slot, 1))
        .label(format!("{label}/reduce1"));
    gpu.dispatch(block(2))
        .workgroups(UVec3::ONE)
        .label(format!("{label}/scan2"));
    gpu.dispatch(block(1))
        .indirect(&args, args_offset(slot, 1))
        .label(format!("{label}/scan1"));
}

/// Full scan of `src` into `dst` (slot already prepared by the setup).
pub(crate) fn record_scan(
    gpu: &mut GpuCommands,
    label: &str,
    src: &GpuBuffer<u32>,
    dst: &GpuBuffer<u32>,
    slot: u32,
    inclusive: bool,
    subgroups: bool,
) {
    record_scan_upsweep(gpu, label, src, dst, slot, false, subgroups);
    gpu.dispatch(StdScanBlock {
        src: src.clone(),
        dst: dst.clone(),
        sums: sums_buf(),
        info: info_buf(),
        p: UVec4::new(0, slot, 0, 0),
        inclusive,
        subgroups,
    })
    .indirect(&args_buf(), args_offset(slot, 0))
    .label(format!("{label}/scan0"));
}

/// Re-exports the algorithms (without clashing with names from Rust's `std`).
pub mod prelude {
    pub use crate::compact::Compact;
    pub use crate::histogram::Histogram;
    pub use crate::image::{
        GaussianBlur, GenerateMips, JfaScratch, JumpFlood, MipChain, StdImageFormat,
    };
    pub use crate::indirect::ArgsFromCount;
    pub use crate::reduce::{Max, Min, MinMax, Sum};
    pub use crate::scan::{ExclusiveSum, InclusiveSum};
    pub use crate::sort::{RadixSort, SortScratch};
    pub use crate::{PrismStdPlugin, subgroups_enabled};
}
