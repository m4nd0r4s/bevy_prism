//! The inspector's embedded fonts (prism-az1.2, `docs/spikes/ux.md` (a)): **Inter** for labels,
//! **JetBrains Mono** for numbers and **Prism Icons**, a subset of **Lucide**, for icons. The files
//! are small subsets built by `scripts/fonts/build.sh` (licenses in `NOTICE` and next to the
//! fonts); Inter and JetBrains Mono are variable fonts limited to weights 400 to 600.
//!
//! [`UiFontsPlugin`] embeds the assets and fills the [`UiFonts`] resource. It also **replaces
//! Feathers' own FiraSans, FiraMono and PNG chevrons** (prism-az1.16): the Feathers widgets load
//! their fonts and icons from `embedded://bevy_feathers/assets/...`, so the plugin registers Inter,
//! JetBrains Mono and Lucide-drawn chevrons at those paths, and every Feathers widget (buttons,
//! number inputs, menus) draws with the same faces as ours, through the same glyph-atlas pages.
//! An icon is a character of the `icons` face, drawn as text, so it takes the text color and
//! scales with the font size and `UiScale` (set `LineHeight::RelativeToFont(1.0)`: a text line is
//! 1.2 em):
//!
//! ```ignore
//! commands.spawn((Text::new(Icon::Eye.glyph().to_string()), fonts.icon(16.0), TextColor(color)));
//! ```

mod icons;

use std::path::{Path, PathBuf};

use bevy::asset::embedded_asset;
use bevy::asset::io::embedded::EmbeddedAssetRegistry;
use bevy::feathers::constants::fonts as feathers_fonts;
use bevy::prelude::*;
use bevy::text::{FontFeatureTag, FontFeatures, FontSize, FontSource, FontWeight, LineHeight};

pub use icons::Icon;

/// The line height an icon needs: its own size, not the 1.2 em of a text line.
pub const ICON_LINE_HEIGHT: LineHeight = LineHeight::RelativeToFont(1.0);

/// Embeds the font subsets and loads them into [`UiFonts`].
pub struct UiFontsPlugin;

impl Plugin for UiFontsPlugin {
    // The theme plugin adds it, and the U0 spikes' tests add it too: building twice is harmless.
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        // Feathers first: its plugin registers the Fira assets at the paths this one replaces, so
        // a later registration would put Fira back.
        if !app.is_plugin_added::<bevy::feathers::FeathersCorePlugin>() {
            app.add_plugins(bevy::feathers::FeathersPlugins);
        }
        embedded_asset!(app, "Inter-subset.ttf");
        embedded_asset!(app, "JetBrainsMono-subset.ttf");
        embedded_asset!(app, "lucide-subset.ttf");
        let registry = app.world().resource::<EmbeddedAssetRegistry>();
        let replace = |path: &str, bytes: &'static [u8]| {
            registry.insert_asset(PathBuf::new(), Path::new(path), bytes);
        };
        replace("bevy_feathers/assets/fonts/FiraSans-Regular.ttf", INTER);
        replace(
            "bevy_feathers/assets/fonts/FiraMono-Medium.ttf",
            JETBRAINS_MONO,
        );
        replace(
            "bevy_feathers/assets/icons/chevron-down.png",
            include_bytes!("chevron-down.png"),
        );
        replace(
            "bevy_feathers/assets/icons/chevron-right.png",
            include_bytes!("chevron-right.png"),
        );
        replace("bevy_feathers/assets/icons/x.png", include_bytes!("x.png"));
        let server = app.world().resource::<AssetServer>();
        // `sans` and `mono` are the very handles Feathers uses (one glyph-atlas page per
        // face and size, not two).
        let fonts = UiFonts {
            sans: server.load(feathers_fonts::REGULAR),
            mono: server.load(feathers_fonts::MONO),
            icons: server.load("embedded://prism_inspector/fonts/lucide-subset.ttf"),
        };
        app.insert_resource(fonts);
    }
}

const INTER: &[u8] = include_bytes!("Inter-subset.ttf");
const JETBRAINS_MONO: &[u8] = include_bytes!("JetBrainsMono-subset.ttf");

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

    /// Inter with **tabular figures** (`tnum`): numbers inside text keep their width. Columns of
    /// numbers use [`UiFonts::mono`].
    pub fn sans_tnum(&self, px: f32, weight: u16) -> TextFont {
        TextFont {
            font_features: FontFeatures::builder()
                .enable(FontFeatureTag::TABULAR_FIGURES)
                .build(),
            ..face(&self.sans, px, weight)
        }
    }

    /// The icon face at `px` (an icon is drawn in a square of `px`). Pair it with
    /// [`ICON_LINE_HEIGHT`] (a text line is 1.2 em, which would push an icon off center), or use
    /// [`UiFonts::icon_text`].
    pub fn icon(&self, px: f32) -> TextFont {
        face(&self.icons, px, 400)
    }

    /// An icon as a text bundle: the glyph, the face at `px`, the 1.0 line height and `color`.
    pub fn icon_text(&self, icon: Icon, px: f32, color: Color) -> impl Bundle {
        (
            Text::new(icon.glyph().to_string()),
            self.icon(px),
            ICON_LINE_HEIGHT,
            TextColor(color),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
        )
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
