//! Quick-add v2 (proposal §4.5, session U8, prism-az1.10): the popup that adds a node.
//!
//! A 564 by 350 px panel at the pointer: a search field, the category **chips** (`All`, `Recent`,
//! `Favorites`, `Math`, `Color`, `Texture`), the list (best match first, the **synonym** that
//! matched, the input a dropped wire will connect to, the category in its color), a **docs pane**
//! (description, signature with the defaults, "will connect") and a footer of key hints. It opens
//! with `Tab` (or Shift+A in the Blender map), a Space tap, "Add node..." in the context menu, or
//! from a wire dropped on empty canvas (the list is then filtered to the nodes that take the wire's
//! type and says which input each one connects). The entries are
//! `prism_nodes::edit::palette_items` ranked by [`prism_nodes::quick`]; typing `0.5`, `1,0,0`,
//! `#ff8800` or `*` makes the first row a constant or an operator.
//!
//! **Entity budget** (§7.1: at most 150): the rows are a pool of [`SLOTS`] slots whose texts are
//! rewritten when the list changes, never spawned and despawned (a node spawned in a frame is drawn
//! one frame later, which would blink the list on every key).
//!
//! | Key | Does |
//! |---|---|
//! | Up, Down | move the highlight; `Ctrl` + Up, Down jump to the next category |
//! | Enter | add the highlighted entry, connect it to the wire's output, close |
//! | Shift + Enter | add it and keep the popup open (the next node goes to the right of it) |
//! | Tab | complete the query to the highlighted name |
//! | Left, Right | switch chip while the field is empty |
//! | Ctrl + D | star or unstar the highlighted entry |
//! | F1 | the full documentation of the highlighted entry |
//! | Esc | close |

use bevy::feathers::tokens;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseScrollUnit;
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::events::{PointerClick, PointerDrag, PointerMove, PointerPress, PointerScroll};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle, Underline, UnderlineColor};
use bevy::ui_widgets::TextInput;
use prism_asset::NodeLibrary;
use prism_inspector_core::graph::{GraphEditor, NodesPanelCommand, PgraphIndex, Source, edit_env};
use prism_nodes::Ty;
use prism_nodes::edit::{Accepts, Item, PaletteItem, short_ty};
use prism_nodes::quick::{self, CHIPS, Filter, Hit, Typed, Usage};

use super::node::{self, Category};
use super::{NodeCanvas, type_color};
use crate::fonts::Icon;
use crate::theme::{PrismTheme, TextRole, UiPrefs, token};
use crate::widgets::style::InspectorFonts;

/// Width of the popup (px).
pub const WIDTH: f32 = 564.0;
/// Height of the popup (px).
pub const HEIGHT: f32 = 350.0;
/// Slots of the list (a header takes one).
pub const SLOTS: usize = 8;
/// Height of an entry's row.
const ROW_H: f32 = 30.0;
/// Height of a section header's row.
const HEAD_H: f32 = 22.0;
/// Width of the list (the docs pane takes the rest).
const LIST_W: f32 = 326.0;
/// Signature rows the docs pane has.
const SIG_ROWS: usize = 6;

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

/// What a row of the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// The node a typed number or operator makes (always first).
    Typed,
    /// A palette entry: the index into [`Palette::rows`].
    Item(usize),
}

/// A line of the list: a section header or an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// A section header (`BEST MATCH`).
    Head(String),
    /// An entry: the index into [`Palette::entries`].
    Entry(usize),
}

/// The pooled entities of one slot of the list.
#[derive(Clone, Copy, Debug)]
struct SlotUi {
    root: Entity,
    icon_box: Entity,
    glyph: Entity,
    seg: [Entity; 3],
    syn: Entity,
    tag: Entity,
    tag_text: Entity,
    cat: Entity,
}

/// The pooled entities of one signature row of the docs pane.
#[derive(Clone, Copy, Debug)]
struct SigUi {
    row: Entity,
    dot: Entity,
    name: Entity,
    note: Entity,
    ty: Entity,
}

/// Every entity the popup updates.
#[derive(Clone, Debug)]
struct PaletteUi {
    chips: Vec<(Entity, Entity)>,
    from_row: Entity,
    from_text: Entity,
    slots: Vec<SlotUi>,
    track: Entity,
    thumb: Entity,
    doc_title: Entity,
    doc_chip: Entity,
    doc_chip_text: Entity,
    doc_desc: Entity,
    sigs: Vec<SigUi>,
    doc_outs: Entity,
    doc_hint: Entity,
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
    /// The highlighted entry: an index into [`entries`](Self::entries).
    pub selected: usize,
    /// The text last searched.
    pub query: String,
    /// The text input.
    pub input: Entity,
    /// The list.
    pub table: Entity,
    /// The line that says what the popup was opened from.
    pub title: Entity,
    /// The chip: an index into [`CHIPS`].
    pub chip: usize,
    /// The ranked rows (what [`quick::rank`] returned).
    pub rows: Vec<Hit>,
    /// What a typed query makes (a number, a vector, a color, an operator).
    pub typed: Option<Typed>,
    /// The selectable entries, in order: the typed one, then the rows.
    pub entries: Vec<EntryKind>,
    /// The lines of the list: section headers and entries.
    pub lines: Vec<Line>,
    /// The first line shown.
    pub first: usize,
    /// What the user added and starred (copied from `UiPrefs` when the popup opens).
    pub usage: Usage,
    /// The categories of the items (their color token, icon and name), parallel to `items`.
    cats: Vec<Category>,
    /// The root node.
    root: Entity,
    ui: PaletteUi,
    /// The library and index generations the entries were built from.
    built: (u64, u64),
    /// What the list shows now.
    shown: Option<u64>,
    /// The highlighted entry must be scrolled into view (set by the keys, a new query and opening:
    /// a wheel or trackpad scroll moves the window on its own and must not be undone, prism-az1.80).
    ensure: bool,
    /// Pixels of a trackpad scroll not yet worth a line.
    pixels: f32,
    /// A node added with Shift+Enter: where the next one goes.
    stay_at: Option<Vec2>,
    /// Where along the scrollbar the press landed (0 to 1).
    bar_grab: f32,
}

impl Palette {
    /// The entry highlighted (a palette entry; `None` on the typed one).
    pub fn picked(&self) -> Option<&PaletteItem> {
        match self.entries.get(self.selected)? {
            EntryKind::Item(r) => self.rows.get(*r).map(|h| &self.items[h.index]),
            EntryKind::Typed => None,
        }
    }

