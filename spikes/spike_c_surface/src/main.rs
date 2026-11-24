//! Spike C — `surface()` → template gerado que chama o PBR do Bevy 0.20.
//!
//! Uso (a partir de `spikes/`):
//!   cargo run -p spike_c_surface -- <modo>
//! modos: forward (default; DepthPrepass+NormalPrepass+SSAO, MSAA off), msaa (MSAA 4, sem prepass),
//!        deferred, oit, masked, vertex
//!
//! Para cada modo renderiza a MESMA cena com variantes de material das esferas:
//!   std    = StandardMaterial (referência)
//!   custom = Material próprio com o template gerado + surface() do utilizador
//!   ext    = ExtendedMaterial<StandardMaterial, PrismExt> com o MESMO template
//!   control= custom sem projetar sombra (prova que a comparação é sensível a sombras)
//! e compara pixel a pixel cada variante contra `std`.

use bevy::{
    asset::{uuid_handle, RenderAssetUsages},
    camera::RenderTarget,
    core_pipeline::{
        oit::OrderIndependentTransparencySettings,
        prepass::{DeferredPrepass, DepthPrepass, NormalPrepass},
    },
    image::ImageSampler,
    light::NotShadowCaster,
    mesh::{MeshVertexBufferLayoutRef, VertexAttributeValues},
    pbr::{
        DefaultOpaqueRendererMethod, ExtendedMaterial, MaterialExtension, MaterialExtensionKey,
        MaterialExtensionPipeline, MaterialPipeline, MaterialPipelineKey, MeshPipelineKey,
        ScreenSpaceAmbientOcclusion, StandardMaterialFlags,
    },
    material::OpaqueRendererMethod,
    prelude::*,
    render::{
        render_resource::{
            AsBindGroup, Face, Extent3d, RenderPipelineDescriptor, ShaderType,
            SpecializedMeshPipelineError, TextureDimension, TextureFormat,
        },
        view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
    },
    shader::{ShaderDefVal, ShaderRef},
    window::WindowResolution,
};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// "Codegen": módulos WESL gerados, registados em memória.
// ---------------------------------------------------------------------------
const VERTEX: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f000001");
const FRAGMENT: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f000002");
const PREPASS: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f000003");
const LIB_SURFACE: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f000004");
const LIB_COMPAT: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f000005");
const GEN_PARAMS: Handle<Shader> = uuid_handle!("5e0b2d1a-1f0e-4c8a-9a51-0c1a7f000006");

fn register_generated_shaders(app: &mut App) {
    let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
    let mut put = |h: &Handle<Shader>, src: &'static str, path: &str| {
        let _ = shaders.insert(h.id(), Shader::from_wesl(src, path));
    };
    // Biblioteca estável (package `bevy_prism`) e params gerados (package `prism_generated`).
    put(&LIB_SURFACE, include_str!("gen/surface.wesl"), "embedded://bevy_prism/surface.wesl");
    put(&LIB_COMPAT, include_str!("gen/compat.wesl"), "embedded://bevy_prism/compat.wesl");
    put(&GEN_PARAMS, include_str!("gen/ref_mat_params.wesl"), "embedded://prism_generated/ref_mat.wesl");
    // Templates: caminho "de asset" (origem absoluta) para poderem importar package::materials::*.
    put(&VERTEX, include_str!("gen/ref_mat_vertex.wesl"), "prism_gen/ref_mat_vertex.wesl");
    put(&FRAGMENT, include_str!("gen/ref_mat_fragment.wesl"), "prism_gen/ref_mat_fragment.wesl");
    put(&PREPASS, include_str!("gen/ref_mat_prepass.wesl"), "prism_gen/ref_mat_prepass.wesl");
}

