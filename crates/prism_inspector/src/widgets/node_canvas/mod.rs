//! `node_canvas`: the shader graph editor's canvas (session G5, proposal §4.1, prism-c9z.7): the
//! nodes of the open graph as boxes with typed, colored ports, wires as Bezier curves, pan and zoom,
//! selection, a palette to add nodes, and the gestures that edit the graph.
//!
//! **The model owns everything; the canvas draws it and turns gestures into commands.** The graph,
//! the selection and the history live in `prism_inspector_core::graph::GraphEditor`; every gesture
//! sends a [`NodesPanelCommand`](prism_inspector_core::NodesPanelCommand), and the canvas redraws
//! from the model (so the canvas and the tests edit through the same path).
//!
//! | Piece | How |
//! |---|---|
//! | Pan and zoom | one `UiTransform` on a zero-size node (`screen = zoom * p + offset`); the zoom is a policy ([`geom::MIN_ZOOM`], [`geom::max_zoom`]) and below [`geom::COLLAPSE_BELOW`] a node is its title bar (prism-c9z.28) |
//! | Hit testing | **on the CPU, from the layout** ([`geom::hit_test`]): ports, nodes, wires; the node and wire entities are `Pickable::IGNORE`, so the viewport is the only thing the pointer hits and a press always knows what it is over (prism-c9z.29, c9z.30) |
//! | Wires | one `UiMaterial` node each ([`WireMaterial`], `wire.wesl`), only the ones that touch the view exist |
//! | Nodes | a box per node, rebuilt only when what it shows changes (its signature); moving a node only changes its position |
//! | Palette | [`palette`]: a `FeathersTextInput` over a [`virtual_table`](super::virtual_table) |
//!
//! | Gesture | Effect |
//! |---|---|
//! | middle drag, or Space + drag | pan; released while moving it glides for about 140 ms |
//! | wheel | zoom around the pointer, eased (about 70 ms); a trackpad's scroll pans (with Cmd or Ctrl it zooms), pinch zooms |
//! | `+`, `-`, `0`, the arrow keys | zoom around the center, reset the zoom, pan 64 px (`Shift`: 256) |
//! | drag from an output | a ghost wire; drop on a port to connect, on empty canvas to open the palette filtered by type |
//! | drag from a connected input | picks the wire up: drop on another input to move it, on empty canvas to delete it |
//! | `Alt` + click a port | detaches its wires |
//! | `Cmd` or `Ctrl` + right drag | the cut stroke: every wire it crosses is deleted, one undo step |
//! | click, Shift or Cmd + click | select, extend the selection; a click on a wire selects the wire |
//! | drag a node | move the selection (8-unit snap, smart guides within 6 px, `Alt` turns both off) |
//! | the chevron, `H` | fold a node to its connected ports, then to its title bar, then open |
//! | drag on empty canvas | marquee |
//! | Space (a tap) or right click on empty canvas | the palette |
//! | right click on a node, a port or a wire | a context menu |
//! | `Delete`, `F`, `A`, `Home` | delete the selection, frame the selection, frame all |
//! | `Ctrl` + `M` | the minimap: by itself when the graph does not fit, always, never |
//! | Cmd + `Z`, Cmd + Shift + `Z` | undo, redo (through `InspectorCommand`, the same path as every other scope) |
//!
//! G6 puts the node's controls inside the box (each input row has a slot for them: [`PortRow`]),
//! the Problems and Code views read the same model, and G7 draws previews in the box's body. U6
//! (session `docs/ux-overhaul-proposal.md` §8, prism-az1.8) restyles all of it to the node editor
//! mockup, moves the geometry to 200 px nodes with 28 px title bars, and builds the canvas to cost
//! at most 30 entities per node: see [`node`].

pub mod controls;
pub mod geom;
mod gesture;
pub mod hover;
pub mod keymap;
pub mod minimap;
pub mod node;
pub mod overlays;
pub mod palette;
mod sync;
pub mod views;
mod wire;

