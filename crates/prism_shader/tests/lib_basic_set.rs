//! The functions the shader graph's basic set added to `bevy_prism::{math, color, uv}`
//! (`docs/shader-graph-proposal.md` §2.4.1, prism-c9z.14) on the GPU (kernel
//! `assets/shaders/lib_basic_set.wesl`) against a CPU reference: absolute error ≤ 1e-5.
//!
//! The functions that need a fragment (`normal_from_height` takes screen derivatives) are
//! covered through their pure core `normal_from_gradient`, which `normal_from_height` calls with
//! `dpdx`/`dpdy`; the wrapper itself is checked in a surface material against its analytic value
//! (`prism_material/tests/uv_normals.rs`) and validated with naga in
//! `prism_asset/tests/graph_compile.rs`.
//!
//!   cargo test -p prism_shader --test lib_basic_set

use std::f32::consts::PI;

use bevy::math::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const K: usize = 87;
const N: usize = 512;
const TOLERANCE: f32 = 1e-5;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_basic_set.wesl", entry = "main")]
struct LibBasicSet {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

/// Deterministic inputs: xyz in [-1, 1], w in [-π, π].
fn inputs() -> Vec<Vec4> {
    let mut s = 0x2468_ace1u32;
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

fn fract3(v: Vec3) -> Vec3 {
    v - v.floor()
}

fn select3(f: Vec3, t: Vec3, cond: [bool; 3]) -> Vec3 {
    Vec3::new(
        if cond[0] { t.x } else { f.x },
        if cond[1] { t.y } else { f.y },
        if cond[2] { t.z } else { f.z },
    )
}

fn lt(a: Vec3, b: f32) -> [bool; 3] {
    [a.x < b, a.y < b, a.z < b]
}

fn le(a: Vec3, b: f32) -> [bool; 3] {
    [a.x <= b, a.y <= b, a.z <= b]
}

fn blend_overlay(base: Vec3, blend: Vec3) -> Vec3 {
    let lo = 2.0 * base * blend;
    let hi = Vec3::ONE - 2.0 * (Vec3::ONE - base) * (Vec3::ONE - blend);
    select3(hi, lo, lt(base, 0.5))
}

fn blend_soft_light(base: Vec3, blend: Vec3) -> Vec3 {
    let poly = ((16.0 * base - Vec3::splat(12.0)) * base + Vec3::splat(4.0)) * base;
    let sqrt = Vec3::new(base.x.sqrt(), base.y.sqrt(), base.z.sqrt());
    let d = select3(sqrt, poly, le(base, 0.25));
    let lo = base - (Vec3::ONE - 2.0 * blend) * base * (Vec3::ONE - base);
    let hi = base + (2.0 * blend - Vec3::ONE) * (d - base);
    select3(hi, lo, le(blend, 0.5))
}

fn linear_to_oklab(c: Vec3) -> Vec3 {
    let l = 0.412_221_47 * c.x + 0.536_332_54 * c.y + 0.051_445_993 * c.z;
    let m = 0.211_903_5 * c.x + 0.680_699_5 * c.y + 0.107_396_96 * c.z;
    let s = 0.088_302_46 * c.x + 0.281_718_85 * c.y + 0.629_978_7 * c.z;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    Vec3::new(
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

fn oklab_to_linear(lab: Vec3) -> Vec3 {
    let l = lab.x + 0.396_337_78 * lab.y + 0.215_803_76 * lab.z;
    let m = lab.x - 0.105_561_346 * lab.y - 0.063_854_17 * lab.z;
    let s = lab.x - 0.089_484_18 * lab.y - 1.291_485_5 * lab.z;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    Vec3::new(
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    )
}

fn normal_blend_rnm(base: Vec3, detail: Vec3) -> Vec3 {
    let t = base + Vec3::Z;
    let u = detail * Vec3::new(-1.0, -1.0, 1.0);
    (t * t.dot(u) / t.z - u).normalize()
}

fn normal_from_gradient(
    dpdx: Vec3,
    dpdy: Vec3,
    dhdx: f32,
    dhdy: f32,
    n: Vec3,
    strength: f32,
) -> Vec3 {
    let r1 = dpdy.cross(n);
    let r2 = n.cross(dpdx);
    let det = dpdx.dot(r1);
    let grad = det.signum() * (dhdx * r1 + dhdy * r2);
    (det.abs() * n - strength * grad).normalize()
}

/// The CPU reference of each kernel output.
fn reference(v: Vec4) -> [f32; K] {
    let mut o = [0.0f32; K];
    let put3 = |o: &mut [f32; K], at: usize, p: Vec3| o[at..at + 3].copy_from_slice(&p.to_array());
    let p = v.truncate();

    o[0] = ((v.x * 0.5 + 0.5) * 4.0).floor() / 4.0;
    o[1] = p.dot(p);
    let b = Vec3::new(0.3, -0.5, 0.8);
    put3(&mut o, 2, b * (p.dot(b) / b.dot(b)));
    let m3 = Mat3::from_cols(
        Vec3::new(1.0 + 0.3 * v.x, 0.2 * v.y, -0.1 * v.z),
        Vec3::new(0.1 * v.w, 1.0 - 0.3 * v.y, 0.2 * v.z),
        Vec3::new(-0.2 * v.z, 0.1 * v.x, 1.0 + 0.2 * v.w * 0.3),
    );
    let inv = m3.inverse();
    put3(&mut o, 5, inv.x_axis);
    put3(&mut o, 8, inv.y_axis);
    put3(&mut o, 11, inv.z_axis);
    let rot = Quat::from_axis_angle(Vec3::new(0.2, 1.0, -0.4).normalize(), v.w);
    put3(&mut o, 14, rot * p);
    let (s, c) = v.w.sin_cos();
    let r = Mat3::from_cols(Vec3::new(c, 0.0, -s), Vec3::Y, Vec3::new(s, 0.0, c));
    let m4 = Mat4::from_cols(
        (r.x_axis * 1.5).extend(0.0),
        (r.y_axis * 0.5).extend(0.0),
        (r.z_axis * 2.0).extend(0.0),
        Vec4::new(0.3, -0.2, 0.7, 1.0),
    );
    let m4_inv = m4.inverse();
    put3(
        &mut o,
        17,
        m4_inv.transform_point3(Vec3::new(v.z, v.x, v.y)),
    );
    put3(
        &mut o,
        20,
        m4_inv.transform_vector3(Vec3::new(v.y, v.z, v.x)),
    );

    let col = fract3(p * 0.5 + Vec3::splat(0.37));
    let d = fract3(Vec3::new(v.w, v.y, v.x) * 0.31 + Vec3::splat(0.6));
    put3(&mut o, 23, col * d);
    put3(&mut o, 26, Vec3::ONE - (Vec3::ONE - col) * (Vec3::ONE - d));
    put3(&mut o, 29, blend_overlay(col, d));
    put3(&mut o, 32, blend_soft_light(col, d));
    put3(&mut o, 35, col + d);
    put3(&mut o, 38, col - d);
    put3(&mut o, 41, (col - d).abs());
    put3(&mut o, 44, col.min(d));
    put3(&mut o, 47, col.max(d));
    put3(
        &mut o,
        50,
        oklab_to_linear(linear_to_oklab(col).lerp(linear_to_oklab(d), 0.3)),
    );

    let t = Vec2::new(v.x, v.y) * Vec2::new(2.0, 3.0) + Vec2::new(0.25, -0.5);
    o[53] = t.x;
    o[54] = t.y;
    put3(&mut o, 55, (col * 2.0 - Vec3::ONE).normalize());
    let n0 = Vec3::new(v.x * 0.6, v.y * 0.6, 1.0).normalize();
    let n1 = Vec3::new(v.z * 0.5, v.y * 0.5, 1.0).normalize();
    put3(
        &mut o,
        58,
        Vec3::new(n0.x * 0.5, n0.y * 0.5, n0.z).normalize(),
    );
    put3(&mut o, 61, normal_blend_rnm(n0, n1));
    put3(
        &mut o,
        64,
        Vec3::new(n0.x + n1.x, n0.y + n1.y, n0.z * n1.z).normalize(),
    );
    put3(
        &mut o,
        67,
        normal_from_gradient(
            Vec3::new(0.01 + 0.002 * v.x, 0.001 * v.y, 0.0),
            Vec3::new(0.0, 0.01 + 0.002 * v.z, 0.001 * v.x),
            v.y * 0.01,
            v.z * 0.01,
            Vec3::Z,
            1.0,
        ),
    );
    let tn = Vec3::new(v.y, 0.4, v.x * 0.5 + 1.2).normalize();
    let t = Vec3::new(v.z + 0.7, v.x, 0.3);
    let tangent = (t - tn * tn.dot(t)).normalize();
    let handedness = if v.w > 0.0 { 1.0 } else { -1.0 };
    put3(&mut o, 70, tangent);
    put3(&mut o, 73, tn.cross(tangent) * handedness);
    put3(&mut o, 76, tn);
    // The widths WGSL cannot overload.
    let (p2, b2) = (v.truncate().truncate(), Vec2::new(0.3, -0.5));
    o[79] = p2.dot(p2);
    o[80] = v.dot(v);
    o[81..83].copy_from_slice(&(b2 * (p2.dot(b2) / b2.dot(b2))).to_array());
    let b4 = Vec4::new(0.3, -0.5, 0.8, -0.2);
    o[83..87].copy_from_slice(&(b4 * (v.dot(b4) / b4.dot(b4))).to_array());
    o
}

#[test]
fn cpu_reference_is_what_it_claims() {
    // The CPU twins of the formulas that are not a single glam call.
    let v = Vec4::new(0.3, -0.6, 0.2, 1.1);
    // RNM of a flat base gives the detail back; of a flat detail, the base.
    let n = Vec3::new(0.3, -0.2, 0.9).normalize();
    assert!((normal_blend_rnm(Vec3::Z, n) - n).length() < 1e-5);
    assert!((normal_blend_rnm(n, Vec3::Z) - n).length() < 1e-5);
    // The Oklab round trip is the identity.
    let c = Vec3::new(0.2, 0.5, 0.8);
    assert!((oklab_to_linear(linear_to_oklab(c)) - c).length() < 1e-4);
    // A flat height gives the normal itself.
    let flat = normal_from_gradient(Vec3::X * 0.01, Vec3::Y * 0.01, 0.0, 0.0, Vec3::Z, 1.0);
    assert!((flat - Vec3::Z).length() < 1e-5);
    // A slope of +x in the height tilts the normal toward -x.
    let slope = normal_from_gradient(Vec3::X * 0.01, Vec3::Y * 0.01, 0.01, 0.0, Vec3::Z, 1.0);
    assert!(slope.x < -0.1 && slope.z > 0.0);
    assert_eq!(reference(v).len(), K);
    // The tangent frame is a rotation: orthonormal, and (tangent, bitangent, normal) is
    // right-handed when the handedness is +1.
    let r = reference(Vec4::new(0.3, -0.6, 0.2, 1.1));
    let (t, b, n) = (
        Vec3::from_slice(&r[70..73]),
        Vec3::from_slice(&r[73..76]),
        Vec3::from_slice(&r[76..79]),
    );
    assert!(t.dot(n).abs() < 1e-5 && t.dot(b).abs() < 1e-5 && b.dot(n).abs() < 1e-5);
    assert!((t.cross(b) - n).length() < 1e-5);
}

#[prism_test]
fn basic_set_matches_cpu(gpu: &mut GpuTestContext) {
    let data = inputs();
    let input = gpu.buffer(data.clone());
    let out = gpu.buffer_uninit::<f32>((N * K) as u64);
    gpu.run(
        LibBasicSet {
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
            if e > worst.0 || e.is_nan() {
                worst = (e, i, j);
            }
        }
    }
    println!(
        "lib_basic_set: max error {:e} (input {}, output {})",
        worst.0, worst.1, worst.2
    );
    assert!(
        worst.0 <= TOLERANCE,
        "basic set: error {:e} > {TOLERANCE:e} (input {}, output {})",
        worst.0,
        worst.1,
        worst.2
    );
}
