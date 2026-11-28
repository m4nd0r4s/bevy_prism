//! Campo de grama com 1 milhão de lâminas (prism-aov.17, o "tour" da proposta §3).
//!
//! Por frame:
//! 1. `CullReset` (`FrameStart`) zera as contagens por view e os contadores da auditoria.
//! 2. `CullGrass` (**por view**: `#[view]` + `#[view(info)]`, `BeforePrepass`) lê as 1M
//!    lâminas, descarta as fora do frustum e rareia as distantes (alargando as que ficam),
//!    calcula a rajada de vento de cada uma a partir do global `Weather` e compacta as visíveis
//!    na lista do slot da view (`visible[slot * CAP ..]`, contadas em `counts[slot]`). Roda em
//!    cada câmera e, com `RunInShadowViews`, em cada cascata da sombra direcional (culling por
//!    cascata, só com os planos laterais).
//! 3. `GpuInstances::per_view(&visible, &counts, CAP)` + `InstancedMaterial<Grass>` desenham a
//!    lista de cada view (câmera ou cascata) com um surface material: o `vertex()` curva cada
//!    lâmina (inclinação, rajada do kernel e tremulação, todas lidas do mesmo `Weather`) e o
//!    `surface()` dá a cor, a oclusão na raiz e a transmissão difusa (`features(subsurface)`).
//!    A grama projeta sombra (nela mesma e no terreno) e recebe a das árvores.
//!
//! O vento é um `MaterialGlobals`: um único recurso do Bevy (`Weather`) que o kernel de culling e
//! o material leem (`globals(Weather)`), atualizado pela CPU todo frame.
//!
//! Variáveis:
//! - `PRISM_GRASS_CAMERAS=2`: tela dividida, duas câmeras (cada uma com a própria lista).
//! - `PRISM_GRASS_SHADOWS=cascades|camera|off`: culling próprio por cascata (padrão), a lista da
//!   câmera nas cascatas (`ShadowSlots::Camera`), ou grama sem sombra (`NotShadowCaster`).
//!
//! Verificação (`PRISM_EXIT_AFTER`): `AuditGrass` confere, por view, que toda lâmina da lista
//! dela está dentro do frustum (0 fora, em cada câmera e em cada cascata); a contagem visível
//! muda com a câmera; o kernel ecoa exatamente o vento que a CPU pôs no `Weather` no frame que
//! a leitura etiqueta (`CpuMirror::frame`, qualquer que seja a latência); três capturas com a
//! câmera parada (vento 0 → forte → 0) mostram que o vento muda a imagem e só ele; e uma quarta,
//! com `NotShadowCaster` na grama, mostra que a sombra da grama escurece a cena.
//!
//!   cargo run --release -p bevy_prism --example grass
//!   PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example grass
//!   PRISM_GRASS_CAMERAS=2 PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example grass
use bevy::asset::RenderAssetUsages;
use bevy::camera::Viewport;
use bevy::diagnostic::FrameCount;
use bevy::light::{CascadeShadowConfigBuilder, NotShadowCaster};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
};
use bevy_prism::prelude::*;

// Roteiro do inspector (`--features inspector`, `PRISM_INSPECTOR_CHECK=1`).
#[cfg(feature = "inspector")]
#[path = "support/grass_inspector.rs"]
mod grass_inspector;

/// Lâminas: uma grade 1000×1000 com jitter.
const GRID: u32 = 1000;
const N: u32 = GRID * GRID;
/// Lado do campo (m).
const SIDE: f32 = 64.0;
/// Lâminas reservadas por view na lista compactada (a câmera vê ≈ 345 mil; a maior cascata,
/// ≈ 440 mil).
const CAP: u32 = 520_000;
/// Views com lista: até 2 câmeras + 4 cascatas de cada (o buffer reserva só as das câmeras
/// pedidas).
const SLOTS: u32 = 10;
/// Cascatas da sombra direcional.
const CASCADES: usize = 4;
/// Até onde a grama projeta sombra (`SHADOW_FAR` em `cull.wesl`).
const SHADOW_FAR: f32 = 40.0;
/// `stats`: eco do vento, fora do frustum por slot, contagem auditada por slot, excesso.
const STATS: usize = 2 + 2 * SLOTS as usize;

