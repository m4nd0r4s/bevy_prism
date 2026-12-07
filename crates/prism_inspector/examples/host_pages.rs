//! A host application registers its own pages with the shell (session U8s, prism-az1.100): a
//! `Studio` group with a Hierarchy page, a Console page in Prism's own Compute group (a sub-tab), a
//! shortcut, a palette command, a badge and a breadcrumb selection. Nothing of Prism changes.
//!
//!   cargo run -p prism_inspector --example host_pages
//!
//! `Ctrl+7` or `Ctrl+Shift+H` opens Hierarchy; `Cmd+K` and "Console" finds the other page. With
//! `HOST_PAGES_CHECK=1` the example opens both pages, checks them and exits (0 if all is well).

use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use prism_inspector::fonts::Icon;
use prism_inspector::shell::strip::Badge;
use prism_inspector::shell::{Group, GroupSpec, Page, PageStatus, RegisterPage};
use prism_inspector::theme::token;
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};

const HIERARCHY: Panel = Panel::new("studio.hierarchy");
const CONSOLE: Panel = Panel::new("studio.console");

fn main() {
    let mut app = App::new();
    // The inspector reads the errors of Prism's shader plugin (a game has it through `PrismPlugins`).
    app.add_plugins((DefaultPlugins, prism_shader::PrismShaderPlugin, InspectorPlugin))
        // A group is a tab: an id, a title and an icon.
        .register_group(GroupSpec::new("studio", "Studio", Icon::Tree))
        .register_page(
            Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
                .icon(Icon::Tree)
                .shortcut("Ctrl+Shift+H")
                // Called when the page is shown, with the container the shell made for it; the
                // container is despawned when the page is left, so there is nothing to clean up.
                .body(|world, body| {
                    let names: Vec<String> = world
                        .query::<&Name>()
                        .iter(world)
                        .map(|n| n.as_str().to_string())
                        .filter(|n| !n.starts_with("prism_inspector"))
                        .take(12)
                        .collect();
                    let theme = world.resource::<prism_inspector::theme::PrismTheme>().clone();
                    for n in names {
                        world.spawn((
                            Text::new(n),
                            TextColor(theme.color(token::TEXT_PRIMARY)),
                            Node { margin: UiRect::all(Val::Px(4.0)), ..default() },
                            ChildOf(body),
                        ));
                    }
                }),
        )
        // A page in a group of Prism's: a fourth sub-tab of Compute.
        .register_page(
            Page::new("studio.console", "Console", Group::Compute).icon(Icon::Terminal).body(
                |world, body| {
                    world.spawn((Text::new("No messages."), ChildOf(body)));
                },
            ),
        )
        .add_systems(Startup, setup)
        .add_systems(Update, status);
    if std::env::var("HOST_PAGES_CHECK").is_ok() {
        app.add_systems(Update, check);
    }
    app.run();
}

fn setup(mut commands: Commands, mut out: MessageWriter<InspectorUiCommand>) {
    commands.spawn((Camera2d, IsDefaultUiCamera));
    commands.spawn((Name::new("Player"), Transform::default()));
    commands.spawn((Name::new("Camera rig"), Transform::default()));
    out.write(InspectorUiCommand::Show(HIERARCHY));
}

/// What the shell cannot read: a badge on the Studio tab and the selection after the page.
fn status(mut status: ResMut<PageStatus>, time: Res<Time>) {
    let errors = (time.elapsed_secs() / 2.0) as u32;
    status.set_badge(
        Group::new("studio"),
        if errors > 0 { Badge::Count(errors, true) } else { Badge::None },
    );
    status.set_selection(HIERARCHY, "Player");
}

/// The scripted check: show each page, wait for it, and exit.
fn check(
    ui: Res<InspectorUi>,
    mut out: MessageWriter<InspectorUiCommand>,
    mut step: Local<(u32, u32)>,
    mut exit: MessageWriter<AppExit>,
) {
    step.1 += 1;
    match step.0 {
        0 if ui.details(HIERARCHY).is_some() => {
            println!("host_pages: Hierarchy is ready");
            out.write(InspectorUiCommand::Show(CONSOLE));
            *step = (1, 0);
        }
        1 if ui.details(CONSOLE).is_some() => {
            println!("host_pages: Console is ready");
            exit.write(AppExit::Success);
        }
        _ if step.1 > 600 => {
            eprintln!("host_pages: a page never became ready");
            exit.write(AppExit::error());
        }
        _ => {}
    }
}
