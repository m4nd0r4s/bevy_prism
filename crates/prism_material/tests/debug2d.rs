//! 2D debugging (prism-0cz.42, `docs/phase-5-design.md` "Deviations (v0.5.1 session 3)"):
//! `SurfaceMaterial2d` and `SpriteSurface` have the debug binding at `@group(2) @binding(127)`,
//! the pixel inspector, the view modes and the NaN detector. Requires both features:
//!
//!   cargo test -p prism_material --features debug,2d,prism_test/2d --test debug2d
//!
//! - `pixel_inspector_2d`: the record of a `Mesh2d` pixel names the material, has the `Surface2d`
//!   values, the UV, the final color and the `debug::watch_*` values.
//! - `pixel_inspector_sprite`: the same for a `SpriteSurface` (the color `sprite()` returned).
//! - `view_modes_2d`: the modes draw on a 2D material (`BaseColor` = the tint, `Alpha`, `Emissive`,
//!   ids, `NanInf`, `Overdraw`) and `Lit` with the variant on equals the render without debug.
//! - `complexity_2d`: `Complexity` measures `_2d` and `_sprite` pipelines (not gray).
//! - `nan_2d`: a NaN planted in a quadrant: the detector counts it, `NanInf` paints it magenta, and
//!   the pixel inspector names the 2D material and the field (`base_color`).

use bevy::prelude::*;
use bevy::sprite_render::SpriteMaterial;
use prism_debug::{DebugReports, DebugSelection, DebugSettings, DebugView, RecordPass, WatchValue};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewAnchors2d, PreviewScene2d, PreviewSession, PreviewSettings2d,
    Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/nan2d.wesl")]
struct Nan2d {
    #[param]
    tint: LinearRgba,
    #[param]
    glow: LinearRgba,
    #[param]
    mode: u32,
}

#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/passthrough.wesl")]
struct Passthrough;

/// A sprite with a variant and a texture: the debug twin has to move every shadow field.
#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/dissolve.wesl")]
struct Dissolve {
    #[param]
    amount: f32,
    #[param]
    edge: LinearRgba,
    #[texture]
    noise: Handle<Image>,
    #[variant]
    glow: bool,
}

/// What a fragment with no measurement yet draws in `Complexity` mode (`vec3(0.08)`, sRGB).
const UNMEASURED: [u8; 4] = [80, 80, 80, 255];

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_surface_material_2d::<Nan2d>()
        .add_sprite_surface::<Passthrough>()
        .add_sprite_surface::<Dissolve>();
}

fn tint() -> LinearRgba {
    LinearRgba::new(0.4, 0.2, 0.1, 1.0)
}

fn nan2d(mode: u32) -> Nan2d {
    Nan2d {
        tint: tint(),
        glow: LinearRgba::new(0.0, 0.05, 0.1, 0.0),
        mode,
    }
}

fn set_view(gpu: &mut GpuTestContext, view: DebugView, keep: bool) {
    let mut s = gpu.world_mut().resource_mut::<DebugSettings>();
    s.view = view;
    s.keep_variant = keep;
}

fn spawn_quad(mode: u32) -> impl FnOnce(&mut World, &PreviewAnchors2d) {
    move |world, a| {
        let h = world.resource_mut::<Assets<Nan2d>>().add(nan2d(mode));
        world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
    }
}

fn camera(gpu: &mut GpuTestContext) -> Entity {
    let world = gpu.world_mut();
    world
        .query_filtered::<Entity, With<Camera2d>>()
        .iter(world)
        .next()
        .unwrap()
}

/// Selects `pos` and waits for its report (`visible` only if `wants_visible`).
fn select(gpu: &mut GpuTestContext, pos: UVec2, wants_visible: bool) -> prism_debug::PixelReport {
    let cam = camera(gpu);
    gpu.world_mut()
        .insert_resource(DebugSelection::Pixel { camera: cam, pos });
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the 2D pixel report", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2
            && r.pixel
                .as_ref()
                .is_some_and(|p| p.pos == pos && (!wants_visible || p.visible.is_some()))
    });
    gpu.world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .unwrap()
}

