//! prism-0cz.24: the texture viewers that use `textureLoad`: a 2D texture a sampler cannot filter
//! (`R32Float`, drawn gray), a layer of a 2D array and a slice of a 3D texture. Each one is
//! rendered (UI into an image) and checked against the values the texture was filled with.
//!
//!   cargo test -p prism_inspector --test texture_viewers

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::prelude::*;
use prism_gpu::TextureFormat;
use prism_inspector::widgets::*;
use prism_test::GpuTestContext;

fn ctx(name: &str) -> Option<GpuTestContext> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    gpu.app()
        .add_plugins((FeathersPlugins, InspectorWidgetsPlugin))
        .insert_resource(UiTheme(create_dark_theme()));
    Some(gpu)
}

fn with_commands<R>(
    gpu: &mut GpuTestContext,
    f: impl FnOnce(&mut Commands, &InspectorFonts) -> R,
) -> R {
    let fonts = gpu.world().resource::<InspectorFonts>().clone();
    let w = gpu.world_mut();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let r = {
        let mut c = Commands::new(&mut q, w);
        f(&mut c, &fonts)
    };
    q.apply(w);
    r
}

/// sRGB (byte) of a linear value, as the `Rgba8UnormSrgb` target stores it.
fn to_srgb8(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    s * 255.0
}

#[test]
fn widget_texture_view_load_array_and_volume() {
    let Some(mut gpu) = ctx("widget_texture_view_load_array_and_volume") else {
        return;
    };
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            512,
            128,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    use bevy::render::render_resource::{Extent3d, TextureDimension};
    let make = |size: (u32, u32, u32), dim, format, data: Vec<u8>| {
        Image::new(
            Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: size.2,
            },
            dim,
            data,
            format,
            bevy::asset::RenderAssetUsages::default(),
        )
    };
    let f32s = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    // R32Float 2x2: 0, 0.25 / 0.5, 1 (linear gray).
    let r32 = make(
        (2, 2, 1),
        TextureDimension::D2,
        TextureFormat::R32Float,
        f32s(&[0.0, 0.25, 0.5, 1.0]),
    );
    // Rgba32Float 2x2x2 array: layer 0 red, layer 1 green.
    let mut arr = Vec::new();
    for layer in 0..2 {
        for _ in 0..4 {
            arr.extend(f32s(if layer == 0 {
                &[1.0, 0.0, 0.0, 1.0]
            } else {
                &[0.0, 1.0, 0.0, 1.0]
            }));
        }
    }
    let array = make(
        (2, 2, 2),
        TextureDimension::D2,
        TextureFormat::Rgba32Float,
        arr,
    );
    // Rgba8 3D 2x2x2: slice 0 red, slice 1 blue.
    let mut vol = Vec::new();
    for slice in 0..2 {
        for _ in 0..4 {
            vol.extend_from_slice(if slice == 0 {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 255, 255]
            });
        }
    }
    let volume = make(
        (2, 2, 2),
        TextureDimension::D3,
        TextureFormat::Rgba8Unorm,
        vol,
    );
    let mut images = gpu.world_mut().resource_mut::<Assets<Image>>();
    let (r32, array, volume) = (images.add(r32), images.add(array), images.add(volume));
    let cam = gpu.spawn((
        Camera2d,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    let r = gpu.spawn((
        Node {
            width: Val::Px(512.0),
            height: Val::Px(128.0),
            flex_direction: FlexDirection::Row,
            ..default()
        },
        UiTargetCamera(cam),
    ));
    with_commands(&mut gpu, |c, _| {
        let view = |image: &Handle<Image>, kind, channels, layer| {
            let mut v = TextureView::new(image.clone()).with_kind(kind, channels);
            v.layer = layer;
            v
        };
        spawn_texture_view(c, r, view(&r32, ViewKind::Load2d, 1, 0), 128.0, 128.0);
        spawn_texture_view(c, r, view(&array, ViewKind::Array, 4, 0), 128.0, 128.0);
        spawn_texture_view(c, r, view(&array, ViewKind::Array, 4, 1), 128.0, 128.0);
        spawn_texture_view(c, r, view(&volume, ViewKind::Volume, 4, 1), 128.0, 128.0);
    });
    let img = gpu.capture_target(&target);
    let near = |px: [u8; 4], want: [u8; 3], what: &str| {
        for k in 0..3 {
            assert!(
                (px[k] as i32 - want[k] as i32).abs() <= 3,
                "{what}: {px:?}, expected {want:?}"
            );
        }
    };
    // R32Float: gray, each quadrant its value (the target is sRGB).
    for ((x, y), v) in [
        ((32, 32), 0.0),
        ((96, 32), 0.25),
        ((32, 96), 0.5),
        ((96, 96), 1.0),
    ] {
        let g = to_srgb8(v).round() as u8;
        near(
            img.pixel(x, y),
            [g, g, g],
            &format!("R32Float at ({x}, {y})"),
        );
    }
    // Array: layer 0 red, layer 1 green; volume slice 1 blue. Whole viewers, not a corner.
    for (ox, want, what) in [
        (128, [255, 0, 0], "array layer 0"),
        (256, [0, 255, 0], "array layer 1"),
        (384, [0, 0, 255], "volume slice 1"),
    ] {
        for (x, y) in [(10, 10), (118, 10), (10, 118), (118, 118), (64, 64)] {
            near(img.pixel(ox + x, y), want, &format!("{what} at ({x}, {y})"));
        }
    }
}
