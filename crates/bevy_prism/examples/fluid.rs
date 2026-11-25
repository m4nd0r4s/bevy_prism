//! Fluido 2D 512² ("stable fluids") inteiro na GPU, como **uma** `ComputeSequence`: splat →
//! advecção → divergência → pressão (40 iterações de Jacobi) → projeção → advecção do corante →
//! medição, ≈ 50 dispatches por frame num único nó do grafo. Velocidade e pressão são
//! `DoubleBuffer`s e o corante é uma `DoubleTexture`; as trocas do ping-pong são os `.swap(..)` da
//! sequência. O corante aparece num `Sprite`.
//!
//! A pressão usa as 40 iterações de Jacobi como suavizador de um V-cycle multigrid (512² → 16²,
//! o mesmo kernel `Jacobi` em todos os níveis, montado em Rust com `ComputeSequence`). Com
//! `PRISM_FLUID_SOLVER=jacobi`, as 40 iterações rodam só no 512², como na proposta §7.5: o
//! Jacobi sozinho só "difunde" a divergência (≈ 97% dela sobra a cada frame, e a verificação
//! falha de propósito).
//!
//! Arraste o mouse com o botão esquerdo para empurrar o fluido e soltar corante. Nos primeiros
//! 150 frames, sem mouse, um roteiro de jatos roda sozinho.
//!
//! Verificação (com `PRISM_EXIT_AFTER`): quatro reduções `Sum<f32>` do `prism_std` por frame
//! (|div| antes e depois da projeção, |∂u/∂x| + |∂v/∂y| e a massa de corante), lidas com
//! `CpuMirror`.
//!
//!   cargo run -p bevy_prism --example fluid
//!   PRISM_EXIT_AFTER=400 cargo run -p bevy_prism --example fluid   # sai e imprime PASS
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;
use bevy_prism::std_algos::prelude::Sum;

const N: u32 = 512;
const JACOBI: u32 = 40;
const VIEW: f32 = 720.0;
/// Os jatos do roteiro param neste frame; a massa de corante é medida a partir daí.
const SCRIPT_END: u32 = 150;

#[gpu_type(module = "fluid::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct FluidParams {
    pos: Vec2,
    force: Vec2,
    color: Vec4,
    radius: f32,
    dt: f32,
    vel_decay: f32,
    dye_decay: f32,
    strength: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/splat.wesl")]
struct Splat {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage_texture(ping_pong, format = "rgba16float")]
    dye: DoubleTexture,
    #[storage(read)]
    params: GpuBuffer<FluidParams>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/advect.wesl")]
struct Advect {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage(read)]
    params: GpuBuffer<FluidParams>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/divergence.wesl")]
struct Divergence {
    #[storage(ping_pong)] // só lê `vel_in` (a frente)
    vel: DoubleBuffer<Vec2>,
    #[storage(write)]
    div: GpuBuffer<f32>,
    #[storage(ping_pong)] // só escreve `p_out` (zera o chute inicial)
    p: DoubleBuffer<f32>,
}

/// Uma iteração de Jacobi amortecido de `L p = rhs` numa grade `n×n` (todos os níveis).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/jacobi.wesl")]
struct Jacobi {
    #[storage(ping_pong)]
    p: DoubleBuffer<f32>,
    #[storage(read)]
    rhs: GpuBuffer<f32>,
    #[uniform]
    n: u32,
}

/// V-cycle, descida: resíduo do nível fino (`2n`) → lado direito do nível grosso (`n`).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/mg_restrict.wesl")]
struct MgRestrict {
    #[storage(ping_pong)] // lê `fp_in`
    fp: DoubleBuffer<f32>,
    #[storage(read)]
    frhs: GpuBuffer<f32>,
    #[storage(write)]
    crhs: GpuBuffer<f32>,
    #[storage(ping_pong)] // zera `cp_out`
    cp: DoubleBuffer<f32>,
    #[uniform]
    n: u32,
}

/// V-cycle, subida: nível fino (`n`) += correção interpolada do nível grosso (`n/2`).
#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/mg_prolong.wesl")]
struct MgProlong {
    #[storage(ping_pong)]
    fp: DoubleBuffer<f32>,
    #[storage(ping_pong)] // lê `cp_in`
    cp: DoubleBuffer<f32>,
    #[uniform]
    n: u32,
}

