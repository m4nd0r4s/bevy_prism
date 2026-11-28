//! prism-aov.45 (Fase 4, leva 3): motion vectors do movimento da entidade no caminho instanciado.
//!
//! - **Diferencial:** um `GpuInstances` (5 instâncias, `InstancedMaterial`) cuja **entidade** se
//!   move = as mesmas 5 esferas como 5 entidades comuns (`MeshMaterial3d` + `MeshTag`) movidas
//!   igual, numa câmera com `MotionVectorPrepass`. Compara a textura de motion vectors do prepass
//!   com o mapeamento do `RenderDebugMode::MotionVectors` do `bevy_dev_tools`
//!   (`sign(v)·|v|^0,2·0,5 + 0,5`, quantizado em 8 bits): ≤ 1/255.
//! - **Controle parado:** as mesmas cenas sem movimento (iguais entre si) e o movimento muda os
//!   motion vectors (prova que o diferencial mede alguma coisa; antes da aov.45 o caminho
//!   instanciado dava os motion vectors da cena parada).
//!
//! **Por que não o overlay do `bevy_dev_tools`:** o `RenderDebugOverlayPlugin` exige a feature
//! `bevy_dev_tools` do Bevy, que o workspace não liga (puxa `bevy_ui_render`, `bevy_text`,
//! `bevy_audio`, ..). O teste lê a textura de motion vectors (`ViewPrepassTextures`) com um
//! compute próprio no render world (a textura não tem `COPY_SRC`) e aplica o mesmo mapeamento
//! do overlay na CPU.
//!
//! Sem adapter de GPU (ou com `PRISM_SKIP_GPU=1`) imprime `SKIP` e passa.
//!
//!   cargo test -p prism_instances --test instanced_motion_vectors

use std::sync::{Arc, Mutex, PoisonError};

