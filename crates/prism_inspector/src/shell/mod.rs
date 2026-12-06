//! The shell (`docs/ux-overhaul-proposal.md` §3.1 to §3.7; session U3, prism-az1.5): what the
//! inspector's panels live in.
//!
//! ```text
//! ┌──────────────────────────────────────────────────────┬─────────────────────────────┐
//! │                                                      ▏ Prism ▸ Materials ▸ rock    ⌘K│ header 40
//! │                                                      ▏ ▣ Mat  ▨ Tex  ▤ Compute  ◈ Nodes  ✦ VFX  ⚠ │ tabs 38
//! │         the scene (an overlay: the zone covers it)   ▏ (Jobs · Buffers · Dependencies)│ sub-tabs 30
//! │                                                      ▏  the page: a list and details │
//! │                                                      ├─────────────────────────────┤
//! │                                                      ▏ drawer: Problems · Code · History
//! ├──────────────────────────────────────────────────────┴─────────────────────────────┤
//! │ status bar 24: view mode · selection · compile · errors · frame ms          🔔 ⚙ │
//! └─────────────────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! | Part | Module |
//! |---|---|
//! | the six groups of panels, the layout, the actions | this module |
//! | the tree: zone, header, tabs, host, drawer, status bar | [`build`] |
//! | the pages: built one at a time, behind a skeleton, freed when left or closed | [`pages`] |
//! | tab strip, sub-tabs and breadcrumb: state, badges, label rules by width | [`strip`] |
//! | the status bar | [`status`] |
//! | the bottom drawer | [`drawer`] |
//! | commands (`CommandRegistry`) and the palette | [`commands`], [`palette`] |
//! | settings and the notification center | [`popovers`] |
//! | the keys (`Ctrl+1..6`, `Ctrl+Tab`, `Cmd+K`) | [`keys`] |
//!
//! **The inspector is free while it is closed** (§7.1): closing despawns the whole tree, the
//! pages and the popups; opening builds the shell at once and the active page over the next
//! frames, behind a skeleton ([`pages`]); leaving a page despawns it. Every system of the shell
//! runs behind the `open` condition.

pub mod build;
pub mod commands;
pub mod drawer;
pub mod history;
pub mod keys;
pub mod notify;
pub mod pages;
pub mod palette;
pub mod popovers;
pub mod status;
pub mod strip;

use bevy::picking::events::PointerClick;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;

use crate::fonts::Icon;
use crate::panels::{InspectorUi, InspectorUiCommand, PANELS, Panel};
use crate::theme::{DRAWER_HEIGHT, Pillar, PrismTheme, UiPrefs, ZONE_WIDTH};
use crate::widgets::kit::{KitGate, ToastAnchor, Toasts};

/// Brackets the inspector's own systems (the shell's chain, the panels' updates, the kit's
/// per-frame systems) so the status bar can say what they cost: `Begin` stamps the clock, `End`
/// adds the time since (`UiCost`). The span is wall clock from the first to the last of them, so
/// a system of the game that runs in parallel in between is counted too: an upper bound, which
/// is the honest direction for a budget (§7.1).
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSpan {
    /// Stamps the clock.
    Begin,
    /// The inspector's systems.
    Systems,
    /// Adds the span to [`UiCost`].
    End,
}

/// What the inspector's systems cost (see [`UiSpan`]).
#[derive(Resource, Default, Debug)]
pub struct UiCost {
    started: Option<std::time::Instant>,
    /// Seconds in the span since the status bar last took the mean.
    sum: f64,
    frames: u32,
    /// The mean span of the last window, in milliseconds.
    pub last_ms: f32,
    /// The status bar's frame-time window: seconds, frames, and the last mean in ms.
    pub(crate) frame: (f32, u32, f32),
    /// Report 0 ms (the test rigs set it: a real clock in the status bar would make every
    /// capture different).
    pub deterministic: bool,
}

