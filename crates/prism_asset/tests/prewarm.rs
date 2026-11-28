//! Pre-warm de pipelines e `prism_pipelines.ron` (prism-sjr.8, `docs/phase-4-design.md` §3.4).
//!
//! `prewarm_no_hitch`: 3 materiais × 2 variantes. (1) Controle, sem registro: spawnar os 6
//! depois de 60 frames cria pipelines e o frame da primeira aparição passa de 1,5× a mediana dos
//! 30 anteriores (no Mac a compilação é síncrona, B1). (2) Uma execução grava o
//! `prism_pipelines.ron`. (3) Com o arquivo, os mesmos materiais são pré-aquecidos quando
//! aparecem como assets: o spawn não cria pipeline (`+0`) e o frame fica ≤ 1,5× a mediana.
//!
//! `prewarm_dynamic` (prism-sjr.25): o mesmo roteiro com os 6 materiais como
//! `DynamicSurfaceMaterial` (as mesmas definições, pelos mesmos `.wesl`): o `specialize` do
//! dinâmico grava, o arquivo tem as entradas do tipo `DynamicSurfaceMaterial`, e com ele o spawn
//! fica em `+0`.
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

/// O registro de especializações (`prism_material::record`) é global ao processo: os testes que
/// o limpam ou ligam rodam um de cada vez.
static RECORD_LOCK: Mutex<()> = Mutex::new(());

/// Tipados (`PwA`/`PwB`/`PwC`) ou as mesmas definições como `DynamicSurfaceMaterial`.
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

/// Uma execução: cena só com o chão, 6 materiais criados como assets, 60 frames, spawn das 6
/// esferas e o tempo do frame do spawn.
fn run(name: &str, record: Option<&Path>, save: bool) -> Option<Measure> {
    run_kind(name, record, save, Kind::Typed)
}

fn run_kind(name: &str, record: Option<&Path>, save: bool, kind: Kind) -> Option<Measure> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: sem adapter de GPU");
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
    // Os 6 materiais aparecem como assets (o pre-warm automático age aqui, com o arquivo).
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
    // Aquece o caminho de spawn que não é de pipeline (buffers de instâncias de mesh, listas de
    // visibilidade): 6 esferas com um `StandardMaterial` por alguns frames, depois despawnadas.
    // Assim o frame medido difere do controle só pela compilação.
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
        "{name}: pipelines pw {before} → {after}; frame do spawn {spawn_ms:.2} ms, mediana dos 30 \
         anteriores {median_ms:.2} ms ({:.2}×); pre-warm {stats:?}",
        spawn_ms / median_ms
    );
    if save {
        let n = save_pipeline_record(gpu.world()).expect("gravar prism_pipelines.ron");
        println!("{name}: {n} especializações gravadas");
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

    // (1) Controle: sem registro.
    let Some(control) = run("controle", None, false) else {
        return;
    };
    // (2) Gravação.
    prism_material::record::clear_recorded();
    let Some(rec) = run("gravação", Some(&path), true) else {
        return;
    };
    let text = std::fs::read_to_string(&path).expect("prism_pipelines.ron gravado");
    assert!(text.contains("bevy: \"0.20.1\""), "{text}");
    assert!(
        text.contains("Position") && text.contains("Prepass"),
        "{text}"
    );
    // (3) Com o arquivo. O `+0` é determinístico; o tempo do frame tem ruído do sistema (o
    // excesso típico é ~1,2-1,4× a mediana, de trabalho que não é de pipeline): até 3
    // tentativas para a métrica de tempo.
    let mut warm = None;
    for attempt in 1..=3 {
        prism_material::record::clear_recorded();
        let Some(m) = run(
            &format!("pre-warm (tentativa {attempt})"),
            Some(&path),
            false,
        ) else {
            return;
        };
        let ok = m.spawn_ms <= 1.5 * m.median_ms;
        assert_eq!(
            m.pipelines_after, m.pipelines_before,
            "com o pre-warm o spawn não cria pipeline (+0)"
        );
        warm = Some(m);
        if ok {
            break;
        }
    }
    let warm = warm.unwrap();

    assert!(
        control.pipelines_after > control.pipelines_before,
        "controle: o spawn compila pipelines"
    );
    assert_eq!(
        rec.pipelines_after - rec.pipelines_before,
        control.pipelines_after - control.pipelines_before
    );
    assert!(
        control.spawn_ms > 1.5 * control.median_ms,
        "controle: o frame do spawn ({:.2} ms) deveria passar de 1,5× a mediana ({:.2} ms)",
        control.spawn_ms,
        control.median_ms
    );
    assert_eq!(
        warm.pipelines_after, warm.pipelines_before,
        "com o pre-warm o spawn não cria pipeline (+0)"
    );
    assert_eq!(
        warm.pipelines_before, control.pipelines_after,
        "o pre-warm criou os mesmos pipelines que o spawn criaria"
    );
    assert!(
        warm.spawn_ms <= 1.5 * warm.median_ms,
        "com o pre-warm o frame do spawn ({:.2} ms) fica ≤ 1,5× a mediana ({:.2} ms)",
        warm.spawn_ms,
        warm.median_ms
    );
    assert_eq!(warm.image, control.image, "mesma imagem com e sem pre-warm");
}

