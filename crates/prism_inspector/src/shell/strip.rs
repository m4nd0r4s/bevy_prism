//! The tab strip, the sub-tabs and the breadcrumb (§3.2): six grouped tabs with an icon, a
//! pillar accent and a badge slot, a segmented sub-tab strip where a group has siblings, and a
//! clickable breadcrumb that shows the selection's path. Both strips are
//! `bevy_ui_widgets::tabs` (`TabList`, `Tab`, `SelectedTab`): arrow keys, `Home`, `End`, roles and
//! the roving focus come with it; the selection lives in [`InspectorUi`] and is mirrored into
//! `SelectedTab`.
//!
//! Label rules by the zone's width (§3.2): every tab shows its label from 520 px; between 400 and
//! 520 only the active tab does; below 400 the strip is icons only and the labels are tooltips.

use bevy::ecs::system::SystemParam;
use bevy::feathers::focus::FocusIndicator;
use bevy::picking::cursor::EntityCursor;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{SelectedTab, Tab, ValueChange};
use bevy::window::SystemCursorIcon;
use prism_inspector_core::{GraphEditor, InspectorModel};

use super::build::{icon_text, label};
use super::{
    Group, LABELS_ACTIVE, LABELS_ALL, PageRegistry, PageStatus, ShellAction, ShellButton,
    ShellMetrics, TABS_H,
};
use crate::fonts::Icon;
use crate::panels::particles::{ParticleDirty, ParticleSnapshot};
use crate::panels::vfx::VfxSnapshot;
use crate::panels::{InspectorUi, InspectorUiCommand, Panel};
use crate::theme::{PrismTheme, TextRole, token};
use crate::widgets::kit::common::{focusable, inert, set, tid};
use crate::widgets::kit::{
    MenuChosen, MenuEntry, MenuItem, MenuOrigin, MenuSpec, Tooltip, open_menu,
};

/// A group's tab.
#[derive(Component, Clone, Copy, Debug)]
pub struct ShellTab(pub Group);

/// The parts of a group tab.
#[derive(Component, Clone, Copy, Debug)]
pub struct TabParts {
    /// The icon.
    pub icon: Entity,
    /// The label.
    pub label: Entity,
    /// The badge: a dot, or a count in a pill.
    pub badge: Entity,
    /// The 2 px bar under the active tab.
    pub underline: Entity,
}

/// A slot of the sub-tab strip, showing one page of the active group (or nothing).
#[derive(Component, Clone, Copy, Debug)]
pub struct SubTab {
    /// Position in the strip.
    pub slot: usize,
    /// The page it opens, while the group has one for this slot.
    pub page: Option<Panel>,
}

/// The `Cmd+K` pill in the header.
#[derive(Component)]
pub struct PalettePill;

/// The pill's label (hidden when the zone is narrow).
#[derive(Component)]
pub struct PillLabel;

/// The pill's key (hidden when the zone is narrow).
#[derive(Component)]
pub struct PillKbd;

/// A piece of the breadcrumb.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crumb {
    /// `Prism`.
    Home,
    /// The group.
    Group,
    /// The page, when the group has sub-tabs.
    Sub,
    /// The selection.
    Selection,
    /// A separator before the group (0), the page (1) or the selection (2).
    Chevron(usize),
}

/// What a tab's badge shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Badge {
    /// Nothing.
    None,
    /// An unsaved dot in a token's color.
    Dot(bevy::feathers::theme::ThemeToken),
    /// A count, as a warning or an error.
    Count(u32, bool),
}

/// The model's resources the shell reads, as references (so the palette, which has the `World`,
/// and the systems, which have `Res`, share the logic).
pub struct Refs<'a> {
    /// The UI state.
    pub ui: &'a InspectorUi,
    /// The inspector model.
    pub model: &'a InspectorModel,
    /// The graph editor.
    pub editor: &'a GraphEditor,
    /// Which particle modules have unsaved edits.
    pub dirty: &'a ParticleDirty,
    /// The VFX panel's snapshot.
    pub vfx: &'a VfxSnapshot,
    /// The particle panel's snapshot.
    pub particles: &'a ParticleSnapshot,
    /// What a host said about its own groups and pages.
    pub status: &'a PageStatus,
}

impl<'a> Refs<'a> {
    /// From the world (the palette).
    pub fn from_world(world: &'a World) -> Self {
        Self {
            ui: world.resource(),
            model: world.resource(),
            editor: world.resource(),
            dirty: world.resource(),
            vfx: world.resource(),
            particles: world.resource(),
            status: world.resource(),
        }
    }

