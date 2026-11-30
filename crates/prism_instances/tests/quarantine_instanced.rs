//! Material quarantine on the instanced path (prism-0cz.46, `docs/phase-5-design.md` §5.6): an
//! `InstancedMaterial` whose pipeline produces a **real** wgpu error at the draw (a `specialize`
//! hook that declares an extra color target the fragment does not write) is attributed to the
//! material by label (`prism_material_instanced_mat_instanced_main`), the entity loses its
//! `InstancedMaterial` (the instances stop drawing) and gets `MaterialQuarantine`, and the app
//! keeps running. Fixing the asset puts the component back; so does a `Modified` of the user
//! module (the path that had no test) and the Errors panel's `RestoreQuarantined`.
//!
//!   cargo test -p prism_instances --test quarantine_instanced

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::{ColorTargetState, ColorWrites};
use prism_bevy_compat::material::{
    MaterialPipeline, MaterialPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor,
    SpecializedMeshPipelineError, TextureFormat,
};
use prism_gpu::{GpuBuffer, GpuErrorLog, GpuErrorQuarantine};
use prism_instances::InstancedQuarantined;
use prism_instances::prelude::*;
use prism_material::prelude::*;
use prism_material::{MaterialQuarantine, RestoreQuarantined};
use prism_test::GpuTestContext;

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(
    shader = "materials/instanced.wesl",
    prepass = false,
    shadows = false,
    specialize = extra_target
)]
struct InstancedMat {
    #[param]
    roughness: f32,
    #[storage(read)]
    placements: GpuBuffer<Vec4>,
    #[storage(read)]
    colors: GpuBuffer<Vec4>,
    #[variant]
    broken: bool,
}

/// With `broken`, a second color target that the fragment does not write.
fn extra_target(
    _p: &MaterialPipeline,
    d: &mut RenderPipelineDescriptor,
    _l: &MeshVertexBufferLayoutRef,
    key: MaterialPipelineKey<InstancedMat>,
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
fn quarantine_instanced_material() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app()
        .add_plugins(PrismInstancesPlugin)
        .add_surface_material::<InstancedMat>();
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
        Transform::from_xyz(0.0, 0.0, 4.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let placements = gpu.buffer(vec![
        Vec4::new(-0.8, 0.0, 0.0, 0.0),
        Vec4::new(0.8, 0.0, 0.0, 0.0),
    ]);
    let colors = gpu.buffer(vec![
        Vec4::new(0.9, 0.2, 0.1, 1.0),
        Vec4::new(0.1, 0.4, 0.9, 1.0),
    ]);
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Sphere::new(0.5).mesh().build());
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<InstancedMat>>()
        .add(InstancedMat {
            roughness: 0.5,
            placements: placements.clone(),
            colors,
            broken: true,
        });
    let e = gpu.spawn((
        Mesh3d(mesh),
        GpuInstances::count(&placements, 2),
        InstancedMaterial::new(mat.clone()),
        Transform::IDENTITY,
    ));

    gpu.update_until("the instanced quarantine", 300, |w| {
        w.get::<MaterialQuarantine>(e).is_some()
    });
    let log = gpu.world().resource::<GpuErrorLog>().clone();
    let rec = log
        .entries
        .iter()
        .find(|r| r.quarantined)
        .expect("error in quarantine");
    println!("wgpu error: {:?}: {}", rec.ty, rec.description);
    let owner = rec.owner.clone().unwrap_or_default();
    assert!(
        owner.starts_with("prism_material_instanced_mat_instanced"),
        "owner: {owner}"
    );
    let q = gpu.world().get::<MaterialQuarantine>(e).unwrap().clone();
    assert_eq!(q.material, "instanced_mat");
    assert!(gpu.world().get::<InstancedMaterial>(e).is_none());
    assert!(gpu.world().get::<InstancedQuarantined>(e).is_some());
    // The app keeps going: 30 frames, no exit and no more errors than the one frame in flight.
    let before = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert!(gpu.app().should_exit().is_none(), "the app asked to exit");
    let after = gpu.world().resource::<GpuErrorLog>().total;
    assert!(after - before <= 2, "new errors: {}", after - before);

    // The fix: the edited asset puts the component back.
    gpu.world_mut()
        .resource_mut::<Assets<InstancedMat>>()
        .get_mut(&mat)
        .unwrap()
        .broken = false;
    gpu.update_until("the instanced material back", 120, |w| {
        w.get::<InstancedMaterial>(e).is_some()
    });
    assert!(gpu.world().get::<MaterialQuarantine>(e).is_none());
    let total = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert_eq!(gpu.world().resource::<GpuErrorLog>().total, total);

    // Broken again -> quarantine again; then a `Modified` of the user module gives the material
    // back (it is still broken, so the quarantine comes back after the next error).
    gpu.world_mut()
        .resource_mut::<Assets<InstancedMat>>()
        .get_mut(&mat)
        .unwrap()
        .broken = true;
    gpu.update_until("the quarantine again", 300, |w| {
        w.get::<MaterialQuarantine>(e).is_some()
    });
    let module = gpu
        .world()
        .resource::<AssetServer>()
        .load::<Shader>("materials/instanced.wesl");
    gpu.world_mut()
        .write_message(AssetEvent::<Shader>::Modified { id: module.id() });
    gpu.update_until("the module fix", 10, |w| {
        w.get::<InstancedMaterial>(e).is_some()
    });
    println!("the user module's Modified gave the instanced material back");

    // And the Errors panel's "Restore".
    gpu.update_until("the quarantine a third time", 300, |w| {
        w.get::<MaterialQuarantine>(e).is_some()
    });
    gpu.world_mut()
        .write_message(RestoreQuarantined(Some("instanced_mat".into())));
    gpu.update_until("the panel's Restore", 10, |w| {
        w.get::<InstancedMaterial>(e).is_some()
    });
    println!("quarantine_instanced: owner {owner}; component off, back by fix, module and Restore");
}
