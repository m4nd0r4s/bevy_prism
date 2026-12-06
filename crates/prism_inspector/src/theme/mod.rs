//! The design system (`docs/ux-overhaul-proposal.md` §3.8, session U1): color tokens ([`colors`]),
//! the type, spacing, radius, elevation, motion and density scales ([`scale`]), the user's
//! settings ([`UiPrefs`], persisted in `.prism/ui.ron`) and the plugin that loads all of it into
//! Feathers' [`UiTheme`] as a [`ThemeProps`] (namespace `prism.*`; the Feathers tokens are
//! re-pointed at ours, so every Feathers widget takes the theme).
//!
//! Code outside this module uses tokens, never a `Color::srgb` literal (a test greps for it):
//! `ThemeBackgroundColor(token::SURFACE_RAISED)` for a node that follows the theme, or
//! [`PrismTheme::color`] where a system sets a color itself.
//!
//! ## Font atlas policy (prism-az1.16)
//!
//! The glyph atlas costs a flat 1 MiB page per (face, scaled size, weight) and old pages are never
//! freed, so the type scale is a **short fixed list** ([`TextRole::ALL`], 11 combinations, plus the
//! four [`ICON_SIZES`]) with a test that counts them; the atlases are **cleared** when `UiScale`,
//! the density or the window scale factor changes; icons use a 1.0 line height; numbers in columns
//! use JetBrains Mono and numbers inside text use Inter with `tnum`.

pub mod colors;
pub mod contrast;
pub mod prefs;
pub mod scale;
#[cfg(test)]
mod tests;

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use bevy::color::Alpha;
use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::{SemanticToken, SurfaceLevel, ThemeProps, ThemeToken, UiTheme};
use bevy::feathers::tokens::{self, semantic};
use bevy::prelude::*;
use bevy::text::FontAtlasSet;
use bevy::window::PrimaryWindow;
use serde::{Deserialize, Serialize};

pub use colors::{Palette, default_color, token};
pub use prefs::{
    DRAWER_HEIGHT, DetailsPrefs, PREFS_ENV, ThemeName, UI_SCALE_RANGE, UiPrefs, ZONE_WIDTH,
};
pub use scale::{
    Density, DensityMetrics, Elevation, Face, ICON_SIZES, Motion, Pillar, SPACE, TextRole,
    TypeStyle, box_shadow, ease_out_cubic, radius, space,
};

use crate::fonts::{UiFonts, UiFontsPlugin};

/// The stacking order of the UI layers (`GlobalZIndex`), lowest first: the node canvas overlay
/// and its quick-add sit under the shell; popups, toasts, the palette and the tooltip above it.
pub mod layer {
    /// The node canvas overlay (the inspector's column stays visible beside it).
    pub const NODES_OVERLAY: i32 = 900;
    /// The node quick-add palette (over the canvas).
    pub const QUICK_ADD: i32 = 950;
    /// The shell: the right zone and the status bar.
    pub const SHELL: i32 = 1000;
    /// The dialogs of the panels (`Save as`).
    pub const DIALOG: i32 = 1050;
    /// Feathers' own popups (a drop-down), lifted above the shell.
    pub const FEATHERS_POPUP: i32 = 1100;
    /// Toasts.
    pub const TOASTS: i32 = 1200;
    /// The settings popover and the notification list.
    pub const POPOVER: i32 = 1240;
    /// The command palette and its scrim.
    pub const PALETTE: i32 = 1250;
    /// The scrim under a context menu.
    pub const MENU_SCRIM: i32 = 1290;
    /// The scrub readout of a number field.
    pub const SCRUB: i32 = 1295;
    /// A context menu (a submenu is one more).
    pub const MENU: i32 = 1300;
    /// The tooltip.
    pub const TOOLTIP: i32 = 1310;
    /// The error overlay shown while the inspector is closed.
    pub const ERROR_OVERLAY: i32 = 2000;
}

/// The default dark theme as RON (the same table as [`colors::TABLE`]).
pub const DARK_RON: &str = include_str!("prism_dark.ron");

/// The environment variable that points at a theme file of overrides.
pub const THEME_ENV: &str = "PRISM_THEME";

/// A theme file: a name and the color tokens it sets (name without the `prism.` namespace, to a
/// `#rrggbb[aa]` hex). The shipped file lists every token; a project's `.prism/theme.ron` lists
/// only the ones it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeFile {
    /// The theme's name.
    pub name: String,
    /// Token name to hex.
    pub colors: BTreeMap<String, String>,
}