use std::collections::{BTreeSet, HashMap};

use bevy::prelude::*;
use prism_inspector_core::graph::{Source, Target};
use prism_nodes::Ty;

use self::geom::{Fold, NodeBox};
pub use self::minimap::{MinimapMaterial, MinimapMode};
pub use self::node::{ChevronIcon, EyeIcon, NodeBadge, PortShape, ThumbPicture, ThumbSkeleton};
pub use self::palette::{Palette, PaletteRequest};
pub use self::views::CanvasViews;
use self::views::Motion;
pub use self::wire::{GridMaterial, WireLook, WireMaterial};
use super::style::InspectorFonts;
use crate::theme::{PrismTheme, token};

/// The graph a [read-only](NodeCanvas::read_only) canvas draws: an editor session of its own that
/// rejects every edit ([`GraphEditor::open_read_only`](prism_inspector_core::graph::GraphEditor::open_read_only)),
/// and the library that describes its nodes. The Dependencies page fills it from the GPU graph.
#[derive(Resource, Default)]
pub struct ReadOnlyGraph {
    /// The session.
    pub editor: prism_inspector_core::graph::GraphEditor,
    /// The nodes' signatures.
    pub library: std::sync::Arc<prism_nodes::NodeLibrary>,
    /// Grows every time the graph is replaced (the canvas redraws on it).
    pub generation: u64,
}

impl ReadOnlyGraph {
    /// Shows `dag`, with `selected` (a node id) selected.
    pub fn show(&mut self, dag: &prism_inspector_core::dag::Dag, selected: Option<&str>) {
        use prism_inspector_core::dag::DAG_PATH;
        use prism_inspector_core::graph::{EditEnv, NodesPanelCommand};
        self.library = std::sync::Arc::new(dag.library.clone());
        self.editor.open_read_only(DAG_PATH, dag.graph.clone());
        if let Some(n) = selected {
            let env = EditEnv {
                library: self.library.clone(),
                ..Default::default()
            };
            self.editor.apply(
                NodesPanelCommand::Select {
                    nodes: vec![n.to_string()],
                    extend: false,
                },
                &env,
            );
        }
        self.generation += 1;
    }

    /// Selects `node` (an id) or clears the selection.
    pub fn select(&mut self, node: Option<&str>) {
        use prism_inspector_core::graph::{EditEnv, NodesPanelCommand};
        let env = EditEnv {
            library: self.library.clone(),
            ..Default::default()
        };
        self.editor.apply(
            match node {
                Some(n) => NodesPanelCommand::Select {
                    nodes: vec![n.to_string()],
                    extend: false,
                },
                None => NodesPanelCommand::ClearSelection,
            },
            &env,
        );
    }
}

/// A press on a [read-only](NodeCanvas::read_only) canvas: the node it landed on (`None`: empty
/// canvas), and whether it was a double click (open it). The page that owns the graph reads it.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ReadOnlyPicked {
    /// The node's id in the read-only graph.
    pub node: Option<String>,
    /// A double click.
    pub activate: bool,
}

