//! GPU tests for `GpuInstances` (Phase 2, wave 2), in a single headless `App` with four cameras
//! rendering to offscreen images; verification is done on the screenshots' pixels.
//!
//! 1. **GPU culling + indirect:** 10 000 instances in a 100×100 grid; `CullReset` zeroes the
//!    `instance_count`, `Cull` (with `GpuOrder::after("reset")`) copies into `visible` only those
//!    in the left half (x < 0) and counts them with `atomicAdd`. The draw uses
//!    `GpuInstances::indirect(&visible, &args)`. Expected: `instance_count == 5000` (read back)
//!    and, in the 256×256 screenshot, the left half covered and the right half empty.
//! 2. **Fixed count:** buffer with 5 instances, `GpuInstances::count(&buf, 4)`: the 4 green ones
//!    appear, the 5th (blue, in the center) does not.
//! 3. **Custom shader** (`GpuInstanceMaterial::with_shader`) with `Vec4` instances: paints
//!    magenta.
//! 4. **Alpha blending** (`InstanceBlend::Alpha`): two overlapping instances, opaque green behind
//!    and red with alpha 0.5 in front, drawn in that order: the center gets half of each.
//! 5. **Graph:** `cull` and `reset` go to a stage before the draw, and the copy system
//!    `prism_instances::count` depends on `cull`.
//!
//! Without a GPU adapter (or with `PRISM_SKIP_GPU=1`) it prints `SKIP` and passes.
//!
//!   cargo test -p prism_instances --test gpu_instances

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use prism_compute::prelude::*;
use prism_gpu::prelude::*;
use prism_instances::prelude::*;

const GRID: u32 = 100;
const N: u32 = GRID * GRID;
const BIG: u32 = 256;
const SMALL: u32 = 64;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/cull_reset.wesl")]
struct CullReset {
    #[storage(read_write, atomic)]
    args: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/cull.wesl")]
struct Cull {
    #[storage(read)]
    all: GpuBuffer<InstanceTransform>,
    #[storage(write)]
    visible: GpuBuffer<InstanceTransform>,
    #[storage(read_write, atomic)]
    args: GpuBuffer<u32>,
    #[uniform]
    bounds: Vec4,
}

const CUSTOM_SHADER: &str = r#"
struct View { clip_from_world: mat4x4<f32> };
struct Params { world_from_local: mat4x4<f32>, light: vec4<f32>, flags: vec4<u32> };
@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<storage, read> instances: array<vec4<f32>>;
@group(1) @binding(1) var<uniform> params: Params;
@vertex
fn vertex(@location(0) position: vec3<f32>, @builtin(instance_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = instances[i];
    return view.clip_from_world * params.world_from_local * vec4<f32>(position * p.w + p.xyz, 1.0);
}
@fragment
fn fragment() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.0, 1.0, 1.0); }
"#;

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Scene {
    Cull,
    Count,
    Custom,
    Blend,
}

#[derive(Resource, Default)]
struct Shots {
    requested: bool,
    images: Vec<(Scene, Image)>,
    attempts: u32,
}

static RENDERER_READY: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::env::var_os("PRISM_SKIP_GPU").is_some() {
        println!("SKIP (PRISM_SKIP_GPU)");
        return;
    }
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(AppExit::Success) => {}
        Ok(AppExit::Error(code)) => std::process::exit(code.get().into()),
        Err(_) if !RENDERER_READY.load(Ordering::SeqCst) => println!("SKIP (no GPU adapter)"),
        Err(e) => std::panic::resume_unwind(e),
    }
}

fn run() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .disable::<WinitPlugin>(),
        ScheduleRunnerPlugin::run_loop(Duration::from_millis(2)),
        PrismComputePlugin,
        PrismInstancesPlugin,
    ))
    .insert_resource(prism_shader::PrismShaderSettings { mirror_dir: None })
    .add_kernel::<CullReset>()
    .add_kernel::<Cull>()
    .init_resource::<Shots>()
    .add_systems(PreStartup, || RENDERER_READY.store(true, Ordering::SeqCst))
    .add_systems(Startup, setup)
    .add_systems(Update, check);
    if app
        .get_sub_app(prism_bevy_compat::schedule::RenderApp)
        .is_none()
    {
        println!("SKIP (no RenderApp)");
        return AppExit::Success;
    }
    app.run()
}

