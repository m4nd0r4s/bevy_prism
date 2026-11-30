//! prism-0cz.24: `ReadTexel` of a GPU-only texture returns the value by a one-texel readback.
//! The textures are filled with values that encode their coordinates (so a wrong layer, slice or
//! row shows up) and are marked as storage targets, which makes the inspector read them from the
//! GPU instead of from the CPU copy.
//!
//!   cargo test -p prism_inspector_core --test texel_readback

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{Extent3d, TextureDimension, TextureUsages};
use prism_gpu::TextureFormat;
use prism_inspector_core::*;
use prism_test::GpuTestContext;

fn image(
    size: (u32, u32, u32),
    dim: TextureDimension,
    format: TextureFormat,
    data: Vec<u8>,
    usage: TextureUsages,
) -> Image {
    let mut img = Image::new(
        Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: size.2,
        },
        dim,
        data,
        format,
        RenderAssetUsages::default(),
    );
    img.texture_descriptor.usage = usage;
    img
}

const STORAGE: TextureUsages = TextureUsages::TEXTURE_BINDING
    .union(TextureUsages::COPY_DST)
    .union(TextureUsages::COPY_SRC)
    .union(TextureUsages::STORAGE_BINDING);

/// `f32` texels that encode `layer * 100 + y * 10 + x`.
fn coded_f32(w: u32, h: u32, d: u32) -> Vec<u8> {
    let mut v = Vec::new();
    for z in 0..d {
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&((z * 100 + y * 10 + x) as f32).to_le_bytes());
            }
        }
    }
    v
}

fn read(
    gpu: &mut GpuTestContext,
    image: AssetId<Image>,
    pos: UVec2,
    mip: u32,
    layer: u32,
) -> TexelValue {
    gpu.world_mut().write_message(InspectorCommand::ReadTexel {
        image,
        pos,
        mip,
        layer,
    });
    gpu.update();
    gpu.update_until("the texel", 240, |w| {
        w.resource::<InspectorState>()
            .texel()
            .is_some_and(|t| t.source != TexelSource::Pending)
    });
    gpu.world()
        .resource::<InspectorState>()
        .texel()
        .cloned()
        .expect("texel")
}

