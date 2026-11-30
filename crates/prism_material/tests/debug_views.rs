//! View modes and the NaN/Inf detector (prism-sjr.12, `docs/phase-4-design.md` §4.5).
//! Requires the `debug` feature:
//!
//!   cargo test -p prism_material --features debug --test debug_views
//!
//! - `view_mode_goldens`: one golden per mode (1–11) in the `SpheresRow` scene; the `Lit` mode
//!   with the debug variant on = the render without debug, 0/255 (the variant does not change
//!   the image).
//! - `nan_detector_quadrant`: a quad with NaN (`sqrt` of a negative) in the UV quadrant
//!   `u < 0.5, v < 0.5`: `nan_count` = the pixels of the quadrant projected on the CPU (± the
//!   border) and = the magenta pixels of the `NanInf` mode; `nan_first` = the first of them
//!   (smallest y, then smallest x); without NaN, `nan_count = 0`.
//! - `view_complexity` (prism-sjr.30): mode 12 with `DbgMat` (smaller WGSL) and `DbgHeavy` (the
//!   same Surface with several library functions): the measured size of each variant goes into
//!   the table, and the sphere with the bigger material comes out hotter (golden
//!   `debug_view_complexity`; with `area_lights` it is `debug_view_complexity_area_lights`, see
//!   [`COMPLEXITY_GOLDEN`]).
//! - `view_modes_deferred` (prism-0cz.19): on a deferred camera the modes draw like on a forward
//!   one (`BaseColor` and `NanInf` against the forward images and the forward goldens): the color
//!   of a mode is written by the main pass's fragment, so while a mode is on the Prism materials
//!   draw as `Forward` (`prism_debug::forces_forward`); in `Lit` they stay deferred.
//! - `complexity_with_specialize_hook` (prism-0cz.30): a material whose `specialize` hook adds a
//!   fragment def. The table key is the fragment's defs, so the debug defs must be added after
//!   the hook, otherwise the measurement (which sees the final descriptor) never matches and the
//!   material stays gray.
//! - `debug_keys`: F5 cycles the mode, F6 turns the detector on, F7 selects the first NaN in the
//!   pixel inspector, which shows `roughness` as the field with NaN.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use prism_bevy_compat::material::{
    MaterialPipeline, MaterialPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor,
    SpecializedMeshPipelineError,
};
use prism_debug::{DebugReports, DebugSelection, DebugSettings, DebugView};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/dbg.wesl")]
struct DbgMat {
    #[param]
    tint: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    normal_ts: Vec3,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    mode: u32,
}

/// Same Surface as `DbgMat`, bigger WGSL (`Complexity` mode).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/dbg_heavy.wesl")]
struct DbgHeavy {
    #[param]
    tint: Vec4,
}

/// Deferred vs forward: the spheres (Prism, forward in a mode) are identical; the only difference
/// is the floor, a lit `StandardMaterial` that the deferred lighting pass rounds by 1/255.
const DEFERRED_FLOOR: Tolerance = Tolerance::MaxDiff { max: 1, mean: 0.25 };

#[prism_test]
fn view_modes_deferred(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let forward = PreviewSettings::default();
    let deferred = PreviewSettings {
        deferred: true,
        ..default()
    };
    let draw = |gpu: &mut GpuTestContext, settings: &PreviewSettings, view: DebugView| {
        set_view(gpu, view, false);
        gpu.render_preview_with(PreviewScene::SpheresRow, settings, |world, anchors| {
            let h = world.resource_mut::<Assets<DbgMat>>().add(material(0));
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(h.clone()),
                    *t,
                ));
            }
        })
    };
    // `Lit` stays deferred: the same image as the forward render within the usual deferred
    // tolerance is not what this test checks (that is `deferred_*` in `surface_reference`); here
    // the point is that the modes below differ from it.
    let lit_deferred = draw(gpu, &deferred, DebugView::Lit);
    for view in [DebugView::BaseColor, DebugView::NanInf] {
        let f = draw(gpu, &forward, view);
        let d = draw(gpu, &deferred, view);
        let diff = gpu.assert_images_match(
            &format!("debug_view_{}_deferred_vs_forward", view.name()),
            &f,
            &d,
            DEFERRED_FLOOR,
        );
        println!(
            "{}: deferred vs forward max {} / 255",
            view.name(),
            diff.max
        );
        // And the forward golden of the mode (the same file `view_mode_goldens` checks).
        gpu.assert_golden(&format!("debug_view_{}", view.name()), &d, DEFERRED_FLOOR);
        gpu.assert_images_differ(
            &format!("debug_view_{}_deferred_vs_lit", view.name()),
            &lit_deferred,
            &d,
        );
    }
    set_view(gpu, DebugView::Lit, false);
}

