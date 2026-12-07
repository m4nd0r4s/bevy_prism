//! Inspector panels (`docs/phase-4-design.md` §5.3, prism-sjr.14): Materials, Compute,
//! Buffers, Textures, Graph, Nodes (the shader graph editor), Errors, Particles and VFX. `F12`
//! shows/hides.
//!
//! The panels live in the shell ([`crate::shell`]): nine **pages** in six groups (§3.2), one of
//! which exists at a time. The UI is an entity tree updated from the `prism_inspector_core` model
//! (never from the render world): lists in a [`VirtualTable`](crate::widgets::VirtualTable) (only
//! the visible rows exist) and a details pane for the selected item, rebuilt when the selection
//! changes. The controls send `InspectorCommand`s; the tests and the example scripts use the same
//! path ([`InspectorUiCommand`] to open panels and select items).
//!
//! A panel system that remembers what it built (`Local`) must forget it when its page was
//! despawned and built again: [`InspectorUi::rebuilt`] says so.

pub mod buffers;
pub mod compute;
pub mod errors;
pub mod fields;
pub mod graph;
pub mod materials;
pub mod nodes;
pub mod particles;
pub mod pixel;
pub mod save_as;
pub mod textures;
pub mod vfx;

use std::collections::HashMap;

use bevy::asset::UntypedAssetId;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;

use crate::shell::{DrawerTab, Group, ShellEntities};
use crate::widgets::style::{InspectorFonts, TextStyle, row, text};

/// The zone's default width (logical px); the real width is
/// [`ShellLayout::width`](crate::shell::ShellLayout::width), 360 to 960.
pub const WIDTH: f32 = 520.0;
/// Visible rows of the lists.
pub const LIST_ROWS: usize = 8;

/// A page of the shell (a panel): an identity, a string that is unique in the
/// [`PageRegistry`](crate::shell::PageRegistry).
///
/// Prism's nine pages are the associated constants ([`Panel::Materials`], [`Panel::Vfx`], ...); a
/// host application makes its own with [`Panel::new`] and registers them
/// ([`RegisterPage::register_page`](crate::shell::RegisterPage::register_page)). The id is the key
/// the layout is saved under in `.prism/ui.ron`: for Prism's pages it is the page's title, as it
/// has always been, so older files keep loading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Panel(&'static str);

#[allow(non_upper_case_globals)]
impl Panel {
    /// Materials (params, textures, variants, pipelines, save).
    pub const Materials: Panel = Panel("Materials");
    /// Compute jobs (state, timings, pause, thread).
    pub const Compute: Panel = Panel("Compute");
    /// Buffers (per-field table, NaN, histogram).
    pub const Buffers: Panel = Panel("Buffers");
    /// Textures (channels, mip, exposure, value under the cursor).
    pub const Textures: Panel = Panel("Textures");
    /// The GPU graph.
    pub const Graph: Panel = Panel("Graph");
    /// The shader graph editor: the `.pgraph` assets, the open graph's properties and the canvas
    /// overlay ([`nodes`]).
    pub const Nodes: Panel = Panel("Nodes");
    /// Errors (shader, pipeline, GPU, jobs).
    pub const Errors: Panel = Panel("Errors");
    /// Particle modules: their assets and fields, edited live ([`particles`]).
    pub const Particles: Panel = Panel("Particles");
    /// Effects and emitters that are alive: timeline, solo and mute, parameters, diagnostics,
    /// module usage, the particle picker ([`vfx`]).
    pub const Vfx: Panel = Panel("VFX");
}

impl Default for Panel {
    fn default() -> Self {
        Self::Materials
    }
}

impl Panel {
    /// Prism's own nine pages, in the order they were always listed.
    pub const ALL: [Self; 9] = [
        Self::Materials,
        Self::Compute,
        Self::Buffers,
        Self::Textures,
        Self::Graph,
        Self::Nodes,
        Self::Errors,
        Self::Particles,
        Self::Vfx,
    ];

