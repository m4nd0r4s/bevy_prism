//! The palette: search and add (session G5, prism-c9z.39, c9z.46). A `FeathersTextInput` over a
//! [`virtual_table`](crate::widgets::virtual_table) (only the visible rows exist, so the whole
//! library is fine: a few hundred entries today, any number tomorrow).
//!
//! It opens with Space or a right click on empty canvas, or from a wire dropped on empty canvas
//! (the list is then filtered to the nodes that have an input the wire's type fits, and the node
//! picked is connected). Typing filters by fuzzy match over name, category and keywords; the arrows
//! move, `Enter` adds, `Esc` closes. The entries are `prism_nodes::edit::palette_items`: the
//! compiler's intrinsics, the library's `@node` functions, the subgraphs and light graphs of the
//! asset roots, the graph's own properties and the constants (with the Color swatch). **Refresh**
//! sends `RescanNodeRoots` (a `.wesl` created after startup in a node root) and rescans the
//! `.pgraph` files; the list follows the library's generation without polling the files.

use bevy::feathers::theme::{ThemeBorderColor, UiTheme};
use bevy::feathers::tokens;
use bevy::input::keyboard::KeyCode;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;
use prism_asset::{NodeLibrary, RescanNodeRoots};
use prism_inspector_core::graph::{
    GraphEditor, NodesPanelCommand, PgraphIndex, RescanPgraph, Source, edit_env,
};
use prism_nodes::Ty;
use prism_nodes::edit::{PaletteItem, search, short_ty};

use super::NodeCanvas;
use crate::theme::{default_color, token};
use crate::widgets::controls::{button, text_input};
use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};
use crate::widgets::virtual_table::{
    RowActivated, TableRow, VirtualTable, VirtualTableData, spawn_virtual_table,
};

/// Width of the palette (px).
pub const WIDTH: f32 = 340.0;
/// Rows the list shows.
pub const ROWS: usize = 10;
/// Height of the palette (px), for placing it inside the viewport.
const HEIGHT: f32 = 14.0 + 26.0 + 34.0 + (ROWS as f32 + 1.0) * 20.0 + 8.0;

/// Asks the palette to open.
#[derive(Clone, Debug)]
pub struct PaletteRequest {
    /// Where a node picked goes (canvas units).
    pub at: Vec2,
    /// Where the palette appears (view coordinates).
    pub view: Vec2,
    /// The output a wire was dropped from: the node picked is connected to it.
    pub from: Option<Source>,
    /// The type that wire carries (the list keeps the nodes that take it).
    pub ty: Option<Ty>,
}

/// The palette (a component of its root node).
#[derive(Component)]
pub struct Palette {
    /// Shown.
    pub open: bool,
    /// Set by the canvas to open it; the palette system takes it.
    pub request: Option<PaletteRequest>,
    /// The request being served.
    pub current: Option<PaletteRequest>,
    /// The entries (built when it opens, from the open graph).
    pub items: Vec<PaletteItem>,
    /// The entries that match, best first (indices into `items`).
    pub hits: Vec<usize>,
    /// The highlighted hit.
    pub selected: usize,
    /// The text last searched.
    pub query: String,
    /// The text input.
    pub input: Entity,
    /// The list.
    pub table: Entity,
    /// The line above the input.
    pub title: Entity,
    /// The library and index generations the entries were built from.
    built: (u64, u64),
    /// What the list shows now: `(selected, first row, hits)`.
    shown: Option<(usize, u64, usize)>,
    /// The highlighted row must be scrolled into view (set by the keys, a new query and opening:
    /// a wheel or trackpad scroll moves the window on its own and must not be undone, prism-az1.80).
    ensure: bool,
}

impl Palette {
    /// The entry highlighted.
    pub fn picked(&self) -> Option<&PaletteItem> {
        self.hits.get(self.selected).map(|&i| &self.items[i])
    }

    /// Asks the palette to open (what the canvas does).
    pub fn open_at(&mut self, req: PaletteRequest) {
        self.request = Some(req);
    }
}

