//! GPU tests of `prism_std` against CPU references (Phase 2, wave 3): scan, reduce, radix
//! sort, compact, `ArgsFromCount`, histogram, blur, mips and jump flooding.
//!
//! Each algorithm runs with and without subgroups (when the device has them). Without a GPU
//! adapter (or with `PRISM_SKIP_GPU=1`) each test prints `SKIP` and passes.
//!
//!   cargo test -p prism_std --test std_algorithms -- --nocapture

use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use prism_bevy_compat::render::TextureFormat;
use prism_compute::prelude::*;
use prism_compute::{DoubleAssetsExt, GpuCommandQueue, IndirectAssetsExt};
use prism_gpu::{GpuBuffer, GpuCapabilities, GpuTexture};
use prism_std::image::gaussian_radius;
use prism_std::prelude::*;
use prism_test::{GpuTestContext, prism_test};

const SIZES: [usize; 6] = [1, 31, 256, 1000, 65537, 1_000_000];

// --- utilities ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }

    fn vec(&mut self, n: usize, modulo: u32) -> Vec<u32> {
        (0..n).map(|_| self.next() % modulo).collect()
    }
}

/// Adds the plugin and runs a frame (for `GpuCapabilities`).
fn setup(gpu: &mut GpuTestContext) {
    gpu.app().add_plugins(PrismStdPlugin);
    gpu.add_kernel::<TexFromBuf>()
        .add_kernel::<TexFromBuf8>()
        .add_kernel::<TexToBuf>()
        .add_kernel::<TexToBufR32>();
    gpu.update();
}

/// Paths to test: without subgroups and, if the device has them, with.
fn modes(gpu: &GpuTestContext) -> Vec<bool> {
    let sg = gpu
        .world()
        .get_resource::<GpuCapabilities>()
        .is_some_and(|c| c.subgroups);
    if sg { vec![false, true] } else { vec![false] }
}

/// Records the algorithm and runs frames until the command queue is empty (planned = executed
/// in this frame, no pipelined rendering).
fn run<A: GpuAlgorithm>(gpu: &mut GpuTestContext, algo: A) {
    let w = gpu.world_mut();
    let mut st = SystemState::<GpuCommands>::new(w);
    st.get_mut(w).expect("GpuCommands").run(algo);
    st.apply(w);
    gpu.update_until("the algorithm", 600, |w| {
        w.resource::<GpuCommandQueue>().is_empty()
    });
}

fn tag(sg: bool) -> &'static str {
    if sg { "subgroups" } else { "shared" }
}

// --- scan --------------------------------------------------------------------------------

#[prism_test]
fn scan_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for sg in modes(gpu) {
        for n in SIZES {
            // Large values: the sum wraps around at 2³² (wrapping).
            let modulo = if n > 1000 { 1 << 20 } else { 100 };
            let data = rng.vec(n, modulo);
            let input = gpu.buffer(data.clone());
            let out = gpu.buffer(vec![0xdead_beefu32; n]);
            let mut acc = 0u32;
            let excl: Vec<u32> = data
                .iter()
                .map(|v| {
                    let r = acc;
                    acc = acc.wrapping_add(*v);
                    r
                })
                .collect();
            run(gpu, ExclusiveSum::new(&input, &out).subgroups(sg));
            assert_eq!(gpu.read(&out), excl, "ExclusiveSum n={n} {}", tag(sg));
            let incl: Vec<u32> = excl
                .iter()
                .zip(&data)
                .map(|(e, v)| e.wrapping_add(*v))
                .collect();
            run(gpu, InclusiveSum::new(&input, &out).subgroups(sg));
            assert_eq!(gpu.read(&out), incl, "InclusiveSum n={n} {}", tag(sg));
        }
        println!("PASS exclusive/inclusive scan ({}) n = {SIZES:?}", tag(sg));
    }
}

// --- reduce ------------------------------------------------------------------------------

