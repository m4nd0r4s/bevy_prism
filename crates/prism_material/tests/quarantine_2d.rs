//! Material quarantine for `SurfaceMaterial2d` and `SpriteSurface` (prism-0cz.46, `2d` feature):
//! a `specialize` hook that declares an extra color target the fragment does not write produces a
//! **real** wgpu error at the draw. The label (`prism_material_<name>_2d` / `_sprite`) finds the
//! owner; the `Mesh2d` entity switches to the 2D error material (checkerboard), the sprite loses
//! its material and turns magenta, the app keeps running, and the fix (the edited asset) or the
//! Errors panel's "Restore" gives both back.
//!
//!   cargo test -p prism_material --features 2d,prism_test/2d --test quarantine_2d

use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::{ColorTargetState, ColorWrites};
use bevy::sprite_render::SpriteMaterial;
use prism_bevy_compat::material::{
    MeshVertexBufferLayoutRef, RenderPipelineDescriptor, SpecializedMeshPipelineError,
    TextureFormat,
};
use prism_bevy_compat::material2d::{Material2dKey, Material2dPipeline};
use prism_gpu::{GpuErrorLog, GpuErrorQuarantine};
use prism_material::prelude::*;
use prism_material::{ErrorMaterial2d, MaterialQuarantine, RestoreQuarantined};
use prism_test::GpuTestContext;

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/paint2d.wesl", specialize = extra_target)]
struct Paint2d {
    #[param]
    tint: LinearRgba,
    #[texture]
    pattern: Option<Handle<Image>>,
    #[variant]
    stripes: bool,
    #[variant]
    broken: bool,
}

#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/passthrough.wesl", specialize = extra_target_sprite)]
struct Passthrough {
    #[variant]
    broken: bool,
}

fn extra_target(
    _p: &Material2dPipeline,
    d: &mut RenderPipelineDescriptor,
    _l: &MeshVertexBufferLayoutRef,
    key: Material2dKey<Paint2d>,
) -> Result<(), SpecializedMeshPipelineError> {
    add_target(d, key.bind_group_data.broken);
    Ok(())
}

fn extra_target_sprite(
    _p: &Material2dPipeline,
    d: &mut RenderPipelineDescriptor,
    _l: &MeshVertexBufferLayoutRef,
    key: Material2dKey<Passthrough>,
) -> Result<(), SpecializedMeshPipelineError> {
    add_target(d, key.bind_group_data.broken);
    Ok(())
}

/// With `broken`, a second color target that the fragment does not write.
fn add_target(d: &mut RenderPipelineDescriptor, broken: bool) {
    if broken && let Some(f) = d.fragment.as_mut() {
        f.targets.push(Some(ColorTargetState {
            format: TextureFormat::Rgba8Unorm,
            blend: None,
            write_mask: ColorWrites::ALL,
        }));
    }
}

