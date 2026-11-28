//! Operações de imagem: [`GaussianBlur`] (separável, dois passes), [`GenerateMips`] (média
//! 2×2 nível a nível) e [`JumpFlood`] (campo de distância 2D a partir de sementes).
//!
//! As entradas são lidas como `texture_2d<f32>` (`textureLoad`, sem sampler: qualquer formato
//! float filtrável) e as saídas são storage textures. O formato da saída entra no kernel (o
//! módulo WESL gerado declara `texture_storage_2d<formato, write>`), então os algoritmos de
//! imagem recebem o formato ([`StdImageFormat`]).

use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::{DoubleAssetsExt, DoubleBuffer, DoubleTexture, GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuAssets, GpuTexture};

use crate::kernels::{
    StdBlurRgba8, StdBlurRgba16f, StdBlurRgba32f, StdDownRgba8, StdDownRgba16f, StdDownRgba32f,
    StdJfaFinal, StdJfaInit, StdJfaStep,
};
use crate::register_core;

/// Formatos de storage texture aceitos pelas operações de imagem.
///
/// `Rgba32Float` só pode ser lido (`texture_2d<f32>` filtrável) com a feature
/// `FLOAT32_FILTERABLE` do device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StdImageFormat {
    /// `rgba8unorm`.
    Rgba8Unorm,
    /// `rgba16float` (padrão).
    #[default]
    Rgba16Float,
    /// `rgba32float`.
    Rgba32Float,
}

impl StdImageFormat {
    /// O `TextureFormat` do wgpu.
    pub fn texture_format(self) -> TextureFormat {
        match self {
            Self::Rgba8Unorm => TextureFormat::Rgba8Unorm,
            Self::Rgba16Float => TextureFormat::Rgba16Float,
            Self::Rgba32Float => TextureFormat::Rgba32Float,
        }
    }

    /// O formato correspondente, se for um dos aceitos.
    pub fn from_texture_format(format: TextureFormat) -> Option<Self> {
        match format {
            TextureFormat::Rgba8Unorm => Some(Self::Rgba8Unorm),
            TextureFormat::Rgba16Float => Some(Self::Rgba16Float),
            TextureFormat::Rgba32Float => Some(Self::Rgba32Float),
            _ => None,
        }
    }
}

/// Raio (em pixels) do kernel gaussiano para `sigma`: `ceil(3σ)`, no máximo 64.
pub fn gaussian_radius(sigma: f32) -> u32 {
    ((3.0 * sigma).ceil() as u32).clamp(1, 64)
}

/// Blur gaussiano separável no lugar, sobre a frente de uma [`DoubleTexture`]: passe
/// horizontal frente → trás, passe vertical trás → frente. O resultado fica na textura que era
/// a frente na hora da gravação (as duas têm de ter o mesmo tamanho e formato).
///
/// Pesos `exp(-k²/2σ²)` normalizados, raio [`gaussian_radius`], bordas repetidas (clamp).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # #[derive(Resource)] struct Img(DoubleTexture);
/// fn blur(mut gpu: GpuCommands, img: Res<Img>) {
///     gpu.run(prism_std::image::GaussianBlur::new(&img.0, 4.0));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct GaussianBlur {
    image: GpuTexture,
    scratch: GpuTexture,
    sigma: f32,
    format: StdImageFormat,
}

impl GaussianBlur {
    /// Blur de `sigma` pixels na frente de `image` (formato padrão `Rgba16Float`).
    pub fn new(image: &DoubleTexture, sigma: f32) -> Self {
        Self::with_scratch(image.front(), image.back(), sigma)
    }

    /// Blur de `image` no lugar usando `scratch` (mesmo tamanho e formato) como intermediária.
    pub fn with_scratch(image: &GpuTexture, scratch: &GpuTexture, sigma: f32) -> Self {
        Self {
            image: image.clone(),
            scratch: scratch.clone(),
            sigma: sigma.max(1e-3),
            format: StdImageFormat::default(),
        }
    }

    /// Formato das texturas (padrão `Rgba16Float`).
    pub fn format(mut self, format: StdImageFormat) -> Self {
        self.format = format;
        self
    }
}

