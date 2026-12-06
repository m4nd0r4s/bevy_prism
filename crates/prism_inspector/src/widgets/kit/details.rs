//! `DetailsPanel` (`docs/ux-overhaul-proposal.md` §5.1): the panel Materials, Particles, VFX, the
//! graph settings and the node inspector share.
//!
//! A **search field** (`/` focuses it) filters rows by name, doc and category (a subsequence
//! match); a row of **filter chips** (`All`, `Modified n`, `Favorites`, `Overrides`); a
//! **favorites** section at the top (a row's menu: *Add to favorites*, kept per panel and object
//! type in [`UiPrefs`]); the **categories**, opened where something is
//! modified when the panel first shows ("expand modified"), their rows spawned only while open;
//! and an **Advanced** expander for the rows a category keeps out of the way.
//!
//! The panel is built from a [`DetailsSpec`]: categories of [`RowSpec`]s, each row a label, a doc
//! and a **builder** that spawns its value control (given the `TestId` it must use, so a favorite
//! shown twice has two distinct ids). The host owns the values; the panel owns what is shown.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::Arc;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::InputFocus;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::ValueChange;

use super::chip::{ChipButton, spawn_chip_button};
use super::common::{inert, tid};
use super::row::{
    Builder, CategoryToggled, PropertyRow, RowAction, RowInit, ValueSource, set_expanded,
    spawn_category, spawn_property_row,
};
use super::search::{SearchChanged, focus as focus_search, spawn_search_field};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{DetailsPrefs, Pillar, PrismTheme, TextRole, UiPrefs, token};

/// Spawns a row's value control: `(commands, slot, test_id)`.
pub type RowBuilder = Arc<dyn Fn(&mut Commands, Entity, &str) + Send + Sync + 'static>;

/// A row of a category.
#[derive(Clone)]
pub struct RowSpec {
    /// A stable id (`roughness`): the favorites and the `TestId`s are built from it.
    pub id: String,
    /// The label.
    pub label: String,
    /// The field's doc: the label's tooltip and part of what the search matches.
    pub doc: Option<String>,
    /// The value differs from its default or file.
    pub modified: bool,
    /// Where the value comes from.
    pub source: Option<ValueSource>,
    /// Why the row is disabled.
    pub disabled: Option<String>,
    /// The value control is wide (an editor): it takes a line under the label.
    pub wide: bool,
    /// Spawns the value control.
    pub build: RowBuilder,
}

impl std::fmt::Debug for RowSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowSpec")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// A category of rows.
#[derive(Clone, Debug)]
pub struct CategorySpec {
    /// A stable id (`surface`).
    pub id: String,
    /// The title.
    pub title: String,
    /// The rows.
    pub rows: Vec<RowSpec>,
    /// The rows behind the *Advanced* expander.
    pub advanced: Vec<RowSpec>,
}

/// What a panel shows.
#[derive(Clone, Debug)]
pub struct DetailsSpec {
    /// The panel and object type (`materials.Look`): what the prefs are kept under.
    pub key: String,
    /// The pillar: the accent of the panel.
    pub pillar: Pillar,
    /// The categories.
    pub categories: Vec<CategorySpec>,
}

/// The filter chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Everything.
    All,
    /// The modified rows.
    Modified,
    /// The favorites.
    Favorites,
    /// The overridden rows.
    Overrides,
}

/// A Details panel.
#[derive(Component, Clone, Debug)]
pub struct DetailsPanel {
    /// What it shows.
    pub spec: Arc<DetailsSpec>,
    /// The search text.
    pub search: String,
    /// The filter.
    pub filter: Filter,
    /// The categories the user opened (by id).
    pub expanded: BTreeSet<String>,
    /// The categories the user closed although they open by default.
    pub collapsed: BTreeSet<String>,
    /// The favorite rows (by id).
    pub favorites: BTreeSet<String>,
    /// The *Advanced* rows show.
    pub show_advanced: bool,
    /// The theme the rows are built with (its density sets their sizes).
    pub theme: PrismTheme,
    search_field: Entity,
    chips: [Entity; 4],
    content: Entity,
    dirty: bool,
    first: bool,
}

impl DetailsPanel {
    /// The search field.
    pub fn search_field(&self) -> Entity {
        self.search_field
    }

