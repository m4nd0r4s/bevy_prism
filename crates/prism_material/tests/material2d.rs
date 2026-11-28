//! `SurfaceMaterial2d` (Phase 5 §4.2 and §4.4, prism-0cz.5; `2d` feature) against the 2D preview.
//!
//! - `material2d_matches_color_material`: a `surface2d()` that returns a color = Bevy's
//!   `ColorMaterial` with the same color (0/255): the generated fragment does what Bevy's does.
//! - `material2d_golden`: a row with the plain material, with the `STRIPES` variant and with a
//!   texture (`HAS_PATTERN`); exact golden and 0/255 repeat; each variation differs from the plain one.
//! - `material2d_instance`: three quads with the **same** material and `#[instance]` with
//!   different colors = three materials with those colors (0/255) and **one** extra draw in
//!   `Opaque2d` (control: three assets = three draws).
//! - `material2d_blend`: alpha = uv.x with `Opaque` (full color), `Masked(0.5)` (left half
//!   discarded, right half full) and `AlphaBlend` (gradient over the background).
//! - `material2d_vertex_hook`: a `vertex2d()` that offsets the quad = the same quad moved by its
//!   `Transform` (0/255).
//!
//!   cargo test -p prism_material --features 2d,prism_test/2d --test material2d

use bevy::prelude::*;
use bevy::render::RenderApp;
use prism_bevy_compat::material::PhaseBatches;
use prism_bevy_compat::material2d::{Material2d, opaque_2d_batches};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene2d, PreviewSettings2d, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/paint2d.wesl")]
struct Paint2d {
    #[param]
    tint: LinearRgba,
    #[texture]
    pattern: Option<Handle<Image>>,
    #[variant]
    stripes: bool,
}

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/grad2d.wesl")]
struct Grad2d {
    #[param]
    tint: LinearRgba,
    #[blend]
    blend: Blend,
}

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/inst2d.wesl")]
struct Inst2d {
    #[param]
    gain: f32,
    #[instance]
    color: Vec4,
}

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/shift2d.wesl")]
struct Shift2d {
    #[param]
    tint: LinearRgba,
    #[param]
    offset: Vec2,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_surface_material_2d::<Paint2d>()
        .add_surface_material_2d::<Grad2d>()
        .add_surface_material_2d::<Inst2d>()
        .add_surface_material_2d::<Shift2d>();
}

const ORANGE: Color = Color::srgb(0.9, 0.5, 0.2);

fn paint(tint: Color) -> Paint2d {
    Paint2d {
        tint: tint.into(),
        pattern: None,
        stripes: false,
    }
}

fn one_quad<M: Material2d>(gpu: &mut GpuTestContext, mat: M) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        let h = world.resource_mut::<Assets<M>>().add(mat);
        world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
    })
}

#[prism_test]
fn material2d_matches_color_material(gpu: &mut GpuTestContext) {
    setup(gpu);
    let prism = one_quad(gpu, paint(ORANGE));
    let bevy = one_quad(gpu, ColorMaterial::from_color(ORANGE));
    gpu.assert_images_match(
        "material2d_matches_color_material",
        &bevy,
        &prism,
        Tolerance::Exact,
    );
    // The 32×32 orange quad at the center (like prism_test's `preview2d_quad` golden).
    assert_eq!(&prism.pixel(64, 64)[..3], &[229, 127, 51]);
    let bg = one_quad(gpu, paint(Color::BLACK));
    gpu.assert_images_differ("material2d_control", &prism, &bg);
    no_unresolved_import(gpu);
}

/// The 2D templates come only after the user module and the `bevy_sprite_render` modules
/// (prism-0cz.31): no "unresolved import" in the log.
fn no_unresolved_import(gpu: &GpuTestContext) {
    let logs = gpu.logs_containing("unresolved import");
    assert!(logs.is_empty(), "{logs:?}");
}

fn row(gpu: &mut GpuTestContext) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::SpriteRow, |world, a| {
        let mats = [
            paint(ORANGE),
            Paint2d {
                stripes: true,
                ..paint(ORANGE)
            },
            Paint2d {
                pattern: Some(a.atlas.clone()),
                ..paint(Color::WHITE)
            },
        ];
        for (t, m) in a.transforms.iter().zip(mats) {
            let h = world.resource_mut::<Assets<Paint2d>>().add(m);
            world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), *t));
        }
    })
}

/// Pixels that differ between `a` and `b` in the `x0..x1` band (the quad's rows).
fn changed_in(a: &Rgba8Image, b: &Rgba8Image, x0: u32, x1: u32) -> usize {
    let mut n = 0;
    for y in 48..80 {
        for x in x0..x1 {
            if a.pixel(x, y) != b.pixel(x, y) {
                n += 1;
            }
        }
    }
    n
}

#[prism_test]
fn material2d_golden(gpu: &mut GpuTestContext) {
    setup(gpu);
    let a = row(gpu);
    gpu.assert_golden("material2d_row", &a, Tolerance::Exact);
    let b = row(gpu);
    gpu.assert_images_match("material2d_row_repeat", &a, &b, Tolerance::Exact);
    // Control: three plain quads. The stripes (center) and the texture (right) change the image;
    // the left one does not.
    let plain = gpu.render_preview_2d(PreviewScene2d::SpriteRow, |world, a| {
        for (i, t) in a.transforms.iter().enumerate() {
            let tint = if i == 2 { Color::WHITE } else { ORANGE };
            let h = world.resource_mut::<Assets<Paint2d>>().add(paint(tint));
            world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), *t));
        }
    });
    assert_eq!(changed_in(&a, &plain, 0, 43), 0, "the plain quad changed");
    let stripes = changed_in(&a, &plain, 43, 86);
    let texture = changed_in(&a, &plain, 86, 128);
    assert!(
        stripes >= 400 && texture >= 400,
        "variant {stripes}, texture {texture}"
    );
}

