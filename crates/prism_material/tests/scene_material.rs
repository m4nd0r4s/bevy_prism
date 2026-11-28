//! `bevy_prism::scene` nos backends de material e de pós (Fase 5 §3.1/§3.5, prism-0cz.3).
//!
//! - `scene_probe_*`: um material de sonda escrito à mão (como o `surface_reference.rs`, com um
//!   `storage` de escrita que o derive não permite) grava, no centro de cada célula 16×16 da
//!   tela, o que `bevy_prism::scene` devolve; a CPU refaz o raio de cada pixel contra os
//!   triângulos das meshes da cena (as mesmas que o prepass desenhou) e compara: depth linear e
//!   posição no mundo ≤ 1e-4 m (fora dos ângulos rasantes, |n·v| ≥ 0,5, onde o snapping de
//!   vértices do rasterizador passa disso; em todas as células, a distância ao plano tangente
//!   ≤ 1e-4 m), normal ≤ um passo de 10 bits (2/1023, o formato do prepass), motion de um plano
//!   movido ≤ 1e-4 (uv/frame), `screen_uv` e `fragment_depth_linear`; sem prepass, os fallbacks.
//! - `scene_post_probe_*`: a mesma sonda como `PostProcessMaterial` (escrito à mão, com o
//!   `storage` de escrita) com `reads(depth, normal, motion)`: as mesmas tolerâncias, mais
//!   `has_color()` e `color(uv)` = a imagem de origem; sem `reads(..)`, os fallbacks.
//! - `scene_color_water`: água `#[material(reads_scene_color)]` com `ScreenSpaceTransmission`
//!   mostra as esferas distorcidas (golden exato) e o controle sem o componente difere.
//!
//!   cargo test -p prism_material --test scene_material

use bevy::camera::CameraProjection;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use prism_bevy_compat::material::{
    AsBindGroup, Material, MaterialPipeline, MaterialPipelineKey, MaterialPlugin,
    MeshVertexBufferLayoutRef, OpaqueRendererMethod, RenderPipelineDescriptor, ShaderRef,
    ShaderType, SpecializedMeshPipelineError, StandardMaterialFlags,
};
use prism_bevy_compat::post::{PostDescriptor, PostEffect, PostEffectPlugin, PostReads, PostStage};
use prism_bevy_compat::render::ShaderBuffer;
use prism_gpu::GpuBuffer;
use prism_material::PrismMaterialPlugin;
use prism_material::codegen::{SurfaceShaders, SurfaceTemplateSpec, SurfaceTemplatesAppExt};
use prism_material::post::{PostProcessMaterialAppExt, PostTemplateSpec, post_shader_handle};
use prism_material::prelude::*;
use prism_material::specialize::{SurfaceRenderState, specialize_surface};
use prism_shader::GeneratedModulesAppExt;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Tolerance, prism_test, row_materials,
};

// ---------------------------------------------------------------------------
// Sonda (escrita à mão)
// ---------------------------------------------------------------------------

const SIZE: u32 = 256;
const GRID: u32 = 16;
const CELLS: u32 = SIZE / GRID;

