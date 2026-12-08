//! The page registry (session U8s, prism-az1.100): which pages and groups the shell has.
//!
//! The shell does not know its pages: it asks the [`PageRegistry`]. Prism's own six groups and
//! nine pages are registered through the same calls a host application uses
//! ([`PageRegistry::default`] makes them first, so they keep the first six tabs and
//! `Ctrl+1` to `Ctrl+6`), and a host adds its own **without touching Prism**:
//!
//! ```
//! use bevy::prelude::*;
//! use prism_inspector::fonts::Icon;
//! use prism_inspector::shell::{Group, GroupSpec, Page, RegisterPage};
//!
//! let mut app = App::new();
//! app.register_group(GroupSpec::new("studio", "Studio", Icon::Tree))
//!     .register_page(
//!         Page::new("studio.hierarchy", "Hierarchy", Group::new("studio"))
//!             .icon(Icon::Tree)
//!             .shortcut("Ctrl+Shift+H")
//!             .body(|world, body| {
//!                 world.spawn((Text::new("the scene tree goes here"), ChildOf(body)));
//!             }),
//!     );
//! ```
//!
//! - A **group** is a tab of the strip (an icon, a title, a pillar for its accent and a badge). It
//!   gets `Ctrl+N` by its position when that is 9 or less. A host adds a group
//!   ([`RegisterPage::register_group`]) or puts a page into an existing one: a group with more
//!   than one page shows a sub-tab strip, and the sub-tab each group was left on is remembered.
//! - A **page** is what the zone shows: an id, a title, an icon, its group, an optional shortcut
//!   and a body. Every page has a palette command (`Open panel: ...`, or `Group: Page` in a group
//!   with siblings), so the palette finds it.
//! - A host page's **body** is built by the host when the page is shown: the shell makes the
//!   container, shows a skeleton while it waits, calls the host's function with the container
//!   entity (once the page is ready, so a page that is never opened never builds), and despawns
//!   the container when the page is left or the inspector closes: closed is still free.
//! - A host reports a group's **badge** and the selection shown in the breadcrumb through
//!   [`PageStatus`].
//!
//! The order of registration does not matter for Prism's pages (they are first) and groups appear
//! in the order they were registered. Registering again with the same id replaces the earlier
//! entry. Registering while the inspector is open rebuilds the tab strip.
//!
//! Saved layouts (`.prism/ui.ron`) are keyed by ids: the group id maps to the id of the page it was
//! left on, and `last_panel` is the page's id. Prism's ids are its old titles, so a file written
//! by an earlier version loads as it is; a name that no registered page answers to (a host page
//! the host no longer registers) is ignored and kept in the file.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;

use super::commands::{Command, CommandRegistry, Kind};
use super::strip::Badge;
use crate::fonts::Icon;
use crate::panels::{self, InspectorUiCommand, Panel};
use crate::theme::Pillar;
use crate::widgets::kit::ItemChip;

/// A group of pages: a tab of the strip. Its id is a string, unique among the registered groups
/// (Prism's are its old titles: `Materials`, `Compute`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Group(&'static str);

#[allow(non_upper_case_globals)]
impl Group {
    /// Materials.
    pub const Materials: Group = Group("Materials");
    /// Textures.
    pub const Textures: Group = Group("Textures");
    /// Compute: jobs, buffers and the dependency graph.
    pub const Compute: Group = Group("Compute");
    /// Nodes: the shader graphs.
    pub const Nodes: Group = Group("Nodes");
    /// VFX: effects and particle modules.
    pub const Vfx: Group = Group("VFX");
    /// Problems: the errors.
    pub const Problems: Group = Group("Problems");
}

impl Group {
    /// Prism's own six groups, in tab order (`Ctrl+1` to `Ctrl+6`).
    pub const ALL: [Group; 6] = [
        Group::Materials,
        Group::Textures,
        Group::Compute,
        Group::Nodes,
        Group::Vfx,
        Group::Problems,
    ];

    /// A group's identity (what [`Page::new`] and [`GroupSpec::new`] take).
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    /// The id: the key the group is saved under in the prefs.
    pub const fn id(self) -> &'static str {
        self.0
    }
}

/// A group to register ([`RegisterPage::register_group`]).
#[derive(Clone, Debug)]
pub struct GroupSpec {
    pub(crate) id: Group,
    pub(crate) title: String,
    pub(crate) icon: Icon,
    pub(crate) pillar: Pillar,
}