fn camera(
    gpu: &mut GpuAssets,
    size: u32,
    x: f32,
    extent: f32,
    scene: Scene,
    order: isize,
) -> impl Bundle {
    let target = gpu.images().add(Image::new_target_texture(
        size,
        size,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    (
        Camera3d::default(),
        Camera {
            order,
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        RenderTarget::Image(target.into()),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: extent,
                height: extent,
            },
            ..OrthographicProjection::default_3d()
        }),
        Transform::from_xyz(x, 0.0, 100.0).looking_at(Vec3::new(x, 0.0, 0.0), Vec3::Y),
        Msaa::Off,
        Tonemapping::None,
        bevy::core_pipeline::tonemapping::DebandDither::Disabled,
        scene,
    )
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shaders: ResMut<Assets<Shader>>,
) {
    let cube = meshes.add(Cuboid::from_length(1.0));

    // 1. Culling + indirect.
    let all: Vec<InstanceTransform> = (0..N)
        .map(|i| {
            let (gx, gy) = ((i % GRID) as f32, (i / GRID) as f32);
            let p = Vec3::new(gx - 49.5, gy - 49.5, 0.0);
            InstanceTransform::new(p, 0.8, LinearRgba::RED)
        })
        .collect();
    let all = gpu.buffer(all);
    let visible = gpu.buffer_uninit::<InstanceTransform>(N as u64);
    let args = gpu.indirect_buffer(vec![0u32; 5]);
    // Reversed spawn order (draw, cull, reset): the order comes from the graph.
    commands.spawn((
        Mesh3d(cube.clone()),
        GpuInstances::indirect(&visible, &args),
        GpuInstanceMaterial::unlit(),
        GpuLabel::new("draw_cull"),
    ));
    commands.spawn((
        Cull {
            all: all.clone(),
            visible,
            args: args.clone(),
            bounds: Vec4::new(-50.0, -50.0, 0.0, 50.0),
        },
        Dispatch::per_element(&all),
        GpuOrder::after("reset"),
        GpuLabel::new("cull"),
    ));
    commands.spawn((
        CullReset { args: args.clone() },
        Dispatch::threads(1),
        GpuLabel::new("reset"),
    ));
    commands.spawn(CpuMirror::new(&args));
    let c = camera(&mut gpu, BIG, 0.0, 100.0, Scene::Cull, 0);
    commands.spawn(c);

    // 2. Fixed count: 4 of 5.
    let q = 12.5;
    let five = gpu.buffer(vec![
        InstanceTransform::new(Vec3::new(-q, -q, 0.0), 20.0, LinearRgba::GREEN),
        InstanceTransform::new(Vec3::new(q, -q, 0.0), 20.0, LinearRgba::GREEN),
        InstanceTransform::new(Vec3::new(-q, q, 0.0), 20.0, LinearRgba::GREEN),
        InstanceTransform::new(Vec3::new(q, q, 0.0), 20.0, LinearRgba::GREEN),
        InstanceTransform::new(Vec3::ZERO, 20.0, LinearRgba::BLUE),
    ]);
    commands.spawn((
        Mesh3d(cube.clone()),
        Transform::from_xyz(1000.0, 0.0, 0.0),
        GpuInstances::count(&five, 4),
        GpuInstanceMaterial::unlit(),
    ));
    let c = camera(&mut gpu, SMALL, 1000.0, 50.0, Scene::Count, 1);
    commands.spawn(c);

    // 3. Custom shader, Vec4 instances.
    let custom = shaders.add(Shader::from_wgsl(
        CUSTOM_SHADER,
        "tests/custom_instances.wgsl",
    ));
    let points = gpu.buffer(vec![Vec4::new(0.0, 0.0, 0.0, 20.0)]);
    commands.spawn((
        Mesh3d(cube),
        Transform::from_xyz(2000.0, 0.0, 0.0),
        GpuInstances::count(&points, 1),
        GpuInstanceMaterial::with_shader(custom),
    ));
    let c = camera(&mut gpu, SMALL, 2000.0, 50.0, Scene::Custom, 2);
    commands.spawn(c);

    // 4. Alpha blending: opaque green behind (z = -5), red with alpha 0.5 in front (z = 5),
    // drawn in buffer order.
    let pair = gpu.buffer(vec![
        InstanceTransform::new(Vec3::new(0.0, 0.0, -5.0), 20.0, LinearRgba::GREEN),
        InstanceTransform::new(
            Vec3::new(0.0, 0.0, 5.0),
            20.0,
            LinearRgba::new(1.0, 0.0, 0.0, 0.5),
        ),
    ]);
    commands.spawn((
        Mesh3d(meshes.add(Rectangle::new(1.0, 1.0))),
        Transform::from_xyz(3000.0, 0.0, 0.0),
        GpuInstances::count(&pair, 2),
        GpuInstanceMaterial::unlit().with_blend(InstanceBlend::Alpha),
    ));
    let c = camera(&mut gpu, SMALL, 3000.0, 50.0, Scene::Blend, 3);
    commands.spawn(c);
}

fn srgb(img: &Image, x: u32, y: u32) -> [u8; 4] {
    img.get_color_at(x, y)
        .map(|c| c.to_srgba().to_u8_array())
        .unwrap_or([0, 0, 0, 0])
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 200 && p[1] < 50 && p[2] < 50
}

