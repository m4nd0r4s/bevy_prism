//! Tokens, fonts and text helpers shared by the widgets and panels (Feathers theme).

use bevy::feathers::constants::fonts;
use bevy::feathers::theme::{ThemeBackgroundColor, ThemeBorderColor, ThemeTextColor, ThemeToken};
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource};

/// The Feathers fonts (embedded FiraSans and FiraMono).
#[derive(Resource, Clone)]
pub struct InspectorFonts {
    /// FiraSans Regular.
    pub regular: Handle<Font>,
    /// FiraSans Bold.
    pub bold: Handle<Font>,
    /// FiraMono Medium (values, errors, tables).
    pub mono: Handle<Font>,
}

impl FromWorld for InspectorFonts {
    fn from_world(world: &mut World) -> Self {
        let server = world.resource::<AssetServer>();
        Self {
            regular: server.load(fonts::REGULAR),
            bold: server.load(fonts::BOLD),
            mono: server.load(fonts::MONO),
        }
    }
}

/// Inspector font sizes.
pub mod size {
    /// Normal text.
    pub const TEXT: f32 = 13.0;
    /// Small (field labels, tables).
    pub const SMALL: f32 = 11.5;
    /// Headers.
    pub const HEADER: f32 = 15.0;
    /// Height of a table/list row (px).
    pub const ROW: f32 = 20.0;
}

/// Text style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    /// FiraSans, primary color.
    Normal,
    /// FiraSans, dim color.
    Dim,
    /// FiraSans Bold, header.
    Header,
    /// FiraMono, primary color.
    Mono,
    /// Small FiraMono, dim color.
    MonoDim,
}

/// A `Text` with the requested style (theme font and color).
pub fn text(fonts: &InspectorFonts, s: impl Into<String>, style: TextStyle) -> impl Bundle {
    let (font, px, token) = match style {
        TextStyle::Normal => (&fonts.regular, size::TEXT, tokens::TEXT_MAIN),
        TextStyle::Dim => (&fonts.regular, size::TEXT, tokens::TEXT_DIM),
        TextStyle::Header => (&fonts.bold, size::HEADER, tokens::TEXT_MAIN),
        TextStyle::Mono => (&fonts.mono, size::SMALL, tokens::TEXT_MAIN),
        TextStyle::MonoDim => (&fonts.mono, size::SMALL, tokens::TEXT_DIM),
    };
    (
        Text::new(s),
        TextFont {
            font: FontSource::Handle(font.clone()),
            font_size: FontSize::Px(px),
            ..default()
        },
        ThemeTextColor(token),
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
