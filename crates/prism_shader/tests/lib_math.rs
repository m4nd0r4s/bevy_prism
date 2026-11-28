//! `bevy_prism::math` na GPU (kernel `assets/shaders/lib_math.wesl`) contra uma referência na
//! CPU: erro absoluto ≤ 1e-5 (`docs/phase-3-design.md` §6.3).
//!
//!   cargo test -p prism_shader --test lib_math

use std::f32::consts::{FRAC_1_PI, FRAC_PI_2, PI, TAU};

use bevy::math::{Mat3, Quat, Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const K: usize = 32;
const N: usize = 512;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_math.wesl", entry = "main")]
struct LibMath {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

/// Entradas determinísticas: xyz em [-1, 1], w em [-π, π].
fn inputs() -> Vec<Vec4> {
    let mut s = 0x1234_5678u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s >> 8) as f32 / 16_777_216.0
    };
    (0..N)
        .map(|_| {
            Vec4::new(
                next() * 2.0 - 1.0,
                next() * 2.0 - 1.0,
                next() * 2.0 - 1.0,
                (next() * 2.0 - 1.0) * PI,
            )
        })
        .collect()
}

fn saturate(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn rotate_x(p: Vec3, a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    Vec3::new(p.x, c * p.y - s * p.z, s * p.y + c * p.z)
}

fn rotate_y(p: Vec3, a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    Vec3::new(c * p.x + s * p.z, p.y, -s * p.x + c * p.z)
}

fn rotate_z(p: Vec3, a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    Vec3::new(c * p.x - s * p.y, s * p.x + c * p.y, p.z)
}

fn quat_from_axis_angle(axis: Vec3, angle: f32) -> Vec4 {
    let h = 0.5 * angle;
    (axis.normalize() * h.sin()).extend(h.cos())
}

fn quat_mul(a: Vec4, b: Vec4) -> Vec4 {
    (a.w * b.truncate() + b.w * a.truncate() + a.truncate().cross(b.truncate()))
        .extend(a.w * b.w - a.truncate().dot(b.truncate()))
}

fn quat_rotate(q: Vec4, v: Vec3) -> Vec3 {
    let t = 2.0 * q.truncate().cross(v);
    v + q.w * t + q.truncate().cross(t)
}

/// A referência na CPU de cada saída do kernel.
fn reference(v: Vec4) -> [f32; K] {
    let mut o = [0.0f32; K];
    let put3 = |o: &mut [f32; K], at: usize, p: Vec3| o[at..at + 3].copy_from_slice(&p.to_array());
    o[0] = 3.0 + (v.x + 1.0) * 4.0 / 3.0;
    o[1] = saturate(v.x + 0.5);
    put3(&mut o, 2, (v.truncate() * 2.0).clamp(Vec3::ZERO, Vec3::ONE));
    o[5] = (v.y + 3.0) / 7.0;
    let t = saturate((v.z + 1.0) / 2.0);
    o[6] = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (s, c) = v.w.sin_cos();
    o[7] = c * v.x - s * v.y;
    o[8] = s * v.x + c * v.y;
    put3(&mut o, 9, rotate_x(v.truncate(), v.w));
    put3(&mut o, 12, rotate_y(v.truncate(), v.w));
    put3(&mut o, 15, rotate_z(v.truncate(), v.w));
    let m = Mat3::from_cols(Vec3::new(c, 0.0, -s), Vec3::Y, Vec3::new(s, 0.0, c));
    put3(&mut o, 18, m * Vec3::new(v.z, v.y, v.x));
    let q = quat_from_axis_angle(v.truncate() + Vec3::new(0.1, 0.2, 2.0), v.w);
    put3(&mut o, 21, quat_rotate(q, Vec3::new(v.z, v.x, v.y)));
    let qm = quat_mul(q, quat_from_axis_angle(Vec3::Y, v.x));
    o[24..28].copy_from_slice(&qm.to_array());
    let f = (v.truncate() + Vec3::new(0.0, 0.0, 2.0)).normalize();
    let r = Vec3::Y.cross(f).normalize();
    let u = f.cross(r);
    put3(
        &mut o,
        28,
        Mat3::from_cols(r, u, f) * Vec3::new(0.3, -0.5, 0.8),
    );
    o[31] = PI + TAU + FRAC_PI_2 + FRAC_1_PI;
    o
}

#[test]
fn cpu_reference_matches_glam() {
    // As convenções (quaternion xyzw, rotate_y mão direita) são as do glam.
    for v in inputs().into_iter().take(32) {
        let axis = (v.truncate() + Vec3::new(0.1, 0.2, 2.0)).normalize();
        let q = Quat::from_axis_angle(axis, v.w);
        let ours = quat_rotate(quat_from_axis_angle(axis, v.w), Vec3::X);
        assert!((q * Vec3::X - ours).length() < 1e-5);
        let g = Quat::from_rotation_y(v.w) * v.truncate();
        assert!((g - rotate_y(v.truncate(), v.w)).length() < 1e-5);
    }
}

#[prism_test]
fn math_matches_cpu(gpu: &mut GpuTestContext) {
    let data = inputs();
    let input = gpu.buffer(data.clone());
    let out = gpu.buffer_uninit::<f32>((N * K) as u64);
    gpu.run(
        LibMath {
            input: input.clone(),
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = (0.0f32, 0, 0);
    for (i, v) in data.iter().enumerate() {
        for (j, w) in reference(*v).iter().enumerate() {
            let e = (got[i * K + j] - w).abs();
            if e > worst.0 {
                worst = (e, i, j);
            }
        }
    }
    println!(
        "lib_math: erro máximo {:e} (entrada {}, saída {})",
        worst.0, worst.1, worst.2
    );
    assert!(
        worst.0 <= 1e-5,
        "bevy_prism::math: erro {:e} > 1e-5",
        worst.0
    );
}
