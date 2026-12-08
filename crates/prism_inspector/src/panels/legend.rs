//! The **legend** of the view mode (`docs/ux-overhaul-proposal.md` §5.8, session U10): a small card
//! at the bottom left of the scene, above the status bar, while a mode other than Lit is on. It
//! names the mode, says what a pixel shows and carries the **key** to its colors: a ramp with its
//! scale (Overdraw, Complexity, Roughness) or swatches (Normals, NaN, Material id).
//!
//! The text of every mode is [`prism_debug::DebugView::legend`]; this file only draws it. The card
//! is built when the mode changes and despawned when the mode is Lit or the inspector closes.

use bevy::prelude::*;
use bevy::ui::{
    BackgroundGradient, ColorStop, Gradient, InterpolationColorSpace, LinearGradient, UiTransform,
};
use prism_debug::{Legend, LegendKey};

use super::InspectorUi;
use crate::shell::STATUS_H;
use crate::theme::{Elevation, PrismTheme, TextRole, box_shadow, layer, token};
use crate::view::{CurrentView, ViewSelection};
use crate::widgets::kit::ChipTone;
use crate::widgets::kit::common::{inert, tid};

/// The card's width (logical px).
pub const WIDTH: f32 = 252.0;

/// The legend card in the scene.
#[derive(Component)]
pub struct LegendCard(pub ViewSelection);

/// What the legend shows for a mode: the card for a Prism mode, a line for an overlay.
pub fn legend_of(sel: ViewSelection) -> Option<Legend> {
    match sel {
        ViewSelection::Prism(v) => v.legend(),
        ViewSelection::Overlay(m) => Some(Legend {
            title: m.name(),
            summary: "a renderer buffer drawn over the scene (bevy_dev_tools)",
            keys: Vec::new(),
        }),
    }
}

fn linear(c: [f32; 3]) -> Color {
    Color::linear_rgb(c[0], c[1], c[2])
}

/// Spawns the card for `legend`, a root node. Returns it.
pub fn spawn_legend(
    commands: &mut Commands,
    theme: &PrismTheme,
    sel: ViewSelection,
    legend: &Legend,
) -> Entity {
    let mut root = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(12.0),
            bottom: Val::Px(STATUS_H + 12.0),
            width: Val::Px(WIDTH),
            padding: UiRect::all(Val::Px(10.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(6.0),
            ..default()
        },
        BackgroundColor(theme.color_a(token::SURFACE_FLOAT, 0.94)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        GlobalZIndex(layer::SHELL - 1),
        LegendCard(sel),
        tid("view.legend"),
        Name::new("prism_inspector: view mode legend"),
    ));
    if let Some(shadow) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        root.insert(shadow);
    }
    let root = root.id();
    commands.spawn((
        Text::new(legend.title),
        theme.text(TextRole::Title),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        tid("view.legend.title"),
        ChildOf(root),
    ));
    commands.spawn((
        Text::new(legend.summary),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::WordBoundary,
            ..default()
        },
        ChildOf(root),
    ));
    for key in &legend.keys {
        match key {
            LegendKey::Ramp { stops, ticks } => {
                commands.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(12.0),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BorderColor::all(theme.color(token::BORDER_DEFAULT)),
                    BackgroundGradient(vec![Gradient::Linear(LinearGradient {
                        angle: std::f32::consts::FRAC_PI_2,
                        stops: stops
                            .iter()
                            .map(|(p, c)| ColorStop::new(linear(*c), Val::Percent(p * 100.0)))
                            .collect(),
                        color_space: InterpolationColorSpace::Srgba,
                    })]),
                    inert(),
                    tid("view.legend.ramp"),
                    ChildOf(root),
                ));
                // The scale under the ramp: a label at its position.
                let scale = commands
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Px(14.0),
                            ..default()
                        },
                        ChildOf(root),
                    ))
                    .id();
                for (p, label) in ticks {
                    let mut node = Node {
                        position_type: PositionType::Absolute,
                        top: Val::Px(0.0),
                        ..default()
                    };
                    let mut transform = UiTransform::default();
                    if *p <= 0.001 {
                        node.left = Val::Px(0.0);
                    } else if *p >= 0.999 {
                        node.right = Val::Px(0.0);
                    } else {
                        node.left = Val::Percent(p * 100.0);
                        transform = UiTransform::from_translation(Val2::percent(-50.0, 0.0));
                    }
                    commands.spawn((
                        Text::new(label.clone()),
                        theme.text(TextRole::Caption),
                        TextColor(theme.color(token::TEXT_SECONDARY)),
                        TextLayout {
                            linebreak: LineBreak::NoWrap,
                            ..default()
                        },
                        node,
                        transform,
                        ChildOf(scale),
                    ));
                }
            }
            LegendKey::Swatch { color, label } => {
                let r = commands
                    .spawn((
                        Node {
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(8.0),
                            ..default()
                        },
                        ChildOf(root),
                    ))
                    .id();
                commands.spawn((
                    Node {
                        width: Val::Px(14.0),
                        height: Val::Px(14.0),
                        flex_shrink: 0.0,
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(linear(*color)),
                    BorderColor::all(theme.color(token::BORDER_DEFAULT)),
                    tid("view.legend.swatch"),
                    ChildOf(r),
                ));
                commands.spawn((
                    Text::new(*label),
                    theme.text(TextRole::Small),
                    TextColor(theme.color(token::TEXT_PRIMARY)),
                    TextLayout {
                        linebreak: LineBreak::NoWrap,
                        ..default()
                    },
                    ChildOf(r),
                ));
            }
        }
    }
    let _ = ChipTone::Neutral;
    root
}

/// Keeps the card in step with the view mode: built on a change, gone with Lit or a closed inspector.
pub(crate) fn sync(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    view: Res<CurrentView>,
    theme: Res<PrismTheme>,
    cards: Query<(Entity, &LegendCard)>,
) {
    let want = (ui.open && ui.ui.is_some())
        .then(|| legend_of(view.0))
        .flatten();
    let have = cards.iter().next();
    match (want, have) {
        (None, Some((e, _))) => commands.entity(e).despawn(),
        (Some(l), Some((e, c))) if c.0 != view.0 => {
            commands.entity(e).despawn();
            spawn_legend(&mut commands, &theme, view.0, &l);
        }
        (Some(l), None) => {
            spawn_legend(&mut commands, &theme, view.0, &l);
        }
        _ => {}
    }
}

pub(crate) fn build(app: &mut App) {
    app.add_systems(
        Update,
        sync.in_set(crate::shell::UiSpan::Systems)
            .run_if(resource_exists::<CurrentView>),
    );
}
