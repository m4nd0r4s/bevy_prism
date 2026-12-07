//! `Tooltip` (`docs/ux-overhaul-proposal.md` §3.4): **one** tooltip entity tree for the whole UI,
//! positioned by `Popover` against a root-level **anchor** node that takes the hovered control's
//! box (the pattern of spike (b), `docs/spikes/ux.md`: a tooltip under its target would be clipped
//! by an `Overflow` ancestor and scaled by the canvas).
//!
//! Rules: 500 ms to show, 150 ms for the next one within 1 s, none while `Alt` is held; hidden on
//! press, scroll or `Esc` until the pointer leaves; **also shown on keyboard focus** after the same
//! delay; never covers its control (placements: below, above, each centered, start- and
//! end-aligned); at most 320 px wide. Content: a title, one sentence, a `kbd` pill for the
//! shortcut and a docs link.
//!
//! The tree (anchor, bubble, title, body, footer, pill, hint: **7 entities**) is spawned the first
//! time a tooltip shows and hidden with `Display::None` after; while hidden the driver system does
//! a hash lookup and returns.

use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::{InputFocus, InputFocusVisible};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerAction, PointerId, PointerInput};
use bevy::prelude::*;
use bevy::ui_widgets::popover::{Popover, PopoverAlign, PopoverPlacement, PopoverSide};

use super::common::inert;
use super::common::tid;
use crate::theme::{Elevation, PrismTheme, TextRole, box_shadow, radius, token};

/// Delay before the first tooltip, seconds.
pub const DELAY: f32 = 0.5;
/// Delay of the next tooltip within [`FOLLOW_WINDOW`] of the last one hiding, seconds.
pub const FOLLOW_UP: f32 = 0.15;
/// How long after a tooltip hides the short delay applies, seconds.
pub const FOLLOW_WINDOW: f32 = 1.0;
/// Widest a tooltip gets, logical px.
pub const MAX_WIDTH: f32 = 320.0;

/// The tooltip of a control (or of anything under it that has none of its own).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Tooltip {
    /// A noun phrase: `Mute`.
    pub title: String,
    /// One sentence: `Pass the first input through unchanged, so you can compare.`
    pub body: Option<String>,
    /// The shortcut, shown as a pill: `M`.
    pub kbd: Option<String>,
    /// A documentation link, shown under the text.
    pub docs: Option<String>,
}

impl Tooltip {
    /// A tooltip with a title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..default()
        }
    }

    /// With a sentence.
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// With a shortcut.
    pub fn kbd(mut self, kbd: impl Into<String>) -> Self {
        self.kbd = Some(kbd.into());
        self
    }

    /// With a docs link.
    pub fn docs(mut self, docs: impl Into<String>) -> Self {
        self.docs = Some(docs.into());
        self
    }
}

/// The shared tree.
#[derive(Clone, Copy, Debug)]
struct Tree {
    anchor: Entity,
    bubble: Entity,
    title: Entity,
    body: Entity,
    footer: Entity,
    pill: Entity,
    hint: Entity,
}

/// What the tooltip is doing.
#[derive(Resource)]
pub struct TooltipState {
    tree: Option<Tree>,
    target: Option<Entity>,
    /// The content the target had when it became the target: a control whose tooltip changes
    /// under the pointer (the node canvas's one proxy) is a new target.
    tip: Option<Tooltip>,
    /// Real time at which the target became the target.
    since: f32,
    shown: bool,
    last_hidden: f32,
    /// A press, scroll or `Esc` hid the tooltip: it stays hidden until the target changes.
    suppressed: Option<Entity>,
}

impl Default for TooltipState {
    fn default() -> Self {
        Self {
            tree: None,
            target: None,
            tip: None,
            since: 0.0,
            shown: false,
            last_hidden: f32::NEG_INFINITY,
            suppressed: None,
        }
    }
}

impl TooltipState {
    /// Whether the tooltip shows now.
    pub fn is_visible(&self) -> bool {
        self.shown
    }

    /// The control it describes now.
    pub fn target(&self) -> Option<Entity> {
        self.shown.then_some(self.target).flatten()
    }

