//! Comparação de imagens e golden images (`docs/phase-3-design.md` §6).
//!
//! - [`ImageDiff`]: diferença por pixel entre duas imagens RGBA8 (máximo dos canais RGB; o
//!   alpha é ignorado), com histograma.
//! - [`Tolerance`]: os critérios da tabela §6.3 ([`Tolerance::PRISM_VS_STANDARD`], ...).
//! - [`GpuTestContext::assert_images_match`]: teste **diferencial** (oráculo principal).
//! - [`GpuTestContext::assert_golden`]: teste **de arquivo**, contra
//!   `<crate>/tests/golden/<adapter>/<nome>.png`. Sem arquivo, grava e imprime
//!   `SKIP (golden criado)`; `PRISM_UPDATE_GOLDEN=1` regrava; `PRISM_GOLDEN_STRICT=1` faz o
//!   arquivo ausente falhar. Em caso de falha, a imagem obtida e a diferença (×16) vão para
//!   `target/prism/golden/<adapter>/`.

use std::fmt;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;

use crate::GpuTestContext;

/// Variável de ambiente que regrava os golden images.
pub const UPDATE_GOLDEN_ENV: &str = "PRISM_UPDATE_GOLDEN";
/// Variável de ambiente que faz um golden ausente falhar (CI).
pub const GOLDEN_STRICT_ENV: &str = "PRISM_GOLDEN_STRICT";

