//! Tables of any size and value type (prism-9g0.10), a `bool` and a struct `#[param]`
//! (prism-9g0.44), end to end: the derive bakes each table to its size in the params uniform, the
//! generated WESL function samples it, and `ParticleSim` reads the result back. The CPU's
//! `sample_table` is the reference.

use std::path::PathBuf;
use std::sync::Arc;

use bevy::prelude::*;
use prism_asset::save::{FileStore, MatSaveStore};
use prism_material::fields::MatValue;
use prism_particles::fields::{FieldValue, ParticleModuleRegistry};
use prism_test::{GpuTestContext, ParticleSim, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::{ParticleCurve, ParticleGradient, Spawn};

#[prism_vfx::particles::__private::gpu::gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wobble {
    amount: f32,
    axis: Vec3,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(
    shader = "vfx/tables.wesl",
    capacity = 256,
    name = "tables",
    integrate = false
)]
struct Tables {
    #[param]
    flag: bool,
    #[param]
    wobble: Wobble,
    #[curve(samples = 256)]
    wide: ParticleCurve<f32>,
    #[curve(samples = 16)]
    sway: ParticleCurve<Vec2>,
    #[curve(samples = 8)]
    lean: ParticleCurve<Vec3>,
    #[gradient(samples = 32)]
    glow: ParticleGradient,
}

fn tables() -> Tables {
    Tables {
        flag: true,
        wobble: Wobble {
            amount: 1.5,
            axis: Vec3::new(0.0, 0.0, 0.25),
            ..Default::default()
        },
        // A sharp curve: a 64-sample table would smear the peak the 256-sample one keeps.
        wide: ParticleCurve::keys([(0.0, 0.0), (0.5, 0.0), (0.51, 1.0), (0.52, 0.0), (1.0, 0.0)]),
        sway: ParticleCurve::keys([(0.0, Vec2::new(0.0, 1.0)), (1.0, Vec2::new(2.0, -1.0))]),
        lean: ParticleCurve::keys([
            (0.0, Vec3::ZERO),
            (0.5, Vec3::new(1.0, 2.0, 3.0)),
            (1.0, Vec3::new(0.0, -1.0, 0.0)),
        ]),
        glow: ParticleGradient::keys([
            (0.0, LinearRgba::new(1.0, 0.0, 0.0, 1.0)),
            (1.0, LinearRgba::new(0.0, 0.0, 1.0, 0.0)),
        ]),
    }
}

#[prism_test]
fn every_table_is_sampled_on_the_gpu_as_on_the_cpu(gpu: &mut GpuTestContext) {
    let module = tables();
    let params = module.params();
    assert_eq!(params.wide.len(), 64, "256 samples, four to a vec4");
    assert_eq!(params.sway.len(), 8, "16 samples, two to a vec4");
    assert_eq!(params.lean.len(), 8, "8 samples, one to a vec4");
    assert_eq!(params.glow.len(), 32);
    let mut sim = ParticleSim::new(gpu, module)
        .seed(5)
        .spawn(Spawn::burst(200));
    sim.run_seconds(0.5);
    let ps = sim.read();
    assert_eq!(ps.len(), 200);
    let (mut w_wide, mut w_sway, mut w_lean, mut w_glow) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for p in &ps {
        // `update` runs before the age advances: it saw the age one step behind.
        let t = ((p.age - sim.dt()) / p.life).clamp(0.0, 1.0);
        w_wide = w_wide.max((p.size - ParticleCurve::<f32>::sample_table(&params.wide, t)).abs());
        let s = ParticleCurve::<Vec2>::sample_table(&params.sway, t);
        w_sway = w_sway.max((p.custom.truncate().truncate() - s).abs().max_element());
        let l = ParticleCurve::<Vec3>::sample_table(&params.lean, t);
        w_lean = w_lean.max((p.vel - l).abs().max_element());
        let g = ParticleGradient::sample_table(&params.glow, t);
        w_glow = w_glow.max((p.color - g).abs().max_element());
        assert_eq!(p.custom.z, 1.0, "the bool");
        assert!(
            (p.custom.w - 1.75).abs() < 1e-6,
            "the struct: {}",
            p.custom.w
        );
    }
    assert!(w_wide < 1e-5, "256-sample curve {w_wide}");
    assert!(w_sway < 1e-5, "vec2 curve {w_sway}");
    assert!(w_lean < 1e-5, "vec3 curve {w_lean}");
    assert!(w_glow < 1e-5, "32-sample gradient {w_glow}");

    // The bool and the struct are live: an edit is a uniform write.
    sim.edit(|m| {
        m.flag = false;
        m.wobble.amount = -2.0;
    });
    sim.steps(3);
    for p in sim.read() {
        assert_eq!(p.custom.z, 0.0);
        assert!((p.custom.w - (-1.75)).abs() < 1e-6, "{}", p.custom.w);
    }
    println!("tables: wide {w_wide:e}, sway {w_sway:e}, lean {w_lean:e}, glow {w_glow:e}");
}

