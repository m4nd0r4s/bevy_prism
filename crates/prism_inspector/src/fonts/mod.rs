//! The inspector's embedded fonts (prism-az1.2, `docs/spikes/ux.md` (a)): **Inter** for labels,
//! **JetBrains Mono** for numbers and **Prism Icons**, a subset of **Lucide**, for icons. The files
//! are small subsets built by `scripts/fonts/build.sh` (licenses in `NOTICE` and next to the
//! fonts); Inter and JetBrains Mono are variable fonts limited to weights 400 to 600.
//!
//! Not wired into the panels yet: the design system (U1) adopts it. [`UiFontsPlugin`] embeds the
//! assets and fills the [`UiFonts`] resource; an icon is a character of the `icons` face, drawn as
//! text, so it takes the text color and scales with the font size and `UiScale`:
//!
//! ```ignore
//! commands.spawn((Text::new(Icon::Eye.glyph().to_string()), fonts.icon(16.0), TextColor(color)));
//! ```

mod icons;

use bevy::asset::embedded_asset;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource, FontWeight};

pub use icons::Icon;

/// Embeds the font subsets and loads them into [`UiFonts`].
pub struct UiFontsPlugin;

impl Plugin for UiFontsPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "Inter-subset.ttf");
        embedded_asset!(app, "JetBrainsMono-subset.ttf");
        embedded_asset!(app, "lucide-subset.ttf");
        let server = app.world().resource::<AssetServer>();
        let fonts = UiFonts {
            sans: server.load("embedded://prism_inspector/fonts/Inter-subset.ttf"),
            mono: server.load("embedded://prism_inspector/fonts/JetBrainsMono-subset.ttf"),
            icons: server.load("embedded://prism_inspector/fonts/lucide-subset.ttf"),
        };
        app.insert_resource(fonts);
    }
}

/// Handles of the embedded faces, with the `TextFont` constructors the type scale will use.
#[derive(Resource, Clone, Debug)]
pub struct UiFonts {
    /// Inter (variable, weights 400 to 600): labels.
    pub sans: Handle<Font>,
    /// JetBrains Mono (variable, weights 400 to 600): numbers, code.
    pub mono: Handle<Font>,
    /// Lucide subset, one private-use glyph per [`Icon`].
    pub icons: Handle<Font>,
}

impl UiFonts {
    /// Inter at `px` logical pixels and `weight` (400, 500 or 600).
    pub fn sans(&self, px: f32, weight: u16) -> TextFont {
        face(&self.sans, px, weight)
    }

    /// JetBrains Mono at `px` and `weight` (digits are tabular in every weight).
    pub fn mono(&self, px: f32, weight: u16) -> TextFont {
        face(&self.mono, px, weight)
    }

    /// The icon face at `px` (an icon is drawn in a square of `px`).
    pub fn icon(&self, px: f32) -> TextFont {
        face(&self.icons, px, 400)
    }
}

fn face(handle: &Handle<Font>, px: f32, weight: u16) -> TextFont {
    TextFont {
        font: FontSource::Handle(handle.clone()),
        font_size: FontSize::Px(px),
        weight: FontWeight(weight),
        ..default()
    }
}
