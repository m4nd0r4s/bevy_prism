//! `GpuBuffer<T>` (over Bevy's `ShaderBuffer`), `GpuTexture` and the `GpuAssets` `SystemParam`.

use std::any::type_name;
use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

use bevy::asset::RenderAssetUsages;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use prism_bevy_compat::render::{
    BufferUsages, Extent3d, ShaderBuffer, ShaderBufferData, TextureDimension, TextureFormat,
    TextureUsages,
};

use crate::GpuType;

/// Typed GPU buffer: a `Handle<ShaderBuffer>` whose contents are an array of `T`.
///
/// It's just a handle: cloning is cheap and the clones point to the same buffer. The buffer
/// itself is a Bevy `ShaderBuffer` asset, so it is recreated automatically after a device
/// recover (with the data, if it has a CPU copy; see [`GpuBufferDesc::keep_cpu_copy`]).
pub struct GpuBuffer<T: GpuType> {
    handle: Handle<ShaderBuffer>,
    _m: PhantomData<fn() -> T>,
}

impl<T: GpuType> GpuBuffer<T> {
    /// Wraps an existing handle. The buffer's contents must be an array of `T`.
    pub fn from_handle(handle: Handle<ShaderBuffer>) -> Self {
        Self {
            handle,
            _m: PhantomData,
        }
    }

    /// The underlying `ShaderBuffer` handle.
    pub fn handle(&self) -> &Handle<ShaderBuffer> {
        &self.handle
    }

    /// The underlying asset id.
    pub fn id(&self) -> AssetId<ShaderBuffer> {
        self.handle.id()
    }

    /// Consumes the `GpuBuffer` and returns the handle.
    pub fn into_handle(self) -> Handle<ShaderBuffer> {
        self.handle
    }
}

/// The buffer asset `id` still exists (some strong handle to it is alive). For code that keeps a
/// buffer's id (not its handle, which would keep it alive) and asks later whether it is still
/// there.
pub fn buffer_alive(world: &World, id: bevy::asset::UntypedAssetId) -> bool {
    id.try_typed::<ShaderBuffer>()
        .ok()
        .zip(world.get_resource::<Assets<ShaderBuffer>>())
        .is_some_and(|(id, assets)| assets.contains(id))
}

impl<T: GpuType> Clone for GpuBuffer<T> {
    fn clone(&self) -> Self {
        Self::from_handle(self.handle.clone())
    }
}

impl<T: GpuType> fmt::Debug for GpuBuffer<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuBuffer")
            .field("type", &type_name::<T>())
            .field("handle", &self.handle)
            .finish()
    }
}

impl<T: GpuType> PartialEq for GpuBuffer<T> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

impl<T: GpuType> Eq for GpuBuffer<T> {}

impl<T: GpuType> Hash for GpuBuffer<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.handle.hash(state);
    }
}

impl<T: GpuType> From<GpuBuffer<T>> for Handle<ShaderBuffer> {
    fn from(b: GpuBuffer<T>) -> Self {
        b.handle
    }
}

/// Full description of a [`GpuBuffer`], for [`GpuAssets::buffer_desc`].
#[derive(Clone, Debug)]
pub struct GpuBufferDesc<T: GpuType> {
    /// Initial data. `None` creates a buffer of `len` elements (zeroed by wgpu).
    pub data: Option<Vec<T>>,
    /// Element count when `data` is `None` (ignored when there is data).
    pub len: u64,
    /// Buffer usages. Default: `STORAGE | COPY_SRC | COPY_DST`. Add `UNIFORM` for
    /// `var<uniform>` or `INDIRECT` for indirect dispatch.
    pub usage: BufferUsages,
    /// Keeps a copy of the data on the CPU (`RenderAssetUsages::default()`, i.e.
    /// `MAIN_WORLD | RENDER_WORLD`).
    ///
    /// With a copy, [`GpuAssets::read`] and [`GpuAssets::write_range`] work and the contents come
    /// back after a device recover. Without a copy (`RENDER_WORLD`), the initial data is uploaded
    /// once and discarded in the main world, and the buffer comes back **zeroed** after a recover
    /// (phase-0 §3.4).
    ///
    /// Default: `true` when there is initial data, `false` when there isn't.
    pub keep_cpu_copy: bool,
    /// Buffer label for debuggers. Default: the name of type `T`.
    pub label: Option<Cow<'static, str>>,
}

impl<T: GpuType> GpuBufferDesc<T> {
    /// Buffer with the given data (with a CPU copy by default).
    pub fn from_data(data: Vec<T>) -> Self {
        Self {
            len: data.len() as u64,
            data: Some(data),
            usage: default_buffer_usage(),
            keep_cpu_copy: true,
            label: None,
        }
    }

    /// Buffer of `len` elements without initial data (no CPU copy by default).
    pub fn uninit(len: u64) -> Self {
        Self {
            data: None,
            len,
            usage: default_buffer_usage(),
            keep_cpu_copy: false,
            label: None,
        }
    }

    /// Replaces the buffer's usages.
    pub fn usage(mut self, usage: BufferUsages) -> Self {
        self.usage = usage;
        self
    }