#[gpu_type(module = "grass::types", auto_pad)]
#[derive(Clone, Copy, Default)]
struct Blade {
    position: Vec3,
    height: f32,
    /// Rotação em torno de Y.
    facing: f32,
    /// Inclinação natural (ponta / altura).
    lean: f32,
    width: f32,
    /// Rajada de vento desta lâmina, escrita pelo culling neste frame.
    sway: f32,
}

/// O vento, visível no kernel de culling e no material (`bevy_prism::globals::weather`).
#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Weather {
    wind_dir: Vec2,
    wind_strength: f32,
    time: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/seed.wesl")]
struct SeedGrass {
    #[storage(write)]
    all: GpuBuffer<Blade>,
    #[uniform]
    side: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/reset.wesl")]
struct CullReset {
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/cull.wesl", globals(Weather))]
struct CullGrass {
    #[storage(read)]
    all: GpuBuffer<Blade>,
    #[storage(write)]
    visible: GpuBuffer<Blade>,
    #[storage(read_write, atomic)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[uniform]
    cap: u32,
    #[view]
    view: ViewBinding,
    #[view(info)]
    info: ViewBinding,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/audit.wesl")]
struct AuditGrass {
    #[storage(read)]
    visible: GpuBuffer<Blade>,
    #[storage(read)]
    counts: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[uniform]
    cap: u32,
    #[view]
    view: ViewBinding,
    #[view(info)]
    info: ViewBinding,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/grass.wesl",
    cull = None,
    double_sided = true,
    features(subsurface),
    globals(Weather)
)]
struct Grass {
    #[param]
    base: LinearRgba,
    #[param]
    tip: LinearRgba,
    #[param]
    dry: LinearRgba,
    /// As listas compactadas pelo culling, uma por view (o mesmo buffer do `GpuInstances`).
    #[storage(read)]
    blades: GpuBuffer<Blade>,
}

#[derive(Resource)]
struct Bufs {
    counts: GpuBuffer<u32>,
    stats: GpuBuffer<u32>,
    /// As 1M lâminas (o roteiro do inspector navega a tabela delas).
    #[cfg_attr(not(feature = "inspector"), allow(dead_code))]
    all: GpuBuffer<Blade>,
}

/// Como a grama entra nas sombras (`PRISM_GRASS_SHADOWS`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
enum GrassShadows {
    /// Culling próprio por cascata (`RunInShadowViews`).
    Cascades,
    /// A lista da câmera nas cascatas (`ShadowSlots::Camera`).
    Camera,
    /// Sem sombra (`NotShadowCaster`).
    Off,
}

impl GrassShadows {
    fn from_env() -> Self {
        match std::env::var("PRISM_GRASS_SHADOWS").as_deref() {
            Ok("camera") => Self::Camera,
            Ok("off") => Self::Off,
            _ => Self::Cascades,
        }
    }
}

/// Número de câmeras (`PRISM_GRASS_CAMERAS=2`: tela dividida).
#[derive(Resource, Clone, Copy)]
struct Cameras(u32);

/// A entidade da grama (a verificação tira a sombra dela por uma captura).
#[derive(Resource)]
struct GrassEntity(Entity);

/// A segunda câmera da tela dividida.
#[derive(Component)]
struct SecondCamera;

/// As câmeras da cena (não a de apresentação do modo offscreen).
type SceneCamera = Or<(With<ExampleCaptureCamera>, With<SecondCamera>)>;

/// `true` com `PRISM_EXIT_AFTER`: roda a verificação (que para a câmera por ~1,5 s).
#[derive(Resource)]
struct Verifying(bool);

/// Relógio da cena (câmera e vento), parado durante as capturas da verificação.
#[derive(Resource, Default)]
struct SceneClock {
    t: f32,
    paused: bool,
    /// Vento forçado pela verificação.
    wind_override: Option<f32>,
}

fn main() -> AppExit {
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Prism — grass (1M lâminas)".into(),
                resolution: (1280, 720).into(),
                resizable: false,
                ..default()
            }),
            ..default()
        }),
        PrismPlugins,
        PrismExamplePlugin,
    ))
    .add_surface_material::<Grass>()
    .add_kernel::<SeedGrass>()
    .add_kernel::<CullReset>()
    .add_kernel::<CullGrass>()
    .add_kernel::<AuditGrass>()
    .insert_resource(ClearColor(SKY))
    .insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.7, 0.8, 1.0),
        brightness: 600.0,
        ..default()
    })
    .insert_resource(Verifying(std::env::var("PRISM_EXIT_AFTER").is_ok()))
    .insert_resource(GrassShadows::from_env())
    .insert_resource(Cameras(if std::env::var("PRISM_GRASS_CAMERAS").as_deref() == Ok("2") {
        2
    } else {
        1
    }))
    .init_resource::<SceneClock>()
    .add_systems(Startup, setup)
    .add_systems(Update, (tick, fly, split_viewports, verify).chain());
    #[cfg(feature = "inspector")]
    app.insert_resource(grass_inspector::InspectorScript::from_env())
        .add_systems(Update, inspector_script.after(verify));
    app.run()
}

