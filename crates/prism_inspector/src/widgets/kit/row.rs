//! `PropertyRow` and `Category` (`docs/ux-overhaul-proposal.md` §5.1): the rows of a Details panel
//! and the collapsible groups they sit in.
//!
//! A **`PropertyRow`** is `[reset ↺] [label] [value control] [source dot] [lock]`: the label column
//! is 38% of the row; a **2 px bar in the accent color** marks a value that differs from its
//! default, and the **reset arrow shows only then** (it names the default in its tooltip; `Shift`
//! +click resets the whole category); a row whose edit condition is false is dimmed, locked, and
//! says why in its tooltip; the tooltip is the field's doc. A row has a **field menu** (§3.5: copy,
//! paste, reset, copy path, favorites, documentation) on a secondary click and on `Shift+F10`.
//! An invalid edit shows its reason under the row in `status.error` (§6.3).
//!
//! A **`Category`** is a header with a chevron, a count, and a dot when something inside is
//! modified. **Collapsed means not spawned**: the rows of a category exist only while it is open
//! (the builder runs on expand, the rows despawn on collapse), so a panel of 60 fields in six
//! categories costs six headers (at most 6 entities each) until one opens. `Alt`+click opens one
//! and closes the others.

use std::borrow::Cow;
use std::sync::Arc;

use bevy::feathers::focus::FocusIndicator;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::window::SystemCursorIcon;

use super::common::{FieldError, KitClipboard, Modified, Mods, ResetValue, inert, set, tid};
use super::keys::{CopyValue, KitField, PasteValue};
use super::menu::{ContextMenu, MenuChosen, MenuEntry, MenuItem};
use super::number::NumberField;
use super::tooltip::Tooltip;
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, token};

/// Where a value comes from (§6.4): the colored dot in a row, with a legend tooltip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueSource {
    /// Read from the file.
    File,
    /// Inherited from a parent.
    Inherited,
    /// Overridden here.
    Overridden,
    /// Set from code.
    Code,
    /// The default.
    Default,
    /// Driven by something else (a `VfxPlayer` parameter set from code).
    Driven,
}

impl ValueSource {
    /// Every source.
    pub const ALL: [ValueSource; 6] = [
        ValueSource::File,
        ValueSource::Inherited,
        ValueSource::Overridden,
        ValueSource::Code,
        ValueSource::Default,
        ValueSource::Driven,
    ];

    /// The legend text.
    pub fn label(self) -> &'static str {
        match self {
            ValueSource::File => "From file",
            ValueSource::Inherited => "Inherited",
            ValueSource::Overridden => "Overridden",
            ValueSource::Code => "From code",
            ValueSource::Default => "Default",
            ValueSource::Driven => "Driven",
        }
    }

    /// The dot's color token.
    pub fn token(self) -> bevy::feathers::theme::ThemeToken {
        match self {
            ValueSource::File => token::STATUS_INFO,
            ValueSource::Inherited => token::ACCENT_GRAPH,
            ValueSource::Overridden => token::ACCENT_MATERIALS,
            ValueSource::Code => token::ACCENT_TOOLS,
            ValueSource::Default => token::TEXT_DISABLED,
            ValueSource::Driven => token::ACCENT_VFX,
        }
    }
}

/// A row of a Details panel.
#[derive(Component, Clone, Debug)]
pub struct PropertyRow {
    /// The label.
    pub label: String,
    /// The pillar whose accent marks a modified row.
    pub pillar: Pillar,
    /// The host says the value is modified (else the value control decides, when it can).
    pub modified: Option<bool>,
    /// Why the row is disabled (its edit condition is false).
    pub disabled: Option<String>,
    /// Where the value comes from.
    pub source: Option<ValueSource>,
    /// The property's path (`materials.rock.moss_amount`), for "Copy path".
    pub path: Option<String>,
    /// The row's slot: spawn the value control as its child.
    pub slot: Entity,
    bar: Entity,
    reset: Entity,
    label_text: Entity,
    dot: Entity,
    lock: Entity,
    error: Entity,
    is_favorite: bool,
    /// What the field holds in its file, as text for the tooltip (empty when the type has no
    /// short text), or `None` when there is no file to go back to: the field menu's *Reset to
    /// file value* is enabled by it.
    pub file: Option<String>,
}