impl GroupSpec {
    /// A group with a tab titled `title` and `icon`, on the accent of [`Pillar::Tools`].
    pub fn new(id: &'static str, title: impl Into<String>, icon: Icon) -> Self {
        Self {
            id: Group(id),
            title: title.into(),
            icon,
            pillar: Pillar::Tools,
        }
    }

    /// The pillar whose accent the tab, the stripe and the breadcrumb take.
    pub fn pillar(mut self, pillar: Pillar) -> Self {
        self.pillar = pillar;
        self
    }
}

/// What builds the body of a host's page: called with the world and the page's container.
pub type BuildFn = Arc<dyn Fn(&mut World, Entity) + Send + Sync>;

/// A key chord (`Ctrl+Shift+H`): modifiers and one key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// `Ctrl`.
    pub ctrl: bool,
    /// `Cmd` (the Super key).
    pub cmd: bool,
    /// `Shift`.
    pub shift: bool,
    /// `Alt` (`Opt`).
    pub alt: bool,
    /// The key.
    pub key: KeyCode,
}

impl Chord {
    /// Reads `Ctrl+Shift+H`, `Cmd+1`, `Alt+F2`: modifiers (`Ctrl`, `Cmd`, `Shift`, `Alt`), then a
    /// letter, a digit, `F1` to `F12`, or `Tab`, `Space`, `Enter`, `Escape`, `Comma`, `Period`,
    /// `Slash`, `Backquote`. `None` for anything else.
    pub fn parse(s: &str) -> Option<Chord> {
        let mut chord = Chord {
            ctrl: false,
            cmd: false,
            shift: false,
            alt: false,
            key: KeyCode::Escape,
        };
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part {
                "Ctrl" => chord.ctrl = true,
                "Cmd" => chord.cmd = true,
                "Shift" => chord.shift = true,
                "Alt" | "Opt" => chord.alt = true,
                other if key.is_none() => key = Some(parse_key(other)?),
                _ => return None,
            }
        }
        chord.key = key?;
        Some(chord)
    }

    /// Whether the chord was just pressed: its key went down and exactly its modifiers are held.
    pub fn just_pressed(&self, keys: &ButtonInput<KeyCode>) -> bool {
        let held = |l: KeyCode, r: KeyCode| keys.any_pressed([l, r]);
        keys.just_pressed(self.key)
            && held(KeyCode::ControlLeft, KeyCode::ControlRight) == self.ctrl
            && held(KeyCode::SuperLeft, KeyCode::SuperRight) == self.cmd
            && held(KeyCode::ShiftLeft, KeyCode::ShiftRight) == self.shift
            && held(KeyCode::AltLeft, KeyCode::AltRight) == self.alt
    }
}

fn parse_key(s: &str) -> Option<KeyCode> {
    const LETTERS: [KeyCode; 26] = [
        KeyCode::KeyA,
        KeyCode::KeyB,
        KeyCode::KeyC,
        KeyCode::KeyD,
        KeyCode::KeyE,
        KeyCode::KeyF,
        KeyCode::KeyG,
        KeyCode::KeyH,
        KeyCode::KeyI,
        KeyCode::KeyJ,
        KeyCode::KeyK,
        KeyCode::KeyL,
        KeyCode::KeyM,
        KeyCode::KeyN,
        KeyCode::KeyO,
        KeyCode::KeyP,
        KeyCode::KeyQ,
        KeyCode::KeyR,
        KeyCode::KeyS,
        KeyCode::KeyT,
        KeyCode::KeyU,
        KeyCode::KeyV,
        KeyCode::KeyW,
        KeyCode::KeyX,
        KeyCode::KeyY,
        KeyCode::KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        KeyCode::Digit0,
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    const FKEYS: [KeyCode; 12] = [
        KeyCode::F1,
        KeyCode::F2,
        KeyCode::F3,
        KeyCode::F4,
        KeyCode::F5,
        KeyCode::F6,
        KeyCode::F7,
        KeyCode::F8,
        KeyCode::F9,
        KeyCode::F10,
        KeyCode::F11,
        KeyCode::F12,
    ];
    let mut chars = s.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphabetic() {
            return Some(LETTERS[(c.to_ascii_uppercase() as u8 - b'A') as usize]);
        }
        if let Some(d) = c.to_digit(10) {
            return Some(DIGITS[d as usize]);
        }
    }
    if let Some(n) = s.strip_prefix('F').and_then(|n| n.parse::<usize>().ok())
        && (1..=12).contains(&n)
    {
        return Some(FKEYS[n - 1]);
    }
    Some(match s {
        "Tab" => KeyCode::Tab,
        "Space" => KeyCode::Space,
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Comma" => KeyCode::Comma,
        "Period" => KeyCode::Period,
        "Slash" => KeyCode::Slash,
        "Backquote" => KeyCode::Backquote,
        _ => return None,
    })
}