/// What the pointer is doing (a gesture lasts from the first drag event to the last).
#[derive(Clone, Debug, Default)]
pub enum Gesture {
    /// Nothing.
    #[default]
    Idle,
    /// Panning (middle button, or Space and the primary button).
    Pan,
    /// Moving the selected nodes.
    Move {
        /// The node under the pointer: its snapped position leads the others.
        primary: String,
        /// Where each moved node was when the drag began.
        start: Vec<(String, Vec2)>,
    },
    /// A rectangle on empty canvas (view coordinates).
    Marquee {
        /// Where it began.
        from: Vec2,
        /// Shift or Cmd: add to the selection.
        extend: bool,
        /// The selection before the marquee.
        base: BTreeSet<String>,
        /// The nodes the last selection command named (a command goes out only when it changes).
        last: Option<BTreeSet<String>>,
    },
    /// Moving a sticky note.
    MoveComment {
        /// The note's index.
        index: usize,
        /// Where it was when the drag began.
        start: Vec2,
    },
    /// Resizing a sticky note by its corner.
    ResizeComment {
        /// The note's index.
        index: usize,
        /// Its size when the drag began.
        start: Vec2,
    },
    /// The cut stroke: `Cmd` or `Ctrl` and a right drag (the points are in [`NodeCanvas::cut`]).
    Cut,
    /// Dragging the minimap's viewport rectangle: the canvas point under the pointer, relative to
    /// the center of the view, when it was grabbed.
    Minimap {
        /// What to add to the point under the pointer to get the view's center (canvas units).
        grab: Vec2,
    },
    /// A ghost wire from an output.
    Wire {
        /// Where the wire starts.
        from: Source,
        /// The type it carries, when known.
        ty: Option<Ty>,
        /// The input it was picked up from, when a connected input was dragged.
        moving: Option<Target>,
        /// The pointer, in canvas units.
        end: Vec2,
    },
}

/// What the pointer is over (computed from the layout on every move: no entity has an observer).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Hover {
    /// Nothing.
    #[default]
    None,
    /// A node's body or title.
    Node(String),
    /// A port.
    Port {
        /// The node.
        node: String,
        /// The port.
        port: String,
        /// An input (`false`: an output).
        input: bool,
    },
    /// A wire, by the input it ends at.
    Wire(Target),
    /// The eye of a node.
    Eye(String),
    /// The collapse chevron of a node.
    Collapse(String),
    /// A node's preview slot.
    Thumb(String),
}

impl Hover {
    /// The node the pointer is on (its body, a port, a button), if any.
    pub fn node(&self) -> Option<&str> {
        match self {
            Hover::Node(n)
            | Hover::Eye(n)
            | Hover::Collapse(n)
            | Hover::Thumb(n)
            | Hover::Port { node: n, .. } => Some(n),
            _ => None,
        }
    }

    /// The wire the pointer is on, if any.
    pub fn wire(&self) -> Option<&Target> {
        match self {
            Hover::Wire(t) => Some(t),
            _ => None,
        }
    }
}

/// What a press landed on, kept until the pointer is released.
#[derive(Clone, Debug)]
pub(crate) struct Press {
    /// View coordinates.
    pub view: Vec2,
    /// What was under it.
    pub pick: gesture::Picked,
    /// Shift or Cmd was down.
    pub extend: bool,
    /// The node was already selected (a click without a drag then selects just it).
    pub was_selected: bool,
}

