//! `material_quarantine` (prism-0cz.23, `docs/phase-5-design.md` §5.6): a material whose
//! `specialize` (user hook) declares an extra color target that the fragment does not write produces
//! a **real** wgpu error when the pipeline is created. Prism's handler finds the owner by the label
//! (`prism_material_<name>_<pass>`), returns `Ignore`, the entities with the material switch to the
//! error material (magenta checkerboard) and the app keeps going; the fix (the edited material)
//! restores the material.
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

/// With `broken`, a second color target that the fragment does not write.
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
        println!("SKIP (no GPU adapter)");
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

    gpu.update_until("the material quarantine", 300, |w| {
        w.get::<MaterialQuarantine>(cubes[0]).is_some()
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
        owner.starts_with("prism_material_broken_target_"),
        "owner: {owner}"
    );
    // The two entities with the error material (magenta checkerboard).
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
    // The app keeps going: 30 frames without new errors.
    let before = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert!(gpu.app().should_exit().is_none(), "the app asked to exit");
    let after = gpu.world().resource::<GpuErrorLog>().total;
    assert!(
        after - before <= 2,
        "new errors after the quarantine: {}",
        after - before
    );
    // The inspector model: a GPU error from the material, in quarantine.
    refresh_now(gpu.world_mut());
    let m = gpu.world().resource::<InspectorModel>().clone();
    let e = m
        .errors
        .iter()
        .find(|e| e.source == ErrorSource::Gpu && e.owner == "material broken_target")
        .expect("material ErrorEntry");
    assert!(e.quarantined);
    // The fix: the edited material (without the extra target) goes back to the entities.
    gpu.world_mut()
        .resource_mut::<Assets<BrokenTarget>>()
        .get_mut(&mat)
        .unwrap()
        .broken = false;
    gpu.update_until("the material back", 120, |w| {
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
        "errors after the fix"
    );
    // Broken again: the quarantine comes back; the Errors panel's "Restore" returns the material
    // (which goes back into quarantine when the error reappears).
    gpu.world_mut()
        .resource_mut::<Assets<BrokenTarget>>()
        .get_mut(&mat)
        .unwrap()
        .broken = true;
    gpu.update_until("the quarantine again", 300, |w| {
        w.get::<MaterialQuarantine>(cubes[1]).is_some()
    });
    gpu.world_mut()
        .write_message(InspectorCommand::RestoreMaterials(Some(
            "broken_target".into(),
        )));
    gpu.update_until("the panel's Restore", 10, |w| {
        w.get::<MeshMaterial3d<BrokenTarget>>(cubes[1]).is_some()
    });
    println!("material_quarantine: owner {owner}; 2 entities on the checkerboard and back");
}
