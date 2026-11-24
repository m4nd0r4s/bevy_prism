//! Histograma de `u32` com bins atômicos: [`Histogram`].

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::GpuBuffer;

use crate::kernels::{StdHistClear, StdHistogram};
use crate::{SLOT_HIST, TILE, args_buf, args_offset, info_buf, record_setup, register_core};

/// Conta quantos valores de `data` caem em cada bin: `bins[data[i] >> shift] += 1`. Valores
/// cujo bin passa do tamanho de `bins` são ignorados.
///
/// - Por padrão zera os bins antes; [`Self::accumulate`] soma ao que já estava lá.
/// - Até 4096 bins, cada workgroup conta em memória compartilhada (atômicos locais) e soma no
///   buffer no fim; com mais bins, atômicos globais.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuBuffer;
/// # #[derive(Resource)] struct Bufs { data: GpuBuffer<u32>, bins: GpuBuffer<u32> }
/// fn hist(mut gpu: GpuCommands, b: Res<Bufs>) {
///     // 256 bins com os 8 bits altos de cada valor.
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
    /// Histograma de `data` em `bins` (o número de bins é o tamanho de `bins`).
    pub fn new(data: &GpuBuffer<u32>, bins: &GpuBuffer<u32>) -> Self {
        Self {
            data: data.clone(),
            bins: bins.clone(),
            shift: 0,
            clear: true,
        }
    }

    /// Bin de cada valor = `valor >> shift` (padrão 0).
    pub fn shift(mut self, shift: u32) -> Self {
        self.shift = shift.min(31);
        self
    }

    /// Não zera os bins antes de contar.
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