    /// A page's identity. `id` must be unique among the registered pages; a dotted lowercase
    /// name (`studio.hierarchy`) keeps a host's pages apart from Prism's.
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    /// The id: the key the page is saved under in the prefs.
    pub const fn id(self) -> &'static str {
        self.0
    }

    /// Tab title. For a page of a host this is its id: the registered title is
    /// [`PageRegistry::title`](crate::shell::PageRegistry::title).
    pub fn title(self) -> &'static str {
        self.0
    }

    /// The sub-tab's label inside its group (`Jobs`, `Buffers`, `Dependencies`, `Effects`,
    /// `Modules`; the title for a page that is alone in its group). For a page of a host this is
    /// its id: see [`PageRegistry::sub_title`](crate::shell::PageRegistry::sub_title).
    pub fn sub_title(self) -> &'static str {
        match self {
            Self::Compute => "Jobs",
            Self::Graph => "Dependencies",
            Self::Vfx => "Effects",
            Self::Particles => "Modules",
            Self::Errors => "Problems",
            other => other.title(),
        }
    }
}

/// UI state (what is open and selected).
#[derive(Resource, Debug, Default)]
pub struct InspectorUi {
    /// The inspector is visible.
    pub open: bool,
    /// The panel of the selected tab.
    pub panel: Panel,
    /// Selected material.
    pub material: Option<UntypedAssetId>,
    /// Selected job.
    pub job: Option<Entity>,
    /// Selected buffer.
    pub buffer: Option<AssetId<ShaderBuffer>>,
    /// Selected texture.
    pub texture: Option<AssetId<Image>>,
    /// Selected error (index in the model's list).
    pub error: Option<usize>,
    /// Selected particle module asset.
    pub particle: Option<UntypedAssetId>,
    /// Selected `VfxPlayer` or `ParticleEmitter` entity (VFX panel).
    pub vfx: Option<Entity>,
    /// The shell's entities (built on open, despawned on close).
    pub(crate) ui: Option<ShellEntities>,
    /// How many times each page was built; a panel that caches what it built compares it.
    pub(crate) epochs: HashMap<Panel, u32>,
    /// The pages that exist now (one at a time, plus the one being left): despawned when left or
    /// when the inspector closes.
    pub(crate) pages: HashMap<Panel, crate::shell::PageEntities>,
    /// Buffer whose read (`ReadBuffer`) was requested by the Buffers panel, with the detail built;
    /// `None` with the panel hidden (prism-0cz.29).
    pub(crate) buffer_read: Option<AssetId<ShaderBuffer>>,
}

impl InspectorUi {
    /// The zone (a column of header, tabs, page and drawer), after the first open. Bounded to the
    /// window above the status bar.
    pub fn root(&self) -> Option<Entity> {
        self.ui.map(|u| u.zone)
    }

    /// The shell's fixed entities (the zone, the tabs, the host, the drawer, the status bar), while
    /// the inspector is open.
    pub fn shell(&self) -> Option<ShellEntities> {
        self.ui
    }

    /// The status bar.
    pub fn status_bar(&self) -> Option<Entity> {
        self.ui.map(|u| u.status)
    }

    /// The tab strip.
    pub fn tabs(&self) -> Option<Entity> {
        self.ui.map(|u| u.tabs)
    }

    fn page(&self, p: Panel) -> Option<crate::shell::PageEntities> {
        self.pages.get(&p).copied()
    }

    /// The list (virtual table) of page `p`, once the page is ready to be filled.
    pub fn list(&self, p: Panel) -> Option<Entity> {
        self.page(p).filter(|g| g.ready).map(|g| g.list)
    }

    /// The details container of page `p`, once the page is ready to be filled.
    pub fn details(&self, p: Panel) -> Option<Entity> {
        self.page(p).filter(|g| g.ready).map(|g| g.details)
    }

    /// The body of page `p` while it exists (the container the shell shows and despawns).
    pub fn body(&self, p: Panel) -> Option<Entity> {
        self.page(p).map(|g| g.body)
    }

    /// The vertical scroll area of page `p` (its list and details; `ScrollPosition` scrolls it,
    /// prism-0cz.53).
    pub fn scroll_area(&self, p: Panel) -> Option<Entity> {
        self.page(p).map(|g| g.scroll)
    }

    /// How many times page `p` was built since the inspector opened.
    pub fn epoch(&self, p: Panel) -> u32 {
        self.epochs.get(&p).copied().unwrap_or(0)
    }

    /// Whether page `p` was built (again) since `seen`; updates `seen`. A panel system that
    /// caches what it built in a `Local` forgets the cache when this is true.
    pub fn rebuilt(&self, p: Panel, seen: &mut u32) -> bool {
        let now = self.epoch(p);
        let changed = *seen != now;
        *seen = now;
        changed
    }