    /// The anchor, the bubble and the labels, once the tree exists: `(anchor, bubble)`.
    pub fn entities(&self) -> Option<(Entity, Entity)> {
        self.tree.map(|t| (t.anchor, t.bubble))
    }
}

/// The placements: below then above, each centered, then aligned to the start and to the end of
/// the control (what keeps a tooltip inside the window when the control is at an edge).
pub fn placements() -> Vec<PopoverPlacement> {
    let mut v = Vec::new();
    for align in [PopoverAlign::Center, PopoverAlign::Start, PopoverAlign::End] {
        for side in [PopoverSide::Bottom, PopoverSide::Top] {
            v.push(PopoverPlacement {
                side,
                align,
                gap: 6.0,
            });
        }
    }
    v
}

fn build_tree(commands: &mut Commands, theme: &PrismTheme) -> Tree {
    build_bubble(commands, theme, None, true)
}

/// A tooltip drawn in place, showing `tip` (the gallery and the docs show one without hovering).
pub fn spawn_tooltip_preview(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    tip: &Tooltip,
) -> Entity {
    let tree = build_bubble(commands, theme, Some(parent), false);
    commands.queue(move |w: &mut World| {
        if let Some(mut n) = w.get_mut::<Node>(tree.bubble) {
            // In place it is as wide as the room it has, up to the 320 px of the real one.
            n.max_width = Val::Px(MAX_WIDTH);
        }
    });
    let (title, body, kbd, docs) = (
        tip.title.clone(),
        tip.body.clone(),
        tip.kbd.clone(),
        tip.docs.clone(),
    );
    commands.queue(move |w: &mut World| {
        let set_text = |w: &mut World, e: Entity, s: &str| {
            if let Some(mut t) = w.get_mut::<Text>(e) {
                t.0 = s.to_string();
            }
        };
        let show = |w: &mut World, e: Entity, on: bool| {
            if let Some(mut n) = w.get_mut::<Node>(e) {
                n.display = if on { Display::Flex } else { Display::None };
            }
        };
        set_text(w, tree.title, &title);
        set_text(w, tree.body, body.as_deref().unwrap_or(""));
        set_text(w, tree.pill, kbd.as_deref().unwrap_or(""));
        set_text(w, tree.hint, docs.as_deref().unwrap_or(""));
        show(w, tree.body, body.is_some());
        show(w, tree.footer, kbd.is_some() || docs.is_some());
        show(w, tree.pill, kbd.is_some());
        show(w, tree.hint, docs.is_some());
        show(w, tree.bubble, true);
    });
    tree.bubble
}

