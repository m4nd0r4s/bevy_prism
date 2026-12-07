//! Prism's public components are `Reflect` and in the `TypeRegistry` (session U8s, prism-az1.100):
//! what BRP's `registry.schema` reads, so an editor (the Studio, S4) can list, add and edit
//! `VfxPlayer`, the dynamic material wrappers, the particle world (colliders, force fields) and the
//! other components a scene holds.
//!
//! The walk is over the registry of a real app (`DefaultPlugins` without a window, `PrismPlugins`),
//! not over a list of `register_type` calls: a type that derives `Reflect` and is not registered
//! fails here.
//!
//!   cargo test -p bevy_prism --test reflect_registry

use std::any::TypeId;
use std::collections::BTreeSet;

use bevy::ecs::reflect::ReflectComponent;
use bevy::prelude::*;
use bevy::reflect::{TypeInfo, TypeRegistry};
use bevy_prism::PrismPlugins;
use bevy_prism::prelude::*;
use bevy_prism::shader::PrismShaderSettings;

/// A windowless app with Prism's plugins, or `None` without a GPU adapter.
fn app() -> Option<App> {
    use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
    use bevy::window::ExitCondition;
    use bevy::winit::WinitPlugin;
    prism_bevy_compat::error::probe_adapter()?;
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>()
            .disable::<bevy::log::LogPlugin>(),
    )
    .insert_resource(PrismShaderSettings { mirror_dir: None })
    .add_plugins(PrismPlugins);
    app.get_sub_app(bevy::render::RenderApp)?;
    app.finish();
    app.cleanup();
    app.update();
    Some(app)
}

/// `T` is registered, and as a component (`ReflectComponent`) unless it is a plain value type.
fn check<T: Reflect + 'static>(
    registry: &TypeRegistry,
    component: bool,
    missing: &mut Vec<String>,
) {
    let name = std::any::type_name::<T>();
    let Some(r) = registry.get(TypeId::of::<T>()) else {
        missing.push(format!("{name}: not in the type registry"));
        return;
    };
    if component && r.data::<ReflectComponent>().is_none() {
        missing.push(format!("{name}: registered without `ReflectComponent`"));
    }
    // What the schema is made from: the type's fields (a struct, a tuple struct, an enum...).
    if matches!(r.type_info(), TypeInfo::Opaque(_)) {
        missing.push(format!("{name}: opaque (no fields for a schema)"));
    }
}

