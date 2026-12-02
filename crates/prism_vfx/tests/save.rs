//! Save-back of a `.vfx.ron` (V6): the module values edited in the app are written to the file with
//! minimal diffs, through `inherits:`, and the reload the write causes does not undo a later edit.
//!
//! The effect is a temporary copy in the crate's `assets/vfx/` (removed at the end): the committed
//! assets are never written.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_asset::save::{FileStore, MatSaveStore};
use prism_particles::fields::{FieldValue, ParticleModuleRegistry};
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::prelude::*;
use prism_vfx::save::{
    VfxSaveError, VfxSaves, save_module_as, save_vfx, unsaved_fields_of, unsaved_modules,
    vfx_of_module,
};
use prism_vfx::{ParticleCurve, ParticleGradient};

#[derive(ParticleLayout, Clone, Copy, Debug, PartialEq)]
struct Ember {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(rotation)]
    spin: f32,
    heat: f32,
    #[particle(cold)]
    tag: u32,
    jitter: Vec2,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(layout = Ember, shader = "vfx/embers.wesl", capacity = 4096, name = "embers")]
struct Embers {
    #[param]
    lift: f32,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    color_over_life: ParticleGradient,
}

const BASE: &str = r#"// The base effect: a comment that must survive.
(
    duration: 1.0,
    emitters: {
        "core": (
            module: (
                type: "embers",
                params: (
                    lift: 1.5,
                    size_over_life: Keys([(0.0, 0.1), (1.0, 0.0)]), // shrinks
                ),
            ),
            capacity: 256,
            spawn: [Burst(at: 0.0, count: 10)],
            max_lifetime: 3.0,
        ),
    },
)
"#;

const CHILD: &str = r#"// The variant: only the lines that differ.
(
    inherits: "vfx/tmp_save_base.vfx.ron",
    emitters: {
        "core": (module: (params: (lift: 2.0))),
    },
)
"#;

struct Temp(Vec<PathBuf>);
impl Drop for Temp {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets")
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            1.0 / 60.0,
        )))
        .insert_resource(MatSaveStore(Arc::new(FileStore { root: dir() })))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module_data::<Embers>();
    gpu.set_frame_budget(3000);
}

fn load(gpu: &mut GpuTestContext, path: &'static str) -> Handle<Vfx> {
    let h: Handle<Vfx> = gpu.world().resource::<AssetServer>().load(path);
    let id = h.id();
    gpu.update_until("the Vfx to load", 900, move |w: &mut World| {
        w.resource::<Assets<Vfx>>().contains(id)
    });
    h
}

fn module_of(gpu: &GpuTestContext, vfx: &Handle<Vfx>) -> prism_vfx::particles::ModuleEntry {
    let _ = vfx;
    gpu.world()
        .resource::<ParticleModuleRegistry>()
        .find("embers")
        .unwrap()
        .clone()
}

fn asset_of(gpu: &GpuTestContext, vfx: &Handle<Vfx>) -> bevy::asset::UntypedAssetId {
    let v = gpu.world().resource::<Assets<Vfx>>().get(vfx).unwrap();
    v.emitters().next().unwrap().1.emitter().module().id()
}

fn lift(gpu: &GpuTestContext, vfx: &Handle<Vfx>) -> Option<f32> {
    match module_of(gpu, vfx).get(gpu.world(), asset_of(gpu, vfx), "lift") {
        Some(FieldValue::Param(prism_material::fields::MatValue::F32(v))) => Some(v),
        _ => None,
    }
}

fn set(gpu: &mut GpuTestContext, vfx: &Handle<Vfx>, field: &str, v: FieldValue) {
    let (entry, asset) = (module_of(gpu, vfx), asset_of(gpu, vfx));
    entry.set(gpu.world_mut(), asset, field, &v).unwrap();
}

