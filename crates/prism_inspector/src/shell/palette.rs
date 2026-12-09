//! The command palette and global search (§3.3): `Cmd+K` opens a floating palette over the
//! window, `Esc` closes it, `Up` and `Down` move, `Enter` runs, `Tab` completes, `Shift+Enter`
//! runs and keeps it open.
//!
//! - **Contextual first**: the commands about what is selected or open (`Material: Save grass`)
//!   are listed first under "For the selection".
//! - An empty query shows the **recent** commands and the **most used**; on a first run, a short
//!   list of suggestions. Never a blank box.
//! - Four chips filter: All, Commands, Navigate, Settings.
//! - A query that matches nothing says so, and what to try.
//! - The matcher is [`prism_inspector_core::fuzzy`], the one the node quick-add uses: every word
//!   has to match, a title counts four times, and the matched letters are drawn bold and
//!   underlined.
//!
//! **Cost**: the list is a **pool of 10 slots** (10 entities each) updated in place, so typing
//! spawns nothing; the whole palette is about 130 entities (the budget of §7.1 is 150) and is
//! despawned when it closes.

use std::ops::Range;
use std::time::Instant;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus};
use bevy::picking::events::{PointerClick, PointerOver, PointerPress};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::text::{EditableText, LineHeight, TextCursorStyle, TextSpan, Underline, UnderlineColor};
use bevy::ui_widgets::{TextInput, ValueChange};
use prism_inspector_core::fuzzy::{Haystack, match_ranges, score_lower};

use super::build::{Transient, icon_text, kbd_node, label, spawn_kbd};
use super::commands::{Command, Kind, Scope, resolve};
use super::strip::Refs;
use crate::fonts::Icon;
use crate::panels::InspectorUi;
use crate::theme::{PrismTheme, TextRole, UiPrefs, layer, token};
use crate::widgets::kit::common::{inert, tid};
use crate::widgets::kit::{ChipButton, spawn_chip_button};

/// The palette's width (the mockup's 620; §3.3 says 560).
pub const WIDTH: f32 = 620.0;
/// Rows the list shows at once (headers count).
pub const SLOTS: usize = 10;
/// Rows drawn in the first frame; the rest come in over the next two.
const FIRST_ROWS: usize = 2;
/// Rows added per frame after the first.
const REVEAL_STEP: usize = 4;
/// Highlighted segments a title can show (the spans of its text).
const SPANS: usize = 5;
/// The most recent commands the empty query lists.
const RECENTS: usize = 5;
/// The most used.
const MOST_USED: usize = 8;
/// How many recents the prefs keep.
pub const RECENTS_KEPT: usize = 12;
/// Commands the empty palette suggests on a first run.
const SUGGESTED: [&str; 8] = [
    "panel.materials",
    "panel.textures",
    "panel.compute",
    "panel.nodes",
    "panel.vfx",
    "panel.problems",
    "view.next",
    "settings.open",
];

/// The chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Everything.
    All,
    /// Commands.
    Commands,
    /// Places to go.
    Navigate,
    /// Settings.
    Settings,
}

impl Filter {
    /// All four, in chip order.
    pub const ALL: [Filter; 4] = [
        Filter::All,
        Filter::Commands,
        Filter::Navigate,
        Filter::Settings,
    ];

    /// The chip's label.
    pub const fn title(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Commands => "Commands",
            Filter::Navigate => "Navigate",
            Filter::Settings => "Settings",
        }
    }

    fn admits(self, k: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::Commands => k == Kind::Command,
            Filter::Navigate => k == Kind::Navigate,
            Filter::Settings => k == Kind::Setting,
        }
    }
}

/// One command of the list.
struct Entry {
    cmd: Command,
    contextual: bool,
    hay: Haystack,
}

/// One row of the result list.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A group's name.
    Header(String),
    /// A command, with the byte ranges of its title the query matched.
    Item {
        /// Index in the palette's entries.
        entry: usize,
        /// What to highlight.
        ranges: Vec<Range<usize>>,
    },
    /// The query matched nothing.
    NoMatch(String),
}

/// The slot's entities.
#[derive(Clone, Copy, Debug)]
struct SlotParts {
    root: Entity,
    badge: Entity,
    title: Entity,
    spans: [Entity; SPANS],
    hint: Entity,
    right: Entity,
}

/// The palette's entities.
#[derive(Clone, Debug)]
struct Parts {
    scrim: Entity,
    input: Entity,
    /// The key hints and the count: drawn from the second frame.
    footer: Entity,
    /// The chips and the "acting on" pill: drawn from the second frame.
    chip_row: Entity,
    chips: [Entity; 4],
    acting: Entity,
    acting_text: Entity,
    count: Entity,
    slots: Vec<SlotParts>,
}

/// The palette's state while it is open.
#[derive(Resource, Default)]
pub struct PaletteState {
    parts: Option<Parts>,
    entries: Vec<Entry>,
    filter: Option<Filter>,
    query: String,
    rows: Vec<Row>,
    selected: usize,
    first: usize,
    results: usize,
    search_ms: f32,
    dirty: bool,
    /// How many of the pool's slots may show: the first frame draws [`FIRST_ROWS`] and the next
    /// frames the rest, so the text of ten rows is not shaped in the frame the palette opens
    /// (§7.1: the first frame is 2 ms at most).
    reveal: usize,
    /// Where the opening spent its time, ms: the commands, the entries to match, the tree, the
    /// first fill of the rows.
    open_ms: [f32; 4],
}

