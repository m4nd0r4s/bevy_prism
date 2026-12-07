//! `UiPrefs`: the user's UI settings, persisted in `.prism/ui.ron` beside the project (git-ignored
//! by default, overridable with `PRISM_UI_PREFS`; proposal §10.1 answer 10). Never in a `.pgraph`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::scale::Density;

/// The environment variable that overrides [`UiPrefs::default_path`].
pub const PREFS_ENV: &str = "PRISM_UI_PREFS";

/// The UI scale's range (75% to 200%, §3.8.6).
pub const UI_SCALE_RANGE: (f32, f32) = (0.75, 2.0);

/// The themes. Only the dark theme exists; the tokens keep a light one possible.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeName {
    /// The dark theme of §3.8.2.
    #[default]
    Dark,
}

/// What a Details panel remembers per panel and object type (`docs/ux-overhaul-proposal.md`
/// §5.1): the categories the user opened, and the rows starred as favorites.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetailsPrefs {
    /// The categories the user expanded (by id).
    pub expanded: Vec<String>,
    /// The categories the user collapsed although they would open by default.
    pub collapsed: Vec<String>,
    /// The favorite rows (by id), shown in a section at the top.
    pub favorites: Vec<String>,
}

/// The settings that persist between sessions. Unknown fields in the file are ignored and missing
/// ones take their default, so an older file keeps loading.
#[derive(Resource, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiPrefs {
    /// The density mode (§3.8.5).
    pub density: Density,
    /// The UI scale (`UiScale`), 0.75 to 2.0.
    pub ui_scale: f32,
    /// The theme.
    pub theme: ThemeName,
    /// Turns every animation to 0 ms and disables wire flow and inertia (§3.8.3).
    pub reduce_motion: bool,
    /// The key map's name: a placeholder until U8 (`"default"`, later `"blender"`, `"unity"`).
    pub key_map: String,
    /// What each Details panel remembers, by panel and object type (`materials.StandardMaterial`).
    pub details: BTreeMap<String, DetailsPrefs>,
    /// The width of the right zone, logical px (§3.1: 360 to 960, default 520).
    pub zone_width: f32,
    /// The bottom drawer is open.
    pub drawer_open: bool,
    /// The drawer's height, logical px.
    pub drawer_height: f32,
    /// The drawer's tab (`problems`, `code`, `history`).
    pub drawer_tab: String,
    /// Inset the scene viewport to the area the zone leaves free (§3.1; off: the zone overlays).
    pub inset_viewport: bool,
    /// The panel that was open last (`Materials`, `Buffers`, ...): the shell opens on it.
    pub last_panel: String,
    /// The sub-tab remembered per group (`Compute` to `Buffers`).
    pub sub_tabs: BTreeMap<String, String>,
    /// Silences info and success toasts (§3.6); warnings and errors still show.
    pub do_not_disturb: bool,
    /// The graph workspace's blackboard: its width, logical px (U7).
    pub graph_blackboard_w: f32,
    /// The blackboard shows.
    pub graph_blackboard_open: bool,
    /// The graph workspace's drawer height, logical px.
    pub graph_drawer_h: f32,
    /// The drawer shows.
    pub graph_drawer_open: bool,
    /// The drawer's tab (`problems`, `code`, `history`).
    pub graph_drawer_tab: String,
    /// The graph workspace is in Overlay mode (the canvas alone, over the scene).
    pub graph_overlay_mode: bool,
    /// The commands run last from the palette, newest first (ids).
    pub recents: Vec<String>,
    /// How often each command ran from the palette (ids), for "the most used".
    pub usage: BTreeMap<String, u32>,
    /// The nodes the quick-add added last, newest first (palette keys, U8).
    pub quick_recent: Vec<String>,
    /// The nodes starred in the quick-add (palette keys).
    pub quick_favorites: Vec<String>,
    /// How often each node was added, as a decaying count (palette keys).
    pub quick_counts: BTreeMap<String, f32>,
}

/// The zone's limits and default width (§3.1), logical px.
pub const ZONE_WIDTH: (f32, f32, f32) = (360.0, 960.0, 520.0);
/// The drawer's limits and default height, logical px.
pub const DRAWER_HEIGHT: (f32, f32, f32) = (120.0, 520.0, 220.0);

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            density: Density::Comfortable,
            ui_scale: 1.0,
            theme: ThemeName::Dark,
            reduce_motion: false,
            key_map: "default".into(),
            details: BTreeMap::new(),
            zone_width: ZONE_WIDTH.2,
            drawer_open: false,
            drawer_height: DRAWER_HEIGHT.2,
            drawer_tab: "problems".into(),
            inset_viewport: false,
            last_panel: String::new(),
            sub_tabs: BTreeMap::new(),
            do_not_disturb: false,
            graph_blackboard_w: 260.0,
            graph_blackboard_open: true,
            graph_drawer_h: 180.0,
            graph_drawer_open: true,
            graph_drawer_tab: "problems".into(),
            graph_overlay_mode: false,
            recents: Vec::new(),
            usage: BTreeMap::new(),
            quick_recent: Vec::new(),
            quick_favorites: Vec::new(),
            quick_counts: BTreeMap::new(),
        }
    }
}

impl UiPrefs {
    /// `.prism/ui.ron`, or the path in `PRISM_UI_PREFS`.
    pub fn default_path() -> PathBuf {
        std::env::var_os(PREFS_ENV).map_or_else(|| PathBuf::from(".prism/ui.ron"), PathBuf::from)
    }

    /// The prefs as RON text.
    pub fn to_ron(&self) -> String {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default().struct_names(true))
            .expect("UiPrefs serializes")
    }

    /// Prefs from RON text; the scale is clamped to [`UI_SCALE_RANGE`].
    ///
    /// # Errors
    ///
    /// The text is not valid RON for `UiPrefs`.
    pub fn from_ron(text: &str) -> Result<Self, String> {
        let mut p: UiPrefs = ron::de::from_str(text).map_err(|e| e.to_string())?;
        p.ui_scale = p.ui_scale.clamp(UI_SCALE_RANGE.0, UI_SCALE_RANGE.1);
        p.zone_width = p.zone_width.clamp(ZONE_WIDTH.0, ZONE_WIDTH.1);
        p.drawer_height = p.drawer_height.clamp(DRAWER_HEIGHT.0, DRAWER_HEIGHT.1);
        Ok(p)
    }

    /// Reads a file: `None` if it does not exist, the defaults (and a warning) if it is broken.
    pub fn load(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        match Self::from_ron(&text) {
            Ok(p) => Some(p),
            Err(e) => {
                warn!("{}: {e}; using the default UI settings", path.display());
                Some(Self::default())
            }
        }
    }

    /// Writes the file, creating its folder.
    ///
    /// # Errors
    ///
    /// The folder or the file cannot be written.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, self.to_ron())
    }
}