impl GpuAlgorithm for GaussianBlur {
    fn record(self, gpu: &mut GpuCommands) {
        let r = gaussian_radius(self.sigma) as f32;
        let passes = [
            (
                &self.image,
                &self.scratch,
                Vec4::new(self.sigma, r, 1.0, 0.0),
                "h",
            ),
            (
                &self.scratch,
                &self.image,
                Vec4::new(self.sigma, r, 0.0, 1.0),
                "v",
            ),
        ];
        for (src, dst, p, name) in passes {
            let (src, dst) = (src.clone(), dst.clone());
            let label = format!("prism_std::blur/{name}");
            let b = match self.format {
                StdImageFormat::Rgba8Unorm => gpu.dispatch(StdBlurRgba8 { src, dst, p }),
                StdImageFormat::Rgba16Float => gpu.dispatch(StdBlurRgba16f { src, dst, p }),
                StdImageFormat::Rgba32Float => gpu.dispatch(StdBlurRgba32f { src, dst, p }),
            };
            b.per_pixel(&self.image).label(label);
        }
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}

/// Uma cadeia de mips em texturas separadas: o nível 0 é a imagem do usuário, os outros são
/// storage textures criadas aqui (cada uma com metade do tamanho da anterior, arredondado para
/// baixo, no mínimo 1).
///
/// O Prism ainda não liga um nível de mip de uma `Image` como storage texture (só a view
/// inteira), então os níveis são imagens próprias; ver `docs/phase-2-design.md`, leva 3.
#[derive(Clone, Debug)]
pub struct MipChain {
    levels: Vec<GpuTexture>,
    sizes: Vec<UVec2>,
    format: StdImageFormat,
}

impl MipChain {
    /// Cadeia com `levels` níveis (incluindo o 0, `base` de tamanho `size`); `levels = 0` cria a
    /// cadeia completa (até 1×1).
    pub fn new(
        assets: &mut GpuAssets,
        base: &GpuTexture,
        size: UVec2,
        format: StdImageFormat,
        levels: u32,
    ) -> Self {
        let full = 32 - size.x.max(size.y).max(1).leading_zeros();
        let levels = if levels == 0 { full } else { levels.min(full) };
        let mut textures = vec![base.clone()];
        let mut sizes = vec![size];
        let mut s = size;
        for _ in 1..levels {
            s = (s / 2).max(UVec2::ONE);
            textures.push(assets.storage_texture_2d(s, format.texture_format()));
            sizes.push(s);
        }
        Self {
            levels: textures,
            sizes,
            format,
        }
    }

    /// Número de níveis.
    pub fn len(&self) -> usize {
        self.levels.len()
    }

    /// `true` se a cadeia não tem níveis (nunca: o nível 0 sempre existe).
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// Textura do nível `i`.
    pub fn level(&self, i: usize) -> &GpuTexture {
        &self.levels[i]
    }

    /// Tamanho do nível `i`.
    pub fn size(&self, i: usize) -> UVec2 {
        self.sizes[i]
    }

    /// Formato dos níveis 1..
    pub fn format(&self) -> StdImageFormat {
        self.format
    }
}

/// Gera os níveis 1.. de uma [`MipChain`] a partir do nível 0 (média 2×2; bordas ímpares
/// repetem o último texel).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # #[derive(Resource)] struct Mips(prism_std::image::MipChain);
/// fn mips(mut gpu: GpuCommands, m: Res<Mips>) {
///     gpu.run(prism_std::image::GenerateMips::new(&m.0));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct GenerateMips {
    chain: MipChain,
}

impl GenerateMips {
    /// Gera os mips de `chain`.
    pub fn new(chain: &MipChain) -> Self {
        Self {
            chain: chain.clone(),
        }
    }
}