impl PropertyRow {
    /// Whether the row shows as modified (the bar and the reset arrow), given what the value
    /// control reports.
    fn is_modified(&self, control_modified: bool) -> bool {
        self.modified.unwrap_or(control_modified)
    }
}

/// The reset arrow of a row.
#[derive(Component, Clone, Copy, Debug)]
pub struct RowReset {
    row: Entity,
}

/// A chosen entry of a row's menu that the host (the panel) answers: `favorite`, `reset_file`,
/// `docs`.
#[derive(EntityEvent, Clone, Debug)]
pub struct RowAction {
    /// The row.
    #[event_target]
    pub entity: Entity,
    /// The entry's id.
    pub id: Cow<'static, str>,
}

/// "Reset every modified field of this category" (`Shift`+click on a reset arrow).
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct ResetCategory {
    /// The category.
    #[event_target]
    pub entity: Entity,
}

/// The field menu of §3.5 for a row.
pub fn field_menu(favorite: bool, has_reset: bool, has_file: bool) -> ContextMenu {
    let mut e = vec![
        MenuEntry::new("copy", "Copy value")
            .icon(Icon::Copy)
            .shortcut("⌘C")
            .into(),
        MenuEntry::new("paste", "Paste value")
            .icon(Icon::Paste)
            .shortcut("⌘V")
            .into(),
        MenuItem::Separator,
        MenuEntry::new("reset", "Reset to default")
            .icon(Icon::Reset)
            .shortcut("⌫")
            .into(),
        MenuEntry::new("reset_file", "Reset to file value")
            .icon(Icon::File)
            .into(),
        MenuItem::Separator,
        MenuEntry::new(
            "favorite",
            if favorite {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
        )
        .icon(if favorite { Icon::StarOff } else { Icon::Star })
        .into(),
        MenuEntry::new("copy_path", "Copy path")
            .icon(Icon::Link)
            .into(),
        MenuEntry::new("docs", "Documentation")
            .icon(Icon::Book)
            .shortcut("F1")
            .into(),
    ];
    if !has_reset && let MenuItem::Entry(r) = &mut e[3] {
        r.enabled = false;
    }
    // *Reset to file value* needs a file value (the host says so with `PropertyRow::file`).
    if !has_file && let MenuItem::Entry(r) = &mut e[4] {
        r.enabled = false;
    }
    ContextMenu::new(e)
}

/// What a row starts with.
#[derive(Clone, Debug, Default)]
pub struct RowInit {
    /// The host's word on whether the value is modified.
    pub modified: Option<bool>,
    /// Why the row is disabled.
    pub disabled: Option<String>,
    /// Where the value comes from.
    pub source: Option<ValueSource>,
    /// The property's path.
    pub path: Option<String>,
    /// The row is a favorite.
    pub favorite: bool,
    /// The value control is **wide** (an editor): it takes a line of its own under the label
    /// instead of sharing the label's line.
    pub wide: bool,
}

/// Spawns a row under `parent`; returns `(row, slot)`: spawn the value control under the slot.
#[allow(clippy::too_many_arguments)]
pub fn spawn_property_row(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    label: &str,
    pillar: Pillar,
    doc: Option<&str>,
    init: RowInit,
) -> (Entity, Entity) {
    let id: Cow<'static, str> = id.into();
    let m = theme.metrics();
    let height = m.field + 4.0;
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                flex_shrink: 0.0,
                ..default()
            },
            tid(id.clone()),
            ChildOf(parent),
            Name::new("property row"),
        ))
        .id();
    let line = commands
        .spawn((
            Node {
                // At least the field's height: a color field with its linear numbers open is two
                // lines tall and the row grows with it instead of spilling over the next one.
                min_height: Val::Px(height),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::new(Val::Px(28.0), Val::Px(12.0), Val::Px(0.0), Val::Px(0.0)),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    let bar = commands
        .spawn((
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(3.0),
                bottom: Val::Px(3.0),
                width: Val::Px(2.0),
                border_radius: BorderRadius::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(theme.color(pillar.accent())),
            inert(),
            ChildOf(line),
        ))
        .id();
    let reset = commands
        .spawn((
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                left: Val::Px(2.0),
                top: Val::Px((height - m.hit) / 2.0),
                width: Val::Px(m.hit.max(24.0)),
                height: Val::Px(m.hit),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            EntityCursor::System(SystemCursorIcon::Pointer),
            Hovered::default(),
            TabIndex(0),
            FocusIndicator,
            RowReset { row: root },
            Tooltip::new("Reset to default"),
            tid(format!("{id}.reset")),
            ChildOf(line),
        ))
        .id();
    commands.spawn((
        Text::new(Icon::Reset.glyph().to_string()),
        theme.icon(14.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(pillar.accent())),
        inert(),
        ChildOf(reset),
    ));
    let mut label_text = commands.spawn((
        Text::new(label),
        theme.text(TextRole::Body),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        if init.wide {
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                overflow: Overflow::clip(),
                ..default()
            }
        } else {
            Node {
                width: Val::Percent(38.0),
                flex_shrink: 0.0,
                overflow: Overflow::clip(),
                ..default()
            }
        },
        ChildOf(line),
    ));
    label_text.insert(super::ellipsis::Ellipsis::new(label));
    if let Some(doc) = doc {
        label_text.insert(Tooltip::new(label).body(doc));
    }
    let label_text = label_text.id();
    let slot = commands
        .spawn((
            if init.wide {
                Node {
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(100.0),
                    min_width: Val::Px(0.0),
                    padding: UiRect::new(Val::Px(28.0), Val::Px(12.0), Val::Px(0.0), Val::Px(6.0)),
                    row_gap: Val::Px(4.0),
                    ..default()
                }
            } else {
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    ..default()
                }
            },
            ChildOf(if init.wide { root } else { line }),
        ))
        .id();
    let dot = commands
        .spawn((
            Node {
                display: Display::None,
                width: Val::Px(15.0),
                height: Val::Px(15.0),
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            ChildOf(line),
        ))
        .with_children(|d| {
            d.spawn((
                Node {
                    width: Val::Px(7.0),
                    height: Val::Px(7.0),
                    border_radius: BorderRadius::all(Val::Px(4.0)),
                    ..default()
                },
                BackgroundColor(theme.color(token::TEXT_DISABLED)),
                inert(),
            ));
        })
        .id();
    let lock = commands
        .spawn((
            Text::new(Icon::Lock.glyph().to_string()),
            theme.icon(12.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_DISABLED)),
            Node {
                display: Display::None,
                flex_shrink: 0.0,
                ..default()
            },
            inert(),
            ChildOf(line),
        ))
        .id();
    let error = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::STATUS_ERROR)),
            Node {
                display: Display::None,
                padding: UiRect::new(Val::Px(28.0), Val::Px(14.0), Val::Px(0.0), Val::Px(6.0)),
                ..default()
            },
            inert(),
            tid(format!("{id}.error")),
            ChildOf(root),
        ))
        .id();
    commands.entity(root).try_insert((
        PropertyRow {
            label: label.to_string(),
            pillar,
            modified: init.modified,
            disabled: init.disabled,
            source: init.source,
            path: init.path,
            slot,
            bar,
            reset,
            label_text,
            dot,
            lock,
            error,
            is_favorite: init.favorite,
            file: None,
        },
        field_menu(init.favorite, true, false),
    ));
    (root, slot)
}

