//! `material_quarantine` (prism-0cz.23, `docs/phase-5-design.md` §5.6): um material cujo
//! `specialize` (hook do usuário) declara um alvo de cor a mais que o fragment não escreve gera um
//! erro **real** do wgpu na criação do pipeline. O handler do Prism acha o dono pelo label
//! (`prism_material_<nome>_<pass>`), devolve `Ignore`, as entidades com o material passam para o
//! material de erro (xadrez magenta) e o app continua; a correção (o material editado) devolve o
//! material.
//!
//!   cargo test -p prism_inspector_core --test material_quarantine

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::{ColorTargetState, ColorWrites};
use prism_bevy_compat::material::{
    MaterialPipeline, MaterialPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor,
    SpecializedMeshPipelineError, TextureFormat,
};
use prism_gpu::{GpuErrorLog, GpuErrorQuarantine};
use prism_inspector_core::{
    ErrorSource, InspectorCommand, InspectorCorePlugin, InspectorModel, refresh_now,
};
use prism_material::prelude::*;
use prism_material::{ErrorMaterial, MaterialQuarantine};
use prism_test::GpuTestContext;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/broken_target.wesl",
    prepass = false,
    shadows = false,
    specialize = extra_target
)]
struct BrokenTarget {
    #[param]
    color: Vec4,
    #[variant]
    broken: bool,
}

/// Com `broken`, um segundo alvo de cor que o fragment não escreve.
fn extra_target(
    _p: &MaterialPipeline,
    d: &mut RenderPipelineDescriptor,
    _l: &MeshVertexBufferLayoutRef,
    key: MaterialPipelineKey<BrokenTarget>,
) -> Result<(), SpecializedMeshPipelineError> {
    if key.bind_group_data.broken
        && let Some(f) = d.fragment.as_mut()
    {
        f.targets.push(Some(ColorTargetState {
            format: TextureFormat::Rgba8Unorm,
            blend: None,
            write_mask: ColorWrites::ALL,
        }));
    }
    Ok(())
}

#[test]
fn material_quarantine() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP: sem adapter de GPU");
        return;
    };
    gpu.app()
        .add_plugins((PrismMaterialPlugin, InspectorCorePlugin))
        .add_surface_material::<BrokenTarget>();
    gpu.world_mut()
        .insert_resource(GpuErrorQuarantine { enabled: true });
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            64,
            64,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera3d::default(),
        RenderTarget::Image(target.into()),
        Msaa::Off,
        Transform::from_xyz(0.0, 0.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::from_length(1.0));
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<BrokenTarget>>()
        .add(BrokenTarget {
            color: Vec4::new(0.2, 0.6, 0.3, 1.0),
            broken: true,
        });
    let cubes: Vec<Entity> = (0..2)
        .map(|i| {
            gpu.spawn((
                Mesh3d(mesh.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_xyz(i as f32 - 0.5, 0.0, 0.0),
            ))
        })
        .collect();

    gpu.update_until("a quarentena do material", 300, |w| {
        w.get::<MaterialQuarantine>(cubes[0]).is_some()
    });
    let log = gpu.world().resource::<GpuErrorLog>().clone();
    let rec = log
        .entries
        .iter()
        .find(|r| r.quarantined)
        .expect("erro em quarentena");
    println!("erro do wgpu: {:?}: {}", rec.ty, rec.description);
    let owner = rec.owner.clone().unwrap_or_default();
    assert!(
        owner.starts_with("prism_material_broken_target_"),
        "dono: {owner}"
    );
    // As duas entidades com o material de erro (xadrez magenta).
    let error = gpu.world().resource::<ErrorMaterial>().0.clone();
    for &c in &cubes {
        let w = gpu.world();
        assert!(w.get::<MeshMaterial3d<BrokenTarget>>(c).is_none());
        assert_eq!(
            w.get::<MeshMaterial3d<StandardMaterial>>(c)
                .map(|m| m.0.clone()),
            Some(error.clone())
        );
        assert!(w.get::<MaterialQuarantine>(c).is_some());
    }
    // O app continua: 30 frames sem erros novos.
    let before = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert!(gpu.app().should_exit().is_none(), "o app pediu para sair");
    let after = gpu.world().resource::<GpuErrorLog>().total;
    assert!(
        after - before <= 2,
        "erros novos depois da quarentena: {}",
        after - before
    );
    // O modelo do inspector: um erro de GPU do material, em quarentena.
    refresh_now(gpu.world_mut());
    let m = gpu.world().resource::<InspectorModel>().clone();
    let e = m
        .errors
        .iter()
        .find(|e| e.source == ErrorSource::Gpu && e.owner == "material broken_target")
        .expect("ErrorEntry do material");
    assert!(e.quarantined);
    // A correção: o material editado (sem o alvo a mais) volta para as entidades.
    gpu.world_mut()
        .resource_mut::<Assets<BrokenTarget>>()
        .get_mut(&mat)
        .unwrap()
        .broken = false;
    gpu.update_until("o material de volta", 120, |w| {
        w.get::<MeshMaterial3d<BrokenTarget>>(cubes[0]).is_some()
    });
    gpu.update_n(30);
    for &c in &cubes {
        let w = gpu.world();
        assert_eq!(
            w.get::<MeshMaterial3d<BrokenTarget>>(c).map(|m| m.0.id()),
            Some(mat.id())
        );
        assert!(w.get::<MaterialQuarantine>(c).is_none());
    }
    let total = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert_eq!(
        gpu.world().resource::<GpuErrorLog>().total,
        total,
        "erros depois da correção"
    );
    // De novo quebrado: a quarentena volta; o "voltar" do painel Errors devolve o material
    // (que volta à quarentena quando o erro reaparece).
    gpu.world_mut()
        .resource_mut::<Assets<BrokenTarget>>()
        .get_mut(&mat)
        .unwrap()
        .broken = true;
    gpu.update_until("a quarentena de novo", 300, |w| {
        w.get::<MaterialQuarantine>(cubes[1]).is_some()
    });
    gpu.world_mut()
        .write_message(InspectorCommand::RestoreMaterials(Some(
            "broken_target".into(),
        )));
    gpu.update_until("o voltar do painel", 10, |w| {
        w.get::<MeshMaterial3d<BrokenTarget>>(cubes[1]).is_some()
    });
    println!("material_quarantine: dono {owner}; 2 entidades no xadrez e de volta");
}
