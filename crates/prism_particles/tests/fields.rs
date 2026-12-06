//! By-name access to a module's fields (`prism_particles::fields`): the schema the derive
//! generates, reading and writing a field, and the type-erased registry that does the same on an
//! asset in the world.
//!
//!   cargo test -p prism_particles --test fields

use bevy::color::LinearRgba;
use bevy::prelude::*;
use prism_material::fields::{Changed, MatSetError, MatType, MatValue};
use prism_particles::fields::{FieldError, FieldType, FieldValue, ParticleModuleRegistry};
use prism_particles::{ParticleCurve, ParticleGradient, prelude::*};

#[derive(ParticleModule, Asset, TypePath, Clone, Debug)]
#[particles(shader = "vfx/embers.wesl", capacity = 64)]
struct Embers {
    #[param(range = 0.0..=5.0)]
    lift: f32,
    #[param]
    tint: LinearRgba,
    #[param(ui = "color")]
    glow: Vec4,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    color_over_life: ParticleGradient,
    #[allow(dead_code)]
    cpu_only: u32,
}

fn embers() -> Embers {
    Embers {
        lift: 1.0,
        tint: LinearRgba::WHITE,
        glow: Vec4::ONE,
        size_over_life: ParticleCurve::linear(1.0, 0.0),
        color_over_life: ParticleGradient::default(),
        cpu_only: 7,
    }
}

#[test]
fn the_schema_lists_the_annotated_fields_in_order() {
    let f = Embers::fields();
    let names: Vec<_> = f.iter().map(|f| f.name).collect();
    assert_eq!(
        names,
        ["lift", "tint", "glow", "size_over_life", "color_over_life"]
    );
    assert_eq!(f[0].ty, FieldType::Param(MatType::F32));
    assert_eq!(f[0].range, Some((0.0, 5.0)));
    assert_eq!(f[1].ty, FieldType::Param(MatType::Color));
    assert_eq!(f[2].ty, FieldType::Param(MatType::Vec4));
    assert_eq!(f[2].ui, Some("color"));
    assert_eq!(f[3].ty, FieldType::Curve);
    assert_eq!(f[4].ty, FieldType::Gradient);
}

#[test]
fn fields_read_and_write_by_name() {
    let mut e = embers();
    assert_eq!(e.get_field("lift"), Some(FieldValue::param(1.0f32)));
    assert_eq!(e.get_field("cpu_only"), None);
    assert_eq!(
        e.set_field("lift", &FieldValue::param(3.0f32)),
        Ok(Changed::Yes)
    );
    assert_eq!(
        e.set_field("lift", &FieldValue::param(3.0f32)),
        Ok(Changed::No)
    );
    assert_eq!(e.lift, 3.0);
    let red = LinearRgba::new(1.0, 0.0, 0.0, 1.0);
    assert_eq!(
        e.set_field("tint", &FieldValue::param(red)),
        Ok(Changed::Yes)
    );
    assert_eq!(e.tint, red);
    let c = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
    assert_eq!(
        e.set_field("size_over_life", &c.clone().into()),
        Ok(Changed::Yes)
    );
    assert_eq!(e.size_over_life, c);
    assert_eq!(e.get_field("size_over_life"), Some(FieldValue::Curve(c)));
    let g = ParticleGradient::linear(LinearRgba::BLACK, LinearRgba::WHITE);
    assert_eq!(
        e.set_field("color_over_life", &g.clone().into()),
        Ok(Changed::Yes)
    );
    assert_eq!(e.color_over_life, g);
    // The baked uniform follows the edit.
    assert_eq!(e.params().size_over_life, e.size_over_life.bake());
}

