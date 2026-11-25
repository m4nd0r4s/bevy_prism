//! Campo de grama com 1 milhão de lâminas (prism-aov.17, o "tour" da proposta §3).
//!
//! Por frame:
//! 1. `CullReset` (`FrameStart`) zera o `instance_count` e o contador da auditoria.
//! 2. `CullGrass` (**por câmera**: `#[view]`, `BeforePrepass`) lê as 1M lâminas, descarta as
//!    fora do frustum e rareia as distantes (alargando as que ficam), calcula a rajada de vento
//!    de cada uma a partir do global `Weather` e compacta as visíveis em `visible`, contando-as
//!    com um atômico no `args[1]`.
//! 3. `GpuInstances::indirect(&visible, &args)` + `InstancedMaterial<Grass>` desenham as
//!    visíveis com um surface material: o `vertex()` curva cada lâmina (inclinação, rajada do
//!    kernel e tremulação, todas lidas do mesmo `Weather`) e o `surface()` dá a cor, a oclusão
//!    na raiz e a transmissão difusa (`features(subsurface)`).
//!
//! O vento é um `MaterialGlobals`: um único recurso do Bevy (`Weather`) que o kernel de culling e
//! o material leem (`globals(Weather)`), atualizado pela CPU todo frame.
//!
//! Limitação (v0.3, prism-aov.22): o caminho instanciado é só main pass; a grama não projeta
//! sombra nem entra no prepass. O terreno projeta e recebe sombra normalmente.
//!
//! Verificação (`PRISM_EXIT_AFTER`): `AuditGrass` confere, por câmera, que toda lâmina em
//! `visible[0..count]` está dentro do frustum (0 fora); a contagem visível muda com a câmera;
//! o kernel ecoa o vento que a CPU pôs no `Weather`; e três capturas com a câmera parada
//! (vento 0 → forte → 0) mostram que o vento muda a imagem e só ele.
//!
//!   cargo run --release -p bevy_prism --example grass
//!   PRISM_NO_VSYNC=1 PRISM_EXIT_AFTER=600 cargo run --release -p bevy_prism --example grass
use bevy::asset::RenderAssetUsages;
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
};
use bevy_prism::prelude::*;

/// Lâminas: uma grade 1000×1000 com jitter.
const GRID: u32 = 1000;
const N: u32 = GRID * GRID;
/// Lado do campo (m).
const SIDE: f32 = 64.0;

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
    args: GpuBuffer<u32>,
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
    args: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[view]
    view: ViewBinding,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grass/audit.wesl")]
struct AuditGrass {
    #[storage(read)]
    visible: GpuBuffer<Blade>,
    #[storage(read)]
    args: GpuBuffer<u32>,
    #[storage(read_write, atomic)]
    stats: GpuBuffer<u32>,
    #[view]
    view: ViewBinding,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/grass.wesl",
    cull = None,
    double_sided = true,
    prepass = false,
    shadows = false,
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
    /// O buffer compactado pelo culling (o mesmo do `GpuInstances`).
    #[storage(read)]
    blades: GpuBuffer<Blade>,
}

