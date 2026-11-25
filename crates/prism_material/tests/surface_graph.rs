//! Materiais que leem compute no mesmo frame (prism-aov.23 e prism-aov.15).
//!
//! O `OffsetMat` desloca a esfera por `offsets[0].xyz` no `vertex()`, em **todos** os passes
//! (main, prepass e sombras). Um job `FrameEnd` "estraga" o buffer no fim de cada frame (`BAD`);
//! um job que escreve `GOOD` tem de rodar antes de cada leitura do frame seguinte. A imagem tem de
//! ser **bit a bit** igual à do mesmo material com o buffer constante em `GOOD`.
//!
//! - **aov.23 (A9):** o escritor em `BeforePrepass` alimenta as sombras do mesmo frame. As luzes
//!   são testadas separadas: os jobs sem `#[view]` dos estágios por view rodam uma vez por view
//!   raiz, inclusive nas views auxiliares das luzes pontuais (que rodam antes da câmera); com as
//!   duas luzes, as faces da pontual escreveriam o buffer antes da sombra direcional e
//!   esconderiam a ordem dela. Controle: o escritor em `AfterMainPass` é visto tarde (prova que a
//!   comparação enxerga a ordem e que os comandos de cada estágio entram na fila na posição do
//!   estágio, `prism_bevy_compat::render::submit`).
//! - **aov.15:** o material é consumidor no grafo; o escritor **sem** `GpuStage` é inferido antes
//!   dele (`FrameStart`) e alimenta main, prepass (depth + normal + motion + SSAO) e sombras no
//!   mesmo frame. Um escritor explícito depois da leitura aparece no `MaterialGraphReport`.
//!
//!   cargo test -p prism_material --test surface_graph

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::{GpuBuffer, GpuTexture};
use prism_material::consumer::{MaterialConsumer, MaterialGraphReport, consumer_stage};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
};

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/set_offset.wesl")]
struct SetOffset {
    #[storage(write)]
    out: GpuBuffer<Vec4>,
    #[uniform]
    value: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/offset.wesl")]
struct OffsetMat {
    #[param]
    base_color: Vec4,
    #[storage(read)]
    offsets: GpuBuffer<Vec4>,
}

/// Só main pass, com uma textura escrita por um kernel: consumidor em `AfterPrepass`.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/none.wesl", prepass = false, shadows = false)]
struct MainOnly {
    #[param]
    k: f32,
    #[texture]
    field: GpuTexture,
    #[storage(read)]
    data: GpuBuffer<u32>,
}

const GOOD: Vec4 = Vec4::ZERO;
/// Desloca a esfera para o lado: a sombra (e a própria esfera) mudam de lugar.
const BAD: Vec4 = Vec4::new(0.9, 0.0, -0.4, 0.0);

/// Qual luz do preview projeta sombra.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shadows {
    /// As duas (padrão do preview).
    Both,
    /// `per_view_shadow_pass` (no `Core3d` da câmera).
    Directional,
    /// `shared_shadow_pass` (no `Core3d` das views auxiliares).
    Point,
}

/// Quando o job que escreve `GOOD` roda (`None`: sem jobs; o buffer fica com o valor inicial;
/// `Some(None)`: estágio inferido pelo grafo).
type Writer = Option<Option<GpuStage>>;

fn spawn_jobs(world: &mut World, buf: &GpuBuffer<Vec4>, stage: Option<GpuStage>) {
    let mut good = world.spawn((
        SetOffset {
            out: buf.clone(),
            value: GOOD,
        },
        Dispatch::per_element(buf),
        GpuLabel::new("write_good"),
    ));
    if let Some(s) = stage {
        good.insert(s);
    }
    world.spawn((
        SetOffset {
            out: buf.clone(),
            value: BAD,
        },
        Dispatch::per_element(buf),
        GpuStage::FrameEnd,
        GpuLabel::new("reset_bad"),
    ));
}

fn despawn_jobs(gpu: &mut GpuTestContext) {
    let world = gpu.world_mut();
    let jobs: Vec<Entity> = world
        .query_filtered::<Entity, With<SetOffset>>()
        .iter(world)
        .collect();
    for e in jobs {
        world.despawn(e);
    }
    gpu.update();
}

fn render(
    gpu: &mut GpuTestContext,
    settings: &PreviewSettings,
    shadows: Shadows,
    initial: Vec4,
    writer: Writer,
    casters: bool,
) -> Rgba8Image {
    let buf = gpu.buffer(vec![initial]);
    gpu.render_preview_with(PreviewScene::Sphere, settings, |world, anchors| {
        let mut q = world.query::<&mut DirectionalLight>();
        for mut l in q.iter_mut(world) {
            l.shadow_maps_enabled = shadows != Shadows::Point;
        }
        let mut q = world.query::<&mut PointLight>();
        for mut l in q.iter_mut(world) {
            l.shadow_maps_enabled = shadows != Shadows::Directional;
        }
        let mat = world.resource_mut::<Assets<OffsetMat>>().add(OffsetMat {
            base_color: Vec4::new(0.8, 0.3, 0.2, 1.0),
            offsets: buf.clone(),
        });
        for t in &anchors.transforms {
            let mut e = world.spawn((
                Mesh3d(anchors.sphere.clone()),
                MeshMaterial3d(mat.clone()),
                *t,
            ));
            if !casters {
                e.insert(NotShadowCaster);
            }
        }
        if let Some(stage) = writer {
            spawn_jobs(world, &buf, stage);
        }
    })
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<SetOffset>();
    gpu.app().add_surface_material::<OffsetMat>();
}