#[prism_test]
fn reduce_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(42);
    for sg in modes(gpu) {
        for n in SIZES {
            let data = rng.vec(n, u32::MAX);
            let input = gpu.buffer(data.clone());
            let out = gpu.buffer(vec![7u32]);
            let pair = gpu.buffer(vec![UVec2::ZERO]);
            let sum = data.iter().fold(0u32, |a, b| a.wrapping_add(*b));
            let (mn, mx) = (*data.iter().min().unwrap(), *data.iter().max().unwrap());
            run(gpu, Sum::new(&input, &out).subgroups(sg));
            assert_eq!(gpu.read(&out)[0], sum, "Sum<u32> n={n}");
            run(gpu, Min::new(&input, &out).subgroups(sg));
            assert_eq!(gpu.read(&out)[0], mn, "Min<u32> n={n}");
            run(gpu, Max::new(&input, &out).subgroups(sg));
            assert_eq!(gpu.read(&out)[0], mx, "Max<u32> n={n}");
            run(gpu, MinMax::new(&input, &pair).subgroups(sg));
            assert_eq!(gpu.read(&pair)[0], UVec2::new(mn, mx), "MinMax<u32> n={n}");

            let fdata: Vec<f32> = data
                .iter()
                .map(|v| (*v as f64 / u32::MAX as f64 * 200.0 - 100.0) as f32)
                .collect();
            let finput = gpu.buffer(fdata.clone());
            let fout = gpu.buffer(vec![0.0f32]);
            let fpair = gpu.buffer(vec![Vec2::ZERO]);
            let fsum: f64 = fdata.iter().map(|v| *v as f64).sum();
            let fabs: f64 = fdata.iter().map(|v| v.abs() as f64).sum();
            let fmn = fdata.iter().copied().fold(f32::INFINITY, f32::min);
            let fmx = fdata.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            run(gpu, Sum::new(&finput, &fout).subgroups(sg));
            let got = gpu.read(&fout)[0] as f64;
            // Error relative to the sum of absolute values (cancellation).
            assert!(
                (got - fsum).abs() <= 1e-5 * fabs.max(1.0),
                "Sum<f32> n={n}: {got} vs {fsum}"
            );
            run(gpu, Min::new(&finput, &fout).subgroups(sg));
            assert_eq!(gpu.read(&fout)[0], fmn, "Min<f32> n={n}");
            run(gpu, Max::new(&finput, &fout).subgroups(sg));
            assert_eq!(gpu.read(&fout)[0], fmx, "Max<f32> n={n}");
            run(gpu, MinMax::new(&finput, &fpair).subgroups(sg));
            assert_eq!(
                gpu.read(&fpair)[0],
                Vec2::new(fmn, fmx),
                "MinMax<f32> n={n}"
            );
        }
        println!(
            "PASS reduce Sum/Min/Max/MinMax u32 and f32 ({}) n = {SIZES:?}",
            tag(sg)
        );
    }
}

// --- sort --------------------------------------------------------------------------------

fn check_sort(
    gpu: &mut GpuTestContext,
    keys: Vec<u32>,
    sg: bool,
    what: &str,
    scratch: &SortScratch,
) {
    let n = keys.len();
    let kbuf = gpu.buffer(keys.clone());
    let vbuf = gpu.buffer((0..n as u32).collect::<Vec<_>>());
    run(
        gpu,
        RadixSort::new(&kbuf, scratch).values(&vbuf).subgroups(sg),
    );
    let mut want: Vec<(u32, u32)> = keys.iter().copied().zip(0..n as u32).collect();
    want.sort_by_key(|(k, _)| *k); // stable
    let got_k = gpu.read(&kbuf);
    let got_v = gpu.read(&vbuf);
    let want_k: Vec<u32> = want.iter().map(|p| p.0).collect();
    let want_v: Vec<u32> = want.iter().map(|p| p.1).collect();
    assert_eq!(got_k, want_k, "RadixSort keys {what} n={n} {}", tag(sg));
    assert_eq!(
        got_v,
        want_v,
        "RadixSort values (stable) {what} n={n} {}",
        tag(sg)
    );
}