/// The canvas (a component of its viewport node).
#[derive(Component)]
pub struct NodeCanvas {
    /// Zoom (`screen = zoom * p + offset`).
    pub zoom: f32,
    /// Offset, in view logical px.
    pub offset: Vec2,
    /// The largest zoom (3 on a scale-factor-2 display, 2 otherwise).
    pub max_zoom: f32,
    /// The viewport's size in logical px (read from layout each frame; a test can set it).
    pub size: Vec2,
    /// The canvas shows the graph and takes the keys (the overlay is open).
    pub active: bool,
    /// The canvas draws [`ReadOnlyGraph`] (the GPU dependency graph) instead of the shader graph
    /// editor's session, and does not edit: it pans, zooms, selects, frames and answers hover.
    pub read_only: bool,
    /// Framing the graph never zooms out below this (0: no floor): text stays readable and what
    /// does not fit is reached by panning.
    pub min_fit_zoom: f32,
    /// What the pointer is doing.
    pub gesture: Gesture,
    /// The pointer over the viewport, in view coordinates, as last seen.
    pub pointer: Vec2,
    /// The zero-size node the transform is on.
    pub canvas: Entity,
    /// The dot grid.
    pub grid: Entity,
    /// The marquee rectangle.
    pub marquee: Entity,
    /// The palette.
    pub palette: Entity,
    /// The graph the canvas shows.
    pub path: Option<String>,
    /// The layout of the nodes, in the order they are drawn (selected last).
    pub boxes: Vec<NodeBox>,
    /// The wires, with their ends.
    pub wire_list: Vec<WireInfo>,
    /// The group frames on the canvas (derived from their nodes).
    pub groups: Vec<GroupFrame>,
    /// The sticky notes' rectangles, by the graph's index (canvas units).
    pub comments: Vec<Rect>,
    /// What the pointer is over.
    pub hover: Hover,
    /// The node the pointer is on while nothing is pressed: its inline values are live controls.
    pub hot_hover: Option<String>,
    /// The nodes the author folded (the chevron and `H`), by id. View state: never saved in the
    /// graph.
    pub folds: HashMap<String, Fold>,
    /// What moves the view by itself: the eased zoom and the glide of a released pan.
    pub motion: Motion,
    /// The minimap.
    pub minimap: minimap::MinimapState,
    /// The smart guides of the node being dragged.
    pub guides: Vec<geom::Guide>,
    /// The cut stroke's points (view coordinates).
    pub cut: Vec<Vec2>,
    /// The wires the stroke has crossed (the ones that go when it is released).
    pub cut_hits: BTreeSet<Target>,
    /// "Show data flow": every wire flows, not only the animated ones (§4.3).
    pub flow_all: bool,
    /// The Surface Outputs whose advanced ports are open (view state, like the folds).
    pub more: std::collections::HashSet<String>,
    /// The key map in use (`UiPrefs::key_map`, read by the canvas's keys and its menus).
    pub key_map: keymap::KeyMap,
    /// Something asked for a Tidy (the toolbar, the menu, the palette): the canvas sends it with
    /// the sizes of its boxes and animates the move. `true`: the selection only.
    pub tidy_request: Option<bool>,
    /// Something asked for a Straighten of the selection.
    pub straighten_request: bool,
    /// Rename this on the canvas (a node's title, a group's title, a note's text): `F2`, a double
    /// click, the menu.
    pub rename_request: Option<RenameTarget>,
    /// Show the documentation of this node (`F1`, the menu, the quick-add).
    pub docs_request: Option<String>,
    /// The shortcuts overlay is open (`?`).
    pub shortcuts_open: bool,
    /// Enter this subgraph (a double click on its node, `Tab` on it).
    pub enter_request: Option<String>,
    /// The documentation of a quick-add entry to show (`F1` in the popup).
    pub(crate) docs_card: Option<palette::DocCard>,
    /// The docs popup is shown / asked to close.
    pub docs_shown: bool,
    pub(crate) docs_close: bool,
    /// The rename box, the docs popup and the shortcuts overlay (spawned with the canvas).
    pub(crate) overlays: Option<overlays::Overlays>,
    pub(crate) press: Option<Press>,
    pub(crate) dragged: bool,
    pub(crate) space: Option<bool>,
    pub(crate) sync: sync::SyncState,
    /// What a context menu was opened over (read when an entry is chosen).
    pub(crate) menu_target: Option<hover::MenuTarget>,
}

/// What an on-canvas rename edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameTarget {
    /// A node's label (its title).
    Node(String),
    /// A group's title (its index).
    Group(usize),
    /// A note's text (its index): multi-line.
    Note(usize),
}

/// A group's frame as the canvas draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupFrame {
    /// The group's index in the graph's list.
    pub index: usize,
    /// The frame (canvas units): its nodes, grown, with the title bar on top.
    pub rect: Rect,
    /// The nodes of the group.
    pub members: Vec<String>,
}