const GEN_MODULE: &str = "// GERADO (à mão no teste) — prism_generated::scene_probe
struct ProbeParams {
    grid: u32,
    cells: u32,
    alpha_cutoff: f32,
    flags: u32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: ProbeParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read_write> probes: array<vec4<f32>>;
";

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct ProbeParams {
    grid: u32,
    cells: u32,
    alpha_cutoff: f32,
    flags: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ProbeKey {
    state: SurfaceRenderState,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(ProbeKey)]
struct Probe {
    #[uniform(0)]
    params: ProbeParams,
    #[storage(1, visibility(fragment))]
    probes: Handle<ShaderBuffer>,
}

impl From<&Probe> for ProbeKey {
    fn from(_: &Probe) -> Self {
        ProbeKey {
            state: SurfaceRenderState::default(),
        }
    }
}

impl Material for Probe {
    fn vertex_shader() -> ShaderRef {
        SurfaceShaders::of("scene_probe").vertex.into()
    }
    fn fragment_shader() -> ShaderRef {
        SurfaceShaders::of("scene_probe").fragment.into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Blend
    }
    fn opaque_render_method(&self) -> OpaqueRendererMethod {
        OpaqueRendererMethod::Forward
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        specialize_surface(descriptor, key.mesh_key, key.bind_group_data.state);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Sonda no backend de pós (escrita à mão: o derive não deixa um pós escrever `storage`)
// ---------------------------------------------------------------------------

const POST_GEN_MODULE: &str = "// GERADO (à mão no teste) — prism_generated::scene_post_probe
struct PostProbeParams {
    grid: u32,
    cells: u32,
    post_weight: f32,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: PostProbeParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read_write> probes: array<vec4<f32>>;
";

#[derive(Clone, Copy, Debug, Default, ShaderType)]
struct PostProbeParams {
    grid: u32,
    cells: u32,
    post_weight: f32,
}

#[derive(AsBindGroup)]
struct PostProbeBindings {
    #[uniform(0)]
    params: PostProbeParams,
    #[storage(1, visibility(fragment))]
    probes: Handle<ShaderBuffer>,
}

/// A sonda como pós; `READS` liga `reads(depth, normal, motion)` (sem: os fallbacks).
#[derive(Component, Clone)]
struct PostProbe<const READS: bool> {
    probes: Handle<ShaderBuffer>,
}

impl<const READS: bool> PostEffect for PostProbe<READS> {
    type Bindings = PostProbeBindings;
    type Key = ();
    fn descriptor() -> PostDescriptor {
        let name = if READS {
            "scene_post_probe"
        } else {
            "scene_post_probe_none"
        };
        PostDescriptor {
            name,
            stage: PostStage::BeforeTonemap,
            core: default(),
            reads: PostReads {
                depth: READS,
                normal: READS,
                motion: READS,
            },
            fragment: post_shader_handle(name),
        }
    }
    fn key(&self) {}
    fn shader_defs(_: &()) -> Vec<prism_bevy_compat::material::ShaderDefVal> {
        Vec::new()
    }
    fn as_bindings(&self, weight: f32) -> PostProbeBindings {
        PostProbeBindings {
            params: PostProbeParams {
                grid: GRID,
                cells: CELLS,
                post_weight: weight,
            },
            probes: self.probes.clone(),
        }
    }
}

/// Onde a sonda roda.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    /// Quad com o material de sonda.
    Material,
    /// `PostProcessMaterial` na câmera; `reads` = depth + normal + motion.
    Post { reads: bool },
}

/// Água que lê a cor da cena (derive).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(
    shader = "materials/scene_water.wesl",
    model = Unlit,
    reads_scene_color,
    prepass = false,
    shadows = false
)]
struct SceneWater {
    #[param]
    tint: LinearRgba,
    #[param]
    fallback: LinearRgba,
    #[param]
    distortion: f32,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins((PrismMaterialPlugin, MaterialPlugin::<Probe>::default()))
        .register_wesl_module("prism_generated::scene_probe", GEN_MODULE)
        .add_surface_templates(&SurfaceTemplateSpec::new(
            "scene_probe",
            "materials/scene_probe.wesl",
        ))
        .add_surface_material::<SceneWater>()
        .register_wesl_module("prism_generated::scene_post_probe", POST_GEN_MODULE)
        .add_plugins((
            PostEffectPlugin::<PostProbe<true>>::default(),
            PostEffectPlugin::<PostProbe<false>>::default(),
        ));
    for name in ["scene_post_probe", "scene_post_probe_none"] {
        let mut spec = PostTemplateSpec::new(name, "post/scene_probe.wesl");
        spec.gen_module = "prism_generated::scene_post_probe".into();
        gpu.app().add_post_templates(&spec);
    }
}

/// Plano de fundo que desliza no próprio plano (x += `STEP` por frame): os pixels cobertos não
/// mudam, só o motion vector.
#[derive(Component)]
struct Slide;

const STEP: f32 = 0.01;

fn slide(mut q: Query<&mut Transform, With<Slide>>) {
    for mut t in &mut q {
        t.translation.x += STEP;
    }
}

/// O que a sonda gravou numa célula.
#[derive(Clone, Copy, Debug)]
struct Cell {
    px: Vec2,
    depth: f32,
    world: Vec3,
    normal: Vec3,
    flags: u32,
    motion: Vec2,
    uv: Vec2,
    frag_depth: f32,
    raw: f32,
    color_delta: f32,
}

/// Triângulos (mundo) de uma mesh, com as normais (mundo) dos vértices.
struct Tris {
    slide: bool,
    tris: Vec<[(Vec3, Vec3); 3]>,
}

fn triangles(mesh: &Mesh, t: &GlobalTransform, slide: bool) -> Tris {
    let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("mesh sem posições");
    };
    let Some(VertexAttributeValues::Float32x3(nor)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else {
        panic!("mesh sem normais");
    };
    let m = t.affine();
    let nm = Mat3::from(m.matrix3).inverse().transpose();
    let v = |i: usize| {
        (
            m.transform_point3(Vec3::from(pos[i])),
            (nm * Vec3::from(nor[i])).normalize(),
        )
    };
    let idx: Vec<usize> = match mesh.indices() {
        Some(Indices::U32(i)) => i.iter().map(|&x| x as usize).collect(),
        Some(Indices::U16(i)) => i.iter().map(|&x| x as usize).collect(),
        None => (0..pos.len()).collect(),
    };
    Tris {
        slide,
        tris: idx.chunks(3).map(|c| [v(c[0]), v(c[1]), v(c[2])]).collect(),
    }
}

/// Möller–Trumbore: (t, normal interpolada).
fn hit(o: Vec3, d: Vec3, tri: &[(Vec3, Vec3); 3]) -> Option<(f32, Vec3)> {
    let (a, b, c) = (tri[0].0, tri[1].0, tri[2].0);
    let (e1, e2) = (b - a, c - a);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let s = o - a;
    let u = s.dot(p) * inv;
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if u < -1e-6 || v < -1e-6 || u + v > 1.0 + 1e-6 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 0.0).then(|| {
        let n = tri[0].1 * (1.0 - u - v) + tri[1].1 * u + tri[2].1 * v;
        (t, n.normalize())
    })
}

/// O que a CPU espera num pixel: (ponto, normal, desliza?) da primeira superfície.
fn raycast(o: Vec3, d: Vec3, meshes: &[Tris]) -> Option<(Vec3, Vec3, bool)> {
    let mut best: Option<(f32, Vec3, bool)> = None;
    for m in meshes {
        for tri in &m.tris {
            if let Some((t, n)) = hit(o, d, tri)
                && best.is_none_or(|b| t < b.0)
            {
                best = Some((t, n, m.slide));
            }
        }
    }
    best.map(|(t, n, s)| (o + d * t, n, s))
}

struct ProbeRun {
    cells: Vec<Cell>,
    meshes: Vec<Tris>,
    clip_from_world: Mat4,
    world_from_clip: Mat4,
    view_from_world: Mat4,
    camera: Vec3,
}

fn run_probe(gpu: &mut GpuTestContext, prepass: PrepassSet, backend: Backend) -> ProbeRun {
    let out: GpuBuffer<Vec4> = gpu.buffer_uninit((CELLS * CELLS * 4) as u64);
    let mut settings = PreviewSettings {
        prepass,
        ..default()
    };
    let handle = out.handle().clone();
    match backend {
        Backend::Material => {}
        Backend::Post { reads: true } => {
            settings = settings.post(PostProbe::<true> {
                probes: handle.clone(),
            });
        }
        Backend::Post { reads: false } => {
            settings = settings.post(PostProbe::<false> {
                probes: handle.clone(),
            });
        }
    }
    let (_, run) = gpu.render_preview_probe(
        PreviewScene::SpheresRow,
        &settings,
        |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
            }
            // Fundo que desliza (cobre o céu acima do chão).
            let (plane, plane_mat) = (
                world
                    .resource_mut::<Assets<Mesh>>()
                    .add(Rectangle::new(80.0, 40.0)),
                world
                    .resource_mut::<Assets<StandardMaterial>>()
                    .add(StandardMaterial::from_color(Color::srgb(0.3, 0.3, 0.4))),
            );
            world.spawn((
                Mesh3d(plane),
                MeshMaterial3d(plane_mat),
                Transform::from_xyz(0.0, 0.0, -4.0),
                Slide,
                NotShadowCaster,
                NotShadowReceiver,
            ));
            if backend == Backend::Material {
                // A sonda: um quad a 0,5 m da câmera, cobrindo a vista.
                let cam = Transform::from_xyz(0.0, 2.6, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
                let quad = world
                    .resource_mut::<Assets<Mesh>>()
                    .add(Rectangle::new(1.0, 1.0));
                let flags = StandardMaterialFlags::UNLIT | StandardMaterialFlags::ALPHA_MODE_BLEND;
                let probe = world.resource_mut::<Assets<Probe>>().add(Probe {
                    params: ProbeParams {
                        grid: GRID,
                        cells: CELLS,
                        alpha_cutoff: 0.5,
                        flags: flags.bits(),
                    },
                    probes: handle,
                });
                world.spawn((
                    Mesh3d(quad),
                    MeshMaterial3d(probe),
                    cam * Transform::from_xyz(0.0, 0.0, -0.5),
                    NotShadowCaster,
                ));
            }
        },
        |gpu| {
            let w = gpu.world_mut();
            let (cam_t, proj) = w
                .query_filtered::<(&GlobalTransform, &Projection), With<Camera3d>>()
                .single(w)
                .map(|(t, p)| (*t, p.clone()))
                .unwrap();
            let Projection::Perspective(p) = proj else {
                panic!("câmera do preview sem perspectiva");
            };
            let clip_from_view = p.get_clip_from_view();
            let world_from_view = cam_t.to_matrix();
            let view_from_world = world_from_view.inverse();
            let clip_from_world = clip_from_view * view_from_world;
            let mut meshes = Vec::new();
            let mut q = w.query_filtered::<(&Mesh3d, &GlobalTransform, Has<Slide>), Without<MeshMaterial3d<Probe>>>();
            let entries: Vec<_> = q.iter(w).map(|(m, t, s)| (m.0.clone(), *t, s)).collect();
            let assets = w.resource::<Assets<Mesh>>();
            for (m, t, s) in entries {
                meshes.push(triangles(assets.get(&m).expect("mesh"), &t, s));
            }
            let raw = gpu.read(&out);
            let cells = (0..CELLS * CELLS)
                .map(|i| {
                    let k = (i * 4) as usize;
                    let (a, b, c, d) = (raw[k], raw[k + 1], raw[k + 2], raw[k + 3]);
                    Cell {
                        px: Vec2::new(
                            ((i % CELLS) * GRID + GRID / 2) as f32 + 0.5,
                            ((i / CELLS) * GRID + GRID / 2) as f32 + 0.5,
                        ),
                        depth: a.x,
                        world: a.yzw(),
                        normal: b.xyz(),
                        flags: b.w as u32,
                        motion: c.xy(),
                        uv: c.zw(),
                        frag_depth: d.x,
                        raw: d.y,
                        color_delta: d.z,
                    }
                })
                .collect();
            ProbeRun {
                cells,
                meshes,
                clip_from_world,
                world_from_clip: clip_from_world.inverse(),
                view_from_world,
                camera: cam_t.translation(),
            }
        },
    );
    run
}