#[prism_test]
fn pixel_inspector_2d(gpu: &mut GpuTestContext) {
    setup(gpu);
    let session = gpu.preview_begin_2d(
        PreviewScene2d::Quad,
        &PreviewSettings2d::default(),
        spawn_quad(0),
    );
    gpu.update_n(3);
    // The quad is 32×32 at the center of the 128×128 target: pixel (64, 64) is its center.
    let report = select(gpu, UVec2::new(64, 64), true);
    let rec = report.visible_record().unwrap();
    println!(
        "2D pixel: {:?} {:?}, color {}, alpha {}, emissive {}, uv {}, out {:?}, watch {:?}",
        rec.pass,
        rec.material_name,
        rec.surface.base_color,
        rec.surface.alpha,
        rec.surface.emissive,
        rec.input.uv,
        rec.out,
        rec.watch
    );
    assert_eq!(rec.pass, RecordPass::Mesh2d);
    assert!(rec.pass.is_2d());
    assert_eq!(rec.material_name.as_deref(), Some("nan2d"));
    assert!(rec.complete);
    let t = tint().to_vec3();
    assert!((rec.surface.base_color - t).abs().max_element() <= 1e-6);
    assert!(
        (rec.surface.emissive - Vec3::new(0.0, 0.05, 0.1))
            .abs()
            .max_element()
            <= 1e-6
    );
    assert_eq!(rec.surface.alpha, 1.0);
    assert!((rec.input.uv - Vec2::splat(0.5)).abs().max_element() < 0.05);
    assert!(
        rec.input.world_position.truncate().length() < 1.5,
        "{}",
        rec.input.world_position
    );
    assert_eq!(
        rec.input.frag_coord.truncate().truncate(),
        Vec2::new(64.5, 64.5)
    );
    // `lit` = color + emissive before tonemapping; `out` is the final color.
    let lit = rec.lit.unwrap();
    assert!(
        (lit.truncate() - (t + Vec3::new(0.0, 0.05, 0.1)))
            .abs()
            .max_element()
            <= 1e-6
    );
    assert!(rec.out.is_some());
    // `debug::watch_*` in the 2D fragment.
    assert_eq!(rec.watch.len(), 2, "{:?}", rec.watch);
    match &rec.watch[1] {
        (1, WatchValue::F32(v)) => assert!((v - 0.4).abs() < 1e-6),
        w => panic!("watch slot 1: {w:?}"),
    }
    // A pixel outside the quad has no record from the 2D material.
    let outside = select(gpu, UVec2::new(4, 4), false);
    assert!(outside.records.is_empty(), "{:?}", outside.records);
    gpu.preview_end(session);
    gpu.world_mut().insert_resource(DebugSelection::None);
}

