//! `bevy_prism::scene::math` (Phase 5 §3.1, prism-0cz.3) on the GPU (kernel
//! `assets/shaders/lib_scene_math.wesl`) against the CPU (glam), with the `prism_test` preview
//! camera (infinite reversed-Z perspective): error ≤ 1e-4 × max(1, |ref|).
//!
//!   cargo test -p prism_shader --test lib_scene_math

use bevy::camera::{CameraProjection, PerspectiveProjection};
use bevy::math::{Mat4, Vec3, Vec4};
use bevy::transform::components::Transform;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_test::{GpuTestContext, prism_test};

const K: usize = 13;
const N: usize = 512;
const NEAR: f32 = 0.1;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/lib_scene_math.wesl", entry = "main")]
struct LibSceneMath {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(read)]
    mats: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<f32>,
}

/// (clip_from_view, world_from_view) of the preview camera (fov 0.7, 256×256).
fn camera() -> (Mat4, Mat4) {
    let clip_from_view = PerspectiveProjection {
        fov: 0.7,
        near: NEAR,
        aspect_ratio: 1.0,
        ..Default::default()
    }
    .get_clip_from_view();
    let world_from_view = Transform::from_xyz(0.0, 2.6, 6.0)
        .looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y)
        .to_matrix();
    (clip_from_view, world_from_view)
}

/// uv in [0, 1]², ndc_z in [0.01, 1] (up to 10 m).
fn inputs() -> Vec<Vec4> {
    let mut s = 0x9e37_79b9u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s >> 8) as f32 / 16_777_216.0
    };
    (0..N)
        .map(|_| Vec4::new(next(), next(), 0.01 + 0.99 * next(), 0.0))
        .collect()
}

fn reference(v: Vec4, world_from_clip: Mat4, clip_from_world: Mat4) -> [f32; K] {
    let ndc = Vec3::new(v.x * 2.0 - 1.0, 1.0 - v.y * 2.0, v.z);
    let back = (v.x * 2.0 - 1.0, v.y * 2.0 - 1.0);
    let back = (back.0 * 0.5 + 0.5, back.1 * -0.5 + 0.5);
    let p = world_from_clip.project_point3(ndc);
    let c = clip_from_world * p.extend(1.0);
    let q = c.truncate() / c.w;
    [
        ndc.x,
        ndc.y,
        back.0,
        back.1,
        NEAR,
        NEAR / v.z,
        p.x,
        p.y,
        p.z,
        q.x * 0.5 + 0.5,
        q.y * -0.5 + 0.5,
        q.z,
        1.0e9,
    ]
}

#[test]
fn cpu_reference_roundtrips() {
    let (clip_from_view, world_from_view) = camera();
    let clip_from_world = clip_from_view * world_from_view.inverse();
    for v in inputs() {
        let r = reference(v, clip_from_world.inverse(), clip_from_world);
        assert!((r[9] - v.x).abs() < 1e-4 && (r[10] - v.y).abs() < 1e-4);
        // The distance along the view of the reconstructed point = near / ndc_z.
        let view_z = -(world_from_view
            .inverse()
            .transform_point3(Vec3::new(r[6], r[7], r[8])))
        .z;
        assert!(
            (view_z - r[5]).abs() < 1e-4 * r[5].max(1.0),
            "{view_z} {}",
            r[5]
        );
    }
}

#[prism_test]
fn scene_math_matches_cpu(gpu: &mut GpuTestContext) {
    let (clip_from_view, world_from_view) = camera();
    let clip_from_world = clip_from_view * world_from_view.inverse();
    let world_from_clip = clip_from_world.inverse();
    let cols = |m: Mat4| [m.x_axis, m.y_axis, m.z_axis, m.w_axis];
    let mut mats = Vec::new();
    mats.extend(cols(world_from_clip));
    mats.extend(cols(clip_from_world));
    mats.extend(cols(clip_from_view));
    let data = inputs();
    let input = gpu.buffer(data.clone());
    let mats = gpu.buffer(mats);
    let out = gpu.buffer_uninit::<f32>((N * K) as u64);
    gpu.run(
        LibSceneMath {
            input: input.clone(),
            mats,
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    let got = gpu.read(&out);
    let mut worst = (0.0f32, 0, 0);
    for (i, v) in data.iter().enumerate() {
        for (j, w) in reference(*v, world_from_clip, clip_from_world)
            .iter()
            .enumerate()
        {
            let e = (got[i * K + j] - w).abs() / w.abs().max(1.0);
            if e > worst.0 {
                worst = (e, i, j);
            }
        }
    }
    println!(
        "lib_scene_math: max relative error {:e} (input {}, output {})",
        worst.0, worst.1, worst.2
    );
    assert!(
        worst.0 <= 1e-4,
        "bevy_prism::scene::math: error {:e} > 1e-4",
        worst.0
    );
}