/// O módulo do utilizador é um asset normal; o Prism tem de o carregar explicitamente
/// (um shader em memória não dispara o load das suas dependências de asset).
#[derive(Resource)]
struct UserModule(#[allow(dead_code)] Handle<Shader>);

// ---------------------------------------------------------------------------
// Params gerados (espelho de prism_generated::ref_mat::RefMatParams)
// ---------------------------------------------------------------------------
#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct RefMatParams {
    base_color: Vec4,
    emissive: Vec4,
    metallic: f32,
    roughness: f32,
    reflectance: f32,
    alpha_cutoff: f32,
    flags: u32,
    mode: u32,
}

impl RefMatParams {
    fn from_standard(m: &StandardMaterial, mode: u32) -> Self {
        let mut flags = StandardMaterialFlags::empty();
        if m.fog_enabled {
            flags |= StandardMaterialFlags::FOG_ENABLED;
        }
        if m.double_sided {
            flags |= StandardMaterialFlags::DOUBLE_SIDED;
        }
        let mut alpha_cutoff = 0.5;
        flags |= match m.alpha_mode {
            AlphaMode::Opaque => StandardMaterialFlags::ALPHA_MODE_OPAQUE,
            AlphaMode::Mask(c) => {
                alpha_cutoff = c;
                StandardMaterialFlags::ALPHA_MODE_MASK
            }
            AlphaMode::Blend => StandardMaterialFlags::ALPHA_MODE_BLEND,
            AlphaMode::Premultiplied => StandardMaterialFlags::ALPHA_MODE_PREMULTIPLIED,
            AlphaMode::Add => StandardMaterialFlags::ALPHA_MODE_ADD,
            AlphaMode::Multiply => StandardMaterialFlags::ALPHA_MODE_MULTIPLY,
            AlphaMode::AlphaToCoverage => StandardMaterialFlags::ALPHA_MODE_ALPHA_TO_COVERAGE,
        };
        let mut emissive = m.emissive.to_vec4();
        emissive.w = m.emissive_exposure_weight;
        Self {
            base_color: LinearRgba::from(m.base_color).to_vec4(),
            emissive,
            metallic: m.metallic,
            roughness: m.perceptual_roughness,
            reflectance: m.reflectance,
            alpha_cutoff,
            flags: flags.bits(),
            mode,
        }
    }
}

fn has_def(defs: &[ShaderDefVal], name: &str) -> bool {
    defs.iter().any(|d| matches!(d, ShaderDefVal::Bool(n, true) if n == name))
}