#[prism_test]
fn radix_sort_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(7);
    let scratch = gpu.assets(|a| SortScratch::new(a, 1_000_000, true));
    for sg in modes(gpu) {
        for n in SIZES {
            check_sort(gpu, rng.vec(n, u32::MAX), sg, "random", &scratch);
        }
        let n = 100_000;
        check_sort(gpu, rng.vec(n, 16), sg, "duplicates (16 values)", &scratch);
        check_sort(gpu, vec![0xabcd_1234; n], sg, "all equal", &scratch);
        check_sort(gpu, (0..n as u32).rev().collect(), sg, "reversed", &scratch);
        check_sort(gpu, (0..n as u32).collect(), sg, "already sorted", &scratch);
        println!(
            "PASS RadixSort stable key-value ({}) n = {SIZES:?} + duplicates/equal/reversed/sorted",
            tag(sg)
        );
    }
    // Keys only.
    let keys = rng.vec(70_000, u32::MAX);
    let kbuf = gpu.buffer(keys.clone());
    let only = gpu.assets(|a| SortScratch::new(a, 70_000, false));
    run(gpu, RadixSort::new(&kbuf, &only));
    let mut want = keys;
    want.sort_unstable();
    assert_eq!(gpu.read(&kbuf), want);
    println!("PASS RadixSort keys only (n = 70000)");
}

/// `RadixSort::count`: only the first `count[index]` keys are sorted, the rest is left alone, and a
/// count of 0 is harmless.
#[prism_test]
fn radix_sort_by_count_sorts_only_the_live_keys(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(11);
    let scratch = gpu.assets(|a| SortScratch::new(a, 100_000, true));
    for sg in modes(gpu) {
        for (len, live) in [
            (100_000usize, 70_000u32),
            (5000, 4096),
            (5000, 1),
            (300, 300),
            (64, 0),
        ] {
            let keys = rng.vec(len, u32::MAX);
            let kbuf = gpu.buffer(keys.clone());
            let vbuf = gpu.buffer((0..len as u32).collect::<Vec<_>>());
            let count = gpu.buffer(vec![7u32, live]);
            run(
                gpu,
                RadixSort::new(&kbuf, &scratch)
                    .values(&vbuf)
                    .count(&count, 1)
                    .subgroups(sg),
            );
            let n = live as usize;
            let mut want: Vec<(u32, u32)> = keys.iter().copied().zip(0..len as u32).collect();
            want[..n].sort_by_key(|(k, _)| *k);
            let got_k = gpu.read(&kbuf);
            let got_v = gpu.read(&vbuf);
            assert_eq!(
                got_k[..n],
                want.iter().map(|p| p.0).collect::<Vec<_>>()[..n],
                "keys, {live} of {len} {}",
                tag(sg)
            );
            assert_eq!(
                got_v[..n],
                want.iter().map(|p| p.1).collect::<Vec<_>>()[..n],
                "values, {live} of {len} {}",
                tag(sg)
            );
            // The tail is not touched.
            let tail_from = n.max(1);
            assert_eq!(
                got_k[tail_from..],
                keys[tail_from..],
                "keys past the count, {live} of {len}"
            );
            assert_eq!(
                got_v[tail_from..],
                (tail_from as u32..len as u32).collect::<Vec<_>>()[..],
                "values past the count, {live} of {len}"
            );
        }
        println!("PASS RadixSort::count ({})", tag(sg));
    }
}

// --- compact + ArgsFromCount ---------------------------------------------------------------

