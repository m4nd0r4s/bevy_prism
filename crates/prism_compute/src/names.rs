//! [`GpuResourceNames`]: recursos de GPU registrados por nome, para ligar jobs descritos em
//! arquivo (`.kernel.ron`, `docs/phase-4-design.md` §2.6) aos buffers e imagens criados em código.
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

/// Um recurso registrado: o que liga a um binding e o dispatch "um por elemento/pixel".
#[derive(Clone, Debug)]
pub struct NamedGpuResource {
    resource: JobResource,
    per: Dispatch,
}

impl NamedGpuResource {
    /// O recurso para `ComputeJob::bind`.
    pub fn resource(&self) -> &JobResource {
        &self.resource
    }

    /// `Dispatch::per_element` (buffer) ou `Dispatch::per_pixel` (imagem).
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

/// Recursos de GPU por nome (recurso do main world; o `PrismComputePlugin` o inicializa).
/// Mudar o registro (inserir/remover) faz os jobs de arquivo re-resolverem os nomes.
#[derive(Resource, Default, Debug)]
pub struct GpuResourceNames {
    map: HashMap<String, NamedGpuResource>,
}

impl GpuResourceNames {
    /// Registra (ou substitui) `name`.
    pub fn insert(&mut self, name: impl Into<String>, resource: impl Into<NamedGpuResource>) {
        self.map.insert(name.into(), resource.into());
    }

    /// Esquece `name`.
    pub fn remove(&mut self, name: &str) -> Option<NamedGpuResource> {
        self.map.remove(name)
    }

    /// O recurso `name`.
    pub fn get(&self, name: &str) -> Option<&NamedGpuResource> {
        self.map.get(name)
    }

    /// Os nomes registrados.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.map.keys().map(String::as_str)
    }
}