#[test]
fn bad_names_and_types_are_errors_that_leave_the_value_alone() {
    let mut e = embers();
    match e.set_field("nope", &FieldValue::param(1.0f32)) {
        Err(MatSetError::Unknown { name, known }) => {
            assert_eq!(name, "nope");
            assert!(known.contains(&"lift".to_string()), "{known:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        e.set_field("lift", &ParticleCurve::constant(1.0).into()),
        Err(MatSetError::Type { .. })
    ));
    assert!(matches!(
        e.set_field("size_over_life", &FieldValue::param(1.0f32)),
        Err(MatSetError::Type { .. })
    ));
    assert!(matches!(
        e.set_field("lift", &FieldValue::Param(MatValue::Color(LinearRgba::RED))),
        Err(MatSetError::Type { .. })
    ));
    assert_eq!(e.lift, 1.0);
}

#[derive(Resource, Default)]
struct Modified(u32);

fn count_modified(mut events: MessageReader<AssetEvent<Embers>>, mut n: ResMut<Modified>) {
    n.0 += events
        .read()
        .filter(|e| matches!(e, AssetEvent::Modified { .. }))
        .count() as u32;
}

#[test]
fn the_registry_edits_assets_without_knowing_their_type() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Embers>()
        .init_resource::<Modified>()
        .add_systems(Update, count_modified);
    let handle = app
        .world_mut()
        .resource_mut::<Assets<Embers>>()
        .add(embers());
    let id = handle.id().untyped();
    let mut reg = ParticleModuleRegistry::default();
    reg.register::<Embers>();
    reg.register::<Embers>(); // idempotent
    assert_eq!(reg.entries().len(), 1);
    let entry = reg.find("embers").expect("registered by NAME");
    assert!(entry.type_path.ends_with("Embers"));
    assert_eq!(entry.fields.len(), 5);
    assert_eq!(entry.info.capacity, 64);
    assert_eq!(entry.assets(app.world()), vec![id]);

    let world = app.world_mut();
    assert_eq!(
        entry.get(world, id, "lift"),
        Some(FieldValue::param(1.0f32))
    );
    assert_eq!(
        entry.set(world, id, "lift", &FieldValue::param(2.0f32)),
        Ok(Changed::Yes)
    );
    assert_eq!(
        world
            .resource::<Assets<Embers>>()
            .get(&handle)
            .unwrap()
            .lift,
        2.0
    );
    // Writing the same value again does not mark the asset modified.
    app.update(); // the event is queued in PostUpdate and read in the next Update
    app.update();
    let before = app.world().resource::<Modified>().0;
    assert!(before >= 1, "a real write marks the asset modified");
    let world = app.world_mut();
    assert_eq!(
        entry.set(world, id, "lift", &FieldValue::param(2.0f32)),
        Ok(Changed::No)
    );
    app.update();
    app.update();
    assert_eq!(
        app.world().resource::<Modified>().0,
        before,
        "an unchanged write must not mark the asset modified"
    );
    // A missing asset or field.
    let gone = Handle::<Embers>::default().id().untyped();
    assert_eq!(
        entry.set(app.world_mut(), gone, "lift", &FieldValue::param(1.0f32)),
        Err(FieldError::NoAsset)
    );
    assert!(matches!(
        entry.set(app.world_mut(), id, "nope", &FieldValue::param(1.0f32)),
        Err(FieldError::Set(MatSetError::Unknown { .. }))
    ));
}

// ---- docs, serde descriptions, bool, struct and vector curves (prism-9g0.44, .45, .10) -----------

#[prism_particles::__private::gpu::gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Wobble {
    amount: f32,
    axis: Vec3,
    count: u32,
    tint: Vec4,
}

#[derive(ParticleModule, Asset, TypePath, Clone, Debug)]
#[particles(shader = "vfx/wobbly.wesl", capacity = 64)]
struct Wobbly {
    /// Whether it flickers.
    /// Costs nothing.
    #[param(group = "Motion")]
    flicker: bool,
    /// The shaking.
    ///
    /// A struct of its own.
    #[param]
    wobble: Wobble,
    #[param]
    #[allow(dead_code)]
    uv: UVec2,
    #[curve(samples = 16, group = "Over life")]
    sway: ParticleCurve<Vec2>,
    #[curve(samples = 8)]
    lean: ParticleCurve<Vec3>,
    #[gradient(samples = 32)]
    glow: ParticleGradient,
    #[texture(sampler)]
    noise: Handle<Image>,
}

fn wobbly() -> Wobbly {
    Wobbly {
        flicker: false,
        wobble: Wobble {
            amount: 0.5,
            axis: Vec3::Y,
            count: 3,
            tint: Vec4::ONE,
            ..Default::default()
        },
        uv: UVec2::ZERO,
        sway: ParticleCurve::linear(Vec2::ZERO, Vec2::ONE),
        lean: ParticleCurve::linear(Vec3::ZERO, Vec3::X),
        glow: ParticleGradient::default(),
        noise: Handle::default(),
    }
}

