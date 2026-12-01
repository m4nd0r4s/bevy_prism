//! `bevy_prism::noise` on the GPU (kernel `assets/shaders/lib_noise.wesl`) against a CPU
//! reference: absolute error ≤ 1e-4 (`docs/phase-3-design.md` §6.3). The cell hash is the same
//! (`pcg2d`/`pcg3d`, bit-identical); the difference comes only from floating-point arithmetic.
//!
//! Plus a noise golden (`lib_noise_image.wesl`): a 128×128 image with fbm3, simplex2, worley2
//! and ridged2, equal to the CPU one (≤ 1/255) and to the file in `tests/golden/<adapter>/`.
//!
//!   cargo test -p prism_shader --test lib_noise

use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

use bevy::math::{IVec2, IVec3, IVec4, UVec2, UVec3, UVec4, Vec2, Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, Rgba8Image, Tolerance, prism_test};

const K: usize = 24;
const N: usize = 1024;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_noise.wesl", entry = "main")]
struct LibNoise {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_noise_image.wesl", entry = "main")]
struct LibNoiseImage {
    #[storage(write)]
    pixels: GpuBuffer<f32>,
}

// ---------------------------------------------------------------------------
// CPU reference (the same operations, in the same order, as noise.wesl)
// ---------------------------------------------------------------------------

fn pcg2d(p: UVec2) -> UVec2 {
    let f = |x: u32| x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut v = UVec2::new(f(p.x), f(p.y));
    for _ in 0..2 {
        v.x = v.x.wrapping_add(v.y.wrapping_mul(1_664_525));
        v.y = v.y.wrapping_add(v.x.wrapping_mul(1_664_525));
        v = UVec2::new(v.x ^ (v.x >> 16), v.y ^ (v.y >> 16));
    }
    v
}

fn pcg3d(p: UVec3) -> UVec3 {
    let f = |x: u32| x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut v = UVec3::new(f(p.x), f(p.y), f(p.z));
    let mix = |v: &mut UVec3| {
        v.x = v.x.wrapping_add(v.y.wrapping_mul(v.z));
        v.y = v.y.wrapping_add(v.z.wrapping_mul(v.x));
        v.z = v.z.wrapping_add(v.x.wrapping_mul(v.y));
    };
    mix(&mut v);
    v = UVec3::new(v.x ^ (v.x >> 16), v.y ^ (v.y >> 16), v.z ^ (v.z >> 16));
    mix(&mut v);
    v
}

fn pcg4d(p: UVec4) -> UVec4 {
    let f = |x: u32| x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut v = UVec4::new(f(p.x), f(p.y), f(p.z), f(p.w));
    let mix = |v: &mut UVec4| {
        v.x = v.x.wrapping_add(v.y.wrapping_mul(v.w));
        v.y = v.y.wrapping_add(v.z.wrapping_mul(v.x));
        v.z = v.z.wrapping_add(v.x.wrapping_mul(v.y));
        v.w = v.w.wrapping_add(v.y.wrapping_mul(v.z));
    };
    mix(&mut v);
    v = UVec4::new(
        v.x ^ (v.x >> 16),
        v.y ^ (v.y >> 16),
        v.z ^ (v.z >> 16),
        v.w ^ (v.w >> 16),
    );
    mix(&mut v);
    v
}

fn unit(v: u32) -> f32 {
    (v >> 8) as f32 * (1.0 / 16_777_216.0)
}

fn h2(c: IVec2) -> UVec2 {
    pcg2d(c.as_uvec2())
}

fn h3(c: IVec3) -> UVec3 {
    pcg3d(c.as_uvec3())
}

fn h4(c: IVec4) -> UVec4 {
    pcg4d(c.as_uvec4())
}

const R: f32 = FRAC_1_SQRT_2;
const GRAD2: [Vec2; 8] = [
    Vec2::new(1.0, 0.0),
    Vec2::new(-1.0, 0.0),
    Vec2::new(0.0, 1.0),
    Vec2::new(0.0, -1.0),
    Vec2::new(R, R),
    Vec2::new(-R, R),
    Vec2::new(R, -R),
    Vec2::new(-R, -R),
];
const GRAD3: [Vec3; 16] = [
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(1.0, -1.0, 0.0),
    Vec3::new(-1.0, -1.0, 0.0),
    Vec3::new(1.0, 0.0, 1.0),
    Vec3::new(-1.0, 0.0, 1.0),
    Vec3::new(1.0, 0.0, -1.0),
    Vec3::new(-1.0, 0.0, -1.0),
    Vec3::new(0.0, 1.0, 1.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(0.0, 1.0, -1.0),
    Vec3::new(0.0, -1.0, -1.0),
    Vec3::new(1.0, 1.0, 0.0),
    Vec3::new(0.0, -1.0, 1.0),
    Vec3::new(-1.0, 1.0, 0.0),
    Vec3::new(0.0, -1.0, -1.0),
];

fn g2(c: IVec2) -> Vec2 {
    GRAD2[(h2(c).x & 7) as usize]
}

fn g3(c: IVec3) -> Vec3 {
    GRAD3[(h3(c).x & 15) as usize]
}

/// The 32 edges of the tesseract, in the table's order (the zero component runs 0, 1, 2, 3).
fn g4(c: IVec4) -> Vec4 {
    let k = (h4(c).x & 31) as usize;
    let (zero, signs) = (k / 8, k % 8);
    let s = |bit: usize| if signs >> bit & 1 == 0 { 1.0 } else { -1.0 };
    // Within a group the three non-zero components are (s2, s1, s0) in axis order.
    let mut v = [0.0f32; 4];
    let mut bit = 2;
    for (axis, slot) in v.iter_mut().enumerate() {
        if axis != zero {
            *slot = s(bit);
            bit = bit.wrapping_sub(1);
        }
    }
    Vec4::from_array(v)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn value2(p: Vec2) -> f32 {
    let i = p.floor().as_ivec2();
    let f = p - p.floor();
    let (ux, uy) = (fade(f.x), fade(f.y));
    let v = |o: IVec2| unit(h2(i + o).x);
    let (a, b, c, d) = (v(IVec2::ZERO), v(IVec2::X), v(IVec2::Y), v(IVec2::ONE));
    mix(mix(a, b, ux), mix(c, d, ux), uy) * 2.0 - 1.0
}

fn value3(p: Vec3) -> f32 {
    let i = p.floor().as_ivec3();
    let f = p - p.floor();
    let u = Vec3::new(fade(f.x), fade(f.y), fade(f.z));
    let v = |x, y, z| unit(h3(i + IVec3::new(x, y, z)).x);
    let z0 = mix(
        mix(v(0, 0, 0), v(1, 0, 0), u.x),
        mix(v(0, 1, 0), v(1, 1, 0), u.x),
        u.y,
    );
    let z1 = mix(
        mix(v(0, 0, 1), v(1, 0, 1), u.x),
        mix(v(0, 1, 1), v(1, 1, 1), u.x),
        u.y,
    );
    mix(z0, z1, u.z) * 2.0 - 1.0
}

fn perlin2(p: Vec2) -> f32 {
    let i = p.floor().as_ivec2();
    let f = p - p.floor();
    let (ux, uy) = (fade(f.x), fade(f.y));
    let c = |o: IVec2| g2(i + o).dot(f - o.as_vec2());
    mix(
        mix(c(IVec2::ZERO), c(IVec2::X), ux),
        mix(c(IVec2::Y), c(IVec2::ONE), ux),
        uy,
    ) * SQRT_2
}

fn perlin3(p: Vec3) -> f32 {
    let i = p.floor().as_ivec3();
    let f = p - p.floor();
    let u = Vec3::new(fade(f.x), fade(f.y), fade(f.z));
    let c = |x, y, z| {
        let o = IVec3::new(x, y, z);
        g3(i + o).dot(f - o.as_vec3())
    };
    let z0 = mix(
        mix(c(0, 0, 0), c(1, 0, 0), u.x),
        mix(c(0, 1, 0), c(1, 1, 0), u.x),
        u.y,
    );
    let z1 = mix(
        mix(c(0, 0, 1), c(1, 0, 1), u.x),
        mix(c(0, 1, 1), c(1, 1, 1), u.x),
        u.y,
    );
    mix(z0, z1, u.z)
}

fn simplex2(p: Vec2) -> f32 {
    const F2: f32 = 0.366_025_4;
    const G2: f32 = 0.211_324_87;
    let s = (p.x + p.y) * F2;
    let i = (p + Vec2::splat(s)).floor();
    let t = (i.x + i.y) * G2;
    let x0 = p - (i - Vec2::splat(t));
    let o = if x0.x > x0.y { Vec2::X } else { Vec2::Y };
    let x1 = x0 - o + Vec2::splat(G2);
    let x2 = x0 - Vec2::ONE + Vec2::splat(2.0 * G2);
    let ii = i.as_ivec2();
    let mut n = 0.0;
    for (x, c) in [(x0, ii), (x1, ii + o.as_ivec2()), (x2, ii + IVec2::ONE)] {
        let t = 0.5 - x.dot(x);
        if t > 0.0 {
            n += t * t * t * t * g2(c).dot(x);
        }
    }
    99.0 * n
}

fn step(edge: Vec3, x: Vec3) -> Vec3 {
    Vec3::new(
        if x.x >= edge.x { 1.0 } else { 0.0 },
        if x.y >= edge.y { 1.0 } else { 0.0 },
        if x.z >= edge.z { 1.0 } else { 0.0 },
    )
}

fn simplex3(p: Vec3) -> f32 {
    const F3: f32 = 0.333_333_33;
    const G3: f32 = 0.166_666_67;
    let s = (p.x + p.y + p.z) * F3;
    let i = (p + Vec3::splat(s)).floor();
    let t = (i.x + i.y + i.z) * G3;
    let x0 = p - (i - Vec3::splat(t));
    let ge = step(Vec3::new(x0.y, x0.z, x0.x), x0);
    let lt = Vec3::ONE - Vec3::new(ge.z, ge.x, ge.y);
    let o1 = ge.min(lt);
    let o2 = ge.max(lt);
    let x1 = x0 - o1 + Vec3::splat(G3);
    let x2 = x0 - o2 + Vec3::splat(2.0 * G3);
    let x3 = x0 - Vec3::ONE + Vec3::splat(3.0 * G3);
    let ii = i.as_ivec3();
    let mut n = 0.0;
    for (x, c) in [
        (x0, ii),
        (x1, ii + o1.as_ivec3()),
        (x2, ii + o2.as_ivec3()),
        (x3, ii + IVec3::ONE),
    ] {
        let t = 0.6 - x.dot(x);
        if t > 0.0 {
            n += t * t * t * t * g3(c).dot(x);
        }
    }
    32.0 * n
}

fn perlin4(p: Vec4) -> f32 {
    let i = p.floor().as_ivec4();
    let f = p - p.floor();
    let u = Vec4::new(fade(f.x), fade(f.y), fade(f.z), fade(f.w));
    let c = |k: i32| {
        let o = IVec4::new(k & 1, (k >> 1) & 1, (k >> 2) & 1, (k >> 3) & 1);
        g4(i + o).dot(f - o.as_vec4())
    };
    let x = |a: i32| mix(mix(c(a), c(a + 1), u.x), mix(c(a + 2), c(a + 3), u.x), u.y);
    mix(mix(x(0), x(4), u.z), mix(x(8), x(12), u.z), u.w) * (2.0 / 3.0)
}

fn simplex4(p: Vec4) -> f32 {
    const F4: f32 = 0.309_016_99;
    const G4: f32 = 0.138_196_6;
    let s = (p.x + p.y + p.z + p.w) * F4;
    let i = (p + Vec4::splat(s)).floor();
    let t = (i.x + i.y + i.z + i.w) * G4;
    let x0 = p - (i - Vec4::splat(t));
    let mut rank = [0i32; 4];
    for (a, b) in [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)] {
        if x0[a] > x0[b] {
            rank[a] += 1;
        } else {
            rank[b] += 1;
        }
    }
    let off = |n: i32| IVec4::from_array(rank.map(|r| i32::from(r >= n)));
    let (o1, o2, o3) = (off(3), off(2), off(1));
    let ii = i.as_ivec4();
    let mut n = 0.0;
    for (x, c) in [
        (x0, ii),
        (x0 - o1.as_vec4() + Vec4::splat(G4), ii + o1),
        (x0 - o2.as_vec4() + Vec4::splat(2.0 * G4), ii + o2),
        (x0 - o3.as_vec4() + Vec4::splat(3.0 * G4), ii + o3),
        (x0 - Vec4::ONE + Vec4::splat(4.0 * G4), ii + IVec4::ONE),
    ] {
        let t = 0.6 - x.dot(x);
        if t > 0.0 {
            n += t * t * t * t * g4(c).dot(x);
        }
    }
    27.0 * n
}

fn push(f: &mut (f32, f32), d: f32) {
    if d < f.0 {
        f.1 = f.0;
        f.0 = d;
    } else if d < f.1 {
        f.1 = d;
    }
}

fn worley2(p: Vec2) -> Vec2 {
    let i = p.floor().as_ivec2();
    let mut f = (1e9f32, 1e9f32);
    for y in -1..=1 {
        for x in -1..=1 {
            let c = i + IVec2::new(x, y);
            let h = h2(c);
            let seed = c.as_vec2() + Vec2::new(unit(h.x), unit(h.y));
            push(&mut f, (p - seed).length());
        }
    }
    Vec2::new(f.0, f.1)
}

fn worley3(p: Vec3) -> Vec2 {
    let i = p.floor().as_ivec3();
    let mut f = (1e9f32, 1e9f32);
    for z in -1..=1 {
        for y in -1..=1 {
            for x in -1..=1 {
                let c = i + IVec3::new(x, y, z);
                let h = h3(c);
                let seed = c.as_vec3() + Vec3::new(unit(h.x), unit(h.y), unit(h.z));
                push(&mut f, (p - seed).length());
            }
        }
    }
    Vec2::new(f.0, f.1)
}

fn fractal<P: Copy + std::ops::MulAssign<f32>>(
    p: P,
    octaves: i32,
    lac: f32,
    gain: f32,
    f: impl Fn(P) -> f32,
) -> f32 {
    let (mut sum, mut norm, mut amp, mut q) = (0.0, 0.0, 1.0, p);
    for _ in 0..octaves {
        sum += amp * f(q);
        norm += amp;
        amp *= gain;
        q *= lac;
    }
    sum / f32::max(norm, 1e-6)
}

fn ridge(n: f32) -> f32 {
    let r = 1.0 - n.abs();
    r * r
}

const E: f32 = 0.05;

fn curl2(p: Vec2) -> Vec2 {
    let dx = perlin2(p + Vec2::new(E, 0.0)) - perlin2(p - Vec2::new(E, 0.0));
    let dy = perlin2(p + Vec2::new(0.0, E)) - perlin2(p - Vec2::new(0.0, E));
    Vec2::new(dy, -dx) / (2.0 * E)
}

fn potential(p: Vec3) -> Vec3 {
    Vec3::new(
        perlin3(p),
        perlin3(p + Vec3::new(5.31, -3.77, 2.93)),
        perlin3(p + Vec3::new(-4.19, 1.37, 6.53)),
    )
}

fn curl3(p: Vec3) -> Vec3 {
    let px = potential(p + Vec3::X * E) - potential(p - Vec3::X * E);
    let py = potential(p + Vec3::Y * E) - potential(p - Vec3::Y * E);
    let pz = potential(p + Vec3::Z * E) - potential(p - Vec3::Z * E);
    Vec3::new(py.z - pz.y, pz.x - px.z, px.y - py.x) / (2.0 * E)
}

fn domain_warp2(p: Vec2, amount: f32) -> Vec2 {
    let w = Vec2::new(
        perlin2(p + Vec2::new(17.13, -3.71)),
        perlin2(p + Vec2::new(-8.29, 41.57)),
    );
    p + amount * w
}

fn reference(v: Vec4) -> [f32; K] {
    let (p2, p3) = (v.truncate().truncate(), v.truncate());
    let mut o = [0.0f32; K];
    o[0] = value2(p2);
    o[1] = value3(p3);
    o[2] = perlin2(p2);
    o[3] = perlin3(p3);
    o[4] = simplex2(p2);
    o[5] = simplex3(p3);
    o[6..8].copy_from_slice(&worley2(p2).to_array());
    o[8..10].copy_from_slice(&worley3(p3).to_array());
    o[10] = fractal(p2, 5, 2.0, 0.5, perlin2);
    o[11] = fractal(p3, 4, 2.0, 0.5, perlin3);
    o[12] = fractal(p2, 5, 2.0, 0.5, |q| ridge(perlin2(q)));
    o[13] = fractal(p3, 4, 2.0, 0.5, |q| ridge(perlin3(q)));
    o[14..16].copy_from_slice(&curl2(p2).to_array());
    o[16..19].copy_from_slice(&curl3(p3).to_array());
    o[19..21].copy_from_slice(&domain_warp2(p2, 0.7).to_array());
    o[21] = perlin4(v);
    o[22] = simplex4(v);
    o
}

/// Deterministic inputs: xyzw in [-8, 8] (includes negative cells; w is the 4D axis).
fn inputs() -> Vec<Vec4> {
    let mut s = 0x9e37_79b9u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s >> 8) as f32 / 16_777_216.0
    };
    (0..N)
        .map(|_| {
            Vec4::new(
                (next() * 2.0 - 1.0) * 8.0,
                (next() * 2.0 - 1.0) * 8.0,
                (next() * 2.0 - 1.0) * 8.0,
                (next() * 2.0 - 1.0) * 8.0,
            )
        })
        .collect()
}

