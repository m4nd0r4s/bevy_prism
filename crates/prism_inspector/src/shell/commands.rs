//! The command registry (§3.3): everything the palette can run.
//!
//! A [`Command`] is `{ id, title, keywords, scope, shortcut, enabled, run }`. Most `run`s only
//! **write the message the control would write** (`InspectorUiCommand`, `InspectorCommand`,
//! `NodesPanelCommand`, `ViewCommand`), so there is one code path and the headless tests cover it.
//!
//! Two kinds of command exist:
//!
//! - **static** commands, registered once ([`CommandRegistry::add`], or
//!   [`RegisterCommand::register_command`] from a plugin): panels and sub-tabs, view modes, the
//!   layout, the settings, the graph tools;
//! - **dynamic** ones, made by a **provider** ([`CommandRegistry::add_provider`]) each time the
//!   palette opens, from what exists then: every material, job, buffer, texture, graph, effect
//!   and error to go to, and the commands that only make sense for the selection (`Save grass`,
//!   `Pause cull_grass`).
//!
//! **Contextual first** (as Linear does): a command with a [`Scope`] other than `Global` whose
//! `context` is true is listed under "For the selection" above the rest.

use std::borrow::Cow;
use std::sync::Arc;

use bevy::prelude::*;
use prism_debug::{DebugSettings, DebugView};
use prism_inspector_core::{
    GraphEditor, InspectorCommand, InspectorModel, NodesPanelCommand, graph::RescanPgraph,
};

use super::{DrawerTab, Group, PageRegistry};
use crate::fonts::Icon;
use crate::panels::nodes::{NodesUi, NodesUiCommand};
use crate::panels::{InspectorUi, InspectorUiCommand, Panel};
use crate::theme::{Density, Pillar, UiPrefs};
use crate::view::{ViewCommand, ViewSelection};

/// What runs a command.
pub type RunFn = Arc<dyn Fn(&mut World) + Send + Sync>;
/// A question about the world: is the command enabled, is it relevant now.
pub type ReadFn = Arc<dyn Fn(&World) -> bool + Send + Sync>;
/// Makes commands from what exists when the palette opens.
pub type Provider = Arc<dyn Fn(&World) -> Vec<Command> + Send + Sync>;

/// Which group of results a command is listed under, and which chip of the palette shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Does something.
    Command,
    /// Goes somewhere: a panel, a sub-tab, an item of a list.
    Navigate,
    /// Changes a setting.
    Setting,
}

/// Where a command applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Anywhere.
    Global,
    /// While a group's panels are shown.
    Panel(Group),
    /// While the node canvas is open.
    Canvas,
    /// For the selected item.
    Selection,
}

/// A command.
#[derive(Clone)]
pub struct Command {
    /// A stable id (`panel.materials`, `view.mode.base_color`).
    pub id: Cow<'static, str>,
    /// The title the palette lists and searches.
    pub title: String,
    /// Search words, comma-separated (`write,store`).
    pub keywords: String,
    /// Which chip it belongs to.
    pub kind: Kind,
    /// Where it applies.
    pub scope: Scope,
    /// The key, shown as a pill (`F12`, `Ctrl+1`).
    pub shortcut: Option<String>,
    /// The icon in the row's badge.
    pub icon: Option<Icon>,
    /// The pillar whose color the badge takes.
    pub pillar: Option<Pillar>,
    /// A dim line after the title (`writes materials/grass.mat.ron`).
    pub hint: Option<String>,
    /// A disabled command is not listed.
    pub enabled: Option<ReadFn>,
    /// Whether the command is about what is selected or open now.
    pub context: Option<ReadFn>,
    /// What it does.
    pub run: RunFn,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("kind", &self.kind)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl Command {
    /// A global command.
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        title: impl Into<String>,
        run: impl Fn(&mut World) + Send + Sync + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            keywords: String::new(),
            kind: Kind::Command,
            scope: Scope::Global,
            shortcut: None,
            icon: None,
            pillar: None,
            hint: None,
            enabled: None,
            context: None,
            run: Arc::new(run),
        }
    }

    /// A command that writes one message.
    pub fn message<M: Message + Clone>(
        id: impl Into<Cow<'static, str>>,
        title: impl Into<String>,
        message: M,
    ) -> Self {
        Self::new(id, title, move |w: &mut World| {
            w.write_message(message.clone());
        })
    }

    /// With search words.
    pub fn keywords(mut self, k: &str) -> Self {
        self.keywords = k.into();
        self
    }

    /// Its kind.
    pub fn kind(mut self, k: Kind) -> Self {
        self.kind = k;
        self
    }

    /// Where it applies.
    pub fn scope(mut self, s: Scope) -> Self {
        self.scope = s;
        self
    }

    /// Its key.
    pub fn shortcut(mut self, s: impl Into<String>) -> Self {
        self.shortcut = Some(s.into());
        self
    }

    /// Its icon.
    pub fn icon(mut self, i: Icon) -> Self {
        self.icon = Some(i);
        self
    }

    /// Its pillar.
    pub fn pillar(mut self, p: Pillar) -> Self {
        self.pillar = Some(p);
        self
    }

    /// Its hint line.
    pub fn hint(mut self, h: impl Into<String>) -> Self {
        self.hint = Some(h.into());
        self
    }

    /// Listed only while `f` is true.
    pub fn enabled_if(mut self, f: impl Fn(&World) -> bool + Send + Sync + 'static) -> Self {
        self.enabled = Some(Arc::new(f));
        self
    }

    /// Listed first ("For the selection") while `f` is true.
    pub fn contextual_if(mut self, f: impl Fn(&World) -> bool + Send + Sync + 'static) -> Self {
        self.context = Some(Arc::new(f));
        self
    }

    /// Whether the command is listed now.
    pub fn is_enabled(&self, world: &World) -> bool {
        self.enabled.as_ref().is_none_or(|f| f(world))
    }

    /// Whether the command is about what the user is looking at now.
    pub fn is_contextual(&self, world: &World) -> bool {
        match (&self.context, self.scope) {
            (Some(f), _) => f(world),
            (None, Scope::Global) => false,
            (None, Scope::Panel(g)) => world
                .get_resource::<InspectorUi>()
                .zip(world.get_resource::<PageRegistry>())
                .is_some_and(|(ui, r)| r.group_of(ui.panel) == g),
            (None, Scope::Canvas) => world
                .get_resource::<NodesUi>()
                .is_some_and(|n| n.canvas_open),
            (None, Scope::Selection) => false,
        }
    }
}

/// Everything the palette can run.
#[derive(Resource, Default)]
pub struct CommandRegistry {
    commands: Vec<Command>,
    providers: Vec<Provider>,
}