impl ThemeFile {
    /// The table in code as a file.
    pub fn default_dark() -> Self {
        Self {
            name: "prism-dark".into(),
            colors: colors::TABLE
                .iter()
                .map(|(n, h)| ((*n).to_string(), (*h).to_string()))
                .collect(),
        }
    }

    /// Parses RON text.
    ///
    /// # Errors
    ///
    /// The text is not valid RON for a theme file.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        ron::de::from_str(text).map_err(|e| e.to_string())
    }

    /// The file as RON text.
    pub fn to_ron(&self) -> String {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()).expect("serializes")
    }

    /// `.prism/theme.ron`, or the path in `PRISM_THEME`.
    pub fn default_path() -> PathBuf {
        std::env::var_os(THEME_ENV).map_or_else(|| PathBuf::from(".prism/theme.ron"), PathBuf::from)
    }

    /// The palette: the table with this file's colors applied over it.
    ///
    /// # Errors
    ///
    /// An unknown token or a value that is not a hex color.
    pub fn palette(&self) -> Result<Palette, String> {
        let overrides: HashMap<String, String> = self.colors.clone().into_iter().collect();
        Palette::new(&overrides)
    }
}

/// What the widgets and panels read: the palette, the density, the motion setting and the
/// embedded fonts. A resource, rebuilt when [`UiPrefs`] changes.
#[derive(Resource, Clone, Debug)]
pub struct PrismTheme {
    palette: Arc<Palette>,
    /// The density mode in use.
    pub density: Density,
    /// Whether animation is off (§3.8.3).
    pub reduce_motion: bool,
    /// The embedded faces.
    pub fonts: UiFonts,
}

impl PrismTheme {
    /// A theme from a palette and the fonts, at the default density.
    pub fn new(palette: Palette, fonts: UiFonts) -> Self {
        Self {
            palette: Arc::new(palette),
            density: Density::Comfortable,
            reduce_motion: false,
            fonts,
        }
    }

    /// This theme at another density (the gallery shows all three side by side).
    pub fn with_density(&self, density: Density) -> Self {
        Self {
            density,
            ..self.clone()
        }
    }

    /// The palette.
    pub fn palette(&self) -> &Palette {
        &self.palette
    }

    /// Whether two themes share the very same palette (a theme file that was reloaded has a new one).
    pub fn same_palette(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.palette, &other.palette)
    }

    /// Replaces the palette (a theme file that changed on disk): the panels are rebuilt after it.
    pub fn set_palette(&mut self, palette: Palette) {
        self.palette = Arc::new(palette);
    }

    /// The color of a token.
    pub fn color(&self, token: impl Borrow<ThemeToken>) -> Color {
        self.palette.color(token)
    }

    /// A token's color with another alpha.
    pub fn color_a(&self, token: impl Borrow<ThemeToken>, alpha: f32) -> Color {
        self.palette.color(token).with_alpha(alpha)
    }

    /// `base` with `amount` (0 to 1) of `tint` mixed in, **in sRGB** like a CSS `rgba` over a
    /// background: a translucent fill in `bevy_ui` is blended in linear light, which makes a 8%
    /// accent look three times as strong as the mockup's, so a quiet tint is a color of its own.
    pub fn tinted(
        &self,
        base: impl Borrow<ThemeToken>,
        tint: impl Borrow<ThemeToken>,
        amount: f32,
    ) -> Color {
        use bevy::color::Mix;
        let (b, t) = (self.color(base).to_srgba(), self.color(tint).to_srgba());
        Color::Srgba(b.mix(&t, amount))
    }

    /// The sizes of the density in use.
    pub fn metrics(&self) -> DensityMetrics {
        self.density.metrics()
    }

    /// The text font of a role at the density in use.
    pub fn text(&self, role: TextRole) -> TextFont {
        self.font_of(role.style(self.density))
    }

    /// The text font of a role at the **default** density, for what the density does not scale
    /// (the text on the node canvas, whose geometry is fixed: the canvas has its own zoom).
    pub fn text_fixed(&self, role: TextRole) -> TextFont {
        self.font_of(role.style(Density::Comfortable))
    }

    /// An icon face at `px` (one of [`ICON_SIZES`]).
    pub fn icon(&self, px: f32) -> TextFont {
        self.fonts.icon(px)
    }

    /// The motion duration, zero under `reduce_motion`.
    pub fn duration(&self, motion: Motion) -> std::time::Duration {
        motion.duration(self.reduce_motion)
    }

    fn font_of(&self, style: TypeStyle) -> TextFont {
        match style.face {
            Face::Sans => self.fonts.sans(style.px, style.weight),
            Face::Mono => self.fonts.mono(style.px, style.weight),
        }
    }

    /// The distinct `(face, px, weight)` combinations the type scale uses at a density: what the
    /// glyph atlas pays a page for.
    pub fn font_combinations(density: Density) -> Vec<(Face, u32, u16)> {
        let mut set: Vec<(Face, u32, u16)> = TextRole::ALL
            .iter()
            .map(|r| {
                let s = r.style(density);
                (s.face, (s.px * 10.0) as u32, s.weight)
            })
            .collect();
        set.sort_by_key(|(f, px, w)| (*f == Face::Mono, *px, *w));
        set.dedup();
        set
    }
}

