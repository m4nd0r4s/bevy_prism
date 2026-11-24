//! Componentes de execução de um job de compute (decisão D2): [`Dispatch`], [`RunEvery`],
//! [`RunOnChange`], [`RunManual`], [`RunOnce`], [`Paused`], [`GpuStage`] (definido no `prism_graph`), [`PipelinePolicy`],
//! [`JobOrder`] e [`JobStatus`].

use std::sync::atomic::{AtomicU64, Ordering};

use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};

/// Quantas invocações (threads) ou workgroups um job despacha.
///
/// O número de workgroups é `ceil(threads / @workgroup_size)` por eixo, com o
/// `@workgroup_size` lido da reflection do shader (incluindo constantes `override`).
///
/// Vai na mesma entidade do kernel, junto com [`RunEvery`]/[`RunOnce`] e, opcionalmente,
/// [`GpuStage`], [`JobOrder`], [`Paused`] e [`PipelinePolicy`]:
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/blur.wesl")]
/// struct Blur {
///     #[texture] src: GpuTexture,
///     #[storage_texture(write, format = "rgba8unorm")] dst: GpuTexture,
///     #[storage(read_write)] histogram: GpuBuffer<u32>,
/// }
///
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let src = gpu.storage_texture_2d((512, 512), TextureFormat::Rgba8Unorm);
///     let dst = gpu.storage_texture_2d((512, 512), TextureFormat::Rgba8Unorm);
///     let histogram = gpu.buffer(vec![0u32; 256]);
///     let blur = Blur { src, dst: dst.clone(), histogram: histogram.clone() };
///     // Uma thread por pixel de `dst`, todo frame, depois do main pass de cada câmera.
///     commands.spawn((blur.clone(), Dispatch::per_pixel(&dst), RunEvery::Frame, GpuStage::AfterMainPass));
///     // Uma thread por elemento, uma única vez (depois vira `Paused`).
///     commands.spawn((blur, Dispatch::per_element(&histogram), RunOnce));
///     # let _ = Dispatch::threads(64);
///     # let _ = Dispatch::workgroups(UVec3::new(8, 8, 1));
/// }
/// ```
#[derive(Component, Clone, Debug, PartialEq)]
pub enum Dispatch {
    /// Número fixo de threads por eixo.
    Threads(UVec3),
    /// Número fixo de workgroups por eixo (ignora o `@workgroup_size`).
    Workgroups(UVec3),
    /// Uma thread por elemento do buffer; acompanha o tamanho **atual** do buffer na GPU
    /// (depois de um `resize`, o dispatch muda sozinho).
    PerElement {
        /// O buffer.
        buffer: Handle<ShaderBuffer>,
        /// Bytes por elemento (`T::SIZE`).
        elem_size: u64,
    },
    /// Uma thread por pixel (texel) da imagem; acompanha o tamanho atual da imagem.
    PerPixel(Handle<Image>),
    /// Número de **workgroups** lido pela GPU de `buffer` no byte `offset`
    /// (`dispatch_workgroups_indirect`; três `u32`: x, y, z, como em [`DispatchIndirectArgs`]).
    ///
    /// O buffer precisa de `BufferUsages::INDIRECT` (use
    /// [`IndirectAssetsExt`](crate::IndirectAssetsExt)) e conta como **leitura** no grafo: um
    /// kernel que escreve os argumentos roda antes, no mesmo frame.
    ///
    /// [`DispatchIndirectArgs`]: crate::DispatchIndirectArgs
    Indirect {
        /// Buffer com os argumentos.
        buffer: Handle<ShaderBuffer>,
        /// Offset em bytes (múltiplo de 4).
        offset: u64,
    },
}

impl Dispatch {
    /// `n` threads em X.
    pub fn threads(n: u32) -> Self {
        Self::Threads(UVec3::new(n, 1, 1))
    }

    /// Threads em 3D.
    pub fn threads_3d(v: UVec3) -> Self {
        Self::Threads(v)
    }

    /// Workgroups fixos.
    pub fn workgroups(v: UVec3) -> Self {
        Self::Workgroups(v)
    }

    /// Uma thread por elemento de `buffer`.
    pub fn per_element<T: GpuType>(buffer: &GpuBuffer<T>) -> Self {
        Self::PerElement {
            buffer: buffer.handle().clone(),
            elem_size: T::SIZE,
        }
    }

    /// Uma thread por pixel de `image` (aceita `&Handle<Image>` ou `&GpuTexture`).
    pub fn per_pixel(image: impl AsImageHandle) -> Self {
        Self::PerPixel(image.image_handle())
    }

    /// Workgroups lidos pela GPU de `args` no byte `offset` (ver [`Dispatch::Indirect`]).
    pub fn indirect<T: GpuType>(args: &GpuBuffer<T>, offset: u64) -> Self {
        Self::Indirect {
            buffer: args.handle().clone(),
            offset,
        }
    }
}

