//! 1 milhão de partículas na GPU, ordenadas de trás para frente e colidindo com a cena do Bevy
//! pela depth do prepass (demo de aceitação da Fase 2, junto com o `fluid`).
//!
//! Por frame:
//! 1. `Simulate` (job global, `FrameStart` inferido): nasce, integra e morre.
//! 2. `Collide` (job **por câmera**, `#[view]` + `#[view(depth)]` + `#[view(normal)]`,
//!    `AfterPrepass`): projeta cada partícula na tela, quica nas superfícies da depth (chão,
//!    cubos, esferas desenhados pelo Bevy) e escreve a chave de ordenação e o flag de viva.
//! 3. `GpuCommands` (`AfterPrepass`, na ordem gravada): `Compact` das vivas → `Split` em
//!    chaves/valores → `RadixSort` → `ArgsFromCount` → `Gather` (indireto, só as vivas) → as
//!    instâncias ordenadas.
//! 4. `GpuInstances::indirect_at(&draw, &count, 0)` desenha as vivas com mistura alfa
//!    (`InstanceBlend::Alpha`) e um shader de billboard próprio.
//!
//! Verificação (`PRISM_EXIT_AFTER`): `Stats` + duas reduções `Sum<u32>` do `prism_std`, lidas
//! com `CpuMirror`: nenhuma inversão na ordem das chaves, (quase) nenhuma partícula viva abaixo
//! do chão, e a contagem de vivas plausível.
//!
//!   cargo run -p bevy_prism --example particles --release
//!   PRISM_EXIT_AFTER=300 cargo run -p bevy_prism --example particles   # sai e imprime PASS
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy_prism::example::{ExampleCheck, PrismExamplePlugin};
use bevy_prism::prelude::*;
use bevy_prism::std_algos::prelude::{ArgsFromCount, Compact, RadixSort, SortScratch, Sum};

const N: u32 = 1 << 20;
const STAGE: GpuStage = GpuStage::AfterPrepass;

#[gpu_type(module = "particles::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct Particle {
    pos: Vec3,
    age: f32,
    vel: Vec3,
    life: f32,
}

/// Chave de ordenação e índice da partícula (compactados juntos).
#[gpu_type(module = "particles::types")]
#[derive(Clone, Copy, Default)]
struct KeyId {
    key: u32,
    id: u32,
}

#[gpu_type(module = "particles::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct SimParams {
    dt: f32,
    time: f32,
    frame: u32,
    spawn: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles/simulate.wesl")]