impl CommandRegistry {
    /// Registers a static command. A command with the same id replaces the earlier one.
    pub fn add(&mut self, c: Command) {
        match self.commands.iter_mut().find(|x| x.id == c.id) {
            Some(slot) => *slot = c,
            None => self.commands.push(c),
        }
    }

    /// Registers a provider of dynamic commands.
    pub fn add_provider(&mut self, p: impl Fn(&World) -> Vec<Command> + Send + Sync + 'static) {
        self.providers.push(Arc::new(p));
    }

    /// The static commands.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// A static command by id.
    pub fn get(&self, id: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.id == id)
    }

    /// The providers (cloned, so the world can be read while they run).
    pub fn providers(&self) -> Vec<Provider> {
        self.providers.clone()
    }
}

/// Every command that is enabled now: the static ones, then what the providers make.
pub fn resolve(world: &World) -> Vec<Command> {
    let Some(reg) = world.get_resource::<CommandRegistry>() else {
        return Vec::new();
    };
    let mut all: Vec<Command> = reg.commands.clone();
    for p in reg.providers() {
        all.extend(p(world));
    }
    all.retain(|c| c.is_enabled(world));
    all
}

/// Runs a command by id (a static one, or one a provider makes now).
pub fn run_by_id(world: &mut World, id: &str) -> bool {
    let found = resolve(world).into_iter().find(|c| c.id == id);
    match found {
        Some(c) => {
            (c.run)(world);
            true
        }
        None => false,
    }
}

/// `App::register_command`: how a plugin adds to the palette.
pub trait RegisterCommand {
    /// Registers a static command.
    fn register_command(&mut self, c: Command) -> &mut Self;
    /// Registers a provider of dynamic commands.
    fn register_command_provider(
        &mut self,
        p: impl Fn(&World) -> Vec<Command> + Send + Sync + 'static,
    ) -> &mut Self;
}

impl RegisterCommand for App {
    fn register_command(&mut self, c: Command) -> &mut Self {
        self.world_mut()
            .get_resource_or_insert_with(CommandRegistry::default)
            .add(c);
        self
    }

    fn register_command_provider(
        &mut self,
        p: impl Fn(&World) -> Vec<Command> + Send + Sync + 'static,
    ) -> &mut Self {
        self.world_mut()
            .get_resource_or_insert_with(CommandRegistry::default)
            .add_provider(p);
        self
    }
}

/// A shortcut as the keyboard prints it: `Cmd+Shift+S` is `⌘⇧S` on a Mac, as written elsewhere.
pub fn display_shortcut(s: &str) -> String {
    if !cfg!(target_os = "macos") {
        return s.to_string();
    }
    if !s.contains('+') || s == "+" {
        return s.to_string();
    }
    let mut out = String::new();
    let parts: Vec<&str> = s.split('+').collect();
    for (i, p) in parts.iter().enumerate() {
        match *p {
            "Cmd" => out.push('⌘'),
            "Ctrl" => out.push('⌃'),
            "Shift" => out.push('⇧'),
            "Alt" | "Opt" => out.push('⌥'),
            other => {
                out.push_str(other);
                if i + 1 < parts.len() {
                    out.push('+');
                }
            }
        }
    }
    out
}

/// `base_color` as `Base color`.
pub fn title_case(s: &str) -> String {
    let mut out = String::new();
    for (i, w) in s.split('_').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let mut cs = w.chars();
        if let Some(f) = cs.next() {
            if i == 0 {
                out.extend(f.to_uppercase());
            } else {
                out.push(f);
            }
            out.push_str(cs.as_str());
        }
    }
    out
}

/// A view mode's title in the palette (`base_color` is `Base color`).
pub fn view_mode_title(v: DebugView) -> String {
    title_case(v.name())
}

/// Shows the next (`+1`) or the previous (`-1`) group, wrapping.
fn step_group(w: &mut World, by: isize) {
    let r = w.resource::<PageRegistry>();
    let n = r.group_count() as isize;
    if n == 0 {
        return;
    }
    let cur = r.group_index(r.group_of(w.resource::<InspectorUi>().panel)) as isize;
    if let Some(g) = r.group_at((cur + by).rem_euclid(n) as usize) {
        w.write_message(InspectorUiCommand::ShowGroup(g));
    }
}

fn selection_exists(w: &World, panel: Panel) -> bool {
    let ui = w.resource::<InspectorUi>();
    ui.panel == panel
        && match panel {
            Panel::Materials => ui.material.is_some(),
            Panel::Compute => ui.job.is_some(),
            _ => false,
        }
}

