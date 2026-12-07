//! Image comparison and golden images (`docs/phase-3-design.md` §6).
//!
//! - [`ImageDiff`]: per-pixel difference between two RGBA8 images (max of the RGB channels; alpha
//!   is ignored), with a histogram.
//! - [`Tolerance`]: the criteria of the §6.3 table ([`Tolerance::PRISM_VS_STANDARD`], ...).
//! - [`GpuTestContext::assert_images_match`]: **differential** test (the main oracle).
//! - [`GpuTestContext::assert_golden`]: **file** test, against
//!   `<crate>/tests/golden/<adapter>/<name>.png`. Without a file, writes it and prints
//!   `SKIP (golden created)`; `PRISM_UPDATE_GOLDEN=1` rewrites; `PRISM_GOLDEN_STRICT=1` makes a
//!   missing file fail. On failure, the actual image and the difference (×16) go to
//!   `target/prism/golden/<adapter>/`.

use std::fmt;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;

use crate::GpuTestContext;

/// Environment variable that rewrites the golden images.
pub const UPDATE_GOLDEN_ENV: &str = "PRISM_UPDATE_GOLDEN";
/// Environment variable that makes a missing golden fail (CI).
pub const GOLDEN_STRICT_ENV: &str = "PRISM_GOLDEN_STRICT";

/// In-memory RGBA8 (sRGB) image, row by row, without padding.
#[derive(Clone, PartialEq, Eq)]
pub struct Rgba8Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub data: Vec<u8>,
}

impl fmt::Debug for Rgba8Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Rgba8Image({}x{})", self.width, self.height)
    }
}

impl Rgba8Image {
    /// Converts a Bevy [`Image`] (`Rgba8*` or `Bgra8*`, like a `Screenshot`'s).
    pub fn from_image(img: &Image) -> Self {
        let size = img.texture_descriptor.size;
        let (w, h) = (size.width, size.height);
        let data = img.data.as_ref().expect("image without CPU data");
        let format = img.texture_descriptor.format;
        let bgra = match format {
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
            other => panic!("image format not supported by golden: {other:?}"),
        };
        let row = (w * 4) as usize;
        assert!(data.len() >= row * h as usize, "image data too short");
        // Tolerates row padding (wgpu's 256-byte alignment).
        let stride = data.len() / h as usize;
        let mut out = Vec::with_capacity(row * h as usize);
        for y in 0..h as usize {
            let line = &data[y * stride..y * stride + row];
            if bgra {
                for p in line.as_chunks::<4>().0.iter() {
                    out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            } else {
                out.extend_from_slice(line);
            }
        }
        Self {
            width: w,
            height: h,
            data: out,
        }
    }

    /// Pixel `(x, y)` as `[r, g, b, a]`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }

    /// Reads an RGBA8 or RGB8 PNG.
    pub fn load_png(path: &Path) -> std::io::Result<Self> {
        let file = std::io::BufReader::new(std::fs::File::open(path)?);
        let decoder = png::Decoder::new(file);
        let mut reader = decoder.read_info().map_err(std::io::Error::other)?;
        let mut buf = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| std::io::Error::other("PNG too large"))?
        ];
        let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
        buf.truncate(info.buffer_size());
        if info.bit_depth != png::BitDepth::Eight {
            return Err(std::io::Error::other("PNG without 8 bits per channel"));
        }
        let data = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            other => return Err(std::io::Error::other(format!("PNG {other:?}"))),
        };
        Ok(Self {
            width: info.width,
            height: info.height,
            data,
        })
    }

    /// Writes as an RGBA8 PNG (creates the directories).
    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut enc = png::Encoder::new(file, self.width, self.height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::High);
        let mut writer = enc.write_header().map_err(std::io::Error::other)?;
        writer
            .write_image_data(&self.data)
            .map_err(std::io::Error::other)?;
        writer.finish().map_err(std::io::Error::other)
    }
}

/// Tolerance of an image comparison (`docs/phase-3-design.md` §6.3). A pixel's difference is the
/// max of `|a - b|` over the RGB channels (0–255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tolerance {
    /// All pixels equal.
    Exact,
    /// Max difference `≤ max` **and** mean difference `≤ mean`.
    MaxDiff {
        /// Max difference per pixel.
        max: u8,
        /// Mean difference (over all pixels).
        mean: f32,
    },
    /// At most `max_fraction` of the pixels with difference `> threshold`.
    Outliers {
        /// Per-pixel threshold.
        threshold: u8,
        /// Max fraction (0–1) above the threshold.
        max_fraction: f32,
    },
    /// `Outliers { threshold: 8, max_fraction: p }`.
    Perceptual(f32),
}