/// Um arquivo com outro carimbo é descartado sem erro (R8).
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
        println!("SKIP prewarm_stamp_mismatch_is_ignored: sem adapter de GPU");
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

/// `commands.prewarm(handles)` sem arquivo: as especializações já vistas do tipo (mesh key e
/// layout de uma variante) são reproduzidas com a chave de outra variante antes do spawn.
#[test]
fn prewarm_on_demand() {
    use prism_asset::PrewarmCommandsExt;
    let _serial = RECORD_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP prewarm_on_demand: sem adapter de GPU");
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
    gpu.update_until("o pre-warm sob demanda", 120, |w| {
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
    println!("prewarm_on_demand: pipelines pw {seen} → {warmed} (pre-warm) → {after} (spawn)");
    assert_eq!(warmed, 2 * seen, "a variante nova ganhou os mesmos passes");
    assert_eq!(after, warmed, "o spawn não cria pipeline");
    gpu.preview_end(s);
}

/// O pre-warm do `DynamicSurfaceMaterial` (prism-sjr.25): grava e reproduz pelo arquivo como
/// os tipados; o spawn com o arquivo não cria pipeline.
#[test]
fn prewarm_dynamic() {
    let _serial = RECORD_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let path = record_path()
        .with_file_name("dynamic")
        .join("prism_pipelines.ron");
    let _ = std::fs::remove_file(&path);
    prism_material::record::set_recording(false);
    prism_material::record::clear_recorded();

    let Some(control) = run_kind("dinâmico, controle", None, false, Kind::Dynamic) else {
        return;
    };
    prism_material::record::clear_recorded();
    let Some(rec) = run_kind("dinâmico, gravação", Some(&path), true, Kind::Dynamic) else {
        return;
    };
    let text = std::fs::read_to_string(&path).expect("prism_pipelines.ron gravado");
    let dynamic_entries = text.matches("DynamicSurfaceMaterial").count();
    println!("prewarm_dynamic: {dynamic_entries} entradas do dinâmico no arquivo");
    assert!(dynamic_entries > 0, "{text}");
    prism_material::record::clear_recorded();
    let Some(warm) = run_kind("dinâmico, pre-warm", Some(&path), false, Kind::Dynamic) else {
        return;
    };
    assert!(
        control.pipelines_after > control.pipelines_before,
        "controle: o spawn compila pipelines"
    );
    assert_eq!(
        rec.pipelines_after - rec.pipelines_before,
        control.pipelines_after - control.pipelines_before
    );
    assert_eq!(
        warm.pipelines_after, warm.pipelines_before,
        "com o pre-warm o spawn do dinâmico não cria pipeline (+0)"
    );
    assert_eq!(
        warm.pipelines_before, control.pipelines_after,
        "o pre-warm criou os mesmos pipelines que o spawn criaria"
    );
    assert_eq!(warm.image, control.image, "mesma imagem com e sem pre-warm");
}