/// Registers the commands of the shell and of the panels (about 90 static commands and the
/// providers). Called by the shell's plugin.
#[allow(clippy::too_many_lines)]
pub(crate) fn register_defaults(app: &mut App) {
    let mut cmds: Vec<Command> = Vec::new();

    // ---- the inspector ---------------------------------------------------------------------
    cmds.push(
        Command::message(
            "shell.toggle",
            "Toggle inspector",
            InspectorUiCommand::Toggle,
        )
        .shortcut("F12")
        .icon(Icon::PanelRight)
        .keywords("open,close,show,hide"),
    );
    cmds.push(
        Command::message(
            "help.shortcuts",
            "Show keyboard shortcuts",
            InspectorUiCommand::Settings(true),
        )
        .shortcut("?")
        .icon(Icon::Keyboard)
        .keywords("keys,keymap,help"),
    );

    // ---- navigation -------------------------------------------------------------------------
    // One command per group, and per page of a group with siblings: made by the page registry
    // (`registry::sync_commands` keeps them current), the same for Prism's pages and a host's.
    let pages = app
        .world_mut()
        .get_resource_or_insert_with(PageRegistry::default)
        .clone();
    cmds.extend(pages.group_commands());
    cmds.push(
        Command::new("panel.next", "Next panel", |w: &mut World| {
            step_group(w, 1);
        })
        .kind(Kind::Navigate)
        .shortcut("Ctrl+Tab")
        .icon(Icon::ChevronRight),
    );
    cmds.push(
        Command::new("panel.previous", "Previous panel", |w: &mut World| {
            step_group(w, -1);
        })
        .kind(Kind::Navigate)
        .shortcut("Ctrl+Shift+Tab")
        .icon(Icon::ChevronLeft),
    );
    cmds.extend(pages.page_commands());

    // ---- view modes, NaN, pixel -------------------------------------------------------------
    cmds.push(
        Command::message("view.next", "Next view mode", ViewCommand::Cycle)
            .shortcut("F5")
            .icon(Icon::Eye)
            .pillar(Pillar::Tools)
            .keywords("cycle,mode,debug"),
    );
    for v in DebugView::ALL {
        cmds.push(
            Command::message(
                format!("view.mode.{}", v.name()),
                format!("View mode: {}", view_mode_title(v)),
                ViewCommand::Set(ViewSelection::Prism(v)),
            )
            .icon(Icon::Eye)
            .pillar(Pillar::Tools)
            .keywords("debug,channel,visualize"),
        );
    }
    cmds.push(
        Command::new("nan.toggle", "Toggle NaN detector", |w: &mut World| {
            let on = w.resource::<DebugSettings>().nan_detector;
            w.write_message(InspectorCommand::NanDetector(!on));
        })
        .shortcut("F6")
        .icon(Icon::Bug)
        .pillar(Pillar::Tools)
        .keywords("nan,inf,detector"),
    );
    cmds.push(
        Command::message(
            "nan.first",
            "Go to first NaN",
            InspectorCommand::SelectFirstNan,
        )
        .shortcut("F7")
        .icon(Icon::Bug)
        .pillar(Pillar::Tools)
        .keywords("nan,inf,pixel"),
    );
    cmds.push(
        Command::message(
            "pixel.clear",
            "Clear pixel selection",
            InspectorCommand::ClearSelection,
        )
        .icon(Icon::Close)
        .pillar(Pillar::Tools)
        .keywords("pixel,thread,deselect"),
    );

    // ---- layout -----------------------------------------------------------------------------
    for w in super::ZONE_PRESETS {
        cmds.push(
            Command::message(
                format!("layout.zone.{w}"),
                format!("Zone width: {w} px"),
                InspectorUiCommand::ZoneWidth(w),
            )
            .icon(Icon::PanelRight)
            .keywords("resize,wide,narrow,column"),
        );
    }
    cmds.push(
        Command::message(
            "layout.maximize",
            "Maximize the panel",
            InspectorUiCommand::ToggleMaximize,
        )
        .icon(Icon::Maximize)
        .keywords("fullscreen,zone,restore"),
    );
    cmds.push(
        Command::message(
            "layout.drawer",
            "Toggle drawer",
            InspectorUiCommand::ToggleDrawer,
        )
        .shortcut("Ctrl+J")
        .icon(Icon::PanelBottom)
        .keywords("bottom,problems,code,history"),
    );
    for t in DrawerTab::ALL {
        cmds.push(
            Command::message(
                format!("layout.drawer.{}", t.id()),
                format!("Drawer: {}", t.title()),
                InspectorUiCommand::Drawer(Some(t)),
            )
            .icon(Icon::PanelBottom),
        );
    }
    cmds.push(
        Command::new(
            "layout.inset",
            "Toggle: inset the scene viewport",
            |w: &mut World| {
                super::popovers::toggle_inset(w);
            },
        )
        .kind(Kind::Setting)
        .icon(Icon::Frame)
        .keywords("overlay,camera,viewport,scene"),
    );

    // ---- settings ---------------------------------------------------------------------------
    cmds.push(
        Command::message(
            "settings.open",
            "Open settings",
            InspectorUiCommand::Settings(true),
        )
        .kind(Kind::Setting)
        .shortcut(if cfg!(target_os = "macos") {
            "⌘,"
        } else {
            "Ctrl+,"
        })
        .icon(Icon::Settings)
        .keywords("preferences,options"),
    );
    for d in Density::ALL {
        cmds.push(
            Command::new(
                format!("settings.density.{}", d.label().to_ascii_lowercase()),
                format!("Density: {}", d.label()),
                move |w: &mut World| super::popovers::set_density(w, d),
            )
            .kind(Kind::Setting)
            .icon(Icon::Sliders)
            .keywords("compact,comfortable,spacious,size,rows"),
        );
    }
    for pct in [75u32, 100, 125, 150, 200] {
        cmds.push(
            Command::new(
                format!("settings.scale.{pct}"),
                format!("UI scale: {pct}%"),
                move |w: &mut World| {
                    super::popovers::set_ui_scale(w, pct as f32 / 100.0);
                },
            )
            .kind(Kind::Setting)
            .icon(Icon::ZoomIn)
            .keywords("zoom,size,dpi"),
        );
    }
    cmds.push(
        Command::new(
            "settings.motion",
            "Toggle reduce motion",
            |w: &mut World| {
                super::popovers::toggle_reduce_motion(w);
            },
        )
        .kind(Kind::Setting)
        .icon(Icon::Sliders)
        .keywords("animation,accessibility"),
    );
    cmds.push(
        Command::new("settings.theme.dark", "Theme: Dark", |w: &mut World| {
            w.resource_mut::<UiPrefs>().theme = crate::theme::ThemeName::Dark;
        })
        .kind(Kind::Setting)
        .icon(Icon::Sliders)
        .keywords("colors,light"),
    );
    cmds.push(
        Command::new(
            "settings.theme.reload",
            "Reload theme file",
            |w: &mut World| {
                let msg = super::build::reload_theme_file(w);
                let (title, detail, ok) = match msg {
                    Ok(m) => ("Theme reloaded".to_string(), m, true),
                    Err(e) => ("Theme file not applied".to_string(), e, false),
                };
                let toast = if ok {
                    crate::widgets::kit::ShowToast::success(title, detail)
                } else {
                    crate::widgets::kit::ShowToast::error(title, detail)
                };
                w.trigger(toast);
            },
        )
        .kind(Kind::Setting)
        .icon(Icon::Refresh)
        .keywords("theme.ron,colors,tokens"),
    );
    for map in crate::widgets::node_canvas::keymap::KeyMap::ALL {
        let id: &'static str = match map {
            crate::widgets::node_canvas::keymap::KeyMap::Prism => "settings.keymap.default",
            crate::widgets::node_canvas::keymap::KeyMap::Blender => "settings.keymap.blender",
            crate::widgets::node_canvas::keymap::KeyMap::Unity => "settings.keymap.unity",
        };
        cmds.push(
            Command::new(
                id,
                format!("Key map: {}", map.title()),
                move |w: &mut World| {
                    w.resource_mut::<UiPrefs>().key_map = map.id().into();
                },
            )
            .kind(Kind::Setting)
            .icon(Icon::Keyboard)
            .keywords("keys,blender,unity,shortcuts"),
        );
    }
    cmds.push(
        Command::new("settings.dnd", "Toggle do not disturb", |w: &mut World| {
            let mut p = w.resource_mut::<UiPrefs>();
            p.do_not_disturb = !p.do_not_disturb;
        })
        .kind(Kind::Setting)
        .icon(Icon::BellOff)
        .keywords("notifications,toasts,silence"),
    );
    cmds.push(
        Command::message(
            "notify.open",
            "Show notifications",
            InspectorUiCommand::Notifications(true),
        )
        .icon(Icon::Bell)
        .keywords("toasts,history,bell"),
    );
    cmds.push(
        Command::new("notify.clear", "Clear notifications", |w: &mut World| {
            super::popovers::clear_notifications(w);
        })
        .icon(Icon::BellOff)
        .keywords("toasts,history,dismiss"),
    );

    // ---- Nodes: the graph tools -------------------------------------------------------------
    let graph_open = |w: &World| w.resource::<GraphEditor>().current().is_some();
    cmds.push(
        Command::message("nodes.new", "New graph…", NodesUiCommand::NewDialog)
            .scope(Scope::Panel(Group::Nodes))
            .shortcut("Cmd+N")
            .icon(Icon::Plus)
            .pillar(Pillar::Graph)
            .keywords("create,shader"),
    );
    cmds.push(
        Command::message(
            "nodes.open_canvas",
            "Open the node canvas",
            NodesUiCommand::OpenCanvas,
        )
        .scope(Scope::Panel(Group::Nodes))
        .icon(Icon::Nodes)
        .pillar(Pillar::Graph)
        .keywords("editor,graph")
        .enabled_if(graph_open),
    );
    cmds.push(
        Command::message(
            "nodes.close_canvas",
            "Close the node canvas",
            NodesUiCommand::CloseCanvas,
        )
        .scope(Scope::Canvas)
        .shortcut("Esc")
        .icon(Icon::Close)
        .pillar(Pillar::Graph)
        .enabled_if(|w| w.resource::<NodesUi>().canvas_open),
    );
    cmds.push(
        Command::message(
            "nodes.maximize_canvas",
            "Maximize the node canvas",
            NodesUiCommand::ToggleMaximize,
        )
        .scope(Scope::Canvas)
        .icon(Icon::Maximize)
        .pillar(Pillar::Graph)
        .enabled_if(|w| w.resource::<NodesUi>().canvas_open),
    );
    cmds.push(
        Command::message("nodes.save", "Graph: Save", NodesPanelCommand::Save)
            .scope(Scope::Panel(Group::Nodes))
            .shortcut("Cmd+S")
            .icon(Icon::Save)
            .pillar(Pillar::Graph)
            .keywords("write,store")
            .enabled_if(graph_open),
    );
    cmds.push(
        Command::message(
            "nodes.save_as",
            "Graph: Save as…",
            NodesUiCommand::SaveAsDialog,
        )
        .scope(Scope::Panel(Group::Nodes))
        .icon(Icon::Save)
        .pillar(Pillar::Graph)
        .enabled_if(graph_open),
    );
    cmds.push(
        Command::message("nodes.undo", "Graph: Undo", NodesPanelCommand::Undo)
            .scope(Scope::Panel(Group::Nodes))
            .shortcut("Cmd+Z")
            .icon(Icon::Undo)
            .pillar(Pillar::Graph)
            .enabled_if(graph_open),
    );
    cmds.push(
        Command::message("nodes.redo", "Graph: Redo", NodesPanelCommand::Redo)
            .scope(Scope::Panel(Group::Nodes))
            .shortcut("Cmd+Shift+Z")
            .icon(Icon::Redo)
            .pillar(Pillar::Graph)
            .enabled_if(graph_open),
    );
    cmds.push(
        Command::new("nodes.pause", "Graph: Pause compile", |w: &mut World| {
            let paused = w.resource::<GraphEditor>().paused;
            w.write_message(NodesPanelCommand::SetPaused { paused: !paused });
        })
        .scope(Scope::Panel(Group::Nodes))
        .icon(Icon::Pause)
        .pillar(Pillar::Graph)
        .keywords("compile,flush,apply")
        .enabled_if(graph_open),
    );
    cmds.push(
        Command::message(
            "nodes.convert",
            "Graph: Convert to code",
            NodesPanelCommand::ConvertToCode { name: None },
        )
        .scope(Scope::Panel(Group::Nodes))
        .icon(Icon::Code)
        .pillar(Pillar::Graph)
        .keywords("wesl,export")
        .enabled_if(graph_open),
    );
    cmds.push(
        Command::message(
            "nodes.publish",
            "Graph: Publish as node",
            NodesPanelCommand::PublishAsNode { root: None },
        )
        .scope(Scope::Panel(Group::Nodes))
        .icon(Icon::Group)
        .pillar(Pillar::Graph)
        .keywords("subgraph,library")
        .enabled_if(graph_open),
    );
    cmds.push(
        Command::message("nodes.rescan", "Rescan graph files", RescanPgraph)
            .scope(Scope::Panel(Group::Nodes))
            .icon(Icon::Refresh)
            .pillar(Pillar::Graph)
            .keywords("pgraph,files,reload"),
    );
    cmds.push(
        Command::message(
            "nodes.code",
            "Graph: Toggle the code view",
            NodesUiCommand::ToggleCode,
        )
        .scope(Scope::Panel(Group::Nodes))
        .icon(Icon::Code)
        .pillar(Pillar::Graph)
        .enabled_if(graph_open),
    );

    // ---- Compute ----------------------------------------------------------------------------
    cmds.push(
        Command::message(
            "compute.step",
            "Step jobs one frame",
            InspectorCommand::StepFrame,
        )
        .scope(Scope::Panel(Group::Compute))
        .shortcut(".")
        .icon(Icon::Step)
        .pillar(Pillar::Compute)
        .keywords("paused,frame"),
    );

    // ---- Nodes: selection, VFX: the timeline, the inspector itself --------------------------
    cmds.push(
        Command::message(
            "nodes.select_all",
            "Graph: Select all",
            NodesPanelCommand::SelectAll,
        )
        .scope(Scope::Canvas)
        .shortcut("Cmd+A")
        .icon(Icon::Pointer)
        .pillar(Pillar::Graph)
        .enabled_if(graph_open),
    );
    cmds.push(
        Command::message(
            "nodes.clear_selection",
            "Graph: Clear the selection",
            NodesPanelCommand::ClearSelection,
        )
        .scope(Scope::Canvas)
        .icon(Icon::Close)
        .pillar(Pillar::Graph)
        .enabled_if(graph_open),
    );
    {
        use crate::panels::vfx::VfxPanelCommand as V;
        for (id, title, msg, icon, keys) in [
            (
                "vfx.play",
                "Effect: Play",
                V::Play(true),
                Icon::Play,
                "play,resume",
            ),
            (
                "vfx.pause",
                "Effect: Pause",
                V::Play(false),
                Icon::Pause,
                "stop,freeze",
            ),
            (
                "vfx.restart",
                "Effect: Restart",
                V::Restart,
                Icon::Rewind,
                "again,reset",
            ),
            (
                "vfx.step",
                "Effect: Step one frame",
                V::StepFrame,
                Icon::Step,
                "frame,advance",
            ),
            (
                "vfx.loop",
                "Effect: Loop the range",
                V::Loop(true),
                Icon::Refresh,
                "repeat,timeline",
            ),
            (
                "vfx.unloop",
                "Effect: Stop looping",
                V::Loop(false),
                Icon::Refresh,
                "repeat,timeline",
            ),
            (
                "vfx.gizmos",
                "Effect: Show gizmos",
                V::Gizmos(true),
                Icon::Eye,
                "colliders,forces",
            ),
            (
                "vfx.nogizmos",
                "Effect: Hide gizmos",
                V::Gizmos(false),
                Icon::EyeOff,
                "colliders,forces",
            ),
        ] {
            cmds.push(
                Command::message(id, title, msg)
                    .scope(Scope::Panel(Group::Vfx))
                    .icon(icon)
                    .pillar(Pillar::Vfx)
                    .keywords(keys),
            );
        }
    }
    cmds.push(
        Command::message(
            "shell.open",
            "Open inspector",
            InspectorUiCommand::Open(true),
        )
        .icon(Icon::PanelRight)
        .keywords("show"),
    );
    cmds.push(
        Command::message(
            "shell.close",
            "Close inspector",
            InspectorUiCommand::Open(false),
        )
        .icon(Icon::PanelRight)
        .keywords("hide"),
    );

    // ---- Problems ---------------------------------------------------------------------------
    cmds.push(
        Command::message(
            "problems.restore",
            "Restore materials in quarantine",
            InspectorCommand::RestoreMaterials(None),
        )
        .icon(Icon::Refresh)
        .pillar(Pillar::Tools)
        .keywords("quarantine,errors,fix")
        .enabled_if(|w| {
            w.resource::<InspectorModel>()
                .errors
                .iter()
                .any(|e| e.quarantined)
        }),
    );
    cmds.push(
        Command::message(
            "problems.open",
            "Show problems",
            InspectorUiCommand::ShowGroup(Group::Problems),
        )
        .kind(Kind::Navigate)
        .icon(Icon::Warning)
        .pillar(Pillar::Tools)
        .keywords("errors,warnings"),
    );

    cmds.extend(details_commands());
    cmds.extend(compute_page_commands());
    cmds.extend(crate::panels::textures::commands());
    {
        let mut reg = app
            .world_mut()
            .get_resource_or_insert_with(CommandRegistry::default);
        for c in cmds {
            reg.add(c);
        }
        reg.add_provider(selection_commands);
        reg.add_provider(navigate_commands);
        reg.add_provider(field_commands);
        reg.add_provider(history_commands);
    }
}