/// Ajusta `workgroups` ao limite por dimensão (`max_compute_workgroups_per_dimension`, 65535
/// por padrão). Aplicado a `Dispatch::threads*`, `per_element` e `per_pixel`;
/// `Dispatch::workgroups` é passado como está.
///
/// Um dispatch **1D** (`y == z == 1`) maior que o limite é dobrado em Y:
/// `y = ceil(x / max)`, `x = ceil(x / y)`. O shader tem de linearizar o índice com
/// `@builtin(num_workgroups)`, por exemplo com `bevy_prism::dispatch::linear_index` (módulo
/// registrado pelo `PrismComputePlugin`), e testar o limite (`if i < n`), porque podem sobrar
/// threads. Um dispatch 2D/3D acima do limite é erro.
///
/// ```
/// use bevy::math::UVec3;
/// use prism_compute::fold_workgroups;
/// assert_eq!(fold_workgroups(UVec3::new(70_000, 1, 1), 65_535), Ok(UVec3::new(35_000, 2, 1)));
/// assert_eq!(fold_workgroups(UVec3::new(100, 1, 1), 65_535), Ok(UVec3::new(100, 1, 1)));
/// assert!(fold_workgroups(UVec3::new(70_000, 2, 1), 65_535).is_err());
/// ```
pub fn fold_workgroups(workgroups: UVec3, max: u32) -> Result<UVec3, String> {
    let max = max.max(1);
    if workgroups.max_element() <= max {
        return Ok(workgroups);
    }
    if workgroups.y == 1 && workgroups.z == 1 {
        let y = workgroups.x.div_ceil(max);
        if y <= max {
            return Ok(UVec3::new(workgroups.x.div_ceil(y), y, 1));
        }
    }
    Err(format!(
        "dispatch de {workgroups} workgroups excede o limite de {max} por dimensão \
         (max_compute_workgroups_per_dimension); só dispatches 1D são dobrados em Y"
    ))
}

/// Algo que dá um `Handle<Image>` (para [`Dispatch::per_pixel`]).
pub trait AsImageHandle {
    /// O handle.
    fn image_handle(&self) -> Handle<Image>;
}

impl AsImageHandle for &Handle<Image> {
    fn image_handle(&self) -> Handle<Image> {
        (*self).clone()
    }
}

impl AsImageHandle for &GpuTexture {
    fn image_handle(&self) -> Handle<Image> {
        self.0.clone()
    }
}

/// Número de workgroups para `threads` com `workgroup_size` (`ceil` por eixo).
///
/// ```
/// use bevy::math::UVec3;
/// use prism_compute::workgroup_count;
/// assert_eq!(workgroup_count(UVec3::new(100, 1, 1), [64, 1, 1]), UVec3::new(2, 1, 1));
/// assert_eq!(workgroup_count(UVec3::new(0, 1, 1), [64, 1, 1]), UVec3::new(0, 1, 1));
/// ```
pub fn workgroup_count(threads: UVec3, workgroup_size: [u32; 3]) -> UVec3 {
    let d = |t: u32, w: u32| t.div_ceil(w.max(1));
    UVec3::new(
        d(threads.x, workgroup_size[0]),
        d(threads.y, workgroup_size[1]),
        d(threads.z, workgroup_size[2]),
    )
}

/// Com que frequência o job roda (bead E2_RUN). Na falta de `RunEvery` e dos outros modos, o job
/// roda todo frame.
///
/// | Componente | Execuções por frame |
/// |---|---|
/// | `RunEvery::Frame` (padrão) | 1 |
/// | `RunEvery::FixedHz(f)` | `f` vezes por segundo do `Time` virtual (0..n por frame, até 16) |
/// | `RunEvery::Fixed` | uma por execução do `FixedMain` neste frame (0..n) |
/// | [`RunOnce`] | 1, uma única vez (depois vira [`Paused`]) |
/// | [`RunOnChange`] | 1 quando o componente do job ou um recurso ligado mudou |
/// | [`RunManual`] | uma por `GpuCommands::trigger(entidade)` |
///
/// Prioridade se houver mais de um: `RunOnce` > `RunManual` > `RunOnChange` > `RunEvery`. As
/// várias execuções de um frame são dispatches seguidos do mesmo nó (com auto-swap dos
/// `ping_pong` entre eles). Com o pipeline ainda compilando, as execuções por tempo
/// (`Frame`/`FixedHz`/`Fixed`) daquele frame são perdidas; as de `RunOnChange`/`RunManual`
/// esperam o pipeline.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub enum RunEvery {
    /// Todo frame.
    #[default]
    Frame,
    /// `f` vezes por segundo (tempo virtual do Bevy): acumula o `delta` e roda `floor(acc * f)`
    /// vezes no frame (no máximo 16; o excesso é descartado).
    FixedHz(f32),
    /// Acompanha o `FixedUpdate`: roda tantas vezes quanto o `FixedMain` rodou neste frame
    /// (0, 1 ou mais).
    Fixed,
}

