//! Rochas com musgo (prism-aov.18): um surface material `Rock` com textura **triplanar**, o
//! musgo como `#[variant]` (pipeline próprio, só para as rochas que o têm) e a umidade **por
//! instância** (`#[instance] wetness`): todas as rochas partilham o mesmo asset de material e
//! saem no mesmo lote; cada entidade tem o seu `RockInstance { wetness }`. Uma frente de chuva
//! passa pela cena e molha as rochas uma a uma (o componente muda todo frame).
//!
//! - As texturas (albedo, normal map e musgo, 512², ladrilháveis) são pintadas uma vez por um
//!   kernel do Prism (`assets/shaders/rock_textures.wesl`).
//! - As rochas são icosferas cortadas por planos e deformadas por ruído na CPU; a "cavidade"
//!   (fendas) vai na cor do vértice e decide onde o musgo cresce.
//! - O chão usa o mesmo material com `triplanar: false` (UV da mesh): as duas variantes de cada
//!   `#[variant]` estão na tela.
//!
//! Verificação (`PRISM_EXIT_AFTER`): capturas da janela com a rocha da frente (1) com musgo,
//! (2) trocada para o material sem musgo e (3) com `wetness = 1`. O musgo tem de deixar o topo
//! mais verde, a umidade tem de escurecer a rocha, e outra rocha não pode mudar.
//!
//!   cargo run --release -p bevy_prism --example rock
//!   PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example rock   # sai e imprime PASS
//!
//! Hot reload (`docs/phase-4-design.md` §3, manual): com a feature `hot_reload` (o watcher de
//! arquivos do Bevy; a primeira compilação baixa o `notify`), edite
//! `crates/bevy_prism/assets/materials/rock.wesl` com o exemplo rodando: a rocha muda no frame
//! seguinte ao save. Um erro de sintaxe não apaga a rocha: o portão de shaders mantém a última
//! versão boa e imprime o erro com arquivo:linha.
//!
//!   BEVY_ASSET_ROOT=$PWD/crates/bevy_prism cargo run -p bevy_prism --example rock --features hot_reload
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin, mean_color,
    world_to_capture,
};
use bevy_prism::prelude::*;

const TEX: u32 = 512;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/rock.wesl")]
struct Rock {
    #[param]
    tint: LinearRgba,
    #[param]
    moss_tint: LinearRgba,
    /// Repetições da textura por metro (triplanar) ou por UV (chão).
    #[param]
    scale: f32,
    #[param(range = 0.0..=1.0, ui = "slider")]
    moss_amount: f32,
    #[texture]
    albedo: Handle<Image>,
    #[texture(normal_map)]
    normal: Option<Handle<Image>>,
    #[texture]
    moss_tex: Handle<Image>,
    /// Projeção triplanar pelo mundo (`TRIPLANAR`) ou o UV da mesh.
    #[variant]
    triplanar: bool,
    /// Musgo nas faces de cima e nas fendas (`MOSSY`).
    #[variant]
    mossy: bool,
    /// Por entidade (`RockInstance`): 0 = seca, 1 = encharcada.
    #[instance]
    wetness: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/rock_textures.wesl")]
struct PaintRock {
    #[storage_texture(write, format = "rgba8unorm")]
    albedo: GpuTexture,
    #[storage_texture(write, format = "rgba8unorm")]
    normal: GpuTexture,
    #[storage_texture(write, format = "rgba8unorm")]
    moss: GpuTexture,
    #[storage(read_write, atomic)]
    probe: GpuBuffer<u32>,
}

/// A rocha da frente, usada na verificação (fora da chuva animada).
#[derive(Component)]
struct Probe;
/// Uma rocha de referência que não pode mudar durante a verificação.
#[derive(Component)]
struct Witness;
/// Rochas molhadas pela frente de chuva (posição ao longo da frente).
#[derive(Component)]
struct Rain(f32);

#[derive(Resource)]
struct Materials {
    mossy: Handle<Rock>,
    bare: Handle<Rock>,
}

fn main() -> AppExit {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — rock".into(),
                    resolution: (1280, 720).into(),
                    resizable: false,
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
        ))
        .add_surface_material::<Rock>()
        .add_kernel::<PaintRock>()
        .insert_resource(ClearColor(Color::srgb(0.55, 0.62, 0.68)))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.75, 0.82, 1.0),
            brightness: 500.0,
            ..default()
        })
        .add_systems(Startup, setup)
        .add_systems(Update, (rain, verify))
        .run()
}

