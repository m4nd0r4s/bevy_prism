//! The Particles panel: lists the registered `ParticleModule` types and their assets, builds a
//! control for each field of the selected asset, and writes edits into the asset by name
//! (`prism_particles::fields`), while edits made elsewhere show up in the controls.
//!
//!   cargo test -p prism_inspector --test particles_panel

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::ui_widgets::ValueChange;
use prism_gpu::TextureFormat;
use prism_inspector::panels::particles::{ParticleField, ParticleSnapshot};
use prism_inspector::widgets::kit::{ColorField, NumberField, VectorField};
use prism_inspector::widgets::*;
use prism_inspector::{DetailsCommand, InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_particles::fields::ParticleModuleRegistry;
use prism_particles::{ParticleCurve, ParticleGradient, prelude::*};
use prism_test::GpuTestContext;

#[derive(ParticleModule, Asset, TypePath, Clone, Debug)]
#[particles(shader = "vfx/glow.wesl", capacity = 128)]
struct Glow {
    #[param(range = 0.0..=5.0)]
    lift: f32,
    #[param]
    count: u32,
    #[param]
    tint: LinearRgba,
    #[param]
    drift: Vec3,
    #[curve]
    size_over_life: ParticleCurve<f32>,
    #[gradient]
    color_over_life: ParticleGradient,
}

fn glow() -> Glow {
    Glow {
        lift: 1.0,
        count: 3,
        tint: LinearRgba::WHITE,
        drift: Vec3::new(0.0, 1.0, 0.0),
        size_over_life: ParticleCurve::linear(1.0, 0.0),
        color_over_life: ParticleGradient::linear(LinearRgba::RED, LinearRgba::BLUE),
    }
}

fn setup(name: &str) -> Option<GpuTestContext> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    gpu.app().add_plugins(InspectorPlugin).init_asset::<Glow>();
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            800,
            600,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target,
            scale_factor: 1.0,
        }),
    ));
    gpu.world_mut()
        .get_resource_or_init::<ParticleModuleRegistry>()
        .register::<Glow>();
    Some(gpu)
}

fn open(gpu: &mut GpuTestContext) {
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Open(true));
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Particles));
    gpu.update_n(6);
    // Collapsed categories are not spawned: the tests look at every control.
    gpu.world_mut()
        .write_message(InspectorUiCommand::Details(DetailsCommand::ExpandAll));
    gpu.update_n(6);
}

fn field(gpu: &mut GpuTestContext, name: &str) -> Vec<Entity> {
    let w = gpu.world_mut();
    w.query::<(Entity, &ParticleField)>()
        .iter(w)
        .filter(|(_, f)| f.name == name)
        .map(|(e, _)| e)
        .collect()
}