/// The commands of the two panels on the Details control set (prism-az1.51): the filter chips, the
/// categories, the preview's mesh and light, the sweep marker. They write what the controls
/// write, so the same path is tested.
fn details_commands() -> Vec<Command> {
    use crate::panels::DetailsCommand as D;
    use crate::widgets::kit::Filter;
    use prism_inspector_core::{PreviewLight, PreviewScene};
    let on = |p: Panel| move |w: &World| w.resource::<InspectorUi>().panel == p;
    let mut out = Vec::new();
    for (panel, prefix, group, pillar, noun) in [
        (
            Panel::Materials,
            "materials",
            Group::Materials,
            Pillar::Materials,
            "Materials",
        ),
        (
            Panel::Particles,
            "particles",
            Group::Vfx,
            Pillar::Vfx,
            "Particles",
        ),
    ] {
        for (id, title, f, kw) in [
            ("all", "Show all fields", Filter::All, "clear,filter"),
            (
                "modified",
                "Show modified fields",
                Filter::Modified,
                "changed,edited,filter",
            ),
            (
                "favorites",
                "Show favorite fields",
                Filter::Favorites,
                "starred,filter",
            ),
            (
                "overrides",
                "Show overridden fields",
                Filter::Overrides,
                "inherited,filter",
            ),
        ] {
            out.push(
                Command::message(
                    format!("{prefix}.filter.{id}"),
                    format!("{noun}: {title}"),
                    InspectorUiCommand::Details(D::Filter(f)),
                )
                .scope(Scope::Panel(group))
                .icon(Icon::Filter)
                .pillar(pillar)
                .keywords(kw)
                .enabled_if(on(panel))
                .contextual_if(|_| false),
            );
        }
        out.push(
            Command::message(
                format!("{prefix}.expand_all"),
                format!("{noun}: Expand all categories"),
                InspectorUiCommand::Details(D::ExpandAll),
            )
            .scope(Scope::Panel(group))
            .icon(Icon::ChevronsUpDown)
            .pillar(pillar)
            .keywords("open,unfold")
            .enabled_if(on(panel))
            .contextual_if(|_| false),
        );
        out.push(
            Command::message(
                format!("{prefix}.collapse_all"),
                format!("{noun}: Collapse all categories"),
                InspectorUiCommand::Details(D::CollapseAll),
            )
            .scope(Scope::Panel(group))
            .icon(Icon::ChevronsUpDown)
            .pillar(pillar)
            .keywords("close,fold")
            .enabled_if(on(panel))
            .contextual_if(|_| false),
        );
    }
    for s in PreviewScene::ALL {
        out.push(
            Command::message(
                format!("materials.preview.mesh.{}", s.label().to_ascii_lowercase()),
                format!("Preview: Draw on a {}", s.label().to_ascii_lowercase()),
                InspectorCommand::PreviewScene(s),
            )
            .scope(Scope::Panel(Group::Materials))
            .icon(Icon::Sphere)
            .pillar(Pillar::Materials)
            .keywords("mesh,shape,preview")
            .enabled_if(on(Panel::Materials))
            .contextual_if(|_| false),
        );
    }
    for l in PreviewLight::ALL {
        out.push(
            Command::message(
                format!("materials.preview.light.{}", l.label().to_ascii_lowercase()),
                format!("Preview: {} light", l.label()),
                InspectorCommand::PreviewLight(l),
            )
            .scope(Scope::Panel(Group::Materials))
            .icon(Icon::Bolt)
            .pillar(Pillar::Materials)
            .keywords("light,preview")
            .enabled_if(on(Panel::Materials))
            .contextual_if(|_| false),
        );
    }
    out.push(
        Command::new(
            "materials.reset_modified",
            "Materials: Reset every modified field",
            |w: &mut World| {
                let Some(m) = w
                    .resource::<InspectorUi>()
                    .material
                    .and_then(|id| {
                        w.resource::<InspectorModel>()
                            .materials
                            .iter()
                            .find(|m| m.id == id)
                    })
                    .cloned()
                else {
                    return;
                };
                for p in m.params.iter().chain(&m.textures).chain(&m.variants) {
                    if p.is_modified() {
                        w.write_message(InspectorCommand::ResetParam {
                            material: m.id,
                            name: p.name.clone(),
                        });
                    }
                }
            },
        )
        .scope(Scope::Selection)
        .icon(Icon::Reset)
        .pillar(Pillar::Materials)
        .keywords("default,undo")
        .enabled_if(|w| {
            let ui = w.resource::<InspectorUi>();
            ui.panel == Panel::Materials
                && ui.material.is_some_and(|id| {
                    w.resource::<InspectorModel>().materials.iter().any(|m| {
                        m.id == id && m.params.iter().chain(&m.variants).any(|p| p.is_modified())
                    })
                })
        }),
    );
    out.push(
        Command::new(
            "materials.save_as",
            "Materials: Save as…",
            |w: &mut World| {
                let mut q = w.query::<(Entity, &crate::panels::materials::SaveAsButton)>();
                let b = q.iter(w).next().map(|(e, _)| e);
                let mut q2 = w.query::<(Entity, &crate::panels::materials::SaveButton)>();
                let alt = q2
                    .iter(w)
                    .find(|(_, b)| b.save_as.is_some())
                    .map(|(e, _)| e);
                if let Some(entity) = b.or(alt) {
                    w.trigger(bevy::ui_widgets::Activate { entity });
                }
            },
        )
        .scope(Scope::Selection)
        .icon(Icon::Save)
        .pillar(Pillar::Materials)
        .keywords("write,copy,new file")
        .enabled_if(|w| {
            let ui = w.resource::<InspectorUi>();
            ui.panel == Panel::Materials
                && ui.material.is_some_and(|id| {
                    w.resource::<InspectorModel>()
                        .materials
                        .iter()
                        .any(|m| m.id == id && m.type_name != "StandardMaterial")
                })
        }),
    );
    // Particles: Save, Save as…, the sweep marker.
    for (id, title, as_new) in [
        ("particles.save", "Particles: Save", false),
        ("particles.save_as", "Particles: Save as…", true),
    ] {
        out.push(
            Command::new(id, title, move |w: &mut World| {
                let mut q = w.query::<(Entity, &crate::panels::particles::ParticleSaveButton)>();
                let b = q
                    .iter(w)
                    .find(|(_, b)| b.save_as == as_new || (as_new && b.save_as))
                    .map(|(e, _)| e);
                if let Some(entity) = b {
                    w.trigger(bevy::ui_widgets::Activate { entity });
                }
            })
            .scope(Scope::Selection)
            .icon(Icon::Save)
            .pillar(Pillar::Vfx)
            .keywords("write,vfx.ron")
            .enabled_if(move |w| {
                w.resource::<InspectorUi>().panel == Panel::Particles
                    && w.get_resource::<crate::panels::particles::ParticleSnapshot>()
                        .is_some_and(|s| !s.rows.is_empty() && (s.from_file != as_new))
            }),
        );
    }
    out.push(
        Command::new(
            "particles.sweep",
            "Particles: Toggle the sweep marker",
            |w: &mut World| {
                let mut s = w.resource_mut::<crate::panels::particles::ParticleSweep>();
                s.on = !s.on;
            },
        )
        .scope(Scope::Panel(Group::Vfx))
        .icon(Icon::Play)
        .pillar(Pillar::Vfx)
        .keywords("marker,preview,curve,gradient")
        .enabled_if(on(Panel::Particles))
        .contextual_if(|_| false),
    );
    out
}

