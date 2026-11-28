//! `#[derive(MaterialGlobals)]` (prism-aov.14, `docs/phase-3-design.md` §5.1): o mesmo recurso
//! `Weather` lido por um kernel (`#[kernel(globals(Weather))]`) e atualizado quando o recurso
//! muda. O lado do material está em `tests/surface_derive.rs` (`globals_reach_material`).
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
    // Vec3 + f32 = 16 bytes; o auto_pad do Weather fecha em 16 (vec2 + f32 + f32).
    assert_eq!(
        <<Sun as MaterialGlobals>::Gpu as prism_gpu::GpuLayout>::SIZE,
        16
    );
    let defs = globals_shader_defs::<Weather>(3, 110);
    assert_eq!(format!("{defs:?}").matches("UInt").count(), 2);
    assert_ne!(globals_handle::<Weather>(), globals_handle::<Sun>());
    // O kernel ganha o binding depois dos campos e não o declara no módulo gerado.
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

    // Mudar o recurso reenvia o buffer no próximo frame.
    gpu.world_mut().resource_mut::<Weather>().wind_strength = 7.5;
    gpu.update_n(2);
    gpu.run(k, Dispatch::threads(1));
    assert_eq!(gpu.read(&out), vec![0.25, -0.5, 7.5, 0.125]);
}

/// prism-aov.42 (grass falhando sem vsync): o global mudado **todo frame** chega ao kernel no
/// mesmo frame em que a CPU o pôs. O `CpuMirror` etiqueta cada leitura com o frame do main world
/// renderizado (`frame()`); o valor ecoado pelo kernel tem de ser exatamente o daquele frame
/// (nem um frame atrasado, nem adiantado), com e sem pipelined rendering. Headless = sem vsync.
fn globals_arrive_on_their_frame(pipelined: bool) {
    use bevy::diagnostic::FrameCount;
    use prism_gpu::CpuMirror;
    use prism_test::GpuTestConfig;

    // O vento codifica o frame em que foi posto (exato em f32 até 2^24).
    fn tick(frame: Res<FrameCount>, mut w: ResMut<Weather>) {
        w.wind_strength = frame.0 as f32 + 1.0;
    }
    let label = if pipelined {
        "pipelined"
    } else {
        "sem pipelined"
    };
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        pipelined,
        ..default()
    }) else {
        println!("SKIP {label}: sem adapter de GPU");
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
            continue; // o kernel ainda não rodou (pipeline compilando)
        }
        assert_eq!(
            echo,
            m.frame() as f32 + 1.0,
            "[{label}] o kernel viu o Weather do frame {} na leitura do frame {}",
            echo - 1.0,
            m.frame()
        );
        seen += 1;
    }
    assert!(seen > 100, "[{label}] poucas leituras: {seen}");
    println!("PASS {label}: {seen} leituras, o global de cada frame chegou naquele frame");
}

#[test]
fn globals_changed_every_frame_arrive_on_their_frame() {
    globals_arrive_on_their_frame(false);
    globals_arrive_on_their_frame(true);
}