#[prism_test]
fn saving_writes_only_what_changed_into_the_file_and_keeps_the_parent(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (base, child) = (
        dir().join("vfx/tmp_save_base.vfx.ron"),
        dir().join("vfx/tmp_save.vfx.ron"),
    );
    std::fs::write(&base, BASE).unwrap();
    std::fs::write(&child, CHILD).unwrap();
    let _cleanup = Temp(vec![base.clone(), child.clone()]);
    let vfx = load(gpu, "vfx/tmp_save.vfx.ron");
    let id = vfx.id();

    // As loaded, the live values are the file's: nothing to save, and the file is not touched.
    assert_eq!(
        lift(gpu, &vfx),
        Some(2.0),
        "the child overrides the parent's lift"
    );
    assert_eq!(
        unsaved_modules(gpu.world_mut(), id).unwrap(),
        Vec::<String>::new()
    );
    let report = save_vfx(gpu.world_mut(), id).unwrap();
    assert!(report.written.is_empty());
    assert_eq!(std::fs::read_to_string(&child).unwrap(), CHILD, "untouched");

    // Edit three fields: one the file overrides, one only the parent writes, one nobody writes.
    set(gpu, &vfx, "lift", FieldValue::param(3.25f32));
    set(
        gpu,
        &vfx,
        "size_over_life",
        FieldValue::Curve(ParticleCurve::keys([(0.0, 0.2), (0.5, 1.0), (1.0, 0.0)]).smooth()),
    );
    set(
        gpu,
        &vfx,
        "color_over_life",
        FieldValue::Gradient(ParticleGradient::linear(
            LinearRgba::new(1.0, 0.5, 0.0, 1.0),
            LinearRgba::new(0.1, 0.0, 0.0, 0.0),
        )),
    );
    let mut dirty = unsaved_modules(gpu.world_mut(), id).unwrap();
    dirty.sort();
    assert_eq!(
        dirty,
        ["core.color_over_life", "core.lift", "core.size_over_life"]
    );
    let module = asset_of(gpu, &vfx);
    assert_eq!(
        vfx_of_module(gpu.world(), module),
        Some((id, "core".into()))
    );
    assert_eq!(
        unsaved_fields_of(gpu.world_mut(), module).map(|mut v| {
            v.sort();
            v.len()
        }),
        Some(3)
    );

    let report = save_vfx(gpu.world_mut(), id).unwrap();
    assert_eq!(report.written.len(), 3);
    let text = std::fs::read_to_string(&child).unwrap();
    // In place: the child already had `lift`.
    assert!(
        text.contains("\"core\": (module: (params: (lift: 3.25"),
        "{text}"
    );
    assert!(text.starts_with("// The variant: only the lines that differ.\n"));
    assert!(text.contains("inherits: \"vfx/tmp_save_base.vfx.ron\""));
    assert!(
        text.contains("size_over_life: Smooth([(0.0, 0.2), (0.5, 1.0), (1.0, 0.0)])"),
        "{text}"
    );
    assert!(text.contains("color_over_life: Keys([(0.0, Rgba(1.0, 0.5, 0.0, 1.0)), (1.0, Rgba(0.1, 0.0, 0.0, 0.0))])"), "{text}");
    // The parent is not touched (the child overrides, field by field).
    assert_eq!(std::fs::read_to_string(&base).unwrap(), BASE);
    println!("--- saved child ---\n{text}");

    // Saved: clean again, and a second save writes nothing.
    assert_eq!(
        unsaved_modules(gpu.world_mut(), id).unwrap(),
        Vec::<String>::new()
    );
    let again = save_vfx(gpu.world_mut(), id).unwrap();
    assert!(again.written.is_empty() && again.text == text);

    // The reload that the write causes is recognized as ours, and an edit made while it was on
    // its way is not undone by it.
    gpu.world()
        .resource::<AssetServer>()
        .reload("vfx/tmp_save.vfx.ron");
    set(gpu, &vfx, "lift", FieldValue::param(4.5f32));
    let mut trace = Vec::new();
    for _ in 0..900 {
        gpu.update();
        let saves = gpu.world().resource::<VfxSaves>();
        trace.push((lift(gpu, &vfx), saves.self_reloads, saves.restored_fields));
        if saves.self_reloads > 0 && trace.len() > 6 {
            break;
        }
    }
    let saves = gpu.world().resource::<VfxSaves>();
    assert!(
        saves.self_reloads == 1 && saves.restored_fields >= 1,
        "{saves:?} (lift, echoes, restored) per frame: {trace:?}"
    );
    assert_eq!(lift(gpu, &vfx), Some(4.5), "the edit survived the echo");
    // And the saved ones are what the file says.
    assert_eq!(unsaved_modules(gpu.world_mut(), id).unwrap(), ["core.lift"]);

    // A reload of a *different* text is an external edit and wins.
    set(gpu, &vfx, "lift", FieldValue::param(5.5f32));
    save_vfx(gpu.world_mut(), id).unwrap();
    std::fs::write(
        &child,
        text.replace("lift: 3.25", "lift: 9.0")
            .replace("lift: 4.5", "lift: 9.0"),
    )
    .unwrap();
    gpu.world()
        .resource::<AssetServer>()
        .reload("vfx/tmp_save.vfx.ron");
    gpu.update_n(120);
    assert_eq!(lift(gpu, &vfx), Some(9.0), "an external edit applies");
    assert_eq!(gpu.world().resource::<VfxSaves>().self_reloads, 1);
}