    /// The name of what is selected in the page in use.
    pub fn selection_label(&self) -> Option<String> {
        let ui = self.ui;
        match ui.panel {
            Panel::Materials => ui
                .material
                .and_then(|id| self.model.materials.iter().find(|m| m.id == id))
                .map(|m| m.name.clone()),
            Panel::Compute => ui
                .job
                .and_then(|e| self.model.jobs.iter().find(|j| j.entity == e))
                .map(|j| j.name.clone()),
            Panel::Buffers => ui
                .buffer
                .and_then(|id| self.model.buffers.iter().find(|b| b.id == id))
                .map(|b| b.name.clone()),
            Panel::Textures => ui
                .texture
                .and_then(|id| self.model.textures.iter().find(|t| t.id == id))
                .map(|t| t.name.clone()),
            Panel::Graph => None,
            Panel::Nodes => self.editor.current().map(|s| {
                if s.graph.name.is_empty() {
                    prism_nodes::default_name(&s.path)
                } else {
                    s.graph.name.clone()
                }
            }),
            Panel::Errors => ui
                .error
                .and_then(|i| self.model.errors.get(i))
                .map(|e| e.owner.clone()),
            Panel::Particles => ui
                .particle
                .and_then(|id| self.particles.rows.iter().find(|r| r.id == id))
                .map(|r| r.label.clone()),
            Panel::Vfx => ui.vfx.and_then(|e| {
                self.vfx
                    .model
                    .player(e)
                    .map(|p| p.name.clone())
                    .or_else(|| {
                        self.vfx
                            .model
                            .emitters
                            .iter()
                            .find(|x| x.entity == e)
                            .map(|x| x.name.clone())
                    })
            }),
            // A page of a host: what it said.
            other => self.status.selection(other),
        }
    }

    /// Materials with unsaved edits, graphs that differ from their file, modules with edits.
    pub fn unsaved(&self) -> usize {
        self.model.materials.iter().filter(|m| m.unsaved).count()
            + self.editor.sessions().filter(|s| s.dirty()).count()
            + self
                .dirty
                .unsaved
                .values()
                .filter(|v| !v.is_empty())
                .count()
    }

    /// The errors in the log.
    pub fn errors(&self) -> usize {
        self.model.errors.len()
    }

    /// What the group's tab shows next to its label.
    pub fn badge(&self, group: Group) -> Badge {
        match group {
            Group::Materials => {
                if self.model.materials.iter().any(|m| m.unsaved) {
                    Badge::Dot(token::ACCENT_MATERIALS)
                } else {
                    Badge::None
                }
            }
            Group::Textures => Badge::None,
            Group::Compute => {
                let n = self
                    .model
                    .jobs
                    .iter()
                    .filter(|j| {
                        j.quarantined || matches!(j.status, prism_compute::JobStatus::Error(_))
                    })
                    .count() as u32;
                if n > 0 {
                    Badge::Count(n, true)
                } else {
                    Badge::None
                }
            }
            Group::Nodes => {
                let problems = self.editor.current().map_or(0, |s| {
                    s.diagnostics.iter().filter(|d| d.is_error()).count() as u32
                });
                if problems > 0 {
                    Badge::Count(problems, false)
                } else if self.editor.sessions().any(|s| s.dirty()) {
                    Badge::Dot(token::ACCENT_GRAPH)
                } else {
                    Badge::None
                }
            }
            Group::Vfx => {
                if self.dirty.unsaved.values().any(|v| !v.is_empty()) {
                    Badge::Dot(token::ACCENT_VFX)
                } else {
                    Badge::None
                }
            }
            Group::Problems => {
                let n = self.errors() as u32;
                if n > 0 {
                    Badge::Count(n, true)
                } else {
                    Badge::None
                }
            }
            // A group of a host: what it said.
            other => self.status.badge(other),
        }
    }
}

/// [`Refs`] as a system parameter.
#[derive(SystemParam)]
pub struct ShellData<'w> {
    ui: Res<'w, InspectorUi>,
    model: Res<'w, InspectorModel>,
    editor: Res<'w, GraphEditor>,
    dirty: Res<'w, ParticleDirty>,
    vfx: Res<'w, VfxSnapshot>,
    particles: Res<'w, ParticleSnapshot>,
    status: Res<'w, PageStatus>,
}

