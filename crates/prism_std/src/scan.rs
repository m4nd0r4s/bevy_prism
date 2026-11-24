//! Scan (soma de prefixos) de `u32`: [`ExclusiveSum`] e [`InclusiveSum`].
//!
//! Scan em três níveis de blocos de 1024 elementos (256 threads × 4): somas dos blocos, scan
//! das somas (recursivo, até 2²⁸ elementos) e scan de cada bloco com o seu deslocamento. Seis
//! dispatches, os tamanhos calculados na GPU. O scan de workgroup usa subgroups quando o device
//! tem (`@if(SUBGROUPS)`), senão memória compartilhada.
//!
//! A soma é módulo 2³² (como `u32::wrapping_add`).

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::GpuBuffer;

use crate::{BLOCK, SLOT_MAIN, record_scan, record_setup, register_core, use_subgroups};

/// Scan exclusivo: `output[i] = input[0] + .. + input[i-1]` (`output[0] = 0`).
///
/// `output` precisa de pelo menos `input.len()` elementos e tem de ser outro buffer.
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
    /// Scan exclusivo de `input` em `output`.
    pub fn new(input: &GpuBuffer<u32>, output: &GpuBuffer<u32>) -> Self {
        Self {
            input: input.clone(),
            output: output.clone(),
            subgroups: None,
        }
    }

    /// Força (ou proíbe) o caminho com subgroups (padrão: `GpuCapabilities::subgroups`).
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

/// Scan inclusivo: `output[i] = input[0] + .. + input[i]`.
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
    /// Scan inclusivo de `input` em `output`.
    pub fn new(input: &GpuBuffer<u32>, output: &GpuBuffer<u32>) -> Self {
        Self {
            input: input.clone(),
            output: output.clone(),
            subgroups: None,
        }
    }

    /// Força (ou proíbe) o caminho com subgroups (padrão: `GpuCapabilities::subgroups`).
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