/// O roteiro do inspector, com a cena parada e sem vento (capturas comparáveis).
#[cfg(feature = "inspector")]
fn inspector_script(world: &mut World) {
    let frame = world.resource::<FrameCount>().0;
    if frame == grass_inspector::START
        && world.resource::<grass_inspector::InspectorScript>().enabled
    {
        let mut clock = world.resource_mut::<SceneClock>();
        clock.paused = true;
        clock.wind_override = Some(0.0);
    }
    let blades = world.resource::<Bufs>().all.id();
    grass_inspector::run(world, frame, &grass_inspector::GrassRefs { blades });
    // O veredito do roteiro entra no da verificação (`verify` roda antes, no mesmo frame).
    let script = world.resource::<grass_inspector::InspectorScript>();
    if script.enabled {
        let (sok, text) = script.verdict();
        let mut check = world.resource_mut::<ExampleCheck>();
        if let Some((ok, detail)) = check.verdict().map(|(o, d)| (o, d.to_string())) {
            check.set(ok && sok, format!("{detail} | {text}"));
        }
    }
}

const SKY: Color = Color::srgb(0.62, 0.72, 0.84);

/// Altura do terreno (a mesma fórmula em `shaders/grass/seed.wesl`).
fn terrain_height(x: f32, z: f32) -> f32 {
    1.6 * (x * 0.045 + 1.3).sin() * (z * 0.05 + 0.4).sin()
        + 0.7 * (x * 0.11 - z * 0.07).sin()
        + 0.25 * (x * 0.31 + z * 0.23).sin()
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut grass: ResMut<Assets<Grass>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    shadows: Res<GrassShadows>,
    cameras: Res<Cameras>,
) {
    let all = gpu.buffer_uninit::<Blade>(u64::from(N));
    // Uma lista de `CAP` lâminas por slot de view (câmeras e cascatas).
    let slots = cameras.0 * (1 + CASCADES as u32);
    let visible = gpu.buffer_uninit::<Blade>(u64::from(slots * CAP));
    let counts = gpu.buffer(vec![0u32; slots as usize]);
    let stats = gpu.buffer(vec![0u32; STATS]);

    commands.spawn((
        SeedGrass { all: all.clone(), side: SIDE },
        Dispatch::per_element(&all),
        RunOnce,
    ));
    commands.spawn((
        CullReset { counts: counts.clone(), stats: stats.clone() },
        Dispatch::per_element(&stats),
        GpuStage::FrameStart,
    ));
    let mut cull = commands.spawn((
        CullGrass {
            all: all.clone(),
            visible: visible.clone(),
            counts: counts.clone(),
            stats: stats.clone(),
            cap: CAP,
            view: ViewBinding,
            info: ViewBinding,
        },
        Dispatch::per_element(&all),
        GpuStage::BeforePrepass,
    ));
    if *shadows == GrassShadows::Cascades {
        cull.insert(RunInShadowViews);
    }
    // A auditoria (verificação) roda em cada view que tem lista.
    let mut audit = commands.spawn((
        AuditGrass {
            visible: visible.clone(),
            counts: counts.clone(),
            stats: stats.clone(),
            cap: CAP,
            view: ViewBinding,
            info: ViewBinding,
        },
        Dispatch::threads(CAP),
        GpuStage::BeforePrepass,
    ));
    if *shadows == GrassShadows::Cascades {
        audit.insert(RunInShadowViews);
    }
    commands.spawn(CpuMirror::new(&counts));
    commands.spawn(CpuMirror::new(&stats));

    let material = grass.add(Grass {
        base: LinearRgba::rgb(0.012, 0.035, 0.006),
        tip: LinearRgba::rgb(0.16, 0.32, 0.035),
        dry: LinearRgba::rgb(0.32, 0.27, 0.08),
        blades: visible.clone(),
    });
    let shadow_slots =
        if *shadows == GrassShadows::Camera { ShadowSlots::Camera } else { ShadowSlots::Own };
    let mut g = commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        GpuInstances::per_view(&visible, &counts, CAP).with_shadow_slots(shadow_slots),
        InstancedMaterial::new(material),
    ));
    if *shadows == GrassShadows::Off {
        g.insert(NotShadowCaster);
    }
    let grass_id = g.id();
    commands.insert_resource(GrassEntity(grass_id));
    commands.insert_resource(Bufs { counts, stats, all: all.clone() });

    commands.spawn((
        Mesh3d(meshes.add(terrain_mesh())),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.26, 0.33, 0.1), // de longe, o mesmo tom da grama
            perceptual_roughness: 1.0,
            reflectance: 0.2,
            ..default()
        })),
    ));
    spawn_trees(&mut commands, &mut meshes, &mut standard);
    commands.spawn((
        DirectionalLight {
            illuminance: 25_000.0,
            color: Color::srgb(1.0, 0.85, 0.65),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(14.0, 7.0, 15.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            num_cascades: CASCADES,
            first_cascade_far_bound: 6.0,
            maximum_distance: SHADOW_FAR,
            ..default()
        }
        .build(),
    ));
    for i in 0..cameras.0 {
        let mut cam = commands.spawn((
            Camera3d::default(),
            Camera { order: i as isize, ..default() },
            Projection::Perspective(PerspectiveProjection { fov: 55f32.to_radians(), ..default() }),
            Transform::from_xyz(0.0, 3.0, 14.0).looking_at(Vec3::ZERO, Vec3::Y),
            DistanceFog {
                color: SKY,
                directional_light_color: Color::NONE,
                directional_light_exponent: 8.0,
                falloff: FogFalloff::Linear { start: 16.0, end: 75.0 },
            },
        ));
        if i == 0 {
            cam.insert(ExampleCaptureCamera);
        } else {
            cam.insert(SecondCamera);
        }
    }
}