#[test]
fn a_bool_a_struct_and_vector_curves_are_in_the_schema() {
    let f = Wobbly::fields();
    let names: Vec<_> = f.iter().map(|f| f.name).collect();
    // `uv: UVec2` is a type with no schema (not a `GpuType` struct): left out, as before.
    assert_eq!(
        names,
        ["flicker", "wobble", "sway", "lean", "glow", "noise"]
    );
    assert_eq!(f[0].ty, FieldType::Param(MatType::Bool));
    let FieldType::Struct { name, members } = &f[1].ty else {
        panic!("{:?}", f[1].ty)
    };
    assert_eq!(*name, "Wobble");
    let m: Vec<_> = members.iter().map(|m| (m.name, m.ty.clone())).collect();
    assert_eq!(
        m,
        [
            ("amount", MatType::F32),
            ("axis", MatType::Vec3),
            ("count", MatType::U32),
            ("tint", MatType::Vec4),
        ]
    );
    assert_eq!(f[2].ty, FieldType::CurveVec2);
    assert_eq!(f[2].samples, 16);
    assert_eq!(f[3].ty, FieldType::CurveVec3);
    assert_eq!(f[3].samples, 8);
    assert_eq!(f[4].samples, 32);
    assert_eq!(f[0].samples, 0);
    assert_eq!(
        f[5].ty,
        FieldType::Param(MatType::Texture { optional: false })
    );
}

#[test]
fn a_texture_field_reads_and_writes_a_handle_and_is_not_a_uniform_field() {
    let mut w = wobbly();
    assert_eq!(Wobbly::textures().len(), 1);
    assert_eq!(Wobbly::textures()[0].sampler_name, "noise_sampler");
    assert_eq!(w.texture_handles().len(), 1);
    let h: Handle<Image> = Handle::Uuid(
        bevy::asset::uuid::Uuid::from_u128(7),
        std::marker::PhantomData,
    );
    assert_eq!(
        w.set_field(
            "noise",
            &FieldValue::Param(MatValue::Texture(Some(h.clone())))
        ),
        Ok(Changed::Yes)
    );
    assert_eq!(w.noise, h);
    assert_eq!(
        w.get_field("noise"),
        Some(FieldValue::Param(MatValue::Texture(Some(h.clone()))))
    );
    // A module needs its texture: `None` is refused.
    assert!(matches!(
        w.set_field("noise", &FieldValue::Param(MatValue::Texture(None))),
        Err(MatSetError::Type { .. })
    ));
    assert_eq!(w.noise, h);
}

#[test]
fn the_fields_doc_comment_is_in_the_schema() {
    let f = Wobbly::fields();
    assert_eq!(f[0].doc, "Whether it flickers. Costs nothing.");
    assert_eq!(f[1].doc, "The shaking.\n\nA struct of its own.");
    assert_eq!(f[2].doc, "");
}

#[test]
fn the_fields_group_is_in_the_schema() {
    let f = Wobbly::fields();
    assert_eq!(f[0].group, Some("Motion"));
    assert_eq!(f[1].group, None);
    // `group` also works on `#[curve]` next to `samples`.
    assert_eq!(f[2].group, Some("Over life"));
    assert_eq!(f[2].samples, 16);
    assert_eq!(f[3].group, None);
}

#[test]
fn serde_descriptions_and_templates_say_how_a_field_is_written() {
    let f = Wobbly::fields();
    assert_eq!(
        f[0].serde_description(),
        "flicker: bool, written `true`: Whether it flickers. Costs nothing."
    );
    assert_eq!(f[0].ron_line(), "flicker: true,");
    assert_eq!(
        f[1].ron_line(),
        "wobble: (amount: 1.0, axis: (x, y, z), count: 1, tint: (x, y, z, w)),"
    );
    assert!(f[2].serde_description().contains("(16 samples)"));
    assert_eq!(
        f[3].ron_line(),
        "lean: Keys([(0.0, (1.0, 1.0, 1.0)), (1.0, (0.0, 0.0, 0.0))]),"
    );
    let entry = prism_particles::fields::ModuleEntry::of::<Wobbly>();
    let t = entry.ron_template();
    assert!(t.starts_with("module: (\n    type: \"wobbly\","), "{t}");
    assert!(t.contains("        // flicker: bool"), "{t}");
    assert!(t.contains("        flicker: true,\n"), "{t}");
}