impl PaletteState {
    /// Where the opening spent its time, ms: building the commands, preparing the entries for
    /// matching, spawning the tree, filling the first rows (the numbers of `PRISM_UI_BENCH`).
    pub fn open_ms(&self) -> [f32; 4] {
        self.open_ms
    }

    /// Whether the palette is open.
    pub fn is_open(&self) -> bool {
        self.parts.is_some()
    }

    /// Forgets everything (the entities are despawned by the caller).
    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// The rows of the list now.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The title of a row (a header's name, a command's title).
    pub fn row_title(&self, i: usize) -> Option<String> {
        match self.rows.get(i)? {
            Row::Header(h) => Some(h.clone()),
            Row::Item { entry, .. } => Some(self.entries[*entry].cmd.title.clone()),
            Row::NoMatch(q) => Some(format!("No command “{q}”")),
        }
    }

    /// The highlighted row.
    pub fn selected(&self) -> usize {
        self.selected
    }

    /// The id of the highlighted command.
    pub fn selected_id(&self) -> Option<String> {
        match self.rows.get(self.selected)? {
            Row::Item { entry, .. } => Some(self.entries[*entry].cmd.id.to_string()),
            _ => None,
        }
    }

    /// The text typed so far.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// How many commands match.
    pub fn results(&self) -> usize {
        self.results
    }

    /// How many commands the palette knows.
    pub fn entries(&self) -> usize {
        self.entries.len()
    }

    /// How long the last search took, ms.
    pub fn last_search_ms(&self) -> f32 {
        self.search_ms
    }

    /// The input's entity.
    pub fn input(&self) -> Option<Entity> {
        self.parts.as_ref().map(|p| p.input)
    }
}

/// Marks the palette's scrim.
#[derive(Component)]
pub struct PaletteScrim;

/// Marks the palette's panel.
#[derive(Component)]
pub struct PalettePanel;

/// A row of the palette's pool.
#[derive(Component, Clone, Copy)]
pub struct PaletteSlot(usize);

/// A filter chip of the palette.
#[derive(Component, Clone, Copy)]
pub struct PaletteChip(Filter);

/// How many idle frames after the shell opens before the glyphs start to be warmed.
const WARM_AFTER: u32 = 45;

/// The state of [`prewarm`].
#[derive(Default)]
pub(crate) struct PrewarmState {
    /// The shell this is for (a new zone starts it again).
    zone: Option<Entity>,
    frames: u32,
    step: usize,
    node: Option<Entity>,
}

/// Rasterizes the glyphs the palette will need, **before** it opens (§7.1: the first frame is 2 ms
/// at most; the first-ever open spent 1.8 ms of its 3 ms in the glyph atlas and the font cache).
/// A few idle frames after the shell opens, one text style per frame is drawn hidden, off screen,
/// for one frame and then despawned: the shaping and the atlas are warm when `Cmd+K` comes.
pub(crate) fn prewarm(
    ui: Res<InspectorUi>,
    theme: Res<PrismTheme>,
    palette: Res<PaletteState>,
    mut st: Local<PrewarmState>,
    mut commands: Commands,
) {
    let Some(zone) = ui.root() else { return };
    if st.zone != Some(zone) {
        *st = PrewarmState {
            zone: Some(zone),
            ..default()
        };
    }
    if let Some(n) = st.node.take() {
        commands.entity(n).try_despawn();
    }
    st.frames += 1;
    if st.frames < WARM_AFTER || st.step >= WARM_STYLES || palette.is_open() {
        return;
    }
    // Every printable ASCII character and the symbols the rows and the footer draw.
    let all: String = (' '..='~').chain("·…↑↓→←⌘⇧⌥×".chars()).collect();
    let roles = [
        TextRole::Title,
        TextRole::Body,
        TextRole::BodyStrong,
        TextRole::Caption,
        TextRole::CaptionStrong,
        TextRole::MonoSmall,
        TextRole::Small,
    ];
    let root = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(-6000.0),
                top: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            Visibility::Hidden,
            Transient,
            Name::new("palette glyph warm-up"),
        ))
        .id();
    if let Some(role) = roles.get(st.step) {
        commands.spawn((
            Text::new(all),
            theme.text(*role),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            ChildOf(root),
        ));
    } else {
        // The icons of the rows (14 px) and the search icon (16 px).
        let icons: String = Icon::ALL.iter().map(|i| i.glyph()).collect();
        for px in [14.0, 16.0] {
            commands.spawn((
                Text::new(icons.clone()),
                theme.icon(px),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                ChildOf(root),
            ));
        }
    }
    st.node = Some(root);
    st.step += 1;
}

/// Text styles the warm-up draws (the seven of the palette, then its icons).
const WARM_STYLES: usize = 8;