/// Feathers' `ThemeProps` built from a palette: Feathers' own token assignments, re-pointed at our
/// colors, plus one assignment per `prism.*` token.
pub fn theme_props(p: &Palette) -> ThemeProps {
    use colors::token as t;
    let c = |tok: &ThemeToken| p.color(tok);
    let none = Color::NONE;
    let mut props = create_dark_theme();
    let base: Vec<(SemanticToken, Color)> = vec![
        (semantic::SURFACE_WINDOW, c(&t::SURFACE_BASE)),
        (semantic::SURFACE_PANE_BODY, c(&t::SURFACE_RAISED)),
        (semantic::SURFACE_PANE_HEADER, c(&t::SURFACE_BASE)),
        (semantic::SURFACE_SUBPANE_BODY, c(&t::SURFACE_RAISED)),
        (semantic::SURFACE_SUBPANE_HEADER, c(&t::SURFACE_HIGH)),
        (semantic::SURFACE_GROUP, c(&t::SURFACE_HIGH)),
        (semantic::SURFACE_DIALOG, c(&t::SURFACE_FLOAT)),
        (semantic::SURFACE_MENU, c(&t::SURFACE_FLOAT)),
        (semantic::BORDER_DEFAULT, c(&t::BORDER_DEFAULT)),
        (semantic::TEXT_DEFAULT, c(&t::TEXT_PRIMARY)),
        (semantic::TEXT_DIM, c(&t::TEXT_SECONDARY)),
        (semantic::TEXT_DISABLED, c(&t::TEXT_DISABLED)),
        (semantic::TEXT_ON_ACCENT, c(&t::TEXT_ON_ACCENT)),
        (semantic::FILL_ACCENT_DEFAULT, c(&t::ACCENT_GRAPH)),
        (semantic::FILL_ACCENT_HOVER, c(&t::ACCENT_GRAPH_STRONG)),
        (semantic::FILL_ACCENT_PRESSED, c(&t::ACCENT_GRAPH_STRONG)),
        (
            semantic::FILL_ACCENT_DISABLED,
            c(&t::TEXT_DISABLED).with_alpha(0.7),
        ),
        (semantic::FILL_SOLID_DEFAULT, c(&t::SURFACE_HIGH)),
        (semantic::FILL_SOLID_HOVER, c(&t::SURFACE_FLOAT)),
        (semantic::FILL_SOLID_PRESSED, c(&t::BORDER_DEFAULT)),
        (
            semantic::FILL_SOLID_DISABLED,
            c(&t::SURFACE_HIGH).with_alpha(0.7),
        ),
        (semantic::FILL_ITEM_DEFAULT, none),
        (semantic::FILL_ITEM_HOVER, c(&t::SURFACE_HIGH)),
        (semantic::FILL_ITEM_PRESSED, c(&t::SURFACE_FLOAT)),
        (semantic::FILL_FIELD_DEFAULT, c(&t::FIELD_BG)),
        (semantic::FILL_FIELD_HOVER, c(&t::FIELD_BG_HOVER)),
        (semantic::FILL_FIELD_PRESSED, c(&t::BORDER_DEFAULT)),
        (semantic::FILL_NONE, none),
        (semantic::AXIS_X, c(&t::STATUS_ERROR)),
        (semantic::AXIS_Y, c(&t::STATUS_SUCCESS)),
        (semantic::AXIS_Z, c(&t::STATUS_INFO)),
        (semantic::AXIS_W, c(&t::TEXT_SECONDARY)),
        (semantic::FOCUS_RING, c(&t::FOCUS_RING)),
    ];
    props.semantic_base = base.into_iter().collect();

    // The levels of §3.8.1: a control one step lighter than the surface it sits on.
    let level = |pairs: Vec<(SemanticToken, Color)>| pairs.into_iter().collect();
    props.semantic_overrides = [
        (
            SurfaceLevel::Highest,
            level(vec![
                (semantic::FILL_SOLID_DEFAULT, c(&t::SURFACE_FLOAT)),
                (semantic::FILL_SOLID_HOVER, c(&t::BORDER_DEFAULT)),
                (semantic::FILL_SOLID_PRESSED, c(&t::BORDER_STRONG)),
                (semantic::FILL_FIELD_DEFAULT, c(&t::SURFACE_FLOAT)),
                (semantic::FILL_FIELD_HOVER, c(&t::BORDER_DEFAULT)),
                (semantic::FILL_FIELD_PRESSED, c(&t::BORDER_STRONG)),
                (semantic::FILL_ITEM_HOVER, c(&t::SURFACE_FLOAT)),
                (semantic::FILL_ITEM_PRESSED, c(&t::BORDER_DEFAULT)),
            ]),
        ),
        (
            SurfaceLevel::Floating,
            level(vec![
                (semantic::FILL_SOLID_DEFAULT, c(&t::BORDER_DEFAULT)),
                (semantic::FILL_SOLID_HOVER, c(&t::BORDER_STRONG)),
                (semantic::FILL_SOLID_PRESSED, c(&t::BORDER_STRONG)),
                (semantic::FILL_FIELD_DEFAULT, c(&t::SURFACE_HIGH)),
                (semantic::FILL_FIELD_HOVER, c(&t::BORDER_DEFAULT)),
                (semantic::FILL_ITEM_HOVER, c(&t::BORDER_DEFAULT)),
                (semantic::FILL_ITEM_PRESSED, c(&t::BORDER_STRONG)),
            ]),
        ),
    ]
    .into_iter()
    .collect();

    // Feathers' text on a control is white-on-accent; ours is a light accent with dark text, so
    // only the primary button takes `text.on_accent`; everything else reads `text.primary`.
    for text_token in [
        tokens::BUTTON_TEXT,
        tokens::MENUITEM_TEXT,
        tokens::LISTROW_TEXT,
        tokens::TEXT_INPUT_TEXT,
        tokens::SLIDER_TEXT,
    ] {
        props
            .token_assignments
            .insert(text_token, semantic::TEXT_DEFAULT);
    }
    // The inspector's text selection is the selection fill, not a solid accent.
    let selection = SemanticToken::new_static("prism.selection.fill");
    props
        .token_assignments
        .insert(tokens::TEXT_INPUT_SELECTION, selection);

    // One assignment per token of ours: `prism.x` reads the semantic `prism.x`.
    for (tok, color) in p.iter() {
        let sem = SemanticToken::new(tok.to_string().into());
        props.token_assignments.insert(tok.clone(), sem.clone());
        props.semantic_base.insert(sem, color);
    }
    props
}

