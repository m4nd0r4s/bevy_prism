//! 100 mil boids simulados na GPU e desenhados numa `GpuTexture` exibida num `Sprite`, sem código
//! de render próprio. Um único `#[derive(Kernel)]` com `#[variant] pass` gera quatro pipelines
//! (semear, limpar, distribuir na grade, simular+desenhar); a contagem de boids na metade
//! esquerda volta para a CPU com `CpuMirror` e aparece no título da janela.
//!
//!   cargo run -p bevy_prism --example boids
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example boids   # sai e imprime PASS
//!
//! Com `--features debug`, o inspetor de thread acompanha a thread 10 do passo `Simulate`: o
//! `boids.wesl` marca a thread com `debug::select_thread` e grava os vizinhos e o vetor para o
//! centro (`debug::watch_*`), que saem no log (`DebugWatch::log`); o PASS exige o relatório.
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;

const N: u32 = 100_000;

#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy)]
struct Boid {
    pos: Vec2,
    vel: Vec2,
}

/// Qual passo o kernel executa (vira `@if(PASS_SEED)` etc. no shader).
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
    #[uniform]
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
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let image = gpu.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm);
    let boids = gpu.buffer_uninit::<Boid>(N as u64);
    let inside = gpu.counter();
    let k = Boids {
        boids: boids.clone(),
        grid: gpu.buffer_uninit(64 * 64 * 5), // 64² células × (n, vx, vy, px, py) em ponto fixo
        image: image.clone(),
        inside: inside.clone(),
        dt: 0.0,
        pass: Pass::Seed,
    };
    // Mesmo estágio (FrameStart): rodam na ordem de spawn.
    commands.spawn((k.clone(), Dispatch::per_element(&boids), RunOnce));
    commands.spawn((Boids { pass: Pass::Clear, ..k.clone() }, Dispatch::per_pixel(&image)));
    commands.spawn((Boids { pass: Pass::Bin, ..k.clone() }, Dispatch::per_element(&boids)));
    let sim = commands
        .spawn((
            Boids { pass: Pass::Simulate, ..k },
            Dispatch::per_element(&boids),
            // Nomes dos `debug::watch_*` do boids.wesl (só valem com a feature `debug`).
            DebugWatch::labels(["vizinhos", "para_o_centro"]).log(),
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

/// Mostra a contagem lida da GPU e verifica que é plausível e que os boids se mexem.
fn report(
    mirror: Single<&CpuMirror<u32>>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    mut first: Local<Option<u32>>,
    debug: Res<DebugReports>,
) {
    let Some(&[inside]) = mirror.latest().filter(|v| v[0] > 0) else { return };
    window.title = format!("Prism boids: {N} boids, {inside} na metade esquerda");
    let first = *first.get_or_insert(inside);
    let ok = (N / 5..N * 4 / 5).contains(&inside) && inside != first;
    let mut msg = format!("{inside} de {N} boids na metade esquerda (1ª leitura: {first})");
    // Com a feature `debug`: a thread 10 chegou com os dois `watch` e o boids[10] lido.
    let thread = debug.thread.as_ref().filter(|t| t.watch.len() == 2 && !t.bindings.is_empty());
    if bevy_prism::debug::ENABLED {
        match thread {
            Some(t) => {
                msg +=
                    &format!("; thread 10: {} watch, {} bindings", t.watch.len(), t.bindings.len())
            }
            None => msg += "; thread 10: sem relatório ainda",
        }
    }
    check.set(ok && (!bevy_prism::debug::ENABLED || thread.is_some()), msg);
}
