//! `bevy_prism::random` on the GPU (kernel `assets/shaders/lib_random.wesl`) against a CPU
//! reference: bit-identical hashes; sampling (trigonometry) with error ≤ 1e-5.
//!
//!   cargo test -p prism_shader --test lib_random

use std::f32::consts::TAU;

use bevy::math::{UVec2, UVec3, UVec4, Vec2, Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const K: usize = 32;
const N: usize = 1024;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_random.wesl", entry = "main")]
struct LibRandom {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<u32>,
}

fn pcg(v: u32) -> u32 {
    let state = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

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

fn xxh_finalize(h: u32) -> u32 {
    let mut h32 = 668_265_263u32.wrapping_mul(h.rotate_left(17));
    h32 = 2_246_822_519u32.wrapping_mul(h32 ^ (h32 >> 15));
    h32 = 3_266_489_917u32.wrapping_mul(h32 ^ (h32 >> 13));
    h32 ^ (h32 >> 16)
}

fn xxhash32(p: u32) -> u32 {
    xxh_finalize(p.wrapping_add(374_761_393))
}

fn xxhash32_2(p: UVec2) -> u32 {
    xxh_finalize(
        p.y.wrapping_add(374_761_393)
            .wrapping_add(p.x.wrapping_mul(3_266_489_917)),
    )
}

fn unit(v: u32) -> f32 {
    (v >> 8) as f32 * (1.0 / 16_777_216.0)
}

fn rand(seed: &mut u32) -> f32 {
    *seed = pcg(*seed);
    unit(*seed)
}

fn rand_unit_disk(seed: &mut u32) -> Vec2 {
    let r = rand(seed).sqrt();
    let a = rand(seed) * TAU;
    Vec2::new(r * a.cos(), r * a.sin())
}

fn bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

/// Kernel outputs computed on the CPU.
fn reference(i: u32, p: Vec4) -> [u32; K] {
    let mut o = [0u32; K];
    o[0] = pcg(i);
    let h2 = pcg2d(UVec2::new(i, i.wrapping_mul(7).wrapping_add(3)));
    o[1] = h2.x;
    o[2] = h2.y;
    let h3 = pcg3d(UVec3::new(i, i ^ 0x5bd1_e995, i.wrapping_mul(31)));
    o[3..6].copy_from_slice(&h3.to_array());
    o[6] = xxhash32(i);
    o[7] = xxhash32_2(UVec2::new(i, 0xdead_beef));
    o[8] = unit(pcg(i)).to_bits();
    let mut seed = i;
    o[9] = rand(&mut seed).to_bits();
    o[10] = rand(&mut seed).to_bits();
    o[11] = seed;
    o[12] = unit(xxhash32_2(UVec2::new(p.x.to_bits(), p.y.to_bits()))).to_bits();
    let f2 = pcg2d(UVec2::new(p.z.to_bits(), p.w.to_bits()));
    o[13] = unit(f2.x).to_bits();
    o[14] = unit(f2.y).to_bits();
    let f3 = pcg3d(UVec3::new(p.x.to_bits(), p.y.to_bits(), p.z.to_bits()));
    o[15] = unit(f3.x).to_bits();
    o[16] = unit(f3.y).to_bits();
    o[17] = unit(f3.z).to_bits();
    let mut s = i.wrapping_mul(9781).wrapping_add(1);
    let z = rand(&mut s) * 2.0 - 1.0;
    let a = rand(&mut s) * TAU;
    let r = (1.0 - z * z).max(0.0).sqrt();
    o[18..21].copy_from_slice(&bits(Vec3::new(r * a.cos(), r * a.sin(), z)));
    let d = rand_unit_disk(&mut s);
    o[21] = d.x.to_bits();
    o[22] = d.y.to_bits();
    let n = (p.truncate() + Vec3::new(0.0, 0.0, 0.5)).normalize();
    let d = rand_unit_disk(&mut s);
    let zz = (1.0 - d.dot(d)).max(0.0).sqrt();
    let sg = if n.z >= 0.0 { 1.0 } else { -1.0 };
    let aa = -1.0 / (sg + n.z);
    let b = n.x * n.y * aa;
    let t = Vec3::new(1.0 + sg * n.x * n.x * aa, sg * b, -sg * n.x);
    let bt = Vec3::new(b, sg + n.y * n.y * aa, -n.y);
    o[23..26].copy_from_slice(&bits(t * d.x + bt * d.y + n * zz));
    o[26] = s;
    let h4 = pcg4d(UVec4::new(
        i,
        i ^ 0x9e37_79b9,
        i.wrapping_mul(17).wrapping_add(5),
        i.wrapping_mul(131),
    ));
    o[27..31].copy_from_slice(&h4.to_array());
    o
}

/// Outputs with trigonometry/`sqrt` (compared as f32 with a tolerance).
const APPROX: std::ops::Range<usize> = 18..26;

#[test]
fn unit_range_and_spread() {
    assert!((0..10_000).all(|i| (0.0..1.0).contains(&unit(pcg(i)))));
    let mean = (0..10_000).map(|i| unit(pcg(i))).sum::<f32>() / 10_000.0;
    assert!((mean - 0.5).abs() < 0.02, "mean {mean}");
    assert_ne!(xxhash32(0), xxhash32(1));
}

#[prism_test]
fn random_matches_cpu(gpu: &mut GpuTestContext) {
    let data: Vec<Vec4> = (0..N)
        .map(|i| {
            let f = i as f32;
            Vec4::new(f * 0.37 - 10.0, f * -1.3 + 2.0, (f * 0.11).sin(), f * 0.001)
        })
        .collect();
    let input = gpu.buffer(data.clone());
    let out = gpu.buffer_uninit::<u32>((N * K) as u64);
    gpu.run(
        LibRandom {
            input: input.clone(),
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = 0.0f32;
    for (i, p) in data.iter().enumerate() {
        let want = reference(i as u32, *p);
        for (j, w) in want.iter().enumerate() {
            let g = got[i * K + j];
            if APPROX.contains(&j) {
                worst = worst.max((f32::from_bits(g) - f32::from_bits(*w)).abs());
            } else {
                assert_eq!(g, *w, "input {i}, output {j}: GPU {g:#x} ≠ CPU {w:#x}");
            }
        }
    }
    println!("lib_random: bit-identical hashes; sampling with max error {worst:e}");
    assert!(worst <= 1e-5, "sampling: error {worst:e} > 1e-5");
}
