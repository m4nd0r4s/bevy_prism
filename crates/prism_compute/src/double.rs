//! Recursos duplos (ping-pong): [`DoubleBuffer`] e [`DoubleTexture`] (bead E2_DBL).
//!
//! Um recurso duplo são dois recursos de GPU e uma **paridade** partilhada ([`SwapState`]). Um
//! campo `#[storage(ping_pong)] x: DoubleBuffer<T>` de um `#[derive(Kernel)]` gera dois bindings:
//! `x_in` (`var<storage, read>`, o lado da frente) e `x_out` (`var<storage, read_write>`, o lado
//! de trás). Depois de cada execução do job, o Prism **troca** os lados (auto-swap): o que acabou
//! de ser escrito vira a entrada da próxima execução.
//!
//! A paridade vive no **render world**: é lida quando o dispatch é gravado no command buffer e
//! trocada logo depois. Por isso a troca é exata mesmo com pipelined rendering, com vários
//! dispatches do mesmo recurso no frame (`RunEvery::FixedHz`, `GpuCommands`) e entre os passos de
//! uma `ComputeSequence` (`.swap(&x)`). No main world, [`DoubleBuffer::front`] mostra a paridade
//! mais recente conhecida (com o atraso do pipelined rendering, se ligado).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use bevy::asset::AssetId;
use bevy::image::Image;
use bevy::math::{UVec2, UVec3};
use prism_bevy_compat::render::TextureFormat;
use prism_gpu::{GpuAssets, GpuBuffer, GpuTexture, GpuType};
use prism_graph::GpuResource;

use crate::kernel::KernelResource;

#[derive(Debug, Default)]
struct SwapInner {
    /// Paridade no render world (fonte da verdade): `false` → frente = lado 0.
    parity: AtomicBool,
    /// Trocas pedidas no main world ([`SwapState::swap`]).
    requested: AtomicU64,
    /// Trocas do main world já aplicadas pelo render world.
    applied: AtomicU64,
}

/// Paridade partilhada de um recurso duplo (o mesmo `Arc` em todas as cópias e nos dois mundos).
///
/// Igualdade e hash são por identidade (duas cópias do mesmo `DoubleBuffer` são o mesmo estado).
#[derive(Clone, Debug)]
pub struct SwapState(Arc<SwapInner>);

static REGISTRY: Mutex<Vec<Weak<SwapInner>>> = Mutex::new(Vec::new());

impl SwapState {
    /// Estado novo (frente = lado 0), registrado para receber as trocas do main world.
    pub fn new() -> Self {
        let inner = Arc::new(SwapInner::default());
        let mut reg = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        reg.retain(|w| w.strong_count() > 0);
        reg.push(Arc::downgrade(&inner));
        Self(inner)
    }

    /// Lado da frente (o mais recente) visto pelo main world: a paridade do render world mais as
    /// trocas pedidas e ainda não aplicadas. `0` ou `1`.
    pub fn front_index(&self) -> usize {
        let pending = self
            .0
            .requested
            .load(Ordering::Acquire)
            .wrapping_sub(self.0.applied.load(Ordering::Acquire));
        usize::from(self.0.parity.load(Ordering::Acquire) ^ (pending & 1 == 1))
    }

    /// Pede uma troca (main world). Aplicada pelo render world na próxima extração, antes de
    /// qualquer dispatch daquele frame.
    pub fn swap(&self) {
        self.0.requested.fetch_add(1, Ordering::AcqRel);
    }

    /// Paridade atual no render world (usada ao gravar um dispatch).
    pub(crate) fn render_parity(&self) -> bool {
        self.0.parity.load(Ordering::Acquire)
    }

    /// Troca no render world (depois de um dispatch ou num `.swap()` de sequência/comando).
    pub(crate) fn render_flip(&self) {
        self.0.parity.fetch_xor(true, Ordering::AcqRel);
    }