    /// The entity that holds the favorites section and the categories.
    pub fn content(&self) -> Entity {
        self.content
    }

    /// Opens every category (next frame).
    pub fn expand_all(&mut self) {
        let all: BTreeSet<String> = self.spec.categories.iter().map(|c| c.id.clone()).collect();
        // Asking again changes nothing (a script may ask every frame until its control exists).
        if self.expanded == all && self.collapsed.is_empty() {
            return;
        }
        self.expanded = all;
        self.collapsed.clear();
        self.dirty = true;
    }

    /// Closes every category (next frame).
    pub fn collapse_all(&mut self) {
        let all: BTreeSet<String> = self.spec.categories.iter().map(|c| c.id.clone()).collect();
        if self.collapsed == all && self.expanded.is_empty() {
            return;
        }
        self.collapsed = all;
        self.expanded.clear();
        self.dirty = true;
    }

    /// Chooses a filter chip (next frame).
    pub fn set_filter(&mut self, filter: Filter) {
        if self.filter != filter {
            self.filter = filter;
            self.dirty = true;
        }
    }

    /// Rebuilds the content next frame (the host changed the spec's values or rows).
    pub fn rebuild(&mut self) {
        self.dirty = true;
    }

    /// Replaces what the panel shows (an object of another type was selected).
    pub fn set_spec(&mut self, spec: Arc<DetailsSpec>, prefs: &UiPrefs) {
        self.spec = spec;
        self.load(prefs);
        self.first = true;
        self.dirty = true;
    }

    fn load(&mut self, prefs: &UiPrefs) {
        let p = prefs
            .details
            .get(&self.spec.key)
            .cloned()
            .unwrap_or_default();
        self.expanded = p.expanded.into_iter().collect();
        self.collapsed = p.collapsed.into_iter().collect();
        self.favorites = p.favorites.into_iter().collect();
    }

    fn visible_rows<'a>(&'a self, cat: &'a CategorySpec) -> (Vec<&'a RowSpec>, usize) {
        let searching = !self.search.trim().is_empty();
        let pass = |r: &RowSpec| self.row_passes(cat, r);
        let mut rows: Vec<&RowSpec> = cat.rows.iter().filter(|r| pass(r)).collect();
        let advanced: Vec<&RowSpec> = cat.advanced.iter().filter(|r| pass(r)).collect();
        let hidden = if self.show_advanced || searching {
            rows.extend(advanced);
            0
        } else {
            advanced.len()
        };
        (rows, hidden)
    }

    fn row_passes(&self, cat: &CategorySpec, r: &RowSpec) -> bool {
        let filter_ok = match self.filter {
            Filter::All => true,
            Filter::Modified => r.modified,
            Filter::Favorites => self.favorites.contains(&r.id),
            Filter::Overrides => r.source == Some(ValueSource::Overridden),
        };
        if !filter_ok {
            return false;
        }
        let needle = self.search.trim();
        needle.is_empty()
            || fuzzy(needle, &r.label)
            || r.doc.as_deref().is_some_and(|d| fuzzy(needle, d))
            || fuzzy(needle, &cat.title)
    }
}

/// A subsequence match: every letter of `needle` appears in `hay` in order (case-insensitive).
pub fn fuzzy(needle: &str, hay: &str) -> bool {
    let mut h = hay.chars().flat_map(char::to_lowercase);
    needle
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace())
        .all(|n| h.any(|c| c == n))
}

/// The id of the [`RowSpec`] a row was built from: a host that pushes new values into live rows
/// (the model changed, the structure did not) finds the row by it.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct RowKey(pub String);

/// The field's doc, kept on its row for the *Documentation* entry of the row menu.
#[derive(Component, Clone, Debug)]
pub struct RowDoc(pub Option<String>);

/// A chip of the filter row.
#[derive(Component, Clone, Copy, Debug)]
pub struct FilterChip {
    panel: Entity,
    filter: Filter,
}