/// Partilhado pelos dois backends: no prepass/shadow sem normais, injeta o atributo NORMAL
/// (location 3) para que o hook vertex() possa deslocar ao longo da normal.
fn specialize_common(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    ext: bool,
) -> Result<(), SpecializedMeshPipelineError> {
    let vdefs = &descriptor.vertex.shader_defs;
    if has_def(vdefs, "PREPASS_PIPELINE")
        && !has_def(vdefs, "NORMAL_PREPASS_OR_DEFERRED_PREPASS")
        && layout.0.contains(Mesh::ATTRIBUTE_NORMAL)
    {
        let mut attrs = vec![Mesh::ATTRIBUTE_POSITION.at_shader_location(0)];
        if layout.0.contains(Mesh::ATTRIBUTE_UV_0) {
            attrs.push(Mesh::ATTRIBUTE_UV_0.at_shader_location(1));
        }
        attrs.push(Mesh::ATTRIBUTE_NORMAL.at_shader_location(3));
        descriptor.vertex.buffers = vec![layout.0.get_layout(&attrs)?];
        descriptor.vertex.shader_defs.push("PRISM_PREPASS_NORMALS".into());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.push("PRISM_PREPASS_NORMALS".into());
        }
    }
    if ext {
        descriptor.vertex.shader_defs.push("PRISM_EXT".into());
        if let Some(f) = descriptor.fragment.as_mut() {
            f.shader_defs.push("PRISM_EXT".into());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Backend 1: Material próprio
// ---------------------------------------------------------------------------
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct SurfaceMat {
    #[uniform(0)]
    params: RefMatParams,
    alpha_mode: AlphaMode,
}

impl Material for SurfaceMat {
    fn vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn fragment_shader() -> ShaderRef {
        FRAGMENT.into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        PREPASS.into()
    }
    fn deferred_vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn deferred_fragment_shader() -> ShaderRef {
        FRAGMENT.into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        self.alpha_mode
    }
    fn opaque_render_method(&self) -> OpaqueRendererMethod {
        OpaqueRendererMethod::Auto
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // O prepass/shadow do Bevy usa PrimitiveState::default() (cull_mode = None); só o
        // StandardMaterial::specialize põe o cull em TODAS as passagens. O backend próprio
        // tem de o fazer também (sem isto, o modo `masked` mostra as faces de trás pelos buracos).
        let invert = key.mesh_key.contains(MeshPipelineKey::INVERT_CULLING);
        descriptor.primitive.cull_mode =
            if invert { Some(Face::Front) } else { Some(Face::Back) };
        specialize_common(descriptor, layout, false)
    }
}

// ---------------------------------------------------------------------------
// Backend 2: ExtendedMaterial<StandardMaterial, PrismExt>
// ---------------------------------------------------------------------------
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct PrismExt {
    #[uniform(100)]
    params: RefMatParams,
}

impl MaterialExtension for PrismExt {
    fn vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn fragment_shader() -> ShaderRef {
        FRAGMENT.into()
    }
    fn prepass_vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn prepass_fragment_shader() -> ShaderRef {
        PREPASS.into()
    }
    fn deferred_vertex_shader() -> ShaderRef {
        VERTEX.into()
    }
    fn deferred_fragment_shader() -> ShaderRef {
        FRAGMENT.into()
    }
    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        specialize_common(descriptor, layout, true)
    }
}

type ExtMat = ExtendedMaterial<StandardMaterial, PrismExt>;

// ---------------------------------------------------------------------------
// Cena / fases
// ---------------------------------------------------------------------------
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Forward,
    Msaa,
    Deferred,
    Oit,
    Masked,
    Vertex,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Variant {
    Std,
    Custom,
    Ext,
    Control,
}

#[derive(Resource)]
struct Run {
    mode: Mode,
    variants: Vec<Variant>,
    phase: usize,
    phase_start: f32,
    shot_requested: bool,
    done_at: Option<f32>,
}

#[derive(Resource, Default)]
struct Shots(BTreeMap<String, Image>);

#[derive(Component)]
struct Subject;

#[derive(Resource)]
struct SceneAssets {
    target: Handle<Image>,
    sphere: Handle<Mesh>,
    sphere_displaced: Handle<Mesh>,
    checker: Handle<Image>,
}

fn img_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/spikes/img")
}

fn main() {
    let mode = match std::env::args().nth(1).as_deref() {
        None | Some("forward") => Mode::Forward,
        Some("msaa") => Mode::Msaa,
        Some("deferred") => Mode::Deferred,
        Some("oit") => Mode::Oit,
        Some("masked") => Mode::Masked,
        Some("vertex") => Mode::Vertex,
        Some(other) => panic!("modo desconhecido: {other}"),
    };
    let variants = match mode {
        Mode::Forward | Mode::Msaa => {
            vec![Variant::Std, Variant::Custom, Variant::Ext, Variant::Control]
        }
        Mode::Vertex => vec![Variant::Std, Variant::Custom, Variant::Control],
        _ => vec![Variant::Std, Variant::Custom, Variant::Ext],
    };

    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: format!("spike_c_surface {mode:?}"),
            resolution: WindowResolution::new(320, 200),
            ..default()
        }),
        ..default()
    }))
    .add_plugins((
        MaterialPlugin::<SurfaceMat>::default(),
        MaterialPlugin::<ExtMat>::default(),
    ))
    .init_resource::<Shots>()
    .insert_resource(Run {
        mode,
        variants,
        phase: 0,
        phase_start: 0.0,
        shot_requested: false,
        done_at: None,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, drive);
    if mode == Mode::Deferred {
        app.insert_resource(DefaultOpaqueRendererMethod::deferred());
    }
    register_generated_shaders(&mut app);
    app.run();
}