/// A wire of the graph with its ends (canvas units).
#[derive(Clone, Debug, PartialEq)]
pub struct WireInfo {
    /// The output it starts at.
    pub from: Source,
    /// The input it ends at.
    pub to: Target,
    /// Index into [`NodeCanvas::boxes`] and the output.
    pub from_at: (usize, usize),
    /// Index into [`NodeCanvas::boxes`] and the input.
    pub to_at: (usize, usize),
    /// The type it carries.
    pub ty: Option<Ty>,
    /// The conversion the input applies (`f32 → vec3`), when it is not the identity.
    pub badge: Option<String>,
}

impl NodeCanvas {
    /// How many node boxes exist as entities now (the ones the view reaches, §7.1).
    pub fn spawned_nodes(&self) -> usize {
        self.sync.spawned_nodes()
    }

    /// How many times the minimap's rectangles were written (a pan never writes them).
    pub fn minimap_writes(&self) -> u64 {
        self.sync.minimap.writes
    }

    /// How many rectangles the minimap's buffer holds.
    pub fn minimap_rects(&self) -> usize {
        self.sync.minimap.rects
    }

    /// The color token of a node's category (the header, the minimap).
    pub fn category_of(&self, id: &str) -> Option<&bevy::feathers::theme::ThemeToken> {
        self.sync.category_of(id)
    }

    /// How many wires flow now (animated wires, at most `sync::MAX_FLOWING`).
    pub fn flowing_wires(&self) -> usize {
        self.sync.flowing
    }

    /// The collapsed look at this zoom.
    pub fn collapsed(&self) -> bool {
        geom::collapsed(self.zoom)
    }

    /// The command of a Tidy (`selection_only`: just the selected nodes) with the sizes of the
    /// boxes as the canvas draws them; the move is animated (220 ms, or at once under
    /// `reduce_motion`). Call it where the session is at hand and send what it returns.
    pub fn tidy_command(
        &mut self,
        selection_only: bool,
        revision: u64,
    ) -> prism_inspector_core::graph::NodesPanelCommand {
        self.start_move_animation(revision);
        prism_inspector_core::graph::NodesPanelCommand::Tidy {
            selection_only,
            sizes: self.box_sizes(),
        }
    }

    /// The command of a Straighten of the selection (see [`tidy_command`](Self::tidy_command)).
    pub fn straighten_command(
        &mut self,
        revision: u64,
    ) -> prism_inspector_core::graph::NodesPanelCommand {
        self.start_move_animation(revision);
        prism_inspector_core::graph::NodesPanelCommand::Straighten {
            sizes: self.box_sizes(),
        }
    }

    fn box_sizes(&self) -> Vec<(String, (f32, f32))> {
        self.boxes
            .iter()
            .map(|b| (b.id.clone(), (b.size.x, b.size.y)))
            .collect()
    }

    fn start_move_animation(&mut self, revision: u64) {
        self.sync.anim = Some(sync::TidyAnim {
            from: self.boxes.iter().map(|b| (b.id.clone(), b.pos)).collect(),
            rev0: revision,
            t0: None,
            waited: 0,
            tick: 0,
        });
    }

    /// A Tidy or Straighten is moving the boxes.
    pub fn animating(&self) -> bool {
        self.sync.anim.is_some()
    }

    /// Frames the running move has drawn.
    pub fn animation_frames(&self) -> u64 {
        self.sync.anim.as_ref().map_or(0, |a| a.tick)
    }

    /// Frames the whole graph on the next frame.
    pub fn request_frame_all(&mut self) {
        self.sync.frame_all = true;
    }

    /// Frames these nodes on the next frame that knows the layout (a Problems entry was clicked).
    pub fn request_frame_nodes(&mut self, nodes: Vec<String>) {
        self.sync.frame_nodes = Some(nodes);
    }

    /// Drops a pending [`request_frame_all`](Self::request_frame_all) (a graph opened for the
    /// first time asks for one; a test or a script that sets the view itself cancels it).
    pub fn cancel_frame_all(&mut self) {
        self.sync.frame_all = false;
    }