use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::mesh::MeshTag;
use bevy::prelude::*;
use bevy::render::render_resource::{
    BindGroupEntry, Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor,
    ComputePassDescriptor, ComputePipeline, MapMode, PollType, RawComputePipelineDescriptor,
    ShaderModuleDescriptor, ShaderSource,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::{Render, RenderApp, RenderSystems};
use prism_gpu::GpuBuffer;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/instanced.wesl")]
struct InstancedMat {
    #[param]
    roughness: f32,
    #[storage(read)]
    placements: GpuBuffer<Vec4>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
}

const PLACEMENTS: [Vec4; 5] = [
    Vec4::new(-1.5, 0.6, 0.0, 0.0),
    Vec4::new(0.0, 0.6, 0.6, 0.0),
    Vec4::new(1.5, 0.6, 0.0, 0.0),
    Vec4::new(-0.8, 1.7, -0.7, 0.0),
    Vec4::new(0.8, 1.7, -0.7, 0.0),
];

const COLORS: [Vec4; 5] = [
    Vec4::new(0.85, 0.2, 0.15, 1.0),
    Vec4::new(0.15, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.35, 0.9, 1.0),
    Vec4::new(0.9, 0.8, 0.2, 1.0),
    Vec4::new(0.7, 0.3, 0.8, 1.0),
];

/// Deslocamento por frame das entidades que se movem.
const STEP: Vec3 = Vec3::new(0.06, 0.02, -0.03);
/// Frames com movimento antes da leitura.
const MOVING_FRAMES: u32 = 4;

/// Entidade que o teste move.
#[derive(Component)]
struct Mover;

// ---------------------------------------------------------------------------
// Leitura dos motion vectors (render world)
// ---------------------------------------------------------------------------

/// Uma leitura: `(largura, altura, rg por pixel)`.
type MotionReading = (u32, u32, Vec<[f32; 2]>);

/// A última textura de motion vectors lida.
#[derive(Resource, Clone, Default)]
struct MotionProbe(Arc<Mutex<Option<MotionReading>>>);

impl MotionProbe {
    fn take(&self) -> Option<MotionReading> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

const PROBE_WGSL: &str = "
@group(0) @binding(0) var mv: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> out: array<vec2<f32>>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(mv);
    if id.x < size.x && id.y < size.y {
        out[id.y * size.x + id.x] = textureLoad(mv, vec2<i32>(id.xy), 0).xy;
    }
}
";

/// Depois de o frame ser enviado (`Cleanup`), copia a textura de motion vectors da câmera
/// (a única com `MotionVectorPrepass`) para um buffer e o lê de forma síncrona.
fn read_motion_vectors(
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    probe: Res<MotionProbe>,
    views: Query<&ViewPrepassTextures>,
    mut pipeline: Local<Option<ComputePipeline>>,
) {
    let Some((view, size)) = views.iter().find_map(|p| {
        p.motion_vectors
            .as_ref()
            .map(|m| (m.texture.default_view.clone(), p.size))
    }) else {
        return;
    };
    let pipeline = pipeline.get_or_insert_with(|| {
        let module = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: Some("motion_probe"),
            source: ShaderSource::Wgsl(PROBE_WGSL.into()),
        });
        device.create_compute_pipeline(&RawComputePipelineDescriptor {
            label: Some("motion_probe"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        })
    });
    let (w, h) = (size.width, size.height);
    let bytes = u64::from(w) * u64::from(h) * 8;
    let out: Buffer = device.create_buffer(&BufferDescriptor {
        label: Some("motion_probe_out"),
        size: bytes,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let staging: Buffer = device.create_buffer(&BufferDescriptor {
        label: Some("motion_probe_staging"),
        size: bytes,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let layout = pipeline.get_bind_group_layout(0);
    let bind_group = device.wgpu_device().create_bind_group(
        &bevy::render::render_resource::BindGroupDescriptor {
            label: Some("motion_probe"),
            layout: &layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: bevy::render::render_resource::BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: out.as_entire_binding(),
                },
            ],
        },
    );
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("motion_probe"),
    });
    {
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("motion_probe"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
    }
    encoder.copy_buffer_to_buffer(&out, 0, &staging, 0, bytes);
    queue.submit([encoder.finish()]);
    let slice = staging.slice(..);
    slice.map_async(MapMode::Read, |r| r.expect("motion_probe: map"));
    device
        .poll(PollType::wait_indefinitely())
        .expect("motion_probe: poll");
    let data: Vec<[f32; 2]> = bytemuck::cast_slice(
        &slice
            .get_mapped_range()
            .expect("motion_probe: mapped range"),
    )
    .to_vec();
    staging.unmap();
    *probe.0.lock().unwrap_or_else(PoisonError::into_inner) = Some((w, h, data));
}

// ---------------------------------------------------------------------------
// Cena
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Draw {
    /// 5 entidades comuns (`MeshMaterial3d` + `MeshTag(i)`).
    Entities,
    /// Um `GpuInstances::count(&placements, 5)`.
    Instanced,
}

fn setup(gpu: &mut GpuTestContext) -> MotionProbe {
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedMat>();
    let probe = MotionProbe::default();
    let render = gpu.app().sub_app_mut(RenderApp);
    render.insert_resource(probe.clone());
    render.add_systems(Render, read_motion_vectors.in_set(RenderSystems::Cleanup));
    probe
}

/// Motion vectors depois de `MOVING_FRAMES` frames movendo a(s) entidade(s) (`moving`) ou com
/// a cena parada, mapeados como no `RenderDebugMode::MotionVectors` (RG em 8 bits).
fn motion(gpu: &mut GpuTestContext, probe: &MotionProbe, draw: Draw, moving: bool) -> Motion {
    let placements = gpu.buffer(PLACEMENTS.to_vec());
    let colors = gpu.buffer(COLORS.to_vec());
    let settings = PreviewSettings {
        prepass: PrepassSet {
            depth: true,
            motion_vector: true,
            ..PrepassSet::NONE
        },
        ..Default::default()
    };
    let session = gpu.preview_begin(PreviewScene::Floor, &settings, |world, anchors| {
        let mat = world
            .resource_mut::<Assets<InstancedMat>>()
            .add(InstancedMat {
                roughness: 0.45,
                placements: placements.clone(),
                colors,
            });
        let sphere = Mesh3d(anchors.sphere.clone());
        match draw {
            Draw::Entities => {
                for i in 0..PLACEMENTS.len() {
                    world.spawn((
                        sphere.clone(),
                        MeshMaterial3d(mat.clone()),
                        MeshTag::new(i as u32),
                        Transform::IDENTITY,
                        Mover,
                    ));
                }
            }
            Draw::Instanced => {
                world.spawn((
                    sphere,
                    GpuInstances::count(&placements, PLACEMENTS.len() as u32),
                    InstancedMaterial::new(mat),
                    Transform::IDENTITY,
                    Mover,
                ));
            }
        }
    });
    // Pipelines prontos e a cena estável (parada).
    gpu.preview_capture(&session);
    for k in 1..=MOVING_FRAMES {
        if moving {
            let world = gpu.world_mut();
            let mut q = world.query_filtered::<&mut Transform, With<Mover>>();
            for mut t in q.iter_mut(world) {
                t.translation = STEP * k as f32;
            }
        }
        probe.take();
        gpu.update();
    }
    let (w, h, raw) = probe
        .take()
        .expect("sem leitura dos motion vectors (câmera sem MotionVectorPrepass?)");
    gpu.preview_end(session);
    assert_eq!((w, h), (256, 256));
    let mapped = raw
        .iter()
        .map(|v| v.map(|c| (overlay_map(c) * 255.0).round().clamp(0.0, 255.0) as u8))
        .collect();
    Motion { mapped, raw }
}

/// Motion vectors de uma captura: crus (`Rg16Float` lido como `f32`, 1,0 = a tela inteira) e no
/// mapeamento do overlay (8 bits).
struct Motion {
    mapped: Vec<[u8; 2]>,
    raw: Vec<[f32; 2]>,
}

/// Abaixo disto o motion vector é ruído de ponto flutuante (a cena parada dá até ~2e-7, que o
/// `|v|^0,2` do overlay amplia para alguns /255).
const STILL: f32 = 1e-5;

impl Motion {
    /// Pixels com movimento de verdade (`|v| > 1e-4`, ~0,03 px a 256 px).
    fn moving_pixels(&self) -> usize {
        self.raw
            .iter()
            .filter(|v| v[0].abs().max(v[1].abs()) > 1e-4)
            .count()
    }

    /// Maior `|v|`.
    fn max_abs(&self) -> f32 {
        self.raw
            .iter()
            .fold(0f32, |m, v| m.max(v[0].abs()).max(v[1].abs()))
    }

    /// Maior diferença crua por canal.
    fn max_raw_diff(&self, other: &Motion) -> f32 {
        self.raw.iter().zip(&other.raw).fold(0f32, |m, (a, b)| {
            m.max((a[0] - b[0]).abs()).max((a[1] - b[1]).abs())
        })
    }
}

/// O mapeamento do `RenderDebugMode::MotionVectors` (`bevy_dev_tools/render_debug`,
/// `debug_overlay.wesl`): `sign(v) · |v|^0,2 · 0,5 + 0,5`.
fn overlay_map(v: f32) -> f32 {
    v.signum() * v.abs().powf(0.2) * 0.5 + 0.5
}

/// `(max diferença por canal, pixels com diferença > 1)`.
fn diff(a: &[[u8; 2]], b: &[[u8; 2]]) -> (u8, usize) {
    let mut max = 0;
    let mut over = 0;
    for (x, y) in a.iter().zip(b) {
        let d = x[0].abs_diff(y[0]).max(x[1].abs_diff(y[1]));
        max = max.max(d);
        if d > 1 {
            over += 1;
        }
    }
    (max, over)
}

#[prism_test]
fn instanced_motion_vectors(gpu: &mut GpuTestContext) {
    let probe = setup(gpu);
    let entities = motion(gpu, &probe, Draw::Entities, true);
    let instanced = motion(gpu, &probe, Draw::Instanced, true);
    let entities_still = motion(gpu, &probe, Draw::Entities, false);
    let instanced_still = motion(gpu, &probe, Draw::Instanced, false);
    let total = entities.raw.len();
    let pct = |n: usize| 100.0 * n as f32 / total as f32;
    let (m, n) = (entities.moving_pixels(), instanced.moving_pixels());
    println!(
        "pixels com movimento: entidades {m} ({:.1} %, max |v| {:.4}), instanciado {n} \
         ({:.1} %, max |v| {:.4})",
        pct(m),
        entities.max_abs(),
        pct(n),
        instanced.max_abs()
    );
    let (max, over) = diff(&entities.mapped, &instanced.mapped);
    println!(
        "em movimento, instanciado vs 5 entidades: max {max} / 255, {over} pixels > 1 \
         (cru: max {:e})",
        entities.max_raw_diff(&instanced)
    );
    let (smax, sover) = diff(&entities_still.mapped, &instanced_still.mapped);
    println!(
        "parados, instanciado vs 5 entidades: max {smax} / 255, {sover} pixels > 1 (|v| máx: \
         {:e} e {:e})",
        entities_still.max_abs(),
        instanced_still.max_abs()
    );
    let (cmax, cover) = diff(&entities.mapped, &entities_still.mapped);
    println!(
        "controle (entidades em movimento vs paradas): max {cmax} / 255, {:.1} % > 1",
        pct(cover)
    );
    let (imax, iover) = diff(&instanced.mapped, &instanced_still.mapped);
    println!(
        "instanciado em movimento vs parado: max {imax} / 255, {:.1} % > 1",
        pct(iover)
    );
    assert!(
        m > total / 50,
        "poucos pixels com movimento na referência: {m}"
    );
    assert!(
        max <= 1,
        "motion vectors: max {max} / 255 ({over} pixels > 1)"
    );
    assert!(smax <= 1, "parados: max {smax} / 255 ({sover} pixels > 1)");
    assert!(
        entities_still.max_abs() < STILL && instanced_still.max_abs() < STILL,
        "cena parada com movimento"
    );
    assert!(
        cover > total / 50 && cmax > 8,
        "o movimento não mudou os motion vectors (controle): {cover} pixels, max {cmax}"
    );
    assert!(
        iover > total / 50 && n == m,
        "o movimento da entidade instanciada não entrou nos motion vectors: {iover} pixels"
    );
}