impl UiCost {
    /// Takes the mean span (ms) of the frames since the last call, and starts a new window.
    pub fn take_mean_ms(&mut self) -> f32 {
        if self.deterministic {
            self.sum = 0.0;
            self.frames = 0;
            return 0.0;
        }
        if self.frames > 0 {
            self.last_ms = (self.sum / f64::from(self.frames) * 1000.0) as f32;
        }
        self.sum = 0.0;
        self.frames = 0;
        self.last_ms
    }
}

fn ui_span_begin(mut cost: ResMut<UiCost>) {
    cost.started = Some(std::time::Instant::now());
}

fn ui_span_end(mut cost: ResMut<UiCost>) {
    if let Some(t) = cost.started.take() {
        cost.sum += t.elapsed().as_secs_f64();
        cost.frames += 1;
    }
}

/// The header's height, logical px.
pub const HEADER_H: f32 = 40.0;
/// The tab strip's height.
pub const TABS_H: f32 = 38.0;
/// The sub-tab strip's height.
pub const SUBTABS_H: f32 = 36.0;
/// The status bar's height (the toast host sits above it).
pub const STATUS_H: f32 = 24.0;
/// The drawer's title bar.
pub const DRAWER_BAR_H: f32 = 28.0;
/// The zone's width presets (§3.1); "maximize" is the fourth.
pub const ZONE_PRESETS: [f32; 3] = [420.0, 520.0, 720.0];
/// At this zone width or more every tab shows its label.
pub const LABELS_ALL: f32 = 520.0;
/// Between this width and [`LABELS_ALL`] only the active tab shows its label; below it the strip
/// is icons only (the labels are tooltips).
pub const LABELS_ACTIVE: f32 = 400.0;

/// One of the six groups of panels (§3.2): a tab each, with sub-tabs where the group has more than
/// one page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Materials.
    Materials,
    /// Textures.
    Textures,
    /// Compute: jobs, buffers and the dependency graph.
    Compute,
    /// Nodes: the shader graphs.
    Nodes,
    /// VFX: effects and particle modules.
    Vfx,
    /// Problems: the errors.
    Problems,
}

impl Group {
    /// All six, in tab order (`Ctrl+1` to `Ctrl+6`).
    pub const ALL: [Group; 6] = [
        Group::Materials,
        Group::Textures,
        Group::Compute,
        Group::Nodes,
        Group::Vfx,
        Group::Problems,
    ];

    /// The tab's label.
    pub const fn title(self) -> &'static str {
        match self {
            Group::Materials => "Materials",
            Group::Textures => "Textures",
            Group::Compute => "Compute",
            Group::Nodes => "Nodes",
            Group::Vfx => "VFX",
            Group::Problems => "Problems",
        }
    }

    /// The tab's icon.
    pub const fn icon(self) -> Icon {
        match self {
            Group::Materials => Icon::Materials,
            Group::Textures => Icon::Textures,
            Group::Compute => Icon::Compute,
            Group::Nodes => Icon::Nodes,
            Group::Vfx => Icon::Vfx,
            Group::Problems => Icon::Problems,
        }
    }

    /// The pillar whose accent the group wears.
    pub const fn pillar(self) -> Pillar {
        match self {
            Group::Materials => Pillar::Materials,
            Group::Textures | Group::Problems => Pillar::Tools,
            Group::Compute => Pillar::Compute,
            Group::Nodes => Pillar::Graph,
            Group::Vfx => Pillar::Vfx,
        }
    }

    /// The pages (sub-tabs) of the group, the first being the one it opens on.
    pub const fn pages(self) -> &'static [Panel] {
        match self {
            Group::Materials => &[Panel::Materials],
            Group::Textures => &[Panel::Textures],
            Group::Compute => &[Panel::Compute, Panel::Buffers, Panel::Graph],
            Group::Nodes => &[Panel::Nodes],
            Group::Vfx => &[Panel::Vfx, Panel::Particles],
            Group::Problems => &[Panel::Errors],
        }
    }

    /// The group a page belongs to.
    pub fn of(panel: Panel) -> Group {
        Group::ALL
            .into_iter()
            .find(|g| g.pages().contains(&panel))
            .unwrap_or(Group::Materials)
    }

    /// Position in [`Group::ALL`].
    pub fn index(self) -> usize {
        Group::ALL.iter().position(|g| *g == self).unwrap_or(0)
    }

    /// The key that opens it: `Ctrl+1` to `Ctrl+6`.
    pub fn shortcut(self) -> String {
        format!("Ctrl+{}", self.index() + 1)
    }
}

