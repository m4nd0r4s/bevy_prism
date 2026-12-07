//! Execution components of a compute job (decision D2): [`Dispatch`], [`RunEvery`],
//! [`RunOnChange`], [`RunManual`], [`RunOnce`], [`Paused`], [`GpuStage`] (defined in `prism_graph`), [`PipelinePolicy`],
//! [`JobOrder`] and [`JobStatus`].

use std::sync::atomic::{AtomicU64, Ordering};

use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};

/// How many invocations (threads) or workgroups a job dispatches.
///
/// The workgroup count is `ceil(threads / @workgroup_size)` per axis, with the
/// `@workgroup_size` read from the shader reflection (including `override` constants).
///
/// It goes on the same entity as the kernel, together with [`RunEvery`]/[`RunOnce`] and,
/// optionally, [`GpuStage`], [`JobOrder`], [`Paused`] and [`PipelinePolicy`]:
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
///     // One thread per pixel of `dst`, every frame, after each camera's main pass.
///     commands.spawn((blur.clone(), Dispatch::per_pixel(&dst), RunEvery::Frame, GpuStage::AfterMainPass));
///     // One thread per element, a single time (then it becomes `Paused`).
///     commands.spawn((blur, Dispatch::per_element(&histogram), RunOnce));
///     # let _ = Dispatch::threads(64);
///     # let _ = Dispatch::workgroups(UVec3::new(8, 8, 1));
/// }
/// ```
#[derive(Component, Clone, Debug, PartialEq, Reflect)]
#[reflect(Component)]
pub enum Dispatch {
    /// Fixed number of threads per axis.
    Threads(UVec3),
    /// Fixed number of workgroups per axis (ignores `@workgroup_size`).
    Workgroups(UVec3),
    /// One thread per buffer element; follows the buffer's **current** size on the GPU
    /// (after a `resize`, the dispatch changes by itself).
    PerElement {
        /// The buffer.
        buffer: Handle<ShaderBuffer>,
        /// Bytes per element (`T::SIZE`).
        elem_size: u64,
    },
    /// One thread per image pixel (texel); follows the image's current size.
    PerPixel(Handle<Image>),
    /// Number of **workgroups** read by the GPU from `buffer` at byte `offset`
    /// (`dispatch_workgroups_indirect`; three `u32`s: x, y, z, as in [`DispatchIndirectArgs`]).
    ///
    /// The buffer needs `BufferUsages::INDIRECT` (use
    /// [`IndirectAssetsExt`](crate::IndirectAssetsExt)) and counts as a **read** in the graph: a
    /// kernel that writes the arguments runs before, in the same frame.
    ///
    /// [`DispatchIndirectArgs`]: crate::DispatchIndirectArgs
    Indirect {
        /// Buffer with the arguments.
        buffer: Handle<ShaderBuffer>,
        /// Offset in bytes (multiple of 4).
        offset: u64,
    },
}

impl Dispatch {
    /// `n` threads in X.
    pub fn threads(n: u32) -> Self {
        Self::Threads(UVec3::new(n, 1, 1))
    }

    /// Threads in 3D.
    pub fn threads_3d(v: UVec3) -> Self {
        Self::Threads(v)
    }

    /// Fixed workgroups.
    pub fn workgroups(v: UVec3) -> Self {
        Self::Workgroups(v)
    }

    /// One thread per element of `buffer`.
    pub fn per_element<T: GpuType>(buffer: &GpuBuffer<T>) -> Self {
        Self::PerElement {
            buffer: buffer.handle().clone(),
            elem_size: T::SIZE,
        }
    }

    /// One thread per pixel of `image` (accepts `&Handle<Image>` or `&GpuTexture`).
    pub fn per_pixel(image: impl AsImageHandle) -> Self {
        Self::PerPixel(image.image_handle())
    }

    /// Workgroups read by the GPU from `args` at byte `offset` (see [`Dispatch::Indirect`]).
    pub fn indirect<T: GpuType>(args: &GpuBuffer<T>, offset: u64) -> Self {
        Self::Indirect {
            buffer: args.handle().clone(),
            offset,
        }
    }
}

/// Fits `workgroups` to the per-dimension limit (`max_compute_workgroups_per_dimension`, 65535
/// by default). Applied to `Dispatch::threads*`, `per_element` and `per_pixel`;
/// `Dispatch::workgroups` is passed as is.
///
/// A **1D** dispatch (`y == z == 1`) larger than the limit is folded into Y:
/// `y = ceil(x / max)`, `x = ceil(x / y)`. The shader must linearize the index with
/// `@builtin(num_workgroups)`, for example with `bevy_prism::dispatch::linear_index` (a module
/// registered by `PrismComputePlugin`), and test the bound (`if i < n`), because there may be
/// leftover threads. A 2D/3D dispatch above the limit is an error.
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
        "dispatch of {workgroups} workgroups exceeds the limit of {max} per dimension \
         (max_compute_workgroups_per_dimension); only 1D dispatches are folded into Y"
    ))
}