/// How a list of a built-in page is made: a virtual table, or the filterable item list.
#[derive(Clone)]
pub(crate) struct ListSpec {
    pub columns: &'static [&'static str],
    pub widths: &'static [f32],
    /// Visible rows of the table.
    pub rows: usize,
    /// The filterable list of the Details pages, instead of the table.
    pub items: Option<ItemsSpec>,
    /// A row of the list was activated: selects the item.
    pub select: fn(&mut World, u64),
}

/// The filterable item list of Materials, Modules and Nodes.
#[derive(Clone)]
pub(crate) struct ItemsSpec {
    pub id: &'static str,
    pub pillar: Pillar,
    pub chips: fn() -> Vec<ItemChip>,
    pub visible: usize,
    pub noun: &'static str,
}

/// What the zone holds for a page.
#[derive(Clone)]
pub(crate) enum PageBody {
    /// A list and a details pane, filled by the panel's own system (Prism's pages).
    ListDetails(ListSpec),
    /// A plain container the host fills.
    Custom(BuildFn),
}

/// The empty state of a page: icon, what is missing, the next step.
#[derive(Clone, Debug)]
pub(crate) struct EmptyText {
    pub icon: Icon,
    pub title: String,
    pub sentence: String,
}

/// A page to register ([`RegisterPage::register_page`]).
#[derive(Clone)]
pub struct Page {
    pub(crate) id: Panel,
    pub(crate) title: String,
    pub(crate) sub_title: Option<String>,
    pub(crate) group: Group,
    pub(crate) icon: Option<Icon>,
    pub(crate) shortcut: Option<(String, Chord)>,
    pub(crate) keywords: String,
    pub(crate) body: PageBody,
    pub(crate) empty: Option<EmptyText>,
    /// Runs once the page is ready (Prism's pages that attach a canvas).
    pub(crate) on_ready: Option<fn(&mut World)>,
    /// The host history `Cmd+Z` and the History tab use while the page is open.
    pub(crate) history: Option<&'static str>,
}

impl Page {
    /// A page `id` (unique; `studio.hierarchy`), titled `title`, in `group`. Its body is an empty
    /// container until [`Page::body`] says what goes in it.
    pub fn new(id: &'static str, title: impl Into<String>, group: Group) -> Self {
        Self {
            id: Panel::new(id),
            title: title.into(),
            sub_title: None,
            group,
            icon: None,
            shortcut: None,
            keywords: String::new(),
            body: PageBody::Custom(Arc::new(|_, _| {})),
            empty: None,
            on_ready: None,
            history: None,
        }
    }

    /// The page's documents have undo history the host owns: `Cmd+Z`, `Cmd+Shift+Z`, the History
    /// tab and the undo and redo buttons use the [`HostHistory`](prism_inspector_core::HostHistory)
    /// registered under `id` (`App::register_host_history`) while the page is open. Which of the
    /// host's stacks it is (the focused document) is the history's own business.
    pub fn history(mut self, id: &'static str) -> Self {
        self.history = Some(id);
        self
    }

    /// The label in the sub-tab strip when the group has siblings (default: the title).
    pub fn sub_title(mut self, s: impl Into<String>) -> Self {
        self.sub_title = Some(s.into());
        self
    }

