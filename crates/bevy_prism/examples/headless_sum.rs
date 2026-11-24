//! GPGPU sem janela (bead E2_HDL): soma 100 milhões de `u32` na GPU e compara com a CPU.
//!
//!   cargo run --release -p bevy_prism --example headless_sum [-- --len N]
//!
//! `MinimalPlugins` + `PrismHeadlessPlugin`; os dados vão em 4 buffers de 25M (100 MB cada,
//! abaixo do limite de binding de storage), somados por 4 jobs `RunOnce` num contador atômico de
//! 64 bits. Imprime o resultado e `PASS` se for igual à soma na CPU.
use std::time::Instant;

use bevy::prelude::*;
use bevy_prism::prelude::*;

const CHUNKS: u64 = 4;
const PER_WORKGROUP: u64 = 256 * 16;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/headless_sum.wesl")]
struct SumChunk {
    #[storage(read)]
    input: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    total: GpuBuffer<u32>,
}

#[derive(Resource)]
struct Expected {
    sum: u64,
    len: u64,
    started: Instant,
}

fn main() -> AppExit {
    let args: Vec<String> = std::env::args().collect();
    let len = args
        .windows(2)
        .find(|w| w[0] == "--len")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(100_000_000u64);
    App::new()
        .add_plugins((MinimalPlugins, PrismHeadlessPlugin))
        .insert_resource(bevy_prism::shader::PrismShaderSettings { mirror_dir: None })
        .insert_resource(Expected { sum: 0, len, started: Instant::now() })
        .add_kernel::<SumChunk>()
        .add_systems(Startup, setup)
        .add_systems(Update, read_when_done)
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets, mut expected: ResMut<Expected>) {
    let t = Instant::now();
    let total = gpu.buffer(vec![0u32; 2]);
    let chunk = expected.len.div_ceil(CHUNKS);
    let mut state = 0x2545_F491u32;
    let mut sum = 0u64;
    for c in 0..CHUNKS {
        let n = chunk.min(expected.len - c * chunk);
        let data: Vec<u32> = (0..n)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let v = state >> 24;
                sum += u64::from(v);
                v
            })
            .collect();
        // Sem cópia na CPU: o Bevy libera o `Vec` depois do upload.
        let input = gpu
            .buffer_desc(GpuBufferDesc { keep_cpu_copy: false, ..GpuBufferDesc::from_data(data) });
        let groups = n.div_ceil(PER_WORKGROUP) as u32;
        commands.spawn((
            SumChunk { input, total: total.clone() },
            Dispatch::workgroups(UVec3::new(groups, 1, 1)),
            RunOnce,
            PipelinePolicy::BlockOnFirstUse,
        ));
    }
    expected.sum = sum;
    println!(
        "{} números gerados na CPU em {:.2?} (soma esperada {sum})",
        expected.len,
        t.elapsed()
    );
    commands.insert_resource(Total(total));
}

#[derive(Resource)]
struct Total(GpuBuffer<u32>);

/// Quando os 4 jobs rodaram (`RunOnce` → `Paused`), lê o total uma vez.
fn read_when_done(
    jobs: Query<Has<Paused>, With<SumChunk>>,
    total: Option<Res<Total>>,
    mut commands: Commands,
    mut requested: Local<bool>,
) {
    let Some(total) = total else { return };
    if *requested || jobs.iter().len() != CHUNKS as usize || !jobs.iter().all(|p| p) {
        return;
    }
    *requested = true;
    commands.readback(&total.0).once().observe(
        |ev: On<GpuRead<u32>>, expected: Res<Expected>, mut exit: MessageWriter<AppExit>| {
            let d = ev.data();
            let gpu = u64::from(d[0]) | (u64::from(d[1]) << 32);
            println!("soma na GPU: {gpu} ({:.2?} desde o início)", expected.started.elapsed());
            if gpu == expected.sum {
                println!("PASS: GPU == CPU ({} números)", expected.len);
                exit.write(AppExit::Success);
            } else {
                println!("FAIL: GPU {gpu} != CPU {}", expected.sum);
                exit.write(AppExit::error());
            }
        },
    );
}
