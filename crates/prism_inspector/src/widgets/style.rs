//! Text helpers shared by the widgets and panels, on the design system ([`crate::theme`]).

use bevy::feathers::theme::{ThemeBackgroundColor, ThemeBorderColor, ThemeTextColor, ThemeToken};
use bevy::prelude::*;

use crate::theme::{PrismTheme, TextRole, token};

/// What the widgets read: the palette, the density and the fonts. (The name is from before the
/// design system, when it held the three Feathers fonts.)
pub type InspectorFonts = PrismTheme;

/// A table or list row's height at the density in use (px).
pub fn row_height(theme: &PrismTheme) -> f32 {
    theme.metrics().row
}

/// Text style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    /// Body text, primary color.
    Normal,
    /// Body text, secondary color.
    Dim,
    /// A title (15 px, semibold), primary color.
    Header,
    /// A number or code in the mono face, primary color.
    Mono,
    /// A number or code in the mono face, secondary color.
    MonoDim,
}

/// A `Text` with the requested style (theme font and color).
pub fn text(theme: &PrismTheme, s: impl Into<String>, style: TextStyle) -> impl Bundle {
    let (role, color) = match style {
        TextStyle::Normal => (TextRole::Body, token::TEXT_PRIMARY),
        TextStyle::Dim => (TextRole::Body, token::TEXT_SECONDARY),
        TextStyle::Header => (TextRole::Title, token::TEXT_PRIMARY),
        TextStyle::Mono => (TextRole::MonoSmall, token::TEXT_PRIMARY),
        TextStyle::MonoDim => (TextRole::MonoSmall, token::TEXT_SECONDARY),
    };
    (
        Text::new(s),
        theme.text(role),
        ThemeTextColor(color),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
    )
}

/// Background by theme token.
pub fn bg(token: ThemeToken) -> ThemeBackgroundColor {
    ThemeBackgroundColor(token)
}

/// Border by theme token.
pub fn border(token: ThemeToken) -> ThemeBorderColor {
    ThemeBorderColor(token)
}

/// A row (flex row) with `gap` spacing.
pub fn row(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        column_gap: Val::Px(gap),
        ..default()
    }
}

/// A column (flex column) with `gap` spacing.
pub fn column(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(gap),
        ..default()
    }
}