    /// The icon of the page's palette command (default: its group's).
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A key that opens the page while the inspector is open (`Ctrl+Shift+H`, see
    /// [`Chord::parse`]). One that does not parse is ignored and logged.
    pub fn shortcut(mut self, s: &str) -> Self {
        match Chord::parse(s) {
            Some(c) => self.shortcut = Some((s.to_string(), c)),
            None => warn!("page {}: the shortcut {s:?} does not parse", self.id.id()),
        }
        self
    }

    /// Search words of the palette command, comma-separated.
    pub fn keywords(mut self, k: &str) -> Self {
        self.keywords = k.into();
        self
    }

    /// What builds the page: called with the world and the container when the page is shown,
    /// after its skeleton; the container is despawned when the page is left.
    pub fn body(mut self, f: impl Fn(&mut World, Entity) + Send + Sync + 'static) -> Self {
        self.body = PageBody::Custom(Arc::new(f));
        self
    }

    /// The empty state for the page's list (Prism's pages only: a host page draws its own).
    pub(crate) fn list(mut self, list: ListSpec) -> Self {
        self.body = PageBody::ListDetails(list);
        self
    }

    pub(crate) fn empty(mut self, icon: Icon, title: &str, sentence: &str) -> Self {
        self.empty = Some(EmptyText {
            icon,
            title: title.into(),
            sentence: sentence.into(),
        });
        self
    }

    pub(crate) fn on_ready(mut self, f: fn(&mut World)) -> Self {
        self.on_ready = Some(f);
        self
    }
}

/// A host's page body: marks the container the shell made for it, so the host's own systems
/// can find it (`Added<HostPageBody>`) without owning the build function.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct HostPageBody(pub Panel);

/// The groups and the pages the shell shows.
#[derive(Resource, Clone)]
pub struct PageRegistry {
    groups: Vec<GroupSpec>,
    pages: Vec<Page>,
}

impl Default for PageRegistry {
    /// Prism's own groups and pages, registered like a host's would be.
    fn default() -> Self {
        let mut r = Self {
            groups: Vec::new(),
            pages: Vec::new(),
        };
        builtin(&mut r);
        r
    }
}

impl PageRegistry {
    /// Adds a group, or replaces the one with the same id (keeping its position).
    pub fn add_group(&mut self, g: GroupSpec) {
        match self.groups.iter_mut().find(|x| x.id == g.id) {
            Some(slot) => *slot = g,
            None => self.groups.push(g),
        }
    }

    /// Adds a page, or replaces the one with the same id (keeping its position). A page whose
    /// group is not registered is not shown.
    pub fn add_page(&mut self, p: Page) {
        match self.pages.iter_mut().find(|x| x.id == p.id) {
            Some(slot) => *slot = p,
            None => self.pages.push(p),
        }
    }

    /// The id of the host history a page uses for undo ([`Page::history`]).
    pub fn history_of(&self, p: Panel) -> Option<&'static str> {
        self.spec(p).and_then(|page| page.history)
    }

