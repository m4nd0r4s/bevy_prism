//! Pipeline pre-warm and `prism_pipelines.ron` (prism-sjr.8, `docs/phase-4-design.md` §3.4).
//!
//! `prewarm_no_hitch`: 3 materials × 2 variants. (1) Control, no record: spawning the 6 after 60
//! frames creates pipelines, and the frame of their first appearance exceeds 1.5× the median of
//! the previous 30 (on the Mac compilation is synchronous, B1). (2) One run writes
//! `prism_pipelines.ron`. (3) With the file, the same materials are pre-warmed when they appear
//! as assets: the spawn creates no pipeline (`+0`) and the frame stays ≤ 1.5× the median.
//!
//! `prewarm_dynamic` (prism-sjr.25): the same script with the 6 materials as
//! `DynamicSurfaceMaterial` (the same definitions, from the same `.wesl` files): the dynamic
//! material's `specialize` records, the file has `DynamicSurfaceMaterial` entries, and with it
//! the spawn stays at `+0`.
//!
//!   cargo test -p prism_asset --test prewarm -- --nocapture

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use bevy::prelude::*;
use prism_asset::prelude::*;
use prism_asset::{PipelineRecord, save_pipeline_record};
use prism_bevy_compat::pipelines;
use prism_bevy_compat::prewarm::PrewarmQueue;
use prism_bevy_compat::schedule::RenderApp;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/pw_a.wesl")]
struct PwA {
    #[param]
    tint: LinearRgba,
    #[variant]
    alt: bool,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/pw_b.wesl")]
struct PwB {
    #[param]
    tint: LinearRgba,
    #[variant]
    alt: bool,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/pw_c.wesl")]
struct PwC {
    #[param]
    tint: LinearRgba,
    #[variant]
    alt: bool,
}

#[derive(Resource, Clone)]
struct Sphere(Handle<Mesh>);

/// The specialization record (`prism_material::record`) is process-global: the tests that clear
/// or enable it run one at a time.
static RECORD_LOCK: Mutex<()> = Mutex::new(());

/// Typed (`PwA`/`PwB`/`PwC`) or the same definitions as `DynamicSurfaceMaterial`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Typed,
    Dynamic,
}

fn pw_def(name: &str) -> DynamicSurfaceDef {
    DynamicSurfaceDef::new(name, &format!("materials/{name}.wesl"))
        .with_param("tint", prism_asset::MatType::Color)
        .with_variant("alt", prism_asset::MatType::Bool)
}

fn pw_dynamic(name: &str, tint: LinearRgba, alt: bool) -> DynamicSurfaceMaterial {
    let mut d = DynamicSurfaceMaterial::new(pw_def(name)).unwrap();
    d.set("tint", tint).unwrap();
    d.set("alt", alt).unwrap();
    d
}

struct Measure {
    spawn_ms: f64,
    median_ms: f64,
    pipelines_before: usize,
    pipelines_after: usize,
    image: Rgba8Image,
}

fn count(gpu: &mut GpuTestContext) -> usize {
    let render = gpu.app().get_sub_app(RenderApp).expect("render world");
    pipelines::snapshot(render.world()).count("prism_material_pw_")
}

fn timed(gpu: &mut GpuTestContext) -> f64 {
    let t = Instant::now();
    gpu.update();
    t.elapsed().as_secs_f64() * 1e3
}

/// One run: a floor-only scene, 6 materials created as assets, 60 frames, spawn of the 6 spheres
/// and the spawn frame's time.
fn run(name: &str, record: Option<&Path>, save: bool) -> Option<Measure> {
    run_kind(name, record, save, Kind::Typed)
}

fn run_kind(name: &str, record: Option<&Path>, save: bool, kind: Kind) -> Option<Measure> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name} (no GPU adapter)");
        return None;
    };
    match kind {
        Kind::Typed => {
            gpu.app()
                .add_surface_material_asset::<PwA>()
                .add_surface_material_asset::<PwB>()
                .add_surface_material_asset::<PwC>();
        }
        Kind::Dynamic => {
            gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
        }
    }
    if let Some(p) = record {
        gpu.world_mut().insert_resource(PipelineRecord::file(p));
    }
    let s = gpu.preview_begin(PreviewScene::Floor, &PreviewSettings::default(), |w, a| {
        w.insert_resource(Sphere(a.sphere.clone()));
    });
    let _ = gpu.preview_capture(&s);
    // The 6 materials appear as assets (the automatic pre-warm acts here, with the file).
    let tint = |r, g, b| LinearRgba::new(r, g, b, 1.0);
    let mats: Vec<UntypedHandle> = {
        let w = gpu.world_mut();
        let mut v = Vec::new();
        if kind == Kind::Dynamic {
            let mut d = w.resource_mut::<Assets<DynamicSurfaceMaterial>>();
            for alt in [false, true] {
                v.push(
                    d.add(pw_dynamic("pw_a", tint(0.8, 0.3, 0.2), alt))
                        .untyped(),
                );
                v.push(
                    d.add(pw_dynamic("pw_b", tint(0.2, 0.7, 0.3), alt))
                        .untyped(),
                );
                v.push(
                    d.add(pw_dynamic("pw_c", tint(0.2, 0.3, 0.8), alt))
                        .untyped(),
                );
            }
        }
        for alt in [false, true].into_iter().filter(|_| kind == Kind::Typed) {
            v.push(
                w.resource_mut::<Assets<PwA>>()
                    .add(PwA {
                        tint: tint(0.8, 0.3, 0.2),
                        alt,
                    })
                    .untyped(),
            );
            v.push(
                w.resource_mut::<Assets<PwB>>()
                    .add(PwB {
                        tint: tint(0.2, 0.7, 0.3),
                        alt,
                    })
                    .untyped(),
            );
            v.push(
                w.resource_mut::<Assets<PwC>>()
                    .add(PwC {
                        tint: tint(0.2, 0.3, 0.8),
                        alt,
                    })
                    .untyped(),
            );
        }
        v
    };
    // Warm up the non-pipeline spawn path (mesh instance buffers, visibility lists): 6 spheres
    // with a `StandardMaterial` for a few frames, then despawned. That way the measured frame
    // differs from the control only by compilation.
    {
        let sphere = gpu.world().resource::<Sphere>().0.clone();
        let w = gpu.world_mut();
        let std = w
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let ents: Vec<Entity> = (0..6)
            .map(|i| {
                w.spawn((
                    Mesh3d(sphere.clone()),
                    MeshMaterial3d(std.clone()),
                    Transform::from_xyz(-2.5 + i as f32, 0.6, 3.0),
                ))
                .id()
            })
            .collect();
        gpu.update_n(5);
        for e in ents {
            gpu.world_mut().despawn(e);
        }
    }
    let mut frames: Vec<f64> = (0..60).map(|_| timed(&mut gpu)).collect();
    let before = count(&mut gpu);
    let sphere = gpu.world().resource::<Sphere>().0.clone();
    for (i, m) in mats.iter().enumerate() {
        let t = Transform::from_xyz(
            -2.5 + (i % 3) as f32 * 2.5,
            0.6,
            -1.0 + (i / 3) as f32 * 2.0,
        )
        .with_scale(Vec3::splat(0.8));
        let w = gpu.world_mut();
        let mut e = w.spawn((Mesh3d(sphere.clone()), t));
        if kind == Kind::Dynamic {
            e.insert(DynamicMaterial3d(
                m.clone().typed::<DynamicSurfaceMaterial>(),
            ));
            continue;
        }
        match i % 3 {
            0 => e.insert(MeshMaterial3d(m.clone().typed::<PwA>())),
            1 => e.insert(MeshMaterial3d(m.clone().typed::<PwB>())),
            _ => e.insert(MeshMaterial3d(m.clone().typed::<PwC>())),
        };
    }
    let spawn_ms = timed(&mut gpu);
    let after = count(&mut gpu);
    let image = gpu.preview_capture(&s);
    let mut last30 = frames.split_off(30);
    last30.sort_by(f64::total_cmp);
    let median_ms = (last30[14] + last30[15]) / 2.0;
    let stats = gpu
        .world()
        .get_resource::<PrewarmQueue>()
        .map(PrewarmQueue::stats)
        .unwrap_or_default();
    println!(
        "{name}: pw pipelines {before} → {after}; spawn frame {spawn_ms:.2} ms, median of the \
         previous 30 {median_ms:.2} ms ({:.2}×); pre-warm {stats:?}",
        spawn_ms / median_ms
    );
    if save {
        let n = save_pipeline_record(gpu.world()).expect("write prism_pipelines.ron");
        println!("{name}: {n} specializations written");
    }
    gpu.preview_end(s);
    Some(Measure {
        spawn_ms,
        median_ms,
        pipelines_before: before,
        pipelines_after: after,
        image,
    })
}