    /// The row highlighted (its synonym, the input it connects).
    pub fn picked_hit(&self) -> Option<&Hit> {
        match self.entries.get(self.selected)? {
            EntryKind::Item(r) => self.rows.get(*r),
            EntryKind::Typed => None,
        }
    }

    /// Asks the palette to open (what the canvas does).
    pub fn open_at(&mut self, req: PaletteRequest) {
        self.request = Some(req);
    }

    /// The scrollbar's track and thumb.
    pub fn scrollbar(&self) -> (Entity, Entity) {
        (self.ui.track, self.ui.thumb)
    }

    /// The popup's root node.
    pub fn root(&self) -> Entity {
        self.root
    }

    /// The lines the list can show at once.
    pub fn visible(&self) -> usize {
        SLOTS
    }

    /// The chip's name.
    pub fn chip_name(&self) -> &'static str {
        CHIPS[self.chip.min(CHIPS.len() - 1)]
    }

    /// How many entities the popup is made of (the root and everything under it).
    pub fn entity_count(&self) -> usize {
        // Counted by the spawn: the slots, chips and docs rows are pools.
        1 + 5
            + self.ui.chips.len() * 2
            + 2
            + 3
            + self.ui.slots.len() * 9
            + 2
            + 5
            + self.ui.sigs.len() * 5
            + 3
            + 12
    }

    fn set_chip(&mut self, i: usize) {
        if self.chip != i {
            self.chip = i;
            self.query = "\u{0}".into();
        }
    }
}

/// A text entity with the theme's font for `role`.
fn label(theme: &PrismTheme, s: &str, role: TextRole, color: Color) -> impl Bundle {
    (
        Text::new(s.to_string()),
        theme.text_fixed(role),
        TextColor(color),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        Pickable::IGNORE,
    )
}

