//! The UI debug overlay (`F9`, `docs/ux-overhaul-proposal.md` §7.2): hover a control and it shows
//! the entity, its [`Name`], its `TestId` (with the `testing` feature), its size, its hit area
//! against the density's minimum and the theme tokens it reads (`prism.surface.high`, ...). It
//! draws an outline around the hovered box and a card in the corner opposite to it. Off by
//! default and free while off: no entity exists until `F9` is pressed.
//!
//! This is part of the `inspector` feature (the whole crate is): a game that does not enable it
//! carries none of it.

use bevy::feathers::theme::{ThemeBackgroundColor, ThemeBorderColor, ThemeTextColor};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiGlobalTransform};

use crate::theme::{PrismTheme, TextRole, token};

/// Whether the overlay is on. `F9` toggles it; a script can set it.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiDebug {
    /// On.
    pub enabled: bool,
}

/// The outline around the hovered box.
#[derive(Component)]
pub struct UiDebugOutline;

/// The card with the numbers and token names (its `Text` is what the overlay says).
#[derive(Component)]
pub struct UiDebugCard;

/// Keeps the overlay out of its own report.
#[derive(Component)]
struct UiDebugPart;

/// Adds the overlay (`F9`). [`crate::InspectorPlugin`] adds it; the gallery and the tests add it
/// alone.
pub struct UiDebugPlugin;

impl Plugin for UiDebugPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiDebug>()
            .add_systems(Update, (toggle, sync_overlay).chain());
    }
}

fn toggle(keys: Option<Res<ButtonInput<KeyCode>>>, mut debug: ResMut<UiDebug>) {
    if keys.is_some_and(|k| k.just_pressed(KeyCode::F9)) {
        debug.enabled = !debug.enabled;
    }
}

/// A node's box in logical UI px.
fn rect_of(node: &ComputedNode, t: &UiGlobalTransform) -> Rect {
    Rect::from_center_size(
        t.translation * node.inverse_scale_factor,
        node.size() * node.inverse_scale_factor,
    )
}

