//! BRDFs of the built-in shading models (prism-0cz.2, `docs/phase-5-design.md` §2.4/§6.2): the
//! `light()` of `bevy_prism::shading::{toon, foliage, cloth}` evaluated in a kernel
//! (`shaders/shading_brdf.wesl`) over 64 random directions, against the same math on the CPU:
//! error ≤ 1e-4 × max(1, |ref|). Two surfaces: one with `Surface.custom = 0` (the defaults) and
//! one with explicit parameters. Samples closer than 1e-3 to a `Toon` step (`step`) are left out.
//!
//!   cargo test -p prism_material --test shading_brdf

use bevy::math::{Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_material::PrismMaterialPlugin;
use prism_test::{GpuTestContext, prism_test};

const N: usize = 64;
const RADIANCE: Vec3 = Vec3::new(1.0, 0.8, 0.6);
const PI: f32 = std::f32::consts::PI;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/shading_brdf.wesl", entry = "main")]
struct ShadingBrdf {
    #[storage(read)]
    dirs: GpuBuffer<Vec4>,
    #[storage(read)]
    surf: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<Vec4>,
}

#[derive(Clone, Copy, Debug)]
struct Surf {
    base: Vec3,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    thickness: f32,
    shadow: f32,
    custom: [Vec4; 3],
}

impl Surf {
    fn pack(&self) -> Vec<Vec4> {
        let mut v = vec![
            self.base.extend(self.metallic),
            Vec4::new(
                self.roughness,
                self.reflectance,
                self.thickness,
                self.shadow,
            ),
        ];
        v.extend(self.custom);
        v
    }
}

#[derive(Clone, Copy, Debug)]
struct Dir {
    n: Vec3,
    v: Vec3,
    l: Vec3,
    directional: bool,
}

fn param(v: f32, fallback: f32) -> f32 {
    if v != 0.0 { v } else { fallback }
}

fn step(edge: f32, x: f32) -> f32 {
    if x >= edge { 1.0 } else { 0.0 }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn fract(x: f32) -> f32 {
    x - x.floor()
}

fn diffuse_color(s: &Surf) -> Vec3 {
    s.base * (1.0 - s.metallic)
}

fn f0(s: &Surf) -> Vec3 {
    Vec3::splat(0.16 * s.reflectance * s.reflectance).lerp(s.base, s.metallic)
}

fn toon_steps(x01: f32, bands: f32, soft: f32) -> f32 {
    let x = sat(x01) * bands;
    let w = soft.clamp(0.0001, 1.0);
    (x.floor() + smoothstep(1.0 - w, 1.0, fract(x))) / bands
}

/// `None` = too close to a step (`step`) to compare.
fn toon(d: &Dir, s: &Surf, c: Vec4) -> Option<Vec3> {
    let bands = param(c.x, 3.0).round().max(1.0);
    let highlight = param(c.y, 0.04);
    let rim_strength = param(c.z, 0.5);
    let soft = param(c.w, 0.08);
    let shadow = step(0.5, s.shadow);
    let ndl = d.n.dot(d.l);
    let lit = toon_steps(ndl, bands, soft) * shadow;
    let mut col = diffuse_color(s) / PI * lit;
    let h = (d.l + d.v).normalize();
    let ndh = d.n.dot(h);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    if near(ndh, 1.0 - highlight) || near(ndl, 0.0) {
        return None;
    }
    let spec = step(1.0 - highlight, ndh) * step(0.0, ndl) * shadow;
    col += f0(s) * spec * (4.0 / PI);
    if d.directional {
        let fresnel = 1.0 - sat(d.n.dot(d.v));
        if near(fresnel, 0.7) {
            return None;
        }
        let rim = step(0.7, fresnel) * step(0.0, ndl) * rim_strength * shadow;
        col += s.base * rim / PI;
    }
    Some(col * RADIANCE)
}

fn d_ggx(r: f32, ndh: f32) -> f32 {
    let a = ndh * r;
    let k = r / (1.0 - ndh * ndh + a * a);
    k * k / PI
}

fn v_smith(r: f32, ndv: f32, ndl: f32) -> f32 {
    let a2 = r * r;
    let lv = ndl * ((ndv - a2 * ndv) * ndv + a2).sqrt();
    let ll = ndv * ((ndl - a2 * ndl) * ndl + a2).sqrt();
    0.5 / (lv + ll)
}

fn f_schlick(f0: Vec3, vdh: f32) -> Vec3 {
    f0 + (Vec3::ONE - f0) * (1.0 - vdh).powf(5.0)
}

fn foliage(d: &Dir, s: &Surf, c: Vec4) -> Vec3 {
    let wrap = param(c.x, 0.5);
    let translucency = param(c.y, 0.6);
    let spec_strength = param(c.z, 0.3);
    let thickness = param(s.thickness, 1.0);
    let ndl = d.n.dot(d.l);
    let diffuse = diffuse_color(s) / PI * sat((ndl + wrap) / (1.0 + wrap));
    let back = s.base / PI * sat(-ndl) * translucency / thickness;
    let h = (d.l + d.v).normalize();
    let ndv = d.n.dot(d.v).max(0.0001);
    let ndlc = sat(ndl);
    let ndh = sat(d.n.dot(h));
    let ldh = sat(d.l.dot(h));
    let r = (s.roughness * s.roughness).max(0.089 * 0.089);
    let spec = d_ggx(r, ndh) * v_smith(r, ndv, ndlc) * f_schlick(f0(s), ldh) * ndlc * spec_strength;
    (diffuse + back + spec) * RADIANCE * s.shadow
}

fn cloth(d: &Dir, s: &Surf, c: Vec4) -> Vec3 {
    let sq = s.base.max(Vec3::ZERO).map(f32::sqrt);
    let sheen_color = Vec3::new(param(c.x, sq.x), param(c.y, sq.y), param(c.z, sq.z));
    let sr = param(c.w, 0.5).clamp(0.07, 1.0);
    let ndl = sat(d.n.dot(d.l));
    let ndv = d.n.dot(d.v).max(0.0001);
    let h = (d.l + d.v).normalize();
    let ndh = sat(d.n.dot(h));
    let alpha = (sr * sr).max(0.0001);
    let inv = 1.0 / alpha;
    let sin2h = (1.0 - ndh * ndh).max(0.0078125);
    let dc = (2.0 + inv) * sin2h.powf(inv * 0.5) / (2.0 * PI);
    let vn = sat(1.0 / (4.0 * (ndl + ndv - ndl * ndv)));
    let sheen = sheen_color * dc * vn;
    (diffuse_color(s) / PI + sheen) * RADIANCE * ndl * s.shadow
}

fn dirs() -> Vec<Dir> {
    let mut st = 0x2545_f491u32;
    let mut next = || {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        (st >> 8) as f32 / 16_777_216.0
    };
    let mut unit = || loop {
        let p = Vec3::new(next(), next(), next()) * 2.0 - Vec3::ONE;
        let l = p.length();
        if l > 0.1 && l <= 1.0 {
            break p / l;
        }
    };
    (0..N)
        .map(|i| {
            let n = unit();
            let v = loop {
                let v = unit();
                if n.dot(v) > 0.05 {
                    break v;
                }
            };
            // Three in four on the front (the rest test the back side: translucency, cutoffs).
            let l = loop {
                let l = unit();
                if (i % 4 == 3) == (n.dot(l) < 0.0) {
                    break l;
                }
            };
            Dir {
                n,
                v,
                l,
                directional: i % 2 == 0,
            }
        })
        .collect()
}

fn surfaces() -> [Surf; 2] {
    [
        Surf {
            base: Vec3::new(0.8, 0.3, 0.1),
            metallic: 0.0,
            roughness: 0.5,
            reflectance: 0.5,
            thickness: 0.0,
            shadow: 1.0,
            custom: [Vec4::ZERO; 3],
        },
        Surf {
            base: Vec3::new(0.2, 0.6, 0.9),
            metallic: 0.3,
            roughness: 0.25,
            reflectance: 0.4,
            thickness: 0.5,
            shadow: 0.8,
            custom: [
                Vec4::new(4.0, 0.1, 0.8, 0.2),
                Vec4::new(0.8, 0.3, 0.6, 0.0),
                Vec4::new(0.9, 0.7, 0.4, 0.3),
            ],
        },
    ]
}

#[prism_test]
fn shading_brdfs_match_cpu(gpu: &mut GpuTestContext) {
    gpu.app().add_plugins(PrismMaterialPlugin);
    gpu.add_kernel::<ShadingBrdf>();
    let ds = dirs();
    let mut packed = Vec::with_capacity(N * 3);
    for d in &ds {
        packed.push(d.n.extend(0.0));
        packed.push(d.v.extend(0.0));
        packed.push(d.l.extend(if d.directional { 0.0 } else { 1.0 }));
    }
    let dirs_buf = gpu.buffer(packed);
    let names = ["toon", "foliage", "cloth"];
    let mut compared = [0usize; 3];
    for (si, s) in surfaces().iter().enumerate() {
        let surf = gpu.buffer(s.pack());
        let out = gpu.buffer(vec![Vec4::ZERO; N * 3]);
        gpu.run(
            ShadingBrdf {
                dirs: dirs_buf.clone(),
                surf,
                out: out.clone(),
            },
            Dispatch::threads(N as u32),
        );
        let got = gpu.read(&out);
        let mut worst = [0.0f32; 3];
        for (i, d) in ds.iter().enumerate() {
            let refs = [
                toon(d, s, s.custom[0]),
                Some(foliage(d, s, s.custom[1])),
                Some(cloth(d, s, s.custom[2])),
            ];
            for (m, r) in refs.into_iter().enumerate() {
                let Some(r) = r else { continue };
                compared[m] += 1;
                let g = got[3 * i + m].truncate();
                let e = (g - r).abs().max_element() / r.abs().max_element().max(1.0);
                worst[m] = worst[m].max(e);
                assert!(
                    e <= 1e-4,
                    "{} (surface {si}, direction {i}): GPU {g} vs CPU {r} (error {e:e})",
                    names[m]
                );
            }
        }
        println!(
            "surface {si}: max relative error toon {:e}, foliage {:e}, cloth {:e}",
            worst[0], worst[1], worst[2]
        );
    }
    println!("samples compared (toon, foliage, cloth): {compared:?}");
    assert!(
        compared[0] >= 2 * N - 8,
        "too many steps skipped: {compared:?}"
    );
}