#[prism_test]
fn a_module_built_in_code_is_saved_as_a_new_vfx_ron(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Embers>>()
        .add(Embers {
            lift: 0.75,
            size_over_life: ParticleCurve::keys([(0.0, 0.0), (0.2, 1.0), (0.6, 0.5), (1.0, 0.0)]),
            color_over_life: ParticleGradient::constant(LinearRgba::new(0.2, 0.4, 0.8, 1.0)),
        });
    let out = dir().join("vfx/tmp_save_as.vfx.ron");
    let _cleanup = Temp(vec![out.clone()]);
    // A module with no file: `save_vfx` has nothing to write to; "Save as" makes the file.
    let e = save_module_as(gpu.world_mut(), h.id().untyped(), "vfx/tmp_save_as.vfx.ron").unwrap();
    assert_eq!(e.written, ["lift", "size_over_life", "color_over_life"]);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(
        text.contains("type: \"embers\"") && text.contains("lift: 0.75,"),
        "{text}"
    );
    assert!(
        text.contains("size_over_life: Keys([\n"),
        "a long curve goes on lines of its own:\n{text}"
    );
    // And the file loads, with the same values.
    let vfx = load(gpu, "vfx/tmp_save_as.vfx.ron");
    assert_eq!(lift(gpu, &vfx), Some(0.75));
    let (entry, asset) = (module_of(gpu, &vfx), asset_of(gpu, &vfx));
    let size = entry.get(gpu.world(), asset, "size_over_life");
    let want = entry.get(gpu.world(), h.id().untyped(), "size_over_life");
    assert_eq!(size, want);
    assert_eq!(
        unsaved_modules(gpu.world_mut(), vfx.id()).unwrap(),
        Vec::<String>::new()
    );
    // A Vfx built in code cannot be saved in place.
    let code = gpu
        .world_mut()
        .resource_mut::<Assets<Vfx>>()
        .add(Vfx::new());
    assert!(matches!(
        save_vfx(gpu.world_mut(), code.id()),
        Err(VfxSaveError::NoFile)
    ));
}

const WITH_SPAWNERS: &str = r#"// Spawners and parameter defaults, saved back.
(
    duration: 2.0,
    params: {
        "scale": Float(1.0), // the size
        "tint": Color(Rgba(1.0, 0.5, 0.0, 1.0)),
    },
    emitters: {
        "core": (
            module: (type: "embers", params: (lift: 1.5)),
            capacity: 256,
            spawn: [Burst(at: 0.0, count: 10), Rate(per_second: 20.0)], // the schedule
            max_lifetime: 3.0,
        ),
        "extra": (
            module: (type: "embers"),
            capacity: 64,
            spawn: [Bursts([(0.5, 4), (1.0, 8)])],
        ),
    },
)
"#;