/// The lines the card shows for a hovered node.
pub fn describe(
    entity: Entity,
    name: Option<&str>,
    test_id: Option<&str>,
    rect: Rect,
    hit_min: f32,
    interactive: bool,
    tokens: &[(&'static str, String)],
) -> Vec<String> {
    let mut lines = vec![format!("{}  {entity}", name.unwrap_or("(no Name)"))];
    if let Some(id) = test_id {
        lines.push(format!("id    {id}"));
    }
    lines.push(format!(
        "size  {:.1} x {:.1} px  at ({:.0}, {:.0})",
        rect.width(),
        rect.height(),
        rect.min.x,
        rect.min.y
    ));
    if interactive {
        let ok = rect.width() >= hit_min && rect.height() >= hit_min;
        lines.push(format!(
            "hit   {:.1} x {:.1} px  (minimum {hit_min:.0}){}",
            rect.width(),
            rect.height(),
            if ok { "" } else { "  TOO SMALL" }
        ));
    }
    for (what, tok) in tokens {
        lines.push(format!("{what:<5} {tok}"));
    }
    lines
}

/// What the card reads of a hovered entity besides its box.
type Facts = (
    Option<&'static Name>,
    Has<bevy::ui_widgets::Button>,
    Has<TabIndex>,
    Option<&'static ThemeBackgroundColor>,
    Option<&'static ThemeTextColor>,
    Option<&'static ThemeBorderColor>,
);

#[allow(clippy::too_many_arguments)]
fn sync_overlay(
    mut commands: Commands,
    debug: Res<UiDebug>,
    theme: Res<PrismTheme>,
    hover: Option<Res<HoverMap>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform)>,
    facts: Query<Facts>,
    mut parts: Query<
        (
            Entity,
            &mut Node,
            Option<&Children>,
            Has<UiDebugCard>,
            Has<UiDebugOutline>,
        ),
        With<UiDebugPart>,
    >,
    mut texts: Query<&mut Text, With<UiDebugPart>>,
    window: Query<&Window, With<bevy::window::PrimaryWindow>>,
    #[cfg(any(test, feature = "testing"))] ids: Query<&crate::testing::TestId>,
) {
    if !debug.enabled {
        for (e, ..) in &parts {
            commands.entity(e).despawn();
        }
        return;
    }
    if parts.is_empty() {
        spawn_parts(&mut commands, &theme);
        return;
    }
    // The topmost UI node under the mouse that is not part of the overlay.
    let hit = hover.as_ref().and_then(|h| {
        h.get(&PointerId::Mouse)?
            .iter()
            .filter(|(e, _)| nodes.contains(**e) && !parts.contains(**e))
            .min_by(|a, b| a.1.depth.total_cmp(&b.1.depth))
            .map(|(e, _)| *e)
    });
    let shown = hit.and_then(|e| nodes.get(e).ok().map(|(n, t)| (e, rect_of(n, t))));
    let mut lines = Vec::new();
    if let Some((entity, rect)) = shown {
        let (name, button, tab, bg, text, border) = facts.get(entity).expect("a node has facts");
        let mut tokens: Vec<(&'static str, String)> = Vec::new();
        if let Some(b) = bg {
            tokens.push(("bg", b.0.to_string()));
        }
        if let Some(c) = text {
            tokens.push(("text", c.0.to_string()));
        }
        if let Some(b) = border {
            tokens.push(("line", b.0.to_string()));
        }
        #[cfg(any(test, feature = "testing"))]
        let test_id = ids.get(entity).ok().map(|t| t.0.to_string());
        #[cfg(not(any(test, feature = "testing")))]
        let test_id: Option<String> = None;
        lines = describe(
            entity,
            name.map(Name::as_str),
            test_id.as_deref(),
            rect,
            theme.metrics().hit,
            button || tab,
            &tokens,
        );
    }
    // The card sits in the corner away from the box, so it never covers what it describes.
    let win = window
        .single()
        .map_or(Vec2::new(1280.0, 720.0), |w| w.size());
    let mut card_children = Vec::new();
    for (_, mut node, children, is_card, is_outline) in &mut parts {
        node.display = if shown.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        let Some((_, rect)) = shown else { continue };
        if is_card {
            let (left_half, top_half) =
                (rect.center().x < win.x * 0.5, rect.center().y < win.y * 0.5);
            node.left = if left_half { Val::Auto } else { Val::Px(8.0) };
            node.right = if left_half { Val::Px(8.0) } else { Val::Auto };
            node.top = if top_half { Val::Auto } else { Val::Px(8.0) };
            node.bottom = if top_half { Val::Px(8.0) } else { Val::Auto };
            card_children.extend(children.into_iter().flat_map(|c| c.iter()));
        } else if is_outline {
            node.left = Val::Px(rect.min.x);
            node.top = Val::Px(rect.min.y);
            node.width = Val::Px(rect.width());
            node.height = Val::Px(rect.height());
        }
    }
    let joined = lines.join("\n");
    for child in card_children {
        if let Ok(mut text) = texts.get_mut(child)
            && text.0 != joined
        {
            text.0 = joined.clone();
        }
    }
}

fn spawn_parts(commands: &mut Commands, theme: &PrismTheme) {
    commands.spawn((
        UiDebugPart,
        UiDebugOutline,
        Node {
            position_type: PositionType::Absolute,
            display: Display::None,
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(theme.color_a(token::ACCENT_TOOLS, 0.12)),
        BorderColor::all(theme.color(token::ACCENT_TOOLS)),
        Pickable::IGNORE,
        GlobalZIndex(i32::MAX - 1),
        Name::new("prism_inspector: ui debug outline"),
    ));
    commands
        .spawn((
            UiDebugPart,
            UiDebugCard,
            Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                padding: UiRect::all(Val::Px(8.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(crate::theme::radius::MD)),
                ..default()
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            Pickable::IGNORE,
            GlobalZIndex(i32::MAX),
            Name::new("prism_inspector: ui debug card"),
        ))
        .with_child((
            UiDebugPart,
            Text::new(""),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            Pickable::IGNORE,
        ));
}