struct Simulate {
    #[storage(read_write)]
    particles: GpuBuffer<Particle>,
    #[uniform]
    sim: SimParams,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles/collide.wesl")]
struct Collide {
    #[storage(read_write)]
    particles: GpuBuffer<Particle>,
    #[storage(write)]
    pairs: GpuBuffer<KeyId>,
    #[storage(write)]
    flags: GpuBuffer<u32>,
    #[storage(write)]
    tunnel: GpuBuffer<u32>,
    #[uniform]
    dt: f32,
    #[view]
    view: ViewBinding,
    #[view(depth)]
    depth: ViewBinding,
    #[view(normal)]
    normal: ViewBinding,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles/split.wesl")]
struct Split {
    #[storage(read)]
    alive: GpuBuffer<KeyId>,
    #[storage(read)]
    count: GpuBuffer<u32>,
    #[storage(write)]
    keys: GpuBuffer<u32>,
    #[storage(write)]
    vals: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles/gather.wesl")]
struct Gather {
    #[storage(read)]
    particles: GpuBuffer<Particle>,
    #[storage(read)]
    vals: GpuBuffer<u32>,
    #[storage(read)]
    count: GpuBuffer<u32>,
    #[storage(write)]
    draw: GpuBuffer<InstanceTransform>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/particles/stats.wesl")]
struct Stats {
    #[storage(read)]
    particles: GpuBuffer<Particle>,
    #[storage(read)]
    keys: GpuBuffer<u32>,
    #[storage(write)]
    below: GpuBuffer<u32>,
    #[storage(write)]
    unsorted: GpuBuffer<u32>,
}

/// Buffers usados pelos comandos de cada frame.
#[derive(Resource)]
struct Bufs {
    particles: GpuBuffer<Particle>,
    pairs: GpuBuffer<KeyId>,
    flags: GpuBuffer<u32>,
    alive: GpuBuffer<KeyId>,
    count: GpuBuffer<u32>,
    keys: GpuBuffer<u32>,
    vals: GpuBuffer<u32>,
    scratch: SortScratch,
    args: GpuBuffer<DispatchIndirectArgs>,
    draw: GpuBuffer<InstanceTransform>,
    below: GpuBuffer<u32>,
    unsorted: GpuBuffer<u32>,
    tunnel: GpuBuffer<u32>,
    /// Somas de `below`, `unsorted` e `tunnel`.
    sums: [GpuBuffer<u32>; 3],
}

fn main() -> AppExit {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins, PrismExamplePlugin))
        .add_kernel::<Simulate>()
        .add_kernel::<Collide>()
        .add_kernel::<Split>()
        .add_kernel::<Gather>()
        .add_kernel::<Stats>()
        .add_systems(Startup, (setup, scene))
        .add_systems(Update, (tick, frame_commands, verify))
        .run()
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    let n = u64::from(N);
    let b = Bufs {
        particles: gpu.buffer_uninit(n), // zerado pelo wgpu: life = 0 → todas mortas
        pairs: gpu.buffer_uninit(n),
        flags: gpu.buffer_uninit(n),
        alive: gpu.buffer_uninit(n),
        count: gpu.buffer(vec![0u32]),
        keys: gpu.buffer_uninit(n),
        vals: gpu.buffer_uninit(n),
        scratch: SortScratch::new(&mut gpu, n, true),
        args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
        draw: gpu.buffer_uninit(n),
        below: gpu.buffer_uninit(n),
        unsorted: gpu.buffer_uninit(n),
        tunnel: gpu.buffer_uninit(n),
        sums: [0; 3].map(|_| gpu.buffer(vec![0u32])),
    };
    let sim = SimParams { spawn: 0.04, ..default() };
    commands.spawn((
        Simulate { particles: b.particles.clone(), sim },
        Dispatch::per_element(&b.particles),
    ));
    commands.spawn((
        Collide {
            particles: b.particles.clone(),
            pairs: b.pairs.clone(),
            flags: b.flags.clone(),
            tunnel: b.tunnel.clone(),
            dt: 0.0,
            view: ViewBinding,
            depth: ViewBinding,
            normal: ViewBinding,
        },
        Dispatch::per_element(&b.particles),
        STAGE,
    ));
    commands.spawn((
        Mesh3d(meshes.add(Rectangle::new(1.0, 1.0))),
        GpuInstances::indirect_at(&b.draw, &b.count, 0),
        GpuInstanceMaterial::with_shader(assets.load("shaders/particles/draw.wgsl"))
            .with_blend(InstanceBlend::Alpha),
    ));
    for buf in [&b.count, &b.sums[0], &b.sums[1], &b.sums[2]] {
        commands.spawn(CpuMirror::new(buf));
    }
    commands.insert_resource(b);
}

/// A cena do Bevy (`StandardMaterial`) com que as partículas colidem pela depth.
fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
) {
    let mat = |c: Color, mats: &mut Assets<StandardMaterial>| {
        mats.add(StandardMaterial { base_color: c, perceptual_roughness: 0.8, ..default() })
    };
    let ground = mat(Color::srgb(0.22, 0.23, 0.26), &mut mats);
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(40.0, 40.0))),
        MeshMaterial3d(ground),
    ));
    let cube = meshes.add(Cuboid::from_length(1.4));
    let ball = meshes.add(Sphere::new(0.9).mesh().uv(32, 16));
    for (k, a) in (0..6).map(|k| (k, k as f32 / 6.0 * std::f32::consts::TAU)) {
        let pos = Vec3::new(a.cos() * 3.2, 0.0, a.sin() * 3.2);
        let color = Color::hsl(k as f32 * 60.0, 0.45, 0.45);
        let (mesh, y) = if k % 2 == 0 { (cube.clone(), 0.7) } else { (ball.clone(), 0.9) };
        let rot = Quat::from_rotation_y(a);
        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(mat(color, &mut mats)),
            Transform::from_translation(pos + Vec3::Y * y).with_rotation(rot),
        ));
    }
    commands.spawn((
        DirectionalLight { illuminance: 8000.0, ..default() },
        Transform::from_xyz(4.0, 10.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 9.0, 17.0).looking_at(Vec3::new(0.0, 1.2, 0.0), Vec3::Y),
        Msaa::Off, // a depth/normal do prepass multisampled não serve ao kernel
        DepthPrepass,
        NormalPrepass,
    ));
}