    /// Sets the view.
    pub fn set_view(&mut self, zoom: f32, offset: Vec2) {
        self.zoom = zoom.clamp(geom::MIN_ZOOM, self.max_zoom);
        self.offset = offset;
    }

    /// A canvas point in view coordinates.
    pub fn to_view(&self, p: Vec2) -> Vec2 {
        geom::to_view(p, self.zoom, self.offset)
    }

    /// A view point in canvas coordinates.
    pub fn to_canvas(&self, p: Vec2) -> Vec2 {
        geom::to_canvas(p, self.zoom, self.offset)
    }

    /// The box of node `id`.
    pub fn node_box(&self, id: &str) -> Option<&NodeBox> {
        self.boxes.iter().find(|b| b.id == id)
    }

    /// The position of the output port `port` of node `id`, in view coordinates.
    pub fn output_view(&self, id: &str, port: &str) -> Option<Vec2> {
        let b = self.node_box(id)?;
        let i = b.outputs.iter().position(|p| p.name == port)?;
        Some(self.to_view(b.output_at(i, self.collapsed())))
    }

    /// The position of the input port `port` of node `id`, in view coordinates.
    pub fn input_view(&self, id: &str, port: &str) -> Option<Vec2> {
        let b = self.node_box(id)?;
        let i = b.inputs.iter().position(|p| p.name == port)?;
        Some(self.to_view(b.input_at(i, self.collapsed())))
    }

    /// The center of node `id`'s title bar, in view coordinates.
    pub fn title_view(&self, id: &str) -> Option<Vec2> {
        let b = self.node_box(id)?;
        Some(self.to_view(b.pos + Vec2::new(geom::NODE_W * 0.5, geom::HEADER_H * 0.5)))
    }
}

/// The entities of a canvas.
#[derive(Clone, Copy, Debug)]
pub struct NodeCanvasIds {
    /// The viewport (the node that has the [`NodeCanvas`]).
    pub viewport: Entity,
    /// The node the transform is on.
    pub canvas: Entity,
    /// The palette.
    pub palette: Entity,
}

/// A port of a node: its glyph (a child of the node's box).
#[derive(Component, Clone, Debug)]
pub struct PortDot {
    /// The node.
    pub node: String,
    /// The port.
    pub port: String,
    /// An input (`false`: an output).
    pub input: bool,
    /// The color it has at rest.
    pub rest: Color,
    /// Its shape, by type (§4.2).
    pub shape: PortShape,
    /// It is a ring: its color is on its border, not its fill.
    pub ring: bool,
}

/// The row of an input port inside a node box: the slot G6 puts the node's controls in (a number
/// input for a constant, a swatch for a color).
#[derive(Component, Clone, Debug)]
pub struct PortRow {
    /// The node.
    pub node: String,
    /// The port.
    pub port: String,
}

/// A node box (the entity the canvas spawned for a node).
#[derive(Component, Clone, Debug)]
pub struct NodeView {
    /// The node's id.
    pub id: String,
}

/// A wire (the `UiMaterial` node of one connection).
#[derive(Component, Clone, Debug)]
pub struct WireView {
    /// The input it ends at.
    pub to: Target,
}