fn record_path() -> PathBuf {
    let dir = option_env!("CARGO_TARGET_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    dir.join("prism_prewarm_test/prism_pipelines.ron")
}

#[test]
fn prewarm_no_hitch() {
    let _serial = RECORD_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let path = record_path();
    let _ = std::fs::remove_file(&path);
    prism_material::record::set_recording(false);
    prism_material::record::clear_recorded();

    // (1) Control: no record.
    let Some(control) = run("control", None, false) else {
        return;
    };
    // (2) Recording.
    prism_material::record::clear_recorded();
    let Some(rec) = run("recording", Some(&path), true) else {
        return;
    };
    let text = std::fs::read_to_string(&path).expect("prism_pipelines.ron written");
    assert!(text.contains("bevy: \"0.20.1\""), "{text}");
    assert!(
        text.contains("Position") && text.contains("Prepass"),
        "{text}"
    );
    // (3) With the file. The `+0` is deterministic; the frame time has system noise (the typical
    // excess is ~1.2-1.4× the median, from non-pipeline work): up to 3 attempts for the timing
    // metric.
    let mut warm = None;
    for attempt in 1..=3 {
        prism_material::record::clear_recorded();
        let Some(m) = run(&format!("pre-warm (attempt {attempt})"), Some(&path), false) else {
            return;
        };
        let ok = m.spawn_ms <= 1.5 * m.median_ms;
        assert_eq!(
            m.pipelines_after, m.pipelines_before,
            "with pre-warm the spawn creates no pipeline (+0)"
        );
        warm = Some(m);
        if ok {
            break;
        }
    }
    let warm = warm.unwrap();

    assert!(
        control.pipelines_after > control.pipelines_before,
        "control: the spawn compiles pipelines"
    );
    assert_eq!(
        rec.pipelines_after - rec.pipelines_before,
        control.pipelines_after - control.pipelines_before
    );
    assert!(
        control.spawn_ms > 1.5 * control.median_ms,
        "control: the spawn frame ({:.2} ms) should exceed 1.5× the median ({:.2} ms)",
        control.spawn_ms,
        control.median_ms
    );
    assert_eq!(
        warm.pipelines_after, warm.pipelines_before,
        "with pre-warm the spawn creates no pipeline (+0)"
    );
    assert_eq!(
        warm.pipelines_before, control.pipelines_after,
        "pre-warm created the same pipelines the spawn would create"
    );
    assert!(
        warm.spawn_ms <= 1.5 * warm.median_ms,
        "with pre-warm the spawn frame ({:.2} ms) stays ≤ 1.5× the median ({:.2} ms)",
        warm.spawn_ms,
        warm.median_ms
    );
    assert_eq!(
        warm.image, control.image,
        "same image with and without pre-warm"
    );
}

/// A file with a different stamp is discarded without an error (R8).
#[test]
fn prewarm_stamp_mismatch_is_ignored() {
    let dir = record_path().with_file_name("stamp");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("prism_pipelines.ron");
    std::fs::write(
        &path,
        "(bevy: \"0.19.0\", prism: \"0.0.0\", adapter: \"x\", entries: [])",
    )
    .unwrap();
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP prewarm_stamp_mismatch_is_ignored (no GPU adapter)");
        return;
    };
    gpu.app().add_surface_material_asset::<PwA>();
    gpu.world_mut().insert_resource(PipelineRecord::file(&path));
    gpu.update_n(3);
    let rec = gpu.world().resource::<PipelineRecord>();
    assert!(rec.is_loaded());
    assert!(rec.entries().is_empty());
    assert!(
        rec.discarded().is_some_and(|d| d.contains("0.19.0")),
        "{:?}",
        rec.discarded()
    );
}

