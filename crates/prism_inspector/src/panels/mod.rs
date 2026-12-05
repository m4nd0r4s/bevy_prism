//! Inspector panels (`docs/phase-4-design.md` §5.3, prism-sjr.14): Materials, Compute,
//! Buffers, Textures, Graph, Nodes (the shader graph editor), Errors and Particles, plus the Debug
//! bar. `F12` shows/hides.
//!
//! The UI is an entity tree updated from the `prism_inspector_core` model (never from the render
//! world): lists in a [`VirtualTable`](crate::widgets::VirtualTable) (only the visible rows
//! exist) and a details pane for the selected item, rebuilt when the selection changes. The
//! controls send `InspectorCommand`s; the tests and the example scripts use the same path
//! ([`InspectorUiCommand`] to open panels and select items).

pub mod buffers;
pub mod compute;
pub mod debug_bar;
pub mod errors;
pub mod graph;
pub mod materials;
pub mod nodes;
pub mod particles;
pub mod save_as;
pub mod textures;
pub mod vfx;

use bevy::asset::UntypedAssetId;
use bevy::ecs::template::EntityTemplate;
use bevy::feathers::controls::FeathersScrollbar;
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui_widgets::{ControlOrientation, ScrollArea};
use prism_bevy_compat::render::ShaderBuffer;
use prism_inspector_core::InspectorEnabled;

use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};
use crate::widgets::tabs::{self, TabChanged};
use crate::widgets::virtual_table::{RowActivated, spawn_virtual_table};

/// Inspector width (logical px).
pub const WIDTH: f32 = 560.0;
/// Visible rows of the lists.
pub const LIST_ROWS: usize = 8;

/// How many panels (tabs) there are.
pub const PANELS: usize = 9;

/// A panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Panel {
    /// Materials (params, textures, variants, pipelines, save).
    #[default]
    Materials,
    /// Compute jobs (state, timings, pause, thread).
    Compute,
    /// Buffers (per-field table, NaN, histogram).
    Buffers,
    /// Textures (channels, mip, exposure, value under the cursor).
    Textures,
    /// The GPU graph.
    Graph,
    /// The shader graph editor: the `.pgraph` assets, the open graph's properties and the canvas
    /// overlay ([`nodes`]).
    Nodes,
    /// Errors (shader, pipeline, GPU, jobs).
    Errors,
    /// Particle modules: their assets and fields, edited live ([`particles`]).
    Particles,
    /// Effects and emitters that are alive: timeline, solo and mute, parameters, diagnostics,
    /// module usage, the particle picker ([`vfx`]).
    Vfx,
}

impl Panel {
    /// All of them, in tab order.
    pub const ALL: [Self; PANELS] = [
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

    /// Tab title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Materials => "Materials",
            Self::Compute => "Compute",
            Self::Buffers => "Buffers",
            Self::Textures => "Textures",
            Self::Graph => "Graph",
            Self::Nodes => "Nodes",
            Self::Errors => "Errors",
            Self::Particles => "Particles",
            Self::Vfx => "VFX",
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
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
    /// UI entities (built on first open).
    pub(crate) ui: Option<UiEntities>,
    /// Buffer whose read (`ReadBuffer`) was requested by the Buffers panel, with the detail built;
    /// `None` with the panel hidden (prism-0cz.29).
    pub(crate) buffer_read: Option<AssetId<ShaderBuffer>>,
}

/// Fixed UI entities.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UiEntities {
    pub root: Entity,
    pub tabs: Entity,
    /// Per-panel container (shown/hidden): the scroll area plus its scrollbar.
    pub bodies: [Entity; PANELS],
    /// Per-panel scroll area (list + details), the target of the wheel and of the scrollbar.
    pub scrolls: [Entity; PANELS],
    pub lists: [Entity; PANELS],
    pub details: [Entity; PANELS],
    pub debug_bar: Entity,
}

impl InspectorUi {
    /// The UI root (after the first open).
    pub fn root(&self) -> Option<Entity> {
        self.ui.map(|u| u.root)
    }

    /// The Debug bar.
    pub fn debug_bar(&self) -> Option<Entity> {
        self.ui.map(|u| u.debug_bar)
    }

    /// The tab bar.
    pub fn tabs(&self) -> Option<Entity> {
        self.ui.map(|u| u.tabs)
    }

