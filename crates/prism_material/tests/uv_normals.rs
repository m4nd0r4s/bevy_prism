//! `bevy_prism::uv::normal_from_height` (derivatives: fragment only) on the GPU, in a surface
//! material, against its analytic value (`assets/materials/normal_bump.wesl`): for a height that is
//! a linear function of the world position, the bump normal is the normal minus the surface
//! gradient of the height. The function takes `dpdx`/`dpdy` of the position and of the height; the
//! sphere's curvature makes the finite differences of a pixel an approximation, so the pixels
//! agree within a few levels and not exactly. The pure core `normal_from_gradient` is checked at
//! 1e-5 in `prism_shader/tests/lib_basic_set.rs`. Measured (M4 Pro): at most 2/255, mean 0.19.
//!
//!   cargo test -p prism_material --test uv_normals

use bevy::prelude::*;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(
    shader = "materials/normal_bump.wesl",
    model = Unlit,
    prepass = false,
    shadows = false
)]
struct Bump {
    #[param]
    mode: u32,
}

fn render(gpu: &mut GpuTestContext, mode: u32) -> Rgba8Image {
    gpu.render_preview_with(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            let mat = world.resource_mut::<Assets<Bump>>().add(Bump { mode });
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                MeshMaterial3d(mat),
                anchors.transforms[0],
            ));
        },
    )
}

/// `(max, mean)` of the channel difference over the disc at the center of the capture, which the
/// sphere fills.
fn disc_diff(a: &Rgba8Image, b: &Rgba8Image, radius: i32) -> (u8, f32) {
    let (cx, cy) = (a.width as i32 / 2, a.height as i32 / 2);
    let (mut max, mut sum, mut n) = (0u8, 0u64, 0u64);
    for y in 0..a.height as i32 {
        for x in 0..a.width as i32 {
            if (x - cx).pow(2) + (y - cy).pow(2) <= radius * radius {
                let (p, q) = (a.pixel(x as u32, y as u32), b.pixel(x as u32, y as u32));
                for c in 0..3 {
                    let d = p[c].abs_diff(q[c]);
                    max = max.max(d);
                    sum += u64::from(d);
                    n += 1;
                }
            }
        }
    }
    (max, sum as f32 / n as f32)
}

#[prism_test]
fn normal_from_height_matches_its_analytic_value(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<Bump>();
    let derivative = render(gpu, 0);
    let analytic = render(gpu, 1);
    let plain = render(gpu, 2);
    // Inside the disc the sphere fills (radius 25 of ~34 pixels: away from the silhouette, where
    // the derivatives straddle the edge).
    let (max, mean) = disc_diff(&derivative, &analytic, 25);
    println!("bump normal against its analytic value: max {max}/255, mean {mean:.2}");
    assert!(max <= 4 && mean <= 0.5, "max {max}, mean {mean}");
    // The control: the bump moves the normal far more than that.
    let (cmax, cmean) = disc_diff(&analytic, &plain, 25);
    println!("the bump against the plain normal: max {cmax}/255, mean {cmean:.2}");
    assert!(
        cmax >= 40 && cmean >= 8.0,
        "the bump does nothing: max {cmax}, mean {cmean}"
    );
}
