//! `EmptyState` and `Skeleton` (`docs/ux-overhaul-proposal.md` §6.1, §6.2): no blank lists and no
//! black squares.
//!
//! An **empty state** is an icon, one sentence that says what is missing and the next step (a
//! button). A **skeleton** is a shimmering placeholder for something that is being built: it
//! shows nothing for the first 200 ms (so fast things do not flicker), then a gradient that
//! moves, or a still one under `reduce_motion`.

use std::borrow::Cow;
use std::time::Duration;

use bevy::prelude::*;
use bevy::ui::{BackgroundGradient, ColorStop, Gradient, InterpolationColorSpace, LinearGradient};

use super::common::{inert, tid};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{PrismTheme, TextRole, token};

/// Nothing shows before this (§6.2).
pub const SKELETON_DELAY: Duration = Duration::from_millis(200);
/// One sweep of the shimmer.
pub const SHIMMER_PERIOD: f32 = 1.4;

/// What an empty state offers as the next step.
#[derive(Clone, Debug)]
pub struct EmptyAction {
    /// The `TestId` of the button.
    pub id: Cow<'static, str>,
    /// A verb: `Open the guide`.
    pub label: String,
}

/// Spawns an empty state under `parent`: an icon tile, a title, a sentence and an optional button.
#[allow(clippy::too_many_arguments)]
pub fn spawn_empty_state(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    icon: Icon,
    title: &str,
    sentence: &str,
    action: Option<EmptyAction>,
) -> Entity {
    let id: Cow<'static, str> = id.into();
    let root = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(6.0),
                padding: UiRect::axes(Val::Px(24.0), Val::Px(26.0)),
                ..default()
            },
            tid(id.clone()),
            ChildOf(parent),
            Name::new("empty state"),
        ))
        .id();
    let tile = commands
        .spawn((
            Node {
                width: Val::Px(44.0),
                height: Val::Px(44.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(12.0)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_HIGH)),
            inert(),
            ChildOf(root),
        ))
        .id();
    commands.spawn((
        Text::new(icon.glyph().to_string()),
        theme.icon(24.0),
        ICON_LINE_HEIGHT,
        TextColor(theme.color(token::STATUS_SUCCESS)),
        inert(),
        ChildOf(tile),
    ));
    commands.spawn((
        Text::new(title),
        theme.text(TextRole::BodyStrong),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        TextLayout {
            justify: Justify::Center,
            ..default()
        },
        inert(),
        tid(format!("{id}.title")),
        ChildOf(root),
    ));
    commands.spawn((
        Text::new(sentence),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_TERTIARY)),
        TextLayout {
            justify: Justify::Center,
            ..default()
        },
        Node {
            max_width: Val::Px(320.0),
            ..default()
        },
        inert(),
        tid(format!("{id}.text")),
        ChildOf(root),
    ));
    if let Some(a) = action {
        let b = crate::widgets::controls::button(commands, root, &a.label, false)
            .insert(Node {
                margin: UiRect::top(Val::Px(8.0)),
                height: Val::Px(theme.metrics().hit.max(24.0)),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(0.0)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(5.0)),
                ..default()
            })
            .id();
        #[cfg(any(test, feature = "testing"))]
        commands
            .entity(b)
            .insert(crate::testing::TestId::new(a.id.clone()));
        let _ = b;
    }
    root
}

/// A placeholder that shimmers once it has been waiting for [`SKELETON_DELAY`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Skeleton {
    born: Option<Duration>,
}

impl Skeleton {
    /// Whether the placeholder shows yet (after the delay).
    pub fn is_visible(&self, now: Duration) -> bool {
        self.born
            .is_some_and(|b| now.saturating_sub(b) >= SKELETON_DELAY)
    }
}

/// Spawns a skeleton block of `size` (`Val::Percent(100.0)` wide is fine).
pub fn spawn_skeleton(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    id: impl Into<Cow<'static, str>>,
    width: Val,
    height: f32,
) -> Entity {
    commands
        .spawn((
            Node {
                width,
                height: Val::Px(height),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                flex_shrink: 0.0,
                ..default()
            },
            BackgroundColor(Color::NONE),
            BackgroundGradient(vec![gradient(theme, 0.5, false)]),
            inert(),
            Skeleton::default(),
            tid(id.into()),
            ChildOf(parent),
            Name::new("skeleton"),
        ))
        .id()
}

fn gradient(theme: &PrismTheme, center: f32, visible: bool) -> Gradient {
    let base = if visible {
        theme.color(token::SURFACE_RAISED)
    } else {
        Color::NONE
    };
    let hi = if visible {
        theme.color(token::SURFACE_FLOAT)
    } else {
        Color::NONE
    };
    let c = center.clamp(0.0, 1.0);
    let w = 0.25;
    Gradient::Linear(LinearGradient {
        angle: std::f32::consts::FRAC_PI_2,
        stops: vec![
            ColorStop::new(base, Val::Percent(0.0)),
            ColorStop::new(base, Val::Percent(((c - w).max(0.0)) * 100.0)),
            ColorStop::new(hi, Val::Percent(c * 100.0)),
            ColorStop::new(base, Val::Percent(((c + w).min(1.0)) * 100.0)),
            ColorStop::new(base, Val::Percent(100.0)),
        ],
        color_space: InterpolationColorSpace::Srgba,
    })
}

/// Starts the clock of a new skeleton and moves the shimmer of the ones that show. Nothing runs
/// without a skeleton.
pub(super) fn animate(
    time: Res<Time<Real>>,
    theme: Res<PrismTheme>,
    mut skeletons: Query<(&mut Skeleton, &mut BackgroundGradient)>,
) {
    let now = time.elapsed();
    for (mut s, mut g) in &mut skeletons {
        let born = *s.born.get_or_insert(now);
        let visible = now.saturating_sub(born) >= SKELETON_DELAY;
        let t = if theme.reduce_motion || !visible {
            0.5
        } else {
            let phase = (now.as_secs_f32() - born.as_secs_f32()) / SHIMMER_PERIOD;
            let p = phase.fract();
            // Sweep from before the left edge to past the right edge.
            -0.25 + p * 1.5
        };
        g.0 = vec![gradient(&theme, t, visible)];
    }
}