/// The value control(s) of a row: the slot's children that carry [`KitField`].
fn controls(
    row: &PropertyRow,
    children: &Query<&Children>,
    fields: &Query<(), With<KitField>>,
) -> Vec<Entity> {
    children
        .get(row.slot)
        .map(|c| c.iter().filter(|e| fields.contains(*e)).collect())
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_reset_click(
    mut ev: On<PointerClick>,
    resets: Query<&RowReset>,
    rows: Query<&PropertyRow>,
    children: Query<&Children>,
    fields: Query<(), With<KitField>>,
    parents: Query<&ChildOf>,
    cats: Query<(), With<Category>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(r) = resets.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    reset_row(
        r.row,
        &rows,
        &children,
        &fields,
        &parents,
        &cats,
        Mods::read(&keys),
        &mut commands,
    );
}

#[allow(clippy::too_many_arguments)]
fn reset_row(
    row: Entity,
    rows: &Query<&PropertyRow>,
    children: &Query<&Children>,
    fields: &Query<(), With<KitField>>,
    parents: &Query<&ChildOf>,
    cats: &Query<(), With<Category>>,
    mods: Mods,
    commands: &mut Commands,
) {
    if mods.shift {
        // The whole category.
        if let Some(cat) = parents.iter_ancestors(row).find(|a| cats.contains(*a)) {
            commands.trigger(ResetCategory { entity: cat });
            return;
        }
    }
    if let Ok(r) = rows.get(row) {
        let ctl = controls(r, children, fields);
        // A row whose value is an editor has no kit control to reset: the host answers.
        if ctl.is_empty() {
            commands.trigger(RowAction {
                entity: row,
                id: Cow::Borrowed("reset"),
            });
        }
        for c in ctl {
            commands.trigger(ResetValue { entity: c });
        }
    }
}

/// `Enter` or `Space` on a focused reset arrow.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_reset_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    resets: Query<&RowReset>,
    rows: Query<&PropertyRow>,
    children: Query<&Children>,
    fields: Query<(), With<KitField>>,
    parents: Query<&ChildOf>,
    cats: Query<(), With<Category>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(r) = resets.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed
        || ev.original_event_target() != hop
        || !matches!(ev.input.logical_key, Key::Enter | Key::Space)
    {
        return;
    }
    ev.propagate(false);
    reset_row(
        r.row,
        &rows,
        &children,
        &fields,
        &parents,
        &cats,
        Mods::read(&keys),
        &mut commands,
    );
}

