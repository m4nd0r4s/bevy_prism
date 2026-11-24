//! Compactação de stream: [`Compact`] copia, na ordem, os elementos de `src` cujo flag é
//! diferente de zero para o início de `dst` e grava quantos foram em `count[0]`.
//!
//! Usa o scan por blocos (as somas dos flags de cada bloco, o scan delas) e um último passe que
//! refaz o scan dos flags dentro do bloco e copia: não há buffer temporário do tamanho da
//! entrada. Combine com [`ArgsFromCount`](crate::indirect::ArgsFromCount) para despachar um
//! kernel só sobre os elementos que sobraram.

use std::marker::PhantomData;

use bevy::prelude::*;
use prism_compute::{GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuBuffer, GpuType};

use crate::kernels::StdCompactScatter;
use crate::{
    BLOCK, SLOT_MAIN, args_buf, args_offset, as_u32, info_buf, record_scan_upsweep, record_setup,
    register_core, sums_buf, use_subgroups,
};

/// Compactação de `src` pelos `flags` (`flags[i] != 0` mantém `src[i]`).
///
/// - `T` é qualquer `GpuType` com tamanho múltiplo de 4 bytes (`u32`, `f32`, `Vec4`, structs);
///   os elementos são copiados como palavras de 32 bits.
/// - `n` é o tamanho de `flags`; `src` precisa de pelo menos `n` elementos e `dst` de pelo menos
///   tantos quantos os flags ligados.
/// - `count[0]` recebe o número de elementos mantidos (o buffer pode ser um
///   `indirect_counter`, e o resto dele não é tocado).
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
    /// Compacta `src` pelos `flags` em `dst`; a contagem vai para `count[0]`.
    ///
    /// # Panics
    ///
    /// Se o tamanho de `T` não for múltiplo de 4 bytes.
    pub fn new(
        src: &GpuBuffer<T>,
        flags: &GpuBuffer<u32>,
        dst: &GpuBuffer<T>,
        count: &GpuBuffer<u32>,
    ) -> Self {
        assert!(
            T::SIZE % 4 == 0 && T::SIZE > 0,
            "Compact: o tamanho do elemento ({} bytes) tem de ser múltiplo de 4",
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

    /// Força (ou proíbe) o caminho com subgroups.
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
        // O `dst` do upsweep não é escrito (só o scan do nível 0 escreveria).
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
