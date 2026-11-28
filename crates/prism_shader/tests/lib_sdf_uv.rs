//! `bevy_prism::sdf` e a parte sem textura do `bevy_prism::uv` na GPU (kernel
//! `assets/shaders/lib_sdf_uv.wesl`) contra uma referência na CPU: erro absoluto ≤ 1e-4
//! (`docs/phase-3-design.md` §6.3). As funções que amostram textura (`triplanar_sample`,
//! `triplanar_normal`, `parallax_occlusion`, `flipbook_blend`) são testadas num material
//! (`prism_material/tests/surface_library.rs`).
//!
//!   cargo test -p prism_shader --test lib_sdf_uv

use std::f32::consts::TAU;

use bevy::math::{Vec2, Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const K: usize = 36;
const N: usize = 1024;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_sdf_uv.wesl", entry = "main")]
struct LibSdfUv {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn sd_box2(p: Vec2, b: Vec2) -> f32 {
    let d = p.abs() - b;
    d.max(Vec2::ZERO).length() + d.x.max(d.y).min(0.0)
}

fn sd_box(p: Vec3, b: Vec3) -> f32 {
    let q = p.abs() - b;
    q.max(Vec3::ZERO).length() + q.x.max(q.y.max(q.z)).min(0.0)
}

fn seg(pa: Vec3, ba: Vec3) -> f32 {
    let h = (pa.dot(ba) / ba.dot(ba)).clamp(0.0, 1.0);
    (pa - ba * h).length()
}

fn smooth_union(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    mix(b, a, h) - k * h * (1.0 - h)
}

fn smooth_subtract(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 - 0.5 * (a + b) / k).clamp(0.0, 1.0);
    mix(a, -b, h) + k * h * (1.0 - h)
}

fn smooth_intersect(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 - 0.5 * (b - a) / k).clamp(0.0, 1.0);
    mix(b, a, h) + k * h * (1.0 - h)
}

fn reference(v: Vec4) -> [f32; K] {
    let mut o = [0.0f32; K];
    let p = v.truncate();
    let p2 = p.truncate();
    let put2 = |o: &mut [f32; K], at: usize, x: Vec2| o[at..at + 2].copy_from_slice(&x.to_array());
    let put3 = |o: &mut [f32; K], at: usize, x: Vec3| o[at..at + 3].copy_from_slice(&x.to_array());
    o[0] = p2.length() - 0.8;
    o[1] = sd_box2(p2, Vec2::new(0.6, 0.9));
    o[2] = sd_box2(p2, Vec2::new(0.6, 0.9) - Vec2::splat(0.2)) - 0.2;
    o[3] = seg(
        (p2 - Vec2::new(-0.5, 0.2)).extend(0.0),
        (Vec2::new(0.7, -0.4) - Vec2::new(-0.5, 0.2)).extend(0.0),
    );
    let bx = Vec3::new(0.5, 0.8, 0.3);
    let (a, b) = (p.length() - 0.9, sd_box(p, bx));
    o[4] = a;
    o[5] = b;
    o[6] = sd_box(p, bx - Vec3::splat(0.1)) - 0.1;
    let ca = Vec3::new(-0.5, 0.0, 0.0);
    o[7] = seg(p - ca, Vec3::new(0.5, 0.4, 0.0) - ca) - 0.3;
    o[8] = Vec2::new(Vec2::new(p.x, p.z).length() - 0.8, p.y).length() - 0.25;
    let d = Vec2::new(Vec2::new(p.x, p.z).length(), p.y).abs() - Vec2::new(0.4, 0.7);
    o[9] = d.x.max(d.y).min(0.0) + d.max(Vec2::ZERO).length();
    o[10] = p.dot(Vec3::new(1.0, 2.0, 0.5).normalize()) + 0.3;
    o[11] = a.min(b);
    o[12] = a.max(-b);
    o[13] = a.max(b);
    o[14] = smooth_union(a, b, 0.3);
    o[15] = smooth_subtract(a, b, 0.3);
    o[16] = smooth_intersect(a, b, 0.3);
    o[17] = b - 0.1;
    o[18] = a.abs() - 0.05;
    let e = 0.01;
    let s = |q: Vec3| sd_box(q, bx);
    let g = Vec3::new(
        s(p + Vec3::X * e) - s(p - Vec3::X * e),
        s(p + Vec3::Y * e) - s(p - Vec3::Y * e),
        s(p + Vec3::Z * e) - s(p - Vec3::Z * e),
    ) / (2.0 * e);
    put3(&mut o, 19, g.normalize());
    let uv = p2 * 0.25 + Vec2::splat(0.5);
    let w = p.normalize().abs().powf(4.0);
    put3(&mut o, 22, w / (w.x + w.y + w.z).max(1e-6));
    let view = Vec3::new(v.x, v.y, 1.5).normalize();
    put2(
        &mut o,
        25,
        uv - Vec2::new(view.x, view.y) / view.z.max(1e-4) * (0.3 * 0.1),
    );
    let f = ((v.w * 2.0).floor().max(0.0) as u32) % 12;
    let cell = Vec2::new((f % 4) as f32, (f / 4) as f32);
    put2(&mut o, 27, (uv + cell) / Vec2::new(4.0, 3.0));
    let dd = uv - Vec2::splat(0.5);
    let ang = dd.y.atan2(dd.x) / TAU;
    put2(&mut o, 29, Vec2::new(dd.length(), ang - ang.floor()));
    let (sn, cs) = v.w.sin_cos();
    put2(
        &mut o,
        31,
        Vec2::splat(0.5) + Vec2::new(cs * dd.x - sn * dd.y, sn * dd.x + cs * dd.y),
    );
    let t = uv * Vec2::new(3.0, 2.0);
    put2(&mut o, 33, t - t.floor());
    o
}