    /// The pages that have a key of their own, with the key.
    pub fn keyed_pages(&self) -> impl Iterator<Item = (Panel, Chord)> + '_ {
        self.pages
            .iter()
            .filter(|p| self.has_group(p.group))
            .filter_map(|p| p.shortcut.as_ref().map(|(_, c)| (p.id, *c)))
    }

    /// A number that changes when what the shell draws from the registry changes (the groups,
    /// their order, the pages a group has): the shell compares it to rebuild its tab strip.
    pub fn stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for g in &self.groups {
            (g.id, &g.title, g.icon, g.pillar).hash(&mut h);
        }
        for p in &self.pages {
            (p.id, p.group, &p.title, &p.sub_title, p.icon).hash(&mut h);
        }
        h.finish()
    }

    /// The groups, in tab order.
    pub fn groups(&self) -> impl Iterator<Item = Group> + '_ {
        self.groups.iter().map(|g| g.id)
    }

    /// How many groups (tabs) there are.
    pub fn group_count(&self) -> usize {
        self.groups.len()
    }

    /// Every page, in registration order.
    pub fn all_pages(&self) -> impl Iterator<Item = Panel> + '_ {
        self.pages.iter().map(|p| p.id)
    }

    pub(crate) fn spec(&self, p: Panel) -> Option<&Page> {
        self.pages.iter().find(|x| x.id == p)
    }

    pub(crate) fn group_spec(&self, g: Group) -> Option<&GroupSpec> {
        self.groups.iter().find(|x| x.id == g)
    }

    /// Whether `p` is registered.
    pub fn has_page(&self, p: Panel) -> bool {
        self.spec(p).is_some()
    }

    /// Whether `g` is registered.
    pub fn has_group(&self, g: Group) -> bool {
        self.group_spec(g).is_some()
    }

    /// Position of a group in the strip (0 for an unknown one).
    pub fn group_index(&self, g: Group) -> usize {
        self.groups.iter().position(|x| x.id == g).unwrap_or(0)
    }

    /// The group at position `i`.
    pub fn group_at(&self, i: usize) -> Option<Group> {
        self.groups.get(i).map(|g| g.id)
    }

    /// The pages of a group, the first being the one it opens on.
    pub fn pages_of(&self, g: Group) -> Vec<Panel> {
        self.pages
            .iter()
            .filter(|p| p.group == g)
            .map(|p| p.id)
            .collect()
    }

    /// The group a page belongs to (the first group for a page nobody registered).
    pub fn group_of(&self, p: Panel) -> Group {
        self.spec(p)
            .map(|s| s.group)
            .or_else(|| self.groups.first().map(|g| g.id))
            .unwrap_or(Group::Materials)
    }

    /// A group's tab title.
    pub fn group_title(&self, g: Group) -> &str {
        self.group_spec(g).map_or(g.id(), |s| s.title.as_str())
    }

    /// A group's icon.
    pub fn group_icon(&self, g: Group) -> Icon {
        self.group_spec(g).map_or(Icon::Help, |s| s.icon)
    }

    /// The pillar whose accent a group wears.
    pub fn group_pillar(&self, g: Group) -> Pillar {
        self.group_spec(g).map_or(Pillar::Tools, |s| s.pillar)
    }

    /// The key that opens a group by position (`Ctrl+1` to `Ctrl+9`); none past the ninth.
    pub fn group_shortcut(&self, g: Group) -> Option<String> {
        let i = self.group_index(g);
        (i < 9).then(|| format!("Ctrl+{}", i + 1))
    }

    /// A page's tab title.
    pub fn title(&self, p: Panel) -> &str {
        self.spec(p).map_or(p.id(), |s| s.title.as_str())
    }

    /// A page's label in the sub-tab strip.
    pub fn sub_title(&self, p: Panel) -> &str {
        self.spec(p).map_or(p.id(), |s| {
            s.sub_title.as_deref().unwrap_or(s.title.as_str())
        })
    }

    /// The registered page a saved name answers to: an id, or (an older file) a title.
    pub fn find_page(&self, name: &str) -> Option<Panel> {
        self.pages
            .iter()
            .find(|p| p.id.id() == name)
            .or_else(|| {
                self.pages
                    .iter()
                    .find(|p| p.title.eq_ignore_ascii_case(name))
            })
            .map(|p| p.id)
    }

    /// The registered group a saved name answers to.
    pub fn find_group(&self, name: &str) -> Option<Group> {
        self.groups
            .iter()
            .find(|g| g.id.id() == name)
            .or_else(|| {
                self.groups
                    .iter()
                    .find(|g| g.title.eq_ignore_ascii_case(name))
            })
            .map(|g| g.id)
    }

    /// The empty state a page shows while its list has no rows.
    pub(crate) fn empty_text(&self, p: Panel) -> (Icon, String, String) {
        self.spec(p)
            .and_then(|s| s.empty.as_ref())
            .map(|e| (e.icon, e.title.clone(), e.sentence.clone()))
            .unwrap_or_else(|| {
                (
                    Icon::Info,
                    format!("{} is empty", self.title(p)),
                    String::new(),
                )
            })
    }

    /// The palette's commands that open a group (`Open panel: ...`).
    pub(crate) fn group_commands(&self) -> Vec<Command> {
        self.groups()
            .map(|g| {
                let pages = self.pages_of(g);
                let own_key = (pages.len() == 1)
                    .then(|| self.spec(pages[0]).and_then(|s| s.shortcut.clone()))
                    .flatten();
                let c = Command::message(
                    format!("panel.{}", g.id().to_ascii_lowercase()),
                    format!("Open panel: {}", self.group_title(g)),
                    InspectorUiCommand::ShowGroup(g),
                )
                .kind(Kind::Navigate)
                .icon(self.group_icon(g))
                .pillar(self.group_pillar(g))
                .keywords("go,tab,show");
                match (own_key, self.group_shortcut(g)) {
                    (Some((label, _)), _) => c.shortcut(label),
                    (None, Some(s)) => c.shortcut(s),
                    (None, None) => c,
                }
            })
            .collect()
    }

    /// The palette's commands that open a page of a group with siblings (`Compute: Buffers`).
    pub(crate) fn page_commands(&self) -> Vec<Command> {
        let mut out = Vec::new();
        for g in self.groups() {
            let pages = self.pages_of(g);
            if pages.len() < 2 {
                continue;
            }
            for p in pages {
                let spec = self.spec(p);
                let mut c = Command::message(
                    format!(
                        "panel.{}.{}",
                        g.id().to_ascii_lowercase(),
                        self.sub_title(p).to_ascii_lowercase()
                    ),
                    format!("{}: {}", self.group_title(g), self.sub_title(p)),
                    InspectorUiCommand::Show(p),
                )
                .kind(Kind::Navigate)
                .icon(spec.and_then(|s| s.icon).unwrap_or(self.group_icon(g)))
                .pillar(self.group_pillar(g));
                if let Some(s) = spec {
                    if let Some((label, _)) = &s.shortcut {
                        c = c.shortcut(label.clone());
                    }
                    if !s.keywords.is_empty() {
                        c = c.keywords(&s.keywords);
                    }
                }
                out.push(c);
            }
        }
        out
    }
}

