//! Shader debugging, materials side (Phase 4 wave 3, `docs/phase-4-design.md` §4.2–§4.5).
//! Requires the `debug` feature:
//!
//!   cargo test -p prism_material --features debug --test debug_inspector
//!
//! - `debug_watch_material` (prism-sjr.9): the `debug::watch_*` calls of the chosen pixel reach
//!   `DebugReports` (and the log with `DebugWatch::log()`).
//! - `pixel_inspector_fields` (prism-sjr.10): the record of the sphere's center pixel has the
//!   `Surface` fields that were set (≤ 1e-5) and `world_position` = the ray-sphere intersection
//!   on the CPU (≤ 1e-3).
//! - `pixel_inspector_two_quads`: two overlapping quads give 2 records; the visible one is the
//!   one with the larger z.
//! - `pixel_inspector_deferred`: in deferred the record comes from the G-buffer, with `lit = n/a`.

use bevy::prelude::*;
use prism_debug::{DebugReports, DebugSelection, DebugWatch, RecordPass, WatchValue};
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, prism_test};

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

fn material() -> DbgMat {
    DbgMat {
        tint: Vec4::new(0.8, 0.35, 0.1, 1.0),
        emissive: Vec4::new(0.0, 0.05, 0.1, 0.0),
        normal_ts: Vec3::new(0.0, 0.0, 1.0),
        metallic: 0.25,
        roughness: 0.65,
        mode: 0,
    }
}

const CENTER: UVec2 = UVec2::new(128, 128);

fn camera(world: &mut World) -> Entity {
    world
        .query_filtered::<Entity, With<Camera3d>>()
        .iter(world)
        .next()
        .expect("preview camera")
}

/// Waits for a new pixel report with a complete visible record.
fn wait_pixel(gpu: &mut GpuTestContext) -> prism_debug::PixelReport {
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("the pixel inspector report", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2
            && r.pixel
                .as_ref()
                .is_some_and(|p| p.visible_record().is_some_and(|v| v.complete))
    });
    gpu.world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .expect("pixel report")
}

fn select(gpu: &mut GpuTestContext, pos: UVec2) -> Entity {
    let cam = camera(gpu.world_mut());
    gpu.world_mut()
        .insert_resource(DebugSelection::Pixel { camera: cam, pos });
    cam
}

fn spawn_sphere(world: &mut World, anchors: &prism_test::PreviewAnchors) {
    let h = world.resource_mut::<Assets<DbgMat>>().add(material());
    world.spawn((
        Mesh3d(anchors.sphere.clone()),
        MeshMaterial3d(h),
        anchors.transforms[0],
    ));
}

#[prism_test]
fn debug_watch_material(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        spawn_sphere,
    );
    let cam = select(gpu, CENTER);
    gpu.world_mut()
        .entity_mut(cam)
        .insert(DebugWatch::labels(["n", "rough2", "seven", "minus3"]).log());
    let report = wait_pixel(gpu);
    let rec = report.visible_record().unwrap();
    println!("watch of pixel {CENTER}: {:?}", rec.watch);
    assert_eq!(rec.watch.len(), 4, "the four slots written");
    let n = match rec.watch[0] {
        (0, WatchValue::Vec3(n)) => n,
        other => panic!("slot 0: {other:?}"),
    };
    assert!((n - rec.input.world_normal).abs().max_element() <= 1e-6);
    assert_eq!(rec.watch[1].1, WatchValue::F32(1.3));
    assert_eq!(rec.watch[2], (2, WatchValue::U32(7)));
    assert_eq!(rec.watch[3], (3, WatchValue::I32(-3)));
    let names = gpu
        .world()
        .entity(cam)
        .get::<DebugWatch>()
        .unwrap()
        .describe(&rec.watch);
    assert!(names.starts_with("n = ("), "{names}");
    gpu.preview_end(session);
    gpu.world_mut().insert_resource(DebugSelection::None);
    gpu.update_n(3);
    assert!(
        !prism_debug::debug_state().0,
        "the variant turns off without a selection"
    );
}

