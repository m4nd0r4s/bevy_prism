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
