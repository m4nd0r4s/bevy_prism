//! The color tokens of `docs/ux-overhaul-proposal.md` §3.8.2 as a table: one line per token, with
//! its Feathers [`ThemeToken`] (`prism.<name>`) and its default value.
//!
//! Three layers (§3.8.1): the **primitive** is the hex in the table, the **semantic** tokens are
//! `surface.*`, `text.*`, `accent.*`, `status.*`, and the **component** tokens (`field.*`,
//! `node.*`, `port.*`, `category.*`, `viz.*`) name where a color is used so a theme can change one
//! without the other. Code outside `theme/` uses tokens only: a test greps `Color::srgb` there.
//!
//! The same table is `prism_dark.ron` (a test keeps the two equal) and a project can override any
//! token in `.prism/theme.ron` (see [`super::ThemeFile`]).

use std::borrow::Borrow;
use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::color::Srgba;
use bevy::feathers::theme::ThemeToken;
use bevy::prelude::Color;

/// Defines the [`token`] constants and the [`TABLE`] from one list, so a token cannot exist
/// without a value or the other way round.
macro_rules! colors {
    ($( $(#[$m:meta])* $id:ident = $name:literal, $hex:literal; )*) => {
        /// The Feathers [`ThemeToken`] of every color token (`prism.<name>`).
        pub mod token {
            use bevy::feathers::theme::ThemeToken;
            $( $(#[$m])* pub const $id: ThemeToken = ThemeToken::new_static(concat!("prism.", $name)); )*
        }

        /// Every color token: its name (without the `prism.` namespace) and its default value
        /// (`#rrggbb` or `#rrggbbaa`).
        pub const TABLE: &[(&str, &str)] = &[ $( ($name, $hex) ),* ];
    };
}

colors! {
    // ---- surfaces (the layers of §3.8.1; `SurfaceLevel::Base/Higher/Highest/Floating`) --------
    /// The node canvas.
    SURFACE_CANVAS = "surface.canvas", "#111318";
    /// The window and the panel body.
    SURFACE_BASE = "surface.base", "#16181d";
    /// Cards and drawers.
    SURFACE_RAISED = "surface.raised", "#1c1f26";
    /// Fields and hovered rows.
    SURFACE_HIGH = "surface.high", "#232730";
    /// Menus, popovers and the palette.
    SURFACE_FLOAT = "surface.float", "#2a2f3a";
    /// The status bar.
    SURFACE_STATUS = "surface.status", "#0f1115";
    // ---- borders ------------------------------------------------------------------------------
    /// Dividers.
    BORDER_SUBTLE = "border.subtle", "#262a33";
    /// Fields and cards.
    BORDER_DEFAULT = "border.default", "#343a46";
    /// Hover.
    BORDER_STRONG = "border.strong", "#4a5262";
    // ---- text ---------------------------------------------------------------------------------
    /// Text.
    TEXT_PRIMARY = "text.primary", "#e6e9ef";
    /// Labels.
    TEXT_SECONDARY = "text.secondary", "#aab1be";
    /// Captions, placeholders, units (not for essential text on fields).
    TEXT_TERTIARY = "text.tertiary", "#7e8696";
    /// Disabled (exempt from the contrast rule, paired with a lock or strike icon).
    TEXT_DISABLED = "text.disabled", "#5b6272";
    /// Text on an accent fill (the primary button).
    TEXT_ON_ACCENT = "text.on_accent", "#14111f";
    // ---- pillar accents: navigation and identity (§3.8.2) ---------------------------------------
    /// Compute, Buffers, Dependencies.
    ACCENT_COMPUTE = "accent.compute", "#38bdf8";
    /// Materials.
    ACCENT_MATERIALS = "accent.materials", "#fbbf24";
    /// VFX, Particles.
    ACCENT_VFX = "accent.vfx", "#f472b6";
    /// Nodes, the selection ring in the editor, the focus ring.
    ACCENT_GRAPH = "accent.graph", "#a78bfa";
    /// Textures, Problems, debug.
    ACCENT_TOOLS = "accent.tools", "#34d399";
    /// Compute at 14% (tab hover, chip fill).
    ACCENT_COMPUTE_DIM = "accent.compute.dim", "#38bdf824";
    /// Materials at 14%.
    ACCENT_MATERIALS_DIM = "accent.materials.dim", "#fbbf2424";
    /// VFX at 14%.
    ACCENT_VFX_DIM = "accent.vfx.dim", "#f472b624";
    /// Graph at 14%.
    ACCENT_GRAPH_DIM = "accent.graph.dim", "#a78bfa24";
    /// Tools at 14%.
    ACCENT_TOOLS_DIM = "accent.tools.dim", "#34d39924";
    /// Compute, 12% lighter (hover).
    ACCENT_COMPUTE_STRONG = "accent.compute.strong", "#50c5f9";
    /// Materials, 12% lighter.
    ACCENT_MATERIALS_STRONG = "accent.materials.strong", "#fbc73e";
    /// VFX, 12% lighter.
    ACCENT_VFX_STRONG = "accent.vfx.strong", "#f583bf";
    /// Graph, 12% lighter.
    ACCENT_GRAPH_STRONG = "accent.graph.strong", "#b299fb";
    /// Tools, 12% lighter.
    ACCENT_TOOLS_STRONG = "accent.tools.strong", "#4cd8a5";
    // ---- status ---------------------------------------------------------------------------------
    /// Error.
    STATUS_ERROR = "status.error", "#f87171";
    /// Warning.
    STATUS_WARNING = "status.warning", "#fb923c";
    /// Info.
    STATUS_INFO = "status.info", "#60a5fa";
    /// Success.
    STATUS_SUCCESS = "status.success", "#34d399";
    /// Error at 12% (chip fill).
    STATUS_ERROR_DIM = "status.error.dim", "#f871711f";
    /// Warning at 12%.
    STATUS_WARNING_DIM = "status.warning.dim", "#fb923c1f";
    /// Info at 12%.
    STATUS_INFO_DIM = "status.info.dim", "#60a5fa1f";
    /// Success at 12%.
    STATUS_SUCCESS_DIM = "status.success.dim", "#34d3991f";
    // ---- interaction ----------------------------------------------------------------------------
    /// A selected row or node: the accent at 18%.
    SELECTION_FILL = "selection.fill", "#a78bfa2e";
    /// Keyboard focus (2 px, 2 px offset).
    FOCUS_RING = "focus.ring", "#a78bfa";
    /// The scrim behind a modal (40%).
    SCRIM = "scrim", "#00000066";
    /// The popover shadow (45%).
    SHADOW_POPOVER = "shadow.popover", "#00000073";
    /// The modal shadow (55%).
    SHADOW_MODAL = "shadow.modal", "#0000008c";
    // ---- components: fields and buttons ----------------------------------------------------------
    /// A field's fill.
    FIELD_BG = "field.bg", "#232730";
    /// A hovered field.
    FIELD_BG_HOVER = "field.bg.hover", "#2a2f3a";
    /// A field being edited.
    FIELD_BG_EDIT = "field.bg.edit", "#14161c";
    /// A field's border at rest.
    FIELD_BORDER = "field.border", "#343a46";
    /// The tick of a vector field's X component.
    FIELD_AXIS_X = "field.axis.x", "#f87171";
    /// The tick of a vector field's Y component.
    FIELD_AXIS_Y = "field.axis.y", "#4ade80";
    /// The tick of a vector field's Z component.
    FIELD_AXIS_Z = "field.axis.z", "#60a5fa";
    /// The tick of a vector field's W component.
    FIELD_AXIS_W = "field.axis.w", "#7e8696";
    /// The track of a switch that is off.
    SWITCH_TRACK = "switch.track", "#343a46";
    /// The kbd pill's fill (a shortcut in a tooltip or a menu).
    KBD_BG = "kbd.bg", "#232730";
    /// An overlay panel's border (the nodes overlay, the palette).
    OVERLAY_BORDER = "overlay.border", "#343a46";
    // ---- the previews (prism-az1.31): what the preview scenes are drawn on ------------------------
    /// The dark background of the material preview, the main preview and the thumbnails' atlas.
    PREVIEW_BG = "preview.bg", "#1a1a1f";
    /// The main preview's light background.
    PREVIEW_BG_LIGHT = "preview.bg.light", "#b8bcc6";
    /// A square of the main preview's checkerboard.
    PREVIEW_CHECKER_A = "preview.checker.a", "#282b32";
    /// The other square.
    PREVIEW_CHECKER_B = "preview.checker.b", "#343840";
    /// The top of the main preview's gradient.
    PREVIEW_GRADIENT_TOP = "preview.gradient.top", "#3a404e";
    /// The bottom of the main preview's gradient.
    PREVIEW_GRADIENT_BOTTOM = "preview.gradient.bottom", "#14161c";
    // ---- components: the node canvas --------------------------------------------------------------
    /// A node's body.
    NODE_BODY = "node.body", "#1c1f26";
    /// A node's border at rest.
    NODE_BORDER = "node.border", "#343a46";
    /// A hovered node's border.
    NODE_BORDER_HOVER = "node.border.hover", "#4a5262";
    /// A node's title.
    NODE_TITLE = "node.title", "#e6e9ef";
    /// A port's label and a dim caption on a node.
    NODE_LABEL = "node.label", "#aab1be";
    /// The ink of an icon on a node's header (the eye, open).
    NODE_ICON = "node.icon", "#e6e9ef";
    /// A closed eye and other muted ink.
    NODE_ICON_MUTED = "node.icon.muted", "#7e8696";
    /// An inline preview's slot (behind the tile).
    NODE_SLOT = "node.slot", "#111318";
    /// The border of an inline preview's slot.
    NODE_SLOT_BORDER = "node.slot.border", "#262a33";
    /// The text on a badge (dark, on the status color).
    NODE_BADGE_TEXT = "node.badge.text", "#14111f";
    /// A button laid over a thumbnail (size, shape).
    NODE_BUTTON_BG = "node.button.bg", "#0f1115b8";
    /// The dots of the canvas grid (every 24 canvas units).
    CANVAS_DOT = "canvas.dot", "#2a2f38";
    /// The stronger dots of the canvas grid (every fifth).
    CANVAS_DOT_MAJOR = "canvas.dot.major", "#3a404b";
    /// A wire the stroke of the cut gesture would delete, and the stroke itself.
    WIRE_CUT = "wire.cut", "#f87171";
    /// The minimap's panel.
    MINIMAP_BG = "minimap.bg", "#2a2f3ad1";
    /// The minimap's viewport rectangle (the area the canvas shows).
    MINIMAP_VIEW = "minimap.view", "#a78bfa";
    /// The marquee's fill.
    MARQUEE_FILL = "marquee.fill", "#a78bfa1f";
    /// The marquee's border.
    MARQUEE_BORDER = "marquee.border", "#a78bfae6";
    /// A group frame's default color.
    GROUP_DEFAULT = "group.default", "#5b8def";
    /// A group's title text.
    GROUP_TITLE = "group.title", "#f5f6fa";
    /// A sticky comment's fill.
    NOTE_BG = "note.bg", "#f5d66bf2";
    /// A sticky comment's border when selected.
    NOTE_BORDER_SELECTED = "note.border.selected", "#ffffff";
    /// A sticky comment's border at rest.
    NOTE_BORDER = "note.border", "#b3942f";
    /// A sticky comment's text.
    NOTE_TEXT = "note.text", "#291f0a";
    /// A sticky comment's resize grip.
    NOTE_GRIP = "note.grip", "#73571bb3";
    /// The hover card of a badge or a tooltip on the canvas.
    CARD_BG = "card.bg", "#1a1a21eb";
    /// Text on that card.
    CARD_TEXT = "card.text", "#f2f2f9";
    // ---- categories (§4.2): the hue of a node's header, tinted at about 38% over `surface.high` ---
    /// `Input: uv`, `Time`, `ViewDirection`.
    CATEGORY_INPUT = "category.input", "#4ade80";
    /// `Const`, `Color`, `Property`.
    CATEGORY_CONSTANT = "category.constant", "#2dd4bf";
    /// `Mul`, `Add`, `Dot`.
    CATEGORY_MATH = "category.math", "#94a3b8";
    /// `Swizzle`, `Combine`, `Split`.
    CATEGORY_VECTOR = "category.vector", "#60a5fa";
    /// `Sample Texture2d`, `Triplanar Sample`.
    CATEGORY_TEXTURE = "category.texture", "#fb7185";
    /// `Blend Overlay`, `Luminance`.
    CATEGORY_COLOR = "category.color", "#fb923c";
    /// `fbm3`, `Worley`.
    CATEGORY_PROCEDURAL = "category.procedural", "#e879f9";
    /// `LightInput`, `Standard Light`.
    CATEGORY_LIGHTING = "category.lighting", "#facc15";
    /// `StaticSwitch`, `Select`, `Reroute`, `Varying`.
    CATEGORY_FLOW = "category.flow", "#22d3ee";
    /// Subgraphs, `Custom`, `Expression`.
    CATEGORY_SUBGRAPH = "category.subgraph", "#818cf8";
    /// `Surface Output` and the other outputs.
    CATEGORY_OUTPUT = "category.output", "#3b82f6";
    // ---- ports and wires by type (§4.2): hue is kept, shape is added elsewhere -------------------
    /// `f32`.
    PORT_F32 = "port.f32", "#9ecc9e";
    /// `i32`, `u32`.
    PORT_INT = "port.int", "#80a8f5";
    /// `bool`.
    PORT_BOOL = "port.bool", "#eb7373";
    /// `vec2`.
    PORT_VEC2 = "port.vec2", "#80d9d1";
    /// `vec3`.
    PORT_VEC3 = "port.vec3", "#f2db73";
    /// `vec4`, `Color`.
    PORT_VEC4 = "port.vec4", "#f59e4d";
    /// `mat`.
    PORT_MAT = "port.mat", "#cc8deb";
    /// Texture, sampler.
    PORT_TEXTURE = "port.texture", "#e080bd";
    /// Unknown, unconnected `any`.
    PORT_UNKNOWN = "port.unknown", "#8b93a3";
    // ---- scene visualization (gizmos of the inspector drawn in the world) -------------------------
    /// A collider's wire.
    VIZ_COLLIDER = "viz.collider", "#33e6ff";
    /// A force field's wire.
    VIZ_FIELD = "viz.field", "#ff9933";
    /// The wire of an object on no layer.
    VIZ_NO_LAYER = "viz.no_layer", "#808090";
    /// The marker of the selected emitter.
    VIZ_MARKER = "viz.marker", "#ffe61a";
    /// The velocity arrow of an emitter.
    VIZ_VELOCITY = "viz.velocity", "#ffffff";
    // ---- editors (curve, gradient) ----------------------------------------------------------------
    /// A key handle at rest.
    HANDLE_FILL = "handle.fill", "#d9dee6";
    /// A handle's outline at rest.
    HANDLE_EDGE = "handle.edge", "#1a1a1f";
    /// A handle's outline when selected or hovered.
    HANDLE_EDGE_ACTIVE = "handle.edge.active", "#ffffff";
    /// A tangent handle.
    HANDLE_TANGENT = "handle.tangent", "#ff9e33";
    /// A tangent handle's outline.
    HANDLE_TANGENT_EDGE = "handle.tangent.edge", "#40240a";
    /// The orange of a clipped (HDR) stop's edge.
    HDR_EDGE = "hdr.edge", "#ff8c1a";
}

/// A color from `#rrggbb` or `#rrggbbaa`.
pub fn parse_hex(hex: &str) -> Option<Color> {
    let h = hex.strip_prefix('#')?;
    if !matches!(h.len(), 6 | 8) || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Srgba::hex(h).ok().map(Color::from)
}

/// The values of every token: [`TABLE`] with a theme's overrides applied.
#[derive(Clone, Debug)]
pub struct Palette {
    map: HashMap<ThemeToken, Color>,
}

impl Default for Palette {
    fn default() -> Self {
        Self::new(&HashMap::new()).expect("the default table is valid")
    }
}

impl Palette {
    /// The table with `overrides` (token name without the namespace, to a hex) applied.
    ///
    /// # Errors
    ///
    /// A name that is not in [`TABLE`] or a value that is not a hex color.
    pub fn new(overrides: &HashMap<String, String>) -> Result<Self, String> {
        for name in overrides.keys() {
            if !TABLE.iter().any(|(n, _)| n == name) {
                return Err(format!("unknown color token `{name}`"));
            }
        }
        let mut map = HashMap::with_capacity(TABLE.len());
        for (name, hex) in TABLE {
            let value = overrides.get(*name).map_or(*hex, String::as_str);
            let color = parse_hex(value)
                .ok_or_else(|| format!("color token `{name}`: `{value}` is not #rrggbb[aa]"))?;
            map.insert(ThemeToken::new(format!("prism.{name}").into()), color);
        }
        Ok(Self { map })
    }

    /// The color of a token (a bright error color if it is not ours, as Feathers does).
    pub fn color(&self, token: impl Borrow<ThemeToken>) -> Color {
        self.map
            .get(token.borrow())
            .copied()
            .unwrap_or(Color::srgb(1.0, 0.0, 1.0))
    }

    /// Every token and its color.
    pub fn iter(&self) -> impl Iterator<Item = (&ThemeToken, Color)> {
        self.map.iter().map(|(t, c)| (t, *c))
    }
}

/// The default palette, for code that has no `PrismTheme` at hand (a gizmo, a pure function). It
/// does not follow a theme's overrides: prefer [`super::PrismTheme::color`].
pub fn default_color(token: impl Borrow<ThemeToken>) -> Color {
    static DEFAULT: OnceLock<Palette> = OnceLock::new();
    DEFAULT.get_or_init(Palette::default).color(token)
}