/// xyz em [-2, 2], w em [0, τ).
fn inputs() -> Vec<Vec4> {
    let mut s = 0x2545_f491u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s >> 8) as f32 / 16_777_216.0
    };
    (0..N)
        .map(|_| {
            Vec4::new(
                (next() * 2.0 - 1.0) * 2.0,
                (next() * 2.0 - 1.0) * 2.0,
                (next() * 2.0 - 1.0) * 2.0,
                next() * TAU,
            )
        })
        .collect()
}

#[test]
fn cpu_reference_is_sane() {
    // Sinais: dentro < 0, fora > 0; normal da caixa unitária.
    let r = reference(Vec4::ZERO);
    assert!(r[4] < 0.0 && r[5] < 0.0 && r[0] < 0.0);
    let r = reference(Vec4::new(1.9, 1.9, 1.9, 0.0));
    assert!(r[4] > 0.0 && r[5] > 0.0 && r[8] > 0.0);
    let r = reference(Vec4::new(1.5, 0.0, 0.0, 0.0));
    assert!((Vec3::new(r[19], r[20], r[21]) - Vec3::X).length() < 1e-4);
    // flipbook: quadro 5 de 4×3 = coluna 1, linha 1.
    let uv = Vec2::splat(0.5);
    let f = 5u32;
    let cell = Vec2::new((f % 4) as f32, (f / 4) as f32);
    assert_eq!((uv + cell) / Vec2::new(4.0, 3.0), Vec2::new(0.375, 0.5));
}

#[prism_test]
fn sdf_and_uv_match_cpu(gpu: &mut GpuTestContext) {
    let data = inputs();
    let input = gpu.buffer(data.clone());
    let out = gpu.buffer_uninit::<f32>((N * K) as u64);
    gpu.run(
        LibSdfUv {
            input: input.clone(),
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = (0.0f32, 0, 0);
    for (i, v) in data.iter().enumerate() {
        for (j, w) in reference(*v).iter().enumerate() {
            let mut e = (got[i * K + j] - w).abs();
            // polar: o ângulo é cíclico em [0, 1).
            if j == 30 {
                e = e.min((e - 1.0).abs());
            }
            if e > worst.0 {
                worst = (e, i, j);
            }
        }
    }
    println!(
        "lib_sdf_uv: erro máximo {:e} (entrada {}, saída {})",
        worst.0, worst.1, worst.2
    );
    assert!(
        worst.0 <= 1e-4,
        "bevy_prism::{{sdf, uv}}: erro {:e} > 1e-4 (entrada {}, saída {})",
        worst.0,
        worst.1,
        worst.2
    );
}