/// The bubble and its labels. With `popover`, the bubble hangs under a new root-level anchor and
/// is positioned by `Popover`; without, it is a plain child of `parent`.
fn build_bubble(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Option<Entity>,
    popover: bool,
) -> Tree {
    let anchor = if popover {
        Some(
            commands
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(0.0),
                        width: Val::Px(1.0),
                        height: Val::Px(1.0),
                        ..default()
                    },
                    GlobalZIndex(crate::theme::layer::TOOLTIP),
                    inert(),
                    tid("tooltip.anchor"),
                    Name::new("tooltip anchor"),
                ))
                .id(),
        )
    } else {
        None
    };
    let mut bubble_node = Node {
        display: Display::None,
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(2.0),
        max_width: Val::Px(MAX_WIDTH),
        padding: UiRect::axes(Val::Px(10.0), Val::Px(8.0)),
        border: UiRect::all(Val::Px(1.0)),
        border_radius: BorderRadius::all(Val::Px(8.0)),
        ..default()
    };
    bubble_node.min_width = Val::Px(0.0);
    let mut bubble = commands.spawn((
        bubble_node,
        BackgroundColor(theme.color(token::SURFACE_FLOAT)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        inert(),
        Name::new("tooltip"),
    ));
    if let Some(anchor) = anchor {
        bubble.insert((
            Popover {
                positions: placements(),
                window_margin: 8.0,
            },
            tid("tooltip"),
            ChildOf(anchor),
        ));
    } else if let Some(parent) = parent {
        bubble.insert(ChildOf(parent));
    }
    if let Some(shadow) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        bubble.insert(shadow);
    }
    let bubble = bubble.id();
    let text = |commands: &mut Commands, role, color, id: &'static str| {
        commands
            .spawn((
                Text::new(""),
                theme.text(role),
                TextColor(theme.color(color)),
                inert(),
                tid(id),
                ChildOf(bubble),
            ))
            .id()
    };
    let title = text(
        commands,
        TextRole::BodyStrong,
        token::TEXT_PRIMARY,
        "tooltip.title",
    );
    let body = text(
        commands,
        TextRole::Small,
        token::TEXT_SECONDARY,
        "tooltip.text",
    );
    let footer = commands
        .spawn((
            Node {
                display: Display::None,
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                margin: UiRect::top(Val::Px(4.0)),
                ..default()
            },
            inert(),
            ChildOf(bubble),
        ))
        .id();
    let pill = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            Node {
                padding: UiRect::axes(Val::Px(5.0), Val::Px(0.0)),
                border: UiRect {
                    left: Val::Px(1.0),
                    right: Val::Px(1.0),
                    top: Val::Px(1.0),
                    bottom: Val::Px(2.0),
                },
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::KBD_BG)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            inert(),
            tid("tooltip.kbd"),
            ChildOf(footer),
        ))
        .id();
    let hint = commands
        .spawn((
            Text::new(""),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            tid("tooltip.docs"),
            ChildOf(footer),
        ))
        .id();
    Tree {
        anchor: anchor.unwrap_or(Entity::PLACEHOLDER),
        bubble,
        title,
        body,
        footer,
        pill,
        hint,
    }
}

/// The nearest `Tooltip` at or above an entity.
fn tooltip_above(
    mut e: Entity,
    tips: &Query<&Tooltip>,
    parents: &Query<&ChildOf>,
) -> Option<Entity> {
    loop {
        if tips.contains(e) {
            return Some(e);
        }
        e = parents.get(e).ok()?.parent();
    }
}