/// An entry of a row's field menu.
#[allow(clippy::too_many_arguments)]
pub(super) fn on_menu_chosen(
    ev: On<MenuChosen>,
    rows: Query<&PropertyRow>,
    children: Query<&Children>,
    fields: Query<(), With<KitField>>,
    mut clip: ResMut<KitClipboard>,
    mut system: Option<ResMut<bevy::clipboard::Clipboard>>,
    mut commands: Commands,
) {
    let Ok(row) = rows.get(ev.entity) else {
        return;
    };
    let id = ev.id.clone();
    match &*id {
        "copy" => {
            for c in controls(row, &children, &fields) {
                commands.trigger(CopyValue {
                    entity: c,
                    whole: false,
                });
            }
        }
        "paste" => {
            for c in controls(row, &children, &fields) {
                commands.trigger(PasteValue {
                    entity: c,
                    whole: false,
                });
            }
        }
        "reset" => {
            let ctl = controls(row, &children, &fields);
            if ctl.is_empty() {
                commands.trigger(RowAction {
                    entity: ev.entity,
                    id,
                });
            }
            for c in ctl {
                commands.trigger(ResetValue { entity: c });
            }
        }
        "copy_path" => {
            if let Some(p) = &row.path {
                clip.copy(p, system.as_deref_mut());
            }
        }
        _ => {
            commands.trigger(RowAction {
                entity: ev.entity,
                id,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn style_rows(
    theme: Res<PrismTheme>,
    rows: Query<&PropertyRow>,
    children: Query<&Children>,
    fields: Query<(), With<KitField>>,
    modified: Query<(), With<Modified>>,
    errors: Query<&FieldError>,
    numbers: Query<&NumberField>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    mut colors: Query<&mut BackgroundColor>,
    mut tips: Query<&mut Tooltip, Without<PropertyRow>>,
    hovered: Query<&Hovered>,
) {
    for row in &rows {
        let ctl = controls(row, &children, &fields);
        let control_modified = ctl.iter().any(|c| modified.contains(*c));
        let is_modified = row.is_modified(control_modified);
        let disabled = row.disabled.is_some();
        let show = |on: bool| if on { Display::Flex } else { Display::None };
        if let Ok(mut n) = nodes.get_mut(row.bar) {
            set(&mut n.display, show(is_modified && !disabled));
        }
        if let Ok(mut n) = nodes.get_mut(row.reset) {
            set(&mut n.display, show(is_modified && !disabled));
        }
        if let Ok(mut bg) = colors.get_mut(row.reset) {
            let on = hovered.get(row.reset).is_ok_and(Hovered::get);
            set(
                &mut bg.0,
                if on {
                    theme.color(token::SURFACE_HIGH)
                } else {
                    Color::NONE
                },
            );
        }
        // The reset arrow names the default.
        if is_modified && let Ok(mut t) = tips.get_mut(row.reset) {
            let default = ctl
                .iter()
                .find_map(|c| numbers.get(*c).ok())
                .and_then(|n| n.spec.default.map(|d| n.spec.display(d)));
            let file = row.file.as_deref().filter(|f| !f.is_empty());
            let want = default.map_or_else(
                || Tooltip::new("Reset to default").kbd("⌫"),
                |d| {
                    Tooltip::new("Reset to default")
                        .body(match file {
                            Some(f) => format!("Default {d} · File {f}"),
                            None => format!("Default {d}"),
                        })
                        .kbd("⌫")
                },
            );
            if *t != want {
                *t = want;
            }
        }
        // The label.
        if let Ok((_, mut c)) = texts.get_mut(row.label_text) {
            set(
                &mut c.0,
                theme.color(if disabled {
                    token::TEXT_DISABLED
                } else {
                    token::TEXT_SECONDARY
                }),
            );
        }
        // The source dot.
        if let Ok(mut n) = nodes.get_mut(row.dot) {
            set(&mut n.display, show(row.source.is_some()));
        }
        if let Some(src) = row.source
            && let Ok(kids) = children.get(row.dot)
        {
            for k in kids.iter() {
                if let Ok(mut bg) = colors.get_mut(k) {
                    set(&mut bg.0, theme.color(src.token()));
                }
            }
        }
        // Disabled: lock, dim, and the reason as the row's tooltip.
        if let Ok(mut n) = nodes.get_mut(row.lock) {
            set(&mut n.display, show(disabled));
        }
        // An invalid edit: the reason under the row.
        let reason = ctl
            .iter()
            .find_map(|c| errors.get(*c).ok())
            .map(|e| e.0.clone());
        if let Ok(mut n) = nodes.get_mut(row.error) {
            set(&mut n.display, show(reason.is_some()));
        }
        if let Ok((mut t, _)) = texts.get_mut(row.error) {
            let want = reason
                .map(|r| format!("{r}  Esc reverts"))
                .unwrap_or_default();
            if t.0 != want {
                t.0 = want;
            }
        }
    }
}

/// Dims the controls of a disabled row (`InteractionDisabled`) and gives the row the reason as a
/// tooltip. Runs on a change of [`PropertyRow::disabled`] only.
pub(super) fn apply_disabled(
    rows: Query<(Entity, &PropertyRow), Changed<PropertyRow>>,
    children: Query<&Children>,
    mut commands: Commands,
) {
    for (root, row) in &rows {
        let ctl: Vec<Entity> = children
            .get(row.slot)
            .map(|c| c.to_vec())
            .unwrap_or_default();
        if let Some(src) = row.source {
            commands
                .entity(row.dot)
                .try_insert(Tooltip::new(src.label()));
        } else {
            commands.entity(row.dot).try_remove::<Tooltip>();
        }
        match &row.disabled {
            Some(reason) => {
                for c in ctl {
                    commands.entity(c).try_insert(InteractionDisabled);
                }
                commands
                    .entity(root)
                    .try_insert(Tooltip::new(row.label.clone()).body(reason.clone()));
            }
            None => {
                for c in ctl {
                    commands.entity(c).try_remove::<InteractionDisabled>();
                }
                commands.entity(root).try_remove::<Tooltip>();
            }
        }
    }
}

/// Keeps the favorite entry of the menu in step with the row.
pub fn set_favorite(
    commands: &mut Commands,
    row: Entity,
    row_data: &mut PropertyRow,
    favorite: bool,
) {
    if row_data.is_favorite != favorite {
        row_data.is_favorite = favorite;
        commands
            .entity(row)
            .try_insert(field_menu(favorite, true, row_data.file.is_some()));
    }
}

/// Tells the row what its field holds in the file (see [`PropertyRow::file`]): enables the menu's
/// *Reset to file value* and puts the value in the reset arrow's tooltip.
pub fn set_file(
    commands: &mut Commands,
    row: Entity,
    row_data: &mut PropertyRow,
    file: Option<String>,
) {
    if row_data.file != file {
        let had = row_data.file.is_some();
        row_data.file = file;
        if had != row_data.file.is_some() {
            commands.entity(row).try_insert(field_menu(
                row_data.is_favorite,
                true,
                row_data.file.is_some(),
            ));
        }
    }
}

// ---- Category ----------------------------------------------------------------------------------------

/// What fills a category when it opens: spawns the rows under the entity it gets.
pub type Builder = Arc<dyn Fn(&mut Commands, Entity) + Send + Sync + 'static>;

/// A collapsible group.
#[derive(Component, Clone)]
pub struct Category {
    /// The title.
    pub title: String,
    /// How many rows are inside (shown on the right).
    pub count: usize,
    /// Open: the rows exist.
    pub expanded: bool,
    /// Something inside is modified: the dot.
    pub modified: bool,
    /// The pillar whose accent the modified dot wears.
    pub pillar: Pillar,
    /// Spawns the rows (runs when the category opens).
    pub builder: Builder,
    header: Entity,
    chevron: Entity,
    dot: Entity,
    count_text: Entity,
    content: Option<Entity>,
}

impl std::fmt::Debug for Category {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Category")
            .field("title", &self.title)
            .field("count", &self.count)
            .field("expanded", &self.expanded)
            .field("modified", &self.modified)
            .finish_non_exhaustive()
    }
}

impl Category {
    /// The entity that holds the rows while the category is open.
    pub fn content(&self) -> Option<Entity> {
        self.content
    }
}

/// The header of a category.
#[derive(Component, Clone, Copy, Debug)]
pub struct CategoryHeader {
    category: Entity,
}

/// A category opened or closed.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct CategoryToggled {
    /// The category.
    #[event_target]
    pub entity: Entity,
    /// Open now.
    pub expanded: bool,
}

/// Spawns a category under `parent`. Closed, it is its header (6 entities with the root); open,
/// `builder` runs under its content node.
#[allow(clippy::too_many_arguments)]
pub fn spawn_category(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    title: &str,
    count: usize,
    expanded: bool,
    builder: Builder,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let m = theme.metrics();
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(parent),
            Name::new("category"),
        ))
        .id();
    let header = commands
        .spawn((
            Node {
                height: Val::Px(m.field + 4.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(0.0)),
                border: UiRect::top(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(theme.color(token::BORDER_SUBTLE)),
            EntityCursor::System(SystemCursorIcon::Pointer),
            Hovered::default(),
            TabIndex(0),
            FocusIndicator,
            CategoryHeader { category: root },
            tid(id.clone()),
            ChildOf(root),
        ))
        .id();
    let chevron = commands
        .spawn((
            Text::new(
                if expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                }
                .glyph()
                .to_string(),
            ),
            theme.icon(12.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::TEXT_SECONDARY)),
            inert(),
            ChildOf(header),
        ))
        .id();
    commands.spawn((
        Text::new(title.to_uppercase()),
        theme.text(TextRole::CaptionStrong),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        inert(),
        ChildOf(header),
    ));
    let dot = commands
        .spawn((
            Node {
                display: Display::None,
                width: Val::Px(6.0),
                height: Val::Px(6.0),
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::ACCENT_MATERIALS)),
            inert(),
            ChildOf(header),
        ))
        .id();
    let count_text = commands
        .spawn((
            Text::new(count.to_string()),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            Node {
                margin: UiRect::left(Val::Auto),
                ..default()
            },
            inert(),
            ChildOf(header),
        ))
        .id();
    commands.entity(root).try_insert(Category {
        title: title.to_string(),
        count,
        expanded: false,
        modified: false,
        pillar: Pillar::Materials,
        builder,
        header,
        chevron,
        dot,
        count_text,
        content: None,
    });
    if expanded {
        commands.queue(move |w: &mut World| set_expanded(w, root, true));
    }
    root
}

