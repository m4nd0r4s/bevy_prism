//! Componentes de execução de um job de compute (decisão D2): [`Dispatch`], [`RunEvery`],
//! [`RunOnce`], [`Paused`], [`GpuStage`], [`PipelinePolicy`], [`JobOrder`] e [`JobStatus`].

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

/// Com que frequência o job roda. Na falta de `RunEvery` e de [`RunOnce`], o job roda todo
/// frame. (`FixedHz`, `Fixed`, `OnChange` e `Manual`: Fase 2.)
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RunEvery {
    /// Todo frame.
    #[default]
    Frame,
}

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

/// Onde, no frame de render, o job roda (mapeamento da `docs/fase-0.md` §3.2).
///
/// | Estágio | Schedule | Ordenação (arestas fortes) | Execuções |
/// |---|---|---|---|
/// | `FrameStart` | `RenderGraph` | `.before(camera_driver)` | 1×/frame |
/// | `BeforePrepass` | `Core3d`/`Core2d` | `.before(Prepass)` | 1×/câmera |
/// | `AfterPrepass` | `Core3d`/`Core2d` | `.after(Prepass).before(MainPass)` | 1×/câmera |
/// | `AfterMainPass` | `Core3d`/`Core2d` | `.after(MainPass).before(EarlyPostProcess)` | 1×/câmera |
/// | `PostProcess` | `Core3d`/`Core2d` | `.in_set(PostProcess).before(tonemapping)` | 1×/câmera |
/// | `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(Render)` | 1×/frame |
///
/// Na Fase 1, os estágios por câmera ainda não dão bindings da view ao kernel (Fase 2,
/// `Scope::PerView`); só a execução por câmera é garantida.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GpuStage {
    /// Antes de todas as câmeras.
    #[default]
    FrameStart,
    /// Por câmera, antes do prepass.
    BeforePrepass,
    /// Por câmera, entre o prepass e o main pass.
    AfterPrepass,
    /// Por câmera, entre o main pass e o pós-processamento.
    AfterMainPass,
    /// Por câmera, no pós-processamento (antes do tonemapping).
    PostProcess,
    /// Depois de todas as câmeras, antes do submit.
    FrameEnd,
}

impl GpuStage {
    /// Todos os estágios, na ordem do frame.
    pub const ALL: [GpuStage; 6] = [
        GpuStage::FrameStart,
        GpuStage::BeforePrepass,
        GpuStage::AfterPrepass,
        GpuStage::AfterMainPass,
        GpuStage::PostProcess,
        GpuStage::FrameEnd,
    ];

    /// `true` para os estágios que rodam uma vez por câmera.
    pub fn is_per_view(self) -> bool {
        !matches!(self, GpuStage::FrameStart | GpuStage::FrameEnd)
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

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

/// Ordem explícita dentro do estágio: menor roda antes. Empates (e jobs sem `JobOrder`, que
/// valem `0`) seguem a ordem de spawn.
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