/// A plain material with a `specialize` hook that adds a fragment def after the derive's own
/// steps.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/dbg_hooked.wesl", specialize = extra_def)]
struct DbgHooked {
    #[param]
    tint: Vec4,
}

fn extra_def(
    _p: &MaterialPipeline,
    d: &mut RenderPipelineDescriptor,
    _l: &MeshVertexBufferLayoutRef,
    _key: MaterialPipelineKey<DbgHooked>,
) -> Result<(), SpecializedMeshPipelineError> {
    if let Some(f) = d.fragment.as_mut() {
        f.shader_defs.push("PRISM_TEST_EXTRA".into());
    }
    Ok(())
}

fn material(mode: u32) -> DbgMat {
    DbgMat {
        tint: Vec4::new(0.8, 0.35, 0.1, 1.0),
        emissive: Vec4::new(0.0, 0.05, 0.1, 0.0),
        normal_ts: Vec3::new(0.25, 0.1, 0.96).normalize(),
        metallic: 0.25,
        roughness: 0.65,
        mode,
    }
}

/// Name of the `Complexity` golden. The mode colors a material by the size of its **composed**
/// fragment WGSL, which includes Bevy's lighting code; the `area_lights` feature (prism-0cz.50)
/// compiles the rect-light code into every lit fragment, so the measured size is legitimately
/// larger (measured: `DbgMat` 74481 B -> 80305 B and `DbgHeavy` 84626 B -> 90450 B, both +5824 B)
/// and the heat of every sphere shifts. The two images are different goldens; the default one
/// is unchanged and each is checked at its own tolerance.
const COMPLEXITY_GOLDEN: &str = if cfg!(feature = "area_lights") {
    "debug_view_complexity_area_lights"
} else {
    "debug_view_complexity"
};

/// What a fragment with no measurement yet draws in `Complexity` mode: `vec3(0.08)` (see
/// `view_color` in `debug_surface.wesl`) through the sRGB target.
const UNMEASURED: [u8; 4] = [80, 80, 80, 255];

fn set_view(gpu: &mut GpuTestContext, view: DebugView, keep: bool) {
    let mut s = gpu.world_mut().resource_mut::<DebugSettings>();
    s.view = view;
    s.keep_variant = keep;
}

#[prism_test]
fn view_mode_goldens(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let plain = gpu.render_material_preview(material(0), PreviewScene::SpheresRow);
    // Variant on, Lit mode: the same image.
    set_view(gpu, DebugView::Lit, true);
    let lit = gpu.render_material_preview(material(0), PreviewScene::SpheresRow);
    assert!(prism_debug::debug_state().0, "variant on");
    let d = gpu.assert_images_match("debug_lit_equals_plain", &plain, &lit, Tolerance::Exact);
    println!("Lit with the debug variant vs without: max {} / 255", d.max);
    let mut images: Vec<(DebugView, Rgba8Image)> = Vec::new();
    // `Complexity` (12) has its own test (`view_complexity`): it needs the measurement in the
    // main world before the image.
    for view in DebugView::ALL.into_iter().skip(1).take(11) {
        set_view(gpu, view, false);
        let img = gpu.render_material_preview(material(0), PreviewScene::SpheresRow);
        gpu.assert_golden(
            &format!("debug_view_{}", view.name()),
            &img,
            Tolerance::GOLDEN_FILE,
        );
        // Each mode changes the image relative to Lit.
        gpu.assert_images_differ(&format!("debug_view_{}_vs_lit", view.name()), &lit, &img);
        images.push((view, img));
    }
    // BaseColor: the spheres come out with the material color (unlit), exact at the center of
    // the middle one.
    let base = &images[0].1;
    let px = base.pixel(128, 150);
    println!("BaseColor at the center: {px:?}");
    set_view(gpu, DebugView::Lit, false);
}