#[derive(Resource)]
struct Bufs {
    args: GpuBuffer<u32>,
    stats: GpuBuffer<u32>,
}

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
    App::new()
        .add_plugins((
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
        .init_resource::<SceneClock>()
        .add_systems(Startup, setup)
        .add_systems(Update, (tick, fly, verify).chain())
        .run()
}

const SKY: Color = Color::srgb(0.62, 0.72, 0.84);

/// Altura do terreno (a mesma fórmula em `shaders/grass/seed.wesl`).
fn terrain_height(x: f32, z: f32) -> f32 {
    1.6 * (x * 0.045 + 1.3).sin() * (z * 0.05 + 0.4).sin()
        + 0.7 * (x * 0.11 - z * 0.07).sin()
        + 0.25 * (x * 0.31 + z * 0.23).sin()
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut grass: ResMut<Assets<Grass>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let all = gpu.buffer_uninit::<Blade>(u64::from(N));
    let visible = gpu.buffer_uninit::<Blade>(u64::from(N));
    let args = gpu.buffer(vec![0u32; 5]); // DrawIndexedIndirectArgs: o culling escreve args[1]
    let stats = gpu.buffer(vec![0u32; 2]); // [lâminas fora do frustum, eco do vento]

    commands.spawn((
        SeedGrass { all: all.clone(), side: SIDE },
        Dispatch::per_element(&all),
        RunOnce,
    ));
    commands.spawn((
        CullReset { args: args.clone(), stats: stats.clone() },
        Dispatch::workgroups(UVec3::ONE),
        GpuStage::FrameStart,
    ));
    commands.spawn((
        CullGrass {
            all: all.clone(),
            visible: visible.clone(),
            args: args.clone(),
            stats: stats.clone(),
            view: ViewBinding,
        },
        Dispatch::per_element(&all),
        GpuStage::BeforePrepass,
    ));
    commands.spawn((
        AuditGrass {
            visible: visible.clone(),
            args: args.clone(),
            stats: stats.clone(),
            view: ViewBinding,
        },
        Dispatch::per_element(&visible),
        GpuStage::BeforePrepass,
    ));
    commands.spawn(CpuMirror::new(&args));
    commands.spawn(CpuMirror::new(&stats));

    let material = grass.add(Grass {
        base: LinearRgba::rgb(0.012, 0.035, 0.006),
        tip: LinearRgba::rgb(0.16, 0.32, 0.035),
        dry: LinearRgba::rgb(0.32, 0.27, 0.08),
        blades: visible.clone(),
    });
    commands.spawn((
        Mesh3d(meshes.add(blade_mesh())),
        GpuInstances::indirect(&visible, &args),
        InstancedMaterial::new(material),
    ));
    commands.insert_resource(Bufs { args, stats });

    commands.spawn((
        Mesh3d(meshes.add(terrain_mesh())),
        MeshMaterial3d(standard.add(StandardMaterial {
            base_color: Color::srgb(0.26, 0.33, 0.1), // de longe, o mesmo tom da grama
            perceptual_roughness: 1.0,
            reflectance: 0.2,
            ..default()
        })),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 25_000.0,
            color: Color::srgb(1.0, 0.85, 0.65),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-10.0, 4.0, -20.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 90.0, ..default() }.build(),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Projection::Perspective(PerspectiveProjection { fov: 55f32.to_radians(), ..default() }),
        Transform::from_xyz(0.0, 3.0, 14.0).looking_at(Vec3::ZERO, Vec3::Y),
        DistanceFog {
            color: SKY,
            directional_light_color: Color::NONE,
            directional_light_exponent: 8.0,
            falloff: FogFalloff::Linear { start: 16.0, end: 75.0 },
        },
    ));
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

/// Câmera em órbita lenta a ~2,4 m do chão, olhando para o centro do campo.
fn fly(clock: Res<SceneClock>, mut camera: Single<&mut Transform, With<ExampleCaptureCamera>>) {
    let a = clock.t * std::f32::consts::TAU / 70.0;
    let p = Vec2::new(a.cos(), a.sin()) * 15.0;
    let eye = Vec3::new(p.x, terrain_height(p.x, p.y) + 2.4, p.y);
    let target = Vec3::new(-p.x * 0.4, terrain_height(-p.x * 0.4, -p.y * 0.4) + 0.4, -p.y * 0.4);
    **camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
}

const SHOT_CALM: u32 = 110;
const SHOT_WINDY: u32 = 150;
const SHOT_CALM2: u32 = 190;

#[derive(Default)]
struct Seen {
    frame: u32,
    counts: Vec<u32>,
    max_outside: u32,
    /// Ventos postos pela CPU nos últimos frames.
    winds: Vec<f32>,
    echo_ok: u32,
    echo_bad: u32,
    pixels: Option<(f32, f32, f32)>,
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

#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    verifying: Res<Verifying>,
    mut clock: ResMut<SceneClock>,
    weather: Res<Weather>,
    mut caps: ResMut<ExampleCaptures>,
    bufs: Res<Bufs>,
    mirrors: Query<&CpuMirror<u32>>,
    graph: Res<PrismGraph>,
    lag: Res<bevy_prism::material::consumer::MaterialGraphReport>,
    mut window: Single<&mut Window>,
    mut check: ResMut<ExampleCheck>,
    mut s: Local<Seen>,
) {
    s.frame += 1;
    s.winds.push(weather.wind_strength);
    if s.winds.len() > 8 {
        s.winds.remove(0);
    }
    let read = |b: &GpuBuffer<u32>| {
        mirrors.iter().find(|m| m.buffer() == b)?.latest().map(<[u32]>::to_vec)
    };
    let (Some(args), Some(stats)) = (read(&bufs.args), read(&bufs.stats)) else { return };
    let count = args[1];
    if count > 0 {
        s.counts.push(count);
        s.max_outside = s.max_outside.max(stats[0]);
        let echo = f32::from_bits(stats[1]);
        if s.winds.iter().any(|w| (w - echo).abs() < 1e-6) {
            s.echo_ok += 1;
        } else {
            s.echo_bad += 1;
        }
    }
    window.title = format!("Prism grass: {count} de {N} lâminas visíveis");

    if verifying.0 {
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
                clock.paused = false;
                clock.wind_override = None;
            }
            _ => {}
        }
        if s.pixels.is_none()
            && let (Some(a), Some(b), Some(c)) =
                (caps.get("calm"), caps.get("windy"), caps.get("calm2"))
        {
            let center = Vec2::new(a.width() as f32 * 0.5, a.height() as f32 * 0.8);
            let g = mean_color(a, center, a.width() as f32 * 0.05);
            let green = g.green - 0.5 * (g.red + g.blue);
            s.pixels = Some((lower_half_diff(a, b), lower_half_diff(a, c), green));
        }
    }

    let distinct = {
        let mut v = s.counts.clone();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    let (min, max) =
        (s.counts.iter().copied().min().unwrap_or(0), s.counts.iter().copied().max().unwrap_or(0));
    let (pix_ok, pix) = match s.pixels {
        Some((wind, same, green)) => (
            wind > 4.0 * same.max(1e-4) && wind > 0.01 && green > 0.005,
            format!(
                "; capturas: vento 0→1,2 muda {wind:.4}, 0→0 muda {same:.5}, verde do primeiro \
                 plano {green:+.3}"
            ),
        ),
        None => (!verifying.0, String::new()),
    };
    let ok = s.counts.len() >= 30
        && min > N / 50
        && max < N
        && distinct >= 5
        && s.max_outside == 0
        && s.echo_bad == 0
        && s.echo_ok > 0
        && lag.lagging.is_empty()
        && !graph.has_errors()
        && pix_ok;
    check.set(
        ok,
        format!(
            "{} frames: visíveis {min}..{max} de {N} ({distinct} contagens); fora do frustum: \
             {}; eco do vento no kernel: {} ok, {} errado; materiais atrasados: {}{pix}",
            s.counts.len(),
            s.max_outside,
            s.echo_ok,
            s.echo_bad,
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