fn uv_of(clip_from_world: Mat4, p: Vec3) -> Vec2 {
    let c = clip_from_world * p.extend(1.0);
    let ndc = c.xy() / c.w;
    Vec2::new(ndc.x * 0.5 + 0.5, ndc.y * -0.5 + 0.5)
}

#[derive(Default, Debug)]
struct Worst {
    depth: f32,
    plane: f32,
    world: f32,
    normal: f32,
    motion: f32,
    uv: f32,
    frag_depth: f32,
}

#[prism_test]
fn scene_probe_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.app().add_systems(Update, slide);
    let run = run_probe(gpu, PrepassSet::DEPTH_NORMAL_MOTION, Backend::Material);
    check_against_cpu("scene_probe", &run, Backend::Material);
}

/// O mesmo contra a CPU no backend de pós (`PostProcessMaterial` com `reads(depth, normal,
/// motion)`): os bindings do pós no lugar do prepass do material.
#[prism_test]
fn scene_post_probe_matches_cpu(gpu: &mut GpuTestContext) {
    setup(gpu);
    gpu.app().add_systems(Update, slide);
    let backend = Backend::Post { reads: true };
    let run = run_probe(gpu, PrepassSet::DEPTH_NORMAL_MOTION, backend);
    check_against_cpu("scene_post_probe", &run, backend);
}