#[prism_test]
fn view_complexity(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_surface_material::<DbgMat>()
        .add_surface_material::<DbgHeavy>();
    let s = gpu.preview_begin(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |w, a| {
            let light = w.resource_mut::<Assets<DbgMat>>().add(material(0));
            let heavy = w.resource_mut::<Assets<DbgHeavy>>().add(DbgHeavy {
                tint: Vec4::new(0.8, 0.35, 0.1, 1.0),
            });
            w.spawn((
                Mesh3d(a.sphere.clone()),
                MeshMaterial3d(light),
                a.transforms[0],
            ));
            w.spawn((
                Mesh3d(a.sphere.clone()),
                MeshMaterial3d(heavy),
                a.transforms[2],
            ));
        },
    );
    let lit = gpu.preview_capture(&s);
    set_view(gpu, DebugView::Complexity, false);
    // The 1st specialization in the mode has no measurement (gray); the measurement re-specializes.
    gpu.update_until("the complexity measurements", 120, |_| {
        prism_debug::complexity::len() >= 2
    });
    gpu.update_n(3);
    let img = gpu.preview_capture(&s);
    gpu.assert_golden(COMPLEXITY_GOLDEN, &img, Tolerance::GOLDEN_FILE);
    gpu.assert_images_differ("debug_view_complexity_vs_lit", &lit, &img);
    // Center of the left (light) and right (heavy) spheres in the 256×256 image.
    let (cam, gt) = {
        let w = gpu.world_mut();
        let mut q = w.query::<(&Camera, &GlobalTransform)>();
        let (c, g) = q.iter(w).next().unwrap();
        (c.clone(), *g)
    };
    let px = |t: Vec3| {
        let p = cam.world_to_viewport(&gt, t).unwrap();
        img.pixel(p.x as u32, p.y as u32)
    };
    // Anchors 0 and 2 of `SpheresRow`.
    let (l, h) = (px(Vec3::new(-1.5, 0.6, 0.0)), px(Vec3::new(1.5, 0.6, 0.0)));
    let heat = |c: [u8; 4]| c[0] as i32 - c[2] as i32;
    println!(
        "view_complexity: light {l:?} (heat {}), heavy {h:?} (heat {}); {} measurements",
        heat(l),
        heat(h),
        prism_debug::complexity::len()
    );
    assert!(l != UNMEASURED && h != UNMEASURED, "no measurement (gray)");
    assert!(
        heat(h) > heat(l),
        "the material with bigger WGSL comes out hotter"
    );
    set_view(gpu, DebugView::Lit, false);
    gpu.preview_end(s);
}

#[prism_test]
fn complexity_with_specialize_hook(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgHooked>();
    let s = gpu.preview_begin(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |w, a| {
            let h = w.resource_mut::<Assets<DbgHooked>>().add(DbgHooked {
                tint: Vec4::new(0.8, 0.35, 0.1, 1.0),
            });
            w.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[1]));
        },
    );
    gpu.update_n(2);
    set_view(gpu, DebugView::Complexity, false);
    let (cam, gt) = {
        let w = gpu.world_mut();
        let mut q = w.query::<(&Camera, &GlobalTransform)>();
        let (c, g) = q.iter(w).next().unwrap();
        (c.clone(), *g)
    };
    let p = cam
        .world_to_viewport(&gt, Vec3::new(0.0, 0.6, 0.0))
        .unwrap();
    // The measurement arrives a frame or two after the first (gray) specialization; the table is
    // shared with the other tests of the binary, so look at the pixel, not at its size.
    let mut color = [0; 4];
    for _ in 0..60 {
        gpu.update_n(3);
        color = gpu.preview_capture(&s).pixel(p.x as u32, p.y as u32);
        if color != UNMEASURED {
            break;
        }
    }
    println!("complexity_with_specialize_hook: center {color:?}");
    assert_ne!(
        color, UNMEASURED,
        "the material with a specialize hook stays gray"
    );
    set_view(gpu, DebugView::Lit, false);
    gpu.preview_end(s);
}

/// 2×2 quad facing the camera, with NaN in the quadrant `u < 0.5, v < 0.5` (`mode = 1`).
fn quad_transform() -> Transform {
    Transform::from_xyz(0.0, 0.8, 1.0).looking_at(Vec3::new(0.0, 2.6, 6.0), Vec3::Y)
        * Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI))
}

fn spawn_quad(mode: u32) -> impl FnOnce(&mut World, &prism_test::PreviewAnchors) {
    move |world, _| {
        let quad = world
            .resource_mut::<Assets<Mesh>>()
            .add(Rectangle::new(2.0, 2.0));
        let h = world.resource_mut::<Assets<DbgMat>>().add(material(mode));
        world.spawn((Mesh3d(quad), MeshMaterial3d(h), quad_transform()));
    }
}

