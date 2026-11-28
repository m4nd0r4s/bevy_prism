//! Double resources (ping-pong): [`DoubleBuffer`] and [`DoubleTexture`] (bead E2_DBL).
//!
//! A double resource is two GPU resources and a shared **parity** ([`SwapState`]). A
//! `#[storage(ping_pong)] x: DoubleBuffer<T>` field of a `#[derive(Kernel)]` generates two
//! bindings: `x_in` (`var<storage, read>`, the front side) and `x_out` (`var<storage, read_write>`,
//! the back side). After each run of the job, Prism **swaps** the sides (auto-swap): what was just
//! written becomes the input of the next run.
//!
//! The parity lives in the **render world**: it is read when the dispatch is recorded into the
//! command buffer and flipped right after. That is why the swap is exact even with pipelined
//! rendering, with several dispatches of the same resource in a frame (`RunEvery::FixedHz`,
//! `GpuCommands`) and between the steps of a `ComputeSequence` (`.swap(&x)`). In the main world,
//! [`DoubleBuffer::front`] shows the most recent known parity (with the pipelined rendering delay,
//! if enabled).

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
    /// Parity in the render world (source of truth): `false` → front = side 0.
    parity: AtomicBool,
    /// Swaps requested in the main world ([`SwapState::swap`]).
    requested: AtomicU64,
    /// Main-world swaps already applied by the render world.
    applied: AtomicU64,
}

/// Shared parity of a double resource (the same `Arc` in all copies and in both worlds).
///
/// Equality and hash are by identity (two copies of the same `DoubleBuffer` are the same state).
#[derive(Clone, Debug)]
pub struct SwapState(Arc<SwapInner>);

static REGISTRY: Mutex<Vec<Weak<SwapInner>>> = Mutex::new(Vec::new());

impl SwapState {
    /// New state (front = side 0), registered to receive the main world's swaps.
    pub fn new() -> Self {
        let inner = Arc::new(SwapInner::default());
        let mut reg = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        reg.retain(|w| w.strong_count() > 0);
        reg.push(Arc::downgrade(&inner));
        Self(inner)
    }

    /// Front side (the most recent) as seen by the main world: the render world's parity plus the
    /// swaps requested and not yet applied. `0` or `1`.
    pub fn front_index(&self) -> usize {
        let pending = self
            .0
            .requested
            .load(Ordering::Acquire)
            .wrapping_sub(self.0.applied.load(Ordering::Acquire));
        usize::from(self.0.parity.load(Ordering::Acquire) ^ (pending & 1 == 1))
    }

    /// Requests a swap (main world). Applied by the render world at the next extraction, before
    /// any dispatch of that frame.
    pub fn swap(&self) {
        self.0.requested.fetch_add(1, Ordering::AcqRel);
    }

    /// Current parity in the render world (used when recording a dispatch).
    pub(crate) fn render_parity(&self) -> bool {
        self.0.parity.load(Ordering::Acquire)
    }

    /// Flip in the render world (after a dispatch or at a sequence/command `.swap()`).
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

/// Render world (`ExtractSchedule`): applies the swaps requested in the main world since the
/// previous extraction. Runs while the main world is stopped, so there is no race with
/// [`SwapState::swap`].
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

/// Side of a double resource bound to a binding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PingPongSide {
    /// `<name>_in`: the front side (read).
    In,
    /// `<name>_out`: the back side (written).
    Out,
}

impl PingPongSide {
    /// Index (0/1) of this side's resource with parity `parity`.
    pub fn index(self, parity: bool) -> usize {
        match self {
            PingPongSide::In => usize::from(parity),
            PingPongSide::Out => usize::from(!parity),
        }
    }
}