fn check_against_cpu(label: &str, run: &ProbeRun, backend: Backend) {
    // flags: depth | normal | motion; cor só no pós (câmera sem ScreenSpaceTransmission).
    let (flags, frag_depth) = match backend {
        Backend::Material => (0b0111, 0.5),
        Backend::Post { .. } => (0b1111, 0.0),
    };
    let mut w = Worst::default();
    let (mut sky, mut sliding, mut checked, mut grazing) = (0, 0, 0, 0);
    for c in &run.cells {
        assert_eq!(c.flags, flags, "{c:?}");
        let uv = c.px / SIZE as f32;
        w.uv = w.uv.max((c.uv - uv).abs().max_element());
        w.frag_depth = w.frag_depth.max((c.frag_depth - frag_depth).abs());
        let ndc = Vec3::new(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0);
        let dir = (run.world_from_clip.project_point3(ndc) - run.camera).normalize();
        let Some((p, n, slides)) = raycast(run.camera, dir, &run.meshes) else {
            sky += 1;
            assert!(c.depth >= 1.0e9 && c.raw == 0.0, "céu: {c:?}");
            continue;
        };
        checked += 1;
        let view_z = -run.view_from_world.transform_point3(p).z;
        // Distância do ponto da GPU ao plano tangente da superfície (vale também em ângulo
        // rasante, onde o snapping de vértices do rasterizador desloca o ponto ao longo do raio).
        w.plane = w.plane.max((c.world - p).dot(n).abs());
        if n.dot(-dir).abs() < 0.5 {
            grazing += 1;
        } else {
            w.depth = w.depth.max((c.depth - view_z).abs());
            w.world = w.world.max((c.world - p).abs().max_element());
        }
        w.normal = w.normal.max((c.normal - n).abs().max_element());
        let expected = if slides {
            sliding += 1;
            uv_of(run.clip_from_world, p) - uv_of(run.clip_from_world, p - Vec3::X * STEP)
        } else {
            Vec2::ZERO
        };
        w.motion = w.motion.max((c.motion - expected).abs().max_element());
    }
    println!(
        "{label}: {checked} células com superfície ({sliding} no plano que desliza, {grazing} \
         rasantes), {sky} céu; erros {w:?}"
    );
    assert!(checked > 150 && sliding > 20, "cena pouco coberta");
    assert!(w.depth <= 1e-4, "depth_linear: {}", w.depth);
    assert!(w.world <= 1e-4, "world_position: {}", w.world);
    assert!(
        w.plane <= 1e-4,
        "world_position (distância ao plano): {}",
        w.plane
    );
    // Um passo de 10 bits (o prepass guarda a normal em Rgb10a2: 0 nem é representável).
    assert!(w.normal <= 2.0 / 1023.0, "normal: {}", w.normal);
    assert!(w.motion <= 1e-4, "motion: {}", w.motion);
    assert!(w.uv <= 1e-6, "screen_uv: {}", w.uv);
    assert!(
        w.frag_depth <= 1e-4,
        "fragment_depth_linear: {}",
        w.frag_depth
    );
}