fn tick(
    time: Res<Time>,
    mut q: Query<&mut Simulate>,
    mut c: Query<&mut Collide>,
    mut frame: Local<u32>,
) {
    *frame += 1;
    let dt = time.delta_secs().min(1.0 / 30.0);
    c.iter_mut().for_each(|mut c| c.dt = dt);
    for mut u in &mut q {
        u.sim = SimParams { dt, time: time.elapsed_secs(), frame: *frame, ..u.sim };
    }
}

/// Os passos depois da colisão, gravados em ordem (ordem de gravação = ordem na GPU).
fn frame_commands(mut gpu: GpuCommands, b: Res<Bufs>) {
    // Até os shaders carregarem, os comandos ficam adiados; não empilha um frame por cima.
    if gpu.pending() > 0 {
        return;
    }
    gpu.run(Compact::new(&b.pairs, &b.flags, &b.alive, &b.count)).stage(STAGE);
    let split = Split {
        alive: b.alive.clone(),
        count: b.count.clone(),
        keys: b.keys.clone(),
        vals: b.vals.clone(),
    };
    gpu.dispatch(split).per_element(&b.keys).stage(STAGE);
    gpu.run(RadixSort::new(&b.keys, &b.scratch).values(&b.vals)).stage(STAGE);
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 256)).stage(STAGE);
    let gather = Gather {
        particles: b.particles.clone(),
        vals: b.vals.clone(),
        count: b.count.clone(),
        draw: b.draw.clone(),
    };
    gpu.dispatch(gather).indirect(&b.args, 0).stage(STAGE);
    let stats = Stats {
        particles: b.particles.clone(),
        keys: b.keys.clone(),
        below: b.below.clone(),
        unsorted: b.unsorted.clone(),
    };
    gpu.dispatch(stats).per_element(&b.keys).stage(STAGE);
    gpu.run(Sum::new(&b.below, &b.sums[0])).stage(STAGE);
    gpu.run(Sum::new(&b.unsorted, &b.sums[1])).stage(STAGE);
    gpu.run(Sum::new(&b.tunnel, &b.sums[2])).stage(STAGE);
}

#[derive(Default)]
struct Seen {
    frames: u32,
    max_below: u32,
    max_unsorted: u32,
    max_tunnel: u32,
    min_alive: u32,
    max_alive: u32,
}

/// Verificação: as chaves ficam em ordem (0 inversões), nenhuma partícula viva atravessa o chão
/// que a câmera vê (tolerância de 10 por frame para casos de borda; medido: 0) e a contagem de
/// vivas (do `Compact`) é plausível. As partículas abaixo do chão onde a depth não vê nada (fora
/// da tela, atrás de um objeto) morrem no `Collide`.
fn verify(
    mirrors: Query<&CpuMirror<u32>>,
    b: Res<Bufs>,
    graph: Res<PrismGraph>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Seen>,
) {
    let read = |buf: &GpuBuffer<u32>| {
        let m = mirrors.iter().find(|m| m.buffer() == buf)?;
        Some((*m.latest()?.first()?, m.frame()))
    };
    let all = [&b.count, &b.sums[0], &b.sums[1], &b.sums[2]].map(read);
    let Some(v) = all.into_iter().collect::<Option<Vec<_>>>() else { return };
    let [alive, below, unsorted, tunnel] = [0, 1, 2, 3].map(|i| v[i].0);
    if v.iter().any(|(_, f)| *f != v[0].1) || alive < N / 2 {
        return; // frames diferentes, ou a fonte ainda enchendo
    }
    if s.frames == 0 {
        s.min_alive = alive;
    }
    s.frames += 1;
    s.max_below = s.max_below.max(below);
    s.max_unsorted = s.max_unsorted.max(unsorted);
    s.max_tunnel = s.max_tunnel.max(tunnel);
    s.min_alive = s.min_alive.min(alive);
    s.max_alive = s.max_alive.max(alive);
    window.title = format!("Prism particles: {alive} vivas de {N}");
    let ok = s.frames >= 30
        && s.max_unsorted == 0
        && s.max_tunnel <= 10
        && s.max_below <= N / 1000
        && s.max_alive <= N
        && !graph.has_errors();
    check.set(
        ok,
        format!(
            "{} frames: vivas {}..{} de {N}; inversões na ordem das chaves: {}; atravessaram o \
             chão visível: máx. {} por frame; vivas abaixo do chão: máx. {}",
            s.frames, s.min_alive, s.max_alive, s.max_unsorted, s.max_tunnel, s.max_below
        ),
    );
}