fn gradient(world: &mut World) -> Handle<Image> {
    use bevy::asset::RenderAssetUsages;
    use bevy::image::ImageSampler;
    use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};
    let mut texels = Vec::new();
    for x in 0..16u32 {
        let v = ((x as f32 + 0.5) / 16.0 * 255.0).round() as u8;
        texels.extend_from_slice(&[v, v, v, 255]);
    }
    let mut img = Image::new(
        Extent3d {
            width: 16,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    world.resource_mut::<Assets<Image>>().add(img)
}

fn sprite_session(gpu: &mut GpuTestContext) -> PreviewSession {
    gpu.preview_begin_2d(
        PreviewScene2d::Quad,
        &PreviewSettings2d::default(),
        |world, a| {
            let noise = gradient(world);
            let m = world.resource_mut::<Assets<Dissolve>>().add(Dissolve {
                amount: 0.0,
                edge: LinearRgba::rgb(0.0, 1.0, 1.0),
                noise,
                glow: false,
            });
            world.spawn((
                Sprite {
                    image: a.white.clone(),
                    color: Color::srgb(1.0, 0.5, 0.25),
                    custom_size: Some(Vec2::splat(64.0)),
                    ..default()
                },
                SpriteMaterial(m),
                a.transforms[0],
            ));
        },
    )
}

#[prism_test]
fn pixel_inspector_sprite(gpu: &mut GpuTestContext) {
    setup(gpu);
    let session = sprite_session(gpu);
    gpu.update_n(3);
    let report = select(gpu, UVec2::new(64, 64), true);
    let rec = report.visible_record().unwrap();
    println!(
        "sprite pixel: {:?} {:?}, color {}, alpha {}, out {:?}",
        rec.pass, rec.material_name, rec.surface.base_color, rec.surface.alpha, rec.out
    );
    assert_eq!(rec.pass, RecordPass::Sprite);
    assert_eq!(rec.material_name.as_deref(), Some("dissolve"));
    // The sprite's tint (srgb 1, 0.5, 0.25 -> linear) over a white image.
    let want = Color::srgb(1.0, 0.5, 0.25).to_linear();
    assert!(
        (rec.surface.base_color.x - want.red).abs() < 1e-3,
        "{}",
        rec.surface.base_color
    );
    assert!((rec.surface.base_color.y - want.green).abs() < 1e-3);
    assert!((rec.surface.base_color.z - want.blue).abs() < 1e-3);
    assert_eq!(rec.surface.alpha, 1.0);
    assert!(rec.lit.is_some() && rec.out.is_some());
    gpu.preview_end(session);
    gpu.world_mut().insert_resource(DebugSelection::None);
}

#[prism_test]
fn view_modes_2d(gpu: &mut GpuTestContext) {
    setup(gpu);
    let draw = |gpu: &mut GpuTestContext, view: DebugView, keep: bool| -> Rgba8Image {
        set_view(gpu, view, keep);
        gpu.render_preview_2d(PreviewScene2d::Quad, spawn_quad(0))
    };
    let plain = draw(gpu, DebugView::Lit, false);
    // Variant on, `Lit` mode: the same image (0/255).
    let lit = draw(gpu, DebugView::Lit, true);
    assert!(prism_debug::debug_state().0, "variant on");
    gpu.assert_images_match("debug2d_lit_equals_plain", &plain, &lit, Tolerance::Exact);
    let center = |img: &Rgba8Image| img.pixel(64, 64);
    // BaseColor: the tint, without the emissive (sRGB-encoded by the target).
    let base = draw(gpu, DebugView::BaseColor, false);
    let want = Color::from(tint()).to_srgba();
    let c = center(&base);
    println!("BaseColor at the center: {c:?} (tint sRGB {want:?})");
    for (got, want) in c.iter().zip([want.red, want.green, want.blue]) {
        assert!(
            (*got as f32 / 255.0 - want).abs() <= 1.5 / 255.0,
            "{c:?} vs {want:?}"
        );
    }
    gpu.assert_images_differ("debug2d_base_vs_lit", &lit, &base);
    // Emissive: only the glow (0, 0.05, 0.1).
    let em = draw(gpu, DebugView::Emissive, false);
    println!("Emissive at the center: {:?}", center(&em));
    assert_eq!(center(&em)[0], 0);
    assert!(center(&em)[2] > center(&em)[1]);
    // Alpha: white (opaque).
    let alpha = draw(gpu, DebugView::Alpha, false);
    assert_eq!(&center(&alpha)[..3], &[255, 255, 255]);
    // Material id and variant id: a flat color that differs from Lit and from each other.
    let mid = draw(gpu, DebugView::MaterialId, false);
    let vid = draw(gpu, DebugView::VariantId, false);
    assert_ne!(center(&mid), center(&vid));
    gpu.assert_images_differ("debug2d_material_id_vs_lit", &lit, &mid);
    // NanInf: flat gray (0.18) without NaN.
    let nan = draw(gpu, DebugView::NanInf, false);
    println!("NanInf at the center: {:?}", center(&nan));
    assert_ne!(center(&nan), center(&lit));
    assert_eq!(center(&nan)[0], center(&nan)[1]);
    // Overdraw: additive 0.1 per fragment.
    let over = draw(gpu, DebugView::Overdraw, false);
    gpu.assert_images_differ("debug2d_overdraw_vs_lit", &lit, &over);
    // The modes with no 2D channel (roughness, metallic, occlusion) draw like Lit.
    let rough = draw(gpu, DebugView::Roughness, false);
    gpu.assert_images_match("debug2d_roughness_is_lit", &lit, &rough, Tolerance::Exact);
    set_view(gpu, DebugView::Lit, false);
}

#[prism_test]
fn complexity_2d(gpu: &mut GpuTestContext) {
    setup(gpu);
    let session = gpu.preview_begin_2d(
        PreviewScene2d::SpriteRow,
        &PreviewSettings2d::default(),
        |world, a| {
            let h = world.resource_mut::<Assets<Nan2d>>().add(nan2d(0));
            world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
            let m = world.resource_mut::<Assets<Passthrough>>().add(Passthrough);
            world.spawn((
                Sprite {
                    image: a.white.clone(),
                    custom_size: Some(Vec2::splat(24.0)),
                    ..default()
                },
                SpriteMaterial(m),
                a.transforms[2],
            ));
        },
    );
    let lit = gpu.preview_capture(&session);
    set_view(gpu, DebugView::Complexity, false);
    // The measurement arrives a frame or two after the first (gray) specialization.
    let mut quad = UNMEASURED;
    let mut sprite = UNMEASURED;
    for _ in 0..60 {
        gpu.update_n(3);
        let img = gpu.preview_capture(&session);
        // SpriteRow anchors at x = -size/3, 0, size/3 (128 target): 21, 64, 107.
        quad = img.pixel(21, 64);
        sprite = img.pixel(107, 64);
        if quad != UNMEASURED && sprite != UNMEASURED {
            break;
        }
    }
    println!("complexity_2d: quad {quad:?}, sprite {sprite:?}");
    assert_ne!(quad, UNMEASURED, "the 2D material stays gray");
    assert_ne!(sprite, UNMEASURED, "the sprite stays gray");
    let img = gpu.preview_capture(&session);
    gpu.assert_images_differ("complexity_2d_vs_lit", &lit, &img);
    set_view(gpu, DebugView::Lit, false);
    gpu.preview_end(session);
}

fn wait_nan(gpu: &mut GpuTestContext) -> prism_debug::NanReport {
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the NaN report", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 3 && r.nan.is_some()
    });
    gpu.world().resource::<DebugReports>().nan.clone().unwrap()
}