#[test]
fn a_256_sample_table_keeps_a_peak_a_64_sample_one_would_smear() {
    let c = tables().wide;
    // 0.51 is the peak: 1.0 in the 256-sample table (64 vec4s), well under in a 64-sample one.
    let mut full = vec![Vec4::ZERO; 64];
    c.bake_into(&mut full);
    let mut coarse = vec![Vec4::ZERO; 16];
    c.bake_into(&mut coarse);
    let f = ParticleCurve::<f32>::sample_table(&full, 0.51);
    let k = ParticleCurve::<f32>::sample_table(&coarse, 0.51);
    assert!(f > 0.9, "{f}");
    assert!(k < f - 0.2, "{k} against {f}");
    assert_eq!(tables().params().wide.len(), 64);
}

// ---- the same fields in a `.vfx.ron`, and saved back ---------------------------------------------

const FILE: &str = r#"// Tables in a file.
(
    duration: 1.0,
    emitters: {
        "core": (
            module: (
                type: "tables",
                params: (
                    flag: true,
                    wobble: (amount: 2.5, axis: (1.0, 2.0, 3.0)),
                    wide: Keys([(0.0, 0.0), (1.0, 1.0)]),
                    sway: Keys([(0.0, (0.0, 1.0)), (1.0, (2.0, 3.0))]),
                    lean: Constant((1.0, 2.0, 3.0)),
                ),
            ),
            capacity: 256,
            spawn: [Burst(at: 0.0, count: 4)],
        ),
    },
)
"#;

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn get(gpu: &GpuTestContext, vfx: &Handle<Vfx>, field: &str) -> Option<FieldValue> {
    let entry = gpu
        .world()
        .resource::<ParticleModuleRegistry>()
        .find("tables")?
        .clone();
    let v = gpu.world().resource::<Assets<Vfx>>().get(vfx)?;
    let id = v.emitters().next()?.1.emitter().module().id();
    entry.get(gpu.world(), id, field)
}

#[prism_test]
fn a_vfx_ron_sets_bool_struct_and_vector_curve_fields_and_saves_them_back(
    gpu: &mut GpuTestContext,
) {
    use prism_vfx::save::save_vfx;
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets");
    gpu.app()
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f32(1.0 / 60.0),
        ))
        .insert_resource(MatSaveStore(Arc::new(FileStore { root: dir.clone() })))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module_data::<Tables>();
    gpu.set_frame_budget(3000);
    let file = dir.join("vfx/tmp_tables.vfx.ron");
    std::fs::write(&file, FILE).unwrap();
    let _cleanup = Temp(file.clone());
    let vfx: Handle<Vfx> = gpu
        .world()
        .resource::<AssetServer>()
        .load("vfx/tmp_tables.vfx.ron");
    let id = vfx.id();
    gpu.update_until("the Vfx to load", 900, move |w: &mut World| {
        w.resource::<Assets<Vfx>>().contains(id)
    });

    assert_eq!(get(gpu, &vfx, "flag"), Some(FieldValue::param(true)));
    let Some(FieldValue::Struct(members)) = get(gpu, &vfx, "wobble") else {
        panic!("a struct");
    };
    assert_eq!(members[0], ("amount".into(), MatValue::F32(2.5)));
    assert_eq!(
        members[1],
        ("axis".into(), MatValue::Vec3(Vec3::new(1.0, 2.0, 3.0)))
    );
    assert_eq!(
        get(gpu, &vfx, "sway"),
        Some(FieldValue::CurveVec2(ParticleCurve::keys([
            (0.0, Vec2::new(0.0, 1.0)),
            (1.0, Vec2::new(2.0, 3.0)),
        ])))
    );
    assert_eq!(
        get(gpu, &vfx, "lean"),
        Some(FieldValue::CurveVec3(ParticleCurve::constant(Vec3::new(
            1.0, 2.0, 3.0
        ))))
    );
    // Nothing edited: nothing to save.
    assert!(save_vfx(gpu.world_mut(), id).unwrap().written.is_empty());

    // Edit them and save: the file says the new values in the syntax it reads.
    let entry = gpu
        .world()
        .resource::<ParticleModuleRegistry>()
        .find("tables")
        .unwrap()
        .clone();
    let asset = gpu
        .world()
        .resource::<Assets<Vfx>>()
        .get(&vfx)
        .unwrap()
        .emitters()
        .next()
        .unwrap()
        .1
        .emitter()
        .module()
        .id();
    for (name, v) in [
        ("flag", FieldValue::param(false)),
        (
            "wobble",
            FieldValue::Struct(vec![("amount".into(), MatValue::F32(9.0))]),
        ),
        (
            "sway",
            FieldValue::CurveVec2(ParticleCurve::constant(Vec2::new(4.0, 5.0))),
        ),
    ] {
        entry.set(gpu.world_mut(), asset, name, &v).unwrap();
    }
    let report = save_vfx(gpu.world_mut(), id).unwrap();
    assert_eq!(report.written.len(), 3, "{report:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("flag: false,"), "{text}");
    assert!(text.contains("amount: 9.0"), "{text}");
    assert!(text.contains("axis: (1.0, 2.0, 3.0)"), "{text}");
    assert!(text.contains("sway: Keys([(0.0, (4.0, 5.0))])"), "{text}");
    assert!(
        text.contains("// Tables in a file."),
        "comments stay: {text}"
    );
}
