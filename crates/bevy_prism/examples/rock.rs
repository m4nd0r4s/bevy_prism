//! Mossy rocks (prism-aov.18): a `Rock` surface material with a **triplanar** texture, moss as
//! a `#[variant]` (its own pipeline, only for the rocks that have it) and **per-instance**
//! wetness (`#[instance] wetness`): all rocks share the same material asset and go out in the
//! same batch; each entity has its own `RockInstance { wetness }`. A rain front sweeps through
//! the scene and wets the rocks one by one (the component changes every frame).
//!
//! - The textures (albedo, normal map and moss, 512², tileable) are painted once by a Prism
//!   kernel (`assets/shaders/rock_textures.wesl`).
//! - The rocks are icospheres cut by planes and deformed by noise on the CPU; the "cavity"
//!   (cracks) goes in the vertex color and decides where the moss grows.
//! - The ground uses the same material with `triplanar: false` (mesh UV): both variants of each
//!   `#[variant]` are on screen.
//!
//! Check (`PRISM_EXIT_AFTER`): window captures with the front rock (1) with moss, (2) switched
//! to the material without moss and (3) with `wetness = 1`. The moss must make the top greener,
//! the wetness must darken the rock, and another rock must not change.
//!
//!   cargo run --release -p bevy_prism --example rock
//!   PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example rock   # exits and prints PASS
//!
//! Hot reload (`docs/phase-4-design.md` §3, manual): with the `hot_reload` feature (Bevy's file
//! watcher; the first build downloads `notify`), edit
//! `crates/bevy_prism/assets/materials/rock.wesl` while the example runs: the rock changes on the
//! frame after the save. A syntax error does not erase the rock: the shader gate keeps the last
//! good version and prints the error with file:line.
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
    /// Texture repetitions per meter (triplanar) or per UV (ground).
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
    /// World-space triplanar projection (`TRIPLANAR`) or the mesh UV.
    #[variant]
    triplanar: bool,
    /// Moss on the upward faces and in the cracks (`MOSSY`).
    #[variant]
    mossy: bool,
    /// Per entity (`RockInstance`): 0 = dry, 1 = soaked.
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

/// The front rock, used by the check (outside the animated rain).
#[derive(Component)]
struct Probe;
/// A reference rock that must not change during the check.
#[derive(Component)]
struct Witness;
/// Rocks wetted by the rain front (position along the front).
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
    // The rocks' component: they start dry.
    let dry = RockInstance { wetness: 0.0 };
    let bare = rocks.add(rock(false, true, 0.55, 0.0));
    let ground = rocks.add(Rock {
        tint: LinearRgba::rgb(0.5, 0.42, 0.34),
        normal: None, // no normal map: the HAS_NORMAL variant off
        ..rock(true, false, 18.0, 0.95)
    });
    commands.insert_resource(Materials { mossy: mossy.clone(), bare: bare.clone() });

    // Ground: subdivided plane with gentle relief, mesh UV (non-triplanar variant).
    commands.spawn((
        Mesh3d(meshes.add(ground_mesh())),
        MeshMaterial3d(ground),
        RockInstance { wetness: 0.15 },
    ));

    let shapes: Vec<Handle<Mesh>> = (0..4).map(|s| meshes.add(rock_mesh(s))).collect();
    // (x, z, scale, stretch, rotation, shape, moss)
    #[rustfmt::skip]
    let placements: [(f32, f32, f32, f32, f32, usize, bool); 13] = [
        ( 0.2,  1.6, 1.25, 1.2, 0.3, 0, true),   // the front rock (Probe)
        (-3.2, -0.6, 1.7,  1.4, 1.9, 1, true),   // witness (Witness)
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

/// The rain front: each rock gets wet when the front passes and dries slowly (10 s cycle).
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

/// Check stages, in frames.
const SHOT_MOSSY: u32 = 90;
const SHOT_BARE: u32 = 150;
const SHOT_WET: u32 = 210;

#[derive(Default)]
struct Verify {
    frame: u32,
    result: Option<(bool, String)>,
}

/// Per-pixel check with the camera and light still: moss (variant), wetness (instance) and
/// isolation (another identical rock). The measured values go into the `PASS`/`FAIL` line.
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
    // Only under PRISM_EXIT_AFTER: the check swaps the front rock's material for ~2 s.
    if std::env::var_os("PRISM_EXIT_AFTER").is_none() {
        return;
    }
    s.frame += 1;
    let painted = mirror.latest().map_or(0, |p| p[0]);
    if let Some((ok, detail)) = &s.result {
        check.set(*ok, detail.clone());
        return;
    }
    check.set(false, format!("check in progress (painted pixels = {painted})"));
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
            "textures: {painted} pixels; moss (variant): top green {:+.3} → {:+.3}; \
             wetness (instance): luminance ×{darken:.2}; other rock: Δ {witness_diff:.4}",
            green(top_bare),
            green(top_mossy),
        ),
    ));
}

// ---- geometry (CPU) ----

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

/// 3D value noise in [-1, 1].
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

/// A rock: an icosphere cut by planes (flat faces), deformed by noise and flattened at the
/// bottom. The vertex color stores the cavity (0 = deep crack, 1 = ridge).
fn rock_mesh(seed: u32) -> Mesh {
    let mut mesh = Sphere::new(1.0).mesh().ico(5).expect("icosphere");
    let Some(VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION).cloned()
    else {
        unreachable!()
    };
    // Pseudo-random cutting planes (normal, distance).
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
    let normals = smooth_normals(&out, mesh.indices().expect("indices"));
    let colors: Vec<[f32; 4]> = cavity.iter().map(|c| [*c, *c, *c, 1.0]).collect();
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        out.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh
}

/// Smooth normals by summing faces per position (the icosphere duplicates vertices at the UV seam).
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

/// 40×40 m ground with gentle relief (recomputed normals).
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
    let normals = smooth_normals(&out, mesh.indices().expect("indices"));
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        out.iter().map(|v| v.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh
}
