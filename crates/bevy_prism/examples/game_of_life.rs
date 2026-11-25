//! Jogo da vida 1024² na GPU: duas `GpuTexture`s em ping-pong (dois jobs por frame, A→B e B→A)
//! exibidas num `Sprite`. Um terceiro job `RunOnce` semeia o tabuleiro (`#[variant] seed`).
//!
//!   cargo run -p bevy_prism --example game_of_life
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example game_of_life   # sai e imprime PASS
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;

/// Uma geração: lê `src`, escreve `dst` e acumula (células vivas, células que mudaram) em `stats`.
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/game_of_life.wesl")]
struct Life {
    #[texture]
    src: GpuTexture,
    #[storage_texture(write, format = "rgba8unorm")]
    dst: GpuTexture,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[variant]
    seed: bool,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Life>()
        .add_systems(Startup, setup)
        .add_systems(Update, verify)
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let [a, b] = [0; 2].map(|_| gpu.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm));
    let stats = gpu.buffer(vec![0u32; 2]);
    let life = |src: &GpuTexture, dst: &GpuTexture, seed| {
        let k = Life { src: src.clone(), dst: dst.clone(), stats: stats.clone(), seed };
        (k, Dispatch::per_pixel(dst))
    };
    commands.spawn((life(&b, &a, true), RunOnce));
    commands.spawn(life(&a, &b, false));
    commands.spawn(life(&b, &a, false));
    commands.spawn(CpuMirror::new(&stats));
    commands.spawn(Camera2d);
    commands.spawn(Sprite { custom_size: Some(Vec2::splat(720.0)), ..Sprite::from_image(a.0) });
}

/// Os contadores são cumulativos: a cada leitura nova há células vivas e células que mudaram.
fn verify(
    mirror: Single<Ref<CpuMirror<u32>>>,
    mut check: ResMut<ExampleCheck>,
    mut prev: Local<[u32; 2]>,
) {
    let Some(&[alive, changed]) = mirror.latest().filter(|_| mirror.is_changed()) else { return };
    let [a0, c0] = std::mem::replace(&mut *prev, [alive, changed]);
    let ok = a0 > 0 && alive != a0 && changed != c0;
    check.set(ok, format!("Σvivas {a0}→{alive}, Σmudanças {c0}→{changed}"));
}
