//! Tokens, fontes e helpers de texto partilhados pelos widgets e painéis (tema do Feathers).

use bevy::feathers::constants::fonts;
use bevy::feathers::theme::{ThemeBackgroundColor, ThemeBorderColor, ThemeTextColor, ThemeToken};
use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource};

/// As fontes do Feathers (FiraSans e FiraMono embutidas).
#[derive(Resource, Clone)]
pub struct InspectorFonts {
    /// FiraSans Regular.
    pub regular: Handle<Font>,
    /// FiraSans Bold.
    pub bold: Handle<Font>,
    /// FiraMono Medium (valores, erros, tabelas).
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

/// Tamanhos de fonte do inspector.
pub mod size {
    /// Texto normal.
    pub const TEXT: f32 = 13.0;
    /// Pequeno (rótulos de campo, tabelas).
    pub const SMALL: f32 = 11.5;
    /// Cabeçalhos.
    pub const HEADER: f32 = 15.0;
    /// Altura de uma linha de tabela/lista (px).
    pub const ROW: f32 = 20.0;
}

/// Estilo de um texto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    /// FiraSans, cor principal.
    Normal,
    /// FiraSans, cor apagada.
    Dim,
    /// FiraSans Bold, cabeçalho.
    Header,
    /// FiraMono, cor principal.
    Mono,
    /// FiraMono pequeno, cor apagada.
    MonoDim,
}

/// Um `Text` com o estilo pedido (fonte e cor do tema).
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

/// Fundo por token do tema.
pub fn bg(token: ThemeToken) -> ThemeBackgroundColor {
    ThemeBackgroundColor(token)
}

/// Borda por token do tema.
pub fn border(token: ThemeToken) -> ThemeBorderColor {
    ThemeBorderColor(token)
}

/// Uma linha (flex row) com espaçamento `gap`.
pub fn row(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        column_gap: Val::Px(gap),
        ..default()
    }
}

/// Uma coluna (flex column) com espaçamento `gap`.
pub fn column(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(gap),
        ..default()
    }
}