impl ShellData<'_> {
    /// The references.
    pub fn refs(&self) -> Refs<'_> {
        Refs {
            ui: &self.ui,
            model: &self.model,
            editor: &self.editor,
            dirty: &self.dirty,
            vfx: &self.vfx,
            particles: &self.particles,
            status: &self.status,
        }
    }
}

/// The lowercase name a `TestId` uses for a group.
fn slug(g: Group) -> String {
    g.id().to_ascii_lowercase()
}

/// Spawns a group's tab as a child of the tab list.
pub fn spawn_group_tab(
    c: &mut Commands,
    theme: &PrismTheme,
    registry: &PageRegistry,
    list: Entity,
    g: Group,
) -> Entity {
    let title = registry.group_title(g).to_string();
    let mut tooltip = Tooltip::new(title.clone());
    if let Some(key) = registry.group_shortcut(g) {
        tooltip = tooltip.kbd(super::commands::display_shortcut(&key));
    }
    let tab = c
        .spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(4.0),
                padding: UiRect::horizontal(Val::Px(7.0)),
                margin: UiRect::vertical(Val::Px(3.0)),
                border_radius: BorderRadius::all(Val::Px(5.0)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(Color::NONE),
            Tab,
            ShellTab(g),
            Hovered::default(),
            FocusIndicator,
            EntityCursor::System(SystemCursorIcon::Pointer),
            tooltip,
            tid(format!("shell.tab.{}", slug(g))),
            ChildOf(list),
            Name::new(format!("tab {title}")),
        ))
        .id();
    let icon = c
        .spawn((
            icon_text(
                theme,
                registry.group_icon(g),
                14.0,
                theme.color(token::TEXT_TERTIARY),
            ),
            ChildOf(tab),
        ))
        .id();
    let lbl = c
        .spawn((
            label(theme, title, TextRole::SmallStrong, token::TEXT_TERTIARY),
            ChildOf(tab),
        ))
        .id();
    let badge = c
        .spawn((
            Text::new(""),
            theme.text(TextRole::CaptionStrong),
            TextColor(theme.color(token::TEXT_ON_ACCENT)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                justify: Justify::Center,
            },
            Node {
                display: Display::None,
                ..default()
            },
            BackgroundColor(Color::NONE),
            inert(),
            ChildOf(tab),
        ))
        .id();
    let underline = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(8.0),
                right: Val::Px(8.0),
                bottom: Val::Px(-3.0),
                height: Val::Px(2.0),
                border_radius: BorderRadius::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            inert(),
            ChildOf(tab),
        ))
        .id();
    let _ = TABS_H;
    c.entity(tab).insert(TabParts {
        icon,
        label: lbl,
        badge,
        underline,
    });
    tab
}

/// The overflow button at the strip's end: what it lists (the groups whose tab is hidden now).
#[derive(Component, Clone, Debug, Default)]
pub struct TabOverflow {
    /// The groups that do not fit, in tab order.
    pub hidden: Vec<Group>,
    /// The dot that says a hidden tab has a badge.
    pub dot: Option<Entity>,
}

/// The overflow button's width (and so what the strip gives up when it shows).
const MORE_W: f32 = 28.0;

/// Spawns the overflow button (hidden until a tab does not fit).
pub fn spawn_overflow_button(c: &mut Commands, theme: &PrismTheme, row: Entity) -> Entity {
    let b = c
        .spawn((
            Node {
                display: Display::None,
                width: Val::Px(MORE_W),
                margin: UiRect::vertical(Val::Px(3.0)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                flex_shrink: 0.0,
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            ShellButton(ShellAction::TabOverflow),
            focusable(),
            EntityCursor::System(SystemCursorIcon::Pointer),
            Tooltip::new("More tabs").body("The tabs that do not fit the strip."),
            tid("shell.tabs.more"),
            ChildOf(row),
            Name::new("tab overflow"),
        ))
        .id();
    // (The font has no "»": the three-dot icon says the same.)
    c.spawn((
        icon_text(theme, Icon::More, 14.0, theme.color(token::TEXT_SECONDARY)),
        ChildOf(b),
    ));
    let dot = c
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(4.0),
                top: Val::Px(4.0),
                width: Val::Px(6.0),
                height: Val::Px(6.0),
                display: Display::None,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::STATUS_ERROR)),
            inert(),
            ChildOf(b),
        ))
        .id();
    c.entity(b).insert(TabOverflow {
        hidden: Vec::new(),
        dot: Some(dot),
    });
    b
}