    /// The list (virtual table) of panel `p`.
    pub fn list(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.lists[p.index()])
    }

    /// The details container of panel `p`.
    pub fn details(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.details[p.index()])
    }

    /// The body of panel `p` (the container shown/hidden by the tabs).
    pub fn body(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.bodies[p.index()])
    }

    /// The vertical scroll area of panel `p` (its list and details; `ScrollPosition` scrolls it,
    /// prism-0cz.53).
    pub fn scroll_area(&self, p: Panel) -> Option<Entity> {
        self.ui.map(|u| u.scrolls[p.index()])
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

fn apply_ui_commands(world: &mut World) {
    let cmds: Vec<InspectorUiCommand> = world
        .resource_mut::<Messages<InspectorUiCommand>>()
        .drain()
        .collect();
    for c in cmds {
        match c {
            InspectorUiCommand::Open(o) => set_open(world, o),
            InspectorUiCommand::Toggle => {
                let o = !world.resource::<InspectorUi>().open;
                set_open(world, o);
            }
            InspectorUiCommand::Show(p) => {
                set_open(world, true);
                let tabs = world.resource::<InspectorUi>().ui.map(|u| u.tabs);
                if let Some(t) = tabs {
                    tabs::select(world, t, p.index());
                }
                show_panel(world, p);
            }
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
        }
    }
}

fn set_open(world: &mut World, open: bool) {
    if open && world.resource::<InspectorUi>().ui.is_none() {
        build_ui(world);
    }
    let mut ui = world.resource_mut::<InspectorUi>();
    ui.open = open;
    let root = ui.ui.map(|u| u.root);
    world.resource_mut::<InspectorEnabled>().0 = open;
    if let Some(r) = root
        && let Some(mut n) = world.get_mut::<Node>(r)
    {
        n.display = if open { Display::Flex } else { Display::None };
    }
}

fn show_panel(world: &mut World, p: Panel) {
    let Some(ui) = world.resource::<InspectorUi>().ui else {
        return;
    };
    world.resource_mut::<InspectorUi>().panel = p;
    for (i, b) in ui.bodies.iter().enumerate() {
        if let Some(mut n) = world.get_mut::<Node>(*b) {
            n.display = if i == p.index() {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
}

fn on_tab_changed(ev: On<TabChanged>, mut commands: Commands) {
    let p = Panel::ALL[ev.index.min(Panel::ALL.len() - 1)];
    commands.queue(move |w: &mut World| show_panel(w, p));
}

/// Columns and widths of each panel's list.
fn list_columns(p: Panel) -> (&'static [&'static str], &'static [f32]) {
    match p {
        Panel::Materials => (&["material", "type", "file"], &[110.0, 120.0]),
        Panel::Compute => (&["job", "state", "stage", "ms"], &[150.0, 70.0, 110.0]),
        Panel::Buffers => (
            &["buffer", "element", "len", "used by"],
            &[110.0, 80.0, 70.0],
        ),
        Panel::Textures => (&["texture", "size", "format"], &[170.0, 90.0]),
        Panel::Graph => (&["node", "kind", "stage", "#"], &[170.0, 70.0, 110.0]),
        Panel::Nodes => (&["graph", "kind", "file"], &[130.0, 80.0]),
        Panel::Errors => (&["source", "owner", "message", "n"], &[60.0, 110.0, 220.0]),
        Panel::Particles => (&["module", "type", "asset"], &[100.0, 120.0]),
        Panel::Vfx => (&["effect", "kind", "state", "time"], &[160.0, 60.0, 80.0]),
    }
}

/// Builds the UI (on first open).
fn build_ui(world: &mut World) {
    let fonts = world.resource::<InspectorFonts>().clone();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let ents = {
        let mut c = Commands::new(&mut queue, world);
        let root = c
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    right: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    width: Val::Px(WIDTH),
                    display: Display::None,
                    ..column(0.0)
                },
                bg(tokens::WINDOW_BG),
                GlobalZIndex(1000),
                Name::new("prism_inspector: root"),
            ))
            .id();
        let header = c
            .spawn((
                Node {
                    padding: UiRect::axes(Val::Px(8.0), Val::Px(6.0)),
                    justify_content: JustifyContent::SpaceBetween,
                    ..row(8.0)
                },
                bg(tokens::PANE_HEADER_BG),
                ChildOf(root),
            ))
            .id();
        c.spawn((
            text(&fonts, "Prism inspector", TextStyle::Header),
            ChildOf(header),
        ));
        c.spawn((
            text(&fonts, "F12 close · F5 mode", TextStyle::Dim),
            ChildOf(header),
        ));
        let titles: Vec<&str> = Panel::ALL.iter().map(|p| p.title()).collect();
        let tabs = tabs::spawn_tabs(&mut c, &fonts, root, &titles, 0);
        c.entity(tabs).observe(on_tab_changed);
        let main = c
            .spawn((
                Node {
                    flex_grow: 1.0,
                    // Bounded by the root (which is the window's height): without an explicit
                    // 0 the flex minimum is the content's height and the panel grows past it.
                    min_height: Val::Px(0.0),
                    overflow: Overflow::clip(),
                    ..column(0.0)
                },
                ChildOf(root),
            ))
            .id();
        let mut bodies = [Entity::PLACEHOLDER; PANELS];
        let mut scrolls = [Entity::PLACEHOLDER; PANELS];
        let mut lists = [Entity::PLACEHOLDER; PANELS];
        let mut details = [Entity::PLACEHOLDER; PANELS];
        for (i, p) in Panel::ALL.iter().enumerate() {
            let body = c
                .spawn((
                    Node {
                        display: if i == 0 { Display::Flex } else { Display::None },
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        // `row()` centers: the scroll area must stretch to the body's height.
                        align_items: AlignItems::Stretch,
                        ..row(2.0)
                    },
                    ChildOf(main),
                    Name::new(format!("prism_inspector: panel {}", p.title())),
                ))
                .id();
            // Wheel/trackpad scroll (`ScrollArea`) and a Feathers scrollbar (prism-0cz.53).
            let scroll = c
                .spawn((
                    Node {
                        flex_grow: 1.0,
                        min_width: Val::Px(0.0),
                        min_height: Val::Px(0.0),
                        padding: UiRect::all(Val::Px(6.0)),
                        overflow: Overflow::scroll_y(),
                        align_items: AlignItems::Stretch,
                        ..column(6.0)
                    },
                    ScrollArea,
                    ChildOf(body),
                    Name::new(format!("prism_inspector: scroll {}", p.title())),
                ))
                .id();
            c.spawn_scene(bsn! {
                @FeathersScrollbar {
                    @target: {EntityTemplate::from(scroll)},
                    @orientation: {ControlOrientation::Vertical},
                    @auto_hide: {true},
                }
            })
            .insert((
                Node {
                    width: Val::Px(8.0),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..default()
                },
                ChildOf(body),
            ));
            let (cols, widths) = list_columns(*p);
            let rows = match p {
                Panel::Graph => 4,
                Panel::Nodes => 6,
                // A handful of module assets: the fields need the room.
                Panel::Particles | Panel::Vfx => 3,
                _ => LIST_ROWS,
            };
            let list = spawn_virtual_table(&mut c, &fonts, scroll, cols, widths, 0, rows);
            let panel = *p;
            c.entity(list)
                .observe(move |ev: On<RowActivated>, mut commands: Commands| {
                    let row = ev.row;
                    commands.queue(move |w: &mut World| select_row(w, panel, row));
                });
            let detail = c
                .spawn((
                    Node {
                        flex_grow: 1.0,
                        // Natural height: the scroll area scrolls when it does not fit.
                        flex_shrink: 0.0,
                        ..column(4.0)
                    },
                    ChildOf(scroll),
                ))
                .id();
            bodies[i] = body;
            scrolls[i] = scroll;
            lists[i] = list;
            details[i] = detail;
        }
        let debug_bar = debug_bar::spawn(&mut c, &fonts, root);
        UiEntities {
            root,
            tabs,
            bodies,
            scrolls,
            lists,
            details,
            debug_bar,
        }
    };
    queue.apply(world);
    world.resource_mut::<InspectorUi>().ui = Some(ents);
    graph::attach(world);
    nodes::attach(world);
}