/// Opens the palette (and the inspector, if it is closed).
pub fn open(world: &mut World) {
    if world.resource::<PaletteState>().is_open() {
        return;
    }
    if !world.resource::<InspectorUi>().open {
        super::build::set_open(world, true);
    }
    super::popovers::close_popovers(world);
    let t0 = Instant::now();
    let theme = world.resource::<PrismTheme>().clone();
    // The commands, each prepared for matching once.
    let cmds = resolve(world);
    let t_resolve = t0.elapsed().as_secs_f32() * 1000.0;
    let entries: Vec<Entry> = cmds
        .into_iter()
        .map(|cmd| {
            let contextual = cmd.is_contextual(world);
            let cat = match cmd.kind {
                Kind::Command => "Commands",
                Kind::Navigate => "Navigate",
                Kind::Setting => "Settings",
            };
            let hay = Haystack::new(
                &cmd.title,
                cat,
                &cmd.keywords,
                cmd.hint.as_deref().unwrap_or(""),
            );
            Entry {
                cmd,
                contextual,
                hay,
            }
        })
        .collect();
    let t_entries = t0.elapsed().as_secs_f32() * 1000.0 - t_resolve;
    let selection = Refs::from_world(world).selection_label();
    let mut queue = bevy::ecs::world::CommandQueue::default();
    let parts = {
        let mut c = Commands::new(&mut queue, world);
        spawn_tree(&mut c, &theme, selection.as_deref())
    };
    queue.apply(world);
    let t_tree = t0.elapsed().as_secs_f32() * 1000.0 - t_resolve - t_entries;
    {
        let mut st = world.resource_mut::<PaletteState>();
        st.parts = Some(parts.clone());
        st.entries = entries;
        st.filter = Some(Filter::All);
        st.query.clear();
        st.dirty = true;
        st.first = 0;
        st.reveal = FIRST_ROWS;
    }
    world
        .resource_mut::<InputFocus>()
        .set(parts.input, FocusCause::Navigated);
    refresh(world);
    let t_fill = t0.elapsed().as_secs_f32() * 1000.0 - t_resolve - t_entries - t_tree;
    world.resource_mut::<PaletteState>().open_ms = [t_resolve, t_entries, t_tree, t_fill];
}

/// Closes the palette.
pub fn close(world: &mut World) {
    let scrim = world
        .resource::<PaletteState>()
        .parts
        .as_ref()
        .map(|p| p.scrim);
    world.resource_mut::<PaletteState>().close();
    if let Some(s) = scrim
        && let Ok(e) = world.get_entity_mut(s)
    {
        e.despawn();
    }
}

#[allow(clippy::too_many_lines)]
fn spawn_tree(c: &mut Commands, theme: &PrismTheme, selection: Option<&str>) -> Parts {
    let scrim = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: vw(100),
                height: vh(100),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::FlexStart,
                padding: UiRect::top(Val::Percent(13.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SCRIM)),
            GlobalZIndex(layer::PALETTE),
            PaletteScrim,
            Transient,
            tid("palette.scrim"),
            Name::new("palette scrim"),
        ))
        .id();
    let panel = c
        .spawn((
            Node {
                width: Val::Px(WIDTH),
                max_width: Val::Percent(94.0),
                flex_direction: FlexDirection::Column,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(14.0)),
                overflow: Overflow::hidden(),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::BORDER_STRONG)),
            BoxShadow::new(
                theme.color(token::SHADOW_MODAL),
                Val::Px(0.0),
                Val::Px(24.0),
                Val::Px(0.0),
                Val::Px(64.0),
            ),
            PalettePanel,
            tid("palette"),
            ChildOf(scrim),
            Name::new("palette"),
        ))
        .id();

    // ---- the input -------------------------------------------------------------------------
    let input_row = c
        .spawn((
            Node {
                height: Val::Px(50.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.0),
                padding: UiRect::horizontal(Val::Px(16.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            ChildOf(panel),
        ))
        .id();
    c.spawn((
        icon_text(
            theme,
            Icon::Search,
            16.0,
            theme.color(token::TEXT_SECONDARY),
        ),
        ChildOf(input_row),
    ));
    let input = c
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                ..default()
            },
            TextInput,
            EditableText::new(""),
            bevy::input_focus::tab_navigation::TabIndex(0),
            theme.text(TextRole::Title),
            LineHeight::Px(48.0),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            TextCursorStyle {
                color: theme.color(token::ACCENT_GRAPH),
                selection_color: theme.color(token::SELECTION_FILL),
                unfocused_selection_color: Color::NONE,
                ..default()
            },
            tid("palette.input"),
            ChildOf(input_row),
        ))
        .id();
    // The placeholder, until something is typed.
    c.spawn((
        label(
            theme,
            "Search commands, panels, materials…",
            TextRole::Title,
            token::TEXT_TERTIARY,
        ),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(16.0 + 16.0 + 10.0),
            ..default()
        },
        PalettePlaceholder,
        ChildOf(input_row),
    ));
    spawn_kbd(c, theme, input_row, "esc");

    // ---- the chips -------------------------------------------------------------------------
    let chip_row = c
        .spawn((
            Node {
                // Shown from the second frame on (see `reveal`).
                display: Display::None,
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                border: UiRect::bottom(Val::Px(1.0)),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(panel),
        ))
        .id();
    let chips = Filter::ALL.map(|f| {
        let e = spawn_chip_button(
            c,
            theme,
            chip_row,
            format!("palette.chip.{}", f.title().to_ascii_lowercase()),
            f.title(),
            None,
            f == Filter::All,
        );
        c.entity(e).insert(PaletteChip(f));
        e
    });
    c.spawn((
        Node {
            flex_grow: 1.0,
            ..default()
        },
        inert(),
        ChildOf(chip_row),
    ));
    let acting = c
        .spawn((
            Node {
                height: Val::Px(20.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(5.0),
                padding: UiRect::horizontal(Val::Px(8.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                display: if selection.is_some() {
                    Display::Flex
                } else {
                    Display::None
                },
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_HIGH)),
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            inert(),
            ChildOf(chip_row),
        ))
        .id();
    c.spawn((
        label(
            theme,
            "acting on",
            TextRole::CaptionStrong,
            token::TEXT_SECONDARY,
        ),
        ChildOf(acting),
    ));
    let acting_text = c
        .spawn((
            Text::new(selection.unwrap_or("")),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            ChildOf(acting),
        ))
        .id();

    // ---- the list: a pool of slots ----------------------------------------------------------
    let list = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::bottom(Val::Px(8.0)),
                ..default()
            },
            tid("palette.list"),
            ChildOf(panel),
        ))
        .id();
    let slots: Vec<SlotParts> = (0..SLOTS).map(|i| spawn_slot(c, theme, list, i)).collect();

    // ---- the footer ------------------------------------------------------------------------
    let footer = c
        .spawn((
            Node {
                // Shown from the second frame on (see `reveal`).
                display: Display::None,
                height: Val::Px(34.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: Val::Px(16.0),
                padding: UiRect::horizontal(Val::Px(16.0)),
                border: UiRect::top(Val::Px(1.0)),
                overflow: Overflow::hidden(),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            ChildOf(panel),
        ))
        .id();
    for (k, what) in [
        ("↑↓", "navigate"),
        ("Enter", "run"),
        ("Tab", "complete"),
        ("Shift+Enter", "run and keep open"),
    ] {
        let pair = c
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                ChildOf(footer),
            ))
            .id();
        spawn_kbd(c, theme, pair, k);
        c.spawn((
            label(theme, what, TextRole::Caption, token::TEXT_TERTIARY),
            ChildOf(pair),
        ));
    }
    let count = c
        .spawn((
            label(theme, "", TextRole::Caption, token::TEXT_TERTIARY),
            Node {
                margin: UiRect::left(Val::Auto),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(footer),
        ))
        .id();
    Parts {
        scrim,
        input,
        footer,
        chip_row,
        chips,
        acting,
        acting_text,
        count,
        slots,
    }
}