/// Which of `widths` (the natural widths of the tabs, in order) show in a strip `avail` wide, with
/// the tab `active` always among them: everything if it all fits, otherwise what fits beside the
/// overflow button (the active tab first, then the others from the left, stopping at the first
/// that does not fit so the strip stays in order).
pub fn tabs_that_fit(widths: &[f32], active: usize, avail: f32) -> Vec<bool> {
    let total: f32 = widths.iter().sum();
    if total <= avail + 0.5 {
        return vec![true; widths.len()];
    }
    let budget = avail - MORE_W;
    let mut show = vec![false; widths.len()];
    let mut used = 0.0;
    if let Some(w) = widths.get(active)
        && *w <= budget
    {
        show[active] = true;
        used = *w;
    }
    for (i, w) in widths.iter().enumerate() {
        if i == active {
            continue;
        }
        if used + w > budget {
            break;
        }
        show[i] = true;
        used += w;
    }
    show
}

/// Hides the tabs that do not fit the strip (taken out of the flow and invisible, but still laid
/// out, so their width is known when they fit again) and shows the overflow button with them. The
/// active tab is always one that shows. Reads the last frame's layout, so a resize settles in a
/// frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_tabs(
    data: ShellData,
    registry: Res<PageRegistry>,
    theme: Res<PrismTheme>,
    tabs: Query<(Entity, &ShellTab, &ComputedNode)>,
    rows: Query<&ComputedNode>,
    mut nodes: Query<&mut Node>,
    mut vis: Query<&mut Visibility>,
    mut more: Query<&mut TabOverflow>,
    mut fills: Query<&mut BackgroundColor>,
    mut commands: Commands,
) {
    let Some(e) = data.ui.ui else { return };
    let (Ok(row), Ok(mut more_state)) = (rows.get(e.tabs_row), more.get_mut(e.tabs_more)) else {
        return;
    };
    // The strip's own width: the row without its padding (physical px to logical).
    let avail = row.content_box().width() * row.inverse_scale_factor();
    let mut list: Vec<(Entity, Group, f32)> = tabs
        .iter()
        .map(|(t, s, c)| (t, s.0, c.size().x * c.inverse_scale_factor()))
        .collect();
    let order: Vec<Group> = registry.groups().collect();
    list.sort_by_key(|(_, g, _)| order.iter().position(|x| x == g));
    if avail <= 0.0 || list.is_empty() || list.iter().any(|(_, _, w)| *w <= 0.0) {
        return; // not laid out yet
    }
    let active = registry.group_of(data.ui.panel);
    let active_at = list.iter().position(|(_, g, _)| *g == active).unwrap_or(0);
    let widths: Vec<f32> = list.iter().map(|(_, _, w)| *w).collect();
    let show = tabs_that_fit(&widths, active_at, avail);

    let mut hidden = Vec::new();
    for ((tab, g, _), shown) in list.iter().zip(&show) {
        if !*shown {
            hidden.push(*g);
        }
        let Ok(mut n) = nodes.get_mut(*tab) else {
            continue;
        };
        let was_hidden = n.position_type == PositionType::Absolute;
        if was_hidden == !*shown {
            continue; // nothing changed: an idle strip writes nothing
        }
        n.position_type = if *shown {
            PositionType::Relative
        } else {
            PositionType::Absolute
        };
        if let Ok(mut v) = vis.get_mut(*tab) {
            *v = if *shown {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
        }
        if *shown {
            commands.entity(*tab).try_remove::<Pickable>();
        } else {
            commands.entity(*tab).try_insert(Pickable::IGNORE);
        }
    }
    // The button, and a dot on it when a hidden tab has a badge.
    // (Compared before they are written: `set(&mut n.display, ..)` would flag the node changed
    // every frame, and this system runs every frame.)
    let want = if hidden.is_empty() {
        Display::None
    } else {
        Display::Flex
    };
    if let Ok(mut n) = nodes.get_mut(e.tabs_more)
        && n.display != want
    {
        n.display = want;
    }
    let refs = data.refs();
    let worst = hidden
        .iter()
        .map(|g| refs.badge(*g))
        .filter(|b| *b != Badge::None)
        .max_by_key(|b| match b {
            Badge::Count(_, true) => 3,
            Badge::Count(_, false) => 2,
            _ => 1,
        });
    if let Some(dot) = more_state.dot {
        let want = if worst.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if let Ok(mut n) = nodes.get_mut(dot)
            && n.display != want
        {
            n.display = want;
        }
        if let Some(b) = &worst
            && let Ok(mut bg) = fills.get_mut(dot)
        {
            let t = match b {
                Badge::Count(_, true) => token::STATUS_ERROR,
                Badge::Count(_, false) => token::STATUS_WARNING,
                Badge::Dot(t) => t.clone(),
                Badge::None => token::STATUS_ERROR,
            };
            let c = theme.color(t);
            if bg.0 != c {
                bg.0 = c;
            }
        }
    }
    if more_state.hidden != hidden {
        more_state.hidden = hidden;
    }
}

/// Opens the menu of the tabs that do not fit, under the overflow button.
pub fn open_overflow_menu(world: &mut World) {
    let Some(button) = world.resource::<InspectorUi>().shell().map(|s| s.tabs_more) else {
        return;
    };
    let Some(hidden) = world.get::<TabOverflow>(button).map(|m| m.hidden.clone()) else {
        return;
    };
    if hidden.is_empty() {
        return;
    }
    let items: Vec<MenuItem> = {
        let registry = world.resource::<PageRegistry>();
        let active = registry.group_of(world.resource::<InspectorUi>().panel);
        hidden
            .iter()
            .map(|g| {
                let mut m = MenuEntry::new(format!("tab:{}", g.id()), registry.group_title(*g))
                    .icon(registry.group_icon(*g))
                    .checked(*g == active);
                if let Some(k) = registry.group_shortcut(*g) {
                    m = m.shortcut(super::commands::display_shortcut(&k));
                }
                MenuItem::Entry(m)
            })
            .collect()
    };
    let rect = world
        .get::<ComputedNode>(button)
        .zip(world.get::<UiGlobalTransform>(button))
        .map(|(c, t)| crate::widgets::kit::tooltip::screen_rect(c, t))
        .unwrap_or_default();
    open_menu(
        world,
        button,
        MenuSpec {
            items: std::sync::Arc::new(items),
            search: false,
        },
        MenuOrigin::Below(rect),
        None,
    );
}

/// An entry of the overflow menu was chosen: open that group.
pub(crate) fn on_overflow_chosen(
    ev: On<MenuChosen>,
    registry: Res<PageRegistry>,
    mut out: MessageWriter<InspectorUiCommand>,
) {
    let Some(id) = ev.id.strip_prefix("tab:") else {
        return;
    };
    if let Some(g) = registry.groups().find(|g| g.id() == id) {
        out.write(InspectorUiCommand::ShowGroup(g));
    }
}

/// Spawns slot `slot` of the sub-tab strip.
pub fn spawn_sub_tab(c: &mut Commands, theme: &PrismTheme, list: Entity, slot: usize) -> Entity {
    let tab = c
        .spawn((
            Node {
                padding: UiRect::horizontal(Val::Px(10.0)),
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(3.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            Tab,
            SubTab { slot, page: None },
            Hovered::default(),
            FocusIndicator,
            EntityCursor::System(SystemCursorIcon::Pointer),
            tid(format!("shell.subtab.{slot}")),
            ChildOf(list),
            Name::new("sub-tab"),
        ))
        .id();
    c.spawn((
        label(theme, "", TextRole::Small, token::TEXT_SECONDARY),
        ChildOf(tab),
    ));
    tab
}

/// Spawns the breadcrumb under the header: `Prism ▸ group ▸ page ▸ selection`.
pub fn spawn_crumbs(c: &mut Commands, theme: &PrismTheme, header: Entity) -> Entity {
    let row = c
        .spawn((
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(0.0),
                min_width: Val::Px(0.0),
                align_items: AlignItems::Center,
                column_gap: Val::Px(5.0),
                overflow: Overflow::hidden(),
                ..default()
            },
            ChildOf(header),
            Name::new("breadcrumb"),
        ))
        .id();
    let text = |c: &mut Commands, kind: Crumb, s: &str, action: Option<ShellAction>| {
        let role = if kind == Crumb::Selection {
            TextRole::SmallStrong
        } else {
            TextRole::Small
        };
        let color = if kind == Crumb::Selection {
            token::TEXT_PRIMARY
        } else {
            token::TEXT_TERTIARY
        };
        let mut e = c.spawn((
            Text::new(s),
            theme.text(role),
            TextColor(theme.color(color)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                flex_shrink: if kind == Crumb::Selection { 1.0 } else { 0.0 },
                min_width: if kind == Crumb::Selection {
                    Val::Px(0.0)
                } else {
                    Val::Auto
                },
                // A 24 px target round an 18 px line.
                padding: UiRect::axes(Val::Px(0.0), Val::Px(3.0)),
                ..default()
            },
            kind,
            ChildOf(row),
        ));
        match action {
            Some(a) => {
                e.insert((
                    ShellButton(a),
                    Hovered::default(),
                    EntityCursor::System(SystemCursorIcon::Pointer),
                    tid(format!("shell.crumb.{kind:?}").to_ascii_lowercase()),
                ));
            }
            None => {
                e.insert((
                    inert(),
                    tid(format!("shell.crumb.{kind:?}").to_ascii_lowercase()),
                ));
            }
        }
        e.id()
    };
    let chev = |c: &mut Commands, i: usize| {
        c.spawn((
            icon_text(
                theme,
                Icon::ChevronRight,
                12.0,
                theme.color(token::TEXT_TERTIARY),
            ),
            Crumb::Chevron(i),
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(row),
        ));
    };
    text(
        c,
        Crumb::Home,
        "Prism",
        Some(ShellAction::Group(Group::Materials)),
    );
    chev(c, 0);
    text(
        c,
        Crumb::Group,
        "Materials",
        Some(ShellAction::Group(Group::Materials)),
    );
    chev(c, 1);
    text(c, Crumb::Sub, "", Some(ShellAction::Page(Panel::Materials)));
    chev(c, 2);
    text(c, Crumb::Selection, "", None);
    row
}

/// A click on a group tab (the widget emits the request; the selection is [`InspectorUi`]'s).
pub(crate) fn on_group_selected(
    ev: On<ValueChange<Option<Entity>>>,
    ui: Res<InspectorUi>,
    tabs: Query<&ShellTab>,
    mut out: MessageWriter<InspectorUiCommand>,
) {
    let Some(e) = ui.ui else { return };
    if ev.source != e.tabs {
        return;
    }
    if let Some(g) = ev.value.and_then(|t| tabs.get(t).ok()) {
        out.write(InspectorUiCommand::ShowGroup(g.0));
    }
}

/// A click on a sub-tab.
pub(crate) fn on_sub_selected(
    ev: On<ValueChange<Option<Entity>>>,
    ui: Res<InspectorUi>,
    tabs: Query<&SubTab>,
    mut out: MessageWriter<InspectorUiCommand>,
) {
    let Some(e) = ui.ui else { return };
    if ev.source != e.sub_tabs {
        return;
    }
    if let Some(p) = ev.value.and_then(|t| tabs.get(t).ok()).and_then(|t| t.page) {
        out.write(InspectorUiCommand::Show(p));
    }
}

/// Which tabs show their label at a zone width (the rule of §3.2).
pub fn label_shown(width: f32, active: bool) -> bool {
    width >= LABELS_ALL || (width >= LABELS_ACTIVE && active)
}

/// The width under which the palette pill is just its icon.
const PILL_COMPACT: f32 = 440.0;

/// Mirrors the selection into the tab strips, styles them, updates the badges, the breadcrumb and
/// the pill.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn sync(
    data: ShellData,
    registry: Res<PageRegistry>,
    theme: Res<PrismTheme>,
    metrics: Res<ShellMetrics>,
    mut tabs: Query<(Entity, &ShellTab, &TabParts, &Hovered)>,
    mut subs: Query<(Entity, &mut SubTab, &Hovered, &Children)>,
    selected: Query<&SelectedTab>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut ink: Query<&mut TextColor>,
    mut fills: Query<&mut BackgroundColor>,
    mut commands: Commands,
) {
    let Some(e) = data.ui.ui else { return };
    let refs = data.refs();
    let page = data.ui.panel;
    let active = registry.group_of(page);
    let width = metrics.zone_width;
    let accent = |g: Group| theme.color(registry.group_pillar(g).accent());

    // ---- the group strip -------------------------------------------------------------------
    let mut active_tab = None;
    for (tab, ShellTab(g), parts, hovered) in &mut tabs {
        let is_active = *g == active;
        if is_active {
            active_tab = Some(tab);
        }
        let (icon_c, label_c) = if is_active {
            (accent(*g), theme.color(token::TEXT_PRIMARY))
        } else if hovered.get() {
            (
                theme.color(token::TEXT_SECONDARY),
                theme.color(token::TEXT_SECONDARY),
            )
        } else {
            (
                theme.color(token::TEXT_TERTIARY),
                theme.color(token::TEXT_TERTIARY),
            )
        };
        if let Ok(mut c) = ink.get_mut(parts.icon) {
            set(&mut c.0, icon_c);
        }
        if let Ok(mut c) = ink.get_mut(parts.label) {
            set(&mut c.0, label_c);
        }
        if let Ok(mut n) = nodes.get_mut(parts.label) {
            set(
                &mut n.display,
                if label_shown(width, is_active) {
                    Display::Flex
                } else {
                    Display::None
                },
            );
        }
        if let Ok(mut bg) = fills.get_mut(tab) {
            set(
                &mut bg.0,
                if hovered.get() && !is_active {
                    theme.color(registry.group_pillar(*g).dim())
                } else {
                    Color::NONE
                },
            );
        }
        if let Ok(mut bg) = fills.get_mut(parts.underline) {
            set(&mut bg.0, if is_active { accent(*g) } else { Color::NONE });
        }
        // The badge.
        let badge = refs.badge(*g);
        let Ok(mut n) = nodes.get_mut(parts.badge) else {
            continue;
        };
        match badge {
            Badge::None => {
                set(&mut n.display, Display::None);
            }
            Badge::Dot(t) => {
                set(&mut n.display, Display::Flex);
                set(&mut n.width, Val::Px(7.0));
                set(&mut n.height, Val::Px(7.0));
                set(&mut n.min_width, Val::Px(7.0));
                set(&mut n.padding, UiRect::ZERO);
                set(&mut n.border_radius, BorderRadius::all(Val::Px(3.5)));
                if let Ok(mut bg) = fills.get_mut(parts.badge) {
                    set(&mut bg.0, theme.color(t));
                }
                if let Ok(mut tx) = texts.get_mut(parts.badge) {
                    set(&mut tx.0, String::new());
                }
            }
            Badge::Count(count, error) => {
                set(&mut n.display, Display::Flex);
                set(&mut n.width, Val::Auto);
                set(&mut n.height, Val::Px(16.0));
                set(&mut n.min_width, Val::Px(16.0));
                set(&mut n.padding, UiRect::horizontal(Val::Px(4.0)));
                set(&mut n.border_radius, BorderRadius::all(Val::Px(8.0)));
                set(&mut n.align_items, AlignItems::Center);
                set(&mut n.justify_content, JustifyContent::Center);
                let tone = if error {
                    token::STATUS_ERROR
                } else {
                    token::STATUS_WARNING
                };
                if let Ok(mut bg) = fills.get_mut(parts.badge) {
                    set(&mut bg.0, theme.color_a(&tone, 0.18));
                }
                if let Ok(mut c) = ink.get_mut(parts.badge) {
                    set(&mut c.0, theme.color(&tone));
                }
                if let Ok(mut tx) = texts.get_mut(parts.badge) {
                    let s = if count > 99 {
                        "99+".to_string()
                    } else {
                        count.to_string()
                    };
                    set(&mut tx.0, s);
                }
            }
        }
    }
    if let (Some(t), Ok(sel)) = (active_tab, selected.get(e.tabs))
        && sel.0 != Some(t)
    {
        commands.entity(e.tabs).insert(SelectedTab(Some(t)));
    }

    // ---- the sub-tabs ----------------------------------------------------------------------
    let pages = registry.pages_of(active);
    if let Ok(mut n) = nodes.get_mut(e.sub_row) {
        set(
            &mut n.display,
            if pages.len() > 1 {
                Display::Flex
            } else {
                Display::None
            },
        );
    }
    let mut active_sub = None;
    for (tab, mut sub, hovered, kids) in &mut subs {
        let want = pages.get(sub.slot).copied().filter(|_| pages.len() > 1);
        if sub.page != want {
            sub.page = want;
            if let Some(p) = want {
                commands
                    .entity(tab)
                    .insert(Name::new(format!("sub-tab {}", registry.sub_title(p))));
            }
        }
        if let Ok(mut n) = nodes.get_mut(tab) {
            set(
                &mut n.display,
                if want.is_some() {
                    Display::Flex
                } else {
                    Display::None
                },
            );
        }
        let is_active = want == Some(page);
        if is_active {
            active_sub = Some(tab);
        }
        if let Ok(mut bg) = fills.get_mut(tab) {
            set(
                &mut bg.0,
                if is_active {
                    theme.color(token::SURFACE_FLOAT)
                } else if hovered.get() {
                    theme.color(token::SURFACE_HIGH)
                } else {
                    Color::NONE
                },
            );
        }
        for k in kids.iter() {
            if let Ok(mut tx) = texts.get_mut(k) {
                set(
                    &mut tx.0,
                    want.map(|p| registry.sub_title(p).to_string())
                        .unwrap_or_default(),
                );
            }
            if let Ok(mut c) = ink.get_mut(k) {
                set(
                    &mut c.0,
                    theme.color(if is_active {
                        token::TEXT_PRIMARY
                    } else {
                        token::TEXT_SECONDARY
                    }),
                );
            }
        }
    }
    if let (Some(t), Ok(sel)) = (active_sub, selected.get(e.sub_tabs))
        && sel.0 != Some(t)
    {
        commands.entity(e.sub_tabs).insert(SelectedTab(Some(t)));
    }
}

/// The breadcrumb's text and visibility, and the pill's compact form: a system of its own because
/// the crumbs are addressed by their marker (`Crumb`) and the first one needs `&mut Text`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_crumbs(
    data: ShellData,
    registry: Res<PageRegistry>,
    theme: Res<PrismTheme>,
    metrics: Res<ShellMetrics>,
    mut crumbs: Query<(
        &Crumb,
        Option<&Hovered>,
        &mut Text,
        &mut TextColor,
        &mut Node,
        Option<&mut ShellButton>,
    )>,
    mut pill_parts: Query<(Entity, Option<&PillLabel>, Option<&PillKbd>)>,
    ui: Res<InspectorUi>,
    mut nodes: Query<&mut Node, Without<Crumb>>,
) {
    let Some(e) = ui.ui else { return };
    let refs = data.refs();
    let page = ui.panel;
    let group = registry.group_of(page);
    let has_sub = registry.pages_of(group).len() > 1;
    let home = registry.group_at(0).unwrap_or(Group::Materials);
    let selection = refs.selection_label();
    for (crumb, hovered, mut text, mut color, mut node, button) in &mut crumbs {
        let (want_text, show): (Option<String>, bool) = match crumb {
            Crumb::Home => (Some("Prism".into()), true),
            Crumb::Group => (Some(registry.group_title(group).into()), true),
            Crumb::Sub => (Some(registry.sub_title(page).into()), has_sub),
            Crumb::Selection => (selection.clone(), selection.is_some()),
            Crumb::Chevron(0) => (None, true),
            Crumb::Chevron(1) => (None, has_sub),
            Crumb::Chevron(_) => (None, selection.is_some()),
        };
        if let Some(t) = want_text {
            set(&mut text.0, t);
        }
        set(
            &mut node.display,
            if show { Display::Flex } else { Display::None },
        );
        if *crumb == Crumb::Chevron(0) || matches!(crumb, Crumb::Chevron(_)) {
            continue;
        }
        let lit = hovered.is_some_and(Hovered::get);
        let base = if *crumb == Crumb::Selection {
            token::TEXT_PRIMARY
        } else if *crumb == Crumb::Sub || *crumb == Crumb::Group {
            // The deepest crumb without a selection is the current place: primary.
            if (*crumb == Crumb::Sub || !has_sub) && selection.is_none() {
                token::TEXT_PRIMARY
            } else {
                token::TEXT_TERTIARY
            }
        } else {
            token::TEXT_TERTIARY
        };
        set(
            &mut color.0,
            theme.color(if lit { token::TEXT_PRIMARY } else { base }),
        );
        if let Some(mut b) = button {
            let want = match crumb {
                Crumb::Home | Crumb::Group => ShellButton(ShellAction::Group(group)),
                _ => ShellButton(ShellAction::Page(page)),
            };
            let want = if *crumb == Crumb::Home {
                ShellButton(ShellAction::Group(home))
            } else {
                want
            };
            if *b != want {
                *b = want;
            }
        }
    }
    // The pill: compact under 440 px.
    let compact = metrics.zone_width < PILL_COMPACT;
    for (e, label, kbd) in &mut pill_parts {
        if (label.is_some() || kbd.is_some())
            && let Ok(mut n) = nodes.get_mut(e)
        {
            set(
                &mut n.display,
                if compact {
                    Display::None
                } else {
                    Display::Flex
                },
            );
        }
    }
    if let Ok(mut n) = nodes.get_mut(e.pill) {
        set(
            &mut n.width,
            if compact {
                Val::Px(28.0)
            } else {
                Val::Px(178.0)
            },
        );
        set(
            &mut n.padding,
            if compact {
                UiRect::horizontal(Val::Px(6.0))
            } else {
                UiRect {
                    left: Val::Px(9.0),
                    right: Val::Px(8.0),
                    ..default()
                }
            },
        );
    }
}