/// Checks the four images; `Err` with the first failure.
fn verify(images: &[(Scene, Image)], count: Option<u32>) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let get = |s: Scene| images.iter().find(|(k, _)| *k == s).map(|(_, i)| i);
    if let Some(img) = get(Scene::Cull) {
        let (mut left, mut right) = (0u32, 0u32);
        for y in 0..BIG {
            for x in 0..BIG {
                if is_red(srgb(img, x, y)) {
                    if x < BIG / 2 {
                        left += 1;
                    } else {
                        right += 1;
                    }
                }
            }
        }
        let half = (BIG * BIG / 2) as f32;
        let frac = left as f32 / half;
        let ok = count == Some(N / 2) && (0.45..0.85).contains(&frac) && right == 0;
        out.push((
            ok,
            format!(
                "GPU culling + GpuInstances::indirect: instance_count = {count:?} (expected {}), \
                 left half {:.1}% covered, right half {right} px",
                N / 2,
                frac * 100.0
            ),
        ));
    }
    if let Some(img) = get(Scene::Count) {
        let h = SMALL / 4;
        let quads = [(h, h), (3 * h, h), (h, 3 * h), (3 * h, 3 * h)].map(|(x, y)| srgb(img, x, y));
        let center = srgb(img, SMALL / 2, SMALL / 2);
        let green = quads.iter().all(|p| p[1] > 200 && p[0] < 50 && p[2] < 50);
        let ok = green && center[..3] == [0, 0, 0];
        out.push((
            ok,
            format!("GpuInstances::count(&buf, 4): 4 green quadrants {green}, center {center:?} (5th instance not drawn)"),
        ));
    }
    if let Some(img) = get(Scene::Blend) {
        // 0.5 red + 0.5 green (linear) → ≈ 188 in sRGB on both channels.
        let c = srgb(img, SMALL / 2, SMALL / 2);
        let corner = srgb(img, 1, 1);
        let half = |v: u8| (170..=205).contains(&v);
        let ok = half(c[0]) && half(c[1]) && c[2] < 20 && corner[..3] == [0, 0, 0];
        out.push((
            ok,
            format!("InstanceBlend::Alpha (50% red over green): center {c:?}, corner {corner:?}"),
        ));
    }
    if let Some(img) = get(Scene::Custom) {
        let c = srgb(img, SMALL / 2, SMALL / 2);
        let corner = srgb(img, 1, 1);
        let ok = c[..3] == [255, 0, 255] && corner[..3] == [0, 0, 0];
        out.push((
            ok,
            format!(
                "GpuInstanceMaterial::with_shader (Vec4 instances): center {c:?}, corner {corner:?}"
            ),
        ));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn check(
    mut commands: Commands,
    mut frame: Local<u32>,
    mut shots: ResMut<Shots>,
    cams: Query<(&RenderTarget, &Scene)>,
    mirror: Single<&CpuMirror<u32>>,
    graph: Res<PrismGraph>,
    device: Option<Res<prism_bevy_compat::render::RenderDevice>>,
    mut exit: MessageWriter<AppExit>,
) {
    *frame += 1;
    let f = *frame;
    if device.is_none() && f > 300 {
        println!("SKIP (no RenderDevice after 300 frames)");
        exit.write(AppExit::Success);
        return;
    }
    if f < 60 || shots.requested && shots.images.len() < 4 {
        if f > 2000 {
            println!("FAIL timeout waiting for screenshots");
            exit.write(AppExit::error());
        }
        return;
    }
    if !shots.requested {
        shots.requested = true;
        shots.images.clear();
        for (target, scene) in &cams {
            let RenderTarget::Image(t) = target else {
                continue;
            };
            let scene = *scene;
            commands.spawn(Screenshot::image(t.handle.clone())).observe(
                move |ev: On<ScreenshotCaptured>, mut shots: ResMut<Shots>| {
                    shots.images.push((scene, ev.image.clone()));
                },
            );
        }
        return;
    }
    // Four images ready.
    let count = mirror.latest().map(|v| v[1]);
    let results = verify(&shots.images, count);
    shots.attempts += 1;
    let all_ok = results.len() == 4 && results.iter().all(|(ok, _)| *ok);
    if !all_ok && shots.attempts < 5 {
        // Pipelines may still be compiling: try again.
        shots.requested = false;
        return;
    }
    // Graph.
    let order_ok = match (
        graph.find("cull"),
        graph.find("reset"),
        graph.find(prism_instances::COUNT_COPY_LABEL),
    ) {
        (Some(cull), Some(reset), Some(copy)) => {
            let (pc, pr, pcopy) = (graph.plan(cull), graph.plan(reset), graph.plan(copy));
            println!(
                "plan: reset {:?}#{}, cull {:?}#{}, copy {:?}#{}",
                pr.stage, pr.rank, pc.stage, pc.rank, pcopy.stage, pcopy.rank
            );
            graph.depends_on(copy, cull) && pr.rank < pc.rank && pc.rank < pcopy.rank
        }
        _ => false,
    };
    let mut failed = false;
    for (ok, msg) in results.into_iter().chain([(
        order_ok,
        "graph: reset → cull → instance_count copy (prism_instances::count)".to_string(),
    )]) {
        println!("{} {msg}", if ok { "PASS" } else { "FAIL" });
        failed |= !ok;
    }
    if !all_ok {
        println!("FAIL (after {} attempts, frame {f})", shots.attempts);
    }
    if graph.has_errors() {
        println!("FAIL graph diagnostics: {:?}", graph.diagnostics());
        failed = true;
    }
    exit.write(if failed || !all_ok {
        AppExit::error()
    } else {
        AppExit::Success
    });
}