#[test]
fn consumer_stage_follows_passes() {
    assert_eq!(consumer_stage(&OffsetMat::info()), GpuStage::BeforePrepass);
    assert_eq!(consumer_stage(&MainOnly::info()), GpuStage::AfterPrepass);
    // `gpu_reads` = o buffer e a textura de compute.
    let m = MainOnly {
        k: 0.0,
        field: GpuTexture(Handle::default()),
        data: GpuBuffer::from_handle(Handle::default()),
    };
    assert_eq!(m.gpu_reads().len(), 2);
}

// ---------------------------------------------------------------------------
// prism-aov.23 (A9)
// ---------------------------------------------------------------------------

#[prism_test]
fn before_prepass_job_feeds_shadow_passes_same_frame(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings::default();
    for (label, sh) in [
        ("directional", Shadows::Directional),
        ("point", Shadows::Point),
    ] {
        let reference = render(gpu, &s, sh, GOOD, None, true);
        let fed = render(gpu, &s, sh, BAD, Some(Some(GpuStage::BeforePrepass)), true);
        gpu.assert_images_match(
            &format!("before_prepass_feeds_{label}_shadow"),
            &reference,
            &fed,
            Tolerance::Exact,
        );
        // Controles: a sombra está no quadro (a pontual é fraca: > 2 em ≥ 1 %)...
        let no_shadow = render(gpu, &s, sh, GOOD, None, false);
        let d = ImageDiff::compute(&reference, &no_shadow);
        println!("controle {label}_shadow_visible: {d}");
        assert!(d.fraction_over(2) >= 0.01, "{label}: sombra invisível: {d}");
        // ... e um escritor que roda depois de todos os passes é visto tarde.
        let late = render(gpu, &s, sh, BAD, Some(Some(GpuStage::AfterMainPass)), true);
        gpu.assert_images_differ(
            &format!("{label}_after_main_pass_is_late"),
            &reference,
            &late,
        );
    }
}

// ---------------------------------------------------------------------------
// prism-aov.15
// ---------------------------------------------------------------------------

#[prism_test]
fn material_reads_compute_output_same_frame(gpu: &mut GpuTestContext) {
    setup(gpu);
    let s = PreviewSettings {
        prepass: PrepassSet {
            motion_vector: true,
            ..PrepassSet::DEPTH_NORMAL_SSAO
        },
        ..default()
    };
    // O grafo: um nó consumidor por asset, o escritor inferido antes dele, sem atraso.
    let buf = gpu.buffer(vec![BAD]);
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<OffsetMat>>()
        .add(OffsetMat {
            base_color: Vec4::ONE,
            offsets: buf.clone(),
        });
    spawn_jobs(gpu.world_mut(), &buf, None);
    gpu.update_n(3);
    let label = {
        let world = gpu.world_mut();
        let found: Vec<MaterialConsumer> = world
            .query::<&MaterialConsumer>()
            .iter(world)
            .filter(|c| c.asset == mat.id().untyped())
            .cloned()
            .collect();
        assert_eq!(found.len(), 1, "um consumidor por asset de material");
        found[0].label.clone()
    };
    {
        let graph = gpu.world().resource::<PrismGraph>();
        println!("{}", graph.to_dot());
        let c = graph.find(&label).expect("consumidor no grafo");
        let w = graph.find("write_good").expect("escritor no grafo");
        assert_eq!(graph.plan(c).stage, GpuStage::BeforePrepass);
        let wp = graph.plan(w);
        assert!(wp.inferred && wp.stage == GpuStage::FrameStart, "{wp:?}");
        assert!(graph.depends_on(c, w), "o consumidor depende do escritor");
        let report = gpu.world().resource::<MaterialGraphReport>();
        assert!(report.lagging.is_empty(), "{report:?}");
    }

    despawn_jobs(gpu);
    // Escritor sem estágio: o grafo o põe antes do consumidor.
    let reference = render(gpu, &s, Shadows::Both, GOOD, None, true);
    let fed = render(gpu, &s, Shadows::Both, BAD, Some(None), true);
    gpu.assert_images_match(
        "inferred_writer_feeds_material",
        &reference,
        &fed,
        Tolerance::Exact,
    );

    // Escritor explícito depois da leitura: atraso de um frame, detectado e visível.
    despawn_jobs(gpu);
    spawn_jobs(gpu.world_mut(), &buf, Some(GpuStage::AfterMainPass));
    gpu.update_n(3);
    let report = gpu.world().resource::<MaterialGraphReport>().clone();
    assert!(
        report
            .lagging
            .iter()
            .any(|(c, w)| *c == label && w.contains("write_good")),
        "{report:?}"
    );
    despawn_jobs(gpu);
    // Só a luz direcional: com a pontual, as views auxiliares rodariam o job antes da câmera.
    let reference = render(gpu, &s, Shadows::Directional, GOOD, None, true);
    let late = render(
        gpu,
        &s,
        Shadows::Directional,
        BAD,
        Some(Some(GpuStage::AfterMainPass)),
        true,
    );
    gpu.assert_images_differ("late_writer_lags", &reference, &late);
}