/// What a host tells the shell about its groups and pages that the shell cannot read: the badge
/// of a group's tab and the selection the breadcrumb ends with. Prism's own groups and pages
/// compute theirs from the model and are not read from here.
#[derive(Resource, Default, Debug)]
pub struct PageStatus {
    badges: HashMap<Group, Badge>,
    selections: HashMap<Panel, String>,
}

impl PageStatus {
    /// Sets a group's badge (a dot, or a count).
    pub fn set_badge(&mut self, g: Group, b: Badge) {
        if self.badges.get(&g) != Some(&b) {
            self.badges.insert(g, b);
        }
    }

    /// Takes the badge off.
    pub fn clear_badge(&mut self, g: Group) {
        self.badges.remove(&g);
    }

    /// Sets what the breadcrumb shows after the page.
    pub fn set_selection(&mut self, p: Panel, label: impl Into<String>) {
        let label = label.into();
        if self.selections.get(&p) != Some(&label) {
            self.selections.insert(p, label);
        }
    }

    /// Clears the selection.
    pub fn clear_selection(&mut self, p: Panel) {
        self.selections.remove(&p);
    }

    pub(crate) fn badge(&self, g: Group) -> Badge {
        self.badges.get(&g).cloned().unwrap_or(Badge::None)
    }

    pub(crate) fn selection(&self, p: Panel) -> Option<String> {
        self.selections.get(&p).cloned()
    }
}

/// `App::register_group` and `App::register_page`: how a host adds to the shell.
pub trait RegisterPage {
    /// Registers a group (a tab).
    fn register_group(&mut self, g: GroupSpec) -> &mut Self;
    /// Registers a page, and its palette command.
    fn register_page(&mut self, p: Page) -> &mut Self;
}

impl RegisterPage for App {
    fn register_group(&mut self, g: GroupSpec) -> &mut Self {
        register_group_in(self.world_mut(), g);
        self
    }

    fn register_page(&mut self, p: Page) -> &mut Self {
        register_page_in(self.world_mut(), p);
        self
    }
}

/// Registers a group in a running world (the shell rebuilds its tab strip).
pub fn register_group_in(world: &mut World, g: GroupSpec) {
    world
        .get_resource_or_insert_with(PageRegistry::default)
        .add_group(g);
    sync_commands(world);
}

/// Registers a page in a running world (the shell rebuilds its tab strip).
pub fn register_page_in(world: &mut World, p: Page) {
    world
        .get_resource_or_insert_with(PageRegistry::default)
        .add_page(p);
    sync_commands(world);
}

/// Writes the registry's navigation commands into the palette's registry (a command with the
/// same id replaces the earlier one).
pub(crate) fn sync_commands(world: &mut World) {
    let r = world.resource::<PageRegistry>();
    let mut cmds = r.group_commands();
    cmds.extend(r.page_commands());
    let mut reg = world.get_resource_or_insert_with(CommandRegistry::default);
    for c in cmds {
        reg.add(c);
    }
}

// ---- Prism's own pages ---------------------------------------------------------------------

fn group(r: &mut PageRegistry, g: Group, title: &str, icon: Icon, pillar: Pillar) {
    r.add_group(GroupSpec::new(g.id(), title, icon).pillar(pillar));
}

fn list(
    columns: &'static [&'static str],
    widths: &'static [f32],
    rows: usize,
    select: fn(&mut World, u64),
) -> ListSpec {
    ListSpec {
        columns,
        widths,
        rows,
        items: None,
        select,
    }
}

