//! Image operations: [`GaussianBlur`] (separable, two passes), [`GenerateMips`] (2×2 average,
//! level by level) and [`JumpFlood`] (2D distance field from seeds).
//!
//! The inputs are read as `texture_2d<f32>` (`textureLoad`, no sampler: any filterable float
//! format) and the outputs are storage textures. The output format goes into the kernel (the
//! generated WESL module declares `texture_storage_2d<format, write>`), so the image
//! algorithms take the format ([`StdImageFormat`]).

use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::{DoubleAssetsExt, DoubleBuffer, DoubleTexture, GpuAlgorithm, GpuCommands};
use prism_gpu::{GpuAssets, GpuTexture};

use crate::kernels::{
    StdBlurRgba8, StdBlurRgba16f, StdBlurRgba32f, StdDownRgba8, StdDownRgba16f, StdDownRgba32f,
    StdJfaFinal, StdJfaInit, StdJfaStep,
};
use crate::register_core;

/// Storage texture formats accepted by the image operations.
///
/// `Rgba32Float` can only be read (filterable `texture_2d<f32>`) with the device's
/// `FLOAT32_FILTERABLE` feature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StdImageFormat {
    /// `rgba8unorm`.
    Rgba8Unorm,
    /// `rgba16float` (default).
    #[default]
    Rgba16Float,
    /// `rgba32float`.
    Rgba32Float,
}

impl StdImageFormat {
    /// The wgpu `TextureFormat`.
    pub fn texture_format(self) -> TextureFormat {
        match self {
            Self::Rgba8Unorm => TextureFormat::Rgba8Unorm,
            Self::Rgba16Float => TextureFormat::Rgba16Float,
            Self::Rgba32Float => TextureFormat::Rgba32Float,
        }
    }

    /// The corresponding format, if it is one of the accepted ones.
    pub fn from_texture_format(format: TextureFormat) -> Option<Self> {
        match format {
            TextureFormat::Rgba8Unorm => Some(Self::Rgba8Unorm),
            TextureFormat::Rgba16Float => Some(Self::Rgba16Float),
            TextureFormat::Rgba32Float => Some(Self::Rgba32Float),
            _ => None,
        }
    }
}

/// Radius (in pixels) of the Gaussian kernel for `sigma`: `ceil(3σ)`, at most 64.
pub fn gaussian_radius(sigma: f32) -> u32 {
    ((3.0 * sigma).ceil() as u32).clamp(1, 64)
}

/// In-place separable Gaussian blur on the front of a [`DoubleTexture`]: horizontal pass
/// front → back, vertical pass back → front. The result ends up in the texture that was the
/// front at record time (both must have the same size and format).
///
/// Normalized `exp(-k²/2σ²)` weights, radius [`gaussian_radius`], repeated edges (clamp).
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
    /// Blur of `sigma` pixels on the front of `image` (default format `Rgba16Float`).
    pub fn new(image: &DoubleTexture, sigma: f32) -> Self {
        Self::with_scratch(image.front(), image.back(), sigma)
    }

    /// In-place blur of `image` using `scratch` (same size and format) as the intermediate.
    pub fn with_scratch(image: &GpuTexture, scratch: &GpuTexture, sigma: f32) -> Self {
        Self {
            image: image.clone(),
            scratch: scratch.clone(),
            sigma: sigma.max(1e-3),
            format: StdImageFormat::default(),
        }
    }

    /// Format of the textures (default `Rgba16Float`).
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

/// A mip chain in separate textures: level 0 is the user's image, the others are storage
/// textures created here (each half the size of the previous one, rounded down, at least 1).
///
/// Prism does not yet bind a single mip level of an `Image` as a storage texture (only the
/// whole view), so the levels are images of their own; see `docs/phase-2-design.md`, wave 3.
#[derive(Clone, Debug)]
pub struct MipChain {
    levels: Vec<GpuTexture>,
    sizes: Vec<UVec2>,
    format: StdImageFormat,
}

impl MipChain {
    /// Chain with `levels` levels (including level 0, `base` of size `size`); `levels = 0`
    /// creates the full chain (down to 1×1).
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

    /// Number of levels.
    pub fn len(&self) -> usize {
        self.levels.len()
    }

    /// `true` if the chain has no levels (never: level 0 always exists).
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// Texture of level `i`.
    pub fn level(&self, i: usize) -> &GpuTexture {
        &self.levels[i]
    }

    /// Size of level `i`.
    pub fn size(&self, i: usize) -> UVec2 {
        self.sizes[i]
    }

    /// Format of levels 1..
    pub fn format(&self) -> StdImageFormat {
        self.format
    }
}

/// Generates levels 1.. of a [`MipChain`] from level 0 (2×2 average; odd edges repeat the
/// last texel).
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
    /// Generates the mips of `chain`.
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

/// Temporaries of [`JumpFlood`] for images of `size`: two coordinate buffers
/// (`u32` per pixel, `x | y << 16`).
#[derive(Clone, Debug)]
pub struct JfaScratch {
    coords: DoubleBuffer<u32>,
    size: UVec2,
}

impl JfaScratch {
    /// Temporaries for images of `size` (up to 65535 × 65535).
    pub fn new(assets: &mut GpuAssets, size: UVec2) -> Self {
        let size = size.max(UVec2::ONE);
        Self {
            coords: assets.double_buffer_uninit::<u32>(u64::from(size.x) * u64::from(size.y)),
            size,
        }
    }

    /// Size of the images.
    pub fn size(&self) -> UVec2 {
        self.size
    }
}

/// 2D distance field by jump flooding: `sdf_out` (storage `r32float`) receives, at each
/// pixel, the Euclidean distance (in pixels, between centers) to the nearest seed pixel.
/// Seeds are the pixels of `seeds` with red channel > 0.5.
///
/// Steps of range `2^(k-1) .. 1` plus one extra step of 1 (JFA+1); the error relative to
/// brute force is rare and small (≤ 1 px in the tests). With no seeds at all, the output is
/// [`Self::empty_distance`] (default `+∞`).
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
    /// Distances to the seeds of `seeds` into `sdf_out` (both with the size of `scratch`).
    pub fn new(seeds: &GpuTexture, sdf_out: &GpuTexture, scratch: &JfaScratch) -> Self {
        Self {
            seeds: seeds.clone(),
            out: sdf_out.clone(),
            scratch: scratch.clone(),
            empty: f32::INFINITY,
        }
    }

    /// Value written when the image has no seeds (default `+∞`).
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