const NAMES: [&str; 23] = [
    "value2",
    "value3",
    "perlin2",
    "perlin3",
    "simplex2",
    "simplex3",
    "worley2.f1",
    "worley2.f2",
    "worley3.f1",
    "worley3.f2",
    "fbm2",
    "fbm3",
    "ridged2",
    "ridged3",
    "curl2.x",
    "curl2.y",
    "curl3.x",
    "curl3.y",
    "curl3.z",
    "warp2.x",
    "warp2.y",
    "perlin4",
    "simplex4",
];

#[test]
fn cpu_reference_is_sane() {
    // Documented ranges and non-constant functions (the GPU test must not pass with zeros).
    let data = inputs();
    let refs: Vec<[f32; K]> = data.iter().map(|v| reference(*v)).collect();
    for (j, name) in NAMES.iter().enumerate().filter(|(j, _)| *j < 6 || *j >= 21) {
        let vals: Vec<f32> = refs.iter().map(|r| r[j]).collect();
        let (lo, hi) = vals
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let mean = vals.iter().sum::<f32>() / vals.len() as f32;
        let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / vals.len() as f32;
        println!("{name}: [{lo:.3}, {hi:.3}], std dev {:.3}", var.sqrt());
        assert!(
            lo >= -1.05 && hi <= 1.05,
            "{name} outside [-1, 1]: [{lo}, {hi}]"
        );
        assert!(var.sqrt() > 0.1, "{name} nearly constant");
    }
    for r in &refs {
        assert!(r[6] <= r[7] && r[8] <= r[9], "worley: F1 ≤ F2");
        assert!((0.0..=1.0).contains(&r[12]) && (0.0..=1.0).contains(&r[13]));
    }
    // Continuity at cell borders (the hash is per integer cell).
    for x in [-2.0f32, 0.0, 3.0] {
        let a = perlin2(Vec2::new(x - 1e-4, 0.37));
        let b = perlin2(Vec2::new(x + 1e-4, 0.37));
        assert!((a - b).abs() < 1e-2);
    }
    // 4D: continuous across a cell border of every axis (the 4th one is the time of curl noise).
    for axis in 0..4 {
        let mut p = Vec4::new(0.31, -1.77, 2.43, 0.58);
        p[axis] = 1.0;
        let (mut lo, mut hi) = (p, p);
        lo[axis] -= 1e-4;
        hi[axis] += 1e-4;
        assert!(
            (perlin4(lo) - perlin4(hi)).abs() < 1e-2,
            "perlin4, axis {axis}"
        );
        assert!(
            (simplex4(lo) - simplex4(hi)).abs() < 1e-2,
            "simplex4, axis {axis}"
        );
    }
}

