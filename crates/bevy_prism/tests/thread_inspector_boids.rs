//! Inspetor de thread no boids (prism-sjr.11, `docs/phase-4-design.md` §4.4) e `debug::watch_*`
//! num kernel (prism-sjr.9). O kernel e o shader são os do exemplo `boids`
//! (`assets/shaders/boids.wesl`), com 1024 boids. Exige a feature `debug`:
//!
//!   cargo test -p bevy_prism --features debug --test thread_inspector_boids
//!
//! Escolhida a thread 10 do passo `Simulate`:
//! - `boids[10]` antes e depois (bindings lidos pelo inspetor) = o mesmo elemento de um readback
//!   completo do buffer, nos mesmos frames;
//! - os dois `watch` (vizinhos nas 3×3 células e o vetor para o centro) = o cálculo da mesma
//!   thread na CPU a partir do estado do frame anterior (≤ 1e-5).

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy_prism::debug::{DebugReports, DebugSelection, DebugWatch, ThreadBinding, WatchValue};
use bevy_prism::prelude::*;
use prism_test::{GpuTestContext, prism_test};

const N: u32 = 1024;

#[gpu_type(module = "boids::types", auto_pad)]
#[derive(Clone, Copy, Debug)]
struct Boid {
    pos: Vec2,
    vel: Vec2,
}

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

/// Vizinhos de `b` nas 3×3 células da grade 64×64 (células de 16), como o `Simulate`.
fn neighbors(all: &[Boid], b: &Boid) -> f32 {
    let cell = |p: Vec2| ((p / 16.0).as_ivec2()).clamp(IVec2::ZERO, IVec2::splat(63));
    let c = cell(b.pos);
    all.iter()
        .filter(|o| {
            let d = cell(o.pos) - c;
            d.x.abs() <= 1 && d.y.abs() <= 1
        })
        .count() as f32
}

fn boid(bytes: Option<&Vec<u8>>) -> Boid {
    ThreadBinding::read::<Boid>(bytes).expect("elemento do tamanho de um Boid")
}