#[prism_test]
fn pixel_inspector_fields(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        spawn_sphere,
    );
    let cam = select(gpu, CENTER);
    let report = wait_pixel(gpu);
    let rec = report.visible_record().unwrap().clone();
    let m = material();
    let s = &rec.surface;
    let close = |a: f32, b: f32| (a - b).abs() <= 1e-5;
    assert!((s.base_color - m.tint.truncate()).abs().max_element() <= 1e-5);
    assert!(close(s.roughness, m.roughness) && close(s.metallic, m.metallic));
    assert!((s.emissive - m.emissive.truncate()).abs().max_element() <= 1e-5);
    assert!((s.normal - m.normal_ts).abs().max_element() <= 1e-5);
    assert_eq!(rec.material_name.as_deref(), Some("dbg_mat"));
    assert_eq!(rec.pass, RecordPass::Forward);
    assert!(rec.lit.is_some() && rec.out.is_some());
    // Ray-sphere intersection on the CPU, at the pixel center.
    let world = gpu.world_mut();
    let (camera, gt) = world
        .query::<(&Camera, &GlobalTransform)>()
        .get(world, cam)
        .unwrap();
    let ray = camera
        .viewport_to_world(gt, CENTER.as_vec2() + Vec2::splat(0.5))
        .expect("raio");
    let c = Vec3::new(0.0, 0.6, 0.0);
    let oc = ray.origin - c;
    let b = oc.dot(*ray.direction);
    let t = -b - (b * b - (oc.length_squared() - 0.36)).sqrt();
    let hit = ray.origin + *ray.direction * t;
    let err = (rec.input.world_position - hit).abs().max_element();
    println!(
        "pixel {CENTER}: world_position {} vs CPU {hit} (error {err:.2e}); {} fragment(s)",
        rec.input.world_position, report.fragments
    );
    assert!(
        err <= 1e-3,
        "world_position far from the intersection: {err}"
    );
    // The geometric normal matches the sphere's (the UV mesh approximates the sphere).
    let n_err = (rec.input.world_normal - (hit - c).normalize()).length();
    assert!(n_err < 2e-2, "normal: {n_err}");
    assert_eq!(
        rec.input.frag_coord.xy(),
        CENTER.as_vec2() + Vec2::splat(0.5)
    );
    gpu.preview_end(session);
}

#[prism_test]
fn pixel_inspector_two_quads(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        |world, _| {
            let quad = world
                .resource_mut::<Assets<Mesh>>()
                .add(Rectangle::new(1.0, 1.0));
            let h = world.resource_mut::<Assets<DbgMat>>().add(material());
            // Facing the camera (at (0, 2.6, 6)), one behind the other.
            for z in [0.0, 1.0] {
                world.spawn((
                    Mesh3d(quad.clone()),
                    MeshMaterial3d(h.clone()),
                    Transform::from_xyz(0.0, 0.6, z).looking_at(Vec3::new(0.0, 2.6, 6.0), Vec3::Y)
                        * Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI)),
                ));
            }
        },
    );
    // The point (0, 0.6, 1) projected: the center of both quads (on the same line of sight).
    gpu.update_n(3);
    let cam = camera(gpu.world_mut());
    let pos = {
        let world = gpu.world_mut();
        let (camera, gt) = world
            .query::<(&Camera, &GlobalTransform)>()
            .get(world, cam)
            .unwrap();
        camera
            .world_to_viewport(gt, Vec3::new(0.0, 0.6, 1.0))
            .unwrap()
            .as_uvec2()
    };
    select(gpu, pos);
    let report = wait_pixel(gpu);
    let zs: Vec<f32> = report.records.iter().map(|r| r.frag_coord.z).collect();
    println!(
        "pixel {pos}: {} fragments, z = {zs:?}, visible = {:?}",
        report.fragments, report.visible
    );
    assert_eq!(report.fragments, 2, "both quads write the pixel");
    assert_eq!(report.records.len(), 2);
    assert_eq!(
        report.visible,
        Some(0),
        "the visible one has the larger z (reversed Z)"
    );
    assert!(zs[0] > zs[1]);
    // The nearest is the one at z = 1 in world space.
    let near = &report.records[0].input.world_position;
    assert!((near.z - 1.0).abs() < 0.05, "{near}");
    gpu.preview_end(session);
}

#[prism_test]
fn pixel_inspector_deferred(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let settings = PreviewSettings {
        deferred: true,
        ..default()
    };
    let session = gpu.preview_begin(PreviewScene::Sphere, &settings, spawn_sphere);
    select(gpu, CENTER);
    let report = wait_pixel(gpu);
    let rec = report.visible_record().unwrap();
    assert_eq!(rec.pass, RecordPass::Deferred);
    assert_eq!(rec.lit, None, "lit = n/a in deferred");
    assert!(
        (rec.surface.base_color - material().tint.truncate())
            .abs()
            .max_element()
            <= 1e-5
    );
    println!(
        "deferred: {} record(s), base_color {}",
        report.records.len(),
        rec.surface.base_color
    );
    gpu.preview_end(session);
}