/// Prism's six groups and nine pages, through the registry's own calls.
fn builtin(r: &mut PageRegistry) {
    group(
        r,
        Group::Materials,
        "Materials",
        Icon::Materials,
        Pillar::Materials,
    );
    group(
        r,
        Group::Textures,
        "Textures",
        Icon::Textures,
        Pillar::Tools,
    );
    group(r, Group::Compute, "Compute", Icon::Compute, Pillar::Compute);
    group(r, Group::Nodes, "Nodes", Icon::Nodes, Pillar::Graph);
    group(r, Group::Vfx, "VFX", Icon::Vfx, Pillar::Vfx);
    group(
        r,
        Group::Problems,
        "Problems",
        Icon::Problems,
        Pillar::Tools,
    );

    let page = |id: Panel, title: &str, g: Group| Page::new(id.id(), title, g);
    r.add_page(
        page(Panel::Materials, "Materials", Group::Materials)
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "materials.list",
                    pillar: Pillar::Materials,
                    chips: panels::materials::list_chips,
                    visible: 5,
                    noun: "materials",
                }),
                ..list(
                    &["material", "type", "file"],
                    &[160.0, 160.0],
                    crate::panels::LIST_ROWS,
                    panels::select_material,
                )
            })
            .empty(
                Icon::Materials,
                "No materials yet",
                "Register one with add_surface_material_asset::<T>() or load a .mat.ron.",
            ),
    );
    r.add_page(
        page(Panel::Textures, "Textures", Group::Textures)
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "textures.list",
                    pillar: Pillar::Tools,
                    chips: panels::textures::list_chips,
                    visible: 5,
                    noun: "textures",
                }),
                ..list(
                    &["texture", "size", "format"],
                    &[170.0, 90.0],
                    crate::panels::LIST_ROWS,
                    panels::textures::select_row,
                )
            })
            .empty(
                Icon::Textures,
                "No textures",
                "Images in the asset store show up here.",
            ),
    );
    r.add_page(
        page(Panel::Compute, "Compute", Group::Compute)
            .sub_title("Jobs")
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "jobs.list",
                    pillar: Pillar::Compute,
                    chips: panels::compute::list_chips,
                    visible: 6,
                    noun: "jobs",
                }),
                ..list(
                    &["job", "state", "stage", "ms"],
                    &[150.0, 70.0, 110.0],
                    crate::panels::LIST_ROWS,
                    panels::compute::select_row,
                )
            })
            .empty(
                Icon::Compute,
                "No compute jobs are running",
                "Jobs appear when a Dispatch entity exists.",
            )
            .on_ready(panels::compute::attach),
    );
    r.add_page(
        page(Panel::Buffers, "Buffers", Group::Compute)
            .icon(Icon::Buffers)
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "buffers.list",
                    pillar: Pillar::Compute,
                    chips: panels::buffers::list_chips,
                    visible: 5,
                    noun: "buffers",
                }),
                ..list(
                    &["buffer", "element", "len", "used by"],
                    &[110.0, 80.0, 70.0],
                    crate::panels::LIST_ROWS,
                    panels::buffers::select_row,
                )
            })
            .empty(
                Icon::Buffers,
                "No buffers",
                "Buffers made through GpuAssets show up here.",
            ),
    );
    r.add_page(
        page(Panel::Graph, "Graph", Group::Compute)
            .sub_title("Dependencies")
            .icon(Icon::Dependencies)
            .list(list(
                &["node", "kind", "stage", "ms"],
                &[170.0, 70.0, 110.0],
                4,
                panels::graph::select_row,
            ))
            .empty(
                Icon::Dependencies,
                "Nothing scheduled this frame",
                "Jobs and the materials that read their buffers are drawn here.",
            )
            .on_ready(panels::graph::attach),
    );
    r.add_page(
        page(Panel::Nodes, "Nodes", Group::Nodes)
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "graphs.list",
                    pillar: Pillar::Graph,
                    chips: panels::nodes::graphs::list_chips,
                    visible: 6,
                    noun: "graphs",
                }),
                ..list(
                    &["graph", "kind", "file"],
                    &[130.0, 80.0],
                    crate::panels::LIST_ROWS,
                    panels::nodes::select_row,
                )
            })
            .empty(
                Icon::Nodes,
                "No graph open",
                "Open a .pgraph or start a new one.",
            )
            .on_ready(panels::nodes::attach),
    );
    r.add_page(
        page(Panel::Errors, "Errors", Group::Problems)
            .sub_title("Problems")
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "problems.list",
                    pillar: Pillar::Tools,
                    chips: panels::errors::list_chips,
                    visible: 7,
                    noun: "problems",
                }),
                ..list(
                    &["source", "owner", "message", "n"],
                    &[60.0, 110.0, 220.0],
                    crate::panels::LIST_ROWS,
                    panels::errors::select_row,
                )
            })
            .empty(
                Icon::Success,
                "No problems",
                "Shaders, pipelines, GPU and jobs are being watched.",
            )
            .on_ready(panels::errors::attach),
    );
    r.add_page(
        page(Panel::Vfx, "VFX", Group::Vfx)
            .sub_title("Effects")
            .list(list(
                &["effect", "kind", "state", "time"],
                &[160.0, 60.0, 80.0],
                3,
                panels::vfx::select_row,
            ))
            .empty(
                Icon::Vfx,
                "No effects are playing",
                "Spawn a VfxPlayer or an emitter.",
            ),
    );
    r.add_page(
        page(Panel::Particles, "Particles", Group::Vfx)
            .sub_title("Modules")
            .list(ListSpec {
                items: Some(ItemsSpec {
                    id: "particles.list",
                    pillar: Pillar::Vfx,
                    chips: panels::particles::list_chips,
                    visible: 4,
                    noun: "modules",
                }),
                ..list(
                    &["module", "type", "asset"],
                    &[100.0, 120.0],
                    3,
                    panels::particles::select_row,
                )
            })
            .empty(
                Icon::Vfx,
                "No particle modules registered",
                "Register one with add_particle_module::<M>().",
            ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_parse() {
        let c = Chord::parse("Ctrl+Shift+H").unwrap();
        assert!(c.ctrl && c.shift && !c.cmd && !c.alt);
        assert_eq!(c.key, KeyCode::KeyH);
        assert_eq!(Chord::parse("Alt+F2").unwrap().key, KeyCode::F2);
        assert_eq!(Chord::parse("Cmd+7").unwrap().key, KeyCode::Digit7);
        assert!(Chord::parse("Ctrl+").is_none());
        assert!(Chord::parse("Ctrl+Nope").is_none());
        assert!(Chord::parse("Ctrl+A+B").is_none());
        assert!(Chord::parse("F13").is_none());
    }

    #[test]
    fn prism_pages_are_the_first_six_groups_and_nine_pages() {
        let r = PageRegistry::default();
        assert_eq!(r.groups().collect::<Vec<_>>(), Group::ALL.to_vec());
        let mut all: Vec<Panel> = r.all_pages().collect();
        all.sort();
        let mut want = Panel::ALL.to_vec();
        want.sort();
        assert_eq!(all, want);
        assert_eq!(
            r.pages_of(Group::Compute),
            [Panel::Compute, Panel::Buffers, Panel::Graph]
        );
        assert_eq!(r.group_of(Panel::Errors), Group::Problems);
        assert_eq!(r.group_shortcut(Group::Problems).as_deref(), Some("Ctrl+6"));
        assert_eq!(r.sub_title(Panel::Graph), "Dependencies");
        assert_eq!(r.find_page("buffers"), Some(Panel::Buffers));
        assert_eq!(r.find_page("Errors"), Some(Panel::Errors));
        assert_eq!(r.find_group("vfx"), Some(Group::Vfx));
        assert_eq!(r.find_page("nope"), None);
    }

    #[test]
    fn a_host_adds_a_group_and_a_page_into_an_existing_group() {
        let mut r = PageRegistry::default();
        r.add_group(GroupSpec::new("studio", "Studio", Icon::Tree));
        r.add_page(Page::new("studio.hier", "Hierarchy", Group::new("studio")));
        r.add_page(Page::new("studio.log", "Log", Group::Compute).sub_title("Console"));
        assert_eq!(r.group_count(), 7);
        assert_eq!(
            r.group_shortcut(Group::new("studio")).as_deref(),
            Some("Ctrl+7")
        );
        assert_eq!(
            r.pages_of(Group::Compute),
            [
                Panel::Compute,
                Panel::Buffers,
                Panel::Graph,
                Panel::new("studio.log")
            ]
        );
        assert_eq!(r.group_of(Panel::new("studio.log")), Group::Compute);
        // Registering again replaces in place.
        r.add_page(Page::new("studio.hier", "Scene", Group::new("studio")));
        assert_eq!(r.title(Panel::new("studio.hier")), "Scene");
        assert_eq!(r.group_count(), 7);
        let ids: Vec<String> = r
            .group_commands()
            .into_iter()
            .chain(r.page_commands())
            .map(|c| c.id.to_string())
            .collect();
        assert!(ids.contains(&"panel.studio".to_string()));
        assert!(ids.contains(&"panel.compute.console".to_string()));
    }
}