/// Imagem RGBA8 (sRGB) em memória, linha a linha, sem padding.
#[derive(Clone, PartialEq, Eq)]
pub struct Rgba8Image {
    /// Largura em pixels.
    pub width: u32,
    /// Altura em pixels.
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
    /// Converte um [`Image`] do Bevy (`Rgba8*` ou `Bgra8*`, como o de um `Screenshot`).
    pub fn from_image(img: &Image) -> Self {
        let size = img.texture_descriptor.size;
        let (w, h) = (size.width, size.height);
        let data = img.data.as_ref().expect("imagem sem dados na CPU");
        let format = img.texture_descriptor.format;
        let bgra = match format {
            TextureFormat::Rgba8Unorm | TextureFormat::Rgba8UnormSrgb => false,
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb => true,
            other => panic!("formato de imagem não suportado no golden: {other:?}"),
        };
        let row = (w * 4) as usize;
        assert!(data.len() >= row * h as usize, "imagem com dados curtos");
        // Tolera padding de linha (alinhamento de 256 bytes do wgpu).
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

    /// Pixel `(x, y)` como `[r, g, b, a]`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }

    /// Lê um PNG RGBA8 ou RGB8.
    pub fn load_png(path: &Path) -> std::io::Result<Self> {
        let file = std::io::BufReader::new(std::fs::File::open(path)?);
        let decoder = png::Decoder::new(file);
        let mut reader = decoder.read_info().map_err(std::io::Error::other)?;
        let mut buf = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or_else(|| std::io::Error::other("PNG grande demais"))?
        ];
        let info = reader.next_frame(&mut buf).map_err(std::io::Error::other)?;
        buf.truncate(info.buffer_size());
        if info.bit_depth != png::BitDepth::Eight {
            return Err(std::io::Error::other("PNG sem 8 bits por canal"));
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

    /// Grava como PNG RGBA8 (cria os diretórios).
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

/// Tolerância de uma comparação de imagens (`docs/phase-3-design.md` §6.3). A diferença de um
/// pixel é o máximo de `|a - b|` nos canais RGB (0–255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tolerance {
    /// Todos os pixels iguais.
    Exact,
    /// Diferença máxima `≤ max` **e** diferença média `≤ mean`.
    MaxDiff {
        /// Diferença máxima por pixel.
        max: u8,
        /// Diferença média (sobre todos os pixels).
        mean: f32,
    },
    /// No máximo `max_fraction` dos pixels com diferença `> threshold`.
    Outliers {
        /// Limiar por pixel.
        threshold: u8,
        /// Fração máxima (0–1) acima do limiar.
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
    /// Prism forward vs Prism deferred (critério do prism-aov.6).
    pub const FORWARD_VS_DEFERRED: Self = Self::Outliers {
        threshold: 8,
        max_fraction: 0.005,
    };
    /// Golden de arquivo, mesma máquina.
    pub const GOLDEN_FILE: Self = Self::MaxDiff { max: 2, mean: 0.02 };
    /// Fração mínima de pixels com diferença `> 8` para um **controle** contar como diferente.
    pub const CONTROL_MIN_FRACTION_OVER_8: f32 = 0.01;
}

/// Resultado de uma comparação de imagens.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageDiff {
    /// Diferença máxima por pixel.
    pub max: u8,
    /// Diferença média por pixel.
    pub mean: f32,
    /// Pixels com diferença `> 2`.
    pub over_2: u32,
    /// Pixels com diferença `> 8`.
    pub over_8: u32,
    /// Total de pixels.
    pub total: u32,
    histogram: Box<[u32; 256]>,
    diff: Vec<u8>,
    width: u32,
    height: u32,
}

impl ImageDiff {
    /// Compara `a` com `b` (mesmo tamanho).
    pub fn compute(a: &Rgba8Image, b: &Rgba8Image) -> Self {
        assert_eq!(
            (a.width, a.height),
            (b.width, b.height),
            "imagens de tamanhos diferentes"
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

    /// Pixels com diferença `> threshold`.
    pub fn over(&self, threshold: u8) -> u32 {
        self.histogram[threshold as usize + 1..].iter().sum()
    }

    /// Fração (0–1) de pixels com diferença `> threshold`.
    pub fn fraction_over(&self, threshold: u8) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.over(threshold) as f32 / self.total as f32
        }
    }

    /// `true` se a diferença cabe em `tol`.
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

    /// `true` se as imagens diferem o bastante para um **controle** (§6.3: `over_8 ≥ 1 %`).
    pub fn differs(&self) -> bool {
        self.fraction_over(8) >= Tolerance::CONTROL_MIN_FRACTION_OVER_8
    }

    /// Imagem da diferença ampliada ×16 (cinza), para depuração.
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

/// Slug de um nome de adapter: `"Apple M4 Pro (Metal)"` → `"apple_m4_pro_metal"`.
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

/// Diretório dos golden images da crate em teste: `<CARGO_MANIFEST_DIR>/tests/golden/<adapter>`.
pub fn golden_dir(adapter: &str) -> PathBuf {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    manifest
        .join("tests")
        .join("golden")
        .join(adapter_slug(adapter))
}

/// Diretório das imagens de falha: `target/prism/golden/<adapter>`.
fn failure_dir(adapter: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            // crates/<crate> → raiz do workspace.
            manifest.join("../../target")
        });
    target
        .join("prism")
        .join("golden")
        .join(adapter_slug(adapter))
}

impl GpuTestContext {
    /// Compara `a` com `b` e entra em pânico (gravando as imagens em `target/prism/golden/`)
    /// se a diferença não couber em `tol`. Devolve a diferença medida.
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
                "{name}: imagens diferentes além de {tol:?}: {diff} (imagens em {})",
                dir.display()
            );
        }
        diff
    }

    /// Exige que `a` e `b` **difiram** (controle de um teste diferencial, §6.2): pelo menos
    /// 1 % dos pixels com diferença `> 8`.
    pub fn assert_images_differ(&self, name: &str, a: &Rgba8Image, b: &Rgba8Image) -> ImageDiff {
        let diff = ImageDiff::compute(a, b);
        println!("controle {name}: {diff}");
        assert!(
            diff.differs(),
            "{name}: o controle deveria diferir (≥ 1 % dos pixels > 8), mas {diff}"
        );
        diff
    }

    /// Compara `img` com o golden `<crate>/tests/golden/<adapter>/<name>.png`. Ver o
    /// [módulo](self) para as variáveis de ambiente.
    pub fn assert_golden(&self, name: &str, img: &Rgba8Image, tol: Tolerance) -> Option<ImageDiff> {
        let path = golden_dir(self.adapter_name()).join(format!("{name}.png"));
        if env_flag(UPDATE_GOLDEN_ENV) || !path.exists() {
            assert!(
                path.exists() || !env_flag(GOLDEN_STRICT_ENV),
                "golden ausente: {} ({GOLDEN_STRICT_ENV}=1)",
                path.display()
            );
            img.save_png(&path)
                .unwrap_or_else(|e| panic!("não consegui gravar {}: {e}", path.display()));
            println!("SKIP (golden criado) {}", path.display());
            return None;
        }
        let golden = Rgba8Image::load_png(&path)
            .unwrap_or_else(|e| panic!("não consegui ler {}: {e}", path.display()));
        let diff = ImageDiff::compute(&golden, img);
        println!("golden {name}: {diff}");
        if !diff.passes(tol) {
            let dir = failure_dir(self.adapter_name());
            let _ = img.save_png(&dir.join(format!("{name}.actual.png")));
            let _ = diff
                .diff_image()
                .save_png(&dir.join(format!("{name}.diff.png")));
            panic!(
                "golden {name}: diferença além de {tol:?}: {diff} (obtida e diferença em {}; \
                 {UPDATE_GOLDEN_ENV}=1 regrava)",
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