/// "Go to field" for the fields of the selected material or particle module: types the name into
/// the panel's search field.
fn field_commands(w: &World) -> Vec<Command> {
    const CAP: usize = 80;
    let ui = w.resource::<InspectorUi>();
    let mut names: Vec<(String, Panel, Pillar, Group)> = Vec::new();
    match ui.panel {
        Panel::Materials => {
            if let Some(m) = ui.material.and_then(|id| {
                w.resource::<InspectorModel>()
                    .materials
                    .iter()
                    .find(|m| m.id == id)
            }) {
                names.extend(
                    m.params
                        .iter()
                        .chain(&m.textures)
                        .chain(&m.variants)
                        .take(CAP)
                        .map(|p| {
                            (
                                p.name.clone(),
                                Panel::Materials,
                                Pillar::Materials,
                                Group::Materials,
                            )
                        }),
                );
            }
        }
        Panel::Particles => {
            if let Some(s) = w.get_resource::<crate::panels::particles::ParticleSnapshot>() {
                names.extend(s.fields.iter().take(CAP).map(|(f, _)| {
                    (
                        f.name.to_string(),
                        Panel::Particles,
                        Pillar::Vfx,
                        Group::Vfx,
                    )
                }));
            }
        }
        _ => {}
    }
    names
        .into_iter()
        .map(|(name, panel, pillar, group)| {
            let q = name.clone();
            Command::new(
                format!("go.field.{name}"),
                format!("Go to field: {name}"),
                move |w: &mut World| {
                    w.write_message(InspectorUiCommand::Show(panel));
                    w.write_message(InspectorUiCommand::Details(
                        crate::panels::DetailsCommand::Search(q.clone()),
                    ));
                },
            )
            .kind(Kind::Navigate)
            .scope(Scope::Panel(group))
            .icon(Icon::Search)
            .pillar(pillar)
        })
        .collect()
}