    fn apply_requested(inner: &SwapInner) {
        let r = inner.requested.load(Ordering::Acquire);
        let a = inner.applied.swap(r, Ordering::AcqRel);
        if r.wrapping_sub(a) & 1 == 1 {
            inner.parity.fetch_xor(true, Ordering::AcqRel);
        }
    }
}

impl Default for SwapState {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for SwapState {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SwapState {}

impl std::hash::Hash for SwapState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Arc::as_ptr(&self.0) as usize).hash(state);
    }
}

/// Render world (`ExtractSchedule`): aplica as trocas pedidas no main world desde a extração
/// anterior. Roda com o main world parado, então não há corrida com [`SwapState::swap`].
pub(crate) fn apply_main_world_swaps() {
    let mut reg = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
    reg.retain(|w| match w.upgrade() {
        Some(inner) => {
            SwapState::apply_requested(&inner);
            true
        }
        None => false,
    });
}

/// Lado de um recurso duplo ligado a um binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PingPongSide {
    /// `<nome>_in`: o lado da frente (lido).
    In,
    /// `<nome>_out`: o lado de trás (escrito).
    Out,
}

impl PingPongSide {
    /// Índice (0/1) do recurso deste lado com a paridade `parity`.
    pub fn index(self, parity: bool) -> usize {
        match self {
            PingPongSide::In => usize::from(parity),
            PingPongSide::Out => usize::from(!parity),
        }
    }
}

/// Dois `GpuBuffer<T>` com troca automática (ping-pong).
///
/// Recursos duplos (ping-pong): [`DoubleBuffer`] e [`DoubleTexture`] (bead E2_DBL).
///
/// Um recurso duplo são dois recursos de GPU e uma **paridade** partilhada ([`SwapState`]). Um
/// campo `#[storage(ping_pong)] x: DoubleBuffer<T>` de um `#[derive(Kernel)]` gera dois bindings:
/// `x_in` (`var<storage, read>`, o lado da frente) e `x_out` (`var<storage, read_write>`, o lado
/// de trás). Depois de cada execução do job, o Prism **troca** os lados (auto-swap): o que acabou
/// de ser escrito vira a entrada da próxima execução.
///
/// A paridade vive no **render world**: é lida quando o dispatch é gravado no command buffer e
/// trocada logo depois. Por isso a troca é exata mesmo com pipelined rendering, com vários
/// dispatches do mesmo recurso no frame (`RunEvery::FixedHz`, `GpuCommands`) e entre os passos de
/// uma `ComputeSequence` (`.swap(&x)`). No main world, [`DoubleBuffer::front`] mostra a paridade
/// mais recente conhecida (com o atraso do pipelined rendering, se ligado).
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/step.wesl")]
/// struct Step {
///     // Gera `state_in` (read) e `state_out` (read_write) em `prism_generated::step`.
///     #[storage(ping_pong)] state: DoubleBuffer<f32>,
/// }
///
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let state = gpu.double_buffer(vec![0.0f32; 1024]);
///     commands.spawn((Step { state: state.clone() }, Dispatch::per_element(state.front())));
/// }
/// ```
///
/// Clonar um `DoubleBuffer` dá outra referência ao **mesmo** recurso (mesma paridade). Se dois
/// jobs ligam o mesmo `DoubleBuffer` com `ping_pong`, cada execução de cada um troca os lados.
pub struct DoubleBuffer<T: GpuType> {
    buffers: [GpuBuffer<T>; 2],
    swap: SwapState,
}

impl<T: GpuType> Clone for DoubleBuffer<T> {
    fn clone(&self) -> Self {
        Self {
            buffers: self.buffers.clone(),
            swap: self.swap.clone(),
        }
    }
}

impl<T: GpuType> std::fmt::Debug for DoubleBuffer<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DoubleBuffer")
            .field("buffers", &self.buffers)
            .field("front", &self.swap.front_index())
            .finish()
    }
}