/// Algumas árvores (tronco + copa de esferas) espalhadas pelo campo: a sombra delas cai na
/// grama.
fn spawn_trees(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    standard: &mut Assets<StandardMaterial>,
) {
    let trunk = meshes.add(Cylinder::new(0.14, 1.0));
    let crown = meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap());
    let bark = standard.add(StandardMaterial {
        base_color: Color::srgb(0.20, 0.14, 0.09),
        perceptual_roughness: 0.95,
        ..default()
    });
    let leaves = standard.add(StandardMaterial {
        base_color: Color::srgb(0.13, 0.26, 0.06),
        perceptual_roughness: 0.85,
        ..default()
    });
    // (posição, altura)
    let trees = [
        (Vec2::new(2.5, 7.5), 5.2),
        (Vec2::new(-3.0, 7.0), 6.0),
        (Vec2::new(1.5, -6.5), 5.6),
        (Vec2::new(-11.0, -4.0), 6.4),
        (Vec2::new(-16.0, 12.0), 5.8),
        (Vec2::new(12.0, -14.0), 6.2),
        (Vec2::new(19.0, 11.0), 5.0),
    ];
    // Bolotas da copa: deslocamento (em unidades da copa) e raio relativo.
    let blobs = [
        (Vec3::new(0.0, 0.25, 0.0), 0.75),
        (Vec3::new(0.55, -0.05, 0.2), 0.55),
        (Vec3::new(-0.5, 0.0, -0.25), 0.58),
        (Vec3::new(0.1, -0.15, 0.6), 0.5),
        (Vec3::new(-0.15, -0.1, -0.6), 0.5),
        (Vec3::new(0.2, 0.75, 0.1), 0.45),
    ];
    for (i, (p, h)) in trees.into_iter().enumerate() {
        let ground = terrain_height(p.x, p.y);
        let trunk_h = h * 0.62;
        commands.spawn((
            Mesh3d(trunk.clone()),
            MeshMaterial3d(bark.clone()),
            Transform::from_xyz(p.x, ground + trunk_h * 0.5 - 0.1, p.y)
                .with_scale(Vec3::new(1.0, trunk_h, 1.0)),
        ));
        let size = h * 0.3;
        let center = Vec3::new(p.x, ground + trunk_h + size * 0.35, p.y);
        let turn = Quat::from_rotation_y(i as f32 * 1.9);
        for (off, r) in blobs {
            commands.spawn((
                Mesh3d(crown.clone()),
                MeshMaterial3d(leaves.clone()),
                Transform::from_translation(center + turn * off * size)
                    .with_rotation(turn)
                    .with_scale(Vec3::splat(r * size)),
            ));
        }
    }
}

