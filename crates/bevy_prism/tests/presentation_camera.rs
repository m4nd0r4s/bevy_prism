//! `presentation_camera_no_shadow_views` (prism-aov.47, `docs/phase-4-design.md` §7 wave 4): in
//! the render world, the examples' offscreen presentation camera has no shadow views; only the
//! scene camera has the directional light's cascades. Holds for both presentations (3D without
//! the `inspector` feature, 2D + UI with it).
//!
//!   cargo test -p bevy_prism --test presentation_camera
//!   cargo test -p bevy_prism --features inspector --test presentation_camera

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::light::CascadeShadowConfigBuilder;
use bevy::pbr::ViewLightEntities;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::sync_world::MainEntity;
use bevy_prism::example::spawn_presentation_camera;
use prism_gpu::TextureFormat;
use prism_test::GpuTestContext;

#[test]
fn presentation_camera_no_shadow_views() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP: no GPU adapter");
        return;
    };
    let target = |gpu: &mut GpuTestContext| {
        gpu.world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                160,
                120,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ))
    };
    let scene_img = target(&mut gpu);
    let present_img = target(&mut gpu);
    let sphere = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Sphere::new(0.5));
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    gpu.spawn((Mesh3d(sphere), MeshMaterial3d(mat)));
    gpu.spawn((
        DirectionalLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(1.0, 2.0, 1.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            num_cascades: 4,
            maximum_distance: 10.0,
            ..default()
        }
        .build(),
    ));
    let scene = gpu.spawn((
        Camera3d::default(),
        RenderTarget::Image(ImageRenderTarget {
            handle: scene_img.clone(),
            scale_factor: 1.0,
        }),
        Transform::from_xyz(0.0, 1.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let present = spawn_presentation_camera(
        gpu.world_mut(),
        scene_img,
        1000,
        RenderTarget::Image(ImageRenderTarget {
            handle: present_img.clone(),
            scale_factor: 1.0,
        }),
    );
    // The presentation shows the scene (it is not black).
    let img = gpu.capture_target(&present_img);
    assert!(img.data.chunks(4).any(|p| p[0] > 0 || p[1] > 0 || p[2] > 0));

    let render = gpu.app().get_sub_app_mut(RenderApp).expect("render world");
    let world = render.world_mut();
    let mut q = world.query::<(&MainEntity, Option<&ViewLightEntities>)>();
    let views: Vec<(Entity, usize)> = q
        .iter(world)
        .map(|(m, l)| (m.id(), l.map_or(0, |l| l.lights.len())))
        .collect();
    let of = |e: Entity| views.iter().find(|(m, _)| *m == e).map_or(0, |(_, n)| *n);
    println!(
        "shadow views: scene {}, presentation {}",
        of(scene),
        of(present)
    );
    assert_eq!(
        of(scene),
        4,
        "the scene camera has the 4 cascades: {views:?}"
    );
    assert_eq!(
        of(present),
        0,
        "the presentation has no shadow views: {views:?}"
    );
}