    pub(crate) fn bump_epoch(&mut self, p: Panel) {
        *self.epochs.entry(p).or_insert(0) += 1;
    }
}

/// What a script or a command asks of the Details panel in use (Materials, Particles).
#[derive(Clone, Debug, PartialEq)]
pub enum DetailsCommand {
    /// Opens every category.
    ExpandAll,
    /// Closes every category.
    CollapseAll,
    /// Types into the search field (an empty string clears it).
    Search(String),
    /// Chooses a filter chip.
    Filter(crate::widgets::kit::Filter),
}

/// Applies a [`DetailsCommand`] to every Details panel that exists (one page exists at a time).
pub(crate) fn apply_details(world: &mut World, c: DetailsCommand) {
    let panels: Vec<(Entity, Entity)> = world
        .query::<(Entity, &crate::widgets::kit::DetailsPanel)>()
        .iter(world)
        .map(|(e, p)| (e, p.search_field()))
        .collect();
    for (e, search) in panels {
        match &c {
            DetailsCommand::ExpandAll => {
                if let Some(mut p) = world.get_mut::<crate::widgets::kit::DetailsPanel>(e) {
                    p.expand_all();
                }
                crate::widgets::kit::details::persist(world, e);
            }
            DetailsCommand::CollapseAll => {
                if let Some(mut p) = world.get_mut::<crate::widgets::kit::DetailsPanel>(e) {
                    p.collapse_all();
                }
                crate::widgets::kit::details::persist(world, e);
            }
            DetailsCommand::Search(text) => {
                crate::widgets::kit::search::set_text(world, search, text);
            }
            DetailsCommand::Filter(f) => {
                if let Some(mut p) = world.get_mut::<crate::widgets::kit::DetailsPanel>(e) {
                    p.set_filter(*f);
                }
            }
        }
    }
}

/// Requests to the UI (shortcuts, test scripts).
#[derive(Message, Clone, Debug, PartialEq)]
pub enum InspectorUiCommand {
    /// Opens/closes.
    Open(bool),
    /// Toggles (`F12`).
    Toggle,
    /// Shows a panel.
    Show(Panel),
    /// Selects a material.
    SelectMaterial(UntypedAssetId),
    /// Selects a job.
    SelectJob(Entity),
    /// Selects a buffer.
    SelectBuffer(AssetId<ShaderBuffer>),
    /// Selects a texture.
    SelectTexture(AssetId<Image>),
    /// Selects an error.
    SelectError(usize),
    /// Selects a particle module asset.
    SelectParticle(UntypedAssetId),
    /// Selects a `VfxPlayer` or `ParticleEmitter` entity in the VFX panel.
    SelectVfx(Entity),
    /// Shows a group of panels, on the sub-tab it was left on (`Ctrl+1` to `Ctrl+6`).
    ShowGroup(Group),
    /// Opens (`true`) or closes the command palette; opening it opens the inspector too.
    Palette(bool),
    /// Opens (`true`) or closes the settings.
    Settings(bool),
    /// Opens (`true`) or closes the notification list.
    Notifications(bool),
    /// Sets the zone's width (360 to 960, logical px) and un-maximizes it.
    ZoneWidth(f32),
    /// Maximizes the zone, or restores it.
    ToggleMaximize,
    /// Shows a tab of the drawer (opening it), or `None` to hide the drawer.
    Drawer(Option<DrawerTab>),
    /// Shows or hides the drawer.
    ToggleDrawer,
    /// One step back in the scope of the page that is open (`Cmd+Z`; session U5).
    Undo,
    /// One step forward in that scope (`Cmd+Shift+Z`).
    Redo,
    /// Goes to a step of that scope's history: how many steps stay applied (a click in the
    /// History tab).
    UndoTo(usize),
    /// Opens or closes categories, types into the search field or picks a filter chip of the
    /// Details panel in use.
    Details(DetailsCommand),
}

/// The Feathers menu layer (`GlobalZIndex(100)`) is below the inspector root (1000): a drop-down
/// popup would open behind the panels. Lifts the popups above it (prism-0cz.25).
fn raise_popups(
    mut commands: Commands,
    popups: Query<Entity, Added<bevy::feathers::controls::FeathersMenuPopup>>,
) {
    for e in &popups {
        // `try_`: a popup can be closed (despawned) in the frame it opened, depending on the order
        // the systems ran in.
        commands.entity(e).try_insert(GlobalZIndex(1100));
    }
}