/// Opens or closes a category: the rows spawn or despawn.
pub fn set_expanded(world: &mut World, category: Entity, expanded: bool) {
    let Some(cat) = world.get::<Category>(category).cloned() else {
        return;
    };
    if cat.expanded == expanded {
        return;
    }
    if expanded {
        let content = world
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(100.0),
                    ..default()
                },
                ChildOf(category),
                Name::new("category content"),
            ))
            .id();
        let mut queue = bevy::ecs::world::CommandQueue::default();
        {
            let mut commands = Commands::new(&mut queue, world);
            (cat.builder)(&mut commands, content);
        }
        queue.apply(world);
        if let Some(mut c) = world.get_mut::<Category>(category) {
            c.expanded = true;
            c.content = Some(content);
        }
    } else {
        if let Some(content) = cat.content
            && let Ok(e) = world.get_entity_mut(content)
        {
            e.despawn();
        }
        if let Some(mut c) = world.get_mut::<Category>(category) {
            c.expanded = false;
            c.content = None;
        }
    }
    world.trigger(CategoryToggled {
        entity: category,
        expanded,
    });
}

fn toggle(world: &mut World, category: Entity, alt: bool) {
    let Some(cat) = world.get::<Category>(category) else {
        return;
    };
    let open = !cat.expanded;
    if alt && open {
        // Alt+click opens this one and closes the others of the same parent.
        let siblings: Vec<Entity> = world
            .get::<ChildOf>(category)
            .and_then(|p| world.get::<Children>(p.parent()))
            .map(|c| c.to_vec())
            .unwrap_or_default();
        for s in siblings {
            if s != category && world.get::<Category>(s).is_some() {
                set_expanded(world, s, false);
            }
        }
    }
    set_expanded(world, category, open);
}