#[prism_test]
fn noise_matches_cpu(gpu: &mut GpuTestContext) {
    let data = inputs();
    let input = gpu.buffer(data.clone());
    let out = gpu.buffer_uninit::<f32>((N * K) as u64);
    gpu.run(
        LibNoise {
            input: input.clone(),
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = vec![0.0f32; NAMES.len()];
    for (i, v) in data.iter().enumerate() {
        for (j, w) in reference(*v).iter().enumerate().take(NAMES.len()) {
            worst[j] = worst[j].max((got[i * K + j] - w).abs());
        }
    }
    for (name, e) in NAMES.iter().zip(&worst) {
        println!("lib_noise: {name}: max error {e:e}");
    }
    let max = worst.iter().cloned().fold(0.0, f32::max);
    assert!(max <= 1e-4, "bevy_prism::noise: error {max:e} > 1e-4");
}

const SIZE: u32 = 128;

fn image_reference() -> Vec<f32> {
    (0..SIZE * SIZE)
        .map(|i| {
            let (x, y) = (i % SIZE, i / SIZE);
            let p = Vec2::new((x % 64) as f32, (y % 64) as f32) / 64.0 * 6.0;
            let v = match (x / 64, y / 64) {
                (0, 0) => fractal(p.extend(0.5), 5, 2.0, 0.5, perlin3) * 0.5 + 0.5,
                (1, 0) => simplex2(p) * 0.5 + 0.5,
                (0, 1) => worley2(p).x,
                _ => fractal(p, 5, 2.0, 0.5, |q| ridge(perlin2(q))),
            };
            v.clamp(0.0, 1.0)
        })
        .collect()
}

fn to_image(v: &[f32]) -> Rgba8Image {
    let data = v
        .iter()
        .flat_map(|x| {
            let b = (x * 255.0).round() as u8;
            [b, b, b, 255]
        })
        .collect();
    Rgba8Image {
        width: SIZE,
        height: SIZE,
        data,
    }
}

#[prism_test]
fn noise_golden_image(gpu: &mut GpuTestContext) {
    let pixels = gpu.buffer_uninit::<f32>((SIZE * SIZE) as u64);
    gpu.run(
        LibNoiseImage {
            pixels: pixels.clone(),
        },
        Dispatch::per_element(&pixels),
    );
    let img = to_image(&gpu.read(&pixels));
    let cpu = to_image(&image_reference());
    gpu.assert_images_match(
        "noise_gpu_vs_cpu",
        &cpu,
        &img,
        Tolerance::MaxDiff { max: 1, mean: 0.01 },
    );
    gpu.assert_golden("noise_quadrants", &img, Tolerance::GOLDEN_FILE);
}