#[prism_test]
fn compact_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(99);
    for sg in modes(gpu) {
        for n in SIZES {
            let flags = rng
                .vec(n, 10)
                .into_iter()
                .map(|v| u32::from(v < 3) * (v + 1))
                .collect::<Vec<_>>();
            let src: Vec<u32> = (0..n as u32).map(|i| i * 3 + 1).collect();
            let fbuf = gpu.buffer(flags.clone());
            let sbuf = gpu.buffer(src.clone());
            let dbuf = gpu.buffer(vec![0u32; n]);
            let count = gpu.assets(|a| a.indirect_counter());
            run(gpu, Compact::new(&sbuf, &fbuf, &dbuf, &count).subgroups(sg));
            let want: Vec<u32> = src
                .iter()
                .zip(&flags)
                .filter(|(_, f)| **f != 0)
                .map(|(s, _)| *s)
                .collect();
            let c = gpu.read(&count);
            assert_eq!(c, vec![want.len() as u32, 1, 1], "Compact count n={n}");
            assert_eq!(
                &gpu.read(&dbuf)[..want.len()],
                &want[..],
                "Compact n={n} {}",
                tag(sg)
            );
        }
        println!("PASS Compact<u32> ({}) n = {SIZES:?}", tag(sg));
    }
    // 16-byte elements.
    let n = 5000;
    let src: Vec<Vec4> = (0..n)
        .map(|i| Vec4::new(i as f32, 1.0, 2.0, -(i as f32)))
        .collect();
    let flags: Vec<u32> = (0..n).map(|i| u32::from(i % 7 == 0)).collect();
    let sbuf = gpu.buffer(src.clone());
    let fbuf = gpu.buffer(flags.clone());
    let dbuf = gpu.buffer(vec![Vec4::ZERO; n]);
    let count = gpu.buffer(vec![0u32]);
    run(gpu, Compact::new(&sbuf, &fbuf, &dbuf, &count));
    let want: Vec<Vec4> = src
        .iter()
        .zip(&flags)
        .filter(|(_, f)| **f != 0)
        .map(|(s, _)| *s)
        .collect();
    assert_eq!(gpu.read(&count)[0] as usize, want.len());
    assert_eq!(&gpu.read(&dbuf)[..want.len()], &want[..]);
    println!("PASS Compact<Vec4> (n = {n}, {} kept)", want.len());

    // ArgsFromCount (with folding above 65535 workgroups).
    for (c, want) in [
        (0u32, [0u32, 1, 1]),
        (1, [1, 1, 1]),
        (1000, [16, 1, 1]),
        (64 * 65535, [65535, 1, 1]),
        (64 * 65536, [32768, 2, 1]),
    ] {
        let count = gpu.buffer(vec![c]);
        let args = gpu.assets(|a| a.indirect_dispatch_args(DispatchIndirectArgs::new(9, 9, 9)));
        run(gpu, ArgsFromCount::new(&count, &args, 64));
        let a = gpu.read(&args)[0];
        assert_eq!([a.x, a.y, a.z], want, "ArgsFromCount({c})");
    }
    println!("PASS ArgsFromCount (0, 1, 1000, 64×65535, 64×65536 → folded into Y)");
}

// --- histogram ---------------------------------------------------------------------------

#[prism_test]
fn histogram_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(1234);
    for n in SIZES {
        let data = rng.vec(n, 300);
        let dbuf = gpu.buffer(data.clone());
        for nbins in [256usize, 10_000] {
            let bins = gpu.buffer(vec![5u32; nbins]);
            run(gpu, Histogram::new(&dbuf, &bins));
            let mut want = vec![0u32; nbins];
            for v in &data {
                if (*v as usize) < nbins {
                    want[*v as usize] += 1;
                }
            }
            assert_eq!(gpu.read(&bins), want, "Histogram n={n} bins={nbins}");
            run(gpu, Histogram::new(&dbuf, &bins).accumulate());
            let doubled: Vec<u32> = want.iter().map(|x| 2 * x).collect();
            assert_eq!(gpu.read(&bins), doubled, "Histogram accumulate n={n}");
        }
    }
    let data = rng.vec(100_000, u32::MAX);
    let dbuf = gpu.buffer(data.clone());
    let bins = gpu.buffer(vec![0u32; 256]);
    run(gpu, Histogram::new(&dbuf, &bins).shift(24));
    let mut want = vec![0u32; 256];
    for v in &data {
        want[(*v >> 24) as usize] += 1;
    }
    assert_eq!(gpu.read(&bins), want);
    println!("PASS Histogram (256 local bins, 10000 global, accumulate, shift) n = {SIZES:?}");
}