/// Loads the design system: the fonts (and Feathers' replaced), [`UiPrefs`], the palette, the
/// Feathers theme and the systems that apply a change of the prefs.
///
/// With `persist` the plugin reads `.prism/ui.ron` and `.prism/theme.ron` (or the paths of
/// `PRISM_UI_PREFS` and `PRISM_THEME`) at startup and writes the prefs when they change; without
/// it (tests, the gallery) the defaults apply and nothing touches the disk.
#[derive(Default)]
pub struct PrismThemePlugin {
    /// Read and write `.prism/ui.ron` and read `.prism/theme.ron`.
    pub persist: bool,
}

/// Where the prefs are saved, when they persist.
#[derive(Resource, Clone, Debug)]
pub struct PrefsPath(pub Option<PathBuf>);

impl Plugin for PrismThemePlugin {
    fn build(&self, app: &mut App) {
        // The theme before Feathers: `FeathersCorePlugin` does `init_resource::<UiTheme>()` with an
        // empty theme (all magenta) if there is none.
        let unset = app
            .world()
            .get_resource::<UiTheme>()
            .is_none_or(|t| t.0.token_assignments.is_empty());
        if !app.is_plugin_added::<bevy::feathers::FeathersCorePlugin>() {
            app.add_plugins(FeathersPlugins);
        }
        if !app.is_plugin_added::<UiFontsPlugin>() {
            app.add_plugins(UiFontsPlugin);
        }
        let file = if self.persist {
            let path = ThemeFile::default_path();
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| match ThemeFile::from_ron(&text) {
                    Ok(f) => Some(f),
                    Err(e) => {
                        warn!("{}: {e}; using the default theme", path.display());
                        None
                    }
                })
        } else {
            None
        };
        let palette = file
            .as_ref()
            .and_then(|f| {
                f.palette()
                    .map_err(|e| warn!("theme file: {e}; using the default theme"))
                    .ok()
            })
            .unwrap_or_default();
        let prefs_path = self.persist.then(UiPrefs::default_path);
        let prefs = prefs_path
            .as_deref()
            .and_then(UiPrefs::load)
            .unwrap_or_default();
        if unset {
            app.insert_resource(UiTheme(theme_props(&palette)));
        }
        let fonts = app.world().resource::<UiFonts>().clone();
        let mut theme = PrismTheme::new(palette, fonts);
        theme.density = prefs.density;
        theme.reduce_motion = prefs.reduce_motion;
        app.insert_resource(theme)
            .insert_resource(prefs)
            .insert_resource(PrefsPath(prefs_path))
            .add_systems(
                Update,
                (apply_prefs, save_prefs, clear_font_atlases).chain(),
            )
            .add_systems(Update, primary_button_text);
    }
}