#[test]
fn texel_of_gpu_only_textures_comes_from_the_gpu() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP texel_of_gpu_only_textures_comes_from_the_gpu: no GPU adapter");
        return;
    };
    gpu.app().add_plugins(InspectorCorePlugin);
    let mut images = gpu.world_mut().resource_mut::<Assets<Image>>();
    // R32Float 4x4 (non-filterable), 2D array 4x4x3 of Rgba8, 3D 4x4x4 of R32Float.
    let r32 = images.add(image(
        (4, 4, 1),
        TextureDimension::D2,
        TextureFormat::R32Float,
        coded_f32(4, 4, 1),
        STORAGE,
    ));
    let mut rgba = Vec::new();
    for layer in 0..3u8 {
        for _ in 0..16 {
            rgba.extend_from_slice(&[layer * 100, 50, 255 - layer, 255]);
        }
    }
    let array = images.add(image(
        (4, 4, 3),
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        rgba,
        STORAGE,
    ));
    let vol = images.add(image(
        (4, 4, 4),
        TextureDimension::D3,
        TextureFormat::R32Float,
        coded_f32(4, 4, 4),
        STORAGE,
    ));
    // A render target with two mips, one without COPY_SRC, and a plain image (CPU copy).
    let mut with_mips = Image::new_target_texture(8, 8, TextureFormat::Rgba8Unorm, None);
    with_mips.texture_descriptor.mip_level_count = 2;
    // No initial fill (it would have to cover both mips).
    with_mips.data = None;
    let with_mips = images.add(with_mips);
    // The usual render target recipe (`TEXTURE_BINDING | COPY_DST | RENDER_ATTACHMENT`, no
    // `COPY_SRC`) is readable, and one without `TEXTURE_BINDING` says why it is not.
    let target = images.add(Image::new_target_texture(
        4,
        4,
        TextureFormat::Rgba8Unorm,
        None,
    ));
    let mut no_binding = Image::new_target_texture(4, 4, TextureFormat::Rgba8Unorm, None);
    no_binding.texture_descriptor.usage =
        TextureUsages::COPY_DST | TextureUsages::RENDER_ATTACHMENT;
    let no_binding = images.add(no_binding);
    // An unsigned integer texture (exact values).
    let mut uints = Vec::new();
    for i in 0..4u32 {
        uints.extend_from_slice(&(i * 1000 + 7).to_le_bytes());
    }
    let uint = images.add(image(
        (2, 2, 1),
        TextureDimension::D2,
        TextureFormat::R32Uint,
        uints,
        STORAGE,
    ));
    let plain = images.add(Image::new_fill(
        Extent3d {
            width: 2,
            height: 2,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[255, 0, 0, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    let ids = [
        &r32,
        &array,
        &vol,
        &with_mips,
        &target,
        &no_binding,
        &plain,
        &uint,
    ]
    .map(|h| h.id());
    let [
        r32_id,
        array_id,
        vol_id,
        mips_id,
        target_id,
        no_binding_id,
        plain_id,
        uint_id,
    ] = ids;
    gpu.update_n(3);

    // The model tells how each one is viewed and sampled.
    refresh_now(gpu.world_mut());
    let m = gpu.world().resource::<InspectorModel>().clone();
    let by = |id| {
        m.textures
            .iter()
            .find(|t| t.id == id)
            .expect("texture")
            .clone()
    };
    let (a, b, c) = (by(r32_id), by(array_id), by(vol_id));
    assert_eq!(
        (a.view, a.sample),
        (ViewDimension::D2, SampleKind::UnfilterableFloat)
    );
    assert_eq!(
        (b.view, b.sample),
        (ViewDimension::D2Array, SampleKind::FilterableFloat)
    );
    assert_eq!(
        (c.view, c.sample),
        (ViewDimension::D3, SampleKind::UnfilterableFloat)
    );
    assert!(a.gpu_written && !a.cpu_data && b.gpu_written && c.gpu_written);

    // R32Float: the value of the exact texel, a single channel.
    let v = read(&mut gpu, r32_id, UVec2::new(3, 2), 0, 0);
    assert_eq!(v.source, TexelSource::Gpu, "{v:?}");
    assert_eq!(v.value.expect("value").red, 23.0);
    assert_eq!((v.channels, v.integer), (1, false));
    assert_eq!(v.describe(), "(3, 2) = 23.0000 (GPU)");

    // The layer of an array texture: three layers, three different colors.
    for layer in 0..3u32 {
        let v = read(&mut gpu, array_id, UVec2::new(1, 1), 0, layer);
        assert_eq!(v.source, TexelSource::Gpu, "{v:?}");
        let c = v.value.expect("value");
        assert!(
            (c.red - (layer * 100) as f32 / 255.0).abs() < 1e-3
                && (c.blue - (255 - layer) as f32 / 255.0).abs() < 1e-3,
            "layer {layer}: {c:?}"
        );
    }
    let v = read(&mut gpu, array_id, UVec2::new(1, 1), 0, 2);
    assert!(
        v.describe().starts_with("(1, 1, layer 2) = 0.7843"),
        "{}",
        v.describe()
    );

    // The slice of a 3D texture: z * 100 + y * 10 + x.
    let v = read(&mut gpu, vol_id, UVec2::new(1, 2), 0, 3);
    assert_eq!(v.value.expect("value").red, 321.0);
    let v = read(&mut gpu, vol_id, UVec2::new(3, 0), 0, 1);
    assert_eq!(v.value.expect("value").red, 103.0);

    // A render target with mips: mip 1 is read from the GPU (the CPU copy has only mip 0); mip 2
    // does not exist and says so.
    let v = read(&mut gpu, mips_id, UVec2::new(3, 3), 1, 0);
    assert_eq!(v.source, TexelSource::Gpu, "{v:?}");
    let v = read(&mut gpu, mips_id, UVec2::new(0, 0), 2, 0);
    assert!(
        matches!(&v.source, TexelSource::Unavailable(w) if w.contains("mip 2")),
        "{v:?}"
    );

    // Out of range and no TEXTURE_BINDING: an explanation, not a validation error (the app keeps
    // going). A target without `COPY_SRC` reads fine.
    let v = read(&mut gpu, r32_id, UVec2::new(9, 9), 0, 0);
    assert!(
        matches!(&v.source, TexelSource::Unavailable(w) if w.contains("outside")),
        "{v:?}"
    );
    let v = read(&mut gpu, target_id, UVec2::new(1, 1), 0, 0);
    assert_eq!(v.source, TexelSource::Gpu, "{v:?}");
    assert_eq!(v.value, Some(LinearRgba::new(0.0, 0.0, 0.0, 0.0)));
    let v = read(&mut gpu, no_binding_id, UVec2::new(0, 0), 0, 0);
    assert!(
        matches!(&v.source, TexelSource::Unavailable(w) if w.contains("TEXTURE_BINDING")),
        "{v:?}"
    );
    assert!(v.describe().contains("TEXTURE_BINDING"));

    // Integers are exact and shown without decimals.
    let v = read(&mut gpu, uint_id, UVec2::new(1, 1), 0, 0);
    assert_eq!((v.channels, v.integer), (1, true), "{v:?}");
    assert_eq!(v.value.unwrap().red, 3007.0);
    assert_eq!(v.describe(), "(1, 1) = 3007 (GPU)");

    // A plain image keeps the immediate CPU path.
    gpu.world_mut().write_message(InspectorCommand::ReadTexel {
        image: plain_id,
        pos: UVec2::new(1, 1),
        mip: 0,
        layer: 0,
    });
    gpu.update();
    let v = gpu
        .world()
        .resource::<InspectorState>()
        .texel()
        .cloned()
        .unwrap();
    assert_eq!(v.source, TexelSource::Cpu);
    assert!((v.value.unwrap().red - 1.0).abs() < 1e-3);

    // Still readable after the failures (the staging buffer was not left mapped).
    let v = read(&mut gpu, r32_id, UVec2::new(0, 1), 0, 0);
    assert_eq!(v.value.expect("value").red, 10.0);
    drop((r32, array, vol, with_mips, target, no_binding, plain, uint));
}

#[test]
fn a_newer_request_wins_over_an_older_one() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP a_newer_request_wins_over_an_older_one: no GPU adapter");
        return;
    };
    gpu.app().add_plugins(InspectorCorePlugin);
    let h = gpu.world_mut().resource_mut::<Assets<Image>>().add(image(
        (4, 4, 1),
        TextureDimension::D2,
        TextureFormat::R32Float,
        coded_f32(4, 4, 1),
        STORAGE,
    ));
    gpu.update_n(3);
    // Two requests in the same frame: only the second one is shown.
    for x in [1, 2] {
        gpu.world_mut().write_message(InspectorCommand::ReadTexel {
            image: h.id(),
            pos: UVec2::new(x, 0),
            mip: 0,
            layer: 0,
        });
    }
    gpu.update();
    gpu.update_until("the texel", 240, |w| {
        w.resource::<InspectorState>()
            .texel()
            .is_some_and(|t| t.source == TexelSource::Gpu)
    });
    let v = gpu
        .world()
        .resource::<InspectorState>()
        .texel()
        .cloned()
        .unwrap();
    assert_eq!((v.pos.x, v.value.unwrap().red), (2, 2.0));
}