/// The commands that are about what is selected now.
fn selection_commands(w: &World) -> Vec<Command> {
    let mut out = Vec::new();
    let ui = w.resource::<InspectorUi>();
    let model = w.resource::<InspectorModel>();
    if ui.panel == Panel::Materials
        && let Some(m) = ui
            .material
            .and_then(|id| model.materials.iter().find(|m| m.id == id))
    {
        let id = m.id;
        let file = m.path.as_ref().map(ToString::to_string);
        let mut save = Command::message(
            "materials.save",
            format!("Material: Save {}", m.name),
            InspectorCommand::Save { material: id },
        )
        .scope(Scope::Selection)
        .shortcut("Cmd+S")
        .icon(Icon::Save)
        .pillar(Pillar::Materials)
        .keywords("write,store")
        .contextual_if(|w| selection_exists(w, Panel::Materials));
        if let Some(f) = file {
            save = save.hint(format!("writes {f}"));
        }
        out.push(save);
    }
    if ui.panel == Panel::Compute
        && let Some(j) = ui
            .job
            .and_then(|e| model.jobs.iter().find(|j| j.entity == e))
    {
        let e = j.entity;
        let (id, title, msg, icon) = if j.paused {
            (
                "compute.resume",
                format!("Job: Resume {}", j.name),
                InspectorCommand::ResumeJob(e),
                Icon::Play,
            )
        } else {
            (
                "compute.pause",
                format!("Job: Pause {}", j.name),
                InspectorCommand::PauseJob(e),
                Icon::Pause,
            )
        };
        out.push(
            Command::message(id, title, msg)
                .scope(Scope::Selection)
                .shortcut("P")
                .icon(icon)
                .pillar(Pillar::Compute)
                .contextual_if(|w| selection_exists(w, Panel::Compute)),
        );
    }
    out
}

