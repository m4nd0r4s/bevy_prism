//! Benchmark do `prism_std` (leva 3 da Fase 2): tempo de GPU de cada algoritmo, medido pelos
//! timestamps do Prism (`PrismTimings`, soma dos passes `prism_std::<algoritmo>/*`), para 1M e
//! 16M elementos (imagens de 1024² e 4096² pixels). Sem janela; imprime uma tabela Markdown.
//!
//!   cargo run --release -p bevy_prism --example std_bench
//!   PRISM_BENCH_SIZES=1 cargo run -p bevy_prism --example std_bench   # só 1M
//!
//! Resultados em `docs/perf/prism_std.md`. Cada caso grava o algoritmo em todos os frames,
//! descarta 10 frames de aquecimento e reporta a mediana e o mínimo de 30 amostras.

use std::time::Duration;

use bevy::app::{AppExit, ScheduleRunnerPlugin};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use bevy_prism::prelude::*;
use bevy_prism::std_algos::prelude::*;

const WARMUP: u32 = 10;
const SAMPLES: usize = 30;

#[derive(Clone, Copy, Debug)]
enum Algo {
    ExclusiveSum,
    SumU32,
    SumF32,
    MinMaxF32,
    SortKeys,
    SortPairs,
    Compact,
    Histogram,
    Blur,
    Mips,
    JumpFlood,
}

impl Algo {
    const ALL: [Algo; 11] = [
        Algo::ExclusiveSum,
        Algo::SumU32,
        Algo::SumF32,
        Algo::MinMaxF32,
        Algo::SortKeys,
        Algo::SortPairs,
        Algo::Compact,
        Algo::Histogram,
        Algo::Blur,
        Algo::Mips,
        Algo::JumpFlood,
    ];

    fn name(self) -> &'static str {
        match self {
            Algo::ExclusiveSum => "scan::ExclusiveSum (u32)",
            Algo::SumU32 => "reduce::Sum (u32)",
            Algo::SumF32 => "reduce::Sum (f32)",
            Algo::MinMaxF32 => "reduce::MinMax (f32)",
            Algo::SortKeys => "sort::RadixSort (chaves u32)",
            Algo::SortPairs => "sort::RadixSort (chave + valor)",
            Algo::Compact => "compact::Compact (u32, 50%)",
            Algo::Histogram => "histogram::Histogram (256 bins)",
            Algo::Blur => "image::GaussianBlur (rgba16f, σ = 4)",
            Algo::Mips => "image::GenerateMips (rgba16f)",
            Algo::JumpFlood => "image::JumpFlood",
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Algo::ExclusiveSum => "prism_std::scan/",
            Algo::SumU32 | Algo::SumF32 => "prism_std::reduce_sum/",
            Algo::MinMaxF32 => "prism_std::reduce_minmax/",
            Algo::SortKeys | Algo::SortPairs => "prism_std::sort/",
            Algo::Compact => "prism_std::compact/",
            Algo::Histogram => "prism_std::histogram/",
            Algo::Blur => "prism_std::blur/",
            Algo::Mips => "prism_std::mips/",
            Algo::JumpFlood => "prism_std::jfa/",
        }
    }

    fn is_image(self) -> bool {
        matches!(self, Algo::Blur | Algo::Mips | Algo::JumpFlood)
    }
}

/// Recursos de um caso.
enum Data {
    U32(GpuBuffer<u32>, GpuBuffer<u32>),
    F32(GpuBuffer<f32>, GpuBuffer<f32>, GpuBuffer<Vec2>),
    Sort(GpuBuffer<u32>, GpuBuffer<u32>, SortScratch),
    Compact(GpuBuffer<u32>, GpuBuffer<u32>, GpuBuffer<u32>, GpuBuffer<u32>),
    Blur(DoubleTexture),
    Mips(MipChain),
    Jfa(GpuTexture, GpuTexture, JfaScratch),
}

#[derive(Resource)]
struct Bench {
    cases: Vec<(Algo, u32)>,
    idx: usize,
    data: Option<Data>,
    frames: u32,
    last_resolved: u64,
    samples: Vec<f64>,
    rows: Vec<String>,
}

fn main() {
    let sizes: Vec<u32> = match std::env::var("PRISM_BENCH_SIZES").as_deref() {
        Ok("1") => vec![1 << 20],
        _ => vec![1 << 20, 1 << 24],
    };
    let cases = sizes.iter().flat_map(|&n| Algo::ALL.iter().map(move |&a| (a, n))).collect();
    let window =
        WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() };
    App::new()
        .add_plugins((
            DefaultPlugins.set(window).disable::<WinitPlugin>(),
            ScheduleRunnerPlugin::run_loop(Duration::ZERO),
            PrismPlugins,
        ))
        .insert_resource(PrismTimingSettings { enabled: true, diagnostics: false })
        .insert_resource(Bench {
            cases,
            idx: 0,
            data: None,
            frames: 0,
            last_resolved: 0,
            samples: Vec::new(),
            rows: Vec::new(),
        })
        .add_systems(Update, (record, collect).chain())
        .run();
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