/// Two `GpuBuffer<T>`s with automatic swapping (ping-pong).
///
/// Double resources (ping-pong): [`DoubleBuffer`] and [`DoubleTexture`] (bead E2_DBL).
///
/// A double resource is two GPU resources and a shared **parity** ([`SwapState`]). A
/// `#[storage(ping_pong)] x: DoubleBuffer<T>` field of a `#[derive(Kernel)]` generates two
/// bindings: `x_in` (`var<storage, read>`, the front side) and `x_out` (`var<storage, read_write>`,
/// the back side). After each run of the job, Prism **swaps** the sides (auto-swap): what was just
/// written becomes the input of the next run.
///
/// The parity lives in the **render world**: it is read when the dispatch is recorded into the
/// command buffer and flipped right after. That is why the swap is exact even with pipelined
/// rendering, with several dispatches of the same resource in a frame (`RunEvery::FixedHz`,
/// `GpuCommands`) and between the steps of a `ComputeSequence` (`.swap(&x)`). In the main world,
/// [`DoubleBuffer::front`] shows the most recent known parity (with the pipelined rendering delay,
/// if enabled).
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/step.wesl")]
/// struct Step {
///     // Generates `state_in` (read) and `state_out` (read_write) in `prism_generated::step`.
///     #[storage(ping_pong)] state: DoubleBuffer<f32>,
/// }
///
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let state = gpu.double_buffer(vec![0.0f32; 1024]);
///     commands.spawn((Step { state: state.clone() }, Dispatch::per_element(state.front())));
/// }
/// ```
///
/// Cloning a `DoubleBuffer` gives another reference to the **same** resource (same parity). If two
/// jobs bind the same `DoubleBuffer` with `ping_pong`, each run of each of them swaps the sides.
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
    /// From two buffers of the same size (`a` starts at the front).
    pub fn new(a: GpuBuffer<T>, b: GpuBuffer<T>) -> Self {
        Self {
            buffers: [a, b],
            swap: SwapState::new(),
        }
    }

    /// The front buffer: the result of the last run (and the input of the next).
    pub fn front(&self) -> &GpuBuffer<T> {
        &self.buffers[self.swap.front_index()]
    }

    /// The back buffer (the one the next run writes).
    pub fn back(&self) -> &GpuBuffer<T> {
        &self.buffers[1 - self.swap.front_index()]
    }

    /// Both buffers (side 0, side 1).
    pub fn buffers(&self) -> [&GpuBuffer<T>; 2] {
        [&self.buffers[0], &self.buffers[1]]
    }

    /// Swaps the sides explicitly (applied before the next frame's dispatches).
    pub fn swap(&self) {
        self.swap.swap();
    }

    /// The shared parity.
    pub fn swap_state(&self) -> &SwapState {
        &self.swap
    }

    /// Both resources, to declare accesses in the graph.
    pub fn resources(&self) -> [GpuResource; 2] {
        [
            GpuResource::Buffer(self.buffers[0].id()),
            GpuResource::Buffer(self.buffers[1].id()),
        ]
    }

    /// Resource of a `ping_pong` binding (used by generated code).
    #[doc(hidden)]
    pub fn kernel_resource(&self, side: PingPongSide) -> KernelResource {
        KernelResource::DoubleBuffer {
            ids: [self.buffers[0].id(), self.buffers[1].id()],
            swap: self.swap.clone(),
            side,
        }
    }
}

/// Two `GpuTexture`s with automatic swapping. In a `#[derive(Kernel)]`,
/// `#[storage_texture(ping_pong, format = "rgba8unorm")] x: DoubleTexture` generates `x_in`
/// (`texture_2d<f32>`, read with `textureLoad`, portable) and `x_out`
/// (`texture_storage_2d<format, write>`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DoubleTexture {
    textures: [GpuTexture; 2],
    swap: SwapState,
}

impl DoubleTexture {
    /// From two textures of the same size and format (`a` starts at the front).
    pub fn new(a: GpuTexture, b: GpuTexture) -> Self {
        Self {
            textures: [a, b],
            swap: SwapState::new(),
        }
    }

    /// The front texture (result of the last run).
    pub fn front(&self) -> &GpuTexture {
        &self.textures[self.swap.front_index()]
    }

    /// The back texture.
    pub fn back(&self) -> &GpuTexture {
        &self.textures[1 - self.swap.front_index()]
    }

    /// Both textures.
    pub fn textures(&self) -> [&GpuTexture; 2] {
        [&self.textures[0], &self.textures[1]]
    }

    /// Swaps the sides explicitly.
    pub fn swap(&self) {
        self.swap.swap();
    }

    /// The shared parity.
    pub fn swap_state(&self) -> &SwapState {
        &self.swap
    }

    /// Both resources, to declare accesses in the graph.
    pub fn resources(&self) -> [GpuResource; 2] {
        [
            GpuResource::Image(self.textures[0].0.id()),
            GpuResource::Image(self.textures[1].0.id()),
        ]
    }

    /// Resource of a `ping_pong` binding (used by generated code).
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

/// Something that has a swap parity (for `.swap(..)` in sequences and commands).
pub trait Swappable {
    /// The parity.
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

/// Creation of double resources through [`GpuAssets`].
pub trait DoubleAssetsExt {
    /// Two buffers with the same initial data.
    fn double_buffer<T: GpuType>(&mut self, data: Vec<T>) -> DoubleBuffer<T>;
    /// Two GPU-only buffers of `len` elements.
    fn double_buffer_uninit<T: GpuType>(&mut self, len: u64) -> DoubleBuffer<T>;
    /// Two 2D storage textures.
    fn double_texture_2d(&mut self, size: impl Into<UVec2>, format: TextureFormat)
    -> DoubleTexture;
    /// Two 3D storage textures.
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
        // Swap requested in the main world: visible there right away, applied at extraction.
        s.swap();
        assert_eq!(s.front_index(), 0);
        assert!(s.render_parity());
        apply_main_world_swaps();
        assert!(!s.render_parity());
        assert_eq!(s.front_index(), 0);
        // Two requested swaps = none.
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