#[prism_test]
fn scene_probe_fallbacks_without_prepass(gpu: &mut GpuTestContext) {
    setup(gpu);
    let run = run_probe(gpu, PrepassSet::NONE, Backend::Material);
    check_fallbacks(&run, Backend::Material);
}

/// Pós sem `reads(..)` (com o prepass na câmera): as funções devolvem os fallbacks; a cor existe.
#[prism_test]
fn scene_post_probe_fallbacks_without_reads(gpu: &mut GpuTestContext) {
    setup(gpu);
    let backend = Backend::Post { reads: false };
    let run = run_probe(gpu, PrepassSet::DEPTH_NORMAL_MOTION, backend);
    check_fallbacks(&run, backend);
}

fn check_fallbacks(run: &ProbeRun, backend: Backend) {
    let (flags, frag_depth) = match backend {
        Backend::Material => (0, 0.5),
        Backend::Post { .. } => (0b1000, 0.0),
    };
    for c in &run.cells {
        assert_eq!(c.flags, flags, "{c:?}");
        assert_eq!(c.depth, 1.0e9);
        assert_eq!(c.raw, 0.0);
        assert_eq!(c.normal, Vec3::ZERO);
        assert_eq!(c.motion, Vec2::ZERO);
        // Sem depth: o ponto do raio do pixel a SCENE_DEPTH_NONE ao longo da view.
        let view_z = -run.view_from_world.transform_point3(c.world).z;
        assert!((view_z / 1.0e9 - 1.0).abs() < 1e-3, "{c:?} view_z {view_z}");
        assert!((c.frag_depth - frag_depth).abs() <= 1e-4);
        // `scene::color(in.uv)` = `in.color` no pós (0 no material: a sonda grava 0).
        assert_eq!(c.color_delta, 0.0, "{c:?}");
    }
}