fn setup(
    mut commands: Commands,
    run: Res<Run>,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut std_mats: ResMut<Assets<StandardMaterial>>,
) {
    commands.insert_resource(UserModule(asset_server.load("materials/ref_surface.wesl")));

    let sphere_mesh = Sphere::new(0.6).mesh().uv(64, 40);
    // Referência do modo `vertex`: o mesmo deslocamento aplicado no CPU (normais intactas).
    let mut displaced = sphere_mesh.clone();
    let normals: Vec<[f32; 3]> = match displaced.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(n)) => n.clone(),
        _ => unreachable!(),
    };
    if let Some(VertexAttributeValues::Float32x3(pos)) =
        displaced.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for (p, n) in pos.iter_mut().zip(&normals) {
            let d = 0.12 * (p[1] * 10.0).sin();
            p[0] += n[0] * d;
            p[1] += n[1] * d;
            p[2] += n[2] * d;
        }
    }

    // Textura 8x8 de alpha em xadrez (referência do modo `masked`).
    let mut texels = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8u32 {
        for x in 0..8u32 {
            let a = if (x + y) & 1 == 1 { 0 } else { 255 };
            texels.extend_from_slice(&[255, 255, 255, a]);
        }
    }
    let mut checker = Image::new(
        Extent3d { width: 8, height: 8, depth_or_array_layers: 1 },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    checker.sampler = ImageSampler::nearest();

    // Render offscreen com tamanho fixo (a janela pode ser redimensionada pelo SO).
    let target = images.add(Image::new_target_texture(640, 400, TextureFormat::Rgba8UnormSrgb, None));
    commands.insert_resource(SceneAssets {
        target: target.clone(),
        sphere: meshes.add(sphere_mesh),
        sphere_displaced: meshes.add(displaced),
        checker: images.add(checker),
    });

    // Chão (StandardMaterial sempre) — recebe sombras.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(12.0, 12.0))),
        MeshMaterial3d(std_mats.add(StandardMaterial {
            base_color: Color::srgb(0.75, 0.75, 0.72),
            perceptual_roughness: 0.9,
            ..default()
        })),
    ));
    // Uma caixa atrás, para o OIT ter algo por trás.
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(5.0, 1.2, 0.3))),
        MeshMaterial3d(std_mats.add(StandardMaterial {
            base_color: Color::srgb(0.2, 0.5, 0.3),
            ..default()
        })),
        Transform::from_xyz(0.0, 0.6, -1.6),
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 6000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(3.0, 6.0, 2.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        PointLight {
            intensity: 600_000.0,
            color: Color::srgb(1.0, 0.75, 0.5),
            range: 20.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-2.5, 2.5, 1.5),
    ));

    let mut cam = commands.spawn((
        Camera3d::default(),
        RenderTarget::Image(target.into()),
        Projection::Perspective(PerspectiveProjection { fov: 0.7, ..default() }),
        Transform::from_xyz(0.0, 2.6, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
    ));
    match run.mode {
        Mode::Forward | Mode::Masked | Mode::Vertex => {
            cam.insert((
                Msaa::Off,
                DepthPrepass,
                NormalPrepass,
                ScreenSpaceAmbientOcclusion::default(),
            ));
        }
        Mode::Msaa => {
            cam.insert(Msaa::Sample4);
        }
        Mode::Deferred => {
            cam.insert((Msaa::Off, DepthPrepass, DeferredPrepass));
        }
        Mode::Oit => {
            cam.insert((Msaa::Off, OrderIndependentTransparencySettings::default()));
        }
    }
}