    /// Adds usages to the current ones (e.g. `BufferUsages::UNIFORM`).
    pub fn add_usage(mut self, usage: BufferUsages) -> Self {
        self.usage |= usage;
        self
    }

    /// Sets whether the buffer keeps a CPU copy (see [`Self::keep_cpu_copy`](GpuBufferDesc#structfield.keep_cpu_copy)).
    pub fn keep_cpu_copy(mut self, keep: bool) -> Self {
        self.keep_cpu_copy = keep;
        self
    }

    /// Sets the buffer's label.
    pub fn label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.label = Some(label.into());
        self
    }

    fn into_shader_buffer(self) -> ShaderBuffer {
        let asset_usage = if self.keep_cpu_copy {
            RenderAssetUsages::default()
        } else {
            RenderAssetUsages::RENDER_WORLD
        };
        let mut sb = match self.data {
            Some(data) => ShaderBuffer::new(data, asset_usage),
            // With a CPU copy and no data: starts zeroed on the CPU for `read`/`write_range`.
            None if self.keep_cpu_copy => {
                ShaderBuffer::new(vec![T::zeroed(); self.len as usize], asset_usage)
            }
            None => {
                let mut sb = ShaderBuffer::with_size(self.len * T::SIZE, asset_usage);
                // No CPU copy: preserve the GPU contents on `resize`.
                sb.copy_on_resize = true;
                sb
            }
        };
        sb.buffer_usage = self.usage;
        sb.label = self.label.unwrap_or(Cow::Borrowed(short_type_name::<T>()));
        sb
    }
}

fn default_buffer_usage() -> BufferUsages {
    BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST
}

fn short_type_name<T>() -> &'static str {
    let full = type_name::<T>();
    let base = full.split('<').next().unwrap_or(full);
    let start = base.rfind("::").map_or(0, |i| i + 2);
    &full[start..]
}

/// GPU texture (an `Image` handle) created by [`GpuAssets::storage_texture_2d`]/`_3d`.
///
/// Has `STORAGE_BINDING | TEXTURE_BINDING | COPY_SRC | COPY_DST`, so it can be written by a
/// kernel and displayed in a `Sprite`/material.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deref, DerefMut)]
pub struct GpuTexture(pub Handle<Image>);

impl From<GpuTexture> for Handle<Image> {
    fn from(t: GpuTexture) -> Self {
        t.0
    }
}

impl From<&GpuTexture> for AssetId<Image> {
    fn from(t: &GpuTexture) -> Self {
        t.0.id()
    }
}

/// `SystemParam` to create and edit Prism GPU resources in the main world.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_gpu::*;
/// fn setup(mut gpu: GpuAssets) {
///     let particles: GpuBuffer<Vec4> = gpu.buffer(vec![Vec4::ZERO; 1024]);
///     let counter = gpu.counter();
///     let out = gpu.buffer_uninit::<u32>(256);
///     # let _ = (particles, counter, out);
/// }
/// ```
#[derive(SystemParam)]
pub struct GpuAssets<'w> {
    buffers: ResMut<'w, Assets<ShaderBuffer>>,
    images: ResMut<'w, Assets<Image>>,
}