fn repeat_sampler(gpu: &mut GpuAssets, tex: &GpuTexture) {
    if let Some(mut img) = gpu.images().get_mut(&tex.0) {
        img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            ..default()
        });
    }
}

fn setup(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut rocks: ResMut<Assets<Rock>>,
) {
    let [albedo, normal, moss] =
        [0; 3].map(|_| gpu.storage_texture_2d((TEX, TEX), TextureFormat::Rgba8Unorm));
    for t in [&albedo, &normal, &moss] {
        repeat_sampler(&mut gpu, t);
    }
    let probe = gpu.buffer(vec![0u32]);
    commands.spawn((
        PaintRock {
            albedo: albedo.clone(),
            normal: normal.clone(),
            moss: moss.clone(),
            probe: probe.clone(),
        },
        Dispatch::per_pixel(&albedo),
        RunOnce,
    ));
    commands.spawn(CpuMirror::new(&probe));

    let rock = |mossy: bool, triplanar: bool, scale: f32, moss_amount: f32| Rock {
        tint: LinearRgba::rgb(1.0, 0.97, 0.92),
        moss_tint: LinearRgba::rgb(0.9, 1.0, 0.55),
        scale,
        moss_amount,
        albedo: albedo.0.clone(),
        normal: Some(normal.0.clone()),
        moss_tex: moss.0.clone(),
        triplanar,
        mossy,
        wetness: 0.0,
    };
    let mossy = rocks.add(rock(true, true, 0.55, 0.85));
    // O componente das rochas: começam secas.
    let dry = RockInstance { wetness: 0.0 };
    let bare = rocks.add(rock(false, true, 0.55, 0.0));
    let ground = rocks.add(Rock {
        tint: LinearRgba::rgb(0.5, 0.42, 0.34),
        normal: None, // sem normal map: a variante HAS_NORMAL desligada
        ..rock(true, false, 18.0, 0.95)
    });
    commands.insert_resource(Materials { mossy: mossy.clone(), bare: bare.clone() });

    // Chão: plano subdividido com relevo suave, UV da mesh (variante sem triplanar).
    commands.spawn((
        Mesh3d(meshes.add(ground_mesh())),
        MeshMaterial3d(ground),
        RockInstance { wetness: 0.15 },
    ));

    let shapes: Vec<Handle<Mesh>> = (0..4).map(|s| meshes.add(rock_mesh(s))).collect();
    // (x, z, escala, alongamento, rotação, forma, musgo)
    #[rustfmt::skip]
    let placements: [(f32, f32, f32, f32, f32, usize, bool); 13] = [
        ( 0.2,  1.6, 1.25, 1.2, 0.3, 0, true),   // a rocha da frente (Probe)
        (-3.2, -0.6, 1.7,  1.4, 1.9, 1, true),   // testemunha (Witness)
        ( 3.4, -1.4, 2.1,  1.1, 2.6, 2, true),
        (-1.3, -3.6, 2.6,  1.3, 0.9, 3, true),
        ( 1.6, -5.5, 3.0,  1.5, 4.1, 1, false),
        (-5.8, -4.6, 2.4,  1.0, 5.0, 2, true),
        ( 6.2, -4.8, 1.9,  1.6, 0.4, 0, false),
        ( 2.4,  0.2, 0.55, 1.0, 1.1, 3, true),
        (-1.6,  0.9, 0.45, 1.2, 2.2, 2, false),
        ( 4.6,  1.0, 0.6,  1.1, 3.0, 1, true),
        (-4.6,  1.3, 0.7,  1.3, 0.7, 0, true),
        ( 0.9, -1.7, 0.4,  0.9, 5.5, 2, true),
        (-2.4, -1.9, 0.5,  1.2, 4.4, 3, false),
    ];
    for (i, &(x, z, s, stretch, rot, shape, has_moss)) in placements.iter().enumerate() {
        let mut e = commands.spawn((
            Mesh3d(shapes[shape].clone()),
            MeshMaterial3d(if has_moss { mossy.clone() } else { bare.clone() }),
            dry,
            Transform::from_xyz(x, 0.0, z)
                .with_rotation(Quat::from_rotation_y(rot))
                .with_scale(Vec3::new(s * stretch, s * 0.8, s)),
        ));
        match i {
            0 => e.insert(Probe),
            1 => e.insert(Witness),
            _ => e.insert(Rain(x * 0.6 - z * 0.35)),
        };
    }

    commands.spawn((
        DirectionalLight {
            illuminance: 20_000.0,
            color: Color::srgb(1.0, 0.88, 0.72),
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-8.0, 4.5, -2.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            maximum_distance: 40.0,
            first_cascade_far_bound: 8.0,
            ..default()
        }
        .build(),
    ));
    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        Transform::from_xyz(1.0, 3.4, 8.6).looking_at(Vec3::new(0.0, 0.5, -1.6), Vec3::Y),
        DistanceFog {
            color: Color::srgb(0.55, 0.62, 0.68),
            falloff: FogFalloff::Linear { start: 14.0, end: 45.0 },
            ..default()
        },
    ));
}