/// Definições "StandardMaterial" das três esferas (o surface() tem de as reproduzir).
fn sphere_defs(mode: Mode, checker: &Handle<Image>) -> Vec<(Vec3, StandardMaterial)> {
    let alpha_mode = match mode {
        Mode::Oit => AlphaMode::Blend,
        Mode::Masked => AlphaMode::Mask(0.5),
        _ => AlphaMode::Opaque,
    };
    let a = if mode == Mode::Oit { 0.55 } else { 1.0 };
    let tex = (mode == Mode::Masked).then(|| checker.clone());
    vec![
        (
            Vec3::new(-1.5, 0.6, 0.0),
            StandardMaterial {
                base_color: Color::srgba(0.8, 0.1, 0.08, a),
                perceptual_roughness: 0.5,
                metallic: 0.0,
                alpha_mode,
                base_color_texture: tex.clone(),
                ..default()
            },
        ),
        (
            Vec3::new(0.0, 0.6, 0.6),
            StandardMaterial {
                base_color: Color::srgba(1.0, 0.78, 0.34, a),
                perceptual_roughness: 0.3,
                metallic: 1.0,
                alpha_mode,
                base_color_texture: tex.clone(),
                ..default()
            },
        ),
        (
            Vec3::new(1.5, 0.6, 0.0),
            StandardMaterial {
                base_color: Color::srgba(0.1, 0.25, 0.85, a),
                perceptual_roughness: 0.8,
                reflectance: 0.3,
                emissive: LinearRgba::rgb(0.0, 0.05, 0.2),
                alpha_mode,
                base_color_texture: tex,
                ..default()
            },
        ),
    ]
}