/// One "go to" entry per material, job, buffer, texture, graph, effect, module and error (the
/// most recent ones for errors), as many as exist up to a cap.
fn navigate_commands(w: &World) -> Vec<Command> {
    const CAP: usize = 400;
    let mut out = Vec::new();
    let model = w.resource::<InspectorModel>();
    for m in model.materials.iter().take(CAP) {
        let id = m.id;
        let name = m.name.clone();
        out.push(
            Command::new(
                format!("go.material.{name}"),
                format!("Go to material: {name}"),
                move |w: &mut World| {
                    w.write_message(InspectorUiCommand::SelectMaterial(id));
                    w.write_message(InspectorUiCommand::Show(Panel::Materials));
                },
            )
            .kind(Kind::Navigate)
            .icon(Icon::Materials)
            .pillar(Pillar::Materials)
            .hint(
                m.path
                    .as_ref()
                    .map_or("code".to_string(), ToString::to_string),
            ),
        );
    }
    for j in model.jobs.iter().take(CAP) {
        let e = j.entity;
        out.push(
            Command::new(
                format!("go.job.{}", j.name),
                format!("Go to job: {}", j.name),
                move |w: &mut World| {
                    w.write_message(InspectorUiCommand::SelectJob(e));
                    w.write_message(InspectorUiCommand::Show(Panel::Compute));
                },
            )
            .kind(Kind::Navigate)
            .icon(Icon::Compute)
            .pillar(Pillar::Compute),
        );
    }
    for b in model.buffers.iter().take(CAP) {
        let id = b.id;
        out.push(
            Command::new(
                format!("go.buffer.{}", b.name),
                format!("Go to buffer: {}", b.name),
                move |w: &mut World| {
                    w.write_message(InspectorUiCommand::SelectBuffer(id));
                    w.write_message(InspectorUiCommand::Show(Panel::Buffers));
                },
            )
            .kind(Kind::Navigate)
            .icon(Icon::Buffers)
            .pillar(Pillar::Compute),
        );
    }
    for t in model.textures.iter().take(CAP) {
        let id = t.id;
        out.push(
            Command::new(
                format!("go.texture.{}", t.name),
                format!("Go to texture: {}", t.name),
                move |w: &mut World| {
                    w.write_message(InspectorUiCommand::SelectTexture(id));
                    w.write_message(InspectorUiCommand::Show(Panel::Textures));
                },
            )
            .kind(Kind::Navigate)
            .icon(Icon::Textures)
            .pillar(Pillar::Tools),
        );
    }
    for (i, e) in model.errors.iter().take(40).enumerate() {
        out.push(
            Command::new(
                format!("go.error.{i}"),
                format!("Go to problem: {}", e.owner),
                move |w: &mut World| {
                    w.write_message(InspectorUiCommand::SelectError(i));
                    w.write_message(InspectorUiCommand::Show(Panel::Errors));
                },
            )
            .kind(Kind::Navigate)
            .icon(Icon::Warning)
            .pillar(Pillar::Tools)
            .hint(e.message.chars().take(60).collect::<String>()),
        );
    }
    // Graphs.
    if let Some(nodes) = w.get_resource::<NodesUi>() {
        for (row, path) in nodes.rows.iter().enumerate().take(CAP) {
            let path = path.clone();
            let name = prism_nodes::default_name(&path);
            out.push(
                Command::new(
                    format!("go.graph.{path}"),
                    format!("Go to graph: {name}"),
                    move |w: &mut World| {
                        w.write_message(InspectorUiCommand::Show(Panel::Nodes));
                        crate::panels::nodes::select_row(w, row as u64);
                    },
                )
                .kind(Kind::Navigate)
                .icon(Icon::Nodes)
                .pillar(Pillar::Graph)
                .hint(path.clone()),
            );
        }
    }
    // The nodes of the open graph.
    if let Some(s) = w.resource::<GraphEditor>().current() {
        for n in s.graph.nodes.iter().take(CAP) {
            let id = n.id.clone();
            let name = n.label.clone().unwrap_or_else(|| n.id.clone());
            out.push(
                Command::new(
                    format!("go.node.{id}"),
                    format!("Go to node: {name}"),
                    move |w: &mut World| {
                        w.write_message(InspectorUiCommand::Show(Panel::Nodes));
                        w.write_message(NodesUiCommand::Frame { node: id.clone() });
                        w.write_message(NodesPanelCommand::Select {
                            nodes: vec![id.clone()],
                            extend: false,
                        });
                    },
                )
                .kind(Kind::Navigate)
                .scope(Scope::Canvas)
                .icon(Icon::Nodes)
                .pillar(Pillar::Graph)
                .hint(n.id.clone()),
            );
        }
    }
    // Effects.
    if let Some(vfx) = w.get_resource::<crate::panels::vfx::VfxSnapshot>() {
        for r in vfx.rows.iter().take(CAP) {
            let name = if r.player {
                vfx.model.player(r.entity).map(|p| p.name.clone())
            } else {
                vfx.model
                    .emitters
                    .iter()
                    .find(|e| e.entity == r.entity)
                    .map(|e| e.name.clone())
            };
            let Some(name) = name else { continue };
            let e = r.entity;
            out.push(
                Command::new(
                    format!("go.effect.{name}.{e:?}"),
                    format!("Go to effect: {name}"),
                    move |w: &mut World| {
                        w.write_message(InspectorUiCommand::SelectVfx(e));
                        w.write_message(InspectorUiCommand::Show(Panel::Vfx));
                    },
                )
                .kind(Kind::Navigate)
                .icon(Icon::Vfx)
                .pillar(Pillar::Vfx),
            );
        }
    }
    // Particle modules.
    if let Some(p) = w.get_resource::<crate::panels::particles::ParticleSnapshot>() {
        for r in p.rows.iter().take(CAP) {
            let id = r.id;
            out.push(
                Command::new(
                    format!("go.module.{}", r.label),
                    format!("Go to module: {}", r.label),
                    move |w: &mut World| {
                        w.write_message(InspectorUiCommand::SelectParticle(id));
                        w.write_message(InspectorUiCommand::Show(Panel::Particles));
                    },
                )
                .kind(Kind::Navigate)
                .icon(Icon::Vfx)
                .pillar(Pillar::Vfx),
            );
        }
    }
    out
}

/// Undo and redo for the page that is open, named by the step they take, and the History tab
/// (session U5): listed only while there is a step to take.
fn history_commands(world: &World) -> Vec<Command> {
    let scope = super::history::scope_now(world);
    let v = prism_inspector_core::history_view(world, &scope);
    let mut out = Vec::new();
    if let Some(l) = v.undo_label() {
        out.push(
            Command::message("edit.undo", format!("Undo {l}"), InspectorUiCommand::Undo)
                .shortcut("Cmd+Z")
                .icon(Icon::Undo)
                .keywords("revert,back,step")
                .contextual_if(|_| true),
        );
    }
    if let Some(l) = v.redo_label() {
        out.push(
            Command::message("edit.redo", format!("Redo {l}"), InspectorUiCommand::Redo)
                .shortcut("Cmd+Shift+Z")
                .icon(Icon::Redo)
                .keywords("again,forward,step")
                .contextual_if(|_| true),
        );
    }
    out.push(
        Command::message(
            "history.show",
            "Show history",
            InspectorUiCommand::Drawer(Some(DrawerTab::History)),
        )
        .shortcut("Cmd+Alt+Z")
        .icon(Icon::History)
        .keywords("undo,steps,log,jump"),
    );
    out
}