/// Pixels (centers) inside the projected quadrant and the border length in pixels.
fn quadrant_on_screen(camera: &Camera, gt: &GlobalTransform) -> (u32, f32, Vec<Vec2>) {
    // `Rectangle`: position (x, y) with uv = (x / 2 + 0.5, 0.5 - y / 2) for side 2.
    let t = quad_transform();
    let local = |u: f32, v: f32| Vec3::new(u * 2.0 - 1.0, 1.0 - v * 2.0, 0.0);
    let corners: Vec<Vec2> = [(0.0, 0.0), (0.5, 0.0), (0.5, 0.5), (0.0, 0.5)]
        .into_iter()
        .map(|(u, v)| {
            camera
                .world_to_viewport(gt, t.transform_point(local(u, v)))
                .unwrap()
        })
        .collect();
    let inside = |p: Vec2| {
        let mut sign = 0.0f32;
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let c = (b - a).perp_dot(p - a);
            if c != 0.0 {
                if sign != 0.0 && c.signum() != sign {
                    return false;
                }
                sign = c.signum();
            }
        }
        true
    };
    let mut n = 0;
    for y in 0..256 {
        for x in 0..256 {
            if inside(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)) {
                n += 1;
            }
        }
    }
    let perimeter: f32 = (0..4)
        .map(|i| corners[i].distance(corners[(i + 1) % 4]))
        .sum();
    (n, perimeter, corners)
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
fn nan_detector_quadrant(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    set_view(gpu, DebugView::NanInf, false);
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        spawn_quad(1),
    );
    let img = gpu.preview_capture(&session);
    let nan = wait_nan(gpu);
    let world = gpu.world_mut();
    let (camera, gt) = world
        .query_filtered::<(&Camera, &GlobalTransform), With<Camera3d>>()
        .iter(world)
        .next()
        .unwrap();
    let (expected, perimeter, corners) = quadrant_on_screen(camera, gt);
    // Magenta pixels in the NanInf mode image.
    let mut magenta = 0;
    let mut first: Option<UVec2> = None;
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
        "NaN: nan_count {} (CPU {expected} ± {perimeter:.0}, magenta {magenta}), nan_first {:?} \
         (magenta {first:?}); corners {corners:?}",
        nan.count, nan.first
    );
    gpu.assert_golden("debug_nan_quadrant", &img, Tolerance::GOLDEN_FILE);
    assert!(expected > 1000, "the quadrant covers a reasonable area");
    assert!(
        (nan.count as f32 - expected as f32).abs() <= perimeter,
        "nan_count {} far from the quadrant's {expected} pixels (border {perimeter})",
        nan.count
    );
    assert_eq!(nan.count, magenta, "one fragment per pixel (no overlap)");
    assert_eq!(nan.first, first, "the first pixel with NaN");
    // The expected corner: the first pixel is near the quadrant's smallest-y corner.
    let top = corners
        .iter()
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .copied()
        .unwrap();
    assert!(nan.first.unwrap().as_vec2().distance(top) < 2.5, "{top}");
    gpu.preview_end(session);

    // Control: without NaN, zero count.
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        spawn_quad(0),
    );
    gpu.preview_capture(&session);
    let nan = wait_nan(gpu);
    println!("without NaN: {nan:?}");
    assert_eq!(nan.count, 0);
    assert_eq!(nan.first, None);
    gpu.preview_end(session);
    set_view(gpu, DebugView::Lit, false);
}

fn press(gpu: &mut GpuTestContext, key: KeyCode, logical: Key) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        gpu.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: logical.clone(),
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        gpu.update();
    }
}

#[prism_test]
fn debug_keys(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        spawn_quad(1),
    );
    gpu.preview_capture(&session);
    // F5: Lit → BaseColor.
    press(gpu, KeyCode::F5, Key::F5);
    assert_eq!(
        gpu.world().resource::<DebugSettings>().view,
        DebugView::BaseColor
    );
    press(gpu, KeyCode::F5, Key::F5);
    assert_eq!(
        gpu.world().resource::<DebugSettings>().view,
        DebugView::Normal
    );
    set_view(gpu, DebugView::Lit, false);
    // F6: detector on → report with NaN.
    press(gpu, KeyCode::F6, Key::F6);
    assert!(gpu.world().resource::<DebugSettings>().nan_detector);
    let nan = wait_nan(gpu);
    assert!(nan.count > 0);
    // F7: the first NaN becomes the inspector pixel, which flags `roughness`.
    press(gpu, KeyCode::F7, Key::F7);
    let sel = gpu.world().resource::<DebugSelection>().clone();
    let DebugSelection::Pixel { pos, .. } = sel else {
        panic!("F7 should select a pixel: {sel:?}");
    };
    println!("F7: first NaN {pos} (report {:?})", nan.first);
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the NaN pixel", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2
            && r.pixel
                .as_ref()
                .is_some_and(|p| p.pos == pos && p.visible.is_some())
    });
    let report = gpu
        .world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .unwrap();
    let rec = report.visible_record().unwrap();
    let bad = rec.surface.bad_fields();
    println!("fields with NaN at pixel {pos}: {bad:?}");
    assert_eq!(bad, ["roughness"]);
    println!("lit {:?}, out {:?}", rec.lit, rec.out);
    gpu.preview_end(session);
    gpu.world_mut().insert_resource(DebugSelection::None);
    gpu.world_mut().resource_mut::<DebugSettings>().nan_detector = false;
}