#[test]
fn the_panel_lists_modules_and_edits_assets_by_name() {
    let Some(mut gpu) = setup("the_panel_lists_modules_and_edits_assets_by_name") else {
        return;
    };
    let h = gpu.world_mut().resource_mut::<Assets<Glow>>().add(glow());
    open(&mut gpu);

    let snap = gpu.world().resource::<ParticleSnapshot>();
    assert_eq!(snap.rows.len(), 1);
    assert_eq!(snap.rows[0].module, "glow");
    assert_eq!(snap.fields.len(), 6);
    assert_eq!(
        gpu.world().resource::<InspectorUi>().particle,
        Some(h.id().untyped())
    );

    // A control per field, by type: a number field (a range draws its fill), a color field, a
    // vector field, the editors.
    let slider = field(&mut gpu, "lift");
    assert_eq!(slider.len(), 1);
    assert_eq!(
        gpu.world()
            .get::<NumberField>(slider[0])
            .unwrap()
            .spec
            .range,
        Some((0.0, 5.0))
    );
    assert!(
        field(&mut gpu, "tint")
            .iter()
            .any(|e| gpu.world().get::<ColorField>(*e).is_some())
    );
    assert!(
        field(&mut gpu, "drift")
            .iter()
            .any(|e| gpu.world().get::<VectorField>(*e).is_some())
    );
    let curve = field(&mut gpu, "size_over_life")
        .into_iter()
        .find(|e| gpu.world().get::<CurveEditor>(*e).is_some())
        .expect("a curve editor");
    let gradient = field(&mut gpu, "color_over_life")
        .into_iter()
        .find(|e| gpu.world().get::<GradientEditor>(*e).is_some())
        .expect("a gradient editor");

    // Slider -> the asset.
    gpu.world_mut().trigger(ValueChange {
        source: slider[0],
        value: 2.5f32,
        is_final: true,
    });
    gpu.update_n(2);
    assert_eq!(
        gpu.world().resource::<Assets<Glow>>().get(&h).unwrap().lift,
        2.5
    );
    // The count (an integer field) takes the rounded number.
    let count = field(&mut gpu, "count")[0];
    gpu.world_mut().trigger(ValueChange {
        source: count,
        value: 7.4f32,
        is_final: true,
    });
    gpu.update_n(2);
    assert_eq!(
        gpu.world()
            .resource::<Assets<Glow>>()
            .get(&h)
            .unwrap()
            .count,
        7
    );
    // Color picker -> the asset (linear).
    let tint = field(&mut gpu, "tint")
        .into_iter()
        .find(|e| gpu.world().get::<ColorField>(*e).is_some())
        .unwrap();
    gpu.world_mut().trigger(ColorChange {
        entity: tint,
        value: LinearRgba::new(0.1, 0.5, 4.0, 1.0),
        is_final: true,
    });
    gpu.update_n(2);
    assert_eq!(
        gpu.world().resource::<Assets<Glow>>().get(&h).unwrap().tint,
        LinearRgba::new(0.1, 0.5, 4.0, 1.0),
        "HDR survives"
    );
    // The curve and the gradient editors -> the asset, and the baked uniform follows.
    let new_curve = ParticleCurve::keys([(0.0, 0.0), (0.4, 3.0), (1.0, 0.0)]).smooth();
    gpu.world_mut().trigger(CurveChange {
        entity: curve,
        curve: new_curve.clone(),
        is_final: true,
        restored: false,
    });
    let new_gradient = ParticleGradient::keys([
        (0.0, LinearRgba::GREEN),
        (0.5, LinearRgba::RED),
        (1.0, LinearRgba::new(0.0, 0.0, 0.0, 0.0)),
    ]);
    gpu.world_mut().trigger(GradientChange {
        entity: gradient,
        gradient: new_gradient.clone(),
        is_final: true,
        restored: false,
    });
    gpu.update_n(2);
    let a = gpu
        .world()
        .resource::<Assets<Glow>>()
        .get(&h)
        .unwrap()
        .clone();
    assert_eq!(a.size_over_life, new_curve);
    assert_eq!(a.color_over_life, new_gradient);
    assert_eq!(a.params().size_over_life, new_curve.bake());
    assert_eq!(a.params().color_over_life, new_gradient.bake());

    // An edit made elsewhere shows up in the controls.
    gpu.world_mut()
        .resource_mut::<Assets<Glow>>()
        .get_mut(&h)
        .unwrap()
        .size_over_life = ParticleCurve::constant(5.0);
    gpu.update_n(14);
    assert_eq!(
        gpu.world().get::<CurveEditor>(curve).unwrap().curve,
        ParticleCurve::constant(5.0)
    );
    gpu.world_mut()
        .resource_mut::<Assets<Glow>>()
        .get_mut(&h)
        .unwrap()
        .lift = 0.5;
    gpu.update_n(3);
    assert_eq!(
        gpu.world().get::<NumberField>(slider[0]).unwrap().value,
        0.5
    );
}