pub(super) fn on_header_click(
    mut ev: On<PointerClick>,
    headers: Query<&CategoryHeader>,
    keys: Res<ButtonInput<KeyCode>>,
    mut commands: Commands,
) {
    if ev.button != PointerButton::Primary {
        return;
    }
    let Ok(h) = headers.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let (cat, alt) = (h.category, Mods::read(&keys).alt);
    commands.queue(move |w: &mut World| toggle(w, cat, alt));
}

pub(super) fn on_header_key(
    mut ev: On<FocusedInput<KeyboardInput>>,
    headers: Query<&CategoryHeader>,
    cats: Query<&Category>,
    mut commands: Commands,
) {
    let hop = ev.event_target();
    let Ok(h) = headers.get(hop) else {
        return;
    };
    if ev.input.state != ButtonState::Pressed || ev.original_event_target() != hop {
        return;
    }
    let cat = h.category;
    let open = cats.get(cat).is_ok_and(|c| c.expanded);
    let want = match ev.input.logical_key {
        Key::Enter | Key::Space => Some(!open),
        Key::ArrowRight => Some(true),
        Key::ArrowLeft => Some(false),
        _ => None,
    };
    if let Some(w) = want {
        ev.propagate(false);
        if w != open {
            commands.queue(move |world: &mut World| set_expanded(world, cat, w));
        }
    }
}

