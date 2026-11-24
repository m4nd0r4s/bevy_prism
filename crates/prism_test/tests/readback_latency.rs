//! Bug prism-qzi.25: o `frame_age` do readback tem de ser a idade **real** dos dados.
//!
//! Um kernel grava, todo frame, o `FrameCount` do main world (uniform atualizado no `Update`)
//! num buffer de 256k `u32`. Um `CpuMirror` e um `commands.readback(..).every_frame()` leem-no de
//! volta; em cada chegada, a idade real é `FrameCount atual − valor gravado pela GPU`, que tem de
//! ser igual ao `frame_age` reportado. Roda com e sem pipelined rendering. O caminho do Bevy
//! (`ReadbackBackend::Bevy`, só estimativa) é medido e impresso para comparação, sem assert.

use std::collections::BTreeMap;

use bevy::diagnostic::FrameCount;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::{CpuMirror, GpuBuffer, GpuRead, GpuReadbackCommandsExt, ReadbackBackend};
use prism_test::{GpuTestConfig, GpuTestContext};

const LEN: u64 = 256 * 1024;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/stamp.wesl")]
struct Stamp {
    #[storage(write)]
    out: GpuBuffer<u32>,
    #[uniform]
    tick: u32,
}

/// `(frame_age reportado, idade real)` → ocorrências, por origem.
#[derive(Resource, Default)]
struct Ages {
    mirror: BTreeMap<(u32, u32), u32>,
    read: BTreeMap<(u32, u32), u32>,
    incoherent: u32,
}

fn tick(frame: Res<FrameCount>, mut q: Query<&mut Stamp>) {
    for mut k in &mut q {
        k.tick = frame.0;
    }
}

fn check_mirror(frame: Res<FrameCount>, q: Query<Ref<CpuMirror<u32>>>, mut ages: ResMut<Ages>) {
    for m in &q {
        let Some(v) = m.latest().filter(|_| m.is_changed()) else {
            continue;
        };
        // Quadros ainda não escritos (tick 0) não contam.
        if v[0] == 0 {
            continue;
        }
        if v.iter().step_by(4097).any(|&x| x != v[0]) || m.frame() != v[0] && m.frame() != 0 {
            ages.incoherent += 1;
        }
        *ages
            .mirror
            .entry((m.frame_age(), frame.0 - v[0]))
            .or_default() += 1;
    }
}

fn on_read(ev: On<GpuRead<u32>>, frame: Res<FrameCount>, mut ages: ResMut<Ages>) {
    let v = ev.event().data();
    if v[0] == 0 {
        return;
    }
    *ages
        .read
        .entry((ev.event().frame_age, frame.0 - v[0]))
        .or_default() += 1;
}

fn measure(pipelined: bool, backend: ReadbackBackend) -> Option<Ages> {
    let mut gpu = GpuTestContext::with_config(GpuTestConfig {
        pipelined,
        ..default()
    })?;
    gpu.app()
        .insert_resource(backend)
        .init_resource::<Ages>()
        .add_systems(Update, (tick, check_mirror));
    gpu.add_kernel::<Stamp>();
    let out = gpu.buffer_uninit::<u32>(LEN);
    gpu.spawn((
        Stamp {
            out: out.clone(),
            tick: 0,
        },
        Dispatch::per_element(&out),
    ));
    gpu.spawn(CpuMirror::new(&out));
    {
        let world = gpu.world_mut();
        world
            .commands()
            .readback(&out)
            .every_frame()
            .observe(on_read);
        world.flush();
    }
    gpu.update_n(300);
    let ages = std::mem::take(&mut *gpu.world_mut().resource_mut::<Ages>());
    Some(ages)
}

fn report(label: &str, ages: &Ages) -> (u32, u32) {
    let fmt = |m: &BTreeMap<(u32, u32), u32>| {
        m.iter()
            .map(|((rep, real), n)| format!("reportado {rep}/real {real}: {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "[{label}] CpuMirror [{}] | GpuRead [{}]",
        fmt(&ages.mirror),
        fmt(&ages.read)
    );
    let total: u32 = ages.mirror.values().chain(ages.read.values()).sum();
    let wrong: u32 = ages
        .mirror
        .iter()
        .chain(ages.read.iter())
        .filter(|((rep, real), _)| rep != real)
        .map(|(_, n)| n)
        .sum();
    (total, wrong)
}

fn prism_path_is_truthful(pipelined: bool) {
    let label = if pipelined {
        "prism, pipelined"
    } else {
        "prism, sem pipelined"
    };
    let Some(ages) = measure(pipelined, ReadbackBackend::Prism) else {
        println!("SKIP {label}: sem adapter de GPU");
        return;
    };
    let (total, wrong) = report(label, &ages);
    assert!(total > 400, "[{label}] poucas chegadas: {total}");
    assert_eq!(wrong, 0, "[{label}] frame_age diferente da idade real");
    assert_eq!(ages.incoherent, 0, "[{label}] dados incoerentes");
    println!("PASS {label}: {total} chegadas, frame_age == idade real em todas");
}

#[test]
fn frame_age_matches_gpu_stamp_without_pipelining() {
    prism_path_is_truthful(false);
}

#[test]
fn frame_age_matches_gpu_stamp_with_pipelining() {
    prism_path_is_truthful(true);
}

/// Só mede (o caminho do Bevy reporta uma estimativa).
#[test]
fn bevy_backend_estimate_for_comparison() {
    for pipelined in [false, true] {
        let label = format!("bevy, pipelined={pipelined}");
        let Some(ages) = measure(pipelined, ReadbackBackend::Bevy) else {
            println!("SKIP {label}: sem adapter de GPU");
            return;
        };
        let (total, wrong) = report(&label, &ages);
        println!("[{label}] {total} chegadas, {wrong} com frame_age ≠ idade real (estimativa)");
    }
}