fn f12(keys: Option<Res<ButtonInput<KeyCode>>>, mut out: MessageWriter<InspectorUiCommand>) {
    if keys.is_some_and(|k| k.just_pressed(KeyCode::F12)) {
        out.write(InspectorUiCommand::Toggle);
    }
}

pub(crate) fn apply_ui_commands(world: &mut World) {
    let cmds: Vec<InspectorUiCommand> = world
        .resource_mut::<Messages<InspectorUiCommand>>()
        .drain()
        .collect();
    for c in cmds {
        match c {
            InspectorUiCommand::Open(o) => crate::shell::build::set_open(world, o),
            InspectorUiCommand::Toggle => {
                let o = !world.resource::<InspectorUi>().open;
                crate::shell::build::set_open(world, o);
            }
            InspectorUiCommand::Show(p) => crate::shell::show_panel(world, p),
            InspectorUiCommand::SelectMaterial(id) => {
                world.resource_mut::<InspectorUi>().material = Some(id)
            }
            InspectorUiCommand::SelectJob(e) => world.resource_mut::<InspectorUi>().job = Some(e),
            InspectorUiCommand::SelectBuffer(b) => {
                world.resource_mut::<InspectorUi>().buffer = Some(b)
            }
            InspectorUiCommand::SelectTexture(t) => {
                world.resource_mut::<InspectorUi>().texture = Some(t)
            }
            InspectorUiCommand::SelectError(i) => {
                world.resource_mut::<InspectorUi>().error = Some(i)
            }
            InspectorUiCommand::SelectParticle(id) => {
                world.resource_mut::<InspectorUi>().particle = Some(id)
            }
            InspectorUiCommand::SelectVfx(e) => world.resource_mut::<InspectorUi>().vfx = Some(e),
            InspectorUiCommand::Details(d) => apply_details(world, d),
            other => {
                crate::shell::handle_command(world, &other);
            }
        }
    }
}

/// Row `row` of page `p`'s list activated: selects the item (what the page's list says it does).
pub(crate) fn select_row(world: &mut World, p: Panel, row: u64) {
    let select = world
        .resource::<crate::shell::PageRegistry>()
        .spec(p)
        .and_then(|s| match &s.body {
            crate::shell::registry::PageBody::ListDetails(l) => Some(l.select),
            crate::shell::registry::PageBody::Custom(_) => None,
        });
    if let Some(select) = select {
        select(world, row);
    }
}

pub(crate) fn select_none(_: &mut World, _: u64) {}

pub(crate) fn select_material(world: &mut World, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    if let Some(m) = model.materials.get(row as usize) {
        let c = InspectorUiCommand::SelectMaterial(m.id);
        world.write_message(c);
    }
}

pub(crate) fn select_job(world: &mut World, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    if let Some(j) = model.jobs.get(row as usize) {
        let c = InspectorUiCommand::SelectJob(j.entity);
        world.write_message(c);
    }
}

pub(crate) fn select_buffer(world: &mut World, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    if let Some(b) = model.buffers.get(row as usize) {
        let c = InspectorUiCommand::SelectBuffer(b.id);
        world.write_message(c);
    }
}

pub(crate) fn select_texture(world: &mut World, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    if let Some(t) = model.textures.get(row as usize) {
        let c = InspectorUiCommand::SelectTexture(t.id);
        world.write_message(c);
    }
}

pub(crate) fn select_error(world: &mut World, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    if (row as usize) < model.errors.len() {
        world.write_message(InspectorUiCommand::SelectError(row as usize));
    }
}

/// The page a list belongs to (the list's `ItemPicked` selects in that page's panel).
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct PageList(pub Panel);