impl GpuAssets<'_> {
    /// Creates a buffer with the given data, with a CPU copy (`RenderAssetUsages::default()`).
    pub fn buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T> {
        self.buffer_desc(GpuBufferDesc::from_data(data))
    }

    /// Creates a GPU-only buffer of `len` elements (`ShaderBufferData::Uninitialized`, zeroed
    /// by wgpu, `RENDER_WORLD`).
    pub fn buffer_uninit<T: GpuType>(&mut self, len: u64) -> GpuBuffer<T> {
        self.buffer_desc(GpuBufferDesc::uninit(len))
    }

    /// Creates a buffer from a full description.
    pub fn buffer_desc<T: GpuType>(&mut self, desc: GpuBufferDesc<T>) -> GpuBuffer<T> {
        let b = GpuBuffer::from_handle(self.buffers.add(desc.into_shader_buffer()));
        record_element::<T>(b.id());
        b
    }

    /// Creates an atomic counter (1-element `array<atomic<u32>>`, starts at 0).
    pub fn counter(&mut self) -> GpuBuffer<u32> {
        self.buffer(vec![0u32])
    }

    /// The CPU copy of the buffer's contents, if any.
    ///
    /// Returns `None` for buffers without a CPU copy. Doesn't reflect what the GPU wrote: for
    /// that, use readback (`commands.readback(&buf)` or [`CpuMirror`](crate::CpuMirror)).
    pub fn read<T: GpuType>(&self, buffer: &GpuBuffer<T>) -> Option<&[T]> {
        self.buffers.get(buffer.id())?.cast_slice::<T>()
    }

    /// Writes `data` starting at element `offset` in the CPU copy and re-uploads the buffer.
    ///
    /// ⚠️ The **whole** buffer is re-uploaded from the CPU copy: whatever the GPU wrote to it is
    /// overwritten. Buffers without a CPU copy can't be written this way (a warning is emitted).
    ///
    /// # Panics
    ///
    /// If `offset + data.len()` goes past the end of the buffer.
    pub fn write_range<T: GpuType>(&mut self, buffer: &GpuBuffer<T>, offset: u64, data: &[T]) {
        let Some(mut sb) = self.buffers.get_mut(buffer.id()) else {
            warn!(
                "GpuAssets::write_range: buffer {:?} does not exist",
                buffer.id()
            );
            return;
        };
        let Some(slice) = sb.cast_slice_mut::<T>() else {
            warn!(
                "GpuAssets::write_range: buffer {:?} has no CPU copy (create it with keep_cpu_copy)",
                buffer.id()
            );
            return;
        };
        let start = offset as usize;
        let end = start + data.len();
        assert!(
            end <= slice.len(),
            "GpuAssets::write_range: range {start}..{end} out of bounds for a buffer of {} elements",
            slice.len()
        );
        slice[start..end].copy_from_slice(data);
    }

    /// Resizes the buffer to `len` elements.
    ///
    /// With a CPU copy, the data is truncated or zero-padded and re-uploaded. Without a copy, the
    /// GPU buffer is reallocated and the old contents are copied (`copy_on_resize`).
    pub fn resize<T: GpuType>(&mut self, buffer: &GpuBuffer<T>, len: u64) {
        if let Some(mut sb) = self.buffers.get_mut(buffer.id()) {
            sb.resize(len * T::SIZE);
        }
    }

    /// The buffer's element count (GPU buffer size / `T::SIZE`).
    pub fn len<T: GpuType>(&self, buffer: &GpuBuffer<T>) -> Option<u64> {
        let sb = self.buffers.get(buffer.id())?;
        let bytes = match &sb.data {
            ShaderBufferData::Uninitialized(n) => *n,
            ShaderBufferData::Initialized { buffer_size, .. } => *buffer_size,
        };
        Some(bytes / T::SIZE)
    }

    /// Creates a 2D storage texture (zeroed, GPU only). `size` accepts `UVec2`, `(w, h)` or
    /// `[w, h]`.
    pub fn storage_texture_2d(
        &mut self,
        size: impl Into<UVec2>,
        format: TextureFormat,
    ) -> GpuTexture {
        let size = size.into();
        self.storage_texture(
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            format,
        )
    }

    /// Creates a 3D storage texture (zeroed, GPU only). `size` accepts `UVec3`, `(w, h, d)` or
    /// `[w, h, d]`.
    pub fn storage_texture_3d(
        &mut self,
        size: impl Into<UVec3>,
        format: TextureFormat,
    ) -> GpuTexture {
        let size = size.into();
        self.storage_texture(
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: size.z,
            },
            TextureDimension::D3,
            format,
        )
    }

    fn storage_texture(
        &mut self,
        size: Extent3d,
        dim: TextureDimension,
        format: TextureFormat,
    ) -> GpuTexture {
        let mut image = Image::new_uninit(size, dim, format, RenderAssetUsages::RENDER_WORLD);
        image.texture_descriptor.usage = TextureUsages::STORAGE_BINDING
            | TextureUsages::TEXTURE_BINDING
            | TextureUsages::COPY_SRC
            | TextureUsages::COPY_DST;
        GpuTexture(self.images.add(image))
    }

    /// Direct access to the `ShaderBuffer`s (escape hatch).
    pub fn shader_buffers(&mut self) -> &mut Assets<ShaderBuffer> {
        &mut self.buffers
    }

    /// Direct access to the `Image`s (escape hatch).
    pub fn images(&mut self) -> &mut Assets<Image> {
        &mut self.images
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(short_type_name::<u32>(), "u32");
        assert_eq!(short_type_name::<GpuTexture>(), "GpuTexture");
        assert_eq!(short_type_name::<bevy::math::Vec4>(), "Vec4");
    }
}

/// The element type of a buffer created by [`GpuAssets`] (for code that only has the id: the
/// inspector shows the buffer's table per field).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferElement {
    /// Short name of the Rust type (`Blade`, `u32`).
    pub type_name: &'static str,
    /// WGSL type of the element (`Blade`, `vec4<f32>`).
    pub wgsl: Cow<'static, str>,
    /// WGSL declarations of the structs used (dependencies first; empty for basic types).
    pub definitions: String,
    /// Element size (stride of the `array<T>`), in bytes.
    pub size: u64,
}

static ELEMENTS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<AssetId<ShaderBuffer>, BufferElement>>,
> = std::sync::LazyLock::new(Default::default);

fn record_element<T: GpuType>(id: AssetId<ShaderBuffer>) {
    let e = BufferElement {
        type_name: short_type_name::<T>(),
        wgsl: T::wgsl_type(),
        definitions: T::wgsl_definitions(),
        size: T::SIZE,
    };
    if let Ok(mut m) = ELEMENTS.lock() {
        m.insert(id, e);
    }
}

/// The element type of buffer `id`, if it was created by [`GpuAssets`] (process-wide global
/// registry: ids of buffers already freed may remain here).
pub fn buffer_element(id: AssetId<ShaderBuffer>) -> Option<BufferElement> {
    ELEMENTS.lock().ok()?.get(&id).cloned()
}