fn create(algo: Algo, n: u32, gpu: &mut GpuAssets) -> Data {
    let mut rng = Rng(0x1234_5678);
    let side = (n as f32).sqrt() as u32;
    let size = UVec2::splat(side);
    match algo {
        Algo::ExclusiveSum | Algo::SumU32 | Algo::Histogram => {
            let data: Vec<u32> = (0..n).map(|_| rng.next() % 256).collect();
            let out_len = if matches!(algo, Algo::ExclusiveSum) { n } else { 256 };
            Data::U32(gpu.buffer(data), gpu.buffer_uninit::<u32>(out_len as u64))
        }
        Algo::SumF32 | Algo::MinMaxF32 => {
            let data: Vec<f32> = (0..n).map(|_| rng.next() as f32 / 65536.0).collect();
            Data::F32(gpu.buffer(data), gpu.buffer(vec![0.0]), gpu.buffer(vec![Vec2::ZERO]))
        }
        Algo::SortKeys | Algo::SortPairs => {
            let keys: Vec<u32> = (0..n).map(|_| rng.next()).collect();
            let vals: Vec<u32> = (0..n).collect();
            let pairs = matches!(algo, Algo::SortPairs);
            let scratch = SortScratch::new(gpu, n as u64, pairs);
            Data::Sort(gpu.buffer(keys), gpu.buffer(vals), scratch)
        }
        Algo::Compact => {
            let flags: Vec<u32> = (0..n).map(|_| rng.next() % 2).collect();
            Data::Compact(
                gpu.buffer((0..n).collect()),
                gpu.buffer(flags),
                gpu.buffer_uninit::<u32>(n as u64),
                gpu.buffer(vec![0u32]),
            )
        }
        Algo::Blur => Data::Blur(gpu.double_texture_2d(size, TextureFormat::Rgba16Float)),
        Algo::Mips => {
            let base = gpu.storage_texture_2d(size, TextureFormat::Rgba16Float);
            Data::Mips(MipChain::new(gpu, &base, size, StdImageFormat::Rgba16Float, 0))
        }
        Algo::JumpFlood => {
            // Sementes zeradas: o custo do JFA não depende do conteúdo.
            let seeds = gpu.storage_texture_2d(size, TextureFormat::Rgba16Float);
            let out = gpu.storage_texture_2d(size, TextureFormat::R32Float);
            Data::Jfa(seeds, out, JfaScratch::new(gpu, size))
        }
    }
}

fn record(mut bench: ResMut<Bench>, mut gpu: GpuCommands, mut assets: GpuAssets) {
    let Some(&(algo, n)) = bench.cases.get(bench.idx) else {
        return;
    };
    if bench.data.is_none() {
        bench.data = Some(create(algo, n, &mut assets));
        return;
    }
    bench.frames += 1;
    match bench.data.as_ref().unwrap() {
        Data::U32(a, b) => match algo {
            Algo::ExclusiveSum => {
                gpu.run(ExclusiveSum::new(a, b));
            }
            Algo::SumU32 => {
                gpu.run(Sum::new(a, b));
            }
            _ => {
                gpu.run(Histogram::new(a, b));
            }
        },
        Data::F32(a, b, p) => match algo {
            Algo::SumF32 => {
                gpu.run(Sum::new(a, b));
            }
            _ => {
                gpu.run(MinMax::new(a, p));
            }
        },
        Data::Sort(k, v, s) => {
            let sort = RadixSort::new(k, s);
            if s.has_values() {
                gpu.run(sort.values(v));
            } else {
                gpu.run(sort);
            }
        }
        Data::Compact(src, flags, dst, count) => {
            gpu.run(Compact::new(src, flags, dst, count));
        }
        Data::Blur(t) => {
            gpu.run(GaussianBlur::new(t, 4.0));
        }
        Data::Mips(m) => {
            gpu.run(GenerateMips::new(m));
        }
        Data::Jfa(s, o, sc) => {
            gpu.run(JumpFlood::new(s, o, sc));
        }
    }
}

fn collect(mut bench: ResMut<Bench>, timings: Res<PrismTimings>, mut exit: MessageWriter<AppExit>) {
    if timings.supported == Some(false) {
        eprintln!("SKIP: o device não tem TIMESTAMP_QUERY");
        exit.write(AppExit::Success);
        return;
    }
    let Some(&(algo, n)) = bench.cases.get(bench.idx) else {
        return;
    };
    if timings.frames == bench.last_resolved {
        return;
    }
    bench.last_resolved = timings.frames;
    let ms: f64 =
        timings.nodes.iter().filter(|t| t.name.starts_with(algo.prefix())).map(|t| t.gpu_ms).sum();
    if bench.frames > WARMUP && ms > 0.0 {
        bench.samples.push(ms);
    }
    if bench.samples.len() < SAMPLES {
        return;
    }
    let mut s = std::mem::take(&mut bench.samples);
    s.sort_by(f64::total_cmp);
    let (median, min) = (s[s.len() / 2], s[0]);
    let size = if algo.is_image() {
        let side = (n as f32).sqrt() as u32;
        format!("{side}×{side}")
    } else {
        format!("{}M", n >> 20)
    };
    let rate = n as f64 / (median * 1e-3) / 1e9;
    let row = format!("| {} | {size} | {median:.3} | {min:.3} | {rate:.2} |", algo.name());
    println!("{row}");
    bench.rows.push(row);
    bench.data = None;
    bench.frames = 0;
    bench.idx += 1;
    if bench.idx == bench.cases.len() {
        println!(
            "\n| Algoritmo | Tamanho | GPU mediana (ms) | GPU mín. (ms) | Gelem/s |\n|---|---|---|---|---|"
        );
        for r in &bench.rows {
            println!("{r}");
        }
        println!("subgroups: {}", bevy_prism::std_algos::subgroups_enabled());
        exit.write(AppExit::Success);
    }
}
