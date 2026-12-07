//! The canvas's key maps (proposal §4.9, session U8): the actions the canvas has keys for, the
//! three maps (Prism's own, Blender's and Unity's Shader Graph) as one table, and the lookups the
//! keys, the context menus and the `?` overlay share.
//!
//! The rule of the proposal: an optional map **only adds or changes the keys that differ and never
//! removes a default**. [`chords`] therefore lists the map's own chords first and Prism's after
//! them, so `Tab` still opens the quick-add in the Blender map and `Shift+A` is the Blender way to
//! it. The table test (`tests/key_map.rs`) pins every row of §4.9 and checks that no map binds one
//! chord to two actions.

use bevy::input::keyboard::KeyCode;

/// A key with the modifiers that must be held (and only those). `cmd` is Ctrl or Cmd (as
/// everywhere in the inspector).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The key.
    pub key: KeyCode,
    /// Ctrl or Cmd.
    pub cmd: bool,
    /// Shift.
    pub shift: bool,
    /// Alt or Option.
    pub alt: bool,
}

impl Chord {
    /// The key alone.
    pub const fn key(key: KeyCode) -> Self {
        Self {
            key,
            cmd: false,
            shift: false,
            alt: false,
        }
    }

    /// Ctrl or Cmd and the key.
    pub const fn cmd(key: KeyCode) -> Self {
        Self {
            cmd: true,
            ..Self::key(key)
        }
    }

    /// Shift and the key.
    pub const fn shift(key: KeyCode) -> Self {
        Self {
            shift: true,
            ..Self::key(key)
        }
    }

    /// Alt and the key.
    pub const fn alt(key: KeyCode) -> Self {
        Self {
            alt: true,
            ..Self::key(key)
        }
    }

    /// Ctrl or Cmd, Shift and the key.
    pub const fn cmd_shift(key: KeyCode) -> Self {
        Self {
            cmd: true,
            shift: true,
            ..Self::key(key)
        }
    }

    /// The chord as a hint (`\u{2318}D`, `Shift+T`, `Tab`).
    pub fn label(self) -> String {
        let mut s = String::new();
        if self.cmd {
            s.push_str(if cfg!(target_os = "macos") {
                "\u{2318}"
            } else {
                "Ctrl+"
            });
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(&key_name(self.key));
        s
    }
}

fn key_name(k: KeyCode) -> String {
    match k {
        KeyCode::Delete => "Del".into(),
        KeyCode::Backspace => "\u{232b}".into(),
        KeyCode::Space => "Space".into(),
        KeyCode::Tab => "Tab".into(),
        KeyCode::Home => "Home".into(),
        KeyCode::Slash => "/".into(),
        KeyCode::NumpadDecimal => "Num .".into(),
        KeyCode::F1 => "F1".into(),
        KeyCode::F2 => "F2".into(),
        other => {
            let d = format!("{other:?}");
            d.strip_prefix("Key").unwrap_or(&d).to_string()
        }
    }
}

/// What the canvas has a key for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// The quick-add.
    AddNode,
    /// Delete the selection.
    Delete,
    /// Duplicate the selection.
    Duplicate,
    /// Mute or unmute the selection (M1).
    Mute,
    /// Fold the selection one step (hide unconnected ports).
    Fold,
    /// Show or hide the pictures of the selection.
    TogglePreview,
    /// Group the selection.
    Group,
    /// Ungroup.
    Ungroup,
    /// Frame the selection.
    FrameSelection,
    /// Frame the whole graph.
    FrameAll,
    /// Tidy (the layered layout).
    Tidy,
    /// Straighten the selected nodes' wires.
    Straighten,
    /// Rename the selected node, group or note on the canvas.
    Rename,
    /// The node's documentation.
    Docs,
    /// The shortcuts overlay.
    Shortcuts,
    /// A sticky note at the pointer.
    Note,
}

/// The key maps (a setting, `UiPrefs::key_map`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum KeyMap {
    /// Prism's own keys.
    #[default]
    Prism,
    /// Blender's node editor keys.
    Blender,
    /// Unity Shader Graph's keys.
    Unity,
}

impl KeyMap {
    /// Every map.
    pub const ALL: [KeyMap; 3] = [KeyMap::Prism, KeyMap::Blender, KeyMap::Unity];

    /// The name in the settings file (`default`, `blender`, `unity`); anything else is Prism's.
    pub fn parse(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "blender" => KeyMap::Blender,
            "unity" => KeyMap::Unity,
            _ => KeyMap::Prism,
        }
    }

    /// The name in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            KeyMap::Prism => "default",
            KeyMap::Blender => "blender",
            KeyMap::Unity => "unity",
        }
    }

    /// The name the settings show.
    pub fn title(self) -> &'static str {
        match self {
            KeyMap::Prism => "Default",
            KeyMap::Blender => "Blender",
            KeyMap::Unity => "Unity Shader Graph",
        }
    }
}

use KeyCode as K;