/// A primary button is a light accent with a **dark** label (`text.on_accent`), as in the mockups.
/// Feathers starts every button with the normal label color (light, on our theme) and corrects a
/// primary one only on its first hover or press, so a primary button that nobody has touched drew
/// light text on a light fill. This sets the primary label token when the button appears.
fn primary_button_text(
    mut commands: Commands,
    buttons: Query<
        (
            Entity,
            &bevy::feathers::controls::ButtonVariant,
            &bevy::feathers::theme::InheritableThemeTextColor,
            Has<bevy::ui::InteractionDisabled>,
        ),
        Or<(
            Added<bevy::feathers::controls::ButtonVariant>,
            Changed<bevy::feathers::theme::InheritableThemeTextColor>,
        )>,
    >,
) {
    for (e, variant, color, disabled) in &buttons {
        if *variant == bevy::feathers::controls::ButtonVariant::Primary {
            let want = if disabled {
                tokens::BUTTON_PRIMARY_TEXT_DISABLED
            } else {
                tokens::BUTTON_PRIMARY_TEXT
            };
            if color.0 != want {
                commands
                    .entity(e)
                    .try_insert(bevy::feathers::theme::InheritableThemeTextColor(want));
            }
        }
    }
}

/// `UiPrefs` into the theme and `UiScale`. The scale is written only when the prefs say something
/// other than the app already has, so an app that sets its own `UiScale` keeps it.
fn apply_prefs(
    prefs: Res<UiPrefs>,
    path: Res<PrefsPath>,
    mut theme: ResMut<PrismTheme>,
    mut scale: ResMut<UiScale>,
    mut first: Local<bool>,
) {
    if !prefs.is_changed() {
        return;
    }
    let startup = !std::mem::replace(&mut *first, true);
    if theme.density != prefs.density {
        theme.density = prefs.density;
    }
    if theme.reduce_motion != prefs.reduce_motion {
        theme.reduce_motion = prefs.reduce_motion;
    }
    let wants = prefs.ui_scale.clamp(UI_SCALE_RANGE.0, UI_SCALE_RANGE.1);
    if (!startup || path.0.is_some()) && scale.0 != wants {
        scale.0 = wants;
    }
}

/// Writes the prefs when they change (not for the load itself).
fn save_prefs(prefs: Res<UiPrefs>, path: Res<PrefsPath>) {
    if !prefs.is_changed() || prefs.is_added() {
        return;
    }
    if let Some(path) = &path.0
        && let Err(e) = prefs.save(path)
    {
        warn!("could not save {}: {e}", path.display());
    }
}

/// Clears the glyph atlases when `UiScale`, the density or a window's scale factor changes: a
/// page is never freed otherwise, and each scaled size is a page.
fn clear_font_atlases(
    scale: Res<UiScale>,
    theme: Res<PrismTheme>,
    windows: Query<&Window, With<PrimaryWindow>>,
    atlases: Option<ResMut<FontAtlasSet>>,
    mut seen: Local<Option<(f32, Density, f32)>>,
) {
    let factor = windows.iter().next().map_or(1.0, Window::scale_factor);
    let now = (scale.0, theme.density, factor);
    let previous = seen.replace(now);
    if previous.is_some_and(|p| p != now)
        && let Some(mut atlases) = atlases
    {
        atlases.clear();
    }
}
