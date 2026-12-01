//! The WESL block library `bevy_prism::particles::*` on the GPU (kernel
//! `assets/shaders/particles_blocks.wesl`) against a CPU reference: hashes bit-identical, the rest
//! within 1e-4 (the difference is only floating-point arithmetic and trigonometry), plus the
//! properties each block promises (a shape stays on its surface, a vortex is tangential, a
//! rotation takes +Y to the axis, ...). The lookup tables of `#[curve]`/`#[gradient]` are checked
//! against `ParticleCurve::sample_baked` / `ParticleGradient::sample_baked`.
//!
//!   cargo test -p prism_particles --test blocks

use std::f32::consts::TAU;

use bevy::math::{IVec4, Quat, UVec2, UVec3, UVec4, Vec2, Vec3, Vec4};
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_particles::prelude::*;
use prism_particles::{ParticleCurve, ParticleGradient};
use prism_test::{GpuTestContext, prism_test};

const K: usize = 128;
const N: usize = 2048;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles_blocks.wesl", entry = "main")]
struct ParticlesBlocks {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles_lut.wesl", entry = "main")]
struct ParticlesLut {
    #[storage(read)]
    input: GpuBuffer<f32>,
    #[storage(read)]
    tables: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

// ---------------------------------------------------------------------------
// CPU reference (the same operations, in the same order, as the WESL)
// ---------------------------------------------------------------------------

fn lcg(x: u32) -> u32 {
    x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

fn pcg(v: u32) -> u32 {
    let state = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

fn pcg2d(p: UVec2) -> UVec2 {
    let mut v = UVec2::new(lcg(p.x), lcg(p.y));
    for _ in 0..2 {
        v.x = v.x.wrapping_add(v.y.wrapping_mul(1_664_525));
        v.y = v.y.wrapping_add(v.x.wrapping_mul(1_664_525));
        v = UVec2::new(v.x ^ (v.x >> 16), v.y ^ (v.y >> 16));
    }
    v
}

fn pcg3d(p: UVec3) -> UVec3 {
    let mut v = UVec3::new(lcg(p.x), lcg(p.y), lcg(p.z));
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
    let mut v = UVec4::new(lcg(p.x), lcg(p.y), lcg(p.z), lcg(p.w));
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

fn signed_unit(v: u32) -> f32 {
    (v >> 8) as f32 / 8_388_607.5 - 1.0
}

fn random(seed: u32) -> f32 {
    unit(pcg(seed))
}

fn hash_seed(a: u32, b: u32) -> u32 {
    pcg(a ^ pcg(b.wrapping_add(0x9e37_79b9)))
}

fn random2(s: u32) -> Vec2 {
    let h = pcg2d(UVec2::new(s, s ^ 0x68e3_1da4));
    Vec2::new(signed_unit(h.x), signed_unit(h.y))
}

fn random3(s: u32) -> Vec3 {
    let h = pcg3d(UVec3::new(s, s ^ 0x68e3_1da4, s.wrapping_add(0xb529_7a4d)));
    Vec3::new(signed_unit(h.x), signed_unit(h.y), signed_unit(h.z))
}

fn random4(s: u32) -> Vec4 {
    let h = pcg4d(UVec4::new(
        s,
        s ^ 0x68e3_1da4,
        s.wrapping_add(0xb529_7a4d),
        s ^ 0x1b87_3593,
    ));
    Vec4::new(
        signed_unit(h.x),
        signed_unit(h.y),
        signed_unit(h.z),
        signed_unit(h.w),
    )
}

fn random_direction(s: u32) -> Vec3 {
    let z = random(s) * 2.0 - 1.0;
    let a = random(s ^ 0x2545_f491) * TAU;
    let r = (1.0 - z * z).max(0.0).sqrt();
    Vec3::new(r * a.cos(), r * a.sin(), z)
}

fn random_in_sphere(s: u32) -> Vec3 {
    random_direction(s) * random(s ^ 0x7f4a_7c15).powf(1.0 / 3.0)
}

fn random_in_disc(s: u32) -> Vec3 {
    let r = random(s).sqrt();
    let a = random(s ^ 0x2545_f491) * TAU;
    Vec3::new(r * a.cos(), 0.0, r * a.sin())
}

/// Position and direction of a shape.
type Shape = (Vec3, Vec3);

fn sphere(s: u32, radius: f32, thickness: f32) -> Shape {
    let d = random_direction(s);
    let r = 1.0 + (random(s ^ 0x7f4a_7c15).powf(1.0 / 3.0) - 1.0) * thickness.clamp(0.0, 1.0);
    (d * radius * r, d)
}

fn hemisphere(s: u32, radius: f32, thickness: f32) -> Shape {
    let (mut p, mut d) = sphere(s, radius, thickness);
    p.y = p.y.abs();
    d.y = d.y.abs();
    (p, d)
}

fn cone(s: u32, angle_deg: f32, radius: f32) -> Shape {
    let a = random(s) * TAU;
    let rn = random(s ^ 0x51).sqrt();
    let theta = angle_deg.to_radians() * random(s ^ 0xa3).sqrt();
    let radial = Vec3::new(a.cos(), 0.0, a.sin());
    (
        radial * radius * rn,
        Vec3::Y * theta.cos() + radial * theta.sin(),
    )
}

fn box_volume(s: u32, h: Vec3) -> Shape {
    let u = Vec3::new(random(s), random(s ^ 0x51), random(s ^ 0xa3)) * 2.0 - 1.0;
    (u * h, Vec3::Y)
}

fn box_surface(s: u32, h: Vec3) -> Shape {
    let a = Vec3::new(h.y * h.z, h.x * h.z, h.x * h.y);
    let total = 2.0 * (a.x + a.y + a.z);
    let pick = random(s ^ 0xc2b2_ae35) * total;
    let sgn = if random(s ^ 0x85eb_ca6b) < 0.5 {
        1.0
    } else {
        -1.0
    };
    let u = random(s) * 2.0 - 1.0;
    let v = random(s ^ 0x51) * 2.0 - 1.0;
    if pick < 2.0 * a.x {
        (Vec3::new(sgn * h.x, u * h.y, v * h.z), Vec3::X * sgn)
    } else if pick < 2.0 * (a.x + a.y) {
        (Vec3::new(u * h.x, sgn * h.y, v * h.z), Vec3::Y * sgn)
    } else {
        (Vec3::new(u * h.x, v * h.y, sgn * h.z), Vec3::Z * sgn)
    }
}

fn circle(s: u32, radius: f32) -> Shape {
    let a = random(s) * TAU;
    let d = Vec3::new(a.cos(), 0.0, a.sin());
    (d * radius, d)
}

fn disc(s: u32, radius: f32) -> Shape {
    (random_in_disc(s) * radius, Vec3::Y)
}

fn torus(s: u32, major: f32, minor: f32) -> Shape {
    let u = random(s) * TAU;
    let v = random(s ^ 0x51) * TAU;
    let ring = Vec3::new(u.cos(), 0.0, u.sin());
    let n = ring * v.cos() + Vec3::Y * v.sin();
    (ring * major + n * minor, n)
}

fn line(s: u32, a: Vec3, b: Vec3) -> Shape {
    (a.lerp(b, random(s)), Vec3::Y)
}

fn vortex(pos: Vec3, center: Vec3, axis: Vec3, strength: f32, radius: f32) -> Vec3 {
    let k = axis.normalize();
    let off = pos - center;
    let radial = off - k * off.dot(k);
    let d = radial.length();
    let r = radius.max(1e-4);
    let falloff = 1.0 / (1.0 + (d / r) * (d / r));
    k.cross(radial) / r.max(1e-4) * strength * falloff * 2.0
}

fn attractor(pos: Vec3, center: Vec3, strength: f32, softening: f32) -> Vec3 {
    let d = center - pos;
    let r2 = d.dot(d) + softening * softening;
    d * (strength / (r2 * r2.sqrt()))
}

// --- perlin4 (the same as tests/lib_noise.rs in prism_shader) ---

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn g4(c: IVec4) -> Vec4 {
    let k = (pcg4d(c.as_uvec4()).x & 31) as usize;
    let (zero, signs) = (k / 8, k % 8);
    let sg = |bit: usize| if signs >> bit & 1 == 0 { 1.0 } else { -1.0 };
    let mut v = [0.0f32; 4];
    let mut bit = 2usize;
    for (axis, slot) in v.iter_mut().enumerate() {
        if axis != zero {
            *slot = sg(bit);
            bit = bit.wrapping_sub(1);
        }
    }
    Vec4::from_array(v)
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

const O1: Vec3 = Vec3::new(5.31, -3.77, 2.93);
const O2: Vec3 = Vec3::new(-4.19, 1.37, 6.53);

fn turbulence(pos: Vec3, time: f32, frequency: f32, strength: f32) -> Vec3 {
    let p = pos * frequency;
    Vec3::new(
        perlin4(p.extend(time)),
        perlin4((p + O1).extend(time)),
        perlin4((p + O2).extend(time)),
    ) * strength
}

fn potential(p: Vec3, t: f32) -> Vec3 {
    Vec3::new(
        perlin4(p.extend(t)),
        perlin4((p + O1).extend(t)),
        perlin4((p + O2).extend(t)),
    )
}

const CURL_EPS: f32 = 0.05;

fn curl_noise(pos: Vec3, time: f32) -> Vec3 {
    let e = CURL_EPS;
    let px = potential(pos + Vec3::X * e, time) - potential(pos - Vec3::X * e, time);
    let py = potential(pos + Vec3::Y * e, time) - potential(pos - Vec3::Y * e, time);
    let pz = potential(pos + Vec3::Z * e, time) - potential(pos - Vec3::Z * e, time);
    Vec3::new(py.z - pz.y, pz.x - px.z, px.y - py.x) / (2.0 * e)
}

fn fade_in_out(t: f32, fade_in: f32, fade_out: f32) -> f32 {
    let a = (t / fade_in.max(1e-6)).clamp(0.0, 1.0);
    let b = ((1.0 - t) / fade_out.max(1e-6)).clamp(0.0, 1.0);
    a.min(b)
}

fn align_to_axis(axis: Vec3) -> Vec4 {
    let len = axis.length();
    if len < 1e-6 {
        return Vec4::new(0.0, 0.0, 0.0, 1.0);
    }
    let a = axis / len;
    let c = Vec3::Y.dot(a);
    if c < -0.999_999 {
        return Vec4::new(1.0, 0.0, 0.0, 0.0);
    }
    Vec3::Y.cross(a).extend(1.0 + c).normalize()
}

fn hsv_to_rgb(hsv: Vec3) -> Vec3 {
    let k = Vec3::new(5.0, 3.0, 1.0);
    let p = (k + Vec3::splat(hsv.x * 6.0)) % Vec3::splat(6.0);
    let t = p.min(Vec3::splat(4.0) - p).clamp(Vec3::ZERO, Vec3::ONE);
    Vec3::splat(hsv.z) - hsv.z * hsv.y * t
}

/// The kernel's outputs for one input.
struct Out([f32; K]);

impl Out {
    fn put(&mut self, at: usize, v: &[f32]) {
        self.0[at..at + v.len()].copy_from_slice(v);
    }

    fn shape(&mut self, at: usize, (position, direction): Shape) {
        self.put(at, &position.to_array());
        self.put(at + 3, &direction.to_array());
    }
}

fn reference(i: usize, p: Vec4) -> [f32; K] {
    let s = (i as u32).wrapping_mul(2_654_435_761).wrapping_add(12345);
    let mut o = Out([0.0; K]);
    o.put(0, &[random(s)]);
    o.put(1, &[-2.0 + (6.0 - -2.0) * random(s)]);
    o.put(2, &random2(s).to_array());
    o.put(4, &random3(s).to_array());
    o.put(7, &random4(s).to_array());
    o.put(11, &random_direction(s).to_array());
    o.put(14, &random_in_sphere(s).to_array());
    o.put(17, &random_in_disc(s).to_array());
    o.put(20, &[(hash_seed(s, 7) >> 8) as f32]);
    o.put(21, &[(p.x + 8.0) / 16.0]);
    o.put(22, &[((p.x * 2.0 + 8.0) / 16.0).clamp(0.0, 1.0)]);
    let damp = (-3.0f32 * 0.05).exp();
    o.put(23, &[p.y + (p.x - p.y) * damp]);
    let v = p.truncate();
    let b = Vec3::new(p.z, p.x, p.y);
    o.put(24, &(b + (v - b) * damp).to_array());
    o.put(
        27,
        &hsv_to_rgb(Vec3::new((p.x * 0.1).rem_euclid(1.0), 0.7, 0.9)).to_array(),
    );
    o.put(
        30,
        &(Quat::from_axis_angle(Vec3::new(1.0, 2.0, 3.0).normalize(), 0.7) * v).to_array(),
    );
    o.put(33, &random_direction(s).to_array());
    o.shape(36, sphere(s, 2.0, 0.5));
    o.shape(42, hemisphere(s, 2.0, 1.0));
    o.shape(48, cone(s, 25.0, 0.5));
    o.shape(54, box_volume(s, Vec3::new(1.0, 2.0, 3.0)));
    o.shape(60, box_surface(s, Vec3::new(1.0, 2.0, 3.0)));
    o.shape(66, circle(s, 1.5));
    o.shape(72, disc(s, 1.5));
    o.shape(78, torus(s, 2.0, 0.5));
    o.shape(84, line(s, Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0)));
    o.put(90, &(v + Vec3::new(0.0, -9.8, 0.0) * 0.016).to_array());
    o.put(93, &(v * (-0.8f32 * 0.016).exp()).to_array());
    o.put(96, &(v * (1.0 - 0.8f32 * 0.016).max(0.0)).to_array());
    o.put(
        99,
        &vortex(v, Vec3::new(0.5, 0.0, 0.0), Vec3::Y, 3.0, 2.0).to_array(),
    );
    o.put(
        102,
        &attractor(v, Vec3::new(1.0, 2.0, 3.0), 5.0, 0.3).to_array(),
    );
    o.put(105, &turbulence(v, p.w, 0.7, 2.0).to_array());
    o.put(108, &curl_noise(v * 0.5, p.w).to_array());
    let t = (p.x * 0.37).rem_euclid(1.0);
    let f = fade_in_out(t, 0.2, 0.3);
    o.put(111, &[f]);
    o.put(112, &[f * f * (3.0 - 2.0 * f)]);
    o.put(113, &[((p.y.abs() * 12.0) as u32 % 16) as f32]);
    let tl = (p.z * 0.31).rem_euclid(1.0);
    o.put(114, &[((tl * 16.0) as u32).min(15) as f32]);
    o.put(115, &[p.x + 2.0 * 0.1]);
    o.put(116, &[(-v.x).atan2(v.y)]);
    let al = align_to_axis(v);
    o.put(117, &al.to_array());
    let q = Quat::from_axis_angle(v.normalize(), 0.9) * Quat::from_vec4(al);
    o.put(121, &q.to_array());
    o.0
}

/// Names of the outputs, for the failure message.
fn name(j: usize) -> &'static str {
    const RANGES: &[(usize, &str)] = &[
        (0, "random"),
        (1, "random_range"),
        (2, "random2"),
        (4, "random3"),
        (7, "random4"),
        (11, "random_direction"),
        (14, "random_in_sphere"),
        (17, "random_in_disc"),
        (20, "hash_seed"),
        (21, "remap"),
        (22, "remap_clamped"),
        (23, "smooth_damp"),
        (24, "smooth_damp3"),
        (27, "hsv_to_rgb"),
        (30, "rotate_around_axis"),
        (33, "point"),
        (36, "sphere"),
        (42, "hemisphere"),
        (48, "cone"),
        (54, "box_volume"),
        (60, "box_surface"),
        (66, "circle"),
        (72, "disc"),
        (78, "torus"),
        (84, "line"),
        (90, "gravity"),
        (93, "drag"),
        (96, "linear_drag"),
        (99, "vortex"),
        (102, "attractor"),
        (105, "turbulence"),
        (108, "curl_noise"),
        (111, "fade_in_out"),
        (112, "scale_in_out"),
        (113, "flipbook_frame"),
        (114, "flipbook_frame_over_life"),
        (115, "spin"),
        (116, "face_velocity"),
        (117, "align_to_axis"),
        (121, "face_velocity_quat"),
        (125, "unused"),
    ];
    RANGES
        .iter()
        .rev()
        .find(|(at, _)| *at <= j)
        .map_or("?", |(_, n)| n)
}

/// Deterministic inputs: xyzw in [-8, 8].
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

fn run_blocks(gpu: &mut GpuTestContext, data: &[Vec4]) -> Vec<f32> {
    gpu.app().add_plugins(PrismParticlesPlugin);
    let input = gpu.buffer(data.to_vec());
    let out = gpu.buffer_uninit::<f32>((data.len() * K) as u64);
    gpu.run(
        ParticlesBlocks {
            input: input.clone(),
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    gpu.read(&out)
}

fn v3(row: &[f32], at: usize) -> Vec3 {
    Vec3::new(row[at], row[at + 1], row[at + 2])
}

#[prism_test]
fn blocks_match_the_cpu_and_keep_their_promises(gpu: &mut GpuTestContext) {
    let data = inputs();
    let got = run_blocks(gpu, &data);

    // 1. Against the CPU reference: hashes exact, the rest within 1e-4.
    let mut worst = vec![0.0f32; K];
    for (i, p) in data.iter().enumerate() {
        let want = reference(i, *p);
        for j in 0..K {
            let g = got[i * K + j];
            let e = (g - want[j]).abs();
            if j == 20 {
                assert_eq!(g, want[j], "hash_seed, input {i}");
            }
            // Quaternions may flip sign with the half-turn special case: not for these inputs.
            worst[j] = worst[j].max(e);
        }
    }
    let mut report = Vec::new();
    for (j, e) in worst.iter().enumerate() {
        report.push((name(j), *e));
    }
    let mut by_block: Vec<(&str, f32)> = Vec::new();
    for (n, e) in report {
        match by_block.last_mut() {
            Some((last, worst)) if *last == n => *worst = worst.max(e),
            _ => by_block.push((n, e)),
        }
    }
    for (n, e) in &by_block {
        println!("blocks: {n}: max error {e:e}");
    }
    for (n, e) in &by_block {
        // The curl is a finite difference of 4D noise (1/(2 * 0.05) amplification).
        let tol = if *n == "curl_noise" { 5e-4 } else { 1e-4 };
        assert!(*e <= tol, "block `{n}`: error {e:e} > {tol:e}");
    }

    // 2. Properties, on the GPU outputs.
    let (mut face_vel_err, mut align_err, mut roll_err) = (0.0f32, 0.0f32, 0.0f32);
    let mut surface_x_faces = 0usize;
    let (mut sphere_vol, mut sphere_n) = (0.0f32, 0usize);
    let mut means = [0.0f32; 3];
    for (i, p) in data.iter().enumerate() {
        let row = &got[i * K..(i + 1) * K];
        let v = p.truncate();
        // random ranges
        assert!((0.0..1.0).contains(&row[0]), "random in [0, 1)");
        assert!((-2.0..6.0).contains(&row[1]), "random_range in [lo, hi)");
        assert!(
            v3(row, 4).abs().max_element() <= 1.0 + 1e-6,
            "random3 in [-1, 1]"
        );
        assert!(
            (v3(row, 11).length() - 1.0).abs() < 1e-4,
            "random_direction is a unit vector"
        );
        assert!(
            v3(row, 14).length() <= 1.0 + 1e-5,
            "random_in_sphere is in the unit ball"
        );
        let disc = v3(row, 17);
        assert!(
            disc.y == 0.0 && disc.length() <= 1.0 + 1e-5,
            "random_in_disc is in the XZ disc"
        );
        means[0] += row[0];
        means[1] += row[2];
        means[2] += row[4];
        // shapes
        assert!(
            (v3(row, 33).length() - 1.0).abs() < 1e-4,
            "point emits unit directions"
        );
        let (sp, sd) = (v3(row, 36), v3(row, 39));
        assert!(
            (sd.length() - 1.0).abs() < 1e-4 && sp.length() <= 2.0 + 1e-4,
            "sphere"
        );
        assert!(sp.normalize().dot(sd) > 0.999, "sphere emits outward");
        sphere_vol += (sp.length() / 2.0).powi(3);
        sphere_n += 1;
        let (hp, hd) = (v3(row, 42), v3(row, 45));
        assert!(hp.y >= 0.0 && hd.y >= 0.0, "hemisphere is the upper half");
        let (cp, cd) = (v3(row, 48), v3(row, 51));
        assert!(
            cp.y == 0.0 && (cp.x * cp.x + cp.z * cp.z).sqrt() <= 0.5 + 1e-5,
            "cone base"
        );
        assert!((cd.length() - 1.0).abs() < 1e-4, "cone directions are unit");
        assert!(
            cd.angle_between(Vec3::Y) <= 25.0f32.to_radians() + 1e-3,
            "cone half-angle"
        );
        let (bp, bd) = (v3(row, 54), v3(row, 57));
        assert!(bp.abs().cmple(Vec3::new(1.0, 2.0, 3.0) + 1e-5).all() && bd == Vec3::Y);
        let (fp, fd) = (v3(row, 60), v3(row, 63));
        let h = Vec3::new(1.0, 2.0, 3.0);
        let on_face = (fp.abs() - h).abs().min_element() < 1e-5;
        assert!(on_face, "box_surface is on a face: {fp:?}");
        assert!(
            (fd.length() - 1.0).abs() < 1e-5 && fd.dot(fp) > 0.0,
            "box_surface normal"
        );
        surface_x_faces += usize::from(fd.x != 0.0);
        let (ccp, ccd) = (v3(row, 66), v3(row, 69));
        assert!(
            (ccp.length() - 1.5).abs() < 1e-4 && ccp.y == 0.0 && ccd.dot(ccp) > 0.0,
            "circle"
        );
        let (dp, dd) = (v3(row, 72), v3(row, 75));
        assert!(
            dp.y == 0.0 && dp.length() <= 1.5 + 1e-4 && dd == Vec3::Y,
            "disc"
        );
        let (tp, td) = (v3(row, 78), v3(row, 81));
        let ring = Vec3::new(tp.x, 0.0, tp.z).normalize() * 2.0;
        assert!(
            ((tp - ring).length() - 0.5).abs() < 1e-3,
            "torus tube radius"
        );
        assert!((td.length() - 1.0).abs() < 1e-4, "torus normal");
        let (lp, _) = (v3(row, 84), v3(row, 87));
        assert!(
            lp.cross(Vec3::new(1.0, 2.0, 3.0)).length() < 1e-4,
            "line is on the segment"
        );
        // forces
        let a = v3(row, 99);
        let radial = Vec3::new(v.x - 0.5, 0.0, v.z);
        assert!(
            a.dot(Vec3::Y).abs() < 1e-4 && a.dot(radial).abs() < 1e-3,
            "vortex is tangential"
        );
        let at = v3(row, 102);
        let to_c = Vec3::new(1.0, 2.0, 3.0) - v;
        assert!(
            at.dot(to_c) > 0.0 && at.cross(to_c).length() < 1e-3 * (1.0 + at.length()),
            "attractor"
        );
        assert!(row[116].abs() <= std::f32::consts::PI + 1e-5);
        // orientation: the quaternion takes +Y to the velocity direction
        let dir = v.normalize();
        let q = Quat::from_xyzw(row[117], row[118], row[119], row[120]);
        align_err = align_err.max((q * Vec3::Y - dir).length());
        let q2 = Quat::from_xyzw(row[121], row[122], row[123], row[124]);
        roll_err = roll_err.max((q2 * Vec3::Y - dir).length());
        // face_velocity: rotating the sprite's +Y (0, 1) by the angle points at (vr, vu)
        let th = row[116];
        let up = Vec2::new(-th.sin(), th.cos());
        let want = Vec2::new(v.x, v.y).normalize();
        face_vel_err = face_vel_err.max((up - want).length());
    }
    let n = data.len() as f32;
    assert!(
        (means[0] / n - 0.5).abs() < 0.03,
        "random mean {}",
        means[0] / n
    );
    assert!(
        (means[1] / n).abs() < 0.05 && (means[2] / n).abs() < 0.05,
        "randomN means"
    );
    // thickness 0.5: radius = r * (1 + (cbrt(u) - 1) / 2); E[(r/R)^3] is between the surface (1)
    // and the volume (1/2).
    let vol = sphere_vol / sphere_n as f32;
    assert!(
        (0.6..0.95).contains(&vol),
        "sphere thickness 0.5: mean (r/R)^3 {vol}"
    );
    // box_surface is area-weighted: the ±X faces hold ay / (ax + ay + az) of the area.
    let frac_x = surface_x_faces as f32 / n;
    let want_x = 6.0 / (6.0 + 3.0 + 2.0);
    assert!(
        (frac_x - want_x).abs() < 0.04,
        "box_surface X faces {frac_x} vs {want_x}"
    );
    assert!(align_err < 1e-3, "align_to_axis: {align_err}");
    assert!(
        roll_err < 1e-3,
        "face_velocity_quat keeps +Y on the velocity: {roll_err}"
    );
    assert!(face_vel_err < 1e-3, "face_velocity: {face_vel_err}");
    println!(
        "blocks: properties hold; align {align_err:e}, roll {roll_err:e}, face_velocity {face_vel_err:e}"
    );
}

#[test]
fn smooth_damp_does_not_depend_on_the_step() {
    // Two steps of dt = one of 2 * dt: the formula is `target + (cur - target) * exp(-rate * dt)`.
    let (rate, cur, target) = (3.0f32, 4.0f32, -1.0f32);
    let step = |c: f32, dt: f32| target + (c - target) * (-rate * dt).exp();
    assert!((step(step(cur, 0.05), 0.05) - step(cur, 0.1)).abs() < 1e-6);
}

#[test]
fn curl_noise_is_divergence_free() {
    // The finite-difference divergence of the (finite-difference) curl cancels term by term.
    let h = CURL_EPS;
    let mut worst = 0.0f32;
    let mut size = 0.0f32;
    for k in 0..64 {
        let p = Vec3::new(
            0.37 * k as f32 - 5.0,
            1.3 - 0.21 * k as f32,
            0.11 * k as f32,
        );
        let t = 0.05 * k as f32;
        let d = (curl_noise(p + Vec3::X * h, t).x - curl_noise(p - Vec3::X * h, t).x
            + curl_noise(p + Vec3::Y * h, t).y
            - curl_noise(p - Vec3::Y * h, t).y
            + curl_noise(p + Vec3::Z * h, t).z
            - curl_noise(p - Vec3::Z * h, t).z)
            / (2.0 * h);
        worst = worst.max(d.abs());
        size = size.max(curl_noise(p, t).length());
    }
    assert!(size > 0.3, "the field is not zero: {size}");
    assert!(
        worst < 5e-3 * size.max(1.0) + 1e-3,
        "divergence {worst} (field size {size})"
    );
}

#[prism_test]
fn lut_samplers_match_the_baked_tables(gpu: &mut GpuTestContext) {
    gpu.app().add_plugins(PrismParticlesPlugin);
    let curve = ParticleCurve::keys([(0.0, 0.2), (0.3, 1.0), (0.8, 0.1), (1.0, 0.6)]).smooth();
    let fire = ParticleGradient::keys([
        (0.0, LinearRgba::new(1.0, 0.9, 0.5, 0.0)),
        (0.2, LinearRgba::new(1.0, 0.4, 0.1, 1.0)),
        (1.0, LinearRgba::new(0.1, 0.1, 0.12, 0.0)),
    ]);
    let (cl, gl) = (curve.bake(), fire.bake());
    let tables: Vec<Vec4> = cl.iter().chain(gl.iter()).copied().collect();
    assert_eq!(tables.len(), 16 + 64);
    let ts: Vec<f32> = (0..1000).map(|i| -0.1 + 1.2 * i as f32 / 999.0).collect();
    let input = gpu.buffer(ts.clone());
    let out = gpu.buffer_uninit::<f32>((ts.len() * 5) as u64);
    let tables = gpu.buffer(tables);
    gpu.run(
        ParticlesLut {
            input: input.clone(),
            tables,
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = 0.0f32;
    for (i, t) in ts.iter().enumerate() {
        let c = ParticleCurve::sample_baked(&cl, *t);
        let g = ParticleGradient::sample_baked(&gl, *t);
        let row = &got[i * 5..i * 5 + 5];
        worst = worst.max((row[0] - c).abs()).max(
            (Vec4::new(row[1], row[2], row[3], row[4]) - g)
                .abs()
                .max_element(),
        );
    }
    println!("lut samplers: max error {worst:e}");
    assert!(worst < 1e-5, "GPU samplers vs baked tables: {worst:e}");
    // And the baked table follows the curve itself closely.
    for t in [0.0, 0.1, 0.45, 0.9, 1.0] {
        assert!(
            (ParticleCurve::sample_baked(&cl, t) - curve.sample(t)).abs() < 0.02,
            "t = {t}"
        );
    }
}