/// A frente de chuva: cada rocha molha quando a frente passa e seca devagar (ciclo de 10 s).
fn rain(time: Res<Time>, mut q: Query<(&Rain, &mut RockInstance)>) {
    let front = (time.elapsed_secs() / 10.0).fract() * 14.0 - 7.0;
    for (r, mut inst) in &mut q {
        let behind = front - r.0;
        let w = if behind < 0.0 { 0.0 } else { (1.0 - behind / 6.0).clamp(0.0, 1.0) };
        if (inst.wetness - w).abs() > 1e-3 {
            inst.wetness = w;
        }
    }
}

/// Etapas da verificação, em frames.
const SHOT_MOSSY: u32 = 90;
const SHOT_BARE: u32 = 150;
const SHOT_WET: u32 = 210;

#[derive(Default)]
struct Verify {
    frame: u32,
    result: Option<(bool, String)>,
}

/// Verificação por pixel com a câmera e a luz paradas: musgo (variante), umidade (instância) e
/// isolamento (outra rocha igual). Os valores medidos vão para o `PASS`/`FAIL`.
#[allow(clippy::too_many_arguments)]
fn verify(
    mut commands: Commands,
    mut caps: ResMut<ExampleCaptures>,
    mut check: ResMut<ExampleCheck>,
    mats: Res<Materials>,
    mirror: Single<&CpuMirror<u32>>,
    camera: Single<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>,
    window: Single<&Window>,
    mut probe: Single<(&Transform, &mut MeshMaterial3d<Rock>, &mut RockInstance), With<Probe>>,
    witness: Single<&Transform, (With<Witness>, Without<Probe>)>,
    mut s: Local<Verify>,
) {
    // Só sob PRISM_EXIT_AFTER: a verificação troca o material da rocha da frente por ~2 s.
    if std::env::var_os("PRISM_EXIT_AFTER").is_none() {
        return;
    }
    s.frame += 1;
    let painted = mirror.latest().map_or(0, |p| p[0]);
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, format!("verificação em andamento (pixels pintados = {painted})"));
    match s.frame {
        SHOT_MOSSY => caps.request(&mut commands, "mossy"),
        f if f == SHOT_MOSSY + 1 => probe.1.0 = mats.bare.clone(),
        SHOT_BARE => caps.request(&mut commands, "bare"),
        f if f == SHOT_BARE + 1 => {
            probe.1.0 = mats.mossy.clone();
            probe.2.wetness = 1.0;
        }
        SHOT_WET => caps.request(&mut commands, "wet"),
        f if f == SHOT_WET + 1 => probe.2.wetness = 0.0,
        _ => {}
    }
    let (Some(a), Some(b), Some(c)) = (caps.get("mossy"), caps.get("bare"), caps.get("wet")) else {
        return;
    };
    let cam = (camera.0, camera.1);
    let at = |img: &Image, t: &Transform, up: f32| {
        let p = t.translation + Vec3::Y * t.scale.y * up;
        let px = world_to_capture(cam, &window, img, p).unwrap_or(Vec2::NAN);
        let r = img.width() as f32 * 0.012;
        mean_color(img, px, r)
    };
    let green = |c: LinearRgba| c.green - 0.5 * (c.red + c.blue);
    let luma = |c: LinearRgba| 0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue;
    let (top_mossy, top_bare) = (at(a, probe.0, 0.75), at(b, probe.0, 0.75));
    let (side_dry, side_wet) = (at(a, probe.0, 0.3), at(c, probe.0, 0.3));
    let (w_a, w_c) = (at(a, &witness, 0.5), at(c, &witness, 0.5));
    let moss_gain = green(top_mossy) - green(top_bare);
    let darken = luma(side_wet) / luma(side_dry).max(1e-4);
    let witness_diff = (luma(w_a) - luma(w_c)).abs();
    let ok = painted == TEX * TEX && moss_gain > 0.008 && darken < 0.8 && witness_diff < 0.01;
    s.result = Some((
        ok,
        format!(
            "texturas: {painted} pixels; musgo (variante): verde do topo {:+.3} → {:+.3}; \
             umidade (instância): luminância ×{darken:.2}; outra rocha: Δ {witness_diff:.4}",
            green(top_bare),
            green(top_mossy),
        ),
    ));
}