#[allow(clippy::too_many_arguments)]
fn spawn_variant(
    commands: &mut Commands,
    mode: Mode,
    variant: Variant,
    sa: &SceneAssets,
    std_mats: &mut Assets<StandardMaterial>,
    surf_mats: &mut Assets<SurfaceMat>,
    ext_mats: &mut Assets<ExtMat>,
) {
    let user_mode = match mode {
        Mode::Masked => 1,
        Mode::Vertex => 2,
        _ => 0,
    };
    for (pos, m) in sphere_defs(mode, &sa.checker) {
        let tf = Transform::from_translation(pos);
        let params = RefMatParams::from_standard(&m, user_mode);
        match variant {
            Variant::Std => {
                let mesh = if mode == Mode::Vertex { sa.sphere_displaced.clone() } else { sa.sphere.clone() };
                commands.spawn((Subject, Mesh3d(mesh), MeshMaterial3d(std_mats.add(m)), tf));
            }
            Variant::Custom | Variant::Control => {
                let mut e = commands.spawn((
                    Subject,
                    Mesh3d(sa.sphere.clone()),
                    MeshMaterial3d(surf_mats.add(SurfaceMat { params, alpha_mode: m.alpha_mode })),
                    tf,
                ));
                if variant == Variant::Control {
                    e.insert(NotShadowCaster);
                }
            }
            Variant::Ext => {
                let mut base = m.clone();
                base.base_color_texture = None;
                commands.spawn((
                    Subject,
                    Mesh3d(sa.sphere.clone()),
                    MeshMaterial3d(ext_mats.add(ExtendedMaterial { base, extension: PrismExt { params } })),
                    tf,
                ));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    time: Res<Time>,
    mut run: ResMut<Run>,
    sa: Res<SceneAssets>,
    shots: Res<Shots>,
    subjects: Query<Entity, With<Subject>>,
    mut std_mats: ResMut<Assets<StandardMaterial>>,
    mut surf_mats: ResMut<Assets<SurfaceMat>>,
    mut ext_mats: ResMut<Assets<ExtMat>>,
    mut exit: MessageWriter<AppExit>,
) {
    let now = time.elapsed_secs();
    if let Some(t) = run.done_at {
        if now > t + 0.5 {
            exit.write(AppExit::Success);
        }
        return;
    }
    let mode = run.mode;
    let phase = run.phase;
    let Some(&variant) = run.variants.get(phase) else {
        // Todas as capturas chegaram?
        if shots.0.len() == run.variants.len() {
            report(mode, &run.variants, &shots);
            run.done_at = Some(now);
        } else if now - run.phase_start > 10.0 {
            panic!("screenshots em falta");
        }
        return;
    };
    let label = format!("{mode:?}_{variant:?}").to_lowercase();
    if run.phase_start == 0.0 || (run.shot_requested && shots.0.contains_key(&label)) {
        // começar a fase seguinte
        if run.phase_start != 0.0 {
            run.phase += 1;
            run.shot_requested = false;
            if run.phase >= run.variants.len() {
                run.phase_start = now;
                return;
            }
        }
        for e in &subjects {
            commands.entity(e).despawn();
        }
        let v = run.variants[run.phase];
        spawn_variant(&mut commands, mode, v, &sa, &mut std_mats, &mut surf_mats, &mut ext_mats);
        run.phase_start = now.max(0.001);
        return;
    }
    // Espera pela compilação assíncrona dos pipelines (primeira fase mais longa).
    let wait = if phase == 0 { 6.0 } else { 4.0 };
    if !run.shot_requested && now - run.phase_start > wait {
        run.shot_requested = true;
        let path = img_dir().join(format!("spike_c_{label}.png"));
        let label2 = label.clone();
        commands
            .spawn(Screenshot::image(sa.target.clone()))
            .observe(save_to_disk(path))
            .observe(move |ev: On<ScreenshotCaptured>, mut shots: ResMut<Shots>| {
                shots.0.insert(label2.clone(), ev.image.clone());
            });
    }
}

fn rgba8(img: &Image) -> (u32, u32, Vec<u8>) {
    let dynimg = img.clone().try_into_dynamic().expect("screenshot -> dynamic image");
    let rgba = dynimg.to_rgba8();
    (rgba.width(), rgba.height(), rgba.into_raw())
}

fn report(mode: Mode, variants: &[Variant], shots: &Shots) {
    let reference = format!("{mode:?}_std").to_lowercase();
    let (w, h, r) = rgba8(&shots.0[&reference]);
    println!("\n=== spike_c_surface modo={mode:?} ({w}x{h}) ===");
    for v in variants.iter().filter(|v| **v != Variant::Std) {
        let label = format!("{mode:?}_{v:?}").to_lowercase();
        let (_, _, o) = rgba8(&shots.0[&label]);
        let (mut max, mut sum, mut n2, mut n8) = (0u8, 0u64, 0usize, 0usize);
        let mut diff_img = Vec::with_capacity(r.len());
        for (pr, po) in r.chunks_exact(4).zip(o.chunks_exact(4)) {
            let d = (0..3).map(|i| pr[i].abs_diff(po[i])).max().unwrap();
            max = max.max(d);
            sum += d as u64;
            n2 += (d > 2) as usize;
            n8 += (d > 8) as usize;
            let a = d.saturating_mul(16);
            diff_img.extend_from_slice(&[a, a, a, 255]);
        }
        let px = (w * h) as f64;
        let mean = sum as f64 / px;
        let expect_pass = *v != Variant::Control;
        let pass = max <= 3 && mean < 0.05;
        let verdict = match (expect_pass, pass) {
            (true, true) => "PASS",
            (true, false) => "FAIL",
            (false, false) => "PASS (controlo difere, como esperado)",
            (false, true) => "FAIL (controlo deveria diferir!)",
        };
        println!(
            "{label:>16} vs std: max_diff={max:3}/255 mean={mean:.4} px>2={n2} ({:.3}%) px>8={n8} ({:.3}%) -> {verdict}",
            100.0 * n2 as f64 / px,
            100.0 * n8 as f64 / px
        );
        if max > 0 {
            let di = Image::new(
                Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                TextureDimension::D2,
                diff_img,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            );
            if let Ok(d) = di.try_into_dynamic() {
                let _ = d.save(img_dir().join(format!("spike_c_{label}_diffx16.png")));
            }
        }
    }
}