impl Tolerance {
    /// Prism vs `StandardMaterial` (forward, MSAA, OIT, masked).
    pub const PRISM_VS_STANDARD: Self = Self::MaxDiff { max: 3, mean: 0.05 };
    /// Prism vs `StandardMaterial`, deferred.
    pub const PRISM_VS_STANDARD_DEFERRED: Self = Self::MaxDiff { max: 1, mean: 0.01 };
    /// Prism forward vs Prism deferred (prism-aov.6's criterion).
    pub const FORWARD_VS_DEFERRED: Self = Self::Outliers {
        threshold: 8,
        max_fraction: 0.005,
    };
    /// File golden, same machine.
    pub const GOLDEN_FILE: Self = Self::MaxDiff { max: 2, mean: 0.02 };
    /// Minimum fraction of pixels with difference `> 8` for a **control** to count as different.
    pub const CONTROL_MIN_FRACTION_OVER_8: f32 = 0.01;
    /// A frame with an **effect** (the particle pipeline), run against run: the pipeline is not
    /// bit-deterministic (probably the order of its atomics), so the same scene differs by at most
    /// 3/255 on a few thousand pixels of a 960 by 600 frame (the Studio's spike g measured 2 to
    /// 3/255 on 6,000 to 7,000 pixels; `prism_vfx`'s `renderers` test measures it here). Use it for
    /// the check of a scene that has an effect, and for no other: [`Tolerance::GOLDEN_FILE`] stays
    /// `max: 2`.
    pub const VFX_RUN_TO_RUN: Self = Self::MaxDiff { max: 3, mean: 0.05 };

    /// `self`, loosened to the effect tolerance where that is looser: what a check does for a scene
    /// that has an effect, whatever it would have asked for without one (`Exact` becomes
    /// [`Tolerance::VFX_RUN_TO_RUN`]; a `MaxDiff` takes the larger of each limit; the outlier
    /// forms already count noise and stay as they are).
    pub fn with_vfx(self) -> Self {
        let Self::MaxDiff {
            max: vmax,
            mean: vmean,
        } = Self::VFX_RUN_TO_RUN
        else {
            return self;
        };
        match self {
            Self::Exact => Self::VFX_RUN_TO_RUN,
            Self::MaxDiff { max, mean } => Self::MaxDiff {
                max: max.max(vmax),
                mean: mean.max(vmean),
            },
            other => other,
        }
    }
}

/// Result of an image comparison.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDiff {
    /// Max difference per pixel.
    pub max: u8,
    /// Mean difference per pixel.
    pub mean: f32,
    /// Pixels with difference `> 2`.
    pub over_2: u32,
    /// Pixels with difference `> 8`.
    pub over_8: u32,
    /// Total pixels.
    pub total: u32,
    histogram: Box<[u32; 256]>,
    diff: Vec<u8>,
    width: u32,
    height: u32,
}

impl ImageDiff {
    /// Compares `a` with `b` (same size).
    pub fn compute(a: &Rgba8Image, b: &Rgba8Image) -> Self {
        assert_eq!(
            (a.width, a.height),
            (b.width, b.height),
            "images of different sizes"
        );
        let mut histogram = Box::new([0u32; 256]);
        let mut diff = Vec::with_capacity(a.data.len() / 4);
        let (mut max, mut sum) = (0u8, 0u64);
        for (pa, pb) in a
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.data.as_chunks::<4>().0.iter())
        {
            let d = (0..3).map(|i| pa[i].abs_diff(pb[i])).max().unwrap_or(0);
            histogram[d as usize] += 1;
            max = max.max(d);
            sum += d as u64;
            diff.push(d);
        }
        let total = diff.len() as u32;
        let mut out = Self {
            max,
            mean: if total == 0 {
                0.0
            } else {
                (sum as f64 / total as f64) as f32
            },
            over_2: 0,
            over_8: 0,
            total,
            histogram,
            diff,
            width: a.width,
            height: a.height,
        };
        out.over_2 = out.over(2);
        out.over_8 = out.over(8);
        out
    }

    /// Pixels with difference `> threshold`.
    pub fn over(&self, threshold: u8) -> u32 {
        self.histogram[threshold as usize + 1..].iter().sum()
    }

    /// Fraction (0–1) of pixels with difference `> threshold`.
    pub fn fraction_over(&self, threshold: u8) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.over(threshold) as f32 / self.total as f32
        }
    }

    /// `true` if the difference fits within `tol`.
    pub fn passes(&self, tol: Tolerance) -> bool {
        match tol {
            Tolerance::Exact => self.max == 0,
            Tolerance::MaxDiff { max, mean } => self.max <= max && self.mean <= mean,
            Tolerance::Outliers {
                threshold,
                max_fraction,
            } => self.fraction_over(threshold) <= max_fraction,
            Tolerance::Perceptual(p) => self.fraction_over(8) <= p,
        }
    }

    /// `true` if the images differ enough for a **control** (§6.3: `over_8 ≥ 1 %`).
    pub fn differs(&self) -> bool {
        self.fraction_over(8) >= Tolerance::CONTROL_MIN_FRACTION_OVER_8
    }

    /// Difference image amplified ×16 (gray), for debugging.
    pub fn diff_image(&self) -> Rgba8Image {
        let data = self
            .diff
            .iter()
            .flat_map(|&d| {
                let a = d.saturating_mul(16);
                [a, a, a, 255]
            })
            .collect();
        Rgba8Image {
            width: self.width,
            height: self.height,
            data,
        }
    }
}