/// `commands.prewarm(handles)` without a file: the type's already-seen specializations (mesh key
/// and layout of one variant) are replayed with another variant's key before the spawn.
#[test]
fn prewarm_on_demand() {
    use prism_asset::PrewarmCommandsExt;
    let _serial = RECORD_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP prewarm_on_demand (no GPU adapter)");
        return;
    };
    prism_material::record::set_recording(true);
    gpu.app().add_surface_material_asset::<PwA>();
    let s = gpu.preview_begin(PreviewScene::Floor, &PreviewSettings::default(), |w, a| {
        w.insert_resource(Sphere(a.sphere.clone()));
        let m = w.resource_mut::<Assets<PwA>>().add(PwA {
            tint: LinearRgba::new(0.8, 0.3, 0.2, 1.0),
            alt: false,
        });
        w.spawn((
            Mesh3d(a.sphere.clone()),
            MeshMaterial3d(m),
            Transform::from_xyz(-1.0, 0.6, 0.0),
        ));
    });
    let _ = gpu.preview_capture(&s);
    let seen = count(&mut gpu);
    let alt = gpu.world_mut().resource_mut::<Assets<PwA>>().add(PwA {
        tint: LinearRgba::new(0.2, 0.3, 0.8, 1.0),
        alt: true,
    });
    gpu.world_mut().commands().prewarm(&[alt.clone().untyped()]);
    gpu.update_until("the on-demand pre-warm", 120, |w| {
        w.resource::<PrewarmQueue>().stats().assets >= 1
    });
    let warmed = count(&mut gpu);
    let sphere = gpu.world().resource::<Sphere>().0.clone();
    gpu.world_mut().spawn((
        Mesh3d(sphere),
        MeshMaterial3d(alt),
        Transform::from_xyz(1.0, 0.6, 0.0),
    ));
    let _ = gpu.preview_capture(&s);
    let after = count(&mut gpu);
    println!("prewarm_on_demand: pw pipelines {seen} → {warmed} (pre-warm) → {after} (spawn)");
    assert_eq!(warmed, 2 * seen, "the new variant got the same passes");
    assert_eq!(after, warmed, "the spawn creates no pipeline");
    gpu.preview_end(s);
}