// ---------------------------------------------------------------------------
// Cor da cena
// ---------------------------------------------------------------------------

fn water(gpu: &mut GpuTestContext, transmission: bool) -> prism_test::Rgba8Image {
    let s = PreviewSettings {
        transmission,
        prepass: PrepassSet {
            depth: true,
            ..PrepassSet::NONE
        },
        ..default()
    };
    gpu.render_preview_with(PreviewScene::SpheresRow, &s, |world, anchors| {
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(AlphaMode::Opaque, 1.0, None))
        {
            let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
            world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
        }
        let plane = world
            .resource_mut::<Assets<Mesh>>()
            .add(Plane3d::default().mesh().size(5.0, 3.0));
        let mat = world.resource_mut::<Assets<SceneWater>>().add(SceneWater {
            tint: LinearRgba::rgb(0.7, 0.9, 1.0),
            fallback: LinearRgba::rgb(0.05, 0.2, 0.35),
            distortion: 0.015,
        });
        world.spawn((
            Mesh3d(plane),
            MeshMaterial3d(mat),
            Transform::from_xyz(0.0, 0.75, 0.2),
            NotShadowCaster,
        ));
    })
}

#[prism_test]
fn scene_color_water(gpu: &mut GpuTestContext) {
    setup(gpu);
    let with = water(gpu, true);
    gpu.assert_golden("scene_color_water", &with, Tolerance::Exact);
    let again = water(gpu, true);
    gpu.assert_images_match("scene_color_water_repeat", &with, &again, Tolerance::Exact);
    // Controle: sem ScreenSpaceTransmission, `has_color()` é falso e a água é só o tom.
    let without = water(gpu, false);
    gpu.assert_images_differ("scene_color_water_control", &with, &without);
    // Sem a cor da cena, o centro da água é o tom de fallback (sRGB de (0,05, 0,2, 0,35)).
    let c = without.pixel(128, 150);
    let fallback = Color::LinearRgba(LinearRgba::rgb(0.05, 0.2, 0.35)).to_srgba();
    let near = |a: u8, b: f32| (a as f32 - b * 255.0).abs() <= 1.5;
    assert!(
        near(c[0], fallback.red) && near(c[1], fallback.green) && near(c[2], fallback.blue),
        "{c:?}"
    );
    // Com ela, a água mostra a esfera do meio (dourada) por baixo: não é o tom.
    let d = with.pixel(128, 150);
    assert_ne!(d[..3], c[..3]);
}
