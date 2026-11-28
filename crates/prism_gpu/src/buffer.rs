//! `GpuBuffer<T>` (sobre o `ShaderBuffer` do Bevy), `GpuTexture` e o `SystemParam` `GpuAssets`.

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

/// Buffer de GPU tipado: um `Handle<ShaderBuffer>` cujo conteúdo é um array de `T`.
///
/// É só um handle: clonar é barato e as cópias apontam para o mesmo buffer. O buffer em si é um
/// asset `ShaderBuffer` do Bevy, então é recriado automaticamente depois de um recover do device
/// (com os dados, se tiver cópia na CPU; ver [`GpuBufferDesc::keep_cpu_copy`]).
pub struct GpuBuffer<T: GpuType> {
    handle: Handle<ShaderBuffer>,
    _m: PhantomData<fn() -> T>,
}

impl<T: GpuType> GpuBuffer<T> {
    /// Envolve um handle existente. O conteúdo do buffer tem de ser um array de `T`.
    pub fn from_handle(handle: Handle<ShaderBuffer>) -> Self {
        Self {
            handle,
            _m: PhantomData,
        }
    }

    /// O handle do `ShaderBuffer` subjacente.
    pub fn handle(&self) -> &Handle<ShaderBuffer> {
        &self.handle
    }

    /// O id do asset subjacente.
    pub fn id(&self) -> AssetId<ShaderBuffer> {
        self.handle.id()
    }

    /// Consome o `GpuBuffer` e devolve o handle.
    pub fn into_handle(self) -> Handle<ShaderBuffer> {
        self.handle
    }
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

/// Descrição completa de um [`GpuBuffer`], para [`GpuAssets::buffer_desc`].
#[derive(Clone, Debug)]
pub struct GpuBufferDesc<T: GpuType> {
    /// Dados iniciais. `None` cria um buffer de `len` elementos (zerado pelo wgpu).
    pub data: Option<Vec<T>>,
    /// Número de elementos quando `data` é `None` (ignorado quando há dados).
    pub len: u64,
    /// Usos do buffer. Padrão: `STORAGE | COPY_SRC | COPY_DST`. Junte `UNIFORM` para
    /// `var<uniform>` ou `INDIRECT` para dispatch indireto.
    pub usage: BufferUsages,
    /// Mantém uma cópia dos dados na CPU (`RenderAssetUsages::default()`, ou seja,
    /// `MAIN_WORLD | RENDER_WORLD`).
    ///
    /// Com cópia, [`GpuAssets::read`] e [`GpuAssets::write_range`] funcionam e o conteúdo volta
    /// depois de um recover do device. Sem cópia (`RENDER_WORLD`), os dados iniciais são enviados
    /// uma vez e descartados no main world, e o buffer volta **zerado** depois de um recover
    /// (phase-0 §3.4).
    ///
    /// Padrão: `true` quando há dados iniciais, `false` quando não há.
    pub keep_cpu_copy: bool,
    /// Rótulo do buffer para debuggers. Padrão: o nome do tipo `T`.
    pub label: Option<Cow<'static, str>>,
}

impl<T: GpuType> GpuBufferDesc<T> {
    /// Buffer com os dados dados (com cópia na CPU por padrão).
    pub fn from_data(data: Vec<T>) -> Self {
        Self {
            len: data.len() as u64,
            data: Some(data),
            usage: default_buffer_usage(),
            keep_cpu_copy: true,
            label: None,
        }
    }

    /// Buffer de `len` elementos sem dados iniciais (sem cópia na CPU por padrão).
    pub fn uninit(len: u64) -> Self {
        Self {
            data: None,
            len,
            usage: default_buffer_usage(),
            keep_cpu_copy: false,
            label: None,
        }
    }

    /// Substitui os usos do buffer.
    pub fn usage(mut self, usage: BufferUsages) -> Self {
        self.usage = usage;
        self
    }

    /// Acrescenta usos aos atuais (ex.: `BufferUsages::UNIFORM`).
    pub fn add_usage(mut self, usage: BufferUsages) -> Self {
        self.usage |= usage;
        self
    }

    /// Define se o buffer mantém cópia na CPU (ver [`Self::keep_cpu_copy`](GpuBufferDesc#structfield.keep_cpu_copy)).
    pub fn keep_cpu_copy(mut self, keep: bool) -> Self {
        self.keep_cpu_copy = keep;
        self
    }

