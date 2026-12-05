//! The view and clip transforms of `bevy_prism::scene` (`world_to_view`, `view_to_world`,
//! `world_to_view_dir`, `view_to_world_dir`, `world_to_clip`, `clip_to_world`) and `delta_time`,
//! the functions the shader graph's `Transform` and `DeltaTime` nodes write (prism-c9z.14).
//!
//! The material (`assets/materials/scene_spaces.wesl`, unlit) writes a **residual** per fragment
//! that must be zero when the function does what the camera says: a round trip is the identity,
//! the camera is the origin of view space and looks down -z, a perspective projection puts the
//! distance along the view in `w`, a direction keeps its length. A black pixel is a pass; a control
//! check (the distance along the view) must not be black, so a material that wrote nothing cannot
//! pass. `check = 99` is white and `check = 9` is black: the pixels that are both are the
//! spheres (the preview scene's floor is lit and the same in both).
//!
//!   cargo test -p prism_material --test scene_spaces

use bevy::prelude::*;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(
    shader = "materials/scene_spaces.wesl",
    model = Unlit,
    prepass = false,
    shadows = false
)]
struct Spaces {
    #[param]
    check: u32,
}

fn render(gpu: &mut GpuTestContext, check: u32) -> Rgba8Image {
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            let mat = world.resource_mut::<Assets<Spaces>>().add(Spaces { check });
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(mat.clone()),
                    *t,
                ));
            }
        },
    )
}

/// `(max over the sphere pixels of the largest channel, number of sphere pixels)`.
fn worst(img: &Rgba8Image, mask: &Rgba8Image) -> (u8, usize) {
    let (mut max, mut n) = (0u8, 0usize);
    for y in 0..img.height {
        for x in 0..img.width {
            if mask.pixel(x, y)[0] >= 250 {
                let p = img.pixel(x, y);
                max = max.max(p[0]).max(p[1]).max(p[2]);
                n += 1;
            }
        }
    }
    (max, n)
}

#[prism_test]
fn the_view_and_clip_transforms_do_what_the_camera_says(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<Spaces>();
    // The spheres are the pixels that are white when the residual is 1 and black when it is 0
    // (the scene has a lit floor, which is the same in both).
    let white = render(gpu, 99);
    let black = render(gpu, 9);
    let mut mask = white.clone();
    let mut covered = 0;
    for y in 0..white.height {
        for x in 0..white.width {
            let on = white.pixel(x, y)[0] >= 250 && black.pixel(x, y)[0] == 0;
            let i = ((y * white.width + x) * 4) as usize;
            mask.data[i..i + 3].fill(if on { 255 } else { 0 });
            covered += usize::from(on);
        }
    }
    assert!(covered > 2_000, "the spheres cover {covered} pixels");

    let names = [
        "view round trip",
        "clip round trip",
        "camera is the origin of view space",
        "camera looks down -z (world to view)",
        "camera looks down -z (view to world)",
        "clip w is the distance along the view",
        "a direction keeps its length",
        "delta_time is a frame time",
    ];
    for (check, name) in names.iter().enumerate() {
        let img = render(gpu, check as u32);
        let (max, n) = worst(&img, &mask);
        println!("{name}: residual at most {max}/255 over {n} pixels");
        // 50 levels per unit of residual: one 8-bit step is 0.08 (units, meters or radians).
        assert!(
            max <= 1,
            "{name}: the residual reaches {max}/255 (a pass is black)"
        );
    }

    // The control is not black: a transform that returned zeros could not pass above.
    let control = render(gpu, 8);
    let (max, _) = worst(&control, &mask);
    assert!(
        max >= 40,
        "the control is black ({max}): the probe writes nothing"
    );
}