impl GpuAlgorithm for GenerateMips {
    fn record(self, gpu: &mut GpuCommands) {
        for i in 1..self.chain.len() {
            let src = self.chain.levels[i - 1].clone();
            let dst = self.chain.levels[i].clone();
            let label = format!("prism_std::mips/{i}");
            let b = match self.chain.format {
                StdImageFormat::Rgba8Unorm => gpu.dispatch(StdDownRgba8 {
                    src,
                    dst: dst.clone(),
                }),
                StdImageFormat::Rgba16Float => gpu.dispatch(StdDownRgba16f {
                    src,
                    dst: dst.clone(),
                }),
                StdImageFormat::Rgba32Float => gpu.dispatch(StdDownRgba32f {
                    src,
                    dst: dst.clone(),
                }),
            };
            b.per_pixel(&dst).label(label);
        }
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}

/// Temporários do [`JumpFlood`] para imagens de `size`: dois buffers de coordenadas
/// (`u32` por pixel, `x | y << 16`).
#[derive(Clone, Debug)]
pub struct JfaScratch {
    coords: DoubleBuffer<u32>,
    size: UVec2,
}

impl JfaScratch {
    /// Temporários para imagens de `size` (até 65535 × 65535).
    pub fn new(assets: &mut GpuAssets, size: UVec2) -> Self {
        let size = size.max(UVec2::ONE);
        Self {
            coords: assets.double_buffer_uninit::<u32>(u64::from(size.x) * u64::from(size.y)),
            size,
        }
    }

    /// Tamanho das imagens.
    pub fn size(&self) -> UVec2 {
        self.size
    }
}

/// Campo de distância 2D por jump flooding: `sdf_out` (storage `r32float`) recebe, em cada
/// pixel, a distância euclidiana (em pixels, entre centros) até o pixel semente mais próximo.
/// Sementes são os pixels de `seeds` com canal vermelho > 0,5.
///
/// Passos de alcance `2^(k-1) .. 1` mais um passo extra de 1 (JFA+1); o erro em relação à
/// força bruta é raro e pequeno (≤ 1 px nos testes). Sem nenhuma semente, a saída é
/// [`Self::empty_distance`] (padrão `+∞`).
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_compute::prelude::*;
/// # use prism_gpu::GpuTexture;
/// # use prism_std::image::JfaScratch;
/// # #[derive(Resource)] struct Sdf { seeds: GpuTexture, out: GpuTexture, scratch: JfaScratch }
/// fn sdf(mut gpu: GpuCommands, s: Res<Sdf>) {
///     gpu.run(prism_std::image::JumpFlood::new(&s.seeds, &s.out, &s.scratch));
/// }
/// ```
#[derive(Clone, Debug)]
pub struct JumpFlood {
    seeds: GpuTexture,
    out: GpuTexture,
    scratch: JfaScratch,
    empty: f32,
}

impl JumpFlood {
    /// Distâncias das sementes de `seeds` para `sdf_out` (os dois com o tamanho do `scratch`).
    pub fn new(seeds: &GpuTexture, sdf_out: &GpuTexture, scratch: &JfaScratch) -> Self {
        Self {
            seeds: seeds.clone(),
            out: sdf_out.clone(),
            scratch: scratch.clone(),
            empty: f32::INFINITY,
        }
    }

    /// Valor escrito quando a imagem não tem sementes (padrão `+∞`).
    pub fn empty_distance(mut self, d: f32) -> Self {
        self.empty = d;
        self
    }
}

impl GpuAlgorithm for JumpFlood {
    fn record(self, gpu: &mut GpuCommands) {
        let size = self.scratch.size;
        let coords = self.scratch.coords.clone();
        gpu.dispatch(StdJfaInit {
            seeds: self.seeds.clone(),
            coords: coords.clone(),
        })
        .per_pixel(&self.seeds)
        .label("prism_std::jfa/init");
        let mut k = size.x.max(size.y).next_power_of_two() / 2;
        let mut steps = Vec::new();
        while k >= 1 {
            steps.push(k);
            k /= 2;
        }
        steps.push(1);
        for k in steps {
            gpu.dispatch(StdJfaStep {
                coords: coords.clone(),
                p: UVec4::new(k, size.x, size.y, 0),
            })
            .threads_3d(size.extend(1))
            .label("prism_std::jfa/step");
        }
        gpu.dispatch(StdJfaFinal {
            coords,
            out: self.out.clone(),
            p: Vec4::new(self.empty, 0.0, 0.0, 0.0),
        })
        .per_pixel(&self.out)
        .label("prism_std::jfa/final");
    }

    fn register(app: &mut App) {
        register_core(app);
    }
}