    /// Define o rótulo do buffer.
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
            // Com cópia na CPU e sem dados: começa zerado na CPU para `read`/`write_range`.
            None if self.keep_cpu_copy => {
                ShaderBuffer::new(vec![T::zeroed(); self.len as usize], asset_usage)
            }
            None => {
                let mut sb = ShaderBuffer::with_size(self.len * T::SIZE, asset_usage);
                // Sem cópia na CPU: preserva o conteúdo da GPU num `resize`.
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

/// Textura de GPU (handle de `Image`) criada por [`GpuAssets::storage_texture_2d`]/`_3d`.
///
/// Tem `STORAGE_BINDING | TEXTURE_BINDING | COPY_SRC | COPY_DST`, então pode ser escrita por um
/// kernel e exibida num `Sprite`/material.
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

/// `SystemParam` para criar e editar recursos de GPU do Prism no main world.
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
    /// Cria um buffer com os dados dados, com cópia na CPU (`RenderAssetUsages::default()`).
    pub fn buffer<T: GpuType>(&mut self, data: Vec<T>) -> GpuBuffer<T> {
        self.buffer_desc(GpuBufferDesc::from_data(data))
    }

    /// Cria um buffer de `len` elementos só na GPU (`ShaderBufferData::Uninitialized`, zerado
    /// pelo wgpu, `RENDER_WORLD`).
    pub fn buffer_uninit<T: GpuType>(&mut self, len: u64) -> GpuBuffer<T> {
        self.buffer_desc(GpuBufferDesc::uninit(len))
    }

    /// Cria um buffer a partir de uma descrição completa.
    pub fn buffer_desc<T: GpuType>(&mut self, desc: GpuBufferDesc<T>) -> GpuBuffer<T> {
        let b = GpuBuffer::from_handle(self.buffers.add(desc.into_shader_buffer()));
        record_element::<T>(b.id());
        b
    }

    /// Cria um contador atômico (`array<atomic<u32>>` de 1 elemento, começa em 0).
    pub fn counter(&mut self) -> GpuBuffer<u32> {
        self.buffer(vec![0u32])
    }

    /// A cópia na CPU do conteúdo do buffer, se existir.
    ///
    /// Devolve `None` para buffers sem cópia na CPU. Não reflete o que a GPU escreveu: para isso
    /// use o readback (`commands.readback(&buf)` ou [`CpuMirror`](crate::CpuMirror)).
    pub fn read<T: GpuType>(&self, buffer: &GpuBuffer<T>) -> Option<&[T]> {
        self.buffers.get(buffer.id())?.cast_slice::<T>()
    }

    /// Escreve `data` a partir do elemento `offset` na cópia da CPU e reenvia o buffer.
    ///
    /// ⚠️ O buffer **inteiro** é reenviado a partir da cópia da CPU: o que a GPU escreveu nele é
    /// sobrescrito. Buffers sem cópia na CPU não podem ser escritos assim (um aviso é emitido).
    ///
    /// # Panics
    ///
    /// Se `offset + data.len()` passar do fim do buffer.
    pub fn write_range<T: GpuType>(&mut self, buffer: &GpuBuffer<T>, offset: u64, data: &[T]) {
        let Some(mut sb) = self.buffers.get_mut(buffer.id()) else {
            warn!(
                "GpuAssets::write_range: buffer {:?} não existe",
                buffer.id()
            );
            return;
        };
        let Some(slice) = sb.cast_slice_mut::<T>() else {
            warn!(
                "GpuAssets::write_range: o buffer {:?} não tem cópia na CPU (crie-o com keep_cpu_copy)",
                buffer.id()
            );
            return;
        };
        let start = offset as usize;
        let end = start + data.len();
        assert!(
            end <= slice.len(),
            "GpuAssets::write_range: intervalo {start}..{end} fora do buffer de {} elementos",
            slice.len()
        );
        slice[start..end].copy_from_slice(data);
    }

    /// Redimensiona o buffer para `len` elementos.
    ///
    /// Com cópia na CPU, os dados são truncados ou completados com zeros e reenviados. Sem cópia,
    /// o buffer da GPU é realocado e o conteúdo antigo é copiado (`copy_on_resize`).
    pub fn resize<T: GpuType>(&mut self, buffer: &GpuBuffer<T>, len: u64) {
        if let Some(mut sb) = self.buffers.get_mut(buffer.id()) {
            sb.resize(len * T::SIZE);
        }
    }

    /// Número de elementos do buffer (tamanho do buffer na GPU / `T::SIZE`).
    pub fn len<T: GpuType>(&self, buffer: &GpuBuffer<T>) -> Option<u64> {
        let sb = self.buffers.get(buffer.id())?;
        let bytes = match &sb.data {
            ShaderBufferData::Uninitialized(n) => *n,
            ShaderBufferData::Initialized { buffer_size, .. } => *buffer_size,
        };
        Some(bytes / T::SIZE)
    }

    /// Cria uma textura 2D de storage (zerada, só na GPU). `size` aceita `UVec2`, `(w, h)` ou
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

    /// Cria uma textura 3D de storage (zerada, só na GPU). `size` aceita `UVec3`, `(w, h, d)` ou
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

    /// Acesso direto aos `ShaderBuffer`s (escape hatch).
    pub fn shader_buffers(&mut self) -> &mut Assets<ShaderBuffer> {
        &mut self.buffers
    }

    /// Acesso direto às `Image`s (escape hatch).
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

/// O tipo do elemento de um buffer criado pelo [`GpuAssets`] (para quem só tem o id: o
/// inspector mostra a tabela do buffer por campo).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BufferElement {
    /// Nome curto do tipo Rust (`Blade`, `u32`).
    pub type_name: &'static str,
    /// Tipo WGSL do elemento (`Blade`, `vec4<f32>`).
    pub wgsl: Cow<'static, str>,
    /// Declarações WGSL dos structs usados (dependências primeiro; vazio para tipos básicos).
    pub definitions: String,
    /// Tamanho do elemento (stride do `array<T>`), em bytes.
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

/// O tipo do elemento do buffer `id`, se ele foi criado pelo [`GpuAssets`] (registro global do
/// processo: ids de buffers já liberados podem continuar aqui).
pub fn buffer_element(id: AssetId<ShaderBuffer>) -> Option<BufferElement> {
    ELEMENTS.lock().ok()?.get(&id).cloned()
}