/// The commands of Compute, Buffers, Dependencies and Problems (prism-az1.51, session U9). They
/// write what the page's controls write, so the same path is tested.
fn compute_page_commands() -> Vec<Command> {
    use crate::panels::buffers::{BuffersPanel, Export, export};
    use crate::panels::errors::ProblemsPanel;
    use crate::panels::nodes::drawer::fix_command;
    let on = |p: Panel| move |w: &World| w.resource::<InspectorUi>().panel == p;
    let compute = Group::Compute;
    let mut out = vec![
        Command::new("compute.pause_all", "Pause all jobs", |w: &mut World| {
            let jobs: Vec<Entity> = w
                .resource::<InspectorModel>()
                .jobs
                .iter()
                .filter(|j| !j.paused)
                .map(|j| j.entity)
                .collect();
            for e in jobs {
                w.write_message(InspectorCommand::PauseJob(e));
            }
        })
        .scope(Scope::Panel(compute))
        .icon(Icon::Pause)
        .pillar(Pillar::Compute)
        .keywords("jobs,freeze,stop"),
        Command::new("compute.resume_all", "Resume all jobs", |w: &mut World| {
            let jobs: Vec<Entity> = w
                .resource::<InspectorModel>()
                .jobs
                .iter()
                .filter(|j| j.paused)
                .map(|j| j.entity)
                .collect();
            for e in jobs {
                w.write_message(InspectorCommand::ResumeJob(e));
            }
        })
        .scope(Scope::Panel(compute))
        .icon(Icon::Play)
        .pillar(Pillar::Compute)
        .keywords("jobs,continue,unpause"),
        Command::new(
            "compute.slowest",
            "Select the slowest job",
            |w: &mut World| {
                let slowest = w
                    .resource::<InspectorModel>()
                    .jobs
                    .iter()
                    .filter(|j| j.gpu_ms.is_some())
                    .max_by(|a, b| {
                        a.gpu_ms
                            .partial_cmp(&b.gpu_ms)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .map(|j| j.entity);
                if let Some(e) = slowest {
                    w.write_message(InspectorUiCommand::SelectJob(e));
                    w.write_message(InspectorUiCommand::Show(Panel::Compute));
                }
            },
        )
        .scope(Scope::Panel(compute))
        .kind(Kind::Navigate)
        .icon(Icon::Gauge)
        .pillar(Pillar::Compute)
        .keywords("longest,timing,dominates"),
        Command::new("buffers.pin", "Buffer: Pin or unpin", |w: &mut World| {
            let name = {
                let ui = w.resource::<InspectorUi>();
                w.resource::<InspectorModel>()
                    .buffers
                    .iter()
                    .find(|b| Some(b.id) == ui.buffer)
                    .map(|b| b.name.clone())
            };
            if let Some(n) = name {
                let mut p = w.resource_mut::<BuffersPanel>();
                if !p.pinned.remove(&n) {
                    p.pinned.insert(n);
                }
            }
        })
        .scope(Scope::Panel(compute))
        .icon(Icon::Pin)
        .pillar(Pillar::Compute)
        .enabled_if(on(Panel::Buffers))
        .keywords("keep,top"),
        Command::new(
            "dependencies.fit",
            "Dependencies: Fit the graph",
            |w: &mut World| {
                let mut q = w.query::<&mut crate::widgets::NodeCanvas>();
                for mut c in q.iter_mut(w) {
                    if c.read_only {
                        c.request_frame_all();
                    }
                }
            },
        )
        .scope(Scope::Panel(compute))
        .shortcut("F")
        .icon(Icon::Frame)
        .pillar(Pillar::Compute)
        .enabled_if(on(Panel::Graph)),
        Command::new(
            "problems.group",
            "Problems: Group by source",
            |w: &mut World| {
                let mut p = w.resource_mut::<ProblemsPanel>();
                p.grouped = !p.grouped;
            },
        )
        .scope(Scope::Panel(Group::Problems))
        .icon(Icon::Layers)
        .pillar(Pillar::Tools)
        .enabled_if(on(Panel::Errors)),
        Command::message(
            "problems.clear",
            "Problems: Clear the collected errors",
            InspectorCommand::ClearErrors,
        )
        .scope(Scope::Panel(Group::Problems))
        .icon(Icon::Trash)
        .pillar(Pillar::Tools)
        .enabled_if(on(Panel::Errors)),
        Command::new(
            "problems.fix",
            "Problems: Apply the fix of the selected problem",
            |w: &mut World| {
                let fix = {
                    let p = w.resource::<ProblemsPanel>();
                    p.selected
                        .and_then(|k| p.rows.iter().find(|r| r.key == k))
                        .and_then(|r| r.fix.clone())
                };
                if let Some(f) = fix {
                    w.write_message(fix_command(&f));
                }
            },
        )
        .scope(Scope::Panel(Group::Problems))
        .icon(Icon::Bolt)
        .pillar(Pillar::Tools)
        .keywords("repair,swizzle,quarantine")
        .enabled_if(|w| {
            let p = w.resource::<ProblemsPanel>();
            w.resource::<InspectorUi>().panel == Panel::Errors
                && p.selected
                    .and_then(|k| p.rows.iter().find(|r| r.key == k))
                    .is_some_and(|r| r.fix.is_some())
        }),
    ];
    for (id, title, kind) in [
        (
            "buffers.copy_row",
            "Buffer: Copy the selected row",
            Export::Row,
        ),
        (
            "buffers.copy_csv",
            "Buffer: Copy the rows in view as CSV",
            Export::CopyCsv,
        ),
        (
            "buffers.export_csv",
            "Buffer: Export the rows in view as CSV",
            Export::Csv,
        ),
        (
            "buffers.export_json",
            "Buffer: Export the rows in view as JSON",
            Export::Json,
        ),
    ] {
        out.push(
            Command::new(id, title, move |w: &mut World| export(w, kind))
                .scope(Scope::Panel(compute))
                .icon(if matches!(kind, Export::Csv | Export::Json) {
                    Icon::Save
                } else {
                    Icon::Copy
                })
                .pillar(Pillar::Compute)
                .keywords("table,data")
                .enabled_if(on(Panel::Buffers)),
        );
    }
    out
}