/// Um nível da pressão: `p` (ping-pong), lado direito e lado da grade.
#[derive(Clone)]
struct Level {
    p: DoubleBuffer<f32>,
    rhs: GpuBuffer<f32>,
    n: u32,
}

/// Iterações de Jacobi do nível `l` (cada uma troca a pressão do nível).
fn smooth(seq: ComputeSequence, lv: &Level, iters: u32) -> ComputeSequence {
    let d = Dispatch::threads_3d(UVec3::new(lv.n, lv.n, 1));
    seq.repeat(iters, |s, _| {
        s.step(Jacobi { p: lv.p.clone(), rhs: lv.rhs.clone(), n: lv.n }, d.clone()).swap(&lv.p)
    })
}

/// V-cycle recursivo a partir do nível `l`: 3 Jacobi, desce, sobe, 3 Jacobi; 10 no mais grosso.
/// Com 6 níveis (512² .. 16²) são 5 × 6 + 10 = 40 iterações de Jacobi.
fn v_cycle(seq: ComputeSequence, levels: &[Level]) -> ComputeSequence {
    let [fine, rest @ ..] = levels else { return seq };
    let Some(coarse) = rest.first() else { return smooth(seq, fine, 10) };
    let seq = smooth(seq, fine, 3)
        .step(
            MgRestrict {
                fp: fine.p.clone(),
                frhs: fine.rhs.clone(),
                crhs: coarse.rhs.clone(),
                cp: coarse.p.clone(),
                n: coarse.n,
            },
            Dispatch::threads_3d(UVec3::new(coarse.n, coarse.n, 1)),
        )
        .swap(&coarse.p);
    let seq = v_cycle(seq, rest)
        .step(
            MgProlong { fp: fine.p.clone(), cp: coarse.p.clone(), n: fine.n },
            Dispatch::threads_3d(UVec3::new(fine.n, fine.n, 1)),
        )
        .swap(&fine.p);
    smooth(seq, fine, 3)
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/project.wesl")]
struct Project {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage(ping_pong)] // só lê `p_in`
    p: DoubleBuffer<f32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/advect_dye.wesl")]
struct AdvectDye {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage_texture(ping_pong, format = "rgba16float")]
    dye: DoubleTexture,
    #[storage(read)]
    params: GpuBuffer<FluidParams>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fluid/measure.wesl")]
struct Measure {
    #[storage(ping_pong)]
    vel: DoubleBuffer<Vec2>,
    #[storage_texture(ping_pong, format = "rgba16float")]
    dye: DoubleTexture,
    #[storage(read)]
    div: GpuBuffer<f32>,
    #[storage(write)]
    div_before: GpuBuffer<f32>,
    #[storage(write)]
    div_after: GpuBuffer<f32>,
    #[storage(write)]
    scale: GpuBuffer<f32>,
    #[storage(write)]
    mass: GpuBuffer<f32>,
    #[storage_texture(write, format = "rgba8unorm")]
    display: GpuTexture,
}

/// Buffers por célula da medição e os totais (1 elemento cada) somados pelo `prism_std`.
#[derive(Resource)]
struct Fluid {
    params: GpuBuffer<FluidParams>,
    terms: [GpuBuffer<f32>; 4],
    totals: [GpuBuffer<f32>; 4],
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Splat>()
        .add_kernel::<Advect>()
        .add_kernel::<Divergence>()
        .add_kernel::<Jacobi>()
        .add_kernel::<MgRestrict>()
        .add_kernel::<MgProlong>()
        .add_kernel::<Project>()
        .add_kernel::<AdvectDye>()
        .add_kernel::<Measure>()
        .add_systems(Startup, setup)
        .add_systems(Update, (input, reduce, verify))
        .run()
}

fn setup(mut commands: Commands, mut gpu: GpuAssets) {
    let cells = (N * N) as usize;
    let vel = gpu.double_buffer(vec![Vec2::ZERO; cells]);
    let p = gpu.double_buffer(vec![0.0f32; cells]);
    let dye = gpu.double_texture_2d((N, N), TextureFormat::Rgba16Float);
    let display = gpu.storage_texture_2d((N, N), TextureFormat::Rgba8Unorm);
    let div = gpu.buffer_uninit::<f32>(cells as u64);
    let terms = [0; 4].map(|_| gpu.buffer_uninit::<f32>(cells as u64));
    let totals = [0; 4].map(|_| gpu.buffer(vec![0.0f32]));
    let params = gpu.buffer(vec![FluidParams::default()]);

    let grid = Dispatch::threads_3d(UVec3::new(N, N, 1));
    let (v, pr) = (vel.clone(), p.clone());
    let fluid = ComputeSequence::new("fluid")
        .step(Splat { vel: v.clone(), dye: dye.clone(), params: params.clone() }, grid.clone())
        .swap(&vel)
        .swap(&dye)
        .step(Advect { vel: v.clone(), params: params.clone() }, grid.clone())
        .swap(&vel)
        .step(Divergence { vel: v.clone(), div: div.clone(), p: pr.clone() }, grid.clone())
        .swap(&p);
    // Pressão: 40 iterações de Jacobi, por padrão distribuídas num V-cycle multigrid (com
    // `PRISM_FLUID_SOLVER=jacobi`, as 40 no nível 512², como na proposta §7.5).
    let level0 = Level { p: pr.clone(), rhs: div.clone(), n: N };
    let fluid = if std::env::var("PRISM_FLUID_SOLVER").is_ok_and(|v| v == "jacobi") {
        smooth(fluid, &level0, JACOBI)
    } else {
        let mut levels = vec![level0];
        while levels.len() < 6 {
            let n = levels.last().map_or(N, |l| l.n / 2);
            let len = (n * n) as usize;
            levels.push(Level {
                p: gpu.double_buffer(vec![0.0f32; len]),
                rhs: gpu.buffer_uninit(len as u64),
                n,
            });
        }
        v_cycle(fluid, &levels)
    };
    let fluid = fluid
        .step(Project { vel: v.clone(), p: pr.clone() }, grid.clone())
        .swap(&vel)
        .step(AdvectDye { vel: v.clone(), dye: dye.clone(), params: params.clone() }, grid.clone())
        .swap(&dye)
        .step(
            Measure {
                vel: v,
                dye,
                div,
                div_before: terms[0].clone(),
                div_after: terms[1].clone(),
                scale: terms[2].clone(),
                mass: terms[3].clone(),
                display: display.clone(),
            },
            grid,
        );
    commands.spawn((fluid, RunEvery::Frame));
    for t in &totals {
        commands.spawn(CpuMirror::new(t));
    }
    commands.insert_resource(Fluid { params, terms, totals });
    commands.spawn(Camera2d);
    commands
        .spawn(Sprite { custom_size: Some(Vec2::splat(VIEW)), ..Sprite::from_image(display.0) });
}

/// Parâmetros do frame: o splat do mouse (arrastar com o botão esquerdo) ou o do roteiro.
fn input(
    mut gpu: GpuAssets,
    fluid: Res<Fluid>,
    buttons: Res<ButtonInput<MouseButton>>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform)>,
    mut last: Local<Option<Vec2>>,
    mut frame: Local<u32>,
) {
    *frame += 1;
    let dt = 1.0 / 60.0;
    let to_grid = |w: Vec2| Vec2::new(w.x + VIEW / 2.0, VIEW / 2.0 - w.y) * (N as f32 / VIEW);
    let cursor = window
        .cursor_position()
        .and_then(|c| camera.0.viewport_to_world_2d(camera.1, c).ok())
        .map(to_grid);
    let hue = (*frame as f32 * 0.7) % 360.0;
    let color = Color::hsl(hue, 0.9, 0.5).to_linear().to_vec4() * 0.6;
    let mut p =
        FluidParams { dt, vel_decay: 0.999, dye_decay: 1.0, radius: 12.0, color, ..default() };
    if buttons.pressed(MouseButton::Left)
        && let Some(c) = cursor
    {
        let prev = last.unwrap_or(c);
        p.pos = c;
        p.force = ((c - prev) / (dt * dt) * 0.5).clamp_length_max(30_000.0);
        p.strength = 1.0;
        *last = Some(c);
    } else {
        *last = None;
        if *frame > 10 && *frame < SCRIPT_END {
            // Roteiro: dois jatos que giram devagar, de lados opostos.
            let t = *frame as f32 * 0.02;
            let side = if (*frame / 2).is_multiple_of(2) { 1.0 } else { -1.0 };
            let dir = Vec2::new(t.cos(), t.sin()) * side;
            p.pos = Vec2::splat(N as f32 / 2.0) - dir * 140.0;
            p.force = dir * 1500.0;
            p.strength = 1.0;
        }
    }
    gpu.write_range(&fluid.params, 0, &[p]);
}