#[prism_test]
fn nan_2d(gpu: &mut GpuTestContext) {
    setup(gpu);
    set_view(gpu, DebugView::NanInf, false);
    let session = gpu.preview_begin_2d(
        PreviewScene2d::Quad,
        &PreviewSettings2d::default(),
        spawn_quad(1),
    );
    let img = gpu.preview_capture(&session);
    let nan = wait_nan(gpu);
    // The quad is 32×32 px at the center: the quadrant uv < 0.5 is 16×16 = 256 px (top-left).
    let mut magenta = 0;
    let mut first = None;
    for y in 0..img.height {
        for x in 0..img.width {
            let p = img.pixel(x, y);
            if p[0] > 250 && p[1] < 5 && p[2] > 250 {
                magenta += 1;
                first.get_or_insert(UVec2::new(x, y));
            }
        }
    }
    println!(
        "2D NaN: count {}, first {:?}; magenta {magenta}, first {first:?}",
        nan.count, nan.first
    );
    assert!((240..=272).contains(&nan.count), "count {}", nan.count);
    assert_eq!(nan.count, magenta, "one fragment per pixel");
    assert_eq!(nan.first, first);
    gpu.assert_golden("debug2d_nan_quadrant", &img, Tolerance::GOLDEN_FILE);
    // The pixel inspector at the first NaN names the material and the field.
    let pos = nan.first.unwrap();
    set_view(gpu, DebugView::Lit, false);
    let report = select(gpu, pos, true);
    let rec = report.visible_record().unwrap();
    println!("fields with NaN at {pos}: {:?}", rec.surface.bad_fields());
    assert_eq!(rec.material_name.as_deref(), Some("nan2d"));
    assert_eq!(rec.pass, RecordPass::Mesh2d);
    assert_eq!(rec.surface.bad_fields(), ["base_color"]);
    gpu.preview_end(session);
    gpu.world_mut().insert_resource(DebugSelection::None);

    // Control: without NaN, zero count.
    set_view(gpu, DebugView::NanInf, false);
    let session = gpu.preview_begin_2d(
        PreviewScene2d::Quad,
        &PreviewSettings2d::default(),
        spawn_quad(0),
    );
    gpu.preview_capture(&session);
    let nan = wait_nan(gpu);
    assert_eq!(nan.count, 0);
    gpu.preview_end(session);
    set_view(gpu, DebugView::Lit, false);
}
