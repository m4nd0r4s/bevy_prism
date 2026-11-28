//! `.kernel.ron` (prism-sjr.7, `docs/phase-4-design.md` §2.6).
//!
//! - `kernel_preset_equals_code`: the erosion job (64×64 heightmap) from `jobs/erosion.kernel.ron`
//!   produces the same buffer, bit for bit, as the same `ComputeJob` built in code.
//! - `kernel_preset_reload`: changing `rate` in the file changes the result after the reload (=
//!   the code job with the new value), without a new pipeline; changing `defs` creates a pipeline.
//! - `kernel_preset_unknown_name`: a name that is not in `GpuResourceNames` becomes an error with
//!   "did you mean".
//!
//!   cargo test -p prism_asset --test kernel_preset

use bevy::prelude::*;
use prism_asset::{KernelPresetJob, KernelPresetPlugin};
use prism_bevy_compat::pipelines;
use prism_bevy_compat::schedule::RenderApp;
use prism_compute::prelude::*;
use prism_compute::{GpuResourceNames, load_kernel_asset};
use prism_gpu::GpuBuffer;
use prism_shader::{ShaderDefVal, ShaderError};
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets};

const N: usize = 64 * 64;
const PRESET: &str = "jobs/erosion.kernel.ron";

struct Terrain {
    heights: GpuBuffer<f32>,
    water: GpuBuffer<f32>,
    eroded: GpuBuffer<f32>,
}

#[derive(Resource, Default)]
struct Errors(Vec<String>);

fn collect(mut ev: MessageReader<ShaderError>, mut out: ResMut<Errors>) {
    out.0.extend(ev.read().map(|e| e.0.to_string()));
}

fn setup(name: &str) -> Option<(GpuTestContext, HotAssets, Terrain)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name} (no GPU adapter)");
        return None;
    };
    gpu.app()
        .add_plugins(KernelPresetPlugin)
        .init_resource::<Errors>()
        .add_systems(Last, collect);
    let fs = gpu.hot_assets().unwrap().clone();
    // Deterministic terrain: sines + integer noise.
    let heights: Vec<f32> = (0..N)
        .map(|i| {
            let (x, y) = ((i % 64) as f32, (i / 64) as f32);
            let n = ((i as u32).wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0;
            (x * 0.21).sin() * (y * 0.17).cos() + 0.3 * n
        })
        .collect();
    let water: Vec<f32> = (0..N).map(|i| (i % 7) as f32 * 0.05).collect();
    let t = Terrain {
        heights: gpu.buffer(heights),
        water: gpu.buffer(water),
        eroded: gpu.buffer(vec![0.0f32; N]),
    };
    {
        let mut names = gpu.world_mut().resource_mut::<GpuResourceNames>();
        names.insert("terrain.heights", &t.heights);
        names.insert("terrain.water", &t.water);
        names.insert("terrain.eroded", &t.eroded);
    }
    Some((gpu, fs, t))
}