/// As três somas do frame (`Sum<f32>` do prism_std, via `GpuCommands`). O grafo põe-nas depois
/// da sequência, que escreve os termos.
fn reduce(mut gpu: GpuCommands, fluid: Res<Fluid>) {
    for (terms, total) in fluid.terms.iter().zip(&fluid.totals) {
        gpu.run(Sum::new(terms, total));
    }
}

#[derive(Default)]
struct Stats {
    /// Σ|div| depois / antes da projeção, somado nos frames com jatos.
    ratio_sum: f32,
    forced: u32,
    /// Pior índice de incompressibilidade Σ|div| / Σ(|∂u/∂x| + |∂v/∂y|) sem jatos.
    worst_quiet: f32,
    quiet: u32,
    mass_ref: Option<f32>,
    mass_min: f32,
    mass_max: f32,
}

/// Verificação: (1) com jatos, a projeção remove a maior parte da divergência de cada frame;
/// (2) sem jatos, o campo fica praticamente sem divergência (Σ|div| pequena perto de
/// Σ(|∂u/∂x| + |∂v/∂y|), os dois termos que se cancelam num campo incompressível); (3) a massa
/// de corante é plausível depois que os jatos param: não cresce mais que 10% e não perde mais
/// que 30% (a advecção semi-Lagrangiana com interpolação bilinear não conserva massa; medido:
/// ≈ -17% em 450 frames).
fn verify(
    mirrors: Query<&CpuMirror<f32>>,
    fluid: Res<Fluid>,
    mut check: ResMut<ExampleCheck>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut s: Local<Stats>,
) {
    let read = |b: &GpuBuffer<f32>| {
        let m = mirrors.iter().find(|m| m.buffer() == b)?;
        Some((m.latest()?.first().copied()?, m.frame()))
    };
    let Some(sums) = fluid.totals.each_ref().map(read).into_iter().collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let frame = sums[0].1;
    if sums.iter().any(|(_, f)| *f != frame) {
        return; // leituras de frames diferentes
    }
    let [before, after, scale, mass] = [0, 1, 2, 3].map(|i| sums[i].0);
    if scale <= 0.0 || before.is_nan() || after.is_nan() {
        return;
    }
    let index = after / scale;
    if frame <= SCRIPT_END {
        s.ratio_sum += after / before.max(1e-6);
        s.forced += 1;
    } else if frame > SCRIPT_END + 20 {
        s.worst_quiet = s.worst_quiet.max(index);
        s.quiet += 1;
    }
    if frame > SCRIPT_END + 5 {
        if s.mass_ref.is_none() {
            (s.mass_ref, s.mass_min, s.mass_max) = (Some(mass), 1.0, 1.0);
        }
        let r = s.mass_ref.unwrap_or(mass);
        s.mass_min = s.mass_min.min(mass / r);
        s.mass_max = s.mass_max.max(mass / r);
    }
    window.title = format!(
        "Prism fluid 512²: Σ|div| {after:.1} ({:.2}% de Σ|∂u/∂x|+|∂v/∂y|), corante {mass:.0}",
        index * 100.0
    );
    let (Some(r), true) = (s.mass_ref, s.quiet >= 10 && s.forced >= 20) else { return };
    let forced = s.ratio_sum / s.forced as f32;
    let ok =
        forced < 0.4 && s.worst_quiet < 0.01 && r > 100.0 && s.mass_min > 0.7 && s.mass_max < 1.1;
    check.set(
        ok,
        format!(
            "projeção: com jatos Σ|div| depois/antes = {:.0}% (média de {} frames); sem jatos \
             Σ|div| ≤ {:.2}% de Σ(|∂u/∂x|+|∂v/∂y|) ({} frames); massa de corante {:.3}..{:.3} × {r:.0}",
            forced * 100.0,
            s.forced,
            s.worst_quiet * 100.0,
            s.quiet,
            s.mass_min,
            s.mass_max
        ),
    );
}