/// Tela dividida: cada câmera na sua metade da janela (no alvo dela: a janela ou a imagem
/// offscreen da verificação).
fn split_viewports(
    cameras: Res<Cameras>,
    windows: Query<&Window>,
    mut q: Query<(&mut Camera, Has<SecondCamera>), SceneCamera>,
) {
    if cameras.0 < 2 {
        return;
    }
    let Some(w) = windows.iter().next() else { return };
    let size = UVec2::new(w.resolution.physical_width(), w.resolution.physical_height());
    let half = UVec2::new(size.x / 2, size.y);
    for (mut cam, second) in &mut q {
        let pos = if second { UVec2::new(size.x / 2, 0) } else { UVec2::ZERO };
        let vp = Viewport { physical_position: pos, physical_size: half, ..default() };
        if cam
            .viewport
            .as_ref()
            .is_none_or(|v| v.physical_position != pos || v.physical_size != half)
        {
            cam.viewport = Some(vp);
        }
    }
}

/// Relógio da cena e o vento (rajadas que crescem e somem a cada ~9 s).
fn tick(time: Res<Time>, mut clock: ResMut<SceneClock>, mut weather: ResMut<Weather>) {
    if !clock.paused {
        clock.t += time.delta_secs();
    }
    let t = clock.t;
    let dir = Vec2::from_angle(0.6 + 0.25 * (t * 0.05).sin());
    let strength = clock.wind_override.unwrap_or(0.55 + 0.35 * (t * 0.7).sin() * (t * 0.23).cos());
    *weather = Weather { wind_dir: dir, wind_strength: strength, time: t };
}

/// Câmeras em órbita lenta a ~2,4 m do chão, olhando para o centro do campo (a segunda, da tela
/// dividida, do lado oposto e mais longe).
fn fly(
    clock: Res<SceneClock>,
    mut cameras: Query<(&mut Transform, Has<SecondCamera>), SceneCamera>,
) {
    for (mut t, second) in &mut cameras {
        let (phase, radius) = if second { (std::f32::consts::PI * 0.8, 22.0) } else { (0.0, 15.0) };
        let a = clock.t * std::f32::consts::TAU / 70.0 + phase;
        let p = Vec2::new(a.cos(), a.sin()) * radius;
        let eye = Vec3::new(p.x, terrain_height(p.x, p.y) + 2.4, p.y);
        let target =
            Vec3::new(-p.x * 0.4, terrain_height(-p.x * 0.4, -p.y * 0.4) + 0.4, -p.y * 0.4);
        *t = Transform::from_translation(eye).looking_at(target, Vec3::Y);
    }
}

