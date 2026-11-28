//! `#[derive(MaterialGlobals)]` (prism-aov.14, `docs/phase-3-design.md` §5.1): the same
//! `Weather` resource read by a kernel (`#[kernel(globals(Weather))]`) and updated when the
//! resource changes. The material side is in `tests/surface_derive.rs` (`globals_reach_material`).
//!
//!   cargo test -p prism_material --test globals

use bevy::prelude::*;
use prism_compute::prelude::*;
use prism_gpu::GpuBuffer;
use prism_gpu::globals::{
    GlobalsBuffer, MaterialGlobals, globals_handle, globals_module_source, globals_shader_defs,
};
use prism_test::{GpuTestContext, prism_test};

#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Weather {
    wind_dir: Vec2,
    wind_strength: f32,
    snow: f32,
}

#[derive(MaterialGlobals, Resource, Default, Clone)]
#[globals(name = "sun_state", immutable)]
struct Sun {
    dir: Vec3,
    intensity: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/globals_read.wesl", globals(Weather))]
struct ReadWeather {
    #[storage(write)]
    out: GpuBuffer<f32>,
}

#[test]
fn generated_module_and_defs() {
    assert_eq!(<Weather as MaterialGlobals>::NAME, "weather");
    const { assert!(!<Weather as MaterialGlobals>::IMMUTABLE) };
    assert_eq!(<Sun as MaterialGlobals>::NAME, "sun_state");
    const { assert!(<Sun as MaterialGlobals>::IMMUTABLE) };
    let src = globals_module_source::<Weather>();
    assert!(src.contains("struct Weather {"), "{src}");
    assert!(
        src.contains(
            "@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER) \
             var<storage, read> weather: Weather;"
        ),
        "{src}"
    );
    // Vec3 + f32 = 16 bytes; Weather's auto_pad closes at 16 (vec2 + f32 + f32).
    assert_eq!(
        <<Sun as MaterialGlobals>::Gpu as prism_gpu::GpuLayout>::SIZE,
        16
    );
    let defs = globals_shader_defs::<Weather>(3, 110);
    assert_eq!(format!("{defs:?}").matches("UInt").count(), 2);
    assert_ne!(globals_handle::<Weather>(), globals_handle::<Sun>());
    // The kernel gets the binding after the fields and does not declare it in the generated module.
    let b = ReadWeather::bindings();
    assert_eq!(b.len(), 2);
    assert_eq!(
        (b[1].name, b[1].binding, b[1].external),
        ("weather", 1, true)
    );
    let (_, module) = ReadWeather::generated_module();
    assert!(!module.contains("> weather:"), "{module}");
}

#[prism_test]
fn kernel_reads_globals_and_follows_changes(gpu: &mut GpuTestContext) {
    gpu.app().insert_resource(Weather {
        wind_dir: Vec2::new(0.25, -0.5),
        wind_strength: 3.0,
        snow: 0.125,
    });
    let out = gpu.buffer(vec![0.0f32; 4]);
    let k = ReadWeather { out: out.clone() };
    gpu.run(k.clone(), Dispatch::threads(1));
    assert_eq!(gpu.read(&out), vec![0.25, -0.5, 3.0, 0.125]);
    assert!(gpu.world().contains_resource::<GlobalsBuffer<Weather>>());

    // Changing the resource re-uploads the buffer on the next frame.
    gpu.world_mut().resource_mut::<Weather>().wind_strength = 7.5;
    gpu.update_n(2);
    gpu.run(k, Dispatch::threads(1));
    assert_eq!(gpu.read(&out), vec![0.25, -0.5, 7.5, 0.125]);
}

/// prism-aov.42 (grass failing without vsync): a global changed **every frame** reaches the
/// kernel in the same frame the CPU set it. `CpuMirror` tags each readback with the rendered main
/// world frame (`frame()`); the value echoed by the kernel must be exactly that frame's (neither
/// one frame late nor early), with and without pipelined rendering. Headless = no vsync.
fn globals_arrive_on_their_frame(pipelined: bool) {
    use bevy::diagnostic::FrameCount;
    use prism_gpu::CpuMirror;
    use prism_test::GpuTestConfig;

    // The wind encodes the frame it was set in (exact in f32 up to 2^24).
    fn tick(frame: Res<FrameCount>, mut w: ResMut<Weather>) {
        w.wind_strength = frame.0 as f32 + 1.0;
    }
    let label = if pipelined {
        "pipelined"
    } else {
        "no pipelined"
    };
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        pipelined,
        ..default()
    }) else {
        println!("SKIP {label}: no GPU adapter");
        return;
    };
    gpu.app().add_systems(Update, tick);
    gpu.add_kernel::<ReadWeather>();
    let out = gpu.buffer(vec![0.0f32; 4]);
    gpu.spawn((ReadWeather { out: out.clone() }, Dispatch::threads(1)));
    let mirror = gpu.spawn(CpuMirror::new(&out));
    let (mut seen, mut last) = (0u32, 0u64);
    for _ in 0..240 {
        gpu.update();
        let m = gpu.world().get::<CpuMirror<f32>>(mirror).unwrap();
        if m.updates() == last {
            continue;
        }
        last = m.updates();
        let echo = m.latest().unwrap()[2];
        if echo == 0.0 {
            continue; // the kernel has not run yet (pipeline compiling)
        }
        assert_eq!(
            echo,
            m.frame() as f32 + 1.0,
            "[{label}] the kernel saw the Weather of frame {} in the readback of frame {}",
            echo - 1.0,
            m.frame()
        );
        seen += 1;
    }
    assert!(seen > 100, "[{label}] too few readbacks: {seen}");
    println!("PASS {label}: {seen} readbacks, each frame's global arrived in that frame");
}

#[test]
fn globals_changed_every_frame_arrive_on_their_frame() {
    globals_arrive_on_their_frame(false);
    globals_arrive_on_their_frame(true);
}
