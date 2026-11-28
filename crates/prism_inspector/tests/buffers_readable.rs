//! prism-0cz.54: selecting a `MaterialGlobals` buffer in the Buffers panel reads its values (the
//! buffer has `COPY_SRC`), and a buffer created without `COPY_SRC` shows "not readable (no
//! COPY_SRC)" while the app keeps running (no validation error).
//!
//!   cargo test -p prism_inspector --test buffers_readable

use bevy::prelude::*;
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer};
use prism_gpu::globals::{MaterialGlobals, MaterialGlobalsAppExt, globals_handle};
use prism_gpu::{GpuBufferDesc, GpuBytesMirror};
use prism_inspector::panels::buffers::BufferInfoText;
use prism_inspector::{InspectorPlugin, InspectorUiCommand, Panel};
use prism_inspector_core::InspectorModel;
use prism_test::GpuTestContext;

#[derive(MaterialGlobals, Resource, Clone)]
struct Weather {
    wind_dir: Vec2,
    wind_strength: f32,
    snow: f32,
}

impl Default for Weather {
    fn default() -> Self {
        Self {
            wind_dir: Vec2::new(1.0, 2.0),
            wind_strength: 3.0,
            snow: 4.0,
        }
    }
}

/// Opens the Buffers panel, waits for the model to list `id` (with `debug` there is also the
/// debug buffer, which sorts first and is the default pick) and selects it.
fn select(gpu: &mut GpuTestContext, id: AssetId<ShaderBuffer>) {
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Buffers));
    gpu.update_until("the buffer in the model", 60, |w| {
        w.resource::<InspectorModel>()
            .buffers
            .iter()
            .any(|b| b.id == id)
    });
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectBuffer(id));
    gpu.update();
}

fn info(w: &mut World) -> String {
    w.query_filtered::<&Text, With<BufferInfoText>>()
        .iter(w)
        .next()
        .map(|t| t.0.clone())
        .unwrap_or_default()
}

fn assert_running(gpu: &mut GpuTestContext) {
    assert!(gpu.app().should_exit().is_none(), "the app asked to exit");
    assert!(
        gpu.logs_containing("Caught rendering error").is_empty(),
        "{:?}",
        gpu.logs()
    );
}

#[test]
fn buffers_panel_reads_globals_buffer() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app()
        .add_plugins(InspectorPlugin)
        .insert_resource(Weather::default())
        .add_material_globals::<Weather>();
    let id = globals_handle::<Weather>().id();
    gpu.update_n(2);
    select(&mut gpu, id);
    gpu.update_until("the globals values", 60, |w| {
        w.resource::<InspectorModel>().buffers.iter().any(|b| {
            b.id == id
                && b.view
                    .as_ref()
                    .is_some_and(|v| v.bytes.as_ref().is_some_and(|b| b.len() >= 16))
        })
    });
    let m = gpu.world().resource::<InspectorModel>().clone();
    let v = m
        .buffers
        .iter()
        .find(|b| b.id == id)
        .and_then(|b| b.view.clone())
        .unwrap();
    assert_eq!(v.error, None);
    let f: Vec<f32> = v.bytes.unwrap()[..16]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    assert_eq!(f, [1.0, 2.0, 3.0, 4.0]);
    gpu.update_n(5);
    assert!(
        info(gpu.world_mut()).contains("NaN/Inf"),
        "{}",
        info(gpu.world_mut())
    );
    assert_running(&mut gpu);
}

#[test]
fn buffers_panel_shows_not_readable_without_copy_src() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    gpu.app().add_plugins(InspectorPlugin);
    let buf = gpu.buffer_desc(
        GpuBufferDesc::from_data(vec![1.0f32; 64])
            .usage(BufferUsages::STORAGE | BufferUsages::COPY_DST)
            .label("no_copy_src"),
    );
    gpu.update_n(2);
    select(&mut gpu, buf.id());
    gpu.update_until("the not readable message", 60, |w| {
        info(w).contains("not readable (no COPY_SRC)")
    });
    gpu.update_n(30);
    assert!(info(gpu.world_mut()).contains("not readable (no COPY_SRC)"));
    let w = gpu.world_mut();
    assert!(
        w.query::<&GpuBytesMirror>()
            .iter(w)
            .all(|m| m.latest().is_none())
    );
    assert_running(&mut gpu);
}