const SHOT_CALM: u32 = 110;
const SHOT_WINDY: u32 = 150;
const SHOT_CALM2: u32 = 190;
/// Captura com a grama sem projetar sombra (`NotShadowCaster`), vento 0.
const SHOT_NOSHADOW: u32 = 230;

#[derive(Default)]
struct Seen {
    frame: u32,
    /// Contagens de cada câmera (por slot de câmera).
    counts: Vec<Vec<u32>>,
    max_outside: Vec<u32>,
    /// Maior lista de cascata vista e o maior "fora do frustum" nas cascatas.
    max_cascade: u32,
    min_cascade: u32,
    cascade_outside: u32,
    /// Lâminas que não couberam numa lista (`CAP`).
    overflow: u32,
    /// Vento posto pela CPU em cada frame recente (`FrameCount`, vento).
    winds: std::collections::VecDeque<(u32, f32)>,
    /// `CpuMirror::updates` do `stats` já conferido (cada leitura é conferida uma vez).
    stats_update: u64,
    echo_ok: u32,
    echo_bad: u32,
    /// Maior idade (frames) de uma leitura conferida.
    echo_age: u32,
    /// (vento muda, 0→0 muda, verde do primeiro plano, sombra da grama escurece).
    pixels: Option<(f32, f32, f32, f32)>,
}

/// Diferença média de luminância (amostrada a cada 4 px) na metade de baixo das duas capturas.
fn lower_half_diff(a: &Image, b: &Image) -> f32 {
    let (w, h) = (a.width().min(b.width()), a.height().min(b.height()));
    let (mut sum, mut n) = (0.0, 0u32);
    for y in (h / 2..h).step_by(4) {
        for x in (0..w).step_by(4) {
            if let (Ok(p), Ok(q)) = (a.get_color_at(x, y), b.get_color_at(x, y)) {
                let (p, q) = (p.to_linear(), q.to_linear());
                sum += (p.red - q.red).abs() + (p.green - q.green).abs() + (p.blue - q.blue).abs();
                n += 1;
            }
        }
    }
    sum / n.max(1) as f32
}