impl fmt::Display for ImageDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pct = |n: u32| 100.0 * n as f64 / self.total.max(1) as f64;
        write!(
            f,
            "max={}/255 mean={:.4} px>2={} ({:.3}%) px>8={} ({:.3}%)",
            self.max,
            self.mean,
            self.over_2,
            pct(self.over_2),
            self.over_8,
            pct(self.over_8)
        )
    }
}

/// Slug of an adapter name: `"Apple M4 Pro (Metal)"` → `"apple_m4_pro_metal"`.
pub fn adapter_slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

/// Golden image directory of the crate under test: `<CARGO_MANIFEST_DIR>/tests/golden/<adapter>`.
pub fn golden_dir(adapter: &str) -> PathBuf {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    manifest
        .join("tests")
        .join("golden")
        .join(adapter_slug(adapter))
}

/// Failure image directory: `target/prism/golden/<adapter>`.
fn failure_dir(adapter: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            // crates/<crate> → workspace root.
            manifest.join("../../target")
        });
    target
        .join("prism")
        .join("golden")
        .join(adapter_slug(adapter))
}

impl GpuTestContext {
    /// Compares `a` with `b` and panics (writing the images to `target/prism/golden/`) if the
    /// difference does not fit within `tol`. Returns the measured difference.
    pub fn assert_images_match(
        &self,
        name: &str,
        a: &Rgba8Image,
        b: &Rgba8Image,
        tol: Tolerance,
    ) -> ImageDiff {
        let diff = ImageDiff::compute(a, b);
        println!("diff {name}: {diff}");
        if !diff.passes(tol) {
            let dir = failure_dir(self.adapter_name());
            let _ = a.save_png(&dir.join(format!("{name}.a.png")));
            let _ = b.save_png(&dir.join(format!("{name}.b.png")));
            let _ = diff
                .diff_image()
                .save_png(&dir.join(format!("{name}.diff.png")));
            panic!(
                "{name}: images differ beyond {tol:?}: {diff} (images in {})",
                dir.display()
            );
        }
        diff
    }

    /// Requires `a` and `b` to **differ** (control of a differential test, §6.2): at least 1 %
    /// of the pixels with difference `> 8`.
    pub fn assert_images_differ(&self, name: &str, a: &Rgba8Image, b: &Rgba8Image) -> ImageDiff {
        let diff = ImageDiff::compute(a, b);
        println!("control {name}: {diff}");
        assert!(
            diff.differs(),
            "{name}: the control should differ (≥ 1 % of pixels > 8), but {diff}"
        );
        diff
    }