pub(super) fn spawn(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity) -> Entity {
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(20.0),
                top: Val::Px(20.0),
                width: Val::Px(WIDTH),
                padding: UiRect::all(Val::Px(6.0)),
                display: Display::None,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..column(4.0)
            },
            bg(tokens::WINDOW_BG),
            ThemeBorderColor(token::OVERLAY_BORDER),
            // Global, between the overlay (900) and the inspector (1000): below 900 it would be
            // drawn under the overlay's own background.
            GlobalZIndex(crate::theme::layer::QUICK_ADD),
            ChildOf(parent),
            Name::new("prism_inspector: palette"),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                justify_content: JustifyContent::SpaceBetween,
                ..row(6.0)
            },
            ChildOf(root),
        ))
        .id();
    let title = commands
        .spawn((text(fonts, "Add node", TextStyle::Header), ChildOf(head)))
        .id();
    button(commands, head, "Refresh", false).observe(
        |_: On<Activate>,
         mut nodes: MessageWriter<RescanNodeRoots>,
         mut files: MessageWriter<RescanPgraph>| {
            // The node roots (a new `.wesl`) and the `.pgraph` files (a new subgraph): the list
            // follows when the library and the index change.
            nodes.write(RescanNodeRoots);
            files.write(RescanPgraph);
        },
    );
    let input = text_input(commands, root, "");
    let table = spawn_virtual_table(
        commands,
        fonts,
        root,
        &["node", "category"],
        &[220.0],
        0,
        ROWS,
    );
    commands.entity(table).observe(
        |ev: On<RowActivated>,
         mut palettes: Query<&mut Palette>,
         mut out: MessageWriter<NodesPanelCommand>| {
            for mut p in &mut palettes {
                if p.table == ev.entity {
                    p.selected = ev.row as usize;
                    confirm(&mut p, &mut out);
                }
            }
        },
    );
    commands.entity(root).insert(Palette {
        open: false,
        request: None,
        current: None,
        items: Vec::new(),
        hits: Vec::new(),
        selected: 0,
        query: String::new(),
        input,
        table,
        title,
        built: (0, 0),
        shown: None,
        ensure: true,
    });
    crate::widgets::spawn_virtual_scrollbar(commands, fonts, table, true);
    root
}

/// Adds the highlighted entry where the palette was opened, and closes it.
fn confirm(p: &mut Palette, out: &mut MessageWriter<NodesPanelCommand>) {
    let Some(item) = p.picked() else { return };
    let Some(req) = p.current.clone() else { return };
    out.write(NodesPanelCommand::AddNode {
        key: item.key.clone(),
        at: (req.at.x, req.at.y),
        from: req.from,
    });
    p.open = false;
}