/// Luminância média (linear, amostrada a cada 4 px) da metade de baixo.
fn lower_half_luma(a: &Image) -> f32 {
    let (w, h) = (a.width(), a.height());
    let (mut sum, mut n) = (0.0, 0u32);
    for y in (h / 2..h).step_by(4) {
        for x in (0..w).step_by(4) {
            if let Ok(p) = a.get_color_at(x, y) {
                let p = p.to_linear();
                sum += 0.2126 * p.red + 0.7152 * p.green + 0.0722 * p.blue;
                n += 1;
            }
        }
    }
    sum / n.max(1) as f32
}

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    verifying: Res<Verifying>,
    shadows: Res<GrassShadows>,
    cameras: Res<Cameras>,
    grass_entity: Res<GrassEntity>,
    mut clock: ResMut<SceneClock>,
    weather: Res<Weather>,
    mut caps: ResMut<ExampleCaptures>,
    bufs: Res<Bufs>,
    mirrors: Query<&CpuMirror<u32>>,
    graph: Res<PrismGraph>,
    lag: Res<bevy_prism::material::consumer::MaterialGraphReport>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    frame: Res<FrameCount>,
    mut s: Local<Seen>,
) {
    let cams = cameras.0 as usize;
    s.frame += 1;
    if s.counts.len() != cams {
        s.counts = vec![Vec::new(); cams];
        s.max_outside = vec![0; cams];
        s.min_cascade = u32::MAX;
    }
    // `tick` roda antes, neste frame: este é o vento que o render deste frame (etiquetado com
    // este `FrameCount` pelo readback) leva para a GPU.
    s.winds.push_back((frame.0, weather.wind_strength));
    if s.winds.len() > 600 {
        s.winds.pop_front();
    }
    let mirror = |b: &GpuBuffer<u32>| mirrors.iter().find(|m| m.buffer() == b);
    let read = |b: &GpuBuffer<u32>| mirror(b)?.latest().map(<[u32]>::to_vec);
    let (Some(counts), Some(stats)) = (read(&bufs.counts), read(&bufs.stats)) else { return };
    let stats_mirror = mirror(&bufs.stats).expect("espelho do stats");
    let (stats_frame, stats_update) = (stats_mirror.frame(), stats_mirror.updates());
    // Mesmo layout dos shaders: `arrayLength(&counts)` slots.
    let slots = counts.len();
    let (outside, audited) = (&stats[1..1 + slots], &stats[1 + slots..1 + 2 * slots]);
    if counts[0] > 0 {
        for c in 0..cams {
            s.counts[c].push(counts[c]);
            s.max_outside[c] = s.max_outside[c].max(outside[c]);
        }
        // Slots das cascatas: depois das câmeras (`PrismViewSlots`).
        if *shadows == GrassShadows::Cascades {
            for slot in cams..(cams + CASCADES * cams).min(slots) {
                s.max_cascade = s.max_cascade.max(audited[slot]);
                s.min_cascade = s.min_cascade.min(audited[slot]);
                s.cascade_outside = s.cascade_outside.max(outside[slot]);
            }
        }
        s.overflow = s.overflow.max(stats[1 + 2 * slots]);
        // Eco do vento: só leituras novas (o espelho repete a última enquanto a próxima não
        // chega) e comparado com o vento do frame etiquetado, bit a bit. Não uma janela fixa de
        // frames recentes: a latência do readback varia (2–4 frames normalmente, até ~10 no
        // começo sem vsync, com a CPU à frente da GPU) e uma janela curta reprovava ecos certos.
        if stats_update != s.stats_update {
            s.stats_update = stats_update;
            let echo = stats[0];
            let cpu = s.winds.iter().find(|(f, _)| *f == stats_frame).map(|(_, w)| w.to_bits());
            if cpu == Some(echo) {
                s.echo_ok += 1;
                s.echo_age = s.echo_age.max(frame.0.saturating_sub(stats_frame));
            } else {
                s.echo_bad += 1;
                warn!(
                    "eco do vento: o kernel viu {} na leitura do frame {stats_frame}, a CPU pôs {:?}",
                    f32::from_bits(echo),
                    cpu.map(f32::from_bits)
                );
            }
        }
    }
    window.title = format!("Prism grass: {} de {N} lâminas visíveis", counts[0]);

    // Capturas só com uma câmera (a da tela dividida não é capturada).
    let shots = verifying.0 && cams == 1;
    if shots {
        match s.frame {
            f if f == SHOT_CALM - 20 => {
                clock.paused = true;
                clock.wind_override = Some(0.0);
            }
            SHOT_CALM => caps.request(&mut commands, "calm"),
            f if f == SHOT_CALM + 1 => clock.wind_override = Some(1.2),
            SHOT_WINDY => caps.request(&mut commands, "windy"),
            f if f == SHOT_WINDY + 1 => clock.wind_override = Some(0.0),
            SHOT_CALM2 => caps.request(&mut commands, "calm2"),
            f if f == SHOT_CALM2 + 1 => {
                commands.entity(grass_entity.0).insert(NotShadowCaster);
            }
            SHOT_NOSHADOW => caps.request(&mut commands, "noshadow"),
            f if f == SHOT_NOSHADOW + 1 => {
                if *shadows != GrassShadows::Off {
                    commands.entity(grass_entity.0).remove::<NotShadowCaster>();
                }
                clock.paused = false;
                clock.wind_override = None;
            }
            _ => {}
        }
        if s.pixels.is_none()
            && let (Some(a), Some(b), Some(c), Some(d)) =
                (caps.get("calm"), caps.get("windy"), caps.get("calm2"), caps.get("noshadow"))
        {
            let center = Vec2::new(a.width() as f32 * 0.5, a.height() as f32 * 0.8);
            let g = mean_color(a, center, a.width() as f32 * 0.05);
            let green = g.green - 0.5 * (g.red + g.blue);
            let darker = lower_half_luma(d) / lower_half_luma(c).max(1e-6);
            s.pixels = Some((lower_half_diff(a, b), lower_half_diff(a, c), green, darker));
        }
    }

    let stats_of = |v: &Vec<u32>| {
        let mut d = v.clone();
        d.sort_unstable();
        d.dedup();
        (v.iter().copied().min().unwrap_or(0), v.iter().copied().max().unwrap_or(0), d.len())
    };
    let mut cams_ok = true;
    let mut cam_text = Vec::new();
    for c in 0..cams {
        let (min, max, distinct) = stats_of(&s.counts[c]);
        cams_ok &= s.counts[c].len() >= 30
            && min > N / 100
            && max < CAP
            && distinct >= 5
            && s.max_outside[c] == 0;
        cam_text.push(format!(
            "câmera {c}: visíveis {min}..{max} ({distinct} contagens), fora do frustum {}",
            s.max_outside[c]
        ));
    }
    let shadow_ok = match *shadows {
        GrassShadows::Cascades => {
            s.cascade_outside == 0 && s.min_cascade > 0 && s.min_cascade != u32::MAX
        }
        _ => true,
    };
    let shadow_text = match *shadows {
        GrassShadows::Cascades => format!(
            "; cascatas: listas {}..{} lâminas, fora do frustum {}",
            if s.min_cascade == u32::MAX { 0 } else { s.min_cascade },
            s.max_cascade,
            s.cascade_outside
        ),
        GrassShadows::Camera => "; sombras com a lista da câmera".into(),
        GrassShadows::Off => "; grama sem sombra".into(),
    };
    let (pix_ok, pix) = match s.pixels {
        Some((wind, same, green, darker)) => (
            wind > 4.0 * same.max(1e-4)
                && wind > 0.01
                && green > 0.005
                && (*shadows == GrassShadows::Off || darker > 1.03),
            format!(
                "; capturas: vento 0→1,2 muda {wind:.4}, 0→0 muda {same:.5}, verde do primeiro \
                 plano {green:+.3}, sem a sombra da grama ×{darker:.3} mais claro"
            ),
        ),
        None => (!shots, String::new()),
    };
    let ok = cams_ok
        && shadow_ok
        && s.overflow == 0
        && s.echo_bad == 0
        && s.echo_ok > 0
        && lag.lagging.is_empty()
        && !graph.has_errors()
        && pix_ok;
    check.set(
        ok,
        format!(
            "{} frames: {}{shadow_text}; excesso de lista: {}; eco do vento no kernel: {} ok, {} \
             errado (leituras com até {} frames); materiais atrasados: {}{pix}",
            s.counts.first().map_or(0, Vec::len),
            cam_text.join("; "),
            s.overflow,
            s.echo_ok,
            s.echo_bad,
            s.echo_age,
            lag.lagging.len()
        ),
    );
}