/// Row `row` of panel `p`'s list activated: selects the item.
fn select_row(world: &mut World, p: Panel, row: u64) {
    let model = world.resource::<prism_inspector_core::InspectorModel>();
    let i = row as usize;
    let cmd = match p {
        Panel::Materials => model
            .materials
            .get(i)
            .map(|m| InspectorUiCommand::SelectMaterial(m.id)),
        Panel::Compute => model
            .jobs
            .get(i)
            .map(|j| InspectorUiCommand::SelectJob(j.entity)),
        Panel::Buffers => model
            .buffers
            .get(i)
            .map(|b| InspectorUiCommand::SelectBuffer(b.id)),
        Panel::Textures => model
            .textures
            .get(i)
            .map(|t| InspectorUiCommand::SelectTexture(t.id)),
        Panel::Errors => (i < model.errors.len()).then_some(InspectorUiCommand::SelectError(i)),
        Panel::Graph => None,
        Panel::Nodes => {
            nodes::select_row(world, row);
            None
        }
        Panel::Particles => {
            particles::select_row(world, row);
            None
        }
        Panel::Vfx => {
            vfx::select_row(world, row);
            None
        }
    };
    if let Some(c) = cmd {
        world.write_message(c);
    }
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<InspectorUi>()
        .add_message::<InspectorUiCommand>()
        .add_systems(
            Update,
            (f12, apply_ui_commands)
                .chain()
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
                particles::update,
                vfx::update,
                particles::sync_header,
                particles::refresh_dirty,
                vfx::collect.run_if(vfx::vfx_present),
                vfx::collect_world.run_if(vfx::vfx_present),
                vfx::update_extra_texts,
                vfx::sync_spawn_controls,
                vfx::refresh_unsaved.run_if(vfx::vfx_present),
                vfx::apply_commands.run_if(vfx::vfx_present),
                materials::update,
                compute::update,
                buffers::update,
                textures::update,
                graph::update,
                nodes::update,
                errors::update,
                debug_bar::update,
                save_as::update,
            )
                .after(apply_ui_commands)
                .run_if(|ui: Res<InspectorUi>| ui.open && ui.ui.is_some()),
        )
        // prism-0cz.29: no buffer read with the Buffers tab hidden (or the inspector closed).
        .add_systems(
            Update,
            buffers::stop_when_hidden
                .after(apply_ui_commands)
                .before(prism_inspector_core::InspectorSystems::Commands),
        );
    debug_bar::build(app);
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