/// `DynamicSurfaceMaterial` pre-warm (prism-sjr.25): records and replays through the file like
/// the typed materials; the spawn with the file creates no pipeline.
#[test]
fn prewarm_dynamic() {
    let _serial = RECORD_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let path = record_path()
        .with_file_name("dynamic")
        .join("prism_pipelines.ron");
    let _ = std::fs::remove_file(&path);
    prism_material::record::set_recording(false);
    prism_material::record::clear_recorded();

    let Some(control) = run_kind("dynamic, control", None, false, Kind::Dynamic) else {
        return;
    };
    prism_material::record::clear_recorded();
    let Some(rec) = run_kind("dynamic, recording", Some(&path), true, Kind::Dynamic) else {
        return;
    };
    let text = std::fs::read_to_string(&path).expect("prism_pipelines.ron written");
    let dynamic_entries = text.matches("DynamicSurfaceMaterial").count();
    println!("prewarm_dynamic: {dynamic_entries} dynamic entries in the file");
    assert!(dynamic_entries > 0, "{text}");
    prism_material::record::clear_recorded();
    let Some(warm) = run_kind("dynamic, pre-warm", Some(&path), false, Kind::Dynamic) else {
        return;
    };
    assert!(
        control.pipelines_after > control.pipelines_before,
        "control: the spawn compiles pipelines"
    );
    assert_eq!(
        rec.pipelines_after - rec.pipelines_before,
        control.pipelines_after - control.pipelines_before
    );
    assert_eq!(
        warm.pipelines_after, warm.pipelines_before,
        "with pre-warm the dynamic material's spawn creates no pipeline (+0)"
    );
    assert_eq!(
        warm.pipelines_before, control.pipelines_after,
        "pre-warm created the same pipelines the spawn would create"
    );
    assert_eq!(
        warm.image, control.image,
        "same image with and without pre-warm"
    );
}
