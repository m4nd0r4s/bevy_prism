//! `GpuMesh` (prism-qzi.26): geometria gerada por um kernel, desenhada como `Mesh3d` comum.
//!
//! - **Diferencial:** uma grade 33×33 com altura polinomial gerada na GPU (`GridMesh`, uma vez,
//!   `RunOnce`) = a mesma grade montada na CPU, com `StandardMaterial` (main pass e sombras;
//!   depth + normal prepass + SSAO) e com um surface material (`PlainMat`, que usa a UV gerada).
//!   Controle: a mesh de reserva sem o kernel (só zeros) difere.
//! - **Realocação do mesh allocator (R9):** depois da primeira captura, 60 meshes novas com o
//!   mesmo layout fazem o slab de vértices crescer (o buffer da mesh muda, verificado no render
//!   world); a segunda captura continua igual à referência da CPU.
//!
//!   cargo test -p prism_instances --test gpu_mesh

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use prism_bevy_compat::mesh_render::mesh_vertex_location;
use prism_bevy_compat::schedule::RenderApp;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

const CELLS: u32 = 32;
const SIZE: f32 = 4.0;
const VERTS: u32 = (CELLS + 1) * (CELLS + 1);
const INDICES: u32 = CELLS * CELLS * 6;

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/grid_mesh.wesl")]
struct GridMesh {
    #[storage(write)]
    vertices: GpuBuffer<GpuMeshVertex>,
    #[storage(write)]
    indices: GpuBuffer<u32>,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/plain.wesl")]
struct PlainMat {
    #[param]
    color: Vec4,
    #[param]
    roughness: f32,
}

fn height(x: f32, z: f32) -> f32 {
    0.08 * x * x - 0.05 * z * z + 0.06 * x * z
}

/// A mesma grade do `grid_mesh.wesl`, na CPU.
fn cpu_grid() -> Mesh {
    let n = CELLS + 1;
    let (mut pos, mut nrm, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
    for j in 0..n {
        for i in 0..n {
            let (u, w) = (i as f32 / CELLS as f32, j as f32 / CELLS as f32);
            let (x, z) = (-0.5 * SIZE + SIZE * u, -0.5 * SIZE + SIZE * w);
            let (dx, dz) = (0.16 * x + 0.06 * z, -0.1 * z + 0.06 * x);
            pos.push([x, height(x, z), z]);
            nrm.push(Vec3::new(-dx, 1.0, -dz).normalize().to_array());
            uvs.push([u, w]);
        }
    }
    let mut idx = Vec::new();
    for j in 0..CELLS {
        for i in 0..CELLS {
            let v = j * n + i;
            idx.extend([v, v + n, v + 1, v + 1, v + n, v + n + 1]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(idx))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// Mesh montada na CPU.
    Cpu,
    /// `GpuMesh` escrito pelo kernel.
    Gpu,
    /// `GpuMesh` sem kernel (controle: só a reserva de zeros).
    GpuNoKernel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mat {
    Standard,
    Surface,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<PlainMat>();
    gpu.add_kernel::<GridMesh>();
}

const TRANSFORM: Transform = Transform::from_xyz(0.0, 0.55, 0.0);

/// Spawna a grade; devolve o id da mesh.
fn spawn_grid(
    world: &mut World,
    source: Source,
    mat: Mat,
    vertices: &GpuBuffer<GpuMeshVertex>,
    indices: &GpuBuffer<u32>,
) -> AssetId<Mesh> {
    let material = match mat {
        Mat::Standard => {
            let h = world
                .resource_mut::<Assets<StandardMaterial>>()
                .add(StandardMaterial {
                    base_color: Color::srgb(0.8, 0.45, 0.2),
                    perceptual_roughness: 0.5,
                    ..default()
                });
            Err(h)
        }
        Mat::Surface => Ok(world.resource_mut::<Assets<PlainMat>>().add(PlainMat {
            color: Vec4::new(0.3, 0.55, 0.85, 1.0),
            roughness: 0.4,
        })),
    };
    let mut e = match source {
        Source::Cpu => {
            let mesh = world.resource_mut::<Assets<Mesh>>().add(cpu_grid());
            world.spawn((Mesh3d(mesh), TRANSFORM))
        }
        Source::Gpu | Source::GpuNoKernel => {
            if source == Source::Gpu {
                world.spawn((
                    GridMesh {
                        vertices: vertices.clone(),
                        indices: indices.clone(),
                    },
                    Dispatch::per_element(vertices),
                    RunOnce,
                ));
            }
            let gm = {
                let mut meshes = world.resource_mut::<Assets<Mesh>>();
                GpuMesh::new(&mut meshes, vertices, indices, VERTS, INDICES)
            };
            world.spawn((gm.bundle(), TRANSFORM))
        }
    };
    let id = e.get::<Mesh3d>().unwrap().id();
    match material {
        Ok(h) => e.insert(MeshMaterial3d(h)),
        Err(h) => e.insert(MeshMaterial3d(h)),
    };
    id
}

fn render(
    gpu: &mut GpuTestContext,
    settings: &PreviewSettings,
    source: Source,
    mat: Mat,
) -> Rgba8Image {
    let vertices = gpu.buffer_uninit::<GpuMeshVertex>(VERTS as u64);
    let indices = gpu.buffer_uninit::<u32>(INDICES as u64);
    gpu.render_preview_with(PreviewScene::Floor, settings, |world, _| {
        spawn_grid(world, source, mat, &vertices, &indices);
    })
}

#[prism_test]
fn gpu_grid_matches_cpu_grid(gpu: &mut GpuTestContext) {
    setup(gpu);
    let cases = [
        ("forward", PreviewSettings::default()),
        (
            "prepass_ssao",
            PreviewSettings {
                prepass: PrepassSet::DEPTH_NORMAL_SSAO,
                ..default()
            },
        ),
    ];
    for (name, settings) in &cases {
        for mat in [Mat::Standard, Mat::Surface] {
            let cpu = render(gpu, settings, Source::Cpu, mat);
            let gpu_img = render(gpu, settings, Source::Gpu, mat);
            let d = gpu.assert_images_match(
                &format!("gpu_mesh_{name}_{mat:?}"),
                &cpu,
                &gpu_img,
                Tolerance::PRISM_VS_STANDARD,
            );
            println!(
                "GpuMesh vs mesh da CPU ({name}, {mat:?}): max {} / 255",
                d.max
            );
            if *name == "forward" && mat == Mat::Standard {
                gpu.assert_golden("gpu_mesh_grid", &gpu_img, Tolerance::GOLDEN_FILE);
                let empty = render(gpu, settings, Source::GpuNoKernel, mat);
                gpu.assert_images_differ("gpu_mesh_without_kernel", &cpu, &empty);
            }
        }
    }
}

#[prism_test]
fn gpu_mesh_survives_slab_reallocation(gpu: &mut GpuTestContext) {
    setup(gpu);
    let settings = PreviewSettings::default();
    let cpu = render(gpu, &settings, Source::Cpu, Mat::Standard);
    let vertices = gpu.buffer_uninit::<GpuMeshVertex>(VERTS as u64);
    let indices = gpu.buffer_uninit::<u32>(INDICES as u64);
    let mesh_id = std::cell::Cell::new(None);
    let mut locations = Vec::new();
    let location = |gpu: &mut GpuTestContext, id| {
        mesh_vertex_location(gpu.app().get_sub_app(RenderApp).unwrap().world(), id)
    };
    let (first, second) = gpu.render_preview_twice(
        PreviewScene::Floor,
        &settings,
        |world, _| {
            mesh_id.set(Some(spawn_grid(
                world,
                Source::Gpu,
                Mat::Standard,
                &vertices,
                &indices,
            )));
        },
        |gpu| {
            let id = mesh_id.get().unwrap();
            locations.push(location(gpu, id));
            // 60 meshes novas com o mesmo layout (posição, normal, UV): ~5 MB no mesmo tipo de
            // slab. Ficam abaixo do chão (invisíveis), sem mudar a imagem.
            let world = gpu.world_mut();
            let mat = world
                .resource_mut::<Assets<StandardMaterial>>()
                .add(StandardMaterial::default());
            for k in 0..60 {
                let mesh = world
                    .resource_mut::<Assets<Mesh>>()
                    .add(Sphere::new(0.1 + k as f32 * 1e-3).mesh().uv(64, 40));
                world.spawn((
                    Mesh3d(mesh),
                    MeshMaterial3d(mat.clone()),
                    Transform::from_xyz(0.0, -5.0, 0.0),
                ));
            }
            gpu.update_n(3);
            locations.push(location(gpu, id));
        },
    );
    println!(
        "posição da GpuMesh no alocador: antes {:?}, depois {:?}",
        locations[0], locations[1]
    );
    let (before, after) = (locations[0].unwrap(), locations[1].unwrap());
    assert_ne!(
        before, after,
        "o teste precisa de uma realocação do slab (ou mudança de slab) da GpuMesh"
    );
    let d1 = gpu.assert_images_match(
        "gpu_mesh_before_realloc",
        &cpu,
        &first,
        Tolerance::PRISM_VS_STANDARD,
    );
    let d2 = gpu.assert_images_match(
        "gpu_mesh_after_realloc",
        &cpu,
        &second,
        Tolerance::PRISM_VS_STANDARD,
    );
    println!(
        "antes da realocação: max {} / 255; depois: max {} / 255",
        d1.max, d2.max
    );
}