/// Spawns a canvas as a child of `parent`: a viewport that clips, the dot grid, the zero-size node
/// the pan and zoom transform is on, the marquee and the palette (closed).
pub fn spawn_node_canvas(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
) -> NodeCanvasIds {
    use bevy::feathers::tokens;

    use super::style::bg;
    let viewport = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                min_height: Val::Px(0.0),
                overflow: Overflow::clip(),
                ..default()
            },
            bg(tokens::SUBPANE_BODY_BG),
            ChildOf(parent),
            Name::new("prism_inspector: node canvas"),
        ))
        .observe(gesture::on_press)
        .observe(gesture::on_drag_start)
        .observe(gesture::on_drag)
        .observe(gesture::on_drag_end)
        .observe(gesture::on_click)
        .observe(gesture::on_scroll)
        .observe(gesture::on_move)
        .id();
    let grid = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(viewport),
            Name::new("prism_inspector: canvas grid"),
        ))
        .id();
    let canvas = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Px(0.0),
                height: Val::Px(0.0),
                ..default()
            },
            UiTransform::IDENTITY,
            Pickable::IGNORE,
            ChildOf(viewport),
            Name::new("prism_inspector: canvas"),
        ))
        .id();
    let marquee = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(fonts.color(&token::MARQUEE_FILL)),
            BorderColor::all(fonts.color(&token::MARQUEE_BORDER)),
            Pickable::IGNORE,
            // Above the grid, the canvas and the wires (a sibling's local index).
            ZIndex(5),
            ChildOf(viewport),
            Name::new("prism_inspector: marquee"),
        ))
        .id();
    let palette = palette::spawn(commands, fonts, viewport);
    let overlays = overlays::spawn(commands, fonts, viewport);
    commands.entity(viewport).insert(NodeCanvas {
        zoom: 1.0,
        offset: Vec2::new(40.0, 40.0),
        max_zoom: 2.0,
        size: Vec2::new(800.0, 600.0),
        active: false,
        read_only: false,
        min_fit_zoom: 0.0,
        gesture: Gesture::Idle,
        pointer: Vec2::ZERO,
        canvas,
        grid,
        marquee,
        palette,
        path: None,
        boxes: Vec::new(),
        wire_list: Vec::new(),
        groups: Vec::new(),
        comments: Vec::new(),
        hover: Hover::None,
        hot_hover: None,
        folds: HashMap::new(),
        motion: Motion::default(),
        minimap: minimap::MinimapState::default(),
        guides: Vec::new(),
        cut: Vec::new(),
        cut_hits: BTreeSet::new(),
        flow_all: false,
        more: Default::default(),
        key_map: keymap::KeyMap::Prism,
        tidy_request: None,
        straighten_request: false,
        rename_request: None,
        docs_request: None,
        shortcuts_open: false,
        enter_request: None,
        docs_card: None,
        docs_shown: false,
        docs_close: false,
        overlays: Some(overlays),
        press: None,
        dragged: false,
        space: None,
        sync: sync::SyncState::default(),
        menu_target: None,
    });
    NodeCanvasIds {
        viewport,
        canvas,
        palette,
    }
}

/// Registers the canvas's systems (called by `InspectorWidgetsPlugin`).
pub(crate) fn build(app: &mut App) {
    use bevy::ui::UiSystems;
    // The widget works without the inspector's model (the widget tests add only the widgets
    // plugin): an empty editor, and the command message it sends.
    app.init_resource::<prism_inspector_core::graph::GraphEditor>()
        .init_resource::<prism_inspector_core::graph::GraphPreviews>()
        .init_resource::<views::CanvasViews>()
        .init_resource::<ReadOnlyGraph>()
        .add_message::<prism_inspector_core::graph::NodesPanelCommand>()
        .add_message::<prism_inspector_core::graph::PreviewCommand>()
        .add_message::<ReadOnlyPicked>()
        .add_message::<prism_inspector_core::InspectorCommand>()
        .add_systems(
            PostUpdate,
            (
                sync::sync_canvas,
                sync::report_previews,
                node::shimmer,
                sync::sync_overlays,
                minimap::sync_minimap,
                hover::sync_tooltip,
                palette::sync_palette,
                overlays::sync_overlays_cards,
                controls::sync_controls,
            )
                .chain()
                .before(UiSystems::Prepare),
        )
        .add_systems(
            Update,
            (
                sync_key_map,
                gesture::canvas_keys,
                read_only_keys,
                gesture::canvas_requests,
                gesture::pinch,
                palette::palette_keys,
                overlays::rename_keys,
                overlays::card_keys,
                views::animate_view.run_if(views::moving),
            )
                .chain(),
        )
        .add_observer(hover::on_menu_chosen);
}

