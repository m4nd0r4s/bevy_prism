//! A host application registers its own pages with the shell (session U8s, prism-az1.100): a
//! `Studio` group with a Hierarchy page, a Console page in Prism's own Compute group (a sub-tab), a
//! shortcut, a palette command, a badge and a breadcrumb selection. Nothing of Prism changes.
//!
//!   cargo run -p prism_inspector --example host_pages
//!
//! `Ctrl+7` or `Ctrl+Shift+H` opens Hierarchy; `Cmd+K` and "Console" finds the other page. With
//! `HOST_PAGES_CHECK=1` the example opens both pages, checks them and exits (0 if all is well).
//!
//! Session U8t adds what a host with a document needs: a **status item** ("Building... 40%", then
//! "Build: 1 error", a click opens the Hierarchy page), a **host undo stack** (the Hierarchy page
//! names it: `Cmd+Z`, `Cmd+Shift+Z` and the History tab act on it), and enough groups (nine tabs)
//! that the tab strip overflows into its "..." menu at a 520 px zone. `PRISM_WAKE_LOG=1` prints what
//! asks for each frame.

use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use prism_inspector::fonts::Icon;
use prism_inspector::shell::strip::Badge;
use prism_inspector::shell::strip::TabOverflow;
use prism_inspector::shell::{
    Group, GroupSpec, HostStatus, Page, PageStatus, RegisterPage, StatusItem, StatusTone,
};
use prism_inspector::theme::token;
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_inspector_core::{HistoryView, HostHistory, RegisterHostHistory};

const HIERARCHY: Panel = Panel::new("studio.hierarchy");
const CONSOLE: Panel = Panel::new("studio.console");

/// The host's document: a stack of labels and a position (a real host keeps text edits).
#[derive(Resource)]
struct Doc {
    labels: Vec<String>,
    applied: usize,
}

impl Default for Doc {
    fn default() -> Self {
        Self { labels: vec!["Rename Player".into(), "Move Camera rig".into()], applied: 2 }
    }
}

/// What the shell needs of the host's stack: the labels and the position, undo, redo (and a jump,
/// which the default does with undo and redo).
struct DocHistory;

impl HostHistory for DocHistory {
    fn title(&self, _: &World) -> String {
        "scene.ron".into()
    }
    fn view(&self, w: &World) -> HistoryView {
        let d = w.resource::<Doc>();
        HistoryView { labels: d.labels.clone(), applied: d.applied }
    }
    fn undo(&self, w: &mut World) {
        let mut d = w.resource_mut::<Doc>();
        d.applied = d.applied.saturating_sub(1);
    }
    fn redo(&self, w: &mut World) {
        let mut d = w.resource_mut::<Doc>();
        d.applied = (d.applied + 1).min(d.labels.len());
    }
}

fn main() {
    let mut app = App::new();
    // The inspector reads the errors of Prism's shader plugin (a game has it through `PrismPlugins`).
    app.add_plugins((DefaultPlugins, prism_shader::PrismShaderPlugin, InspectorPlugin))
        .init_resource::<Doc>()
        // The shell asks this stack for `Cmd+Z` and the History tab while a page names it.
        .register_host_history("example.doc", DocHistory)
        // A group is a tab: an id, a title and an icon.
        .register_group(GroupSpec::new("studio", "Studio", Icon::Tree))
        .register_group(GroupSpec::new("example.assets", "Assets", Icon::Folder))
        .register_page(Page::new("example.assets", "Assets", Group::new("example.assets")))
        .register_group(GroupSpec::new("example.build", "Build", Icon::Cube))
        .register_page(Page::new("example.build", "Build", Group::new("example.build")))
        .register_page(
            Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
                .icon(Icon::Tree)
                .history("example.doc")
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
fn status(mut status: ResMut<PageStatus>, mut items: ResMut<HostStatus>, time: Res<Time>) {
    // A status item: building for two seconds (a spinner), then one error. Setting the same
    // item again is free, so a host can describe its state every frame.
    let t = time.elapsed_secs();
    if t < 2.0 {
        items.set(
            StatusItem::new("example.build", format!("Building... {}%", (t * 50.0) as u32))
                .tone(StatusTone::Busy),
        );
    } else {
        items.set(
            StatusItem::new("example.build", "Build: 1 error")
                .icon(Icon::Error)
                .tone(StatusTone::Error)
                .tooltip("Build", "The last build failed. Click to open the Hierarchy page.")
                .opens(HIERARCHY),
        );
    }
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
    doc: Res<Doc>,
    items: Res<HostStatus>,
    overflow: Query<&TabOverflow>,
    mut out: MessageWriter<InspectorUiCommand>,
    mut step: Local<(u32, u32)>,
    mut exit: MessageWriter<AppExit>,
) {
    step.1 += 1;
    match step.0 {
        0 if ui.details(HIERARCHY).is_some() => {
            println!("host_pages: Hierarchy is ready");
            // The shell's own `Undo` command takes the host's stack back one step.
            out.write(InspectorUiCommand::ZoneWidth(520.0));
            out.write(InspectorUiCommand::Undo);
            *step = (1, 0);
        }
        1 if step.1 > 10 => {
            let ok = doc.applied == 1 && items.get("example.build").is_some();
            let hidden = overflow.iter().next().map_or(0, |o| o.hidden.len());
            println!(
                "host_pages: host undo applied {} (want 1), status item {}, {hidden} tab(s) in the overflow menu",
                doc.applied,
                items.get("example.build").map_or("missing", |i| i.text()),
            );
            if !ok || hidden == 0 {
                eprintln!("host_pages: the host undo, the status item or the tab overflow failed");
                exit.write(AppExit::error());
                return;
            }
            out.write(InspectorUiCommand::Show(CONSOLE));
            *step = (2, 0);
        }
        2 if ui.details(CONSOLE).is_some() => {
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