// --- images ------------------------------------------------------------------------------

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/tex_from_buf.wesl")]
struct TexFromBuf {
    #[storage(read)]
    data: GpuBuffer<Vec4>,
    #[storage_texture(write, format = "rgba16float")]
    tex: GpuTexture,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/tex_from_buf8.wesl")]
struct TexFromBuf8 {
    #[storage(read)]
    data: GpuBuffer<Vec4>,
    #[storage_texture(write, format = "rgba8unorm")]
    tex: GpuTexture,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/tex_to_buf.wesl")]
struct TexToBuf {
    #[texture]
    tex: GpuTexture,
    #[storage(read_write)]
    out: GpuBuffer<Vec4>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/tex_to_buf_r32.wesl")]
struct TexToBufR32 {
    #[storage_texture(read, format = "r32float")]
    tex: GpuTexture,
    #[storage(read_write)]
    out: GpuBuffer<f32>,
}

fn upload(gpu: &mut GpuTestContext, tex: &GpuTexture, data: Vec<Vec4>, rgba8: bool) {
    let buf = gpu.buffer(data);
    if rgba8 {
        gpu.run(
            TexFromBuf8 {
                data: buf,
                tex: tex.clone(),
            },
            Dispatch::per_pixel(tex),
        );
    } else {
        gpu.run(
            TexFromBuf {
                data: buf,
                tex: tex.clone(),
            },
            Dispatch::per_pixel(tex),
        );
    }
}

fn download(gpu: &mut GpuTestContext, tex: &GpuTexture, size: UVec2) -> Vec<Vec4> {
    let out = gpu.buffer(vec![Vec4::ZERO; (size.x * size.y) as usize]);
    gpu.run(
        TexToBuf {
            tex: tex.clone(),
            out: out.clone(),
        },
        Dispatch::per_pixel(tex),
    );
    gpu.read(&out)
}

fn cpu_blur(img: &[Vec4], size: UVec2, sigma: f32) -> Vec<Vec4> {
    let r = gaussian_radius(sigma) as i32;
    let (w, h) = (size.x as i32, size.y as i32);
    let pass = |src: &[Vec4], dir: IVec2| -> Vec<Vec4> {
        let mut out = vec![Vec4::ZERO; src.len()];
        for y in 0..h {
            for x in 0..w {
                let (mut acc, mut ws) = (Vec4::ZERO, 0.0);
                for k in -r..=r {
                    let wt = (-(k * k) as f32 / (2.0 * sigma * sigma)).exp();
                    let c =
                        (IVec2::new(x, y) + dir * k).clamp(IVec2::ZERO, IVec2::new(w - 1, h - 1));
                    acc += wt * src[(c.y * w + c.x) as usize];
                    ws += wt;
                }
                out[(y * w + x) as usize] = acc / ws;
            }
        }
        out
    };
    let hpass = pass(img, IVec2::X);
    pass(&hpass, IVec2::Y)
}

/// Values exact in f16 and in unorm8 (k / 255 is not exact in f16; k / 256 is, and the unorm8
/// rounding is tolerated).
fn test_image(rng: &mut Rng, size: UVec2) -> Vec<Vec4> {
    (0..size.x * size.y)
        .map(|_| {
            Vec4::new(
                (rng.next() % 256) as f32 / 256.0,
                (rng.next() % 256) as f32 / 256.0,
                (rng.next() % 256) as f32 / 256.0,
                1.0,
            )
        })
        .collect()
}

fn max_err(a: &[Vec4], b: &[Vec4]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x - *y).abs().max_element())
        .fold(0.0, f32::max)
}

#[prism_test]
fn gaussian_blur_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(5);
    for (size, sigma) in [
        (UVec2::new(64, 48), 2.0f32),
        (UVec2::new(37, 53), 4.0),
        (UVec2::new(130, 9), 0.8),
    ] {
        let img = test_image(&mut rng, size);
        let tex = gpu.assets(|a| a.double_texture_2d(size, TextureFormat::Rgba16Float));
        upload(gpu, tex.front(), img.clone(), false);
        run(gpu, GaussianBlur::new(&tex, sigma));
        let got = download(gpu, tex.front(), size);
        let want = cpu_blur(&img, size, sigma);
        let err = max_err(&got, &want);
        assert!(err < 2e-3, "blur {size} σ={sigma}: max error {err}");
        println!(
            "PASS GaussianBlur rgba16float {}×{} σ={sigma}: max error {err:.2e}",
            size.x, size.y
        );
    }
    // rgba8unorm.
    let size = UVec2::new(40, 30);
    let img = test_image(&mut rng, size);
    let tex = gpu.assets(|a| a.double_texture_2d(size, TextureFormat::Rgba8Unorm));
    upload(gpu, tex.front(), img.clone(), true);
    run(
        gpu,
        GaussianBlur::new(&tex, 1.5).format(StdImageFormat::Rgba8Unorm),
    );
    let got = download(gpu, tex.front(), size);
    let err = max_err(&got, &cpu_blur(&img, size, 1.5));
    assert!(err < 3.0 / 255.0, "blur rgba8: max error {err}");
    println!("PASS GaussianBlur rgba8unorm 40×30 σ=1.5: max error {err:.2e}");
}

