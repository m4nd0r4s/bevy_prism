//! prism-0cz.54: the inspector reads `MaterialGlobals` buffers (they have `COPY_SRC`) and a buffer
//! created without `COPY_SRC` is reported as "not readable (no COPY_SRC)" instead of encoding a
//! copy that fails validation (which quits the app).
//!
//!   cargo test -p prism_inspector_core --test buffers_readback

use bevy::prelude::*;
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer};
use prism_gpu::globals::{MaterialGlobals, MaterialGlobalsAppExt, globals_handle};
use prism_gpu::{GpuBufferDesc, ReadbackError};
use prism_inspector_core::*;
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

fn read(gpu: &mut GpuTestContext, buffer: AssetId<ShaderBuffer>, rows: u64) {
    gpu.world_mut().write_message(InspectorCommand::ReadBuffer {
        buffer,
        rows: 0..rows,
    });
    gpu.update();
}

fn view(gpu: &mut GpuTestContext, name: &str) -> Option<BufferView> {
    refresh_now(gpu.world_mut());
    gpu.world()
        .resource::<InspectorModel>()
        .buffers
        .iter()
        .find(|b| b.name == name)
        .and_then(|b| b.view.clone())
}

fn assert_no_render_error(gpu: &GpuTestContext) {
    assert!(
        gpu.world()
            .get_resource::<Messages<AppExit>>()
            .is_none_or(|m| m.is_empty())
    );
    assert!(
        gpu.logs_containing("Caught rendering error").is_empty(),
        "{:?}",
        gpu.logs()
    );
    assert!(
        gpu.logs_containing("Validation").is_empty(),
        "{:?}",
        gpu.logs()
    );
}

#[test]
fn globals_buffer_is_readable() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP globals_buffer_is_readable: no GPU adapter");
        return;
    };
    gpu.app()
        .add_plugins(InspectorCorePlugin)
        .insert_resource(Weather::default())
        .add_material_globals::<Weather>();
    let id = globals_handle::<Weather>().id();
    gpu.update_n(2);
    read(&mut gpu, id, 4);
    gpu.update_until("the globals read", 60, |w| {
        refresh_now(w);
        w.resource::<InspectorModel>().buffers.iter().any(|b| {
            b.name == "prism_globals_weather" && b.view.as_ref().is_some_and(|v| v.bytes.is_some())
        })
    });
    let v = view(&mut gpu, "prism_globals_weather").expect("view");
    assert_eq!(v.error, None);
    let bytes = v.bytes.expect("bytes");
    let f: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect();
    assert_eq!(f[..4], [1.0, 2.0, 3.0, 4.0]);
    assert_no_render_error(&gpu);
}

#[test]
fn buffer_without_copy_src_reports_and_keeps_running() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP buffer_without_copy_src_reports_and_keeps_running: no GPU adapter");
        return;
    };
    gpu.app().add_plugins(InspectorCorePlugin);
    let buf = gpu.buffer_desc(
        GpuBufferDesc::from_data(vec![1.0f32; 64])
            .usage(BufferUsages::STORAGE | BufferUsages::COPY_DST)
            .label("no_copy_src"),
    );
    gpu.update_n(2);
    read(&mut gpu, buf.id(), 16);
    gpu.update_until("the read error", 60, |w| {
        refresh_now(w);
        w.resource::<InspectorModel>()
            .buffers
            .iter()
            .any(|b| b.name == "no_copy_src" && b.view.as_ref().is_some_and(|v| v.error.is_some()))
    });
    // The app keeps running (no validation error) and the view stays without data.
    gpu.update_n(30);
    let v = view(&mut gpu, "no_copy_src").expect("view");
    assert_eq!(v.error.as_deref(), Some("not readable (no COPY_SRC)"));
    assert_eq!(v.bytes, None);
    assert!(gpu.app().should_exit().is_none());
    assert_no_render_error(&gpu);
    // The error is the typed component on the read entity.
    let w = gpu.world_mut();
    let errors: Vec<ReadbackError> = w.query::<&ReadbackError>().iter(w).copied().collect();
    assert_eq!(errors, [ReadbackError::NoCopySrc]);
}