#[test]
fn prisms_public_components_are_in_the_type_registry() {
    let Some(app) = app() else {
        println!("SKIP: no GPU adapter");
        return;
    };
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let mut missing = Vec::new();

    // prism_vfx
    check::<VfxPlayer>(&registry, true, &mut missing);
    check::<bevy_prism::vfx::CameraShake>(&registry, true, &mut missing);
    check::<bevy_prism::vfx::PostPulseTarget>(&registry, true, &mut missing);
    check::<bevy_prism::vfx::ParticleEffectStats>(&registry, true, &mut missing);
    check::<bevy_prism::vfx::VfxSource>(&registry, false, &mut missing);
    check::<bevy_prism::vfx::VfxState>(&registry, false, &mut missing);
    check::<bevy_prism::vfx::StopMode>(&registry, false, &mut missing);
    check::<bevy_prism::vfx::VfxPart>(&registry, false, &mut missing);
    check::<bevy_prism::vfx::ParamValue>(&registry, false, &mut missing);
    // prism_particles
    check::<bevy_prism::particles::ParticleEmitter>(&registry, true, &mut missing);
    check::<bevy_prism::particles::ParticleCollider>(&registry, true, &mut missing);
    check::<bevy_prism::particles::ForceField>(&registry, true, &mut missing);
    check::<bevy_prism::particles::ParticleDraw>(&registry, true, &mut missing);
    check::<bevy_prism::particles::ColliderShape>(&registry, false, &mut missing);
    check::<bevy_prism::particles::ForceKind>(&registry, false, &mut missing);
    check::<bevy_prism::particles::Falloff>(&registry, false, &mut missing);
    check::<bevy_prism::particles::ParticleLayers>(&registry, false, &mut missing);
    check::<bevy_prism::particles::Lod>(&registry, false, &mut missing);
    // The typed material wrappers.
    check::<DynamicMaterial3d>(&registry, true, &mut missing);
    #[cfg(feature = "2d")]
    check::<bevy_prism::asset::DynamicMaterial2d>(&registry, true, &mut missing);
    check::<bevy_prism::asset::DynamicInstance>(&registry, true, &mut missing);
    check::<bevy_prism::material::fields::MatValue>(&registry, false, &mut missing);
    check::<bevy_prism::material::Blend>(&registry, false, &mut missing);
    check::<bevy_prism::asset::KernelPresetJob>(&registry, true, &mut missing);
    // prism_compute and prism_graph
    check::<Dispatch>(&registry, true, &mut missing);
    check::<RunEvery>(&registry, true, &mut missing);
    check::<RunOnChange>(&registry, true, &mut missing);
    check::<RunManual>(&registry, true, &mut missing);
    check::<RunOnce>(&registry, true, &mut missing);
    check::<Paused>(&registry, true, &mut missing);
    check::<PipelinePolicy>(&registry, true, &mut missing);
    check::<JobOrder>(&registry, true, &mut missing);
    check::<JobStatus>(&registry, true, &mut missing);
    check::<GpuStage>(&registry, true, &mut missing);
    check::<GpuLabel>(&registry, true, &mut missing);
    check::<GpuOrder>(&registry, true, &mut missing);
    // prism_instances, prism_gpu, prism_debug, prism_bevy_compat
    check::<bevy_prism::instances::GpuInstanceMaterial>(&registry, true, &mut missing);
    check::<bevy_prism::gpu::EditorOwned>(&registry, true, &mut missing);
    check::<DebugWatch>(&registry, true, &mut missing);
    check::<prism_bevy_compat::post::PostWeight>(&registry, true, &mut missing);
    assert!(
        missing.is_empty(),
        "missing from the registry:\n{}",
        missing.join("\n")
    );

    // The walk: every Prism type that is a component is reachable by its path, which is what a
    // schema lists.
    let paths: BTreeSet<&str> = registry
        .iter()
        .filter(|r| r.data::<ReflectComponent>().is_some())
        .map(|r| r.type_info().type_path())
        .filter(|p| p.starts_with("prism_") || p.starts_with("bevy_prism"))
        .collect();
    println!("{} Prism components in the registry:", paths.len());
    for p in &paths {
        println!("  {p}");
    }
    assert!(paths.len() >= 25, "{paths:?}");
    assert!(paths.contains("prism_vfx::player::VfxPlayer"), "{paths:?}");
}

/// A `VfxPlayer` survives a round trip through reflection (what a schema-driven editor does: build
/// it from reflected data, read it back), keeping what it can describe and starting the rest as a
/// new player does.
#[test]
fn a_vfx_player_round_trips_through_reflection() {
    use bevy::reflect::{FromReflect, PartialReflect, ReflectRef};
    let player = VfxPlayer::new(Handle::<bevy_prism::vfx::EmitterSet>::default())
        .looping()
        .with_prewarm(1.5)
        .with_seed(9);
    let dynamic = PartialReflect::to_dynamic(&player).expect("a dynamic copy");
    let back = VfxPlayer::from_reflect(&*dynamic).expect("from reflect");
    let ReflectRef::Struct(fields) = back.reflect_ref() else {
        panic!("a struct")
    };
    let get = |name: &str| fields.field(name).unwrap_or_else(|| panic!("field {name}"));
    assert_eq!(get("looping").try_downcast_ref::<bool>(), Some(&true));
    assert_eq!(get("prewarm").try_downcast_ref::<f32>(), Some(&1.5));
    assert_eq!(
        get("seed").try_downcast_ref::<Option<u32>>(),
        Some(&Some(9))
    );
    // The runtime plumbing is not in the schema.
    assert!(fields.field("typed").is_none());
    assert!(fields.field("stop_req").is_none());
}