/// Spawns a Details panel under `parent` and fills it from `spec`.
pub fn spawn_details_panel(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    spec: Arc<DetailsSpec>,
    prefs: &UiPrefs,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                ..default()
            },
            TabGroup::default(),
            tid(id.clone()),
            ChildOf(parent),
            Name::new("details panel"),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(10.0), Val::Px(6.0)),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let search_row = commands
        .spawn((
            Node {
                column_gap: Val::Px(8.0),
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(head),
        ))
        .id();
    let search_field = spawn_search_field(
        commands,
        theme,
        search_row,
        format!("{id}.search"),
        "Search properties",
    );
    commands.queue(move |w: &mut World| {
        if let Some(mut f) = w.get_mut::<super::search::SearchField>(search_field) {
            f.slash = true;
        }
    });
    let chip_row = commands
        .spawn((
            Node {
                column_gap: Val::Px(6.0),
                align_items: AlignItems::Center,
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
            ChildOf(head),
        ))
        .id();
    let mut chips = [Entity::PLACEHOLDER; 4];
    for (i, (f, label, name)) in [
        (Filter::All, "All", "all"),
        (Filter::Modified, "Modified", "modified"),
        (Filter::Favorites, "Favorites", "favorites"),
        (Filter::Overrides, "Overrides", "overrides"),
    ]
    .into_iter()
    .enumerate()
    {
        let icon = (f == Filter::Favorites).then_some(Icon::Star);
        let e = spawn_chip_button(
            commands,
            theme,
            chip_row,
            format!("{id}.filter.{name}"),
            label,
            icon,
            f == Filter::All,
        );
        commands.entity(e).try_insert(FilterChip {
            panel: root,
            filter: f,
        });
        chips[i] = e;
    }
    let content = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let mut panel = DetailsPanel {
        spec,
        search: String::new(),
        filter: Filter::All,
        expanded: BTreeSet::new(),
        collapsed: BTreeSet::new(),
        favorites: BTreeSet::new(),
        show_advanced: false,
        theme: theme.clone(),
        search_field,
        chips,
        content,
        dirty: true,
        first: true,
    };
    panel.load(prefs);
    commands.entity(root).try_insert(panel);
    root
}

/// The categories that open on their own: the ones with a modified row (§5.1, "expand
/// modified"), or the first when none is.
fn opens_by_default(spec: &DetailsSpec, i: usize) -> bool {
    let any = spec
        .categories
        .iter()
        .any(|c| c.rows.iter().chain(&c.advanced).any(|r| r.modified));
    if any {
        spec.categories[i]
            .rows
            .iter()
            .chain(&spec.categories[i].advanced)
            .any(|r| r.modified)
    } else {
        i == 0
    }
}

/// Rebuilds the content of the panels that are dirty.
pub(super) fn rebuild(
    mut panels: Query<(Entity, &mut DetailsPanel)>,
    children: Query<&Children>,
    mut chips: Query<&mut ChipButton>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    for (root, mut p) in &mut panels {
        if !p.dirty {
            continue;
        }
        p.dirty = false;
        p.first = false;
        // The chips follow the filter.
        for (i, f) in [
            Filter::All,
            Filter::Modified,
            Filter::Favorites,
            Filter::Overrides,
        ]
        .into_iter()
        .enumerate()
        {
            if let Ok(mut c) = chips.get_mut(p.chips[i]) {
                let on = p.filter == f;
                if c.on != on {
                    c.on = on;
                }
                if c.pillar != p.spec.pillar {
                    c.pillar = p.spec.pillar;
                }
            }
        }
        // The count on the Modified chip.
        let modified_rows = p
            .spec
            .categories
            .iter()
            .flat_map(|c| c.rows.iter().chain(&c.advanced))
            .filter(|r| r.modified)
            .count();
        if let Ok(c) = chips.get(p.chips[1])
            && let Ok(mut t) = texts.get_mut(c.label)
        {
            let want = if modified_rows > 0 {
                format!("Modified {modified_rows}")
            } else {
                "Modified".to_string()
            };
            if t.0 != want {
                t.0 = want;
            }
        }
        // Drop what was there.
        if let Ok(kids) = children.get(p.content) {
            for k in kids.iter() {
                commands.entity(k).try_despawn();
            }
        }
        let spec = p.spec.clone();
        let theme = p.theme.clone();
        let searching = !p.search.trim().is_empty() || p.filter != Filter::All;
        let key = spec.key.clone();
        let content = p.content;
        // Favorites first.
        let favs: Vec<(&CategorySpec, &RowSpec)> = spec
            .categories
            .iter()
            .flat_map(|c| c.rows.iter().chain(&c.advanced).map(move |r| (c, r)))
            .filter(|(c, r)| p.favorites.contains(&r.id) && p.row_passes(c, r))
            .collect();
        if !favs.is_empty() && p.filter != Filter::Favorites {
            spawn_section_header(
                &mut commands,
                &theme,
                spec.pillar,
                content,
                "Favorites",
                Some(Icon::Star),
            );
            for (_, r) in favs {
                spawn_row(&mut commands, &theme, content, &spec, r, &p, true);
            }
        }
        let mut hidden_total = 0;
        for (i, cat) in spec.categories.iter().enumerate() {
            let (rows, hidden) = p.visible_rows(cat);
            hidden_total += hidden;
            if rows.is_empty() {
                continue;
            }
            let modified = rows.iter().any(|r| r.modified);
            let default_open = opens_by_default(&spec, i);
            let open = if searching {
                true
            } else if p.collapsed.contains(&cat.id) {
                false
            } else {
                p.expanded.contains(&cat.id) || default_open
            };
            let rows_owned: Vec<RowSpec> = rows.into_iter().cloned().collect();
            let count = rows_owned.len();
            let builder: Builder = {
                let (theme, spec) = (theme.clone(), spec.clone());
                let favorites = p.favorites.clone();
                Arc::new(move |commands: &mut Commands, content: Entity| {
                    for r in &rows_owned {
                        spawn_row_plain(
                            commands,
                            &theme,
                            content,
                            &spec,
                            r,
                            favorites.contains(&r.id),
                            false,
                        );
                    }
                })
            };
            let cat_e = spawn_category(
                &mut commands,
                &theme,
                content,
                format!("{}.cat.{}", "details", cat.id),
                &cat.title,
                count,
                open,
                builder,
            );
            commands.entity(cat_e).try_insert(CategoryOf {
                panel: root,
                id: cat.id.clone(),
            });
            let pillar = spec.pillar;
            commands.queue(move |w: &mut World| {
                if let Some(mut c) = w.get_mut::<super::row::Category>(cat_e) {
                    c.modified = modified;
                    c.pillar = pillar;
                }
            });
        }
        // The Advanced expander.
        let has_advanced = spec.categories.iter().any(|c| !c.advanced.is_empty());
        if has_advanced && !searching {
            let bar = commands
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(6.0),
                        padding: UiRect::axes(Val::Px(14.0), Val::Px(10.0)),
                        border: UiRect::top(Val::Px(1.0)),
                        ..default()
                    },
                    bevy::feathers::theme::ThemeBorderColor(token::BORDER_SUBTLE),
                    ChildOf(content),
                ))
                .id();
            let chip = spawn_chip_button(
                &mut commands,
                &theme,
                bar,
                "details.advanced",
                "Advanced",
                Some(Icon::ChevronDown),
                p.show_advanced,
            );
            commands
                .entity(chip)
                .try_insert(AdvancedChip { panel: root });
            let note = if p.show_advanced {
                String::new()
            } else if hidden_total > 0 {
                format!("{hidden_total} hidden fields")
            } else {
                "No advanced fields match".to_string()
            };
            commands.spawn((
                Text::new(note),
                theme.text(TextRole::Caption),
                bevy::feathers::theme::ThemeTextColor(token::TEXT_TERTIARY),
                inert(),
                ChildOf(bar),
            ));
        }
        if spec
            .categories
            .iter()
            .all(|c| p.visible_rows(c).0.is_empty())
        {
            let (title, sentence) = if p.filter == Filter::Favorites && p.search.trim().is_empty() {
                (
                    "No favorites yet".to_string(),
                    "Right click a field and choose Add to favorites".to_string(),
                )
            } else {
                (
                    format!("No match for \"{}\"", p.search.trim()),
                    "Try a shorter word, or clear the filter".to_string(),
                )
            };
            super::state::spawn_empty_state(
                &mut commands,
                &theme,
                content,
                "details.empty",
                Icon::Search,
                &title,
                &sentence,
                None,
            );
        }
        let _ = key;
    }
}