/// The placeholder of the input.
#[derive(Component)]
struct PalettePlaceholder;

fn spawn_slot(c: &mut Commands, theme: &PrismTheme, list: Entity, i: usize) -> SlotParts {
    let root = c
        .spawn((
            Node {
                height: Val::Px(36.0),
                margin: UiRect::horizontal(Val::Px(8.0)),
                padding: UiRect::horizontal(Val::Px(10.0)),
                align_items: AlignItems::Center,
                column_gap: Val::Px(11.0),
                border_radius: BorderRadius::all(Val::Px(7.0)),
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::NONE),
            PaletteSlot(i),
            tid(format!("palette.row.{i}")),
            ChildOf(list),
            Name::new("palette row"),
        ))
        .id();
    let badge = c
        .spawn((
            Text::new(Icon::Command.glyph().to_string()),
            theme.icon(14.0),
            bevy::text::LineHeight::RelativeToFont(1.0),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            TextLayout {
                justify: Justify::Center,
                linebreak: LineBreak::NoWrap,
            },
            Node {
                width: Val::Px(22.0),
                height: Val::Px(22.0),
                flex_shrink: 0.0,
                // A text node cannot center its own glyph: the padding does (14 px line in 22).
                padding: UiRect::all(Val::Px(4.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_HIGH)),
            inert(),
            ChildOf(root),
        ))
        .id();
    let title = c
        .spawn((
            Text::new(""),
            theme.text(TextRole::Body),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            inert(),
            ChildOf(root),
        ))
        .id();
    let spans = std::array::from_fn(|_| {
        c.spawn((
            TextSpan::new(""),
            theme.text(TextRole::Body),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            ChildOf(title),
        ))
        .id()
    });
    let hint = c
        .spawn((
            label(theme, "", TextRole::Caption, token::TEXT_TERTIARY),
            Node {
                flex_shrink: 1.0,
                min_width: Val::Px(0.0),
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let right = c
        .spawn((
            Text::new(""),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                margin: UiRect::left(Val::Auto),
                flex_shrink: 0.0,
                ..default()
            },
            inert(),
            ChildOf(root),
        ))
        .id();
    SlotParts {
        root,
        badge,
        title,
        spans,
        hint,
        right,
    }
}

/// Whether the palette's footer shows the search time (`3 results · 0.4 ms`). Absent means
/// shown. Test rigs hide it so a golden does not depend on the machine's speed.
#[derive(Resource, Debug, Clone, Copy)]
pub struct PaletteTiming(pub bool);

// ---- results ------------------------------------------------------------------------------------

/// The rows for the state: the contextual group, the recents and most used (empty query), or the
/// matches by group.
fn compute_rows(st: &mut PaletteState, prefs: &UiPrefs) {
    let t0 = Instant::now();
    let filter = st.filter.unwrap_or(Filter::All);
    let q = st.query.trim().to_ascii_lowercase();
    let mut rows: Vec<Row> = Vec::new();
    let results;
    let item = |entry: usize, ranges: Vec<Range<usize>>| Row::Item { entry, ranges };
    if q.is_empty() {
        let admitted: Vec<usize> = (0..st.entries.len())
            .filter(|&i| filter.admits(st.entries[i].cmd.kind))
            .collect();
        let mut shown: Vec<usize> = Vec::new();
        let group = |rows: &mut Vec<Row>, name: &str, ids: Vec<usize>, shown: &mut Vec<usize>| {
            let ids: Vec<usize> = ids.into_iter().filter(|i| !shown.contains(i)).collect();
            if ids.is_empty() {
                return;
            }
            rows.push(Row::Header(name.to_uppercase()));
            for i in ids {
                shown.push(i);
                rows.push(item(i, Vec::new()));
            }
        };
        let ctx: Vec<usize> = admitted
            .iter()
            .copied()
            .filter(|&i| st.entries[i].contextual)
            .take(6)
            .collect();
        group(&mut rows, "For the selection", ctx, &mut shown);
        let recents: Vec<usize> = prefs
            .recents
            .iter()
            .filter_map(|id| {
                admitted
                    .iter()
                    .copied()
                    .find(|&i| st.entries[i].cmd.id == *id)
            })
            .take(RECENTS)
            .collect();
        group(&mut rows, "Recent", recents, &mut shown);
        let mut used: Vec<(usize, u32)> = admitted
            .iter()
            .copied()
            .filter_map(|i| {
                prefs
                    .usage
                    .get(st.entries[i].cmd.id.as_ref())
                    .map(|n| (i, *n))
            })
            .collect();
        used.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let used: Vec<usize> = used.into_iter().map(|(i, _)| i).take(MOST_USED).collect();
        let had_history = !prefs.recents.is_empty() || !prefs.usage.is_empty();
        group(&mut rows, "Most used", used, &mut shown);
        if !had_history || rows.iter().all(|r| !matches!(r, Row::Item { .. })) {
            let sug: Vec<usize> = SUGGESTED
                .iter()
                .filter_map(|id| {
                    admitted
                        .iter()
                        .copied()
                        .find(|&i| st.entries[i].cmd.id == *id)
                })
                .collect();
            group(&mut rows, "Suggested", sug, &mut shown);
        }
        results = shown.len();
        if rows.is_empty() {
            // A filter with nothing under it (a project without settings, say).
            rows.push(Row::NoMatch(String::new()));
        }
    } else {
        let mut hits: Vec<(usize, i32)> = (0..st.entries.len())
            .filter(|&i| filter.admits(st.entries[i].cmd.kind))
            .filter_map(|i| score_lower(&st.entries[i].hay, &q).map(|s| (i, s)))
            .collect();
        hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        results = hits.len();
        let groups: [(&str, Box<dyn Fn(&Entry) -> bool>); 4] = [
            ("For the selection", Box::new(|e: &Entry| e.contextual)),
            (
                "Navigate",
                Box::new(|e: &Entry| !e.contextual && e.cmd.kind == Kind::Navigate),
            ),
            (
                "Commands",
                Box::new(|e: &Entry| !e.contextual && e.cmd.kind == Kind::Command),
            ),
            (
                "Settings",
                Box::new(|e: &Entry| !e.contextual && e.cmd.kind == Kind::Setting),
            ),
        ];
        for (name, pred) in &groups {
            let mine: Vec<usize> = hits
                .iter()
                .filter(|(i, _)| pred(&st.entries[*i]))
                .map(|(i, _)| *i)
                .take(12)
                .collect();
            if mine.is_empty() {
                continue;
            }
            rows.push(Row::Header(name.to_uppercase()));
            for i in mine {
                let ranges = match_ranges(&q, &st.entries[i].cmd.title);
                rows.push(item(i, ranges));
            }
        }
        if hits.is_empty() {
            rows.push(Row::NoMatch(st.query.trim().to_string()));
        }
    }
    st.rows = rows;
    st.results = results;
    st.search_ms = t0.elapsed().as_secs_f32() * 1000.0;
    // The first command is highlighted.
    st.selected = st
        .rows
        .iter()
        .position(|r| !matches!(r, Row::Header(_)))
        .unwrap_or(0);
    st.first = 0;
}

fn move_selection(st: &mut PaletteState, dir: i32) {
    let n = st.rows.len() as i32;
    if n == 0 {
        return;
    }
    let mut i = st.selected as i32;
    loop {
        i += dir;
        if i < 0 || i >= n {
            // Wrap.
            i = if dir > 0 { 0 } else { n - 1 };
        }
        if !matches!(st.rows[i as usize], Row::Header(_)) || i == st.selected as i32 {
            break;
        }
    }
    st.selected = i as usize;
    scroll_to_selected(st);
}

fn scroll_to_selected(st: &mut PaletteState) {
    if st.selected < st.first {
        st.first = st.selected;
        // Show the header above the first item of a group.
        if st.first > 0 && matches!(st.rows[st.first - 1], Row::Header(_)) {
            st.first -= 1;
        }
    } else if st.selected >= st.first + SLOTS {
        st.first = st.selected + 1 - SLOTS;
    }
}

/// Writes the state into the slots, the chips, the placeholder and the footer.
#[allow(clippy::too_many_lines)]
fn refresh(world: &mut World) {
    let Some(parts) = world.resource::<PaletteState>().parts.clone() else {
        return;
    };
    let theme = world.resource::<PrismTheme>().clone();
    let prefs = world.resource::<UiPrefs>().clone();
    let show_ms = world.get_resource::<PaletteTiming>().is_none_or(|t| t.0);
    if world.resource::<PaletteState>().dirty {
        let mut st = world.resource_mut::<PaletteState>();
        st.dirty = false;
        compute_rows(&mut st, &prefs);
    }
    // Take what the loop needs out of the state, so entities can be written while it is read.
    struct View {
        header: Option<String>,
        title: String,
        ranges: Vec<Range<usize>>,
        hint: Option<String>,
        shortcut: Option<String>,
        right: Option<String>,
        icon: Icon,
        pillar: Option<crate::theme::Pillar>,
        no_match: bool,
        selected: bool,
    }
    let (views, count_text, filter, placeholder, query_empty) = {
        let st = world.resource::<PaletteState>();
        let views: Vec<Option<View>> = (0..SLOTS)
            .map(|s| {
                if s >= st.reveal {
                    return None;
                }
                let i = st.first + s;
                let row = st.rows.get(i)?;
                let selected = i == st.selected;
                Some(match row {
                    Row::Header(h) => View {
                        header: Some(h.clone()),
                        title: String::new(),
                        ranges: Vec::new(),
                        hint: None,
                        shortcut: None,
                        right: None,
                        icon: Icon::Command,
                        pillar: None,
                        no_match: false,
                        selected: false,
                    },
                    Row::Item { entry, ranges } => {
                        let c = &st.entries[*entry].cmd;
                        View {
                            header: None,
                            title: c.title.clone(),
                            ranges: ranges.clone(),
                            hint: c.hint.clone(),
                            shortcut: c.shortcut.as_deref().map(super::commands::display_shortcut),
                            right: c
                                .pillar
                                .filter(|_| c.kind == Kind::Navigate && c.shortcut.is_none())
                                .map(|p| p.label().to_string()),
                            icon: c.icon.unwrap_or(Icon::Command),
                            pillar: c.pillar,
                            no_match: false,
                            selected,
                        }
                    }
                    Row::NoMatch(q) => View {
                        header: None,
                        title: if q.is_empty() {
                            "Nothing here yet".to_string()
                        } else {
                            format!("No command “{q}”")
                        },
                        ranges: Vec::new(),
                        hint: Some(if st.filter == Some(Filter::All) {
                            "Try a shorter word".to_string()
                        } else {
                            "Search all panels?".to_string()
                        }),
                        shortcut: None,
                        right: None,
                        icon: Icon::Search,
                        pillar: None,
                        no_match: true,
                        selected,
                    },
                })
            })
            .collect();
        (
            views,
            if st.results == 0 && !st.query.trim().is_empty() {
                "no results".to_string()
            } else {
                let n = format!(
                    "{} result{}",
                    st.results,
                    if st.results == 1 { "" } else { "s" }
                );
                if show_ms {
                    format!("{n} · {:.1} ms", st.search_ms)
                } else {
                    n
                }
            },
            st.filter.unwrap_or(Filter::All),
            st.query.is_empty(),
            st.query.is_empty(),
        )
    };
    let _ = placeholder;
    for (slot, view) in parts.slots.iter().zip(views) {
        let Some(v) = view else {
            if let Some(mut n) = world.get_mut::<Node>(slot.root) {
                n.display = Display::None;
            }
            continue;
        };
        let is_header = v.header.is_some();
        // The slot itself.
        if let Some(mut n) = world.get_mut::<Node>(slot.root) {
            n.display = Display::Flex;
            n.height = Val::Px(if is_header { 28.0 } else { 36.0 });
            n.padding.top = Val::Px(if is_header { 10.0 } else { 0.0 });
        }
        if let Some(mut bg) = world.get_mut::<BackgroundColor>(slot.root) {
            bg.0 = if v.selected {
                theme.color_a(token::ACCENT_GRAPH, 0.22)
            } else {
                Color::NONE
            };
        }
        // The badge.
        if let Some(mut n) = world.get_mut::<Node>(slot.badge) {
            n.display = if is_header {
                Display::None
            } else {
                Display::Flex
            };
        }
        let (ink, fill) = match v.pillar {
            Some(p) => (
                theme.color(p.accent()),
                theme
                    .color(token::SURFACE_FLOAT)
                    .mix(&theme.color(p.accent()), 0.2),
            ),
            None => (
                theme.color(token::TEXT_SECONDARY),
                theme.color(token::SURFACE_HIGH),
            ),
        };
        if let Some(mut t) = world.get_mut::<Text>(slot.badge) {
            t.0 = v.icon.glyph().to_string();
        }
        if let Some(mut c) = world.get_mut::<TextColor>(slot.badge) {
            c.0 = ink;
        }
        if let Some(mut bg) = world.get_mut::<BackgroundColor>(slot.badge) {
            bg.0 = fill;
        }
        // The title: a header is the root text, a command is the spans.
        if let Some(mut t) = world.get_mut::<Text>(slot.title) {
            t.0 = v.header.clone().unwrap_or_default();
        }
        if let Some(mut f) = world.get_mut::<TextFont>(slot.title) {
            *f = theme.text(if is_header {
                TextRole::CaptionStrong
            } else {
                TextRole::Body
            });
        }
        if let Some(mut c) = world.get_mut::<TextColor>(slot.title) {
            c.0 = theme.color(if is_header {
                token::TEXT_TERTIARY
            } else {
                token::TEXT_PRIMARY
            });
        }
        let segments = segments_of(&v.title, &v.ranges);
        for (k, span) in slot.spans.iter().enumerate() {
            let (text, matched) = segments.get(k).cloned().unwrap_or((String::new(), false));
            if let Some(mut s) = world.get_mut::<TextSpan>(*span) {
                s.0 = text;
            }
            if let Some(mut f) = world.get_mut::<TextFont>(*span) {
                *f = theme.text(if matched {
                    TextRole::BodyStrong
                } else {
                    TextRole::Body
                });
            }
            if let Some(mut c) = world.get_mut::<TextColor>(*span) {
                c.0 = theme.color(if v.no_match {
                    token::TEXT_SECONDARY
                } else {
                    token::TEXT_PRIMARY
                });
            }
            let mut e = world.entity_mut(*span);
            if matched {
                e.insert((Underline, UnderlineColor(theme.color(token::ACCENT_GRAPH))));
            } else {
                e.remove::<(Underline, UnderlineColor)>();
            }
        }
        // The hint, and the right-hand side: a key pill or the panel's name.
        if let Some(mut t) = world.get_mut::<Text>(slot.hint) {
            t.0 = v.hint.clone().unwrap_or_default();
        }
        if let Some(mut n) = world.get_mut::<Node>(slot.hint) {
            n.display = if v.hint.is_some() && !is_header {
                Display::Flex
            } else {
                Display::None
            };
        }
        let right_text = v.shortcut.clone().or(v.right.clone());
        let is_kbd = v.shortcut.is_some();
        if let Some(mut t) = world.get_mut::<Text>(slot.right) {
            t.0 = right_text.clone().unwrap_or_default();
        }
        if let Some(mut n) = world.get_mut::<Node>(slot.right) {
            let show = right_text.is_some() && !is_header;
            let base = if is_kbd { kbd_node() } else { Node::default() };
            n.display = if show { Display::Flex } else { Display::None };
            n.padding = base.padding;
            n.border = base.border;
            n.border_radius = base.border_radius;
            n.margin = UiRect::left(Val::Auto);
        }
        if let Some(mut f) = world.get_mut::<TextFont>(slot.right) {
            *f = theme.text(if is_kbd {
                TextRole::MonoSmall
            } else {
                TextRole::Caption
            });
        }
        if let Some(mut c) = world.get_mut::<TextColor>(slot.right) {
            c.0 = theme.color(if is_kbd {
                token::TEXT_SECONDARY
            } else {
                token::TEXT_TERTIARY
            });
        }
        if let Some(mut bg) = world.get_mut::<BackgroundColor>(slot.right) {
            bg.0 = if is_kbd {
                theme.color(token::KBD_BG)
            } else {
                Color::NONE
            };
        } else if is_kbd {
            world
                .entity_mut(slot.right)
                .insert(BackgroundColor(theme.color(token::KBD_BG)));
        }
        if is_kbd {
            world
                .entity_mut(slot.right)
                .insert(BorderColor::all(theme.color(token::BORDER_DEFAULT)));
        } else {
            world
                .entity_mut(slot.right)
                .insert(BorderColor::all(Color::NONE));
        }
    }
    // The chips (radio) and the footer.
    for (e, f) in parts.chips.iter().zip(Filter::ALL) {
        if let Some(mut chip) = world.get_mut::<ChipButton>(*e)
            && chip.on != (f == filter)
        {
            chip.on = f == filter;
        }
    }
    if let Some(mut t) = world.get_mut::<Text>(parts.count) {
        t.0 = count_text;
    }
    let _ = (parts.acting, parts.acting_text, query_empty);
}

/// Splits `title` into alternating plain and matched segments: `(text, matched)`, at most
/// [`SPANS`] of them (a match beyond them is drawn plain).
fn segments_of(title: &str, ranges: &[Range<usize>]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut at = 0;
    for r in ranges {
        if r.start >= title.len() || r.end > title.len() || r.start < at {
            continue;
        }
        // Keep one span for the tail.
        if out.len() + 2 >= SPANS {
            break;
        }
        if r.start > at {
            out.push((title[at..r.start].to_string(), false));
        }
        out.push((title[r.start..r.end].to_string(), true));
        at = r.end;
    }
    if at < title.len() {
        out.push((title[at..].to_string(), false));
    }
    if out.is_empty() {
        out.push((title.to_string(), false));
    }
    out
}

/// Watches the input: a change of the text recomputes the rows, and any change redraws.
pub(crate) fn drive(world: &mut World) {
    let (input, last_query) = {
        let st = world.resource::<PaletteState>();
        match &st.parts {
            Some(p) => (p.input, st.query.clone()),
            None => return,
        }
    };
    let typed = world
        .get::<EditableText>(input)
        .map(|t| t.value().to_string())
        .unwrap_or_default();
    // The input is gone (the shell was rebuilt): close.
    if world.get_entity(input).is_err() {
        close(world);
        return;
    }
    let mut redraw = false;
    {
        let mut st = world.resource_mut::<PaletteState>();
        if st.reveal < SLOTS {
            st.reveal = (st.reveal + REVEAL_STEP).min(SLOTS);
            redraw = true;
            // The chips and the footer come with the second batch of rows.
            let later = st.parts.as_ref().map(|p| [p.footer, p.chip_row]);
            for f in later.into_iter().flatten() {
                if let Some(mut n) = world.get_mut::<Node>(f) {
                    n.display = Display::Flex;
                }
            }
        }
    }
    if typed != last_query {
        let mut st = world.resource_mut::<PaletteState>();
        st.query = typed.clone();
        st.dirty = true;
        redraw = true;
    }
    if world.resource::<PaletteState>().dirty {
        redraw = true;
    }
    // The placeholder shows while the input is empty.
    let ph: Vec<Entity> = world
        .query_filtered::<Entity, With<PalettePlaceholder>>()
        .iter(world)
        .collect();
    for e in ph {
        if let Some(mut n) = world.get_mut::<Node>(e) {
            let want = if typed.is_empty() {
                Display::Flex
            } else {
                Display::None
            };
            if n.display != want {
                n.display = want;
            }
        }
    }
    if redraw {
        refresh(world);
    }
}

// ---- input --------------------------------------------------------------------------------------

/// The keys of the palette, answered on the input's own hop (the text input consumes `Up` and
/// `Down`) and on the panel's (`Esc` bubbles).
pub(crate) fn on_palette_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    state: Res<PaletteState>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let Some(parts) = &state.parts else { return };
    let hop = ev.event_target();
    if ev.input.state != ButtonState::Pressed {
        return;
    }
    let on_input = hop == parts.input;
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    match ev.input.logical_key {
        Key::Escape => {
            ev.propagate(false);
            commands.queue(close);
        }
        Key::ArrowDown if on_input && ev.original_event_target() == hop => {
            commands.queue(|w: &mut World| step(w, 1));
        }
        Key::ArrowUp if on_input && ev.original_event_target() == hop => {
            commands.queue(|w: &mut World| step(w, -1));
        }
        Key::Enter if on_input => {
            ev.propagate(false);
            commands.queue(move |w: &mut World| run_selected(w, shift));
        }
        Key::Tab if on_input => {
            ev.propagate(false);
            commands.queue(complete);
        }
        _ => {}
    }
}

fn step(world: &mut World, dir: i32) {
    {
        let mut st = world.resource_mut::<PaletteState>();
        move_selection(&mut st, dir);
    }
    refresh(world);
}

/// `Tab`: the typed text becomes the highlighted command's title.
fn complete(world: &mut World) {
    let (input, title) = {
        let st = world.resource::<PaletteState>();
        let Some(p) = &st.parts else { return };
        let title = match st.rows.get(st.selected) {
            Some(Row::Item { entry, .. }) => Some(st.entries[*entry].cmd.title.clone()),
            _ => None,
        };
        (p.input, title)
    };
    if let Some(title) = title
        && let Some(mut e) = world.get_mut::<EditableText>(input)
    {
        e.editor_mut().set_text(&title);
        e.queue_edit(bevy::text::TextEdit::TextEnd(false));
    }
    // `Tab` also reaches the tab navigation of the page behind (the Details search took the
    // focus, and the next keys typed into it): the palette keeps its input focused.
    world
        .resource_mut::<InputFocus>()
        .set(input, FocusCause::Navigated);
}

/// Runs the highlighted command and closes the palette (`keep_open` keeps it).
pub fn run_selected(world: &mut World, keep_open: bool) {
    let (cmd, no_match) = {
        let st = world.resource::<PaletteState>();
        match st.rows.get(st.selected) {
            Some(Row::Item { entry, .. }) => (Some(st.entries[*entry].cmd.clone()), false),
            Some(Row::NoMatch(_)) => (None, true),
            _ => (None, false),
        }
    };
    if no_match {
        // "Search all panels?": widen the filter.
        let mut st = world.resource_mut::<PaletteState>();
        if st.filter != Some(Filter::All) {
            st.filter = Some(Filter::All);
            st.dirty = true;
        }
        return;
    }
    let Some(cmd) = cmd else { return };
    if !keep_open {
        close(world);
    }
    // The prefs remember it.
    {
        let mut prefs = world.resource_mut::<UiPrefs>();
        let id = cmd.id.to_string();
        let mut recents = prefs.recents.clone();
        recents.retain(|r| *r != id);
        recents.insert(0, id.clone());
        recents.truncate(RECENTS_KEPT);
        if recents != prefs.recents {
            prefs.recents = recents;
        }
        *prefs.usage.entry(id).or_insert(0) += 1;
    }
    (cmd.run)(world);
    if keep_open {
        let mut st = world.resource_mut::<PaletteState>();
        st.dirty = true;
        // The command may have moved the focus (a setting that rebuilds the panels): the
        // palette stays open to be typed in, so its input takes the focus back.
        if let Some(i) = st.input() {
            world
                .resource_mut::<InputFocus>()
                .set(i, FocusCause::Navigated);
        }
    }
}

/// A click on a row runs it.
pub(crate) fn on_row_click(
    mut ev: On<PointerClick>,
    slots: Query<&PaletteSlot>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(slot) = slots.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let i = slot.0;
    commands.queue(move |w: &mut World| {
        {
            let mut st = w.resource_mut::<PaletteState>();
            let row = st.first + i;
            if row < st.rows.len() && !matches!(st.rows[row], Row::Header(_)) {
                st.selected = row;
            } else {
                return;
            }
        }
        run_selected(w, false);
    });
}

/// The pointer over a row highlights it.
pub(crate) fn on_row_hover(
    ev: On<PointerOver>,
    slots: Query<&PaletteSlot>,
    mut commands: Commands,
) {
    let Ok(slot) = slots.get(ev.entity) else {
        return;
    };
    let i = slot.0;
    commands.queue(move |w: &mut World| {
        let changed = {
            let mut st = w.resource_mut::<PaletteState>();
            let row = st.first + i;
            if row < st.rows.len() && !matches!(st.rows[row], Row::Header(_)) && st.selected != row
            {
                st.selected = row;
                true
            } else {
                false
            }
        };
        if changed {
            refresh(w);
        }
    });
}

/// A press outside the panel (on the scrim) closes the palette; a press on the panel keeps the
/// input focused.
pub(crate) fn on_scrim_press(
    mut ev: On<PointerPress>,
    scrims: Query<(), With<PaletteScrim>>,
    panels: Query<(), With<PalettePanel>>,
    state: Res<PaletteState>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    if scrims.contains(ev.entity) && ev.original_event_target() == ev.entity {
        ev.propagate(false);
        commands.queue(close);
    } else if panels.contains(ev.entity)
        && let Some(i) = state.input()
    {
        commands.queue(move |w: &mut World| {
            w.resource_mut::<InputFocus>().set(i, FocusCause::Navigated);
        });
    }
}

/// A chip was clicked: it is the filter (clicking the active one goes back to All).
pub(crate) fn on_chip_click(
    ev: On<ValueChange<bool>>,
    chips: Query<&PaletteChip>,
    mut state: ResMut<PaletteState>,
) {
    let Ok(chip) = chips.get(ev.source) else {
        return;
    };
    let want = if ev.value { chip.0 } else { Filter::All };
    if state.filter != Some(want) {
        state.filter = Some(want);
        state.dirty = true;
    }
    // Chips are radio buttons: the next refresh sets the others, and this one if it went off.
    state.dirty = true;
}

/// Whether a command is about what the user is looking at, for the tests.
pub fn is_contextual(world: &World, c: &Command) -> bool {
    c.is_contextual(world) && c.scope != Scope::Global
}
