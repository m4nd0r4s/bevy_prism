//! The internal kernels of `prism_std`. Each one has its shader in `src/shaders/<file>.wesl`
//! (a template: `{{K}}` becomes the kernel's generated bindings module and `{{ENTRY}}` the entry
//! points with and without subgroups), registered in the `EmbeddedAssetRegistry` as
//! `embedded://prism_std/k/<kernel>.wesl` by [`register_kernel`].

use std::path::{Path, PathBuf};

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use prism_compute::prelude::*;
use prism_gpu::{GpuBuffer, GpuTexture};

/// 1D entry points (256 threads) with and without subgroups; body is `fn body(lid, wg, lane, sgs)`.
const ENTRY_1D: &str = "\
@if(SUBGROUPS)
@compute @workgroup_size(256)
fn main(
    @builtin(local_invocation_index) lid: u32,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(subgroup_invocation_id) lane: u32,
    @builtin(subgroup_size) sgs: u32,
) {
    body(lid, wg_linear(wid, nwg), lane, sgs);
}

@if(!SUBGROUPS)
@compute @workgroup_size(256)
fn main(
    @builtin(local_invocation_index) lid: u32,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
) {
    body(lid, wg_linear(wid, nwg), 0u, 0u);
}
";

/// Source of the `prism_std::common` module.
pub(crate) const COMMON_MODULE: &str = "prism_std::common";
pub(crate) const COMMON_SOURCE: &str = include_str!("shaders/common.wesl");

/// Generates `K`'s shader from the template and registers it at the `embedded://` path of
/// `K::shader()`, then registers the kernel.
pub(crate) fn register_kernel<K: Kernel>(app: &mut App, template: &str) {
    let source = template
        .replace("{{K}}", K::MODULE)
        .replace("{{ENTRY}}", ENTRY_1D);
    let ShaderRef::Path(path) = K::shader() else {
        unreachable!("prism_std kernels use embedded:// paths")
    };
    let rel = path.path().to_path_buf();
    let world = app.world_mut();
    world.init_resource::<EmbeddedAssetRegistry>();
    world.resource::<EmbeddedAssetRegistry>().insert_asset(
        PathBuf::from("prism_std/src/shaders").join(&rel),
        Path::new(&rel),
        source.into_bytes(),
    );
    app.add_kernel::<K>();
}

/// Computes `n`, the blocks and the indirect arguments of a slot (see `setup.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_setup.wesl")]
pub(crate) struct StdSetup {
    #[storage(read)]
    pub src: GpuBuffer<u32>,
    #[storage(read_write)]
    pub info: GpuBuffer<u32>,
    #[storage(read_write)]
    pub args: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
}

/// The scan's "reduce" phase (`scan_reduce.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_scan_reduce.wesl")]
pub(crate) struct StdScanReduce {
    #[storage(read)]
    pub src: GpuBuffer<u32>,
    #[storage(read_write)]
    pub dst: GpuBuffer<u32>,
    #[storage(read_write)]
    pub sums: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
    #[variant]
    pub subgroups: bool,
}

/// Per-block scan + offset (`scan_block.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_scan_block.wesl")]
pub(crate) struct StdScanBlock {
    #[storage(read)]
    pub src: GpuBuffer<u32>,
    #[storage(read_write)]
    pub dst: GpuBuffer<u32>,
    #[storage(read_write)]
    pub sums: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
    #[variant]
    pub inclusive: bool,
    #[variant]
    pub subgroups: bool,
}

/// Reduction (`reduce.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_reduce.wesl")]
pub(crate) struct StdReduce {
    #[storage(read)]
    pub src: GpuBuffer<u32>,
    #[storage(read_write)]
    pub out: GpuBuffer<u32>,
    #[storage(read_write)]
    pub sums: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
    #[variant]
    pub float: bool,
    #[variant]
    pub op: u32,
    #[variant]
    pub subgroups: bool,
}

/// Compaction scatter (`compact_scatter.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_compact_scatter.wesl")]
pub(crate) struct StdCompactScatter {
    #[storage(read)]
    pub flags: GpuBuffer<u32>,
    #[storage(read)]
    pub src: GpuBuffer<u32>,
    #[storage(read_write)]
    pub dst: GpuBuffer<u32>,
    #[storage(read_write)]
    pub count: GpuBuffer<u32>,
    #[storage(read)]
    pub sums: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
    #[variant]
    pub subgroups: bool,
}

/// Indirect arguments from a count (`args_from_count.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_args_from_count.wesl")]
pub(crate) struct StdArgsFromCount {
    #[storage(read)]
    pub count: GpuBuffer<u32>,
    #[storage(read_write)]
    pub args: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
}

/// Clears the bins (`hist_clear.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_hist_clear.wesl")]
pub(crate) struct StdHistClear {
    #[storage(read_write)]
    pub bins: GpuBuffer<u32>,
}

