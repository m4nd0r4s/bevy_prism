//! Os kernels internos do `prism_std`. Cada um tem o shader em `src/shaders/<arquivo>.wesl`
//! (um modelo: `{{K}}` vira o módulo de bindings gerado do kernel e `{{ENTRY}}` os entry points
//! com e sem subgroups), registrado no `EmbeddedAssetRegistry` como
//! `embedded://prism_std/k/<kernel>.wesl` pelo [`register_kernel`].

use std::path::{Path, PathBuf};

use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::prelude::*;
use bevy::shader::ShaderRef;
use prism_compute::prelude::*;
use prism_gpu::{GpuBuffer, GpuTexture};

/// Entry points 1D (256 threads) com e sem subgroups; o corpo é `fn body(lid, wg, lane, sgs)`.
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

/// Fonte do módulo `prism_std::common`.
pub(crate) const COMMON_MODULE: &str = "prism_std::common";
pub(crate) const COMMON_SOURCE: &str = include_str!("shaders/common.wesl");

/// Gera o shader de `K` a partir do modelo e registra-o no caminho `embedded://` de
/// `K::shader()`, depois registra o kernel.
pub(crate) fn register_kernel<K: Kernel>(app: &mut App, template: &str) {
    let source = template
        .replace("{{K}}", K::MODULE)
        .replace("{{ENTRY}}", ENTRY_1D);
    let ShaderRef::Path(path) = K::shader() else {
        unreachable!("kernels do prism_std usam caminhos embedded://")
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

/// Calcula `n`, os blocos e os argumentos indiretos de um slot (ver `setup.wesl`).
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

/// Fase "reduce" do scan (`scan_reduce.wesl`).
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

/// Scan por bloco + deslocamento (`scan_block.wesl`).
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

/// Redução (`reduce.wesl`).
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

/// Espalhamento da compactação (`compact_scatter.wesl`).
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

/// Argumentos indiretos a partir de uma contagem (`args_from_count.wesl`).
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

/// Zera os bins (`hist_clear.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_hist_clear.wesl")]
pub(crate) struct StdHistClear {
    #[storage(read_write)]
    pub bins: GpuBuffer<u32>,
}

/// Histograma (`histogram.wesl`).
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

/// Contagem de dígitos do radix sort (`sort_count.wesl`).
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

/// Espalhamento estável do radix sort (`sort_scatter.wesl`).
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

/// Kernels de imagem por formato de storage texture (o formato faz parte do módulo gerado).
macro_rules! image_kernels {
    ($blur:ident, $down:ident, $fmt:literal, $blur_path:literal, $down_path:literal) => {
        /// Um passe do blur gaussiano (`blur.wesl`).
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

        /// Um nível de mip (`downsample.wesl`).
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

/// Jump flooding: sementes → coordenadas (`jfa_init.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_jfa_init.wesl")]
pub(crate) struct StdJfaInit {
    #[texture]
    pub seeds: GpuTexture,
    #[storage(ping_pong)]
    pub coords: DoubleBuffer<u32>,
}

/// Jump flooding: um passo (`jfa_step.wesl`).
#[derive(Kernel, Clone)]
#[kernel(shader = "embedded://prism_std/k/std_jfa_step.wesl")]
pub(crate) struct StdJfaStep {
    #[storage(ping_pong)]
    pub coords: DoubleBuffer<u32>,
    #[uniform]
    pub p: UVec4,
}

/// Jump flooding: coordenadas → distância (`jfa_final.wesl`).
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

/// Registra todos os kernels (idempotente).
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
