//! `bevy_prism::particles::view::sphere_in_view` (the per-view culling of the draw kernels) on the
//! GPU against Bevy's own frustum test for a perspective view (reverse-Z, infinite far plane, as
//! Bevy's cameras), and against the clip volume itself for a perspective and an orthographic one
//! (Bevy's `Frustum` reads an orthographic projection differently near its near plane).
//!
//!   cargo test -p prism_particles --test view_cull

use bevy::camera::primitives::{Frustum, Sphere};
use bevy::math::{Mat4, Vec3, Vec3A, Vec4};
use bevy::shape::ViewFrustum;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_particles::prelude::*;
use prism_test::{GpuTestContext, prism_test};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles_view.wesl", entry = "main")]
struct ParticlesView {
    #[storage(read)]
    input: GpuBuffer<Vec4>,
    #[storage(read)]
    mat: GpuBuffer<Vec4>,
    #[storage(write)]
    out: GpuBuffer<u32>,
}

fn lcg(x: &mut u32) -> f32 {
    *x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*x >> 8) as f32 / (1 << 24) as f32
}

fn run(gpu: &mut GpuTestContext, m: Mat4, spheres: &[Vec4]) -> Vec<u32> {
    let mat: Vec<Vec4> = (0..4).map(|i| m.col(i)).collect();
    let (input, mat) = (gpu.buffer(spheres.to_vec()), gpu.buffer(mat));
    let out = gpu.buffer_uninit::<u32>(spheres.len() as u64);
    gpu.run(
        ParticlesView {
            input: input.clone(),
            mat,
            out: out.clone(),
        },
        Dispatch::per_element(&input),
    );
    gpu.read(&out)
}

fn spheres(seed: u32, radius: f32) -> Vec<Vec4> {
    let mut seed = seed;
    (0..4096)
        .map(|_| {
            let p = Vec3::new(lcg(&mut seed), lcg(&mut seed), lcg(&mut seed)) * 60.0
                - Vec3::splat(30.0);
            p.extend(lcg(&mut seed) * radius)
        })
        .collect()
}

/// Is the point inside the clip volume (reverse-Z: `0 <= z <= w`)?
fn point_inside(m: Mat4, p: Vec3) -> bool {
    let c = m * p.extend(1.0);
    c.x.abs() <= c.w && c.y.abs() <= c.w && (0.0..=c.w).contains(&c.z)
}

/// The same test as Bevy's own `Frustum::intersects_sphere`, for the perspective view of a camera.
fn against_bevy(gpu: &mut GpuTestContext, clip_from_world: Mat4) {
    let frustum = Frustum(ViewFrustum::from_clip_from_world(&clip_from_world));
    let spheres = spheres(12345, 3.0);
    let got = run(gpu, clip_from_world, &spheres);
    let (mut inside, mut disagree) = (0, 0);
    for (s, g) in spheres.iter().zip(&got) {
        let want = frustum.intersects_sphere(
            &Sphere {
                center: Vec3A::from(s.truncate()),
                radius: s.w,
            },
            true,
        );
        inside += u32::from(want);
        disagree += u32::from(want != (*g == 1));
    }
    println!(
        "perspective: {inside} of {} inside, {disagree} disagree with Bevy",
        spheres.len()
    );
    assert!(
        inside > 100 && inside < 3900,
        "the scene has both kinds: {inside}"
    );
    assert!(disagree <= 4, "{disagree} spheres differ from Bevy's test");
}

/// Any view: a point is inside exactly when the clip volume says so (away from the planes), and a
/// sphere whose center is inside is never culled.
fn against_the_clip_volume(gpu: &mut GpuTestContext, m: Mat4, what: &str) {
    let points = spheres(777, 0.0);
    let got = run(gpu, m, &points);
    let (mut inside, mut wrong) = (0, 0);
    for (s, g) in points.iter().zip(&got) {
        let p = s.truncate();
        // Skip the points within a hair of a plane.
        let c = m * p.extend(1.0);
        let margin = [c.w - c.x.abs(), c.w - c.y.abs(), c.z, c.w - c.z]
            .into_iter()
            .fold(f32::MAX, f32::min);
        if margin.abs() < 1e-3 {
            continue;
        }
        let want = point_inside(m, p);
        inside += u32::from(want);
        wrong += u32::from(want != (*g == 1));
    }
    println!(
        "{what}: {inside} of {} points inside, {wrong} wrong",
        points.len()
    );
    assert!(
        inside > 50 && inside < 3900,
        "the scene has both kinds: {inside}"
    );
    assert_eq!(wrong, 0, "{what}: points");
    let balls = spheres(4242, 3.0);
    let got = run(gpu, m, &balls);
    let culled_inside = balls
        .iter()
        .zip(&got)
        .filter(|(s, g)| point_inside(m, s.truncate()) && **g == 0)
        .count();
    assert_eq!(
        culled_inside, 0,
        "{what}: spheres with their center in view are kept"
    );
}

// glam's projection helpers moved; the old names compute the same matrices.
#[allow(deprecated)]
#[prism_test]
fn spheres_are_culled_like_bevy_does(gpu: &mut GpuTestContext) {
    gpu.app().add_plugins(PrismParticlesPlugin);
    let view = Mat4::look_at_rh(
        Vec3::new(2.0, 3.0, 12.0),
        Vec3::new(-1.0, 0.5, 0.0),
        Vec3::Y,
    );
    let perspective = Mat4::perspective_infinite_reverse_rh(0.9, 1.6, 0.1) * view;
    against_bevy(gpu, perspective);
    against_the_clip_volume(gpu, perspective, "perspective");
    let ortho = Mat4::orthographic_rh(-8.0, 8.0, -5.0, 5.0, 40.0, 0.1) * view;
    against_the_clip_volume(gpu, ortho, "orthographic");
    // No bounds (a negative radius) are always inside.
    let always = run(gpu, perspective, &[Vec4::new(1000.0, 1000.0, 1000.0, -1.0)]);
    assert_eq!(always, vec![1]);
}