#[prism_test]
fn generate_mips_average(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(11);
    for size in [UVec2::new(64, 64), UVec2::new(40, 24)] {
        let img = test_image(&mut rng, size);
        let base = gpu.assets(|a| a.storage_texture_2d(size, TextureFormat::Rgba16Float));
        upload(gpu, &base, img.clone(), false);
        let chain = gpu.assets(|a| MipChain::new(a, &base, size, StdImageFormat::Rgba16Float, 0));
        run(gpu, GenerateMips::new(&chain));
        // Reference: 2×2 average of the previous level read back from the GPU (each level rounds
        // to f16).
        let mut prev = download(gpu, chain.level(0), size);
        let mut worst = 0.0f32;
        for i in 1..chain.len() {
            let (ps, s) = (chain.size(i - 1), chain.size(i));
            let got = download(gpu, chain.level(i), s);
            let at = |x: u32, y: u32| prev[(y.min(ps.y - 1) * ps.x + x.min(ps.x - 1)) as usize];
            let want: Vec<Vec4> = (0..s.y)
                .flat_map(|y| (0..s.x).map(move |x| (x, y)))
                .map(|(x, y)| {
                    0.25 * (at(2 * x, 2 * y)
                        + at(2 * x + 1, 2 * y)
                        + at(2 * x, 2 * y + 1)
                        + at(2 * x + 1, 2 * y + 1))
                })
                .collect();
            let err = max_err(&got, &want);
            worst = worst.max(err);
            assert!(err < 1e-3, "mip {i} of {size}: error {err}");
            prev = got;
        }
        assert_eq!(chain.size(chain.len() - 1), UVec2::ONE);
        // The 1×1 level is ≈ the image mean.
        let mean = img.iter().copied().sum::<Vec4>() / img.len() as f32;
        let top = prev[0];
        println!(
            "PASS GenerateMips {}×{}: {} levels, max error {worst:.1e}; 1×1 = {top:.4} (mean {mean:.4})",
            size.x,
            size.y,
            chain.len()
        );
    }
}

#[prism_test]
fn jump_flood_matches_brute_force(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(77);
    for (size, nseeds) in [
        (UVec2::new(64, 48), 12usize),
        (UVec2::new(100, 37), 40),
        (UVec2::new(33, 65), 1),
    ] {
        let (w, h) = (size.x as usize, size.y as usize);
        let mut img = vec![Vec4::ZERO; w * h];
        let mut seeds = Vec::new();
        for _ in 0..nseeds {
            let (x, y) = (rng.next() as usize % w, rng.next() as usize % h);
            img[y * w + x] = Vec4::ONE;
            seeds.push((x as f32, y as f32));
        }
        let seeds_tex = gpu.assets(|a| a.storage_texture_2d(size, TextureFormat::Rgba16Float));
        upload(gpu, &seeds_tex, img, false);
        let out = gpu.assets(|a| a.storage_texture_2d(size, TextureFormat::R32Float));
        let scratch = gpu.assets(|a| JfaScratch::new(a, size));
        run(gpu, JumpFlood::new(&seeds_tex, &out, &scratch));
        let buf = gpu.buffer(vec![0.0f32; w * h]);
        gpu.run(
            TexToBufR32 {
                tex: out.clone(),
                out: buf.clone(),
            },
            Dispatch::per_pixel(&out),
        );
        let got = gpu.read(&buf);
        let (mut worst, mut exact) = (0.0f32, 0usize);
        for y in 0..h {
            for x in 0..w {
                let want = seeds
                    .iter()
                    .map(|(sx, sy)| ((sx - x as f32).powi(2) + (sy - y as f32).powi(2)).sqrt())
                    .fold(f32::INFINITY, f32::min);
                let e = (got[y * w + x] - want).abs();
                worst = worst.max(e);
                exact += usize::from(e < 1e-4);
            }
        }
        assert!(worst <= 1.0, "JFA {size}: max error {worst} px");
        println!(
            "PASS JumpFlood {w}×{h}, {nseeds} seeds: max error {worst:.3} px, {:.1}% exact",
            100.0 * exact as f32 / (w * h) as f32
        );
    }
}