/// A tab of the bottom drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DrawerTab {
    /// The errors (a placeholder list until U9).
    #[default]
    Problems,
    /// The generated code (U7).
    Code,
    /// The undo history (U5).
    History,
}

impl DrawerTab {
    /// All three.
    pub const ALL: [DrawerTab; 3] = [DrawerTab::Problems, DrawerTab::Code, DrawerTab::History];

    /// The id kept in the prefs.
    pub const fn id(self) -> &'static str {
        match self {
            DrawerTab::Problems => "problems",
            DrawerTab::Code => "code",
            DrawerTab::History => "history",
        }
    }

    /// The tab's label.
    pub const fn title(self) -> &'static str {
        match self {
            DrawerTab::Problems => "Problems",
            DrawerTab::Code => "Code",
            DrawerTab::History => "History",
        }
    }

    /// From the prefs id.
    pub fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|t| t.id() == id)
            .unwrap_or_default()
    }
}

/// The layout of the zones: what the splitter, the presets and the settings change, and what is
/// persisted in [`UiPrefs`] (`.prism/ui.ron`).
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct ShellLayout {
    /// The right zone's width, logical px (360 to 960).
    pub width: f32,
    /// The zone fills the window.
    pub maximized: bool,
    /// The bottom drawer shows.
    pub drawer_open: bool,
    /// The drawer's height.
    pub drawer_height: f32,
    /// The drawer's tab.
    pub drawer_tab: DrawerTab,
    /// The camera viewport is inset to the area the zone leaves free (off: the zone overlays).
    pub inset_viewport: bool,
    /// The page each group opens on (its last sub-tab).
    pub sub_tabs: [Panel; 6],
}

impl Default for ShellLayout {
    fn default() -> Self {
        Self::from_prefs(&UiPrefs::default())
    }
}

impl ShellLayout {
    /// The layout the prefs describe.
    pub fn from_prefs(p: &UiPrefs) -> Self {
        let mut sub_tabs = Group::ALL.map(|g| g.pages()[0]);
        for g in Group::ALL {
            if let Some(name) = p.sub_tabs.get(g.title())
                && let Some(page) = g.pages().iter().find(|pg| pg.title() == name)
            {
                sub_tabs[g.index()] = *page;
            }
        }
        Self {
            width: p.zone_width.clamp(ZONE_WIDTH.0, ZONE_WIDTH.1),
            maximized: false,
            drawer_open: p.drawer_open,
            drawer_height: p.drawer_height.clamp(DRAWER_HEIGHT.0, DRAWER_HEIGHT.1),
            drawer_tab: DrawerTab::from_id(&p.drawer_tab),
            inset_viewport: p.inset_viewport,
            sub_tabs,
        }
    }

    /// Writes the layout into the prefs (only the fields that differ, so an idle layout does not
    /// flag the prefs as changed).
    pub fn write_prefs(&self, p: &mut UiPrefs, panel: Panel) {
        let mut next = p.clone();
        next.zone_width = self.width;
        next.drawer_open = self.drawer_open;
        next.drawer_height = self.drawer_height;
        next.drawer_tab = self.drawer_tab.id().into();
        next.inset_viewport = self.inset_viewport;
        next.last_panel = panel.title().into();
        for g in Group::ALL {
            next.sub_tabs
                .insert(g.title().into(), self.sub_tabs[g.index()].title().into());
        }
        if next != *p {
            *p = next;
        }
    }
}