/// Prism's keys: the default of every map.
pub fn prism_chords(a: Action) -> Vec<Chord> {
    match a {
        Action::AddNode => vec![Chord::key(K::Tab)],
        Action::Delete => vec![Chord::key(K::Delete), Chord::key(K::Backspace)],
        Action::Duplicate => vec![Chord::cmd(K::KeyD)],
        Action::Mute => vec![Chord::key(K::KeyM)],
        Action::Fold => vec![Chord::key(K::KeyH)],
        Action::TogglePreview => vec![Chord::key(K::KeyP)],
        Action::Group => vec![Chord::cmd(K::KeyG)],
        Action::Ungroup => vec![Chord::cmd_shift(K::KeyG)],
        Action::FrameSelection => vec![Chord::key(K::KeyF)],
        Action::FrameAll => vec![Chord::key(K::KeyA), Chord::key(K::Home)],
        Action::Tidy => vec![Chord::shift(K::KeyT)],
        Action::Straighten => vec![Chord::shift(K::KeyS)],
        Action::Rename => vec![Chord::key(K::F2)],
        Action::Docs => vec![Chord::key(K::F1)],
        Action::Shortcuts => vec![Chord::shift(K::Slash)],
        Action::Note => vec![Chord::key(K::KeyN)],
    }
}

/// The keys a map adds or changes (§4.9); what it does not list is Prism's.
fn own_chords(map: KeyMap, a: Action) -> Vec<Chord> {
    match map {
        KeyMap::Prism => Vec::new(),
        KeyMap::Blender => match a {
            Action::AddNode => vec![Chord::shift(K::KeyA)],
            Action::Delete => vec![Chord::key(K::KeyX)],
            Action::Duplicate => vec![Chord::shift(K::KeyD)],
            Action::Fold => vec![Chord::cmd(K::KeyH)],
            Action::TogglePreview => vec![Chord::shift(K::KeyH)],
            Action::Group => vec![Chord::cmd(K::KeyJ)],
            Action::Ungroup => vec![Chord::alt(K::KeyP)],
            Action::FrameSelection => vec![Chord::key(K::NumpadDecimal)],
            _ => Vec::new(),
        },
        KeyMap::Unity => match a {
            Action::AddNode => vec![Chord::key(K::Space)],
            Action::TogglePreview => vec![Chord::cmd(K::KeyT)],
            Action::Ungroup => vec![Chord::cmd(K::KeyU)],
            _ => Vec::new(),
        },
    }
}

/// Every action, in the order the `?` overlay lists them.
pub const ACTIONS: [Action; 16] = [
    Action::AddNode,
    Action::Delete,
    Action::Duplicate,
    Action::Mute,
    Action::Fold,
    Action::TogglePreview,
    Action::Group,
    Action::Ungroup,
    Action::FrameSelection,
    Action::FrameAll,
    Action::Tidy,
    Action::Straighten,
    Action::Rename,
    Action::Docs,
    Action::Shortcuts,
    Action::Note,
];

impl Action {
    /// What the overlay and the menus call it.
    pub fn title(self) -> &'static str {
        match self {
            Action::AddNode => "Add node",
            Action::Delete => "Delete",
            Action::Duplicate => "Duplicate",
            Action::Mute => "Mute",
            Action::Fold => "Fold ports",
            Action::TogglePreview => "Toggle preview",
            Action::Group => "Group",
            Action::Ungroup => "Ungroup",
            Action::FrameSelection => "Frame selection",
            Action::FrameAll => "Frame all",
            Action::Tidy => "Tidy",
            Action::Straighten => "Straighten",
            Action::Rename => "Rename",
            Action::Docs => "Documentation",
            Action::Shortcuts => "Shortcuts",
            Action::Note => "Add note",
        }
    }

    /// The group of the `?` overlay the action is listed in.
    pub fn group(self) -> &'static str {
        match self {
            Action::AddNode | Action::Delete | Action::Duplicate | Action::Note => "Edit",
            Action::Mute | Action::Fold | Action::TogglePreview | Action::Rename => "Nodes",
            Action::Group | Action::Ungroup | Action::Tidy | Action::Straighten => "Layout",
            Action::FrameSelection | Action::FrameAll => "View",
            Action::Docs | Action::Shortcuts => "Help",
        }
    }
}

/// The chords of `a` in `map`: the map's own first, then Prism's (a default is never removed).
pub fn chords(map: KeyMap, a: Action) -> Vec<Chord> {
    let mut v = own_chords(map, a);
    for c in prism_chords(a) {
        if !v.contains(&c) {
            v.push(c);
        }
    }
    v
}

/// The action a key press asks for in `map`.
pub fn action_for(map: KeyMap, chord: Chord) -> Option<Action> {
    ACTIONS
        .into_iter()
        .find(|a| chords(map, *a).contains(&chord))
}

/// The hint of an action in `map` (its first chord): `Shift+A`, `Tab`.
pub fn hint(map: KeyMap, a: Action) -> String {
    chords(map, a)
        .first()
        .map_or_else(String::new, |c| c.label())
}