#[prism_test]
fn thread_inspector_boids(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<Boids>();
    let image = gpu.assets(|g| g.storage_texture_2d((1024, 1024), TextureFormat::Rgba8Unorm));
    let boids = gpu.buffer_uninit::<Boid>(N as u64);
    let inside = gpu.assets(|g| g.counter());
    let grid = gpu.buffer_uninit::<i32>(64 * 64 * 5);
    let k = Boids {
        boids: boids.clone(),
        grid,
        image: image.clone(),
        inside,
        dt: 1.0 / 60.0,
        pass: Pass::Seed,
    };
    gpu.spawn((k.clone(), Dispatch::per_element(&boids), RunOnce));
    gpu.spawn((
        Boids {
            pass: Pass::Clear,
            ..k.clone()
        },
        Dispatch::per_pixel(&image),
    ));
    gpu.spawn((
        Boids {
            pass: Pass::Bin,
            ..k.clone()
        },
        Dispatch::per_element(&boids),
    ));
    let sim = gpu.spawn((
        Boids {
            pass: Pass::Simulate,
            ..k
        },
        Dispatch::per_element(&boids),
        DebugWatch::labels(["neighbors", "to_center"]).log(),
    ));
    // Readback completo e independente do buffer, por frame.
    let full = gpu.spawn(CpuMirror::new(&boids));
    gpu.update_n(10);
    let gid = UVec3::new(10, 0, 0);
    gpu.world_mut()
        .insert_resource(DebugSelection::Thread { job: sim, gid });

    let mut history: BTreeMap<u32, Vec<Boid>> = BTreeMap::new();
    let mut report = None;
    let mut binding = None;
    for _ in 0..240 {
        gpu.update();
        let world = gpu.world();
        let m = world.entity(full).get::<CpuMirror<Boid>>().unwrap();
        if let Some(v) = m.latest() {
            history.entry(m.frame()).or_insert_with(|| v.to_vec());
        }
        let reports = world.resource::<DebugReports>();
        // Watch de um frame cujo estado anterior está no histórico.
        if report.is_none()
            && let Some(t) = &reports.thread
            && t.watch.len() == 2
            && history.contains_key(&(t.frame - 1))
        {
            report = Some(t.clone());
        }
        // Bindings (antes e depois) de frames que o readback completo também tem.
        if binding.is_none()
            && let Some(b) = reports.thread_bindings.iter().find(|b| b.name == "boids")
            && b.before.is_some()
            && history.contains_key(&b.frame)
            && history.contains_key(&(b.frame - 1))
        {
            binding = Some(b.clone());
        }
        if report.is_some() && binding.is_some() {
            break;
        }
    }
    let t = report.expect("relatório da thread com os dois watch");
    let b = binding.unwrap_or_else(|| {
        let r = gpu.world().resource::<DebugReports>();
        panic!(
            "bindings da thread: {:?} (histórico {:?})",
            r.thread_bindings
                .iter()
                .map(|b| (&b.name, b.frame, b.before.is_some()))
                .collect::<Vec<_>>(),
            history.keys().collect::<Vec<_>>()
        )
    });
    assert_eq!(t.job, sim);
    assert_eq!(t.gid, gid);
    assert_eq!(t.hits, 1, "uma invocação é a thread escolhida");
    assert_eq!(b.index, 10);
    assert_eq!(b.element_type, "Boid");
    // Struct-aware (prism-sjr.29): os campos do `Boid` com os offsets da declaração WGSL.
    assert_eq!(
        b.fields,
        [
            ("pos".to_string(), 0, "vec2<f32>".to_string()),
            ("vel".to_string(), 8, "vec2<f32>".to_string())
        ]
    );
    let field = |bytes: Option<&Vec<u8>>, off: usize| -> Vec2 {
        let b = bytes.expect("bytes");
        let f = |i: usize| f32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        Vec2::new(f(off), f(off + 4))
    };
    let names: Vec<&str> = t.bindings.iter().map(|b| b.name.as_str()).collect();
    println!("bindings lidos: {names:?}");
    let (before, after) = (boid(b.before.as_ref()), boid(b.after.as_ref()));
    let (bprev, bcur) = (&history[&(b.frame - 1)], &history[&b.frame]);
    println!(
        "frame {}: boids[10] antes {before:?} / depois {after:?}",
        b.frame
    );
    assert_eq!(
        (before.pos, before.vel),
        (bprev[10].pos, bprev[10].vel),
        "antes = readback completo do frame anterior"
    );
    assert_eq!(
        (after.pos, after.vel),
        (bcur[10].pos, bcur[10].vel),
        "depois = readback completo do frame"
    );
    assert_ne!(before.pos, after.pos, "o Simulate move o boid");
    // Lido pelo offset de cada campo = o elemento inteiro.
    let vel_off = b.fields[1].1 as usize;
    assert_eq!(field(b.after.as_ref(), 0), after.pos);
    assert_eq!(field(b.after.as_ref(), vel_off), after.vel);
    let prev = &history[&(t.frame - 1)];
    println!("frame {}: watch {:?}", t.frame, t.watch);
    // Os watch batem com a mesma thread calculada na CPU.
    let n = neighbors(prev, &prev[10]);
    let to_center = Vec2::splat(512.0) - prev[10].pos;
    match t.watch[0] {
        (0, WatchValue::F32(v)) => assert!((v - n).abs() <= 1e-5, "vizinhos {v} vs CPU {n}"),
        other => panic!("slot 0: {other:?}"),
    }
    match t.watch[1] {
        (1, WatchValue::Vec2(v)) => assert!(
            (v - to_center).abs().max_element() <= 1e-5,
            "to_center {v} vs CPU {to_center}"
        ),
        other => panic!("slot 1: {other:?}"),
    }
    println!("CPU: vizinhos {n}, to_center {to_center}");
}