fn on_item_picked(
    ev: On<crate::widgets::kit::ItemPicked>,
    pages: Query<&PageList>,
    mut commands: Commands,
) {
    if let Ok(p) = pages.get(ev.entity) {
        let (panel, index, activate) = (p.0, ev.index as u64, ev.activate);
        commands.queue(move |w: &mut World| {
            select_row(w, panel, index);
            // A double click or `Enter` on a graph opens its workspace.
            if activate && panel == Panel::Nodes {
                w.write_message(nodes::NodesUiCommand::OpenCanvas);
            }
        });
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<InspectorUi>()
        .init_resource::<materials::MaterialsPanel>()
        .add_observer(on_item_picked)
        .add_observer(materials::on_number)
        .add_observer(materials::on_vector)
        .add_observer(materials::on_color)
        .add_observer(materials::on_toggle)
        .add_observer(materials::on_choice)
        .add_observer(materials::on_save)
        .add_observer(materials::on_row_action)
        .add_observer(materials::on_orbit)
        .add_observer(materials::on_glass_click)
        .add_observer(materials::on_glass_menu)
        .add_message::<InspectorUiCommand>()
        .add_systems(
            Update,
            (f12, apply_ui_commands)
                .chain()
                .in_set(crate::shell::UiSpan::Systems)
                .before(prism_inspector_core::InspectorSystems::Commands),
        )
        .add_systems(
            Update,
            (
                raise_popups,
                materials::preview_sync.after(apply_ui_commands),
            ),
        )
        .add_systems(
            Update,
            (
                particles::collect,
                (particles::update, particles::sync).chain(),
                vfx::update,
                particles::refresh_dirty,
                vfx::collect.run_if(vfx::vfx_present),
                vfx::collect_world.run_if(vfx::vfx_present),
                vfx::update_extra_texts,
                vfx::sync_spawn_controls,
                vfx::refresh_unsaved.run_if(vfx::vfx_present),
                vfx::apply_commands.run_if(vfx::vfx_present),
                (materials::update, materials::sync, materials::sync_save).chain(),
                compute::update,
                buffers::update,
                textures::update,
                graph::update,
                errors::update,
                save_as::update,
            )
                .in_set(crate::shell::UiSpan::Systems)
                .after(apply_ui_commands)
                .after(crate::shell::pages::drive)
                .run_if(|ui: Res<InspectorUi>| ui.open && ui.ui.is_some()),
        )
        // prism-0cz.29: no buffer read with the Buffers tab hidden (or the inspector closed).
        .add_systems(
            Update,
            buffers::stop_when_hidden
                .after(apply_ui_commands)
                .before(prism_inspector_core::InspectorSystems::Commands),
        );
    pixel::build(app);
    nodes::build(app);
    textures::build(app);
    particles::build(app);
    vfx::build(app);
    // `PRISM_INSPECTOR=1` (or `=<panel>`) opens the inspector at startup.
    if let Ok(v) = std::env::var("PRISM_INSPECTOR") {
        app.add_systems(
            Startup,
            move |mut out: MessageWriter<InspectorUiCommand>| {
                let panel = Panel::ALL
                    .into_iter()
                    .find(|p| p.title().eq_ignore_ascii_case(&v));
                out.write(match panel {
                    Some(p) => InspectorUiCommand::Show(p),
                    None => InspectorUiCommand::Open(v != "0"),
                });
            },
        );
    }
}

/// Writes the rows of panel `p`'s list (only the visible window).
pub(crate) fn fill_list(
    tables: &mut Query<(
        &mut crate::widgets::VirtualTable,
        &mut crate::widgets::VirtualTableData,
    )>,
    list: Entity,
    rows: Vec<Vec<String>>,
) {
    let Ok((mut t, mut data)) = tables.get_mut(list) else {
        return;
    };
    let n = rows.len() as u64;
    if t.rows != n {
        t.rows = n;
        if t.first > t.max_first() {
            t.first = t.max_first();
        }
    }
    let w = t.window();
    let cells: Vec<Vec<String>> = rows
        .into_iter()
        .skip(w.start as usize)
        .take((w.end - w.start) as usize)
        .collect();
    let new = crate::widgets::VirtualTableData {
        first: w.start,
        cells,
    };
    if *data != new {
        *data = new;
    }
}

/// Despawns the children of `e`.
pub(crate) fn clear(commands: &mut Commands, children: &Query<&Children>, e: Entity) {
    if let Ok(kids) = children.get(e) {
        for k in kids.iter() {
            commands.entity(k).despawn();
        }
    }
}

/// A label followed by a value, in a row, child of `parent`.
pub(crate) fn kv(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    k: &str,
    v: impl Into<String>,
) -> Entity {
    let r = commands.spawn((row(8.0), ChildOf(parent))).id();
    commands.spawn((text(fonts, k, TextStyle::Dim), ChildOf(r)));
    commands
        .spawn((text(fonts, v, TextStyle::Mono), ChildOf(r)))
        .id()
}