pub(super) fn spawn(commands: &mut Commands, theme: &InspectorFonts, parent: Entity) -> Entity {
    let t = theme;
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(20.0),
                top: Val::Px(20.0),
                width: Val::Px(WIDTH),
                height: Val::Px(HEIGHT),
                display: Display::None,
                flex_direction: FlexDirection::Column,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(12.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(t.color(token::SURFACE_FLOAT)),
            BorderColor::all(t.color(token::BORDER_STRONG)),
            BoxShadow::new(
                t.color_a(&token::SHADOW_MODAL, 0.9),
                Val::Px(0.0),
                Val::Px(16.0),
                Val::Px(0.0),
                Val::Px(48.0),
            ),
            // Global, between the overlay (900) and the inspector (1000): below 900 it would be
            // drawn under the overlay's own background.
            GlobalZIndex(crate::theme::layer::QUICK_ADD),
            // Tab stays in the field (the key completes the name).
            TabGroup::modal(),
            ChildOf(parent),
            Name::new("prism_inspector: quick-add"),
        ))
        .id();
    // The search row.
    let search_row = commands
        .spawn((
            Node {
                height: Val::Px(42.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(9.0),
                padding: UiRect::horizontal(Val::Px(14.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(t.color(token::BORDER_DEFAULT)),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        t.fonts
            .icon_text(Icon::Search, 16.0, t.color(token::TEXT_TERTIARY)),
        Pickable::IGNORE,
        ChildOf(search_row),
    ));
    let input = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                ..default()
            },
            TextInput,
            EditableText {
                visible_lines: Some(1.0),
                ..EditableText::new("")
            },
            TabIndex(0),
            t.text_fixed(TextRole::Title),
            TextColor(t.color(token::TEXT_PRIMARY)),
            TextCursorStyle {
                color: t.color(token::ACCENT_GRAPH),
                selection_color: t.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            ChildOf(search_row),
            Name::new("quick-add field"),
        ))
        .id();
    let tab_pill = commands
        .spawn((kbd_pill(t), ChildOf(search_row), Pickable::IGNORE))
        .id();
    commands.spawn((
        label(
            t,
            "Tab",
            TextRole::MonoSmall,
            t.color(token::TEXT_SECONDARY),
        ),
        ChildOf(tab_pill),
    ));

    // The chips and what the popup was opened from.
    let chip_row = commands
        .spawn((
            Node {
                height: Val::Px(36.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::horizontal(Val::Px(14.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(t.color(token::BORDER_SUBTLE)),
            ChildOf(root),
        ))
        .id();
    let mut chips = Vec::new();
    for (i, name) in CHIPS.iter().enumerate() {
        let chip = commands
            .spawn((
                Node {
                    height: Val::Px(20.0),
                    padding: UiRect::horizontal(Val::Px(8.0)),
                    align_items: AlignItems::Center,
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(10.0)),
                    ..default()
                },
                BackgroundColor(t.color(token::SURFACE_HIGH)),
                BorderColor::all(t.color(token::BORDER_SUBTLE)),
                ChipButton(i),
                Pickable::default(),
                ChildOf(chip_row),
            ))
            .observe(on_chip_click)
            .id();
        let text = commands
            .spawn((
                label(
                    t,
                    if *name == "Favorites" {
                        "\u{2606} Favorites"
                    } else {
                        name
                    },
                    TextRole::CaptionStrong,
                    t.color(token::TEXT_SECONDARY),
                ),
                ChildOf(chip),
            ))
            .id();
        chips.push((chip, text));
    }
    let from_row = commands
        .spawn((
            Node {
                margin: UiRect::left(Val::Auto),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                display: Display::None,
                ..default()
            },
            ChildOf(chip_row),
        ))
        .id();
    commands.spawn((
        t.fonts
            .icon_text(Icon::Link, 12.0, t.color(token::TEXT_TERTIARY)),
        ChildOf(from_row),
    ));
    let from_text = commands
        .spawn((
            label(t, "", TextRole::Caption, t.color(token::TEXT_TERTIARY)),
            ChildOf(from_row),
        ))
        .id();

    // The body: the list, its scrollbar and the docs pane.
    let body = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let list = commands
        .spawn((
            Node {
                width: Val::Px(LIST_W),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(6.0)),
                border: UiRect::right(Val::Px(1.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BorderColor::all(t.color(token::BORDER_SUBTLE)),
            Pickable::default(),
            ChildOf(body),
            Name::new("quick-add list"),
        ))
        .observe(on_scroll)
        .id();
    let mut slots = Vec::new();
    for i in 0..SLOTS {
        let slot_root = commands
            .spawn((
                Node {
                    height: Val::Px(ROW_H),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(9.0),
                    padding: UiRect::horizontal(Val::Px(8.0)),
                    border_radius: BorderRadius::all(Val::Px(6.0)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                SlotRow(i),
                Pickable::default(),
                ChildOf(list),
            ))
            .observe(on_row_move)
            .observe(on_row_click)
            .id();
        let icon_box = commands
            .spawn((
                Node {
                    width: Val::Px(20.0),
                    height: Val::Px(20.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    ..default()
                },
                BackgroundColor(t.color(token::SURFACE_HIGH)),
                Pickable::IGNORE,
                ChildOf(slot_root),
            ))
            .id();
        let glyph = commands
            .spawn((
                t.fonts
                    .icon_text(Icon::Sliders, 12.0, t.color(token::TEXT_SECONDARY)),
                Pickable::IGNORE,
                ChildOf(icon_box),
            ))
            .id();
        let mut seg = [Entity::PLACEHOLDER; 3];
        for (k, s) in seg.iter_mut().enumerate() {
            *s = commands
                .spawn((
                    label(
                        t,
                        "",
                        if k == 1 {
                            TextRole::SmallStrong
                        } else {
                            TextRole::Small
                        },
                        t.color(token::TEXT_SECONDARY),
                    ),
                    ChildOf(slot_root),
                ))
                .id();
        }
        // The three segments of the name sit side by side with no gap.
        let name_box = commands
            .spawn((
                Node {
                    column_gap: Val::Px(0.0),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        // (The segments stay children of the row: with the gap above them, the row's own gap would
        // split a word, so they are re-parented into one box.)
        commands.entity(name_box).insert(ChildOf(slot_root));
        for s in seg {
            commands.entity(s).insert(ChildOf(name_box));
        }
        let syn = commands
            .spawn((
                label(t, "", TextRole::Caption, t.color(token::TEXT_TERTIARY)),
                ChildOf(slot_root),
            ))
            .id();
        let tag = commands
            .spawn((
                Node {
                    padding: UiRect::horizontal(Val::Px(5.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(t.color(token::SURFACE_HIGH)),
                Pickable::IGNORE,
                ChildOf(slot_root),
            ))
            .id();
        let tag_text = commands
            .spawn((
                label(t, "", TextRole::MonoSmall, t.color(token::TEXT_TERTIARY)),
                ChildOf(tag),
            ))
            .id();
        let cat = commands
            .spawn((
                label(t, "", TextRole::Caption, t.color(token::TEXT_SECONDARY)),
                Node {
                    margin: UiRect::left(Val::Auto),
                    ..default()
                },
                ChildOf(slot_root),
            ))
            .id();
        slots.push(SlotUi {
            root: slot_root,
            icon_box,
            glyph,
            seg,
            syn,
            tag,
            tag_text,
            cat,
        });
    }
    // The scrollbar: a thumb in a track along the list's right edge.
    let track = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(2.0),
                top: Val::Px(6.0),
                bottom: Val::Px(6.0),
                width: Val::Px(6.0),
                display: Display::None,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(t.color(tokens::SCROLLBAR_BG)),
            ChildOf(list),
            Name::new("quick-add scrollbar"),
        ))
        .observe(on_bar_press)
        .observe(on_bar_drag)
        .id();
    let thumb = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                height: Val::Px(20.0),
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(t.color(tokens::SCROLLBAR_THUMB)),
            Pickable::IGNORE,
            ChildOf(track),
        ))
        .id();

    // The docs pane.
    let docs = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::axes(Val::Px(16.0), Val::Px(14.0)),
                row_gap: Val::Px(2.0),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(body),
            Name::new("quick-add docs"),
        ))
        .id();
    let title_row = commands
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            ChildOf(docs),
        ))
        .id();
    let doc_title = commands
        .spawn((
            label(t, "", TextRole::Title, t.color(token::TEXT_PRIMARY)),
            ChildOf(title_row),
        ))
        .id();
    let doc_chip = commands
        .spawn((
            Node {
                padding: UiRect::horizontal(Val::Px(7.0)),
                height: Val::Px(18.0),
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(9.0)),
                ..default()
            },
            BackgroundColor(t.color(token::SURFACE_HIGH)),
            ChildOf(title_row),
        ))
        .id();
    let doc_chip_text = commands
        .spawn((
            label(
                t,
                "",
                TextRole::CaptionStrong,
                t.color(token::TEXT_SECONDARY),
            ),
            ChildOf(doc_chip),
        ))
        .id();
    let doc_desc = commands
        .spawn((
            Text::new(""),
            t.text_fixed(TextRole::Small),
            TextColor(t.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            Node {
                margin: UiRect::bottom(Val::Px(8.0)),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(docs),
        ))
        .id();
    let mut sigs = Vec::new();
    for _ in 0..SIG_ROWS {
        let row = commands
            .spawn((
                Node {
                    height: Val::Px(24.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    padding: UiRect::horizontal(Val::Px(6.0)),
                    border: UiRect::top(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BorderColor::all(t.color(token::BORDER_SUBTLE)),
                BackgroundColor(Color::NONE),
                ChildOf(docs),
            ))
            .id();
        let dot = commands
            .spawn((
                Node {
                    width: Val::Px(9.0),
                    height: Val::Px(9.0),
                    border_radius: BorderRadius::all(Val::Px(5.0)),
                    ..default()
                },
                BackgroundColor(t.color(token::PORT_UNKNOWN)),
                ChildOf(row),
            ))
            .id();
        let name = commands
            .spawn((
                label(t, "", TextRole::Small, t.color(token::TEXT_SECONDARY)),
                ChildOf(row),
            ))
            .id();
        let note = commands
            .spawn((
                label(t, "", TextRole::Caption, t.color(token::ACCENT_GRAPH)),
                ChildOf(row),
            ))
            .id();
        let ty = commands
            .spawn((
                label(t, "", TextRole::MonoSmall, t.color(token::TEXT_TERTIARY)),
                Node {
                    margin: UiRect::left(Val::Auto),
                    ..default()
                },
                ChildOf(row),
            ))
            .id();
        sigs.push(SigUi {
            row,
            dot,
            name,
            note,
            ty,
        });
    }
    let doc_outs = commands
        .spawn((
            label(t, "", TextRole::Caption, t.color(token::TEXT_TERTIARY)),
            Node {
                margin: UiRect::top(Val::Px(6.0)),
                ..default()
            },
            ChildOf(docs),
        ))
        .id();
    let doc_hint = commands
        .spawn((
            label(
                t,
                "Open docs  F1",
                TextRole::Caption,
                t.color(token::TEXT_TERTIARY),
            ),
            Node {
                margin: UiRect::top(Val::Px(8.0)),
                ..default()
            },
            ChildOf(docs),
        ))
        .id();

    // The footer.
    let footer = commands
        .spawn((
            Node {
                height: Val::Px(28.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(14.0),
                padding: UiRect::horizontal(Val::Px(14.0)),
                border: UiRect::top(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(t.color(token::BORDER_SUBTLE)),
            ChildOf(root),
        ))
        .id();
    for (key, what) in [
        ("\u{2191}\u{2193}", "navigate"),
        ("\u{23ce}", "add and connect"),
        ("\u{21e7}\u{23ce}", "add and keep open"),
        ("Tab", "complete"),
        ("\u{2606}", "favorite  Ctrl+D"),
    ] {
        let pair = commands
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(5.0),
                    margin: if key == "\u{2606}" {
                        UiRect::left(Val::Auto)
                    } else {
                        UiRect::ZERO
                    },
                    ..default()
                },
                ChildOf(footer),
            ))
            .id();
        let pill = commands
            .spawn((kbd_pill(t), ChildOf(pair), Pickable::IGNORE))
            .id();
        commands.spawn((
            label(t, key, TextRole::MonoSmall, t.color(token::TEXT_SECONDARY)),
            ChildOf(pill),
        ));
        commands.spawn((
            label(t, what, TextRole::Caption, t.color(token::TEXT_TERTIARY)),
            ChildOf(pair),
        ));
    }

    let ui = PaletteUi {
        chips,
        from_row,
        from_text,
        slots,
        track,
        thumb,
        doc_title,
        doc_chip,
        doc_chip_text,
        doc_desc,
        sigs,
        doc_outs,
        doc_hint,
    };
    commands.entity(root).insert(Palette {
        open: false,
        request: None,
        current: None,
        items: Vec::new(),
        hits: Vec::new(),
        selected: 0,
        query: String::new(),
        input,
        table: list,
        title: from_text,
        chip: 0,
        rows: Vec::new(),
        typed: None,
        entries: Vec::new(),
        lines: Vec::new(),
        first: 0,
        usage: Usage::default(),
        cats: Vec::new(),
        root,
        ui,
        built: (0, 0),
        shown: None,
        ensure: true,
        pixels: 0.0,
        stay_at: None,
        bar_grab: 0.0,
    });
    root
}

fn kbd_pill(t: &PrismTheme) -> impl Bundle {
    (
        Node {
            height: Val::Px(16.0),
            padding: UiRect::horizontal(Val::Px(5.0)),
            align_items: AlignItems::Center,
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(4.0)),
            ..default()
        },
        BackgroundColor(t.color(token::KBD_BG)),
        BorderColor::all(t.color(token::BORDER_DEFAULT)),
    )
}

/// A chip of the popup (the index into [`CHIPS`]).
#[derive(Component)]
struct ChipButton(usize);

/// A slot of the list.
#[derive(Component)]
struct SlotRow(usize);

fn on_chip_click(
    ev: On<PointerClick>,
    chips: Query<&ChipButton>,
    mut palettes: Query<&mut Palette>,
) {
    if let Ok(ChipButton(i)) = chips.get(ev.entity) {
        for mut p in &mut palettes {
            if p.open {
                p.set_chip(*i);
            }
        }
    }
}

fn on_row_move(ev: On<PointerMove>, rows: Query<&SlotRow>, mut palettes: Query<&mut Palette>) {
    let Ok(SlotRow(slot)) = rows.get(ev.entity) else {
        return;
    };
    for mut p in &mut palettes {
        if let Some(Line::Entry(e)) = p.lines.get(p.first + slot).cloned()
            && p.selected != e
        {
            p.selected = e;
        }
    }
}

fn on_row_click(
    ev: On<PointerClick>,
    rows: Query<&SlotRow>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut prefs: Option<ResMut<UiPrefs>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
) {
    let Ok(SlotRow(slot)) = rows.get(ev.entity) else {
        return;
    };
    let shift = keys
        .as_ref()
        .is_some_and(|k| k.pressed(KeyCode::ShiftLeft) || k.pressed(KeyCode::ShiftRight));
    for mut p in &mut palettes {
        if !p.open {
            continue;
        }
        if let Some(Line::Entry(e)) = p.lines.get(p.first + slot).cloned() {
            p.selected = e;
            confirm(&mut p, &mut out, prefs.as_deref_mut(), shift);
        }
    }
}

fn on_scroll(mut ev: On<PointerScroll>, mut palettes: Query<&mut Palette>) {
    ev.propagate(false);
    for mut p in &mut palettes {
        if !p.open {
            continue;
        }
        let lines = match ev.unit {
            MouseScrollUnit::Line => -ev.y * 3.0,
            MouseScrollUnit::Pixel => {
                p.pixels -= ev.y;
                let l = (p.pixels / ROW_H).trunc();
                p.pixels -= l * ROW_H;
                l
            }
        };
        let max = p.lines.len().saturating_sub(SLOTS) as i64;
        let first = (p.first as i64 + lines as i64).clamp(0, max.max(0)) as usize;
        p.first = first;
    }
}

fn on_bar_press(ev: On<PointerPress>, mut palettes: Query<&mut Palette>) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let f = ev.hit.position.map_or(0.0, |p| (p.y + 0.5).clamp(0.0, 1.0));
    for mut p in &mut palettes {
        let max = p.lines.len().saturating_sub(SLOTS);
        p.first = (f * max as f32).round() as usize;
        p.bar_grab = f;
    }
}

fn on_bar_drag(
    ev: On<PointerDrag>,
    tracks: Query<&ComputedNode>,
    scale: Option<Res<UiScale>>,
    mut palettes: Query<&mut Palette>,
) {
    let Ok(node) = tracks.get(ev.entity) else {
        return;
    };
    let h = (node.size().y * node.inverse_scale_factor).max(1.0);
    let ui = scale.map_or(1.0, |s| s.0).max(0.01);
    for mut p in &mut palettes {
        let f = (p.bar_grab + ev.distance.y / ui / h).clamp(0.0, 1.0);
        let max = p.lines.len().saturating_sub(SLOTS);
        p.first = (f * max as f32).round() as usize;
    }
}

/// Adds the highlighted entry where the popup was opened and closes it (or, with `keep`, stays).
fn confirm(
    p: &mut Palette,
    out: &mut MessageWriter<NodesPanelCommand>,
    prefs: Option<&mut UiPrefs>,
    keep: bool,
) {
    let Some(req) = p.current.clone() else { return };
    let key = match p.entries.get(p.selected) {
        Some(EntryKind::Typed) => p.typed.as_ref().map(|_| format!("lit:{}", p.query.trim())),
        Some(EntryKind::Item(r)) => p.rows.get(*r).map(|h| p.items[h.index].key.clone()),
        None => None,
    };
    let Some(key) = key else { return };
    let at = p.stay_at.unwrap_or(req.at);
    out.write(NodesPanelCommand::AddNode {
        key: key.clone(),
        at: (at.x, at.y),
        // The wire connects to the first node only, and not to a constant (it has no input).
        from: if p.stay_at.is_some()
            || matches!(
                p.typed.as_ref().map(|t| &t.op),
                Some(prism_nodes::Op::Const(_))
            ) && matches!(p.entries.get(p.selected), Some(EntryKind::Typed))
        {
            None
        } else {
            req.from.clone()
        },
    });
    if !key.starts_with("lit:") {
        p.usage.record(&key);
        if let Some(prefs) = prefs {
            prefs.quick_recent.clone_from(&p.usage.recent);
            prefs.quick_counts.clone_from(&p.usage.counts);
        }
    }
    if keep {
        p.stay_at = Some(at + Vec2::new(super::geom::NODE_W + 40.0, 0.0));
        p.query = "\u{0}".into();
        p.ensure = true;
    } else {
        p.open = false;
    }
}

fn kind_filter<'a>(p: &'a Palette) -> Filter<'a> {
    Filter {
        chip: CHIPS[p.chip.min(CHIPS.len() - 1)],
        accepts: p.current.as_ref().and_then(|r| r.ty),
        produces: None,
    }
}

/// Ranks the entries for the query and chip, and builds the typed entry, the entries and the lines.
fn rebuild_list(p: &mut Palette) {
    let q = p.query.trim().to_string();
    let rows = quick::rank(&p.items, &q, &kind_filter(p), &p.usage);
    p.typed = quick::typed_entry(&q);
    p.hits = rows.iter().map(|h| h.index).collect();
    p.rows = rows;
    let mut entries: Vec<EntryKind> = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    if let Some(t) = &p.typed {
        lines.push(Line::Head("CREATE".into()));
        lines.push(Line::Entry(0));
        entries.push(EntryKind::Typed);
        let _ = t;
    }
    let ty = p.current.as_ref().and_then(|r| r.ty);
    let mut section = String::new();
    for (i, h) in p.rows.iter().enumerate() {
        let head = if q.is_empty() {
            if p.usage.recent.contains(&p.items[h.index].key) && p.chip == 0 {
                "RECENT"
            } else if p.chip == 0 {
                "ALL NODES"
            } else {
                CHIPS[p.chip]
            }
            .to_ascii_uppercase()
        } else if i == 0 && p.typed.is_none() {
            "BEST MATCH".into()
        } else if let Some(t) = ty {
            format!("ALSO TAKES {}", short_ty(t).to_ascii_uppercase())
        } else {
            "MORE MATCHES".into()
        };
        if head != section {
            lines.push(Line::Head(head.clone()));
            section = head;
        }
        lines.push(Line::Entry(entries.len()));
        entries.push(EntryKind::Item(i));
    }
    p.entries = entries;
    p.lines = lines;
    p.selected = 0;
    p.first = 0;
    p.ensure = true;
}

/// The line of entry `e`.
fn line_of(p: &Palette, e: usize) -> usize {
    p.lines
        .iter()
        .position(|l| *l == Line::Entry(e))
        .unwrap_or(0)
}

/// The card the docs pane (and the F1 popup) show for an entry.
pub(crate) struct DocCard {
    /// The title.
    pub title: String,
    /// The category and its color.
    pub category: Category,
    /// The description.
    pub description: String,
    /// The inputs: name, type (for the dot), the type's text, the default's text.
    pub inputs: Vec<(String, Option<Ty>, String, Option<String>)>,
    /// The outputs: name and type text.
    pub outs: Vec<(String, String)>,
}

fn accepts_text(a: Accepts) -> (Option<Ty>, String) {
    match a {
        Accepts::Fixed(t) => (Some(t), short_ty(t)),
        Accepts::Number => (Some(Ty::F32), "number".into()),
        Accepts::Any => (None, "any".into()),
    }
}

/// The card of a palette entry.
pub(crate) fn card_of(item: &PaletteItem, cat: &Category) -> DocCard {
    DocCard {
        title: item.title.clone(),
        category: cat.clone(),
        description: item.description.clone(),
        inputs: item
            .signature
            .iter()
            .map(|s| {
                let (ty, text) = accepts_text(s.accepts);
                (
                    s.name.clone(),
                    ty,
                    text,
                    s.default.as_ref().map(|d| d.wesl()),
                )
            })
            .collect(),
        outs: item
            .outs
            .iter()
            .map(|(n, t)| (n.clone(), t.map_or("any".into(), short_ty)))
            .collect(),
    }
}

/// The op a palette entry makes (its category is found from it).
fn op_of(item: &PaletteItem) -> prism_nodes::Op {
    match &item.item {
        Item::Op(op) => op.clone(),
        Item::Call(p) => prism_nodes::Op::Call(p.clone()),
        Item::Subgraph(p) => prism_nodes::Op::Subgraph(p.clone()),
    }
}

/// Opens, filters and draws the palette.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_palette(
    editor: Res<GraphEditor>,
    index: Option<Res<PgraphIndex>>,
    library: Option<Res<NodeLibrary>>,
    theme: Option<Res<PrismTheme>>,
    prefs: Option<Res<UiPrefs>>,
    mut focus: Option<ResMut<InputFocus>>,
    canvases: Query<&NodeCanvas>,
    mut palettes: Query<(&mut Palette, &ChildOf)>,
    mut inputs: Query<&mut EditableText>,
    mut texts: Query<&mut Text>,
    mut nodes: Query<&mut Node>,
    mut text_colors: Query<&mut TextColor>,
    mut backgrounds: Query<&mut BackgroundColor>,
    mut commands: Commands,
) {
    let Some(theme) = theme else { return };
    for (mut p, parent) in &mut palettes {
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
            let items = session.palette(&env);
            let cats: Vec<Category> = items
                .iter()
                .map(|it| node::category_of(&op_of(it), &env.library))
                .collect();
            Some((items, cats))
        };
        if let Some(req) = p.request.take()
            && let Some((items, cats)) = build(&editor)
        {
            p.items = items;
            p.cats = cats;
            p.built = gens;
            p.query = String::new();
            p.chip = 0;
            p.stay_at = None;
            p.open = true;
            if let Some(prefs) = prefs.as_ref() {
                p.usage = Usage {
                    recent: prefs.quick_recent.clone(),
                    favorites: prefs.quick_favorites.clone(),
                    counts: prefs.quick_counts.clone(),
                };
            }
            p.current = Some(req.clone());
            rebuild_list(&mut p);
            if let Ok(mut t) = inputs.get_mut(p.input) {
                t.editor_mut().set_text("");
            }
            if let Some(f) = focus.as_mut() {
                f.set(p.input, FocusCause::Navigated);
            }
            if let Ok(mut n) = nodes.get_mut(p.root) {
                n.left = Val::Px(req.view.x.clamp(8.0, (size.x - WIDTH - 8.0).max(8.0)));
                n.top = Val::Px(req.view.y.clamp(8.0, (size.y - HEIGHT - 8.0).max(8.0)));
            }
            // What it was opened from ("from Time · out f32").
            let from = req.from.as_ref().map(|s| {
                let ty = req
                    .ty
                    .map_or(String::new(), |t| format!(" {}", short_ty(t)));
                let title = editor
                    .current()
                    .and_then(|se| se.graph.node(&s.node))
                    .map(|n| node::node_title(n, &prism_nodes::NodeLibrary::empty()))
                    .unwrap_or_else(|| s.node.clone());
                format!("from {title} \u{b7} out{ty}")
            });
            if let Ok(mut n) = nodes.get_mut(p.ui.from_row) {
                n.display = if from.is_some() {
                    Display::Flex
                } else {
                    Display::None
                };
            }
            if let (Some(f), Ok(mut t)) = (from, texts.get_mut(p.ui.from_text)) {
                t.0 = f;
            }
            p.shown = None;
        }
        if let Ok(mut n) = nodes.get_mut(p.root) {
            let want = if p.open { Display::Flex } else { Display::None };
            if n.display != want {
                n.display = want;
            }
        }
        if !p.open {
            continue;
        }
        // The library or the files changed under it (Refresh, a hot reload): rebuild the entries.
        if p.built != gens
            && let Some((items, cats)) = build(&editor)
        {
            p.items = items;
            p.cats = cats;
            p.built = gens;
            p.query = "\u{0}".into();
        }
        let q = inputs
            .get(p.input)
            .map(|t| t.value().to_string())
            .unwrap_or_default();
        if q != p.query {
            p.query = q;
            rebuild_list(&mut p);
        }
        // Keep the highlighted entry in the window.
        let max_first = p.lines.len().saturating_sub(SLOTS);
        if p.ensure {
            p.ensure = false;
            let l = line_of(&p, p.selected);
            // The header above the first entry of a section stays with it.
            let l = if l > 0 && matches!(p.lines.get(l - 1), Some(Line::Head(_))) {
                l - 1
            } else {
                l
            };
            if l < p.first {
                p.first = l;
            } else if l >= p.first + SLOTS {
                p.first = l + 1 - SLOTS;
            }
        }
        p.first = p.first.min(max_first);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (
                p.selected,
                p.first,
                p.chip,
                p.query.as_str(),
                p.lines.len(),
                p.usage.favorites.len(),
                p.rows.len(),
            )
                .hash(&mut h);
            h.finish()
        };
        if p.shown == Some(key) {
            continue;
        }
        p.shown = Some(key);
        draw(
            &p,
            &theme,
            &mut texts,
            &mut nodes,
            &mut text_colors,
            &mut backgrounds,
            &mut commands,
        );
    }
}

fn set_text(texts: &mut Query<&mut Text>, e: Entity, s: &str) {
    if let Ok(mut t) = texts.get_mut(e)
        && t.0 != s
    {
        t.0 = s.to_string();
    }
}

fn set_color(colors: &mut Query<&mut TextColor>, e: Entity, c: Color) {
    if let Ok(mut t) = colors.get_mut(e)
        && t.0 != c
    {
        t.0 = c;
    }
}

fn set_display(nodes: &mut Query<&mut Node>, e: Entity, show: bool) {
    if let Ok(mut n) = nodes.get_mut(e) {
        let want = if show { Display::Flex } else { Display::None };
        if n.display != want {
            n.display = want;
        }
    }
}

/// Writes the list, the chips and the docs pane for what the popup shows now.
fn draw(
    p: &Palette,
    theme: &PrismTheme,
    texts: &mut Query<&mut Text>,
    nodes: &mut Query<&mut Node>,
    colors: &mut Query<&mut TextColor>,
    backgrounds: &mut Query<&mut BackgroundColor>,
    commands: &mut Commands,
) {
    let accent = theme.color(token::ACCENT_GRAPH);
    // The chips.
    for (i, (chip, text)) in p.ui.chips.iter().enumerate() {
        let on = i == p.chip;
        if let Ok(mut b) = backgrounds.get_mut(*chip) {
            b.0 = if on {
                theme.tinted(token::SURFACE_HIGH, token::ACCENT_GRAPH, 0.22)
            } else {
                theme.color(token::SURFACE_HIGH)
            };
        }
        commands.entity(*chip).insert(BorderColor::all(if on {
            theme.tinted(token::SURFACE_HIGH, token::ACCENT_GRAPH, 0.5)
        } else {
            theme.color(token::BORDER_SUBTLE)
        }));
        set_color(
            colors,
            *text,
            if on {
                accent
            } else {
                theme.color(token::TEXT_SECONDARY)
            },
        );
    }
    // The list.
    let q = p.query.trim();
    for (i, slot) in p.ui.slots.iter().enumerate() {
        let line = p.lines.get(p.first + i);
        let is_head = matches!(line, Some(Line::Head(_)));
        let entry = match line {
            Some(Line::Entry(e)) => Some(*e),
            _ => None,
        };
        if let Ok(mut n) = nodes.get_mut(slot.root) {
            let want = if line.is_some() {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != want {
                n.display = want;
            }
            let h = Val::Px(if is_head { HEAD_H } else { ROW_H });
            if n.height != h {
                n.height = h;
            }
        }
        let sel = entry == Some(p.selected);
        if let Ok(mut b) = backgrounds.get_mut(slot.root) {
            b.0 = if sel {
                theme.tinted(token::SURFACE_FLOAT, token::ACCENT_GRAPH, 0.28)
            } else {
                Color::NONE
            };
        }
        for e in [slot.icon_box, slot.syn, slot.tag, slot.cat] {
            set_display(nodes, e, entry.is_some());
        }
        set_display(nodes, slot.seg[1], entry.is_some());
        set_display(nodes, slot.seg[2], entry.is_some());
        match line {
            Some(Line::Head(h)) => {
                set_text(texts, slot.seg[0], h);
                set_color(colors, slot.seg[0], theme.color(token::TEXT_TERTIARY));
                continue;
            }
            None => continue,
            Some(Line::Entry(_)) => {}
        }
        let Some(e) = entry else { continue };
        let kind = p.entries[e];
        let (name, syn, tag, cat_name, cat_color, icon) = match kind {
            EntryKind::Typed => {
                let t = p.typed.as_ref().expect("a typed entry has its node");
                (
                    t.title.clone(),
                    String::new(),
                    "\u{23ce}".to_string(),
                    "Typed".to_string(),
                    theme.color(token::CATEGORY_CONSTANT),
                    Icon::Plus,
                )
            }
            EntryKind::Item(r) => {
                let h = &p.rows[r];
                let it = &p.items[h.index];
                let cat = &p.cats[h.index];
                (
                    if it.deprecated {
                        format!("{} (deprecated)", it.title)
                    } else {
                        it.title.clone()
                    },
                    h.synonym
                        .as_ref()
                        .map_or(String::new(), |s| format!("\u{2248} {s}")),
                    h.connects
                        .as_ref()
                        .map_or(String::new(), |c| format!("\u{2192} {c}")),
                    it.category.clone(),
                    theme.color(&cat.token),
                    cat.icon,
                )
            }
        };
        // The name in three pieces: before the match, the match, after it.
        let ranges = prism_nodes::fuzzy::match_ranges(q, &name);
        let (pre, mid, post) = match ranges.first() {
            Some(r) if !q.is_empty() && matches!(kind, EntryKind::Item(_)) => (
                name[..r.start].to_string(),
                name[r.clone()].to_string(),
                name[r.end..].to_string(),
            ),
            _ => (name.clone(), String::new(), String::new()),
        };
        let ink = theme.color(token::TEXT_PRIMARY);
        let dim = theme.color(token::TEXT_SECONDARY);
        set_text(texts, slot.seg[0], &pre);
        set_text(texts, slot.seg[1], &mid);
        set_text(texts, slot.seg[2], &post);
        set_color(
            colors,
            slot.seg[0],
            if q.is_empty() || mid.is_empty() {
                ink
            } else {
                dim
            },
        );
        set_color(colors, slot.seg[1], ink);
        set_color(colors, slot.seg[2], dim);
        if mid.is_empty() {
            commands.entity(slot.seg[1]).remove::<Underline>();
        } else {
            commands
                .entity(slot.seg[1])
                .insert((Underline, UnderlineColor(accent)));
        }
        set_text(texts, slot.syn, &syn);
        set_text(texts, slot.tag_text, &tag);
        set_display(nodes, slot.tag, !tag.is_empty());
        set_display(nodes, slot.syn, !syn.is_empty());
        set_text(texts, slot.cat, &cat_name);
        set_color(colors, slot.cat, cat_color);
        if let Ok(mut b) = backgrounds.get_mut(slot.icon_box) {
            b.0 = mix_over(theme.color(token::SURFACE_HIGH), cat_color, 0.28);
        }
        commands
            .entity(slot.glyph)
            .insert((Text::new(icon.glyph().to_string()), TextColor(cat_color)));
        let _ = slot.glyph;
    }
    // The scrollbar.
    let total = p.lines.len();
    set_display(nodes, p.ui.track, total > SLOTS);
    if total > SLOTS
        && let Ok(mut n) = nodes.get_mut(p.ui.thumb)
    {
        let frac = SLOTS as f32 / total as f32;
        let max_first = (total - SLOTS) as f32;
        n.height = Val::Percent((frac * 100.0).max(8.0));
        let room = 100.0 - (frac * 100.0).max(8.0);
        n.top = Val::Percent(room * (p.first as f32 / max_first));
    }
    // The docs pane: the highlighted entry.
    draw_docs(p, theme, texts, nodes, colors, backgrounds, commands);
}

/// `base` blended `amount` of the way to `tint`, in sRGB (a CSS color-mix).
fn mix_over(base: Color, tint: Color, amount: f32) -> Color {
    use bevy::color::Mix;
    Color::Srgba(base.to_srgba().mix(&tint.to_srgba(), amount))
}

fn draw_docs(
    p: &Palette,
    theme: &PrismTheme,
    texts: &mut Query<&mut Text>,
    nodes: &mut Query<&mut Node>,
    colors: &mut Query<&mut TextColor>,
    backgrounds: &mut Query<&mut BackgroundColor>,
    _commands: &mut Commands,
) {
    let ui = &p.ui;
    let (card, connects, will): (Option<DocCard>, Option<String>, Option<String>) = match p
        .entries
        .get(p.selected)
    {
        Some(EntryKind::Typed) => {
            let t = p.typed.as_ref().expect("typed");
            (
                Some(DocCard {
                    title: t.title.clone(),
                    category: Category {
                        token: token::CATEGORY_CONSTANT,
                        icon: Icon::Pin,
                        name: "Typed".into(),
                    },
                    description: format!(
                        "Enter makes {}. Type a number, `1,0,0`, `#ff8800` or an operator (`*` `+` `-` `/`).",
                        t.title
                    ),
                    inputs: Vec::new(),
                    outs: vec![("out".into(), short_ty(t.ty))],
                }),
                None,
                None,
            )
        }
        Some(EntryKind::Item(r)) => {
            let h = &p.rows[*r];
            let it = &p.items[h.index];
            let mut card = card_of(it, &p.cats[h.index]);
            if let Some(s) = &h.synonym {
                card.description = format!("{} Also known as {s}.", card.description);
            }
            (Some(card), h.connects.clone(), None)
        }
        None => (None, None, None),
    };
    let _ = will;
    let Some(card) = card else {
        set_text(texts, ui.doc_title, "Nothing matches");
        set_text(texts, ui.doc_desc, "Try fewer letters, or another chip.");
        set_text(texts, ui.doc_chip_text, "");
        set_display(nodes, ui.doc_chip, false);
        for s in &ui.sigs {
            set_display(nodes, s.row, false);
        }
        set_text(texts, ui.doc_outs, "");
        set_display(nodes, ui.doc_hint, false);
        return;
    };
    let cat_color = theme.color(&card.category.token);
    set_text(texts, ui.doc_title, &card.title);
    set_text(texts, ui.doc_desc, &card.description);
    set_text(texts, ui.doc_chip_text, &card.category.name);
    set_color(colors, ui.doc_chip_text, cat_color);
    set_display(nodes, ui.doc_chip, true);
    if let Ok(mut b) = backgrounds.get_mut(ui.doc_chip) {
        b.0 = mix_over(theme.color(token::SURFACE_HIGH), cat_color, 0.16);
    }
    for (i, s) in ui.sigs.iter().enumerate() {
        let row = card.inputs.get(i);
        set_display(nodes, s.row, row.is_some());
        let Some((name, ty, ty_text, default)) = row else {
            continue;
        };
        let hot = connects.as_deref() == Some(name.as_str());
        if let Ok(mut b) = backgrounds.get_mut(s.row) {
            b.0 = if hot {
                theme.tinted(token::SURFACE_FLOAT, token::ACCENT_GRAPH, 0.22)
            } else {
                Color::NONE
            };
        }
        if let Ok(mut b) = backgrounds.get_mut(s.dot) {
            b.0 = type_color(theme, *ty);
        }
        set_text(texts, s.name, name);
        set_color(
            colors,
            s.name,
            if hot {
                theme.color(token::TEXT_PRIMARY)
            } else {
                theme.color(token::TEXT_SECONDARY)
            },
        );
        set_text(
            texts,
            s.note,
            if hot { "\u{2022} will connect" } else { "" },
        );
        set_display(nodes, s.note, hot);
        set_text(
            texts,
            s.ty,
            &match default {
                Some(d) => format!("{ty_text} = {d}"),
                None => ty_text.clone(),
            },
        );
    }
    let outs = card
        .outs
        .iter()
        .map(|(n, t)| format!("{n} {t}"))
        .collect::<Vec<_>>()
        .join("   ");
    set_text(
        texts,
        ui.doc_outs,
        &if outs.is_empty() {
            String::new()
        } else {
            format!("out: {outs}")
        },
    );
    set_display(nodes, ui.doc_hint, true);
}

/// Arrow keys, `Enter`, `Tab`, `Esc` and the rest while the palette is open (the text input keeps
/// Up and Down for itself, so they are read from the keyboard state, not from the focused input).
#[allow(clippy::too_many_arguments)]
pub(crate) fn palette_keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut palettes: Query<&mut Palette>,
    mut out: MessageWriter<NodesPanelCommand>,
    mut focus: Option<ResMut<InputFocus>>,
    mut prefs: Option<ResMut<UiPrefs>>,
    mut inputs: Query<&mut EditableText>,
    mut canvases: Query<&mut NodeCanvas>,
) {
    let Some(keys) = keys else { return };
    let cmd = keys.pressed(KeyCode::ControlLeft)
        || keys.pressed(KeyCode::ControlRight)
        || keys.pressed(KeyCode::SuperLeft)
        || keys.pressed(KeyCode::SuperRight);
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
    for mut p in &mut palettes {
        if !p.open {
            continue;
        }
        let n = p.entries.len();
        if keys.just_pressed(KeyCode::ArrowDown) && n > 0 {
            if cmd {
                // The next category: the first entry whose category differs.
                let cur = category_at(&p, p.selected);
                let next = (p.selected + 1..n).find(|&i| category_at(&p, i) != cur);
                p.selected = next.unwrap_or(n - 1);
            } else {
                p.selected = (p.selected + 1).min(n - 1);
            }
            p.ensure = true;
        }
        if keys.just_pressed(KeyCode::ArrowUp) {
            if cmd {
                let cur = category_at(&p, p.selected);
                let mut i = p.selected;
                while i > 0 && category_at(&p, i - 1) == cur {
                    i -= 1;
                }
                // The start of the previous category.
                if i > 0 {
                    let prev = category_at(&p, i - 1);
                    while i > 0 && category_at(&p, i - 1) == prev {
                        i -= 1;
                    }
                }
                p.selected = i;
            } else {
                p.selected = p.selected.saturating_sub(1);
            }
            p.ensure = true;
        }
        if p.query.trim().is_empty() || p.query == "\u{0}" {
            let empty = inputs
                .get(p.input)
                .is_ok_and(|t| t.value().to_string().is_empty());
            if empty {
                if keys.just_pressed(KeyCode::ArrowRight) {
                    let i = (p.chip + 1) % CHIPS.len();
                    p.set_chip(i);
                }
                if keys.just_pressed(KeyCode::ArrowLeft) {
                    let i = (p.chip + CHIPS.len() - 1) % CHIPS.len();
                    p.set_chip(i);
                }
            }
        }
        if keys.just_pressed(KeyCode::Tab)
            && let Some(name) = p.picked().map(|i| i.title.clone())
            && let Ok(mut t) = inputs.get_mut(p.input)
        {
            t.editor_mut().set_text(&name);
            t.queue_edit(bevy::text::TextEdit::TextEnd(false));
        }
        if cmd
            && keys.just_pressed(KeyCode::KeyD)
            && let Some(key) = p.picked().map(|i| i.key.clone())
        {
            p.usage.toggle_favorite(&key);
            if let Some(prefs) = prefs.as_mut() {
                prefs.quick_favorites.clone_from(&p.usage.favorites);
            }
            p.shown = None;
        }
        if keys.just_pressed(KeyCode::F1)
            && let Some(item) = p.picked().cloned()
        {
            let idx = p.hits.iter().copied().find(|&i| p.items[i].key == item.key);
            if let Some(idx) = idx {
                let card = card_of(&item, &p.cats[idx]);
                for mut c in &mut canvases {
                    c.docs_card = Some(card_clone(&card));
                }
            }
        }
        if keys.just_pressed(KeyCode::Enter) || keys.just_pressed(KeyCode::NumpadEnter) {
            confirm(&mut p, &mut out, prefs.as_deref_mut(), shift);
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

fn card_clone(c: &DocCard) -> DocCard {
    DocCard {
        title: c.title.clone(),
        category: c.category.clone(),
        description: c.description.clone(),
        inputs: c.inputs.clone(),
        outs: c.outs.clone(),
    }
}

/// The category name of entry `i` (the typed entry has its own).
fn category_at(p: &Palette, i: usize) -> String {
    match p.entries.get(i) {
        Some(EntryKind::Item(r)) => p.items[p.rows[*r].index].category.clone(),
        _ => "\u{0}typed".into(),
    }
}