#[prism_test]
fn spawners_and_parameter_defaults_are_edited_live_and_saved_into_the_file(
    gpu: &mut GpuTestContext,
) {
    use prism_vfx::particles::Spawn;
    setup(gpu);
    let file = dir().join("vfx/tmp_save_spawners.vfx.ron");
    std::fs::write(&file, WITH_SPAWNERS).unwrap();
    let _cleanup = Temp(vec![file.clone()]);
    let vfx = load(gpu, "vfx/tmp_save_spawners.vfx.ron");
    let id = vfx.id();

    // As loaded, nothing is unsaved and a save does not touch the file.
    assert_eq!(
        unsaved_modules(gpu.world_mut(), id).unwrap(),
        Vec::<String>::new()
    );
    assert!(save_vfx(gpu.world_mut(), id).unwrap().written.is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), WITH_SPAWNERS);

    // Edit a schedule, a default (and a no-op that must not count).
    {
        let mut vfxs = gpu.world_mut().resource_mut::<Assets<Vfx>>();
        let mut v = vfxs.get_mut(id).unwrap();
        assert!(v.set_spawners("core", vec![Spawn::rate(45.0).window(0.1, 1.5)]));
        assert!(!v.set_spawners("nobody", vec![]));
        assert!(v.set_param_default("scale", 2.5f32));
        assert!(v.set_param_default("tint", LinearRgba::new(0.1, 0.2, 0.3, 1.0)));
        assert!(
            !v.set_param_default("scale", Vec3::ONE),
            "a parameter keeps its type"
        );
        assert!(!v.set_param_default("missing", 1.0f32));
        // The effect's set (what the players start) follows its emitters.
    }
    let mut dirty = unsaved_modules(gpu.world_mut(), id).unwrap();
    dirty.sort();
    assert_eq!(dirty, ["core.spawn", "params.scale", "params.tint"]);

    let report = save_vfx(gpu.world_mut(), id).unwrap();
    assert_eq!(report.written.len(), 3, "{report:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("// Spawners and parameter defaults, saved back.\n"));
    assert!(
        text.contains("\"scale\": Float(2.5), // the size"),
        "in place, the comment stays:\n{text}"
    );
    assert!(
        text.contains("\"tint\": Color(Rgba(0.1, 0.2, 0.3, 1.0))"),
        "{text}"
    );
    assert!(
        text.contains("spawn: [Rate(per_second: 45.0, at: 0.1, until: 1.5)], // the schedule"),
        "{text}"
    );
    assert!(
        text.contains("spawn: [Bursts([(0.5, 4), (1.0, 8)])]"),
        "the emitter that did not change keeps its line:\n{text}"
    );
    // Saved: clean, and a second save writes nothing.
    assert_eq!(
        unsaved_modules(gpu.world_mut(), id).unwrap(),
        Vec::<String>::new()
    );
    assert!(save_vfx(gpu.world_mut(), id).unwrap().written.is_empty());

    // The file loads back with the same schedule and defaults.
    let again = {
        let h: Handle<Vfx> = gpu
            .world()
            .resource::<AssetServer>()
            .load("vfx/tmp_save_spawners.vfx.ron");
        h
    };
    gpu.world()
        .resource::<AssetServer>()
        .reload("vfx/tmp_save_spawners.vfx.ron");
    gpu.update_n(60);
    let vfxs = gpu.world().resource::<Assets<Vfx>>();
    let v = vfxs.get(&again).unwrap();
    let core = v
        .emitters()
        .find(|(n, _)| *n == "core")
        .unwrap()
        .1
        .emitter();
    assert_eq!(core.spawners(), [Spawn::rate(45.0).window(0.1, 1.5)]);
    assert_eq!(
        v.params()
            .iter()
            .find(|d| d.name == "scale")
            .unwrap()
            .default,
        ParamValue::Float(2.5)
    );
}