pub(super) fn on_reset_category(
    ev: On<ResetCategory>,
    cats: Query<&Category>,
    children: Query<&Children>,
    modified: Query<(), (With<Modified>, With<KitField>)>,
    mut commands: Commands,
) {
    let Ok(cat) = cats.get(ev.entity) else {
        return;
    };
    let Some(content) = cat.content else {
        return;
    };
    for d in children.iter_descendants(content) {
        if modified.contains(d) {
            commands.trigger(ResetValue { entity: d });
        }
    }
}

pub(super) fn style_categories(
    theme: Res<PrismTheme>,
    cats: Query<&Category>,
    headers: Query<&Hovered, With<CategoryHeader>>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut colors: Query<&mut BackgroundColor>,
) {
    for c in &cats {
        if let Ok(mut d) = colors.get_mut(c.dot) {
            set(&mut d.0, theme.color(c.pillar.accent()));
        }
        if let Ok(mut n) = nodes.get_mut(c.dot) {
            set(
                &mut n.display,
                if c.modified {
                    Display::Flex
                } else {
                    Display::None
                },
            );
        }
        if let Ok(mut t) = texts.get_mut(c.chevron) {
            let want = if c.expanded {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            }
            .glyph()
            .to_string();
            if t.0 != want {
                t.0 = want;
            }
        }
        if let Ok(mut t) = texts.get_mut(c.count_text) {
            let want = c.count.to_string();
            if t.0 != want {
                t.0 = want;
            }
        }
        if let Ok(h) = headers.get(c.header)
            && let Ok(mut bg) = colors.get_mut(c.header)
        {
            set(
                &mut bg.0,
                if h.get() {
                    theme.color(token::SURFACE_RAISED)
                } else {
                    Color::NONE
                },
            );
        }
    }
}
