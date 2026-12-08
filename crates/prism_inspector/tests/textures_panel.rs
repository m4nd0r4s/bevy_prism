//! prism-0cz.24: the Textures panel shows arrays, 3D and non-filterable textures (one layer or
//! slice at a time) and reads their texels from the GPU; formats with no viewer (integer) still
//! have the manual readout.
//!
//!   cargo test -p prism_inspector --test textures_panel

use bevy::asset::RenderAssetUsages;
use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_bevy_compat::render::render_resource::{Extent3d, TextureDimension, TextureUsages};
use prism_gpu::TextureFormat;
use prism_inspector::panels::textures::{
    ContextViewer, ProbeButton, ProbeField, TexelText, ViewControl,
};
use prism_inspector::widgets::{TextureView, ViewKind};
use prism_inspector::{InspectorPlugin, InspectorUiCommand, Panel};
use prism_test::GpuTestContext;

const STORAGE: TextureUsages = TextureUsages::TEXTURE_BINDING
    .union(TextureUsages::COPY_DST)
    .union(TextureUsages::STORAGE_BINDING);

fn image(
    size: (u32, u32, u32),
    dim: TextureDimension,
    format: TextureFormat,
    data: Vec<u8>,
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
    img.texture_descriptor.usage = STORAGE;
    img
}

fn coded(w: u32, h: u32, d: u32) -> Vec<u8> {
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

fn texel_text(gpu: &mut GpuTestContext) -> String {
    let w = gpu.world_mut();
    w.query_filtered::<&Text, With<TexelText>>()
        .single(w)
        .map(|t| t.0.clone())
        .unwrap_or_default()
}

fn set_field(gpu: &mut GpuTestContext, field: usize, value: f32) {
    let e = {
        let w = gpu.world_mut();
        w.query::<(Entity, &ProbeField)>()
            .iter(w)
            .find(|(_, f)| f.0 == field)
            .map(|(e, _)| e)
            .unwrap_or_else(|| panic!("probe field {field}"))
    };
    gpu.world_mut().trigger(ValueChange {
        source: e,
        value,
        is_final: true,
    });
    gpu.update();
}

fn read(gpu: &mut GpuTestContext) {
    let e = {
        let w = gpu.world_mut();
        w.query_filtered::<Entity, With<ProbeButton>>()
            .single(w)
            .unwrap()
    };
    gpu.world_mut().trigger(Activate { entity: e });
}

fn views(gpu: &mut GpuTestContext) -> Vec<TextureView> {
    let w = gpu.world_mut();
    w.query_filtered::<&TextureView, Without<ContextViewer>>()
        .iter(w)
        .cloned()
        .collect()
}

#[test]
fn textures_panel_shows_arrays_3d_and_reads_gpu_texels() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app().add_plugins(InspectorPlugin);
    let mut images = gpu.world_mut().resource_mut::<Assets<Image>>();
    let target = images.add(Image::new_target_texture(
        800,
        700,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    let r32 = images.add(image(
        (4, 4, 1),
        TextureDimension::D2,
        TextureFormat::R32Float,
        coded(4, 4, 1),
    ));
    let array = images.add(image(
        (4, 4, 3),
        TextureDimension::D2,
        TextureFormat::R32Float,
        coded(4, 4, 3),
    ));
    let uints: Vec<u8> = (0..4u32)
        .flat_map(|i| (i * 1000 + 7).to_le_bytes())
        .collect();
    let uint = images.add(image(
        (2, 2, 1),
        TextureDimension::D2,
        TextureFormat::R32Uint,
        uints,
    ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target,
            scale_factor: 1.0,
        }),
    ));
    gpu.update_n(3);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Textures));
    // The model fills in after the inspector opens: select once it lists the textures.
    gpu.update_until("the texture list", 120, |w| {
        w.resource::<prism_inspector_core::InspectorModel>()
            .textures
            .iter()
            .any(|t| t.name.starts_with("Image#"))
    });
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectTexture(r32.id()));
    let r32_id = r32.id();
    gpu.update_until("the R32Float viewer", 120, |w| {
        w.query_filtered::<&TextureView, Without<ContextViewer>>()
            .iter(w)
            .any(|v| v.image.id() == r32_id)
    });
    gpu.update_n(2);

    // A non-filterable 2D texture: the `textureLoad` viewer, no layer control; the manual readout
    // reads the exact texel from the GPU.
    assert_eq!(views(&mut gpu)[0].kind, ViewKind::Load2d);
    assert_eq!(views(&mut gpu)[0].format_channels, 1);
    {
        let w = gpu.world_mut();
        assert!(w.query::<&ViewControl>().iter(w).all(|c| c.0 != 6));
    }
    set_field(&mut gpu, 0, 3.0);
    set_field(&mut gpu, 1, 2.0);
    read(&mut gpu);
    gpu.update_until("the readout", 240, |w| {
        w.query_filtered::<&Text, With<TexelText>>()
            .single(w)
            .is_ok_and(|t| t.0.contains("(GPU)"))
    });
    assert_eq!(texel_text(&mut gpu), "(3, 2) = 23.0000 (GPU)");

    // A 2D array: the array viewer with a layer control; the layer reaches the viewer and the
    // readout reads that layer.
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectTexture(array.id()));
    gpu.update_until("the array viewer", 120, |w| {
        let v: Vec<_> = w
            .query_filtered::<&TextureView, Without<ContextViewer>>()
            .iter(w)
            .collect();
        v.len() == 1 && v[0].kind == ViewKind::Array
    });
    gpu.update_n(2);
    let layer = {
        let w = gpu.world_mut();
        w.query::<(Entity, &ViewControl)>()
            .iter(w)
            .find(|(_, c)| c.0 == 6)
            .map(|(e, _)| e)
            .expect("layer control")
    };
    gpu.world_mut().trigger(ValueChange {
        source: layer,
        value: 2.0f32,
        is_final: true,
    });
    gpu.update_n(2);
    assert_eq!(views(&mut gpu)[0].layer, 2);
    set_field(&mut gpu, 0, 1.0);
    set_field(&mut gpu, 1, 3.0);
    set_field(&mut gpu, 2, 2.0);
    read(&mut gpu);
    gpu.update_until("the layer readout", 240, |w| {
        w.query_filtered::<&Text, With<TexelText>>()
            .single(w)
            .is_ok_and(|t| t.0.contains("layer 2") && t.0.contains("(GPU)"))
    });
    assert_eq!(texel_text(&mut gpu), "(1, 3, layer 2) = 231.0000 (GPU)");

    // An integer format has no viewer; the readout shows exact integers.
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectTexture(uint.id()));
    gpu.update_until("no viewer", 120, |w| {
        w.query::<&TextureView>().iter(w).count() == 0
            && w.query::<&ProbeButton>().iter(w).count() == 1
    });
    gpu.update_n(2);
    set_field(&mut gpu, 0, 1.0);
    set_field(&mut gpu, 1, 1.0);
    read(&mut gpu);
    gpu.update_until("the integer readout", 240, |w| {
        w.query_filtered::<&Text, With<TexelText>>()
            .single(w)
            .is_ok_and(|t| t.0.contains("(GPU)"))
    });
    assert_eq!(texel_text(&mut gpu), "(1, 1) = 3007 (GPU)");
    drop((r32, array, uint));
}