// ---- geometria (CPU) ----

fn hash(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    h as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Ruído de valor 3D em [-1, 1].
fn value3(p: Vec3, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let c = |dx, dy, dz| hash(x + dx, y + dy, z + dz, seed);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(c(0, 0, 0), c(1, 0, 0), u.x);
    let x10 = lerp(c(0, 1, 0), c(1, 1, 0), u.x);
    let x01 = lerp(c(0, 0, 1), c(1, 0, 1), u.x);
    let x11 = lerp(c(0, 1, 1), c(1, 1, 1), u.x);
    lerp(lerp(x00, x10, u.y), lerp(x01, x11, u.y), u.z)
}

fn fbm3(p: Vec3, seed: u32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += value3(p * freq, seed + o * 17) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / norm
}

/// Uma rocha: icosfera cortada por planos (faces planas), deformada por ruído e achatada em
/// baixo. A cor do vértice guarda a cavidade (0 = fenda funda, 1 = saliência).
fn rock_mesh(seed: u32) -> Mesh {
    let mut mesh = Sphere::new(1.0).mesh().ico(5).expect("icosfera");
    let Some(VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        unreachable!()
    };
    // Planos de corte (normal, distância) pseudoaleatórios.
    let planes: Vec<(Vec3, f32)> = (0..7)
        .map(|k: i32| {
            let n = Vec3::new(
                hash(k, 1, 0, seed),
                hash(k, 2, 0, seed) * 0.7 + 0.25,
                hash(k, 3, 0, seed),
            )
            .normalize();
            (n, 0.5 + 0.25 * hash(k, 4, 0, seed).abs())
        })
        .collect();
    let mut out = Vec::with_capacity(pos.len());
    let mut cavity = Vec::with_capacity(pos.len());
    for p in &pos {
        let dir = Vec3::from_array(*p).normalize();
        let big = fbm3(dir * 1.4 + seed as f32 * 3.1, seed, 3);
        let mut q = dir * (1.0 + 0.22 * big);
        for (n, d) in &planes {
            let h = q.dot(*n) - d;
            if h > 0.0 {
                q -= *n * h * 0.92;
            }
        }
        let fine = fbm3(q * 4.5, seed + 99, 4);
        let crack = 1.0 - (fbm3(q * 2.2, seed + 7, 3) * 3.0).abs().min(1.0);
        q += dir * (0.035 * fine - 0.05 * crack.powi(4));
        q.y = q.y.max(-0.35);
        out.push(q);
        cavity.push((0.6 + 1.4 * fine - 0.9 * crack.powi(4)).clamp(0.0, 1.0));
    }
    let normals = smooth_normals(&out, mesh.indices().expect("índices"));
    let colors: Vec<[f32; 4]> = cavity.iter().map(|c| [*c, *c, *c, 1.0]).collect();
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        out.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

/// Normais suaves somando as faces por posição (a icosfera duplica vértices na costura do UV).
fn smooth_normals(pos: &[Vec3], indices: &Indices) -> Vec<[f32; 3]> {
    use std::collections::HashMap;
    let key = |p: Vec3| (p * 1e4).round().as_ivec3();
    let mut acc: HashMap<IVec3, Vec3> = HashMap::new();
    let idx: Vec<usize> = indices.iter().collect();
    for t in idx.as_chunks::<3>().0 {
        let (a, b, c) = (pos[t[0]], pos[t[1]], pos[t[2]]);
        let n = (b - a).cross(c - a);
        for v in [a, b, c] {
            *acc.entry(key(v)).or_default() += n;
        }
    }
    pos.iter().map(|p| acc[&key(*p)].normalize_or(Vec3::Y).to_array()).collect()
}

/// Chão 40×40 m com relevo suave (normais recalculadas).
fn ground_mesh() -> Mesh {
    let mut mesh = Plane3d::default().mesh().size(40.0, 40.0).subdivisions(120).build();
    let Some(VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        unreachable!()
    };
    let out: Vec<Vec3> = pos
        .iter()
        .map(|p| {
            let v = Vec3::from_array(*p);
            let h = 0.25 * fbm3(v * 0.25, 5, 4) + 0.05 * fbm3(v * 1.7, 9, 3);
            Vec3::new(v.x, h - 0.08, v.z)
        })
        .collect();
    let normals = smooth_normals(&out, mesh.indices().expect("índices"));
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        out.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh
}