/// Opens, filters and draws the palette.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_palette(
    mut commands: Commands,
    editor: Res<GraphEditor>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    theme: Option<Res<UiTheme>>,
    mut focus: Option<ResMut<InputFocus>>,
    canvases: Query<&NodeCanvas>,
    mut palettes: Query<(&mut Palette, &mut Node, &ChildOf)>,
    mut inputs: Query<&mut EditableText>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    mut texts: Query<&mut Text>,
    rows: Query<(Entity, &TableRow)>,
) {
    for (mut p, mut node, parent) in &mut palettes {
        let size = canvases
            .get(parent.parent())
            .map_or(Vec2::new(800.0, 600.0), |c| c.size);
        let gens = (
            library.as_ref().map_or(0, |l| l.generation()),
            index.as_ref().map_or(0, |i| i.generation),
        );
        let default_index = PgraphIndex::default();
        let build = |editor: &GraphEditor| {
            let session = editor.current()?;
            let env = edit_env(
                editor,
                index.as_deref().unwrap_or(&default_index),
                library.as_deref(),
            );
            Some(session.palette(&env))
        };
        if let Some(req) = p.request.take()
            && let Some(items) = build(&editor)
        {
            p.items = items;
            p.built = gens;
            p.query = String::new();
            p.selected = 0;
            p.open = true;
            p.hits = search(&p.items, "", req.ty);
            if let Ok(mut t) = inputs.get_mut(p.input) {
                t.editor_mut().set_text("");
            }
            if let Some(f) = focus.as_mut() {
                f.set(p.input, FocusCause::Navigated);
            }
            node.left = Val::Px(req.view.x.clamp(8.0, (size.x - WIDTH - 8.0).max(8.0)));
            node.top = Val::Px(req.view.y.clamp(8.0, (size.y - HEIGHT - 8.0).max(8.0)));
            if let Ok(mut t) = texts.get_mut(p.title) {
                t.0 = match req.ty {
                    Some(t) => format!("Add a node that takes a {}", short_ty(t)),
                    None => "Add node".to_string(),
                };
            }
            p.current = Some(req);
            p.shown = None;
            p.ensure = true;
        }
        let want = if p.open { Display::Flex } else { Display::None };
        if node.display != want {
            node.display = want;
        }
        if !p.open {
            continue;
        }
        // The library or the files changed under it (Refresh, a hot reload): rebuild the entries.
        if p.built != gens
            && let Some(items) = build(&editor)
        {
            p.items = items;
            p.built = gens;
            p.query = "\u{0}".into();
        }
        let q = inputs
            .get(p.input)
            .map(|t| t.value().to_string())
            .unwrap_or_default();
        if q != p.query {
            p.query = q;
            let ty = p.current.as_ref().and_then(|r| r.ty);
            p.hits = search(&p.items, &p.query, ty);
            p.selected = 0;
            p.shown = None;
            p.ensure = true;
            // A new search starts at the top.
            if let Ok((mut t, _)) = tables.get_mut(p.table) {
                t.first = 0;
            }
        }
        // Keep the highlighted row in the window, and draw it.
        let Ok((mut t, mut data)) = tables.get_mut(p.table) else {
            continue;
        };
        let n = p.hits.len() as u64;
        if t.rows != n {
            t.rows = n;
        }
        let sel = p.selected as u64;
        if p.ensure {
            p.ensure = false;
            if sel < t.first {
                t.first = sel;
            } else if sel >= t.first + t.visible as u64 {
                t.first = sel + 1 - t.visible as u64;
            }
        }
        t.first = t.first.min(t.max_first());
        let key = (p.selected, t.first, p.hits.len());
        if p.shown == Some(key) {
            continue;
        }
        p.shown = Some(key);
        let w = t.window();
        let cells: Vec<Vec<String>> = (w.start..w.end)
            .map(|i| {
                let it = &p.items[p.hits[i as usize]];
                vec![
                    if it.deprecated {
                        format!("{} (deprecated)", it.title)
                    } else {
                        it.title.clone()
                    },
                    it.category.clone(),
                ]
            })
            .collect();
        let new = VirtualTableData {
            first: w.start,
            cells,
        };
        if *data != new {
            *data = new;
        }
        let color = |token: &bevy::feathers::theme::ThemeToken, fallback: Color| {
            theme.as_ref().map_or(fallback, |t| t.color(token))
        };
        let (accent, group) = (
            color(
                &tokens::BUTTON_PRIMARY_BG,
                default_color(&token::ACCENT_GRAPH),
            ),
            color(&tokens::GROUP_BG, default_color(&token::SURFACE_HIGH)),
        );
        for (e, r) in &rows {
            if r.table != p.table {
                continue;
            }
            let abs = t.first + r.slot as u64;
            let c = if abs == sel {
                accent
            } else if r.slot % 2 == 1 {
                group
            } else {
                Color::NONE
            };
            commands.entity(e).try_insert(BackgroundColor(c));
        }
    }
}

/// Arrow keys, `Enter` and `Esc` while the palette is open (the text input keeps Up and Down for
/// itself, so they are read from the keyboard state, not from the focused input).
pub(crate) fn palette_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut focus: Option<ResMut<InputFocus>>,
) {
    let Some(keys) = keys else { return };
    for mut p in &mut palettes {
        if !p.open {
            continue;
        }
        let n = p.hits.len();
        if keys.just_pressed(KeyCode::ArrowDown) && n > 0 {
            p.selected = (p.selected + 1).min(n - 1);
            p.ensure = true;
        }
        if keys.just_pressed(KeyCode::ArrowUp) {
            p.selected = p.selected.saturating_sub(1);
            p.ensure = true;
        }
        if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
            confirm(&mut p, &mut out);
        }
        if keys.just_pressed(KeyCode::Escape) {
            p.open = false;
        }
        if !p.open
            && let Some(f) = focus.as_mut()
        {
            f.clear();
        }
    }
}