#[test]
fn quarantine_2d_and_sprite() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_surface_material_2d::<Paint2d>()
        .add_sprite_surface::<Passthrough>();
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
    gpu.spawn((Camera2d, RenderTarget::Image(target.into()), Msaa::Off));
    let quad = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(24.0, 24.0));
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<Paint2d>>()
        .add(Paint2d {
            tint: LinearRgba::new(0.9, 0.5, 0.2, 1.0),
            pattern: None,
            stripes: false,
            broken: true,
        });
    let smat = gpu
        .world_mut()
        .resource_mut::<Assets<Passthrough>>()
        .add(Passthrough { broken: true });
    let mesh_entities: Vec<Entity> = (0..2)
        .map(|i| {
            gpu.spawn((
                Mesh2d(quad.clone()),
                MeshMaterial2d(mat.clone()),
                Transform::from_xyz(-20.0 + 10.0 * i as f32, 10.0, 0.0),
            ))
        })
        .collect();
    let tint = Color::srgb(0.2, 0.9, 0.3);
    let sprite = gpu.spawn((
        Sprite {
            custom_size: Some(Vec2::splat(20.0)),
            color: tint,
            ..default()
        },
        SpriteMaterial(smat.clone()),
        Transform::from_xyz(15.0, -15.0, 0.0),
    ));

    gpu.update_until("the 2D and sprite quarantine", 300, |w| {
        w.get::<MaterialQuarantine>(mesh_entities[0]).is_some()
            && w.get::<MaterialQuarantine>(sprite).is_some()
    });
    let log = gpu.world().resource::<GpuErrorLog>().clone();
    let owners: Vec<String> = log
        .entries
        .iter()
        .filter(|r| r.quarantined)
        .filter_map(|r| r.owner.clone())
        .collect();
    println!("owners: {owners:?}");
    assert!(owners.iter().any(|o| o == "prism_material_paint2d_2d"));
    assert!(
        owners
            .iter()
            .any(|o| o == "prism_material_passthrough_sprite")
    );
    // Mesh2d: the checkerboard.
    let error = gpu.world().resource::<ErrorMaterial2d>().0.clone();
    for &e in &mesh_entities {
        let w = gpu.world();
        assert!(w.get::<MeshMaterial2d<Paint2d>>(e).is_none());
        assert_eq!(
            w.get::<MeshMaterial2d<ColorMaterial>>(e)
                .map(|m| m.0.clone()),
            Some(error.clone())
        );
        assert_eq!(w.get::<MaterialQuarantine>(e).unwrap().material, "paint2d");
    }
    // Sprite: no material, magenta.
    {
        let w = gpu.world();
        assert!(w.get::<SpriteMaterial<Passthrough>>(sprite).is_none());
        assert_eq!(
            w.get::<Sprite>(sprite).unwrap().color,
            Color::srgb(1.0, 0.0, 1.0)
        );
        assert_eq!(
            w.get::<MaterialQuarantine>(sprite).unwrap().material,
            "passthrough"
        );
    }
    // The app keeps going.
    let before = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert!(gpu.app().should_exit().is_none(), "the app asked to exit");
    let after = gpu.world().resource::<GpuErrorLog>().total;
    assert!(after - before <= 4, "new errors: {}", after - before);

    // The fix: edit both assets.
    gpu.world_mut()
        .resource_mut::<Assets<Paint2d>>()
        .get_mut(&mat)
        .unwrap()
        .broken = false;
    gpu.world_mut()
        .resource_mut::<Assets<Passthrough>>()
        .get_mut(&smat)
        .unwrap()
        .broken = false;
    gpu.update_until("the 2D materials back", 120, |w| {
        w.get::<MeshMaterial2d<Paint2d>>(mesh_entities[0]).is_some()
            && w.get::<SpriteMaterial<Passthrough>>(sprite).is_some()
    });
    gpu.update_n(30);
    for &e in &mesh_entities {
        let w = gpu.world();
        assert_eq!(
            w.get::<MeshMaterial2d<Paint2d>>(e).map(|m| m.0.id()),
            Some(mat.id())
        );
        assert!(w.get::<MaterialQuarantine>(e).is_none());
        assert!(w.get::<MeshMaterial2d<ColorMaterial>>(e).is_none());
    }
    assert_eq!(
        gpu.world().get::<Sprite>(sprite).unwrap().color,
        tint,
        "tint restored"
    );
    assert!(gpu.world().get::<MaterialQuarantine>(sprite).is_none());
    let total = gpu.world().resource::<GpuErrorLog>().total;
    gpu.update_n(30);
    assert_eq!(
        gpu.world().resource::<GpuErrorLog>().total,
        total,
        "errors after the fix"
    );

    // Broken again -> quarantine again; the panel's "Restore" gives both back.
    gpu.world_mut()
        .resource_mut::<Assets<Paint2d>>()
        .get_mut(&mat)
        .unwrap()
        .broken = true;
    gpu.world_mut()
        .resource_mut::<Assets<Passthrough>>()
        .get_mut(&smat)
        .unwrap()
        .broken = true;
    gpu.update_until("the quarantine again", 300, |w| {
        w.get::<MaterialQuarantine>(mesh_entities[1]).is_some()
            && w.get::<MaterialQuarantine>(sprite).is_some()
    });
    gpu.world_mut().write_message(RestoreQuarantined(None));
    gpu.update_until("the panel's Restore", 10, |w| {
        w.get::<MeshMaterial2d<Paint2d>>(mesh_entities[1]).is_some()
            && w.get::<SpriteMaterial<Passthrough>>(sprite).is_some()
    });
    println!("quarantine_2d: checkerboard and magenta sprite, back by fix and by Restore");
}
