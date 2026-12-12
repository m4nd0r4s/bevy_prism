//! Spike P0 of the Studio (`docs/spikes/studio-p0.md`): a host mounts ONE Prism panel (Materials)
//! into a node it owns, with no Prism shell: no header, tab strip, zone, drawer or status bar.
//! `InspectorPlugin` is added (registry, services, panel systems) but never opened.
//!
//!   cargo run -p prism_inspector --example host_one_panel
//!
//! With `HOST_ONE_PANEL_CHECK=1` the example checks the mount and exits (0 if all is well).

use std::path::PathBuf;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use prism_asset::prelude::*;
use prism_inspector::mount::mount_panel;
use prism_inspector::panels::materials::ParamWidget;
use prism_inspector::widgets::kit::ShowToast;
use prism_inspector::{InspectorPlugin, InspectorUi, Panel};
use prism_material::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/look.wesl")]
struct Look {
    #[param(range = 0.0..=1.0)]
    amount: f32,
    #[param(range = 0.0..=1.0)]
    roughness: f32,
    #[param]
    tint: LinearRgba,
}

const SHADER: &str = "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
fn surface(in: SurfaceInput) -> Surface { return default_surface(); }\n";

/// Keeps the material alive (the model lists only held assets).
#[derive(Resource)]
struct Keep(#[allow(dead_code)] Handle<Look>);

/// The host's rect for the panel.
#[derive(Component)]
struct HostSlot;

fn main() {
    let check = std::env::var("HOST_ONE_PANEL_CHECK").is_ok();
    let dir: PathBuf = std::env::temp_dir().join("host_one_panel_assets");
    std::fs::create_dir_all(dir.join("materials")).expect("assets dir");
    std::fs::write(dir.join("materials/look.wesl"), SHADER).expect("shader");
    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins
            .set(AssetPlugin { file_path: dir.to_string_lossy().into_owned(), ..default() }),
        prism_shader::PrismShaderPlugin,
        prism_gpu::PrismGpuPlugin,
        prism_compute::PrismComputePlugin,
        prism_instances::PrismInstancesPlugin,
        prism_std::PrismStdPlugin,
        prism_material::PrismMaterialPlugin,
        // The inspector's registry, services and panel systems. The shell is never opened.
        InspectorPlugin,
    ))
    .add_surface_material_asset::<Look>()
    .add_systems(Startup, setup);
    if check {
        app.add_systems(Update, verify);
    }
    app.run();
}

fn setup(world: &mut World) {
    world.spawn((Camera2d, IsDefaultUiCamera));
    let handle = world.resource_mut::<Assets<Look>>().add(Look::default());
    world.insert_resource(Keep(handle));
    // The host's layout: its own bar on the left, its own slot for the panel on the right.
    let theme = world.resource::<prism_inspector::theme::PrismTheme>().clone();
    let root = world.spawn(Node { width: percent(100), height: percent(100), ..default() }).id();
    world.spawn((
        Node { width: px(200), padding: UiRect::all(px(12)), ..default() },
        BackgroundColor(theme.color(prism_inspector::theme::token::SURFACE_CANVAS)),
        Text::new("Host chrome\n(not Prism's)"),
        ChildOf(root),
    ));
    let slot = world
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: px(0),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            BackgroundColor(theme.color(prism_inspector::theme::token::SURFACE_BASE)),
            HostSlot,
            ChildOf(root),
        ))
        .id();
    mount_panel(world, Panel::Materials, slot).expect("Materials is registered");
}

/// `HOST_ONE_PANEL_CHECK=1`: the panel fills inside the host's slot, no shell exists, a toast
/// shows without it, then exit.
#[allow(clippy::too_many_arguments)]
fn verify(
    ui: Res<InspectorUi>,
    widgets: Query<Entity, With<ParamWidget>>,
    parents: Query<&ChildOf>,
    slot: Query<Entity, With<HostSlot>>,
    toasts: Res<prism_inspector::widgets::kit::Toasts>,
    time: Res<Time>,
    mut commands: Commands,
    mut toasted: Local<bool>,
    mut exit: MessageWriter<AppExit>,
) {
    let t = time.elapsed_secs();
    let in_slot = widgets.iter().next().is_some_and(|w| {
        let mut e = w;
        while let Ok(p) = parents.get(e) {
            e = p.parent();
            if slot.single().is_ok_and(|s| s == e) {
                return true;
            }
        }
        false
    });
    if in_slot && !*toasted {
        *toasted = true;
        commands.trigger(ShowToast::info("Hosted", "toast without the shell"));
    }
    if in_slot && !toasts.is_idle() && ui.root().is_none() {
        println!("host_one_panel: OK (panel in the host slot, no shell, toast shown)");
        exit.write(AppExit::Success);
    } else if t > 20.0 {
        eprintln!(
            "host_one_panel: FAIL in_slot={in_slot} toast_idle={} shell={}",
            toasts.is_idle(),
            ui.root().is_some()
        );
        exit.write(AppExit::error());
    }
}