/// Copies the key map setting to the canvases (the widgets work without the prefs resource).
pub(crate) fn sync_key_map(
    prefs: Option<Res<crate::theme::UiPrefs>>,
    mut canvases: Query<&mut NodeCanvas>,
) {
    let Some(prefs) = prefs else { return };
    let map = keymap::KeyMap::parse(&prefs.key_map);
    for mut c in &mut canvases {
        if c.key_map != map {
            c.key_map = map;
        }
    }
}

/// The color the canvas draws a type's wires and ports with (`port.*` tokens).
pub fn type_color(theme: &PrismTheme, ty: Option<Ty>) -> Color {
    use prism_nodes::Scalar;
    theme.color(match ty {
        None => token::PORT_UNKNOWN,
        Some(Ty::Color) => token::PORT_VEC4,
        Some(Ty::Scalar(Scalar::F32)) => token::PORT_F32,
        Some(Ty::Scalar(Scalar::Bool) | Ty::Vec(_, Scalar::Bool)) => token::PORT_BOOL,
        Some(Ty::Scalar(_) | Ty::Vec(_, Scalar::I32 | Scalar::U32)) => token::PORT_INT,
        Some(Ty::Vec(2, _)) => token::PORT_VEC2,
        Some(Ty::Vec(3, _)) => token::PORT_VEC3,
        Some(Ty::Vec(..)) => token::PORT_VEC4,
        Some(Ty::Mat(_)) => token::PORT_MAT,
        Some(Ty::Texture(_)) => token::PORT_TEXTURE,
    })
}

/// The keys of a read-only canvas: `F` and `Home` frame the whole graph, `+`, `-` and `0` zoom
/// around the center, the arrows pan (`Shift`: 256 px). Not while a text field has the focus.
pub(crate) fn read_only_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    focus: Option<Res<bevy::input_focus::InputFocus>>,
    editable: Query<(), With<bevy::text::EditableText>>,
    theme: Option<Res<PrismTheme>>,
    mut canvases: Query<&mut NodeCanvas>,
) {
    let Some(keys) = keys else { return };
    if focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|e| editable.contains(e))
    {
        return;
    }
    let reduce = theme.as_ref().is_some_and(|t| t.reduce_motion);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    for mut c in &mut canvases {
        if !c.read_only || !c.active {
            continue;
        }
        if keys.just_pressed(KeyCode::KeyF) || keys.just_pressed(KeyCode::Home) {
            c.request_frame_all();
        }
        let center = c.size * 0.5;
        let zoom_by = |c: &mut NodeCanvas, factor: f32| {
            let base = c.motion.zoom_to.map_or(c.zoom, |(t, _)| t);
            let target = (base * factor).clamp(geom::MIN_ZOOM, c.max_zoom);
            if reduce {
                let (z, o) =
                    geom::zoom_about(c.zoom, c.offset, target / c.zoom, center, c.max_zoom);
                c.zoom = z;
                c.offset = o;
            } else {
                c.motion.zoom_to = Some((target, center));
            }
        };
        if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
            zoom_by(&mut c, 1.25);
        }
        if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
            zoom_by(&mut c, 0.8);
        }
        if keys.just_pressed(KeyCode::Digit0) || keys.just_pressed(KeyCode::Numpad0) {
            let z = c.zoom;
            zoom_by(&mut c, 1.0 / z);
        }
        let step = if shift { 256.0 } else { 64.0 };
        for (key, dir) in [
            (KeyCode::ArrowLeft, Vec2::X),
            (KeyCode::ArrowRight, -Vec2::X),
            (KeyCode::ArrowUp, Vec2::Y),
            (KeyCode::ArrowDown, -Vec2::Y),
        ] {
            if keys.just_pressed(key) {
                c.motion.stop();
                c.offset += dir * step;
            }
        }
    }
}