#[test]
fn selecting_another_asset_rebuilds_the_controls_for_it() {
    let Some(mut gpu) = setup("selecting_another_asset_rebuilds_the_controls_for_it") else {
        return;
    };
    let a = gpu.world_mut().resource_mut::<Assets<Glow>>().add(glow());
    let b = gpu.world_mut().resource_mut::<Assets<Glow>>().add(Glow {
        lift: 4.0,
        ..glow()
    });
    open(&mut gpu);
    assert_eq!(gpu.world().resource::<ParticleSnapshot>().rows.len(), 2);
    let ids = [a.id().untyped(), b.id().untyped()];
    let selected = gpu.world().resource::<InspectorUi>().particle.unwrap();
    let other = if selected == ids[0] { ids[1] } else { ids[0] };
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectParticle(other));
    gpu.update_n(6);
    let slider = field(&mut gpu, "lift");
    assert_eq!(slider.len(), 1);
    let w = gpu.world().get::<ParticleField>(slider[0]).unwrap();
    assert_eq!(w.asset, other, "the controls belong to the selected asset");
    // Editing it edits that asset only.
    gpu.world_mut().trigger(ValueChange {
        source: slider[0],
        value: 1.5f32,
        is_final: true,
    });
    gpu.update_n(2);
    let lifts: Vec<f32> = [&a, &b]
        .iter()
        .map(|h| gpu.world().resource::<Assets<Glow>>().get(*h).unwrap().lift)
        .collect();
    assert!(
        lifts.contains(&1.5) && lifts.iter().filter(|l| **l == 1.5).count() == 1,
        "{lifts:?}"
    );
}

#[test]
fn without_modules_the_panel_says_how_to_add_one() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP: no GPU adapter");
        return;
    };
    gpu.app().add_plugins(InspectorPlugin);
    gpu.spawn((Camera2d, IsDefaultUiCamera));
    open(&mut gpu);
    let w = gpu.world_mut();
    let hint = w
        .query::<&Text>()
        .iter(w)
        .any(|t| t.0.contains("No particle modules"));
    assert!(hint, "the empty panel explains itself");
}

#[test]
fn an_external_change_of_a_vector_param_shows_in_its_controls() {
    let Some(mut gpu) = setup("an_external_change_of_a_vector_param_shows_in_its_controls") else {
        return;
    };
    let h = gpu.world_mut().resource_mut::<Assets<Glow>>().add(glow());
    open(&mut gpu);
    let row = field(&mut gpu, "drift")
        .into_iter()
        .find(|e| gpu.world().get::<VectorField>(*e).is_some())
        .expect("a vector field for drift");
    let parts = gpu.world().get::<VectorField>(row).unwrap().parts;
    let shown = |gpu: &GpuTestContext| -> [f32; 3] {
        [0, 1, 2].map(|i| gpu.world().get::<NumberField>(parts[i]).unwrap().value)
    };
    assert_eq!(shown(&gpu), [0.0, 1.0, 0.0]);

    // Code changes the value: the row follows, component by component.
    gpu.world_mut()
        .resource_mut::<Assets<Glow>>()
        .get_mut(&h)
        .unwrap()
        .drift = Vec3::new(2.0, -3.5, 0.25);
    gpu.update_n(14);
    assert_eq!(
        gpu.world()
            .get::<VectorField>(row)
            .unwrap()
            .value
            .truncate(),
        Vec3::new(2.0, -3.5, 0.25)
    );
    assert_eq!(shown(&gpu), [2.0, -3.5, 0.25]);

    // The user edits one component: the asset follows and the row is not flipped back by the older
    // value the snapshot may still hold.
    gpu.world_mut().trigger(ValueChange {
        source: parts[1],
        value: 7.0f32,
        is_final: true,
    });
    gpu.update_n(14);
    assert_eq!(
        gpu.world()
            .resource::<Assets<Glow>>()
            .get(&h)
            .unwrap()
            .drift,
        Vec3::new(2.0, 7.0, 0.25)
    );
    assert_eq!(shown(&gpu), [2.0, 7.0, 0.25]);

    // A component being typed into is left alone while code changes the others.
    prism_inspector::widgets::kit::number::start_edit(gpu.world_mut(), parts[0], None);
    gpu.update_n(2);
    gpu.world_mut()
        .resource_mut::<Assets<Glow>>()
        .get_mut(&h)
        .unwrap()
        .drift = Vec3::new(9.0, 8.0, 7.0);
    gpu.update_n(14);
    assert_eq!(
        shown(&gpu),
        [2.0, 8.0, 7.0],
        "x is being typed: the others follow"
    );
}
