//! Radix sort LSD estável de chaves `u32`, opcionalmente com valores: [`RadixSort`].
//!
//! Quatro passes de 8 bits. Em cada passe: histograma do dígito por tile de 4096 chaves
//! (`hist[dígito * tiles + tile]`), scan exclusivo desse histograma (o mesmo scan do
//! [`scan`](crate::scan)) e um espalhamento estável — cada tile ordena pedaços de 256 chaves
//! pelo dígito na memória compartilhada (splits de 1 bit com o scan de workgroup) e grava cada
//! chave no deslocamento global do seu dígito. As chaves vão e voltam entre o buffer do usuário
//! e o [`SortScratch`]; depois de 4 passes o resultado está no buffer original.
//!
//! Desempenho (M4 Pro): ≈ 1 Gchave/s em 16M (`docs/perf/prism_std.md`). TODO: os splits de 1 bit
//! do espalhamento são o gargalo; um multisplit por subgroup (ballot, estilo Onesweep) deve
//! render 3–5×.

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuAssets, GpuBuffer, GpuType};

use crate::kernels::{StdSortCount, StdSortScatter};
use crate::{
    SLOT_SORT_HIST, SLOT_SORT_KEYS, TILE, args_buf, args_offset, as_u32, dummy_bufs, info_buf,
    record_scan, record_setup, register_core, use_subgroups,
};

/// Temporários do [`RadixSort`] para até `capacity` chaves: cópia das chaves (e dos valores) e
/// dois histogramas de `256 × ceil(capacity / 4096)` contadores. Crie uma vez e reaproveite
/// (≈ `4 × capacity` bytes por buffer de chaves/valores, mais `≈ capacity / 8` bytes de
/// histograma).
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
    /// Temporários para até `capacity` chaves (`with_values`: também para os valores).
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

    /// Número máximo de chaves.
    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Tem espaço para valores.
    pub fn has_values(&self) -> bool {
        self.values.is_some()
    }
}

/// Ordena `keys` (crescente, estável) no lugar; com [`Self::values`], leva junto os valores.
///
/// `keys` (e `values`) têm de caber no [`SortScratch`] (o comprimento é o do buffer `keys`).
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
}

impl RadixSort {
    /// Ordena `keys` usando os temporários de `scratch`.
    pub fn new(keys: &GpuBuffer<u32>, scratch: &SortScratch) -> Self {
        Self {
            keys: keys.clone(),
            values: None,
            scratch: scratch.clone(),
            subgroups: None,
        }
    }

    /// Valores (qualquer `GpuType` de 4 bytes: `u32`, `f32`, `i32`, ..) reordenados junto com
    /// as chaves.
    ///
    /// # Panics
    ///
    /// Se `T` não tiver 4 bytes ou se o `SortScratch` foi criado sem valores.
    pub fn values<T: GpuType>(mut self, values: &GpuBuffer<T>) -> Self {
        assert_eq!(T::SIZE, 4, "RadixSort::values: o valor tem de ter 4 bytes");
        assert!(
            self.scratch.has_values(),
            "RadixSort::values: crie o SortScratch com with_values = true"
        );
        self.values = Some(as_u32(values));
        self
    }

    /// Força (ou proíbe) o caminho com subgroups.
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
        record_setup(gpu, label, &self.keys, TILE, SLOT_SORT_KEYS, 0, 0);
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