#[prism_test]
fn curve_segments_and_tangents_round_trip_through_a_vfx_ron(gpu: &mut GpuTestContext) {
    use prism_vfx::particles::Interpolation;
    setup(gpu);
    let curve = ParticleCurve::keys([(0.0, 0.0), (0.3, 1.0), (0.7, 0.4), (1.0, 0.0)])
        .with_interpolation(Interpolation::Smooth)
        .with_segment(0, Interpolation::Hermite)
        .with_segment(1, Interpolation::Step)
        .with_tangents(0, 0.0, 2.5)
        .with_tangents(1, -1.0, 0.0);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Embers>>()
        .add(Embers {
            lift: 1.0,
            size_over_life: curve.clone(),
            color_over_life: ParticleGradient::default(),
        });
    let out = dir().join("vfx/tmp_curve_extras.vfx.ron");
    let _cleanup = Temp(vec![out.clone()]);
    save_module_as(
        gpu.world_mut(),
        h.id().untyped(),
        "vfx/tmp_curve_extras.vfx.ron",
    )
    .unwrap();
    let text = std::fs::read_to_string(&out).unwrap();
    // The curve's own interpolation names it; each key says what it needs: the segment it starts
    // and its explicit tangents.
    assert!(text.contains("Smooth(["), "{text}");
    assert!(text.contains("(0.0, 0.0, Hermite, (0.0, 2.5))"), "{text}");
    assert!(text.contains("(0.3, 1.0, Step, (-1.0, 0.0))"), "{text}");
    assert!(text.contains("(0.7, 0.4)"), "{text}");
    // It loads back as the same curve, exactly.
    let vfx = load(gpu, "vfx/tmp_curve_extras.vfx.ron");
    assert_eq!(
        field(gpu, &vfx, "size_over_life"),
        Some(FieldValue::Curve(curve.clone()))
    );
    assert_eq!(
        unsaved_modules(gpu.world_mut(), vfx.id()).unwrap(),
        Vec::<String>::new()
    );
    // Editing only a tangent is a diff, and the save writes it.
    set(
        gpu,
        &vfx,
        "size_over_life",
        FieldValue::Curve(curve.clone().with_tangents(0, 0.0, 3.0)),
    );
    assert_eq!(
        unsaved_modules(gpu.world_mut(), vfx.id()).unwrap(),
        ["embers.size_over_life"]
    );
}

// ---- a module-only parent file (prism-9g0.50) ------------------------------------------------

const MODULE_BASE: &str = r#"// A studio's base module: what every ember effect starts from.
(
    type: "embers",
    params: (
        lift: 1.5,
        size_over_life: Keys([(0.0, 0.1), (1.0, 0.0)]),
    ),
)
"#;

/// A module file with a parent of its own.
const MODULE_MID: &str = r#"(
    parent: "vfx/tmp_modparent_base.vfx-module.ron",
    params: (lift: 1.75),
)
"#;

const WITH_PARENT: &str = r#"// An effect whose module inherits a module file.
(
    duration: 1.0,
    emitters: {
        "core": (
            module: (parent: "vfx/tmp_modparent_mid.vfx-module.ron", params: (lift: 2.0)),
            capacity: 256,
            spawn: [Burst(at: 0.0, count: 10)],
        ),
    },
)
"#;

fn field(gpu: &GpuTestContext, vfx: &Handle<Vfx>, name: &str) -> Option<FieldValue> {
    module_of(gpu, vfx).get(gpu.world(), asset_of(gpu, vfx), name)
}