/// The box of a node in logical UI px through its transform (a target under a scaled canvas
/// reports where it is on screen).
pub fn screen_rect(computed: &ComputedNode, transform: &UiGlobalTransform) -> Rect {
    let half = computed.size() * 0.5;
    let corners = [
        Vec2::new(-half.x, -half.y),
        Vec2::new(half.x, -half.y),
        Vec2::new(half.x, half.y),
        Vec2::new(-half.x, half.y),
    ]
    .map(|c| transform.affine().transform_point2(c) * computed.inverse_scale_factor());
    Rect {
        min: corners
            .iter()
            .copied()
            .reduce(Vec2::min)
            .unwrap_or_default(),
        max: corners
            .iter()
            .copied()
            .reduce(Vec2::max)
            .unwrap_or_default(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    time: Res<Time<Real>>,
    hover: Res<HoverMap>,
    keys: Res<ButtonInput<KeyCode>>,
    focus: Res<InputFocus>,
    focus_visible: Res<InputFocusVisible>,
    mut inputs: MessageReader<PointerInput>,
    mut key_events: MessageReader<KeyboardInput>,
    tips: Query<&Tooltip>,
    parents: Query<&ChildOf>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    theme: Res<PrismTheme>,
    mut state: ResMut<TooltipState>,
    mut ui: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut commands: Commands,
) {
    let now = time.elapsed_secs();
    // The control under the pointer with a tooltip; failing that, the focused one (keyboard).
    let mut target = None;
    if let Some(hits) = hover.get(&PointerId::Mouse) {
        let mut best: Option<(Entity, f32)> = None;
        for (hit, data) in hits {
            if let Some(t) = tooltip_above(*hit, &tips, &parents)
                && best.is_none_or(|(_, d)| data.depth < d)
            {
                best = Some((t, data.depth));
            }
        }
        target = best.map(|(e, _)| e);
    }
    if target.is_none()
        && focus_visible.0
        && let Some(f) = focus.get()
    {
        target = tooltip_above(f, &tips, &parents);
    }

    // A press, a scroll or Esc hides it until the target changes.
    let mut dismissed = false;
    for input in inputs.read() {
        dismissed |= matches!(
            input.action,
            PointerAction::Press(_) | PointerAction::Scroll { .. }
        );
    }
    for k in key_events.read() {
        dismissed |= k.key_code == KeyCode::Escape && k.state.is_pressed();
    }

    if target.is_none() && !state.shown && state.target.is_none() {
        return;
    }
    let hide = |state: &mut TooltipState, ui: &mut Query<&mut Node>| {
        if state.shown {
            if let Some(tree) = state.tree
                && let Ok(mut n) = ui.get_mut(tree.bubble)
            {
                n.display = Display::None;
            }
            state.shown = false;
            state.last_hidden = now;
        }
    };
    let tip_now = target.and_then(|t| tips.get(t).ok().cloned());
    if target != state.target || (target.is_some() && tip_now != state.tip) {
        hide(&mut state, &mut ui);
        state.target = target;
        state.tip = tip_now;
        state.since = now;
        state.suppressed = None;
    }
    if dismissed && state.target.is_some() {
        hide(&mut state, &mut ui);
        state.suppressed = state.target;
    }
    let Some(t) = state.target else {
        return;
    };
    if state.shown || state.suppressed == Some(t) {
        return;
    }
    let delay = if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) {
        0.0
    } else if now - state.last_hidden <= FOLLOW_WINDOW {
        FOLLOW_UP
    } else {
        DELAY
    };
    if now - state.since < delay {
        return;
    }
    let (Ok(tip), Ok((computed, transform))) = (tips.get(t), nodes.get(t)) else {
        return;
    };
    let tree = match state.tree {
        Some(t) => t,
        None => {
            let tree = build_tree(&mut commands, &theme);
            state.tree = Some(tree);
            // The entities exist next frame: show then.
            return;
        }
    };
    let rect = screen_rect(computed, transform);
    if let Ok(mut a) = ui.get_mut(tree.anchor) {
        a.left = Val::Px(rect.min.x);
        a.top = Val::Px(rect.min.y);
        a.width = Val::Px(rect.width());
        a.height = Val::Px(rect.height());
    }
    let mut put = |e: Entity, s: &str| {
        if let Ok(mut t) = texts.get_mut(e)
            && t.0 != s
        {
            t.0 = s.to_string();
        }
    };
    put(tree.title, &tip.title);
    put(tree.body, tip.body.as_deref().unwrap_or(""));
    put(tree.pill, tip.kbd.as_deref().unwrap_or(""));
    put(tree.hint, tip.docs.as_deref().unwrap_or(""));
    let vis = |show: bool| if show { Display::Flex } else { Display::None };
    for (e, show) in [
        (tree.body, tip.body.is_some()),
        (tree.footer, tip.kbd.is_some() || tip.docs.is_some()),
        (tree.pill, tip.kbd.is_some()),
        (tree.hint, tip.docs.is_some()),
    ] {
        if let Ok(mut n) = ui.get_mut(e) {
            n.display = vis(show);
        }
    }
    // An absolute node is as wide as its containing block (the anchor, the width of the control)
    // unless it says: it says what its text needs, up to the maximum.
    let width = {
        let title = tip.title.chars().count() as f32 * 7.2;
        let body = tip
            .body
            .as_deref()
            .map_or(0.0, |b| b.chars().count() as f32 * 6.3);
        let foot = tip
            .docs
            .as_deref()
            .map_or(0.0, |d| d.chars().count() as f32 * 5.8)
            + tip
                .kbd
                .as_deref()
                .map_or(0.0, |k| k.chars().count() as f32 * 6.5 + 18.0);
        (title.max(body).max(foot) + 22.0).clamp(80.0, MAX_WIDTH)
    };
    if let Ok(mut n) = ui.get_mut(tree.bubble) {
        n.display = Display::Flex;
        n.width = Val::Px(width);
    }
    state.shown = true;
    let _ = radius::SM;
}