/// Roda o job uma vez quando ele é criado e de novo sempre que **mudar**: o componente do job
/// (kernel, `ComputeJob` ou `ComputeSequence`, por `Changed`) ou um recurso ligado
/// (`AssetEvent::Modified` do `ShaderBuffer`/`Image`, ex.: `GpuAssets::write_range`). Escritas
/// feitas pela própria GPU não contam. Várias mudanças antes de o job rodar viram uma execução.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunOnChange;

/// Só roda quando disparado com `GpuCommands::trigger(entidade)`: cada disparo é uma execução
/// (vários disparos no mesmo frame viram dispatches seguidos no frame seguinte). O pipeline é
/// preparado antes do primeiro disparo; um disparo feito enquanto ele compila espera.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunManual;

/// Roda o job **uma vez**, assim que o pipeline estiver pronto e os recursos existirem.
///
/// Depois da execução, o Prism remove o `RunOnce` e insere [`Paused`] no main world. Para rodar
/// de novo: `commands.entity(e).remove::<Paused>().insert(RunOnce)`. Mesmo com o atraso do
/// pipelined rendering, o render world garante que o job não roda duas vezes. Num estágio por
/// view, a execução única roda em todas as câmeras daquele frame.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunOnce;

/// Marcador: o job não roda enquanto existir.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Paused;

pub use prism_graph::GpuStage;

/// O que fazer enquanto o pipeline do job ainda compila.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PipelinePolicy {
    /// Não despacha até o pipeline ficar pronto (padrão; não bloqueia o frame).
    #[default]
    SkipUntilReady,
    /// No primeiro uso, **bloqueia o frame de render** até o pipeline compilar (se o shader já
    /// está carregado e validado). Útil para jobs `RunOnce` de inicialização que outros jobs do
    /// mesmo frame consomem. (`Fallback(kernel)`: Fase 2.)
    BlockOnFirstUse,
}

/// Ordem explícita: menor roda antes. É uma **preferência** do grafo da GPU: decide a direção
/// das dependências de dados entre jobs que tocam o mesmo recurso e desempata jobs
/// independentes do mesmo estágio. Empates (e jobs sem `JobOrder`, que valem `0`) seguem a ordem
/// de spawn. Para restrições duras, use [`GpuOrder`](prism_graph::GpuOrder).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobOrder(pub i32);

/// Estado do job, sincronizado do render world para o main world.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub enum JobStatus {
    /// Shader carregando, pipeline compilando ou recursos ainda não enviados.
    #[default]
    Pending,
    /// Pipeline pronto; o job roda.
    Ready,
    /// Erro (shader, validação Rust↔shader ou pipeline). O job não roda; a mensagem completa saiu
    /// como `ShaderError`.
    Error(String),
}

impl JobStatus {
    /// `true` se for `Ready`.
    pub fn is_ready(&self) -> bool {
        matches!(self, JobStatus::Ready)
    }

    /// `true` se for `Error`.
    pub fn is_error(&self) -> bool {
        matches!(self, JobStatus::Error(_))
    }
}

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

/// Número de submissão (ordem de spawn) do job; componente obrigatório dos kernels.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobSeq(pub u64);

impl Default for JobSeq {
    fn default() -> Self {
        Self(NEXT_SEQ.fetch_add(1, Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workgroups() {
        assert_eq!(
            workgroup_count(UVec3::new(64, 1, 1), [64, 1, 1]),
            UVec3::new(1, 1, 1)
        );
        assert_eq!(
            workgroup_count(UVec3::new(65, 1, 1), [64, 1, 1]),
            UVec3::new(2, 1, 1)
        );
        assert_eq!(
            workgroup_count(UVec3::new(100, 30, 1), [8, 8, 1]),
            UVec3::new(13, 4, 1)
        );
        assert_eq!(
            workgroup_count(UVec3::new(10, 10, 10), [4, 4, 4]),
            UVec3::new(3, 3, 3)
        );
        // workgroup_size 0 (não resolvido) não divide por zero.
        assert_eq!(
            workgroup_count(UVec3::new(10, 1, 1), [0, 1, 1]),
            UVec3::new(10, 1, 1)
        );
    }

    #[test]
    fn seq_is_monotonic() {
        let a = JobSeq::default();
        let b = JobSeq::default();
        assert!(b > a);
    }

    #[test]
    fn stages() {
        assert!(!GpuStage::FrameStart.is_per_view());
        assert!(GpuStage::AfterPrepass.is_per_view());
        assert!(!GpuStage::FrameEnd.is_per_view());
        assert_eq!(GpuStage::ALL.map(GpuStage::index), [0, 1, 2, 3, 4, 5]);
    }
}