// --- several algorithms in the same frame ----------------------------------------------------

/// System that records a chain of algorithms in the same frame (all use the internal arena).
#[derive(Resource, Clone)]
struct Chain {
    data: GpuBuffer<u32>,
    flags: GpuBuffer<u32>,
    kept: GpuBuffer<u32>,
    count: GpuBuffer<u32>,
    scratch: SortScratch,
    hist: GpuBuffer<u32>,
    offsets: GpuBuffer<u32>,
    total: GpuBuffer<u32>,
    go: bool,
}

fn record_chain(mut gpu: GpuCommands, mut c: ResMut<Chain>) {
    if !std::mem::take(&mut c.go) {
        return;
    }
    gpu.run(Compact::new(&c.data, &c.flags, &c.kept, &c.count));
    gpu.run(RadixSort::new(&c.kept, &c.scratch));
    gpu.run(Histogram::new(&c.data, &c.hist).shift(8));
    gpu.run(ExclusiveSum::new(&c.hist, &c.offsets));
    gpu.run(Sum::new(&c.data, &c.total)).label("total");
}

#[prism_test]
fn chained_algorithms_in_one_frame(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut rng = Rng(2024);
    let n = 300_000;
    let data = rng.vec(n, 1 << 16);
    let flags: Vec<u32> = data.iter().map(|v| u32::from(v % 2 == 0)).collect();
    let c = Chain {
        data: gpu.buffer(data.clone()),
        flags: gpu.buffer(flags),
        kept: gpu.buffer(vec![0u32; n]),
        count: gpu.buffer(vec![0u32]),
        scratch: gpu.assets(|a| SortScratch::new(a, n as u64, false)),
        hist: gpu.buffer(vec![0u32; 256]),
        offsets: gpu.buffer(vec![0u32; 256]),
        total: gpu.buffer(vec![0u32]),
        go: true,
    };
    // `kept` is sorted only in its first `count` elements: RadixSort sorts the whole buffer,
    // so the trailing zeros move to the start.
    gpu.world_mut().insert_resource(c.clone());
    gpu.app().add_systems(Update, record_chain);
    gpu.update_until("the chain", 600, |w| {
        !w.resource::<Chain>().go && w.resource::<GpuCommandQueue>().is_empty()
    });
    let mut evens: Vec<u32> = data.iter().copied().filter(|v| v % 2 == 0).collect();
    let cnt = gpu.read(&c.count)[0] as usize;
    assert_eq!(cnt, evens.len());
    evens.sort_unstable();
    let kept = gpu.read(&c.kept);
    assert_eq!(&kept[n - cnt..], &evens[..]);
    assert!(kept[..n - cnt].iter().all(|v| *v == 0));
    let mut hist = vec![0u32; 256];
    for v in &data {
        hist[(*v >> 8) as usize] += 1;
    }
    let offs: Vec<u32> = hist
        .iter()
        .scan(0u32, |acc, h| {
            let r = *acc;
            *acc += h;
            Some(r)
        })
        .collect();
    assert_eq!(gpu.read(&c.hist), hist);
    assert_eq!(gpu.read(&c.offsets), offs);
    assert_eq!(
        gpu.read(&c.total)[0],
        data.iter().fold(0u32, |a, b| a.wrapping_add(*b))
    );
    println!(
        "PASS Compact → RadixSort → Histogram → ExclusiveSum → Sum in the same frame (n = {n})"
    );
}