    /// Compares `img` with the golden `<crate>/tests/golden/<adapter>/<name>.png`. See the
    /// [module](self) for the environment variables.
    pub fn assert_golden(&self, name: &str, img: &Rgba8Image, tol: Tolerance) -> Option<ImageDiff> {
        let path = golden_dir(self.adapter_name()).join(format!("{name}.png"));
        if env_flag(UPDATE_GOLDEN_ENV) || !path.exists() {
            assert!(
                path.exists() || !env_flag(GOLDEN_STRICT_ENV),
                "missing golden: {} ({GOLDEN_STRICT_ENV}=1)",
                path.display()
            );
            img.save_png(&path)
                .unwrap_or_else(|e| panic!("could not write {}: {e}", path.display()));
            println!("SKIP (golden created) {}", path.display());
            return None;
        }
        let golden = Rgba8Image::load_png(&path)
            .unwrap_or_else(|e| panic!("could not read {}: {e}", path.display()));
        let diff = ImageDiff::compute(&golden, img);
        println!("golden {name}: {diff}");
        if !diff.passes(tol) {
            let dir = failure_dir(self.adapter_name());
            let _ = img.save_png(&dir.join(format!("{name}.actual.png")));
            let _ = diff
                .diff_image()
                .save_png(&dir.join(format!("{name}.diff.png")));
            panic!(
                "golden {name}: difference beyond {tol:?}: {diff} (actual and difference in {}; \
                 {UPDATE_GOLDEN_ENV}=1 rewrites)",
                dir.display()
            );
        }
        Some(diff)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(px: &[[u8; 4]]) -> Rgba8Image {
        Rgba8Image {
            width: px.len() as u32,
            height: 1,
            data: px.iter().flatten().copied().collect(),
        }
    }

    #[test]
    fn diff_and_tolerances() {
        let a = img(&[
            [10, 10, 10, 255],
            [0, 0, 0, 255],
            [100, 0, 0, 255],
            [5, 5, 5, 0],
        ]);
        let b = img(&[
            [10, 10, 10, 255],
            [3, 0, 0, 255],
            [100, 20, 0, 255],
            [5, 5, 5, 255],
        ]);
        let d = ImageDiff::compute(&a, &b);
        assert_eq!((d.max, d.over_2, d.over_8, d.total), (20, 2, 1, 4));
        assert!((d.mean - 23.0 / 4.0).abs() < 1e-6);
        assert!(!d.passes(Tolerance::Exact));
        assert!(d.passes(Tolerance::MaxDiff { max: 20, mean: 6.0 }));
        assert!(!d.passes(Tolerance::MaxDiff { max: 19, mean: 6.0 }));
        assert!(d.passes(Tolerance::Outliers {
            threshold: 8,
            max_fraction: 0.25
        }));
        assert!(!d.passes(Tolerance::Perceptual(0.2)));
        assert!(d.differs());
        assert!(ImageDiff::compute(&a, &a).passes(Tolerance::Exact));
    }

    #[test]
    fn the_effect_tolerance_loosens_only_what_is_tighter() {
        let vfx = Tolerance::VFX_RUN_TO_RUN;
        assert_eq!(Tolerance::Exact.with_vfx(), vfx);
        assert_eq!(Tolerance::GOLDEN_FILE.with_vfx(), vfx);
        // Already looser: kept (the UI goldens and the like are not touched).
        let loose = Tolerance::MaxDiff { max: 28, mean: 0.6 };
        assert_eq!(loose.with_vfx(), loose);
        assert_eq!(
            Tolerance::MaxDiff { max: 1, mean: 0.5 }.with_vfx(),
            Tolerance::MaxDiff { max: 3, mean: 0.5 }
        );
        assert_eq!(
            Tolerance::FORWARD_VS_DEFERRED.with_vfx(),
            Tolerance::FORWARD_VS_DEFERRED
        );
        // And the default of the goldens is what it was.
        assert_eq!(
            Tolerance::GOLDEN_FILE,
            Tolerance::MaxDiff { max: 2, mean: 0.02 }
        );
        // 3/255 passes the effect tolerance and not the file one.
        let a = img(&[[10, 10, 10, 255]; 1000]);
        let mut px = [[10, 10, 10, 255]; 1000];
        px[0] = [13, 10, 10, 255];
        let b = img(&px);
        let d = ImageDiff::compute(&a, &b);
        assert!(d.passes(vfx));
        assert!(!d.passes(Tolerance::GOLDEN_FILE));
    }

    #[test]
    fn png_roundtrip() {
        let a = img(&[[1, 2, 3, 255], [250, 128, 0, 7]]);
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/prism/test_png/a.png");
        a.save_png(&p).unwrap();
        assert_eq!(Rgba8Image::load_png(&p).unwrap(), a);
    }

    #[test]
    fn slug() {
        assert_eq!(adapter_slug("Apple M4 Pro (Metal)"), "apple_m4_pro_metal");
        assert_eq!(
            adapter_slug("  llvmpipe (LLVM 15.0.7, 256 bits)"),
            "llvmpipe_llvm_15_0_7_256_bits"
        );
    }
}