/// Uma lâmina: 4 segmentos + a ponta (9 vértices, 7 triângulos), `x ∈ [-0,5, 0,5]` afinando,
/// `y ∈ [0, 1]`. O `vertex()` escala, curva e posiciona.
fn blade_mesh() -> Mesh {
    let ys = [0.0f32, 0.3, 0.55, 0.78];
    let mut pos = Vec::new();
    for y in ys {
        let w = 0.5 * (1.0 - y).powf(0.7);
        pos.push([-w, y, 0.0]);
        pos.push([w, y, 0.0]);
    }
    pos.push([0.0, 1.0, 0.0]);
    let mut idx: Vec<u32> = Vec::new();
    for s in 0..3u32 {
        let (a, b, c, d) = (2 * s, 2 * s + 1, 2 * s + 2, 2 * s + 3);
        idx.extend([a, b, d, a, d, c]);
    }
    idx.extend([6, 7, 8]);
    let normals = vec![[0.0, 0.0, 1.0]; pos.len()];
    let uvs: Vec<[f32; 2]> = pos.iter().map(|p| [p[0] + 0.5, p[1]]).collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
        .with_inserted_indices(Indices::U32(idx))
}

/// Terreno 200×200 m com a mesma altura do kernel que semeia a grama.
fn terrain_mesh() -> Mesh {
    let mut mesh = Plane3d::default().mesh().size(200.0, 200.0).subdivisions(199).build();
    if let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in pos.iter_mut() {
            p[1] = terrain_height(p[0], p[2]);
        }
    }
    mesh.compute_normals();
    mesh
}