/// How big the zone actually is (read back from the layout), for what depends on it: the label
/// rule of the tabs, the toast host, the node overlay.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct ShellMetrics {
    /// The zone's width, logical px (0 while closed).
    pub zone_width: f32,
}

/// A page of the zone: the entities of its body.
#[derive(Clone, Copy, Debug)]
pub struct PageEntities {
    /// The body: the scroll area and its scrollbar.
    pub body: Entity,
    /// The scroll area (the list and the details).
    pub scroll: Entity,
    /// The list (a virtual table).
    pub list: Entity,
    /// The details container.
    pub details: Entity,
    /// The page may fill its content (one frame after its container exists).
    pub ready: bool,
}

/// The shell's fixed entities.
#[derive(Clone, Copy, Debug)]
pub struct ShellEntities {
    /// The row that holds the splitter handle and the zone.
    pub row: Entity,
    /// The splitter handle (the zone's left edge).
    pub handle: Entity,
    /// The zone: a column of header, tabs, host and drawer.
    pub zone: Entity,
    /// The accent stripe at the zone's top.
    pub stripe: Entity,
    /// The breadcrumb.
    pub crumbs: Entity,
    /// The `Cmd+K` pill.
    pub pill: Entity,
    /// The tab strip (a `TabList`).
    pub tabs: Entity,
    /// The six group tabs.
    pub group_tabs: [Entity; 6],
    /// The sub-tab strip's row (hidden when the group has one page).
    pub sub_row: Entity,
    /// The sub-tab strip (a `TabList`).
    pub sub_tabs: Entity,
    /// The page host.
    pub host: Entity,
    /// The drawer's splitter handle (its top edge).
    pub drawer_handle: Entity,
    /// The drawer.
    pub drawer: Entity,
    /// The status bar.
    pub status: Entity,
    pub(crate) pages: [Option<PageEntities>; PANELS],
}

/// What a click on a piece of the shell's chrome does ([`ShellButton`]).
#[derive(Clone, Debug, PartialEq)]
pub enum ShellAction {
    /// Opens a group (on its remembered sub-tab).
    Group(Group),
    /// Opens a page.
    Page(Panel),
    /// Opens the command palette.
    Palette,
    /// Opens the settings.
    Settings,
    /// Opens the notification list.
    Notifications,
    /// Shows or hides the drawer.
    ToggleDrawer,
    /// Shows a drawer tab (and the drawer).
    DrawerTab(DrawerTab),
    /// The view-mode menu.
    ViewModes,
    /// Opens the Problems group.
    Problems,
    /// Toggles "maximize".
    ToggleMaximize,
    /// One step back in the active scope.
    Undo,
    /// One step forward in the active scope.
    Redo,
    /// A step of the History tab: how many steps stay applied.
    HistoryJump(usize),
}

/// A piece of chrome that does something when clicked (or on `Enter` and `Space`): one global
/// observer answers all of them, so a button costs no observer of its own.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct ShellButton(pub ShellAction);

/// The shell's own state between frames.
#[derive(Resource, Default)]
pub struct ShellState {
    /// Rebuild the whole tree (the density or the palette changed).
    pub(crate) rebuild: bool,
    /// The page whose container is built next frame (its skeleton shows).
    pub(crate) pending: Option<Panel>,
    /// The skeleton in the host.
    pub(crate) skeleton: Option<Entity>,
    /// The theme the tree was built with.
    pub(crate) theme: Option<PrismTheme>,
    /// Real time of the last change of the layout not yet written to the prefs.
    pub(crate) layout_dirty_since: Option<f32>,
    /// Real time the theme file was last read, and its modification time.
    pub(crate) theme_file: Option<(f32, Option<std::time::SystemTime>)>,
}

/// Whether the inspector is open (the run condition of every system of the shell).
pub fn shell_open(ui: Res<InspectorUi>) -> bool {
    ui.open && ui.ui.is_some()
}