/// Which panel and which spec category an open `Category` belongs to.
#[derive(Component, Clone, Debug)]
pub struct CategoryOf {
    panel: Entity,
    id: String,
}

/// The Advanced chip.
#[derive(Component, Clone, Copy, Debug)]
pub struct AdvancedChip {
    panel: Entity,
}

fn spawn_section_header(
    commands: &mut Commands,
    theme: &PrismTheme,
    pillar: Pillar,
    parent: Entity,
    title: &str,
    icon: Option<Icon>,
) {
    let h = commands
        .spawn((
            Node {
                height: Val::Px(theme.metrics().field + 2.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(0.0)),
                ..default()
            },
            BackgroundColor(theme.tinted(token::SURFACE_BASE, pillar.accent(), 0.05)),
            inert(),
            ChildOf(parent),
        ))
        .id();
    if let Some(i) = icon {
        commands.spawn((
            Text::new(i.glyph().to_string()),
            theme.icon(12.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            ChildOf(h),
        ));
    }
    commands.spawn((
        Text::new(title.to_uppercase()),
        theme.text(TextRole::CaptionStrong),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        inert(),
        ChildOf(h),
    ));
}

fn spawn_row(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    spec: &DetailsSpec,
    r: &RowSpec,
    p: &DetailsPanel,
    favorite_copy: bool,
) {
    spawn_row_plain(
        commands,
        theme,
        parent,
        spec,
        r,
        p.favorites.contains(&r.id),
        favorite_copy,
    );
}

fn spawn_row_plain(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    spec: &DetailsSpec,
    r: &RowSpec,
    favorite: bool,
    favorite_copy: bool,
) {
    let prefix = if favorite_copy { "fav" } else { "row" };
    let (row, slot) = spawn_property_row(
        commands,
        theme,
        parent,
        format!("{prefix}.{}", r.id),
        &r.label,
        spec.pillar,
        r.doc.as_deref(),
        RowInit {
            modified: Some(r.modified),
            disabled: r.disabled.clone(),
            source: r.source,
            path: Some(format!("{}.{}", spec.key, r.id)),
            favorite,
            wide: r.wide,
        },
    );
    commands
        .entity(row)
        .try_insert((RowKey(r.id.clone()), RowDoc(r.doc.clone())));
    let id = format!("{prefix}.{}.value", r.id);
    (r.build)(commands, slot, &id);
}

// ---- observers ------------------------------------------------------------------------------------------

pub(super) fn on_search(
    ev: On<SearchChanged>,
    mut panels: Query<&mut DetailsPanel>,
    parents: Query<&ChildOf>,
) {
    // The search field is a child of a row that is a child of the head, a child of the panel.
    for a in parents.iter_ancestors(ev.entity) {
        if let Ok(mut p) = panels.get_mut(a)
            && p.search_field == ev.entity
        {
            if p.search != ev.text {
                p.search.clone_from(&ev.text);
                p.dirty = true;
            }
            return;
        }
    }
}

pub(super) fn on_filter(
    ev: On<ValueChange<bool>>,
    chips: Query<&FilterChip>,
    advanced: Query<&AdvancedChip>,
    mut panels: Query<&mut DetailsPanel>,
) {
    if let Ok(c) = chips.get(ev.source)
        && let Ok(mut p) = panels.get_mut(c.panel)
    {
        // Choosing a chip that is already on keeps it on; another chip replaces the filter.
        let want = if ev.value { c.filter } else { Filter::All };
        if p.filter != want {
            p.filter = want;
        }
        p.dirty = true;
    }
    if let Ok(a) = advanced.get(ev.source)
        && let Ok(mut p) = panels.get_mut(a.panel)
    {
        p.show_advanced = ev.value;
        p.dirty = true;
    }
}

/// The row menu's *Add to favorites*.
pub(super) fn on_row_action(
    ev: On<RowAction>,
    docs: Query<&RowDoc>,
    mut commands: Commands,
    rows: Query<&PropertyRow>,
    parents: Query<&ChildOf>,
    mut panels: Query<&mut DetailsPanel>,
    mut prefs: ResMut<UiPrefs>,
) {
    let Ok(row) = rows.get(ev.entity) else {
        return;
    };
    // `Documentation`: the field's doc comment as a toast (the tooltip says the same on hover).
    if ev.id == "docs" {
        let doc = docs.get(ev.entity).ok().and_then(|d| d.0.clone());
        commands.trigger(super::toast::ShowToast::info(
            row.label.clone(),
            doc.unwrap_or_else(|| "This field has no documentation yet.".to_string()),
        ));
        return;
    }
    if ev.id != "favorite" {
        return;
    }
    let Some(path) = &row.path else {
        return;
    };
    for a in parents.iter_ancestors(ev.entity) {
        let Ok(mut p) = panels.get_mut(a) else {
            continue;
        };
        let id = path
            .strip_prefix(&format!("{}.", p.spec.key))
            .unwrap_or(path)
            .to_string();
        if !p.favorites.remove(&id) {
            p.favorites.insert(id);
        }
        p.dirty = true;
        save(&p, &mut prefs);
        return;
    }
}

/// Remembers which categories the panel has open (per panel and object type), as a click on a
/// header does.
pub fn persist(world: &mut World, panel: Entity) {
    let Some(p) = world.get::<DetailsPanel>(panel).cloned() else {
        return;
    };
    if let Some(mut prefs) = world.get_resource_mut::<UiPrefs>() {
        save(&p, &mut prefs);
    }
}

fn save(p: &DetailsPanel, prefs: &mut UiPrefs) {
    let entry = DetailsPrefs {
        expanded: p.expanded.iter().cloned().collect(),
        collapsed: p.collapsed.iter().cloned().collect(),
        favorites: p.favorites.iter().cloned().collect(),
    };
    if prefs.details.get(&p.spec.key) != Some(&entry) {
        prefs.details.insert(p.spec.key.clone(), entry);
    }
}

/// The user opened or closed a category: the panel remembers it.
pub(super) fn on_category_toggled(
    ev: On<CategoryToggled>,
    cats: Query<&CategoryOf>,
    mut panels: Query<&mut DetailsPanel>,
    mut prefs: ResMut<UiPrefs>,
) {
    let Ok(c) = cats.get(ev.entity) else {
        return;
    };
    let Ok(mut p) = panels.get_mut(c.panel) else {
        return;
    };
    let searching = !p.search.trim().is_empty() || p.filter != Filter::All;
    if searching {
        return;
    }
    if ev.expanded {
        p.collapsed.remove(&c.id);
        p.expanded.insert(c.id.clone());
    } else {
        p.expanded.remove(&c.id);
        p.collapsed.insert(c.id.clone());
    }
    save(&p, &mut prefs);
}

/// `/` focuses the search field of the panel that has the focus or the pointer.
pub(super) fn slash_focuses_search(
    mut input: MessageReader<KeyboardInput>,
    focus: Res<InputFocus>,
    hover: Res<HoverMap>,
    panels: Query<(Entity, &DetailsPanel)>,
    parents: Query<&ChildOf>,
    typing: Query<(), With<EditableText>>,
    mut commands: Commands,
) {
    let slash = input
        .read()
        .any(|k| k.state == ButtonState::Pressed && k.logical_key == Key::Character("/".into()));
    if !slash || focus.get().is_some_and(|f| typing.contains(f)) {
        return;
    }
    let inside = |mut e: Entity| {
        loop {
            if panels.contains(e) {
                return Some(e);
            }
            e = parents.get(e).ok()?.parent();
        }
    };
    let panel = focus.get().and_then(inside).or_else(|| {
        hover
            .get(&PointerId::Mouse)
            .and_then(|h| h.keys().find_map(|e| inside(*e)))
    });
    if let Some(panel) = panel
        && let Ok((_, p)) = panels.get(panel)
    {
        let field = p.search_field;
        commands.queue(move |w: &mut World| focus_search(w, field));
    }
}

/// Opens the categories that the next rebuild marks (kept for the host: collapse everything).
pub fn collapse_all(world: &mut World, panel: Entity) {
    let cats: Vec<Entity> = world
        .query::<(Entity, &CategoryOf)>()
        .iter(world)
        .filter(|(_, c)| c.panel == panel)
        .map(|(e, _)| e)
        .collect();
    for c in cats {
        set_expanded(world, c, false);
    }
}