const INST: [Vec4; 3] = [
    Vec4::new(0.85, 0.2, 0.15, 1.0),
    Vec4::new(0.15, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.35, 0.9, 1.0),
];

fn inst_row(gpu: &mut GpuTestContext, shared: bool) -> (Rgba8Image, PhaseBatches) {
    gpu.render_preview_2d_probe(
        PreviewScene2d::SpriteRow,
        &PreviewSettings2d::default(),
        |world, a| {
            let mut assets = world.resource_mut::<Assets<Inst2d>>();
            let one = assets.add(Inst2d {
                gain: 1.0,
                color: Vec4::ONE,
            });
            let handles: Vec<Handle<Inst2d>> = INST
                .iter()
                .map(|c| {
                    if shared {
                        one.clone()
                    } else {
                        assets.add(Inst2d {
                            gain: 1.0,
                            color: *c,
                        })
                    }
                })
                .collect();
            for ((t, h), c) in a.transforms.iter().zip(handles).zip(INST) {
                world.spawn((
                    Mesh2d(a.quad.clone()),
                    MeshMaterial2d(h),
                    Inst2dInstance { color: c },
                    *t,
                ));
            }
        },
        |gpu| opaque_2d_batches(gpu.app().get_sub_app(RenderApp).unwrap().world()),
    )
}

#[prism_test]
fn material2d_instance(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (shared, b_shared) = inst_row(gpu, true);
    let (separate, b_separate) = inst_row(gpu, false);
    gpu.assert_images_match(
        "material2d_instance_vs_assets",
        &separate,
        &shared,
        Tolerance::Exact,
    );
    let plain = Paint2d {
        tint: Color::srgb(0.5, 0.5, 0.5).into(),
        ..paint(ORANGE)
    };
    let control = one_quad(gpu, plain);
    gpu.assert_images_differ("material2d_instance_control", &shared, &control);
    assert_eq!(
        b_shared.draw_calls(),
        1,
        "one material, one mesh: one draw ({b_shared:?})"
    );
    assert_eq!(
        b_shared.batchable_entities + b_shared.unbatchable_entities,
        3
    );
    assert_eq!(
        b_separate.draw_calls(),
        3,
        "three assets: three draws ({b_separate:?})"
    );
}

fn grad(gpu: &mut GpuTestContext, blend: Blend) -> Rgba8Image {
    one_quad(
        gpu,
        Grad2d {
            tint: Color::srgb(0.9, 0.5, 0.2).into(),
            blend,
        },
    )
}

#[prism_test]
fn material2d_blend(gpu: &mut GpuTestContext) {
    setup(gpu);
    let bg = [26u8, 26, 31];
    let orange = [229u8, 127, 51];
    let rgb = |p: [u8; 4]| [p[0], p[1], p[2]];
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|i| a[i].abs_diff(b[i]) <= 1);

    let opaque = grad(gpu, Blend::Opaque);
    for x in [49, 64, 78] {
        assert_eq!(rgb(opaque.pixel(x, 64)), orange, "opaque at x = {x}");
    }

    let masked = grad(gpu, Blend::Masked(0.5));
    assert!(
        near(rgb(masked.pixel(50, 64)), bg),
        "{:?}",
        masked.pixel(50, 64)
    );
    assert_eq!(rgb(masked.pixel(78, 64)), orange);
    // The cutoff falls in the middle of the quad (x = 64).
    assert!(near(rgb(masked.pixel(63, 64)), bg));
    assert_eq!(rgb(masked.pixel(65, 64)), orange);

    let blend = grad(gpu, Blend::AlphaBlend);
    let (l, m, r) = (
        rgb(blend.pixel(49, 64)),
        rgb(blend.pixel(64, 64)),
        rgb(blend.pixel(78, 64)),
    );
    assert!(l[0] < m[0] && m[0] < r[0], "gradient: {l:?} {m:?} {r:?}");
    assert!(
        m[0] > bg[0] + 40 && m[0] < orange[0] - 40,
        "middle blended: {m:?}"
    );
    gpu.assert_golden("material2d_blend_alpha", &blend, Tolerance::Exact);
    no_unresolved_import(gpu);
}

#[prism_test]
fn material2d_vertex_hook(gpu: &mut GpuTestContext) {
    setup(gpu);
    let shifted = gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        let h = world.resource_mut::<Assets<Shift2d>>().add(Shift2d {
            tint: ORANGE.into(),
            offset: Vec2::new(16.0, -8.0),
        });
        world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
    });
    let moved = gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        let h = world.resource_mut::<Assets<Shift2d>>().add(Shift2d {
            tint: ORANGE.into(),
            offset: Vec2::ZERO,
        });
        world.spawn((
            Mesh2d(a.quad.clone()),
            MeshMaterial2d(h),
            a.transforms[0].with_translation(Vec3::new(16.0, -8.0, 0.0)),
        ));
    });
    gpu.assert_images_match("material2d_vertex_hook", &moved, &shifted, Tolerance::Exact);
    let still = one_quad(gpu, paint(ORANGE));
    gpu.assert_images_differ("material2d_vertex_hook_control", &shifted, &still);
    no_unresolved_import(gpu);
}
