//! [`GpuResourceNames`]: GPU resources registered by name, to connect jobs described in files
//! (`.kernel.ron`, `docs/phase-4-design.md` §2.6) to buffers and images created in code.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_compute::GpuResourceNames;
//! use prism_gpu::prelude::*;
//!
//! fn setup(mut gpu: GpuAssets, mut names: ResMut<GpuResourceNames>) {
//!     let heights = gpu.buffer(vec![0.0f32; 64 * 64]);
//!     names.insert("terrain.heights", &heights);
//! }
//! ```

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};

use crate::dynamic::JobResource;
use crate::job::Dispatch;

/// A registered resource: what binds to a binding, and the "one per element/pixel" dispatch.
#[derive(Clone, Debug)]
pub struct NamedGpuResource {
    resource: JobResource,
    per: Dispatch,
}

impl NamedGpuResource {
    /// The resource for `ComputeJob::bind`.
    pub fn resource(&self) -> &JobResource {
        &self.resource
    }

    /// `Dispatch::per_element` (buffer) or `Dispatch::per_pixel` (image).
    pub fn dispatch(&self) -> Dispatch {
        self.per.clone()
    }
}

impl<T: GpuType> From<&GpuBuffer<T>> for NamedGpuResource {
    fn from(b: &GpuBuffer<T>) -> Self {
        Self {
            resource: b.into(),
            per: Dispatch::per_element(b),
        }
    }
}

impl From<&GpuTexture> for NamedGpuResource {
    fn from(t: &GpuTexture) -> Self {
        Self {
            resource: t.into(),
            per: Dispatch::per_pixel(t),
        }
    }
}

impl From<&Handle<Image>> for NamedGpuResource {
    fn from(h: &Handle<Image>) -> Self {
        Self {
            resource: h.into(),
            per: Dispatch::per_pixel(h),
        }
    }
}

/// GPU resources by name (a main-world resource; `PrismComputePlugin` initializes it).
/// Changing the registry (insert/remove) makes file jobs re-resolve the names.
#[derive(Resource, Default, Debug)]
pub struct GpuResourceNames {
    map: HashMap<String, NamedGpuResource>,
}

impl GpuResourceNames {
    /// Registers (or replaces) `name`.
    pub fn insert(&mut self, name: impl Into<String>, resource: impl Into<NamedGpuResource>) {
        self.map.insert(name.into(), resource.into());
    }

    /// Forgets `name`.
    pub fn remove(&mut self, name: &str) -> Option<NamedGpuResource> {
        self.map.remove(name)
    }

    /// The resource `name`.
    pub fn get(&self, name: &str) -> Option<&NamedGpuResource> {
        self.map.get(name)
    }

    /// The registered names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }
}