/// Histogram (`histogram.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_histogram.wesl")]
pub(crate) struct StdHistogram {
    #[storage(read)]
    pub data: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    pub bins: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
}

/// Radix sort digit count (`sort_count.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_sort_count.wesl")]
pub(crate) struct StdSortCount {
    #[storage(read)]
    pub keys: GpuBuffer<u32>,
    #[storage(read_write)]
    pub hist: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
}

/// Radix sort stable scatter (`sort_scatter.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_sort_scatter.wesl")]
pub(crate) struct StdSortScatter {
    #[storage(read)]
    pub keys_in: GpuBuffer<u32>,
    #[storage(read)]
    pub vals_in: GpuBuffer<u32>,
    #[storage(read_write)]
    pub keys_out: GpuBuffer<u32>,
    #[storage(read_write)]
    pub vals_out: GpuBuffer<u32>,
    #[storage(read)]
    pub offsets: GpuBuffer<u32>,
    #[storage(read)]
    pub info: GpuBuffer<u32>,
    #[uniform]
    pub p: UVec4,
    #[variant]
    pub values: bool,
    #[variant]
    pub subgroups: bool,
}

/// Image kernels per storage texture format (the format is part of the generated module).
macro_rules! image_kernels {
    ($blur:ident, $down:ident, $fmt:literal, $blur_path:literal, $down_path:literal) => {
        /// One Gaussian blur pass (`blur.wesl`).
        #[derive(Kernel, Clone)]
        #[kernel(shader = $blur_path)]
        pub(crate) struct $blur {
            #[texture]
            pub src: GpuTexture,
            #[storage_texture(write, format = $fmt)]
            pub dst: GpuTexture,
            #[uniform]
            pub p: Vec4,
        }

        /// One mip level (`downsample.wesl`).
        #[derive(Kernel, Clone)]
        #[kernel(shader = $down_path)]
        pub(crate) struct $down {
            #[texture]
            pub src: GpuTexture,
            #[storage_texture(write, format = $fmt)]
            pub dst: GpuTexture,
        }
    };
}

image_kernels!(
    StdBlurRgba8,
    StdDownRgba8,
    "rgba8unorm",
    "embedded://prism_std/k/std_blur_rgba8.wesl",
    "embedded://prism_std/k/std_down_rgba8.wesl"
);
image_kernels!(
    StdBlurRgba16f,
    StdDownRgba16f,
    "rgba16float",
    "embedded://prism_std/k/std_blur_rgba16f.wesl",
    "embedded://prism_std/k/std_down_rgba16f.wesl"
);
image_kernels!(
    StdBlurRgba32f,
    StdDownRgba32f,
    "rgba32float",
    "embedded://prism_std/k/std_blur_rgba32f.wesl",
    "embedded://prism_std/k/std_down_rgba32f.wesl"
);

/// Jump flooding: seeds → coordinates (`jfa_init.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_jfa_init.wesl")]
pub(crate) struct StdJfaInit {
    #[texture]
    pub seeds: GpuTexture,
    #[storage(ping_pong)]
    pub coords: DoubleBuffer<u32>,
}

/// Jump flooding: one step (`jfa_step.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_jfa_step.wesl")]
pub(crate) struct StdJfaStep {
    #[storage(ping_pong)]
    pub coords: DoubleBuffer<u32>,
    #[uniform]
    pub p: UVec4,
}

/// Jump flooding: coordinates → distance (`jfa_final.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_jfa_final.wesl")]
pub(crate) struct StdJfaFinal {
    #[storage(ping_pong)]
    pub coords: DoubleBuffer<u32>,
    #[storage_texture(write, format = "r32float")]
    pub out: GpuTexture,
    #[uniform]
    pub p: Vec4,
}

/// Registers every kernel (idempotent).
pub(crate) fn register_all(app: &mut App) {
    macro_rules! reg {
        ($($k:ty => $f:literal),* $(,)?) => {
            $(register_kernel::<$k>(app, include_str!(concat!("shaders/", $f)));)*
        };
    }
    reg!(
        StdSetup => "setup.wesl",
        StdScanReduce => "scan_reduce.wesl",
        StdScanBlock => "scan_block.wesl",
        StdReduce => "reduce.wesl",
        StdCompactScatter => "compact_scatter.wesl",
        StdArgsFromCount => "args_from_count.wesl",
        StdHistClear => "hist_clear.wesl",
        StdHistogram => "histogram.wesl",
        StdSortCount => "sort_count.wesl",
        StdSortScatter => "sort_scatter.wesl",
        StdBlurRgba8 => "blur.wesl",
        StdBlurRgba16f => "blur.wesl",
        StdBlurRgba32f => "blur.wesl",
        StdDownRgba8 => "downsample.wesl",
        StdDownRgba16f => "downsample.wesl",
        StdDownRgba32f => "downsample.wesl",
        StdJfaInit => "jfa_init.wesl",
        StdJfaStep => "jfa_step.wesl",
        StdJfaFinal => "jfa_final.wesl",
    );
}
