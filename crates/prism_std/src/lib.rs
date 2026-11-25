//! Algoritmos de GPU prontos (proposta §11): scan, reduce, radix sort, compactação, argumentos
//! indiretos, histograma e operações de imagem (blur gaussiano, mips, jump flooding).
//!
//! Cada algoritmo é um [`GpuAlgorithm`]: grave-o com [`GpuCommands::run`] de qualquer sistema.
//! Os shaders (WESL) vêm embutidos na crate (`embedded://prism_std/..`), sem depender da pasta
//! `assets` do usuário.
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
//! # Como funciona
//!
//! - **Tamanhos na GPU.** Os algoritmos 1D não precisam saber `n` na CPU: um primeiro dispatch
//!   de 1 thread lê `arrayLength` do buffer de entrada e escreve os argumentos indiretos dos
//!   passes seguintes ([`Dispatch::indirect`]). Cada algoritmo opera sobre o buffer **inteiro**.
//! - **Arena interna.** Somas de blocos, argumentos indiretos e parâmetros ficam em buffers
//!   pequenos e fixos (≈ 2 MB no total) com handles constantes, criados pelo plugin. Os
//!   algoritmos gravados no mesmo frame usam a arena em sequência: a ordem de gravação é uma
//!   restrição dura entre comandos, e o grafo da GPU ordena pelos acessos.
//! - **Temporários O(n)** não são alocados por trás: o radix sort recebe um [`sort::SortScratch`]
//!   e o jump flooding um [`image::JfaScratch`], criados uma vez com o [`GpuAssets`]. O blur
//!   gaussiano trabalha sobre uma [`DoubleTexture`] (as duas texturas servem de ida e volta) e
//!   os mips sobre uma [`image::MipChain`].
//! - **Subgroups.** Com `GpuCapabilities::subgroups`, o scan e a redução de workgroup usam
//!   `subgroupInclusiveAdd`/`subgroupShuffleXor` (shader def `SUBGROUPS`, `@if(SUBGROUPS)`); sem
//!   eles, memória compartilhada. Cada algoritmo aceita `.subgroups(bool)` para forçar um dos
//!   caminhos.
//! - **Atômico.** Um algoritmo roda inteiro no mesmo frame ou é adiado (shader ainda
//!   carregando); ver [`GpuCommands::run`].
//! - **Limites.** Até [`MAX_ELEMENTS`] (2²⁸) elementos por chamada nos algoritmos 1D.
//!
//! Os passes aparecem no grafo e nos timings (`PrismTimings`) como `prism_std::<algoritmo>/<passe>`.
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

/// Maior número de elementos aceito pelos algoritmos 1D (limitado pela arena de somas).
pub const MAX_ELEMENTS: u32 = 1 << 28;

/// Plugin do `prism_std`: registra o módulo WESL `prism_std::common`, os kernels de todos os
/// algoritmos e a arena interna. Adicione depois do `PrismComputePlugin` (ou `PrismPlugins`).
///
/// Equivale a `add_gpu_algorithm::<A>()` para todos os algoritmos da crate.
pub struct PrismStdPlugin;

impl Plugin for PrismStdPlugin {
    fn build(&self, app: &mut App) {
        register_core(app);
    }
}

/// Registro idempotente do que todos os algoritmos usam (chamado pelo `register` de cada um).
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
    // Só quando as capacidades mudam (prism-3xc.9: nada por frame sem trabalho).
    app.add_systems(
        First,
        track_subgroups.run_if(resource_exists_and_changed::<GpuCapabilities>),
    );
}

/// Marcador: o núcleo do `prism_std` já foi registrado neste `App`.
#[derive(Resource)]
struct StdRegistered;

// ---------------------------------------------------------------------------
// Subgroups
// ---------------------------------------------------------------------------

/// `GpuCapabilities::subgroups` do device atual (copiado por `track_subgroups`; os algoritmos
/// decidem a variante ao gravar, sem acesso ao `World`).
static SUBGROUPS: AtomicBool = AtomicBool::new(false);

fn track_subgroups(caps: Option<Res<GpuCapabilities>>) {
    if let Some(caps) = caps {
        SUBGROUPS.store(caps.subgroups, Ordering::Relaxed);
    }
}

/// Os algoritmos usam subgroups neste processo? (`GpuCapabilities::subgroups` do último `App`
/// que rodou um frame com o `PrismStdPlugin`.)
pub fn subgroups_enabled() -> bool {
    SUBGROUPS.load(Ordering::Relaxed)
}

/// `Some(forçado)` ou o padrão do device.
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

/// Slots da arena (`info[4s..]`, argumentos indiretos nos bytes `24s` e `24s + 12`).
pub(crate) const SLOT_MAIN: u32 = 0;
pub(crate) const SLOT_SORT_KEYS: u32 = 1;
pub(crate) const SLOT_SORT_HIST: u32 = 2;
pub(crate) const SLOT_HIST: u32 = 3;
const SLOTS: u64 = 8;

/// Elementos por workgroup no nível 0 dos kernels de scan/reduce/compact.
pub(crate) const BLOCK: u32 = 1024;
/// Elementos por tile do radix sort e do histograma.
pub(crate) const TILE: u32 = 4096;
/// Tamanho do buffer de somas (somas de nível 0 até `2^19`, nível 1 depois).
const SUMS_LEN: u64 = (1 << 19) + 4096;

fn create_arena(world: &mut World) {
    let mut state = SystemState::<GpuAssets>::new(world);
    let mut assets = state.get_mut(world).expect("GpuAssets");
    let mut put = |handle: &Handle<ShaderBuffer>, desc: GpuBufferDesc<u32>| {
        let tmp = assets.buffer_desc(desc);
        let sb = assets
            .shader_buffers()
            .remove(tmp.id())
            .expect("buffer recém-criado");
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

/// Byte dos argumentos indiretos do nível `level` (0 ou 1) do slot.
pub(crate) fn args_offset(slot: u32, level: u32) -> u64 {
    u64::from(slot) * 24 + u64::from(level) * 12
}

/// Vê um buffer de elementos de 4 bytes (ou múltiplos) como `u32` (mesmos bytes).
pub(crate) fn as_u32<T: GpuType>(b: &GpuBuffer<T>) -> GpuBuffer<u32> {
    GpuBuffer::from_handle(b.handle().clone())
}

/// Grava o dispatch de setup de um slot: `n = arrayLength(src)` (`mode` 0) ou
/// `256 * tiles(from)` (`mode` 1); `block` elementos por workgroup no nível 0.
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

/// Grava os passes de subida do scan (somas de blocos dos níveis 0 e 1, scan do nível 2 e do
/// nível 1). Depois deles, `sums[bloco]` tem o deslocamento exclusivo de cada bloco do nível 0.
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

/// Scan completo de `src` em `dst` (slot já preparado pelo setup).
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

/// Reexporta os algoritmos (sem conflitar com nomes do Rust `std`).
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