/// Something that yields a `Handle<Image>` (for [`Dispatch::per_pixel`]).
pub trait AsImageHandle {
    /// The handle.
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

/// Number of workgroups for `threads` with `workgroup_size` (`ceil` per axis).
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

/// How often the job runs (bead E2_RUN). Without `RunEvery` or one of the other modes, the job
/// runs every frame.
///
/// | Component | Runs per frame |
/// |---|---|
/// | `RunEvery::Frame` (default) | 1 |
/// | `RunEvery::FixedHz(f)` | `f` times per second of virtual `Time` (0..n per frame, up to 16) |
/// | `RunEvery::Fixed` | one per `FixedMain` run this frame (0..n) |
/// | [`RunOnce`] | 1, a single time (then it becomes [`Paused`]) |
/// | [`RunOnChange`] | 1 when the job component or a bound resource changed |
/// | [`RunManual`] | one per `GpuCommands::trigger(entity)` |
///
/// Priority if there is more than one: `RunOnce` > `RunManual` > `RunOnChange` > `RunEvery`. The
/// several runs of a frame are back-to-back dispatches of the same node (with auto-swap of the
/// `ping_pong`s between them). While the pipeline is still compiling, that frame's time-based
/// runs (`Frame`/`FixedHz`/`Fixed`) are lost; the `RunOnChange`/`RunManual` ones wait for the
/// pipeline.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(Component, Default)]
pub enum RunEvery {
    /// Every frame.
    #[default]
    Frame,
    /// `f` times per second (Bevy's virtual time): accumulates `delta` and runs `floor(acc * f)`
    /// times in the frame (at most 16; the excess is dropped).
    FixedHz(f32),
    /// Follows `FixedUpdate`: runs as many times as `FixedMain` ran this frame
    /// (0, 1 or more).
    Fixed,
}

/// Runs the job once when it is created and again whenever something **changes**: the job
/// component (kernel, `ComputeJob` or `ComputeSequence`, via `Changed`) or a bound resource
/// (`AssetEvent::Modified` of the `ShaderBuffer`/`Image`, e.g. `GpuAssets::write_range`). Writes
/// made by the GPU itself do not count. Several changes before the job runs become one run.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct RunOnChange;

/// Only runs when triggered with `GpuCommands::trigger(entity)`: each trigger is one run
/// (several triggers in the same frame become back-to-back dispatches in the next frame). The
/// pipeline is prepared before the first trigger; a trigger made while it compiles waits.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct RunManual;

/// Runs the job **once**, as soon as the pipeline is ready and the resources exist.
///
/// After the run, Prism removes `RunOnce` and inserts [`Paused`] in the main world. To run it
/// again: `commands.entity(e).remove::<Paused>().insert(RunOnce)`. Even with the pipelined
/// rendering delay, the render world guarantees the job does not run twice. In a per-view stage,
/// the single run runs in every camera of that frame.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct RunOnce;

/// Marker: the job does not run while it is present.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct Paused;

pub use prism_graph::GpuStage;

/// What to do while the job's pipeline is still compiling.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub enum PipelinePolicy {
    /// Does not dispatch until the pipeline is ready (default; does not block the frame).
    #[default]
    SkipUntilReady,
    /// On first use, **blocks the render frame** until the pipeline compiles (if the shader is
    /// already loaded and validated). Useful for initialization `RunOnce` jobs that other jobs in
    /// the same frame consume. (`Fallback(kernel)`: Phase 2.)
    BlockOnFirstUse,
}

/// Explicit order: lower runs first. It is a **preference** of the GPU graph: it decides the
/// direction of data dependencies between jobs that touch the same resource and breaks ties
/// between independent jobs in the same stage. Ties (and jobs without `JobOrder`, which count as
/// `0`) follow spawn order. For hard constraints, use [`GpuOrder`](prism_graph::GpuOrder).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Reflect)]
#[reflect(Component, Default)]
pub struct JobOrder(pub i32);

/// Job state, synced from the render world to the main world.
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub enum JobStatus {
    /// Shader loading, pipeline compiling or resources not yet uploaded.
    #[default]
    Pending,
    /// Pipeline ready; the job runs.
    Ready,
    /// Error (shader, Rust↔shader validation or pipeline). The job does not run; the full
    /// message was emitted as a `ShaderError`.
    Error(String),
}

impl JobStatus {
    /// `true` if `Ready`.
    pub fn is_ready(&self) -> bool {
        matches!(self, JobStatus::Ready)
    }

    /// `true` if `Error`.
    pub fn is_error(&self) -> bool {
        matches!(self, JobStatus::Error(_))
    }
}

static NEXT_SEQ: AtomicU64 = AtomicU64::new(0);

/// The job's submission number (spawn order); a required component of kernels.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Reflect)]
#[reflect(Component, Default)]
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
        // workgroup_size 0 (unresolved) does not divide by zero.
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
