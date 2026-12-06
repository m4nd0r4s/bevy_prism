//! The style gallery (prism-az1.3, `docs/ux-overhaul-proposal.md` section 3.8): every token, the type scale, the icons,
//! the three densities, the focus ring and the elevations, and the widget kit of U2 (prism-az1.4) in
//! every state at each density. The same scene is rendered offscreen by
//! `tests/style_gallery.rs` and compared with goldens.
//!
//!   cargo run -p prism_inspector --example style_gallery
//!
//! Wheel scrolls. `T` shows a toast of each severity. `S` cycles the UI scale (1.0, 1.5, 2.0), `D` cycles the density, `M` toggles
//! reduced motion (all through `UiPrefs`, so with `PRISM_UI_PREFS=/tmp/x.ron` they persist), `F9`
//! is the UI debug overlay: hover a control to see its box, hit area and tokens.

use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::ui::{IsDefaultUiCamera, ScrollPosition};
use prism_inspector::debug_ui::UiDebugPlugin;
use prism_inspector::gallery::spawn_gallery;
use prism_inspector::gallery_kit::{spawn_kit_gallery, spawn_split_demo};
use prism_inspector::theme::{Density, PrismTheme, PrismThemePlugin, UiPrefs};
use prism_inspector::widgets::kit::ShowToast;

#[derive(Component)]
struct Page;

fn main() {
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism style gallery".into(),
                    resolution: (1640, 1000).into(),
                    ..default()
                }),
                ..default()
            }),
            PrismThemePlugin { persist: true },
            UiDebugPlugin,
        ))
        .add_systems(Startup, setup)
        .add_systems(Update, (scroll, keys))
        .run();
}

fn setup(mut commands: Commands, theme: Res<PrismTheme>) {
    commands.spawn((Camera2d, IsDefaultUiCamera));
    let root = commands
        .spawn((
            Node { width: vw(100), height: vh(100), overflow: Overflow::scroll_y(), ..default() },
            BackgroundColor(theme.color(prism_inspector::theme::token::SURFACE_BASE)),
            ScrollPosition::default(),
            Page,
        ))
        .id();
    let page = spawn_gallery(&mut commands, &theme, root);
    // The kit: every primitive in every state, at each density.
    spawn_kit_gallery(&mut commands, &theme, page);
    spawn_split_demo(&mut commands, &theme, page);
}

fn scroll(mut wheel: MessageReader<MouseWheel>, mut page: Query<&mut ScrollPosition, With<Page>>) {
    for ev in wheel.read() {
        let dy = match ev.unit {
            MouseScrollUnit::Line => ev.y * 40.0,
            MouseScrollUnit::Pixel => ev.y,
        };
        for mut p in &mut page {
            p.y = (p.y - dy).max(0.0);
        }
    }
}

fn keys(keys: Res<ButtonInput<KeyCode>>, mut prefs: ResMut<UiPrefs>, mut commands: Commands) {
    // `T`: one toast of each severity (the first three go in a queue of three).
    if keys.just_pressed(KeyCode::KeyT) {
        commands.trigger(
            ShowToast::success("Saved materials/grass.mat.ron", "1 line changed, comments kept")
                .action("undo", "Undo"),
        );
        commands.trigger(ShowToast::info("Compiled in 0.4 ms", "The graph applied"));
        commands.trigger(ShowToast::warning(
            "GPU timings unavailable",
            "The adapter has no timestamp queries",
        ));
        commands.trigger(
            ShowToast::error("Shader rejected", "grass.wesl:42:9 expected `;`")
                .action("open", "Open"),
        );
    }
    if keys.just_pressed(KeyCode::KeyS) {
        prefs.ui_scale = match prefs.ui_scale {
            s if s < 1.25 => 1.5,
            s if s < 1.75 => 2.0,
            _ => 1.0,
        };
    }
    if keys.just_pressed(KeyCode::KeyD) {
        prefs.density = match prefs.density {
            Density::Compact => Density::Comfortable,
            Density::Comfortable => Density::Spacious,
            Density::Spacious => Density::Compact,
        };
    }
    if keys.just_pressed(KeyCode::KeyM) {
        prefs.reduce_motion = !prefs.reduce_motion;
    }
}