impl<T: GpuType> PartialEq for DoubleBuffer<T> {
    fn eq(&self, other: &Self) -> bool {
        self.buffers == other.buffers && self.swap == other.swap
    }
}

impl<T: GpuType> Eq for DoubleBuffer<T> {}

impl<T: GpuType> std::hash::Hash for DoubleBuffer<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.buffers.hash(state);
        self.swap.hash(state);
    }
}

impl<T: GpuType> DoubleBuffer<T> {
    /// A partir de dois buffers do mesmo tamanho (`a` começa na frente).
    pub fn new(a: GpuBuffer<T>, b: GpuBuffer<T>) -> Self {
        Self {
            buffers: [a, b],
            swap: SwapState::new(),
        }
    }

    /// O buffer da frente: o resultado da última execução (e a entrada da próxima).
    pub fn front(&self) -> &GpuBuffer<T> {
        &self.buffers[self.swap.front_index()]
    }

    /// O buffer de trás (o que a próxima execução escreve).
    pub fn back(&self) -> &GpuBuffer<T> {
        &self.buffers[1 - self.swap.front_index()]
    }

    /// Os dois buffers (lado 0, lado 1).
    pub fn buffers(&self) -> [&GpuBuffer<T>; 2] {
        [&self.buffers[0], &self.buffers[1]]
    }

    /// Troca os lados explicitamente (aplicado antes dos dispatches do próximo frame).
    pub fn swap(&self) {
        self.swap.swap();
    }

    /// A paridade partilhada.
    pub fn swap_state(&self) -> &SwapState {
        &self.swap
    }

    /// Os dois recursos, para declarar acessos no grafo.
    pub fn resources(&self) -> [GpuResource; 2] {
        [
            GpuResource::Buffer(self.buffers[0].id()),
            GpuResource::Buffer(self.buffers[1].id()),
        ]
    }

    /// Recurso de um binding `ping_pong` (usado pelo código gerado).
    #[doc(hidden)]
    pub fn kernel_resource(&self, side: PingPongSide) -> KernelResource {
        KernelResource::DoubleBuffer {
            ids: [self.buffers[0].id(), self.buffers[1].id()],
            swap: self.swap.clone(),
            side,
        }
    }
}

/// Duas `GpuTexture`s com troca automática. Num `#[derive(Kernel)]`,
/// `#[storage_texture(ping_pong, format = "rgba8unorm")] x: DoubleTexture` gera `x_in`
/// (`texture_2d<f32>`, lido com `textureLoad`, portável) e `x_out`
/// (`texture_storage_2d<formato, write>`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DoubleTexture {
    textures: [GpuTexture; 2],
    swap: SwapState,
}

impl DoubleTexture {
    /// A partir de duas texturas do mesmo tamanho e formato (`a` começa na frente).
    pub fn new(a: GpuTexture, b: GpuTexture) -> Self {
        Self {
            textures: [a, b],
            swap: SwapState::new(),
        }
    }

    /// A textura da frente (resultado da última execução).
    pub fn front(&self) -> &GpuTexture {
        &self.textures[self.swap.front_index()]
    }

    /// A textura de trás.
    pub fn back(&self) -> &GpuTexture {
        &self.textures[1 - self.swap.front_index()]
    }

    /// As duas texturas.
    pub fn textures(&self) -> [&GpuTexture; 2] {
        [&self.textures[0], &self.textures[1]]
    }

    /// Troca os lados explicitamente.
    pub fn swap(&self) {
        self.swap.swap();
    }

    /// A paridade partilhada.
    pub fn swap_state(&self) -> &SwapState {
        &self.swap
    }

    /// Os dois recursos, para declarar acessos no grafo.
    pub fn resources(&self) -> [GpuResource; 2] {
        [
            GpuResource::Image(self.textures[0].0.id()),
            GpuResource::Image(self.textures[1].0.id()),
        ]
    }