/// Runs what a click on a piece of chrome asks.
pub fn run_action(world: &mut World, action: ShellAction) {
    let message = match action {
        ShellAction::Group(g) => InspectorUiCommand::ShowGroup(g),
        ShellAction::Page(p) => InspectorUiCommand::Show(p),
        ShellAction::Palette => InspectorUiCommand::Palette(true),
        ShellAction::Settings => InspectorUiCommand::Settings(true),
        ShellAction::Notifications => InspectorUiCommand::Notifications(true),
        ShellAction::ToggleDrawer => InspectorUiCommand::ToggleDrawer,
        ShellAction::DrawerTab(t) => InspectorUiCommand::Drawer(Some(t)),
        ShellAction::Problems => InspectorUiCommand::ShowGroup(Group::Problems),
        ShellAction::ToggleMaximize => InspectorUiCommand::ToggleMaximize,
        ShellAction::Undo => InspectorUiCommand::Undo,
        ShellAction::Redo => InspectorUiCommand::Redo,
        ShellAction::HistoryJump(n) => InspectorUiCommand::UndoTo(n),
        ShellAction::ViewModes => {
            status::open_view_menu(world);
            return;
        }
    };
    world.write_message(message);
}

/// Shows page `p` (opens the inspector if it is closed) and remembers it as its group's sub-tab.
pub fn show_panel(world: &mut World, p: Panel) {
    build::set_open(world, true);
    world.resource_mut::<ShellLayout>().sub_tabs[Group::of(p).index()] = p;
    world.resource_mut::<InspectorUi>().panel = p;
}

/// Shows a group on its remembered sub-tab.
pub fn show_group(world: &mut World, g: Group) {
    let p = world.resource::<ShellLayout>().sub_tabs[g.index()];
    show_panel(world, p);
}

/// Handles the commands that are the shell's own. Returns whether it did.
pub(crate) fn handle_command(world: &mut World, cmd: &InspectorUiCommand) -> bool {
    match cmd {
        InspectorUiCommand::ShowGroup(g) => show_group(world, *g),
        InspectorUiCommand::Palette(true) => palette::open(world),
        InspectorUiCommand::Palette(false) => palette::close(world),
        InspectorUiCommand::Settings(true) => popovers::open_settings(world),
        InspectorUiCommand::Notifications(true) => popovers::open_notifications(world),
        InspectorUiCommand::Settings(false) | InspectorUiCommand::Notifications(false) => {
            popovers::close_popovers(world);
        }
        InspectorUiCommand::Undo => history::undo_now(world),
        InspectorUiCommand::Redo => history::redo_now(world),
        InspectorUiCommand::UndoTo(n) => history::jump_now(world, *n),
        InspectorUiCommand::ZoneWidth(w) => {
            build::set_open(world, true);
            let mut l = world.resource_mut::<ShellLayout>();
            l.width = w.clamp(ZONE_WIDTH.0, ZONE_WIDTH.1);
            l.maximized = false;
        }
        InspectorUiCommand::ToggleMaximize => {
            build::set_open(world, true);
            let mut l = world.resource_mut::<ShellLayout>();
            l.maximized = !l.maximized;
        }
        InspectorUiCommand::ToggleDrawer => {
            build::set_open(world, true);
            let mut l = world.resource_mut::<ShellLayout>();
            l.drawer_open = !l.drawer_open;
        }
        InspectorUiCommand::Drawer(tab) => {
            build::set_open(world, true);
            let mut l = world.resource_mut::<ShellLayout>();
            match tab {
                Some(t) => {
                    l.drawer_open = true;
                    l.drawer_tab = *t;
                }
                None => l.drawer_open = false,
            }
        }
        _ => return false,
    }
    true
}

fn on_button_click(mut ev: On<PointerClick>, buttons: Query<&ShellButton>, mut commands: Commands) {
    if ev.button != PointerButton::Primary {
        return;
    }
    if let Ok(b) = buttons.get(ev.entity) {
        ev.propagate(false);
        let action = b.0.clone();
        commands.queue(move |w: &mut World| run_action(w, action));
    }
}

