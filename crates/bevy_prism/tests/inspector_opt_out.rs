//! `PrismPlugins` does not force the inspector (session U8s, prism-az1.100): a host that owns when
//! the shell exists (the Studio) turns the plugin off and adds it itself, or leaves it out.
//!
//!   cargo test -p bevy_prism --features inspector --test inspector_opt_out
#![cfg(feature = "inspector")]

use bevy::app::PluginGroup;
use bevy::prelude::*;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use bevy_prism::PrismPlugins;
use bevy_prism::inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand};
use bevy_prism::shader::PrismShaderSettings;

#[test]
fn the_group_lists_the_inspector_and_can_drop_it() {
    let all = PrismPlugins.build();
    assert!(all.enabled::<InspectorPlugin>(), "on by default, as before");
    let g = PrismPlugins.build().disable::<InspectorPlugin>();
    assert!(g.contains::<InspectorPlugin>());
    assert!(!g.enabled::<InspectorPlugin>());
}

/// A windowless app with `PrismPlugins` as `plugins`, or `None` without a GPU adapter.
fn app(plugins: impl Fn() -> bevy::app::PluginGroupBuilder, extra: bool) -> Option<App> {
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
    .add_plugins(plugins());
    if extra {
        // The host adds the shell when it wants it.
        app.add_plugins(InspectorPlugin);
    }
    app.get_sub_app(bevy::render::RenderApp)?;
    app.finish();
    app.cleanup();
    for _ in 0..3 {
        app.update();
    }
    Some(app)
}

#[test]
fn without_the_inspector_there_is_no_shell_and_f12_does_nothing() {
    let Some(mut app) = app(|| PrismPlugins.build().disable::<InspectorPlugin>(), false) else {
        println!("SKIP: no GPU adapter");
        return;
    };
    assert!(app.world().get_resource::<InspectorUi>().is_none());
    // The messages of the shell are not even registered: the plugin is not there at all.
    assert!(
        app.world()
            .get_resource::<Messages<InspectorUiCommand>>()
            .is_none()
    );
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::F12);
    app.update();
    assert!(app.world().get_resource::<InspectorUi>().is_none());
}

#[test]
fn the_host_adds_the_inspector_itself_when_it_wants_it() {
    let Some(mut app) = app(|| PrismPlugins.build().disable::<InspectorPlugin>(), true) else {
        println!("SKIP: no GPU adapter");
        return;
    };
    assert!(
        !app.world().resource::<InspectorUi>().open,
        "closed until the host opens it"
    );
    app.world_mut()
        .write_message(InspectorUiCommand::Open(true));
    app.update();
    app.update();
    assert!(app.world().resource::<InspectorUi>().open);
}

#[test]
fn the_default_group_still_brings_the_inspector() {
    let Some(app) = app(|| PrismPlugins.build(), false) else {
        println!("SKIP: no GPU adapter");
        return;
    };
    assert!(app.world().get_resource::<InspectorUi>().is_some());
}