#[prism_test]
fn a_module_parent_file_supplies_the_fields_and_save_back_leaves_it_alone(
    gpu: &mut GpuTestContext,
) {
    setup(gpu);
    let (base, mid, file) = (
        dir().join("vfx/tmp_modparent_base.vfx-module.ron"),
        dir().join("vfx/tmp_modparent_mid.vfx-module.ron"),
        dir().join("vfx/tmp_modparent.vfx.ron"),
    );
    std::fs::write(&base, MODULE_BASE).unwrap();
    std::fs::write(&mid, MODULE_MID).unwrap();
    std::fs::write(&file, WITH_PARENT).unwrap();
    let _cleanup = Temp(vec![base.clone(), mid.clone(), file.clone()]);
    let vfx = load(gpu, "vfx/tmp_modparent.vfx.ron");
    let id = vfx.id();

    // The file overrides the middle module (2.0 over 1.75 over 1.5), which overrides the base; the
    // curve only the base writes comes through the chain.
    assert_eq!(lift(gpu, &vfx), Some(2.0));
    assert_eq!(
        field(gpu, &vfx, "size_over_life"),
        Some(FieldValue::Curve(ParticleCurve::keys([
            (0.0, 0.1),
            (1.0, 0.0)
        ])))
    );
    // As loaded, nothing is unsaved and a save does not touch anything.
    assert_eq!(
        unsaved_modules(gpu.world_mut(), id).unwrap(),
        Vec::<String>::new()
    );
    assert!(save_vfx(gpu.world_mut(), id).unwrap().written.is_empty());
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        WITH_PARENT,
        "untouched"
    );

    // Edit the file's own value and the curve only the base writes: both go into the file.
    set(gpu, &vfx, "lift", FieldValue::param(3.0f32));
    set(
        gpu,
        &vfx,
        "size_over_life",
        FieldValue::Curve(ParticleCurve::constant(0.5)),
    );
    let report = save_vfx(gpu.world_mut(), id).unwrap();
    assert_eq!(report.written.len(), 2, "{report:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("lift: 3.0"), "{text}");
    assert!(
        text.contains("size_over_life: Keys([(0.0, 0.5)])"),
        "{text}"
    );
    assert!(
        text.contains("parent: \"vfx/tmp_modparent_mid.vfx-module.ron\""),
        "{text}"
    );
    assert_eq!(
        std::fs::read_to_string(&base).unwrap(),
        MODULE_BASE,
        "the parents are never written"
    );
    assert_eq!(std::fs::read_to_string(&mid).unwrap(), MODULE_MID);
}

#[prism_test]
fn a_bad_module_parent_is_an_error_that_names_the_file_and_the_field(gpu: &mut GpuTestContext) {
    setup(gpu);
    let file = dir().join("vfx/tmp_modparent_bad.vfx.ron");
    let cyc_a = dir().join("vfx/tmp_modparent_cyc_a.vfx-module.ron");
    let cyc_b = dir().join("vfx/tmp_modparent_cyc_b.vfx-module.ron");
    std::fs::write(
        &file,
        r#"(emitters: { "core": (module: (parent: "vfx/tmp_modparent_missing.vfx-module.ron", type: "embers"), capacity: 16) })"#,
    )
    .unwrap();
    std::fs::write(
        &cyc_a,
        r#"(parent: "vfx/tmp_modparent_cyc_b.vfx-module.ron", type: "embers")"#,
    )
    .unwrap();
    std::fs::write(
        &cyc_b,
        r#"(parent: "vfx/tmp_modparent_cyc_a.vfx-module.ron")"#,
    )
    .unwrap();
    let _cleanup = Temp(vec![file.clone(), cyc_a.clone(), cyc_b.clone()]);
    let errors = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = errors.clone();
    gpu.app().add_systems(
        Update,
        move |mut ev: MessageReader<bevy::asset::AssetLoadFailedEvent<Vfx>>| {
            for e in ev.read() {
                sink.lock().unwrap().push(e.error.to_string());
            }
        },
    );
    let _missing: Handle<Vfx> = gpu
        .world()
        .resource::<AssetServer>()
        .load("vfx/tmp_modparent_bad.vfx.ron");
    gpu.update_until("the load to fail", 900, |_| {
        !errors.lock().unwrap().is_empty()
    });
    let e = errors.lock().unwrap()[0].clone();
    assert!(
        e.contains("tmp_modparent_bad.vfx.ron")
            && e.contains("module.parent")
            && e.contains("cannot read")
            && e.contains("tmp_modparent_missing"),
        "{e}"
    );
    std::fs::write(
        &file,
        r#"(emitters: { "core": (module: (parent: "vfx/tmp_modparent_cyc_a.vfx-module.ron"), capacity: 16) })"#,
    )
    .unwrap();
    errors.lock().unwrap().clear();
    let _cycle: Handle<Vfx> = gpu
        .world()
        .resource::<AssetServer>()
        .load("vfx/tmp_modparent_bad.vfx.ron");
    gpu.world()
        .resource::<AssetServer>()
        .reload("vfx/tmp_modparent_bad.vfx.ron");
    gpu.update_until("the cycle to fail", 900, |_| {
        !errors.lock().unwrap().is_empty()
    });
    let e = errors.lock().unwrap()[0].clone();
    assert!(e.to_lowercase().contains("cycle"), "{e}");
}