#[test]
fn a_bool_reads_and_writes_by_name_and_is_a_u32_in_the_uniform() {
    let mut w = wobbly();
    assert_eq!(w.get_field("flicker"), Some(FieldValue::param(false)));
    assert_eq!(w.params().flicker, 0);
    assert_eq!(
        w.set_field("flicker", &FieldValue::param(true)),
        Ok(Changed::Yes)
    );
    assert_eq!(
        w.set_field("flicker", &FieldValue::param(true)),
        Ok(Changed::No)
    );
    assert!(w.flicker);
    assert_eq!(w.params().flicker, 1);
    assert!(matches!(
        w.set_field("flicker", &FieldValue::param(1.0f32)),
        Err(MatSetError::Type { .. })
    ));
}

#[test]
fn a_struct_reads_and_writes_member_by_member() {
    let mut w = wobbly();
    assert_eq!(
        w.get_field("wobble"),
        Some(FieldValue::Struct(vec![
            ("amount".into(), MatValue::F32(0.5)),
            ("axis".into(), MatValue::Vec3(Vec3::Y)),
            ("count".into(), MatValue::U32(3)),
            ("tint".into(), MatValue::Vec4(Vec4::ONE)),
        ]))
    );
    // Only the members it lists change.
    let set = FieldValue::Struct(vec![
        ("amount".into(), MatValue::F32(2.0)),
        ("axis".into(), MatValue::Vec3(Vec3::new(1.0, 2.0, 3.0))),
    ]);
    assert_eq!(w.set_field("wobble", &set), Ok(Changed::Yes));
    assert_eq!(w.wobble.amount, 2.0);
    assert_eq!(w.wobble.axis, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(w.wobble.count, 3);
    assert_eq!(w.wobble.tint, Vec4::ONE);
    assert_eq!(w.set_field("wobble", &set), Ok(Changed::No));
    // A color fits a vec4 member.
    assert_eq!(
        w.set_field(
            "wobble",
            &FieldValue::Struct(vec![("tint".into(), MatValue::Color(LinearRgba::RED))])
        ),
        Ok(Changed::Yes)
    );
    assert_eq!(w.wobble.tint, Vec4::new(1.0, 0.0, 0.0, 1.0));
    // Errors name the member and leave the struct alone.
    match w.set_field(
        "wobble",
        &FieldValue::Struct(vec![("amout".into(), MatValue::F32(1.0))]),
    ) {
        Err(MatSetError::Unknown { name, known }) => {
            assert_eq!(name, "wobble.amout");
            assert!(known.contains(&"amount".to_string()), "{known:?}");
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        w.set_field(
            "wobble",
            &FieldValue::Struct(vec![("count".into(), MatValue::F32(1.0))])
        ),
        Err(MatSetError::Type { .. })
    ));
    assert_eq!(w.wobble.count, 3);
    // The uniform carries it.
    assert_eq!(w.params().wobble.amount, 2.0);
}

#[test]
fn vector_curves_read_and_write_and_bake_into_their_own_tables() {
    let mut w = wobbly();
    let c = ParticleCurve::keys([(0.0, Vec2::new(0.0, 1.0)), (1.0, Vec2::new(2.0, 3.0))]);
    assert_eq!(w.set_field("sway", &c.clone().into()), Ok(Changed::Yes));
    assert_eq!(w.get_field("sway"), Some(FieldValue::CurveVec2(c.clone())));
    // A curve of another value type is rejected.
    assert!(matches!(
        w.set_field("sway", &ParticleCurve::<f32>::constant(1.0).into()),
        Err(MatSetError::Type { .. })
    ));
    let p = w.params();
    // 16 samples, two per vec4.
    assert_eq!(p.sway.len(), 8);
    assert_eq!(p.lean.len(), 8);
    assert_eq!(p.glow.len(), 32);
    for t in [0.0, 0.3, 0.77, 1.0] {
        let want = c.sample(t);
        let got = ParticleCurve::<Vec2>::sample_table(&p.sway, t);
        assert!((got - want).length() < 0.07, "{t}: {got} vs {want}");
    }
    let got = ParticleCurve::<Vec3>::sample_table(&p.lean, 1.0);
    assert_eq!(got, Vec3::X);
}