fn on_button_key(
    mut ev: On<bevy::input_focus::FocusedInput<bevy::input::keyboard::KeyboardInput>>,
    buttons: Query<&ShellButton>,
    mut commands: Commands,
) {
    use bevy::input::ButtonState;
    use bevy::input::keyboard::Key;
    let hop = ev.event_target();
    let Ok(b) = buttons.get(hop) else { return };
    if ev.input.state != ButtonState::Pressed
        || ev.original_event_target() != hop
        || !matches!(ev.input.logical_key, Key::Enter | Key::Space)
    {
        return;
    }
    ev.propagate(false);
    let action = b.0.clone();
    commands.queue(move |w: &mut World| run_action(w, action));
}

/// Whether the kit's per-frame systems have anything to do: the inspector is open, or a toast is
/// still showing. Written every frame (one comparison), so a closed inspector costs nothing.
fn update_gate(ui: Res<InspectorUi>, toasts: Res<Toasts>, mut gate: ResMut<KitGate>) {
    let want = ui.open || !toasts.is_idle();
    if gate.0 != want {
        gate.0 = want;
    }
}

/// Registers the shell. Called by [`InspectorPlugin`](crate::InspectorPlugin).
pub(crate) fn build_plugin(app: &mut App) {
    let prefs = app.world().get_resource::<UiPrefs>().cloned();
    let layout = prefs
        .as_ref()
        .map(ShellLayout::from_prefs)
        .unwrap_or_default();
    app.insert_resource(layout)
        .init_resource::<ShellState>()
        .init_resource::<ShellMetrics>()
        .init_resource::<ToastAnchor>()
        .init_resource::<commands::CommandRegistry>()
        .init_resource::<palette::PaletteState>()
        .init_resource::<popovers::NotificationLog>()
        .init_resource::<history::HistoryState>()
        .init_resource::<UiCost>()
        .configure_sets(
            Update,
            (UiSpan::Begin, UiSpan::Systems, UiSpan::End).chain(),
        )
        .add_systems(
            Update,
            ui_span_begin.in_set(UiSpan::Begin).run_if(shell_open),
        )
        .add_systems(Update, ui_span_end.in_set(UiSpan::End).run_if(shell_open))
        // Closed means free: the kit's systems wait for the gate.
        .insert_resource(KitGate(false))
        .add_observer(on_button_click)
        .add_observer(on_button_key)
        .add_observer(strip::on_group_selected)
        .add_observer(strip::on_sub_selected)
        .add_observer(status::on_menu_chosen)
        .add_observer(popovers::on_setting_changed)
        .add_observer(popovers::on_setting_number)
        .add_observer(popovers::on_setting_bool)
        .add_observer(popovers::on_settings_button)
        .add_observer(popovers::record_toast)
        .add_observer(history::on_history_button)
        .add_observer(drawer::on_split)
        .add_observer(build::on_zone_split)
        .add_observer(palette::on_palette_key)
        .add_observer(palette::on_row_click)
        .add_observer(palette::on_chip_click)
        .add_observer(palette::on_row_hover)
        .add_observer(palette::on_scrim_press)
        .add_systems(
            Update,
            (keys::shell_keys, update_gate, popovers::close_on_escape)
                .in_set(UiSpan::Systems)
                .before(prism_inspector_core::InspectorSystems::Commands),
        )
        .add_systems(
            Update,
            (
                pages::drive,
                pages::empty_states,
                build::sync_layout,
                build::apply_inset,
                strip::sync,
                strip::sync_crumbs,
                status::sync,
                history::track,
                history::sync_buttons,
                history::style_rows,
                drawer::sync,
                palette::drive,
                palette::prewarm,
                popovers::sync,
                build::persist_layout,
                build::watch_theme,
            )
                .chain()
                .in_set(UiSpan::Systems)
                .after(crate::panels::apply_ui_commands)
                .run_if(shell_open),
        );
    popovers::build(app);
    commands::register_defaults(app);
}
