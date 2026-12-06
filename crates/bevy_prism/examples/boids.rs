//! 100k boids simulated on the GPU and drawn into a `GpuTexture` shown in a `Sprite`, with no
//! custom render code. A single `#[derive(Kernel)]` with `#[variant] pass` generates four pipelines
//! (seed, clear, bin into the grid, simulate+draw); the count of boids in the left half comes
//! back to the CPU via `CpuMirror` and shows up in the window title.
//!
//! Look (prism-cdw.16): each boid is a 2 x 2 splat colored by its heading on an indigo vignette, instead of a single
//! pixel on flat dark: a flow field to the eye and a video encoder (single-pixel noise does not compress).
//!
//!   cargo run -p bevy_prism --example boids
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example boids   # exits and prints PASS
//!
//! With `--features debug`, the thread inspector follows thread 10 of the `Simulate` pass:
//! `boids.wesl` marks the thread with `debug::select_thread` and records the neighbors and the
//! vector to the center (`debug::watch_*`), which go to the log (`DebugWatch::log`); PASS requires
//! the report.
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin, RecordPreset};
use bevy_prism::prelude::*;

const N: u32 = 100_000;

#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy)]
struct Boid {
    pos: Vec2,
    vel: Vec2,
}

/// Which pass the kernel runs (becomes `@if(PASS_SEED)` etc. in the shader).
#[derive(GpuType, Clone, Copy, PartialEq, Eq)]
#[gpu(module = "boids::types")]
#[repr(u32)]
enum Pass {
    Seed,
    Clear,
    Bin,
    Simulate,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/boids.wesl")]
struct Boids {
    #[storage(read_write)]
    boids: GpuBuffer<Boid>,
    #[storage(read_write, atomic)]
    grid: GpuBuffer<i32>,
    #[storage_texture(write, format = "rgba8unorm")]
    image: GpuTexture,
    #[storage(read_write, atomic)]
    inside: GpuBuffer<u32>,
    #[param]
    dt: f32,
    #[variant]
    pass: Pass,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Boids>()
        .add_systems(Startup, setup)
        .add_systems(Update, (tick, report))
        .insert_resource(record_preset())
        .insert_resource(ClearColor(Color::srgb(0.01, 0.012, 0.03)))
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let image = gpu.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm);
    let boids = gpu.buffer_uninit::<Boid>(N as u64);
    let inside = gpu.counter();
    let k = Boids {
        boids: boids.clone(),
        grid: gpu.buffer_uninit(64 * 64 * 5), // 64² cells × (n, vx, vy, px, py) in fixed point
        image: image.clone(),
        inside: inside.clone(),
        dt: 0.0,
        pass: Pass::Seed,
    };
    // Same stage (FrameStart): they run in spawn order.
    commands.spawn((k.clone(), Dispatch::per_element(&boids), RunOnce));
    commands.spawn((Boids { pass: Pass::Clear, ..k.clone() }, Dispatch::per_pixel(&image)));
    commands.spawn((Boids { pass: Pass::Bin, ..k.clone() }, Dispatch::per_element(&boids)));
    let sim = commands
        .spawn((
            Boids { pass: Pass::Simulate, ..k },
            Dispatch::per_element(&boids),
            // Names of boids.wesl's `debug::watch_*` (only apply with the `debug` feature).
            DebugWatch::labels(["neighbors", "to_center"]).log(),
        ))
        .id();
    if bevy_prism::debug::ENABLED {
        commands.insert_resource(DebugSelection::Thread { job: sim, gid: UVec3::new(10, 0, 0) });
    }
    commands.spawn(CpuMirror::new(&inside));
    commands.spawn(Camera2d);
    commands.spawn(Sprite { custom_size: Some(Vec2::splat(720.0)), ..Sprite::from_image(image.0) });
}

fn tick(time: Res<Time>, mut kernels: Query<&mut Boids>) {
    kernels.iter_mut().for_each(|mut k| k.dt = time.delta_secs().min(1.0 / 30.0));
}

/// Shows the count read from the GPU and checks that it is plausible and that the boids move.
fn report(
    mirror: Single<&CpuMirror<u32>>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    mut first: Local<Option<u32>>,
    debug: Res<DebugReports>,
) {
    let Some(&[inside]) = mirror.latest().filter(|v| v[0] > 0) else { return };
    window.title = format!("Prism boids: {N} boids, {inside} in the left half");
    let first = *first.get_or_insert(inside);
    let ok = (N / 5..N * 4 / 5).contains(&inside) && inside != first;
    let mut msg = format!("{inside} of {N} boids in the left half (1st read: {first})");
    // With the `debug` feature: thread 10 arrived with both `watch` values and boids[10] read.
    let thread = debug.thread.as_ref().filter(|t| t.watch.len() == 2 && !t.bindings.is_empty());
    if bevy_prism::debug::ENABLED {
        match thread {
            Some(t) => {
                msg +=
                    &format!("; thread 10: {} watch, {} bindings", t.watch.len(), t.bindings.len())
            }
            None => msg += "; thread 10: no report yet",
        }
    }
    check.set(ok && (!bevy_prism::debug::ENABLED || thread.is_some()), msg);
}

/// What `PRISM_RECORD` (`scripts/record.sh`) records of this example: the loop, the warm-up and the
/// camera path. It does nothing outside recording.
fn record_preset() -> RecordPreset {
    RecordPreset::new(6.0).warmup(2.0).xfade(1.5).size(720, 720).pan_2d(
        Vec2::ZERO,
        1.0,
        Vec2::new(8.0, 5.0),
    )
}
