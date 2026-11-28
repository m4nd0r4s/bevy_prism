//! `bevy_prism::color` na GPU (kernel `assets/shaders/lib_color.wesl`) contra uma referência
//! na CPU: erro absoluto ≤ 1e-5 (`docs/phase-3-design.md` §6.3).
//!
//!   cargo test -p prism_shader --test lib_color

#![allow(clippy::excessive_precision)] // constantes copiadas do WESL

use bevy::color::{ColorToComponents, Hsva, LinearRgba, Oklaba, Srgba};
use bevy::math::{Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const K: usize = 28;
const N: usize = 512;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_color.wesl", entry = "main")]
struct LibColor {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

fn inputs() -> Vec<Vec4> {
    let mut s = 0x9e37_79b9u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s >> 8) as f32 / 16_777_216.0
    };
    let mut v: Vec<Vec4> = (0..N - 4)
        .map(|_| Vec4::new(next(), next(), next(), next()))
        .collect();
    // Casos de borda: preto, branco, cinza (s = 0) e um primário.
    v.extend([
        Vec4::new(0.0, 0.0, 0.0, 0.0),
        Vec4::new(1.0, 1.0, 1.0, 1.0),
        Vec4::new(0.5, 0.5, 0.5, 0.3),
        Vec4::new(1.0, 0.0, 0.0, 0.6),
    ]);
    v
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

fn map3(c: Vec3, f: fn(f32) -> f32) -> Vec3 {
    Vec3::new(f(c.x), f(c.y), f(c.z))
}

fn oklab(c: Vec3) -> Vec3 {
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

fn rgb_to_hsv(c: Vec3) -> Vec3 {
    let mx = c.max_element();
    let mn = c.min_element();
    let d = mx - mn;
    let mut h = 0.0;
    if d > 0.0 {
        h = if mx == c.x {
            let h = (c.y - c.z) / d;
            if h < 0.0 { h + 6.0 } else { h }
        } else if mx == c.y {
            (c.z - c.x) / d + 2.0
        } else {
            (c.x - c.y) / d + 4.0
        };
        h /= 6.0;
    }
    let s = if mx > 0.0 { d / mx } else { 0.0 };
    Vec3::new(h, s, mx)
}

fn hsv_to_rgb(hsv: Vec3) -> Vec3 {
    let f = |k: f32| {
        let p = (k + hsv.x * 6.0) % 6.0;
        let t = p.min(4.0 - p).clamp(0.0, 1.0);
        hsv.z - hsv.z * hsv.y * t
    };
    Vec3::new(f(5.0), f(3.0), f(1.0))
}

fn blackbody(kelvin: f32) -> Vec3 {
    let t = kelvin.clamp(1000.0, 40000.0) / 100.0;
    let (r, g) = if t <= 66.0 {
        (1.0, 0.390_081_58 * t.ln() - 0.631_841_45)
    } else {
        (
            1.292_936_2 * (t - 60.0).powf(-0.133_204_76),
            1.129_890_9 * (t - 60.0).powf(-0.075_514_846),
        )
    };
    let b = if t >= 66.0 {
        1.0
    } else if t <= 19.0 {
        0.0
    } else {
        0.543_206_8 * (t - 10.0).ln() - 1.196_254_1
    };
    map3(
        Vec3::new(r, g, b).clamp(Vec3::ZERO, Vec3::ONE),
        srgb_to_linear,
    )
}

fn reference(v: Vec4) -> [f32; K] {
    let c = v.truncate();
    let mut o = [0.0f32; K];
    let mut put = |at: usize, p: Vec3| o[at..at + 3].copy_from_slice(&p.to_array());
    put(0, map3(c, srgb_to_linear));
    put(3, map3(c, linear_to_srgb));
    let lab = oklab(c);
    put(6, lab);
    put(9, oklab_to_linear(lab));
    let lch = Vec3::new(lab.x, lab.y.hypot(lab.z), lab.z.atan2(lab.y));
    put(12, lch);
    put(
        15,
        Vec3::new(lch.x, lch.y * lch.z.cos(), lch.y * lch.z.sin()),
    );
    put(18, rgb_to_hsv(c));
    put(21, hsv_to_rgb(c));
    put(25, blackbody(1000.0 + v.w * 39000.0));
    o[24] = c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    o
}

#[test]
fn reference_agrees_with_bevy_color() {
    // As referências da CPU usam as mesmas convenções do `bevy_color`.
    for v in inputs() {
        let c = v.truncate();
        let lin = LinearRgba::from(Srgba::new(c.x, c.y, c.z, 1.0)).to_vec3();
        assert!((lin - map3(c, srgb_to_linear)).abs().max_element() < 1e-5);
        let lab = Oklaba::from(LinearRgba::rgb(c.x, c.y, c.z));
        let ours = oklab(c);
        assert!(
            (Vec3::new(lab.lightness, lab.a, lab.b) - ours)
                .abs()
                .max_element()
                < 1e-4
        );
        let hsv = Hsva::from(Srgba::new(c.x, c.y, c.z, 1.0));
        let ours = rgb_to_hsv(c);
        assert!((hsv.value - ours.z).abs() < 1e-5 && (hsv.saturation - ours.y).abs() < 1e-5);
        if ours.y > 1e-3 {
            let dh = (hsv.hue / 360.0 - ours.x).abs();
            assert!(
                dh < 1e-4 || (1.0 - dh) < 1e-4,
                "hue {} vs {}",
                hsv.hue,
                ours.x
            );
        }
        assert!((hsv_to_rgb(rgb_to_hsv(c)) - c).abs().max_element() < 1e-5);
    }
}

#[prism_test]
fn color_matches_cpu(gpu: &mut GpuTestContext) {
    let data = inputs();
    let input = gpu.buffer(data.clone());
    let out = gpu.buffer_uninit::<f32>((N * K) as u64);
    gpu.run(
        LibColor {
            input: input.clone(),
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = (0.0f32, 0, 0);
    for (i, v) in data.iter().enumerate() {
        let want = reference(*v);
        for (j, w) in want.iter().enumerate() {
            let mut e = (got[i * K + j] - w).abs();
            // Matiz do Oklch: periódico em ±π e mal condicionado com pouco croma (indefinido
            // nos cinzas); compara o comprimento de arco C·Δh, que é o erro no plano (a, b).
            if j == 14 {
                e = e.min(std::f32::consts::TAU - e) * want[13];
            }
            if e > worst.0 {
                worst = (e, i, j);
            }
        }
    }
    println!(
        "lib_color: erro máximo {:e} (entrada {}, saída {})",
        worst.0, worst.1, worst.2
    );
    assert!(
        worst.0 <= 1e-5,
        "bevy_prism::color: erro {:e} > 1e-5",
        worst.0
    );
}