    /// Recurso de um binding `ping_pong` (usado pelo código gerado).
    #[doc(hidden)]
    pub fn kernel_resource(&self, side: PingPongSide) -> KernelResource {
        let ids: [AssetId<Image>; 2] = [self.textures[0].0.id(), self.textures[1].0.id()];
        KernelResource::DoubleImage {
            ids,
            swap: self.swap.clone(),
            side,
        }
    }
}

/// Algo que tem uma paridade de troca (para `.swap(..)` em sequências e comandos).
pub trait Swappable {
    /// A paridade.
    fn swap_state(&self) -> &SwapState;
}

impl<T: GpuType> Swappable for DoubleBuffer<T> {
    fn swap_state(&self) -> &SwapState {
        &self.swap
    }
}

impl Swappable for DoubleTexture {
    fn swap_state(&self) -> &SwapState {
        &self.swap
    }
}

impl Swappable for SwapState {
    fn swap_state(&self) -> &SwapState {
        self
    }
}

/// Criação de recursos duplos pelo [`GpuAssets`].
pub trait DoubleAssetsExt {
    /// Dois buffers com os mesmos dados iniciais.
    fn double_buffer<T: GpuType>(&mut self, data: Vec<T>) -> DoubleBuffer<T>;
    /// Dois buffers só-GPU de `len` elementos.
    fn double_buffer_uninit<T: GpuType>(&mut self, len: u64) -> DoubleBuffer<T>;
    /// Duas storage textures 2D.
    fn double_texture_2d(&mut self, size: impl Into<UVec2>, format: TextureFormat)
    -> DoubleTexture;
    /// Duas storage textures 3D.
    fn double_texture_3d(&mut self, size: impl Into<UVec3>, format: TextureFormat)
    -> DoubleTexture;
}

impl DoubleAssetsExt for GpuAssets<'_> {
    fn double_buffer<T: GpuType>(&mut self, data: Vec<T>) -> DoubleBuffer<T> {
        let a = self.buffer(data.clone());
        let b = self.buffer(data);
        DoubleBuffer::new(a, b)
    }

    fn double_buffer_uninit<T: GpuType>(&mut self, len: u64) -> DoubleBuffer<T> {
        let a = self.buffer_uninit::<T>(len);
        let b = self.buffer_uninit::<T>(len);
        DoubleBuffer::new(a, b)
    }

    fn double_texture_2d(
        &mut self,
        size: impl Into<UVec2>,
        format: TextureFormat,
    ) -> DoubleTexture {
        let size = size.into();
        let a = self.storage_texture_2d(size, format);
        let b = self.storage_texture_2d(size, format);
        DoubleTexture::new(a, b)
    }

    fn double_texture_3d(
        &mut self,
        size: impl Into<UVec3>,
        format: TextureFormat,
    ) -> DoubleTexture {
        let size = size.into();
        let a = self.storage_texture_3d(size, format);
        let b = self.storage_texture_3d(size, format);
        DoubleTexture::new(a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swap_state_parity() {
        let s = SwapState::new();
        assert_eq!(s.front_index(), 0);
        s.render_flip();
        assert_eq!(s.front_index(), 1);
        // Troca pedida no main world: visível já no main world, aplicada na extração.
        s.swap();
        assert_eq!(s.front_index(), 0);
        assert!(s.render_parity());
        apply_main_world_swaps();
        assert!(!s.render_parity());
        assert_eq!(s.front_index(), 0);
        // Duas trocas pedidas = nenhuma.
        s.swap();
        s.swap();
        apply_main_world_swaps();
        assert!(!s.render_parity());
        let c = s.clone();
        assert_eq!(c, s);
        assert_ne!(SwapState::new(), s);
    }

    #[test]
    fn sides() {
        assert_eq!(PingPongSide::In.index(false), 0);
        assert_eq!(PingPongSide::Out.index(false), 1);
        assert_eq!(PingPongSide::In.index(true), 1);
        assert_eq!(PingPongSide::Out.index(true), 0);
    }
}