/// The same job in code, writing to `out`.
fn code_job(gpu: &mut GpuTestContext, t: &Terrain, out: &GpuBuffer<f32>, rate: f32, hq: bool) {
    let k = load_kernel_asset(gpu.world_mut(), "shaders/erosion.wesl#erode");
    gpu.spawn((
        ComputeJob::new(k)
            .bind("heights", &t.heights)
            .bind("water", &t.water)
            .bind("eroded", out)
            .set("rate", rate)
            .set("iterations", 50u32)
            .set("rain", Vec2::new(0.01, 0.0))
            .shader_def(ShaderDefVal::Bool("HIGH_QUALITY".into(), hq)),
        Dispatch::per_element(&t.heights),
        RunEvery::Frame,
    ));
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn kernel_pipelines(gpu: &mut GpuTestContext) -> usize {
    let render = gpu.app().get_sub_app(RenderApp).unwrap();
    pipelines::snapshot(render.world()).count("prism_kernel_erode")
}

#[test]
fn kernel_preset_equals_code() {
    let Some((mut gpu, _fs, t)) = setup("kernel_preset_equals_code") else {
        return;
    };
    let preset = gpu.world().resource::<AssetServer>().load(PRESET);
    gpu.spawn(KernelPresetJob(preset));
    let code_out = gpu.buffer(vec![0.0f32; N]);
    code_job(&mut gpu, &t, &code_out, 0.3, true);
    gpu.update_n(10);
    let (a, b, h) = (
        gpu.read(&t.eroded),
        gpu.read(&code_out),
        gpu.read(&t.heights),
    );
    let changed = a.iter().zip(&h).filter(|(x, y)| x != y).count();
    println!("kernel_preset_equals_code: {changed} of {N} cells eroded");
    assert!(changed > N / 4, "erosion should change the terrain");
    assert_eq!(bits(&a), bits(&b), "preset = code job, bit for bit");
    assert!(gpu.world().resource::<Errors>().0.is_empty());
}

#[test]
fn kernel_preset_reload() {
    let Some((mut gpu, fs, t)) = setup("kernel_preset_reload") else {
        return;
    };
    let preset = gpu.world().resource::<AssetServer>().load(PRESET);
    gpu.spawn(KernelPresetJob(preset));
    let want = gpu.buffer(vec![0.0f32; N]);
    code_job(&mut gpu, &t, &want, 0.9, true);
    gpu.update_n(10);
    let before = gpu.read(&t.eroded);
    let n0 = kernel_pipelines(&mut gpu);

    let src = fs.read(PRESET).unwrap();
    fs.modify(PRESET, &src.replace("rate: 0.3", "rate: 0.9"));
    let want_bits = bits(&gpu.read(&want));
    let mut frames = 0;
    loop {
        gpu.update_n(2);
        frames += 2;
        if bits(&gpu.read(&t.eroded)) == want_bits {
            break;
        }
        assert!(frames < 300, "the result did not follow the new rate");
    }
    let after = gpu.read(&t.eroded);
    let n1 = kernel_pipelines(&mut gpu);
    assert_ne!(bits(&before), bits(&after));

    // `defs` changes: new pipeline.
    fs.modify(
        PRESET,
        &src.replace("rate: 0.3", "rate: 0.9")
            .replace("HIGH_QUALITY: true", "HIGH_QUALITY: false"),
    );
    let mut n2 = n1;
    for _ in 0..150 {
        gpu.update();
        n2 = kernel_pipelines(&mut gpu);
        if n2 > n1 {
            break;
        }
    }
    println!(
        "kernel_preset_reload: {frames} frames until the new rate; erode pipelines {n0} → {n1} (set) → {n2} (defs)"
    );
    assert_eq!(n1, n0, "changing `set` does not create a pipeline");
    assert_eq!(n2, n1 + 1, "changing `defs` creates a pipeline");
    assert!(gpu.world().resource::<Errors>().0.is_empty());
}

#[test]
fn kernel_preset_unknown_name() {
    let Some((mut gpu, fs, _t)) = setup("kernel_preset_unknown_name") else {
        return;
    };
    let src = fs.read(PRESET).unwrap();
    fs.write(
        "jobs/bad.kernel.ron",
        &src.replace("\"terrain.water\"", "\"terrain.watr\""),
    );
    let preset = gpu
        .world()
        .resource::<AssetServer>()
        .load("jobs/bad.kernel.ron");
    let job = gpu.spawn(KernelPresetJob(preset));
    gpu.update_until("the name error", 300, |w| {
        w.entity(job)
            .get::<JobStatus>()
            .is_some_and(JobStatus::is_error)
    });
    gpu.update();
    let errs = gpu.world().resource::<Errors>().0.clone();
    println!("kernel_preset_unknown_name: {}", errs.join(" | "));
    assert!(
        errs.iter()
            .any(|e| e.contains("terrain.watr") && e.contains("did you mean `terrain.water`?")),
        "{errs:#?}"
    );
}
