//! Textures page (`docs/ux-overhaul-proposal.md` §5.5, session U10, prism-az1.12): the live
//! `Image`s on the kit's [`ItemList`] (chips: All, 2D, Volumes, Targets; the font atlas pages are
//! hidden until asked for) and, for the selected one, a **card** (name, format, size, how a shader
//! views it, CPU copy or GPU only), a **toolbar**, the **viewer** and the **pixel context**.
//!
//! - **The viewer** zooms with the wheel at the cursor (`+`, `-`, `0`/`F` fit, `1` 1:1, `2` to `4`
//!   at 2x to 4x; nearest-neighbor sampling from 2x up so texels are crisp), pans with a drag, and
//!   draws a checkerboard behind transparent texels. The view is a rectangle of the texture
//!   (`TextureView::center` and `span`), so the shader only samples what is in the box.
//! - **Channels** are chips: `R G B A` toggle (`Shift` solos), `RGB` hides alpha, `Lum` shows the
//!   luminance. **Exposure** is a number field in EV with a *Fit* for float textures that have a CPU
//!   copy. **Mip** and **layer** (or slice) are a segmented control or a number field; `[` `]` change
//!   mip, `,` `.` change layer.
//! - **The pixel context** is beside the image: the 5 by 5 neighborhood of the texel under the
//!   cursor magnified (a second viewer of the same texture), the coordinates, the value of each
//!   channel in the format's own terms (integers as integers, the 8-bit value of a Unorm format),
//!   and where the value came from (`CPU`, `GPU`, `reading…`). A click pins the texel.
//! - Formats with no viewer (integer, depth, cube maps) have the manual readout row (x, y, layer,
//!   mip + Read). **A/B compare** is not built (bead prism-az1.119).
//!
//! The commands of the page (`textures.fit`, `textures.actual`, `textures.channel.*`, ...) write
//! what the controls write ([`TexturesPanel`]), so the palette and the toolbar share one path.

use std::collections::HashMap;

use bevy::input_focus::InputFocus;
use bevy::picking::events::{
    PointerClick, PointerDrag, PointerMove, PointerOut, PointerPress, PointerScroll,
};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::ComputedNode;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_inspector_core::{
    Inspector, InspectorCommand, InspectorModel, SampleKind, TexelSource, TexelValue, TextureEntry,
    ViewDimension,
};

use super::{InspectorUi, Panel, clear};
use crate::fonts::Icon;
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::tid;
use crate::widgets::kit::{
    ButtonKind, ChipButton, ChipTone, EnumField, EnumSpec, ItemChip, ItemList, ItemRow,
    KitClipboard, NumberField, NumberSpec, ShowToast, spawn_button, spawn_chip, spawn_chip_button,
    spawn_enum_field, spawn_number_field,
};
use crate::widgets::style::{column, row};
use crate::widgets::texture_view::{TextureView, ViewKind};

const PILLAR: Pillar = Pillar::Tools;

/// The height of the viewer's box (logical px).
pub const VIEW_H: f32 = 280.0;
/// Zoom limits, in px per texel of mip 0.
pub const MIN_SCALE: f32 = 0.02;
/// See [`MIN_SCALE`].
pub const MAX_SCALE: f32 = 128.0;
/// One wheel notch multiplies the zoom by this.
pub const WHEEL_STEP: f32 = 1.15;
/// From this zoom the viewer reads the nearest texel.
pub const NEAREST_FROM: f32 = 2.0;

// ---- the viewer's state ----------------------------------------------------------------------

/// What the viewer of one texture shows: remembered per texture, so coming back finds it as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct TexView {
    /// Zoom in px per texel of mip 0; `None` fits the texture in the box.
    pub scale: Option<f32>,
    /// The texture's uv at the middle of the box.
    pub center: Vec2,
    /// Channels `r g b a` shown.
    pub channels: [bool; 4],
    /// The luminance of the color channels, in gray.
    pub luminance: bool,
    /// Mip level.
    pub mip: u32,
    /// Layer (array) or slice (3D).
    pub layer: u32,
    /// Exposure in EV.
    pub exposure: f32,
    /// A checkerboard behind transparent texels.
    pub checker: bool,
    /// Repeat the texture outside its edges.
    pub tile: bool,
    /// The texel a click pinned.
    pub pinned: Option<UVec2>,
}

impl Default for TexView {
    fn default() -> Self {
        Self {
            scale: None,
            center: Vec2::splat(0.5),
            channels: [true; 4],
            luminance: false,
            mip: 0,
            layer: 0,
            exposure: 0.0,
            checker: true,
            tile: false,
            pinned: None,
        }
    }
}

/// The size of the box and of the texture (mip 0), in logical px and texels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The viewer's box.
    pub box_px: Vec2,
    /// The texture at mip 0.
    pub tex: Vec2,
}

impl Geometry {
    /// The zoom that fits the texture in the box.
    pub fn fit_scale(&self) -> f32 {
        (self.box_px.x / self.tex.x.max(1.0))
            .min(self.box_px.y / self.tex.y.max(1.0))
            .max(MIN_SCALE)
    }

    /// The zoom in use.
    pub fn scale(&self, v: &TexView) -> f32 {
        v.scale
            .unwrap_or_else(|| self.fit_scale())
            .clamp(MIN_SCALE, MAX_SCALE)
    }

    /// How much texture uv the box spans.
    pub fn span(&self, v: &TexView) -> Vec2 {
        let s = self.scale(v);
        self.box_px / (self.tex.max(Vec2::ONE) * s)
    }

    /// The texture's uv under `rel`, a position in the box (0 to 1 each way).
    pub fn uv_at(&self, v: &TexView, rel: Vec2) -> Vec2 {
        v.center + (rel - Vec2::splat(0.5)) * self.span(v)
    }

    /// Zooms by `factor` keeping the texel under `rel` where it is.
    pub fn zoom_at(&self, v: &mut TexView, rel: Vec2, factor: f32) {
        let under = self.uv_at(v, rel);
        let scale = (self.scale(v) * factor).clamp(MIN_SCALE, MAX_SCALE);
        v.scale = Some(scale);
        let span = self.span(v);
        v.center = under - (rel - Vec2::splat(0.5)) * span;
    }

    /// Zooms to `scale` around the middle of the box.
    pub fn zoom_to(&self, v: &mut TexView, scale: f32) {
        v.scale = Some(scale.clamp(MIN_SCALE, MAX_SCALE));
    }

    /// Moves the image by `delta` logical px (a drag).
    pub fn pan_by(&self, v: &mut TexView, delta: Vec2) {
        let span = self.span(v);
        v.center -= delta / self.box_px.max(Vec2::ONE) * span;
    }
}

impl TexView {
    /// Fits the texture in the box and centers it.
    pub fn fit(&mut self) {
        self.scale = None;
        self.center = Vec2::splat(0.5);
    }

    /// Toggles channel `i`; with `solo`, shows only that one (or all again when it was the only one).
    pub fn toggle_channel(&mut self, i: usize, solo: bool) {
        let i = i.min(3);
        self.luminance = false;
        if solo {
            let only = self
                .channels
                .iter()
                .enumerate()
                .all(|(k, &on)| on == (k == i));
            self.channels = if only { [true; 4] } else { [false; 4] };
            self.channels[i] = true;
        } else {
            self.channels[i] = !self.channels[i];
        }
    }

    /// Colors only, alpha ignored.
    pub fn rgb_only(&mut self) {
        self.channels = [true, true, true, false];
        self.luminance = false;
    }

    /// Alpha alone, in gray.
    pub fn alpha_only(&self) -> bool {
        !self.channels[0] && !self.channels[1] && !self.channels[2] && self.channels[3]
    }
}

// ---- the page's state ------------------------------------------------------------------------

/// The controls of the selected texture that the page keeps in step with its state.
#[derive(Clone, Debug)]
struct Controls {
    texture: AssetId<Image>,
    viewer: Entity,
    chips: Vec<(Entity, Chip)>,
    zoom_label: Entity,
    exposure: Entity,
    mip: Option<Entity>,
    layer: Option<Entity>,
    context: Option<ContextCard>,
}

/// The pixel context card.
#[derive(Clone, Copy, Debug)]
struct ContextCard {
    mini: Entity,
    coord: Entity,
    values: Entity,
    source: Entity,
}

/// What the page keeps between frames.
#[derive(Resource, Default, Debug)]
pub struct TexturesPanel {
    /// The view of each texture.
    pub views: HashMap<AssetId<Image>, TexView>,
    /// Font atlas pages are listed (they are noise by default).
    pub show_atlas: bool,
    /// The rows of the list, in the list's order: indices into the model's textures.
    pub order: Vec<usize>,
    /// The texel under the cursor, while it is over the image.
    pub hover: Option<UVec2>,
    /// The cursor is over the viewer (the page's keys are for it).
    pub over: bool,
    dragging: bool,
    last_read: Option<(AssetId<Image>, UVec2, u32, u32)>,
    controls: Option<Controls>,
    card_key: Option<(AssetId<Image>, bool, bool)>,
    list_key: Option<(Vec<ItemRow>, Option<usize>)>,
    epoch: u32,
}

impl TexturesPanel {
    /// The view of `id` (made on first use).
    pub fn view_mut(&mut self, id: AssetId<Image>) -> &mut TexView {
        self.views.entry(id).or_default()
    }

    /// The view of `id`, as it is now.
    pub fn view(&self, id: AssetId<Image>) -> TexView {
        self.views.get(&id).cloned().unwrap_or_default()
    }
}

/// The viewer node of a texture.
#[derive(Component, Clone, Copy, Debug)]
pub struct TexViewer {
    /// The texture it shows.
    pub image: AssetId<Image>,
    /// The size of the texture at mip 0.
    pub tex: Vec2,
}

/// The magnified neighborhood of the texel under the cursor.
#[derive(Component, Clone, Copy, Debug)]
pub struct ContextViewer {
    /// The texture.
    pub image: AssetId<Image>,
}

/// A toggle of the toolbar.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    /// Channel `0..4` (`r g b a`).
    Channel(usize),
    /// Colors only (alpha ignored).
    Rgb,
    /// Luminance.
    Luma,
    /// The checkerboard.
    Checker,
    /// Repeat outside the edges.
    Tile,
    /// Font atlas pages in the list.
    Atlases,
}

/// A button of the toolbar.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Fit in the box.
    Fit,
    /// One texel per px.
    Actual,
    /// Zoom in.
    ZoomIn,
    /// Zoom out.
    ZoomOut,
    /// Fit the exposure to the brightest texel.
    FitExposure,
    /// Copy the pinned or hovered texel's values.
    CopyPixel,
}

/// The mip segmented control.
#[derive(Component, Clone, Copy, Debug)]
pub struct MipPick;

/// The text of the value under the cursor.
#[derive(Component)]
pub struct TexelText;

/// A viewer control (`0..4` channels, `4` mip, `5` exposure, `6` layer or slice).
#[derive(Component, Clone, Copy)]
pub struct ViewControl(pub usize);

/// A field of the manual readout row (`0` x, `1` y, `2` layer or slice, `3` mip).
#[derive(Component, Clone, Copy)]
pub struct ProbeField(pub usize);

/// The Read button of the manual readout row.
#[derive(Component)]
pub struct ProbeButton;

/// What the manual readout row has typed.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProbePos {
    /// Texel x, y, layer (or slice) and mip.
    pub v: [u32; 4],
}

// ---- what can be shown -----------------------------------------------------------------------

/// How the viewer draws `t`, if it can: 2D float textures (filterable ones with a sampler, the
/// others, like `R32Float`, with `textureLoad`), 2D arrays and 3D textures (one layer or slice at
/// a time). `None` for integer and depth formats, cube maps, 1D and compressed/planar formats:
/// the manual readout still works for those.
pub fn viewer_kind(t: &TextureEntry) -> Option<ViewKind> {
    let float = matches!(
        t.sample,
        SampleKind::FilterableFloat | SampleKind::UnfilterableFloat
    );
    match (t.view, float) {
        (ViewDimension::D2, true) if t.sample == SampleKind::FilterableFloat => {
            Some(ViewKind::Filtered2d)
        }
        (ViewDimension::D2, true) => Some(ViewKind::Load2d),
        (ViewDimension::D2Array, true) => Some(ViewKind::Array),
        (ViewDimension::D3, true) => Some(ViewKind::Volume),
        _ => None,
    }
}

/// The viewer can show `t`.
pub fn viewable(t: &TextureEntry) -> bool {
    viewer_kind(t).is_some()
}

/// Why `t` has no viewer (for the panel).
fn no_viewer_reason(t: &TextureEntry) -> &'static str {
    match (t.view, t.sample) {
        (ViewDimension::Cube | ViewDimension::CubeArray, _) => "cube map",
        (ViewDimension::D1, _) => "1D texture",
        (_, SampleKind::Uint | SampleKind::Sint) => "integer format",
        (_, SampleKind::Depth) => "depth format",
        _ => "compressed or planar format",
    }
}

/// The texture shown when nothing was selected: the first plain 2D one that has a viewer and is
/// not a font atlas (the atlas is almost all transparent: in the viewer it becomes a checkerboard
/// with glyphs in a corner), then an array or 3D one, then a font atlas, then any, then the
/// first.
pub fn default_texture(textures: &[TextureEntry]) -> Option<AssetId<Image>> {
    let rank = |t: &TextureEntry| match (viewable(t), t.font_atlas, t.view) {
        (true, false, ViewDimension::D2) => 0,
        (true, false, _) => 1,
        (true, true, _) => 2,
        _ => 3,
    };
    textures.iter().min_by_key(|t| rank(t)).map(|t| t.id)
}

/// Mip `m` of a texture of `size`.
fn mip_size(size: Vec2, m: u32) -> Vec2 {
    Vec2::new(
        ((size.x as u32) >> m.min(31)).max(1) as f32,
        ((size.y as u32) >> m.min(31)).max(1) as f32,
    )
}

// ---- the list --------------------------------------------------------------------------------

const TAG_2D: u32 = 1 << 1;
const TAG_VOLUME: u32 = 1 << 2;
const TAG_TARGET: u32 = 1 << 3;

/// The chips of the texture list.
pub(crate) fn list_chips() -> Vec<ItemChip> {
    vec![
        ItemChip {
            id: "all",
            label: "All",
            tag: None,
        },
        ItemChip {
            id: "2d",
            label: "2D",
            tag: Some(TAG_2D),
        },
        ItemChip {
            id: "volumes",
            label: "Volumes",
            tag: Some(TAG_VOLUME),
        },
        ItemChip {
            id: "targets",
            label: "Targets",
            tag: Some(TAG_TARGET),
        },
    ]
}

fn dimension_label(t: &TextureEntry) -> String {
    match t.view {
        ViewDimension::D1 => "1D".into(),
        ViewDimension::D2 => "2D".into(),
        ViewDimension::D2Array => format!("array ×{}", t.size.z),
        ViewDimension::D3 => format!("3D ×{}", t.size.z),
        ViewDimension::Cube => "cube".into(),
        ViewDimension::CubeArray => "cube array".into(),
    }
}

fn size_label(t: &TextureEntry) -> String {
    if t.size.z > 1 && t.view == ViewDimension::D3 {
        format!("{}×{}×{}", t.size.x, t.size.y, t.size.z)
    } else {
        format!("{}×{}", t.size.x, t.size.y)
    }
}

fn list_rows(
    model: &InspectorModel,
    show_atlas: bool,
    selected: Option<AssetId<Image>>,
) -> (Vec<ItemRow>, Vec<usize>) {
    let order: Vec<usize> = (0..model.textures.len())
        .filter(|&i| {
            let t = &model.textures[i];
            show_atlas || !t.font_atlas || Some(t.id) == selected
        })
        .collect();
    let rows = order
        .iter()
        .map(|&i| {
            let t = &model.textures[i];
            ItemRow {
                label: if t.font_atlas {
                    format!("{} (font)", t.name)
                } else {
                    t.name.clone()
                },
                path: format!("{} · {}", size_label(t), t.format),
                badge: dimension_label(t),
                dirty: false,
                icon: if t.view == ViewDimension::D2 {
                    Icon::Textures
                } else {
                    Icon::Layers
                },
                tags: if t.view == ViewDimension::D2 {
                    TAG_2D
                } else {
                    TAG_VOLUME
                } | if t.gpu_written { TAG_TARGET } else { 0 },
            }
        })
        .collect();
    (rows, order)
}

/// A row of the texture list was activated.
pub(crate) fn select_row(world: &mut World, row: u64) {
    let id = {
        let order = &world.resource::<TexturesPanel>().order;
        let model = world.resource::<InspectorModel>();
        order
            .get(row as usize)
            .and_then(|&i| model.textures.get(i))
            .map(|t| t.id)
    };
    if let Some(id) = id {
        world.write_message(super::InspectorUiCommand::SelectTexture(id));
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    mut panel: ResMut<TexturesPanel>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    mut images: ResMut<Assets<Image>>,
    mut lists: Query<&mut ItemList>,
    children: Query<&Children>,
    mut probe: ResMut<ProbePos>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Textures), ui.details(Panel::Textures)) else {
        return;
    };
    let mut epoch = panel.epoch;
    if ui.rebuilt(Panel::Textures, &mut epoch) {
        panel.epoch = epoch;
        panel.card_key = None;
        panel.list_key = None;
        panel.controls = None;
    }
    if ui
        .texture
        .is_none_or(|id| !model.textures.iter().any(|t| t.id == id))
    {
        let first = default_texture(&model.textures);
        if ui.texture != first {
            ui.texture = first;
        }
    }
    let (rows, order) = list_rows(&model, panel.show_atlas, ui.texture);
    let selected = ui
        .texture
        .and_then(|id| order.iter().position(|&i| model.textures[i].id == id));
    if panel.list_key.as_ref() != Some(&(rows.clone(), selected)) {
        if let Ok(mut l) = lists.get_mut(list) {
            l.pillar = PILLAR;
            l.set(&rows, selected);
        }
        panel.order = order;
        panel.list_key = Some((rows, selected));
    }
    let Some(t) = ui
        .texture
        .and_then(|id| model.textures.iter().find(|t| t.id == id))
    else {
        return;
    };
    let atlases = model.textures.iter().filter(|t| t.font_atlas).count();
    let key = (t.id, panel.show_atlas, atlases > 0);
    if panel.card_key != Some(key) {
        clear(&mut commands, &children, detail);
        let handle = images.get_strong_handle(t.id);
        let controls = build_detail(&mut commands, &theme, detail, t, handle, &panel, atlases);
        panel.controls = controls;
        *probe = ProbePos::default();
        panel.hover = None;
        panel.over = false;
        panel.last_read = None;
        panel.card_key = Some(key);
    }
}

// ---- the detail ------------------------------------------------------------------------------

fn small(
    theme: &PrismTheme,
    s: impl Into<String>,
    color: bevy::feathers::theme::ThemeToken,
) -> impl Bundle {
    (
        Text::new(s),
        theme.text(TextRole::Small),
        TextColor(theme.color(color)),
    )
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn build_detail(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    t: &TextureEntry,
    handle: Option<Handle<Image>>,
    panel: &TexturesPanel,
    atlases: usize,
) -> Option<Controls> {
    let card = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                ..column(6.0)
            },
            tid("textures.card"),
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Text::new(t.name.clone()),
        theme.text(TextRole::Title),
        TextColor(theme.color(token::TEXT_PRIMARY)),
        ChildOf(card),
    ));
    let chips = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..row(6.0)
            },
            ChildOf(card),
        ))
        .id();
    spawn_chip(commands, theme, chips, &t.format, ChipTone::Info, None);
    spawn_chip(
        commands,
        theme,
        chips,
        &size_label(t),
        ChipTone::Neutral,
        None,
    );
    spawn_chip(
        commands,
        theme,
        chips,
        &dimension_label(t),
        ChipTone::Neutral,
        None,
    );
    if t.mips > 1 {
        spawn_chip(
            commands,
            theme,
            chips,
            &format!("{} mips", t.mips),
            ChipTone::Neutral,
            None,
        );
    }
    spawn_chip(
        commands,
        theme,
        chips,
        if t.cpu_data {
            "CPU copy"
        } else {
            "read from the GPU"
        },
        ChipTone::Neutral,
        None,
    );
    if t.gpu_written {
        spawn_chip(
            commands,
            theme,
            chips,
            "written on the GPU",
            ChipTone::Warn,
            None,
        );
    }
    if !t.consumers.is_empty() {
        commands.spawn((
            small(
                theme,
                format!("used by {}", t.consumers.join(", ")),
                token::TEXT_SECONDARY,
            ),
            ChildOf(card),
        ));
    }
    if t.font_atlas {
        commands.spawn((
            small(
                theme,
                "A text glyph atlas: white glyphs in alpha, the rest transparent (turn A off to see opaque RGB).",
                token::TEXT_SECONDARY,
            ),
            TextLayout {
                linebreak: LineBreak::WordBoundary,
                ..default()
            },
            ChildOf(card),
        ));
    }
    if atlases > 0 {
        let c = spawn_chip_button(
            commands,
            theme,
            chips,
            "textures.atlases",
            &format!("Font atlases {atlases}"),
            None,
            panel.show_atlas,
        );
        commands.entity(c).insert(Chip::Atlases);
    }

    let mut controls = None;
    match (viewer_kind(t), handle) {
        (Some(kind), Some(handle)) => {
            controls = Some(build_viewer(commands, theme, card, t, kind, handle, panel));
        }
        _ => {
            let nope = commands
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        padding: UiRect::all(Val::Px(10.0)),
                        border: UiRect::all(Val::Px(1.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        ..column(6.0)
                    },
                    BackgroundColor(theme.color(token::SURFACE_FLOAT)),
                    BorderColor::all(theme.color(token::BORDER_DEFAULT)),
                    tid("textures.no_viewer"),
                    ChildOf(card),
                ))
                .id();
            spawn_chip(
                commands,
                theme,
                nope,
                &format!("no viewer: {}", no_viewer_reason(t)),
                ChipTone::Neutral,
                Some(Icon::EyeOff),
            );
            commands.spawn((
                small(
                    theme,
                    "The image cannot be drawn, but the value of any texel can be read below.",
                    token::TEXT_SECONDARY,
                ),
                TextLayout {
                    linebreak: LineBreak::WordBoundary,
                    ..default()
                },
                ChildOf(nope),
            ));
        }
    }
    build_probe_row(commands, theme, card, t);
    commands.spawn((
        Text::new("(hover over the image or press Read)"),
        theme.text(TextRole::MonoSmall),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        TextLayout {
            linebreak: LineBreak::NoWrap,
            ..default()
        },
        TexelText,
        tid("textures.texel"),
        ChildOf(card),
    ));
    controls
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn build_viewer(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    t: &TextureEntry,
    kind: ViewKind,
    handle: Handle<Image>,
    panel: &TexturesPanel,
) -> Controls {
    let state = panel.view(t.id);
    // ---- the toolbar: zoom, channels, exposure, mip and layer -------------------------------
    let bar = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                width: Val::Percent(100.0),
                row_gap: Val::Px(4.0),
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    let mut chips: Vec<(Entity, Chip)> = Vec::new();
    for (i, label) in ["R", "G", "B", "A"].into_iter().enumerate() {
        let c = spawn_chip_button(
            commands,
            theme,
            bar,
            format!("textures.channel.{}", label.to_ascii_lowercase()),
            label,
            None,
            state.channels[i],
        );
        commands
            .entity(c)
            .insert((Chip::Channel(i), ViewControl(i)));
        chips.push((c, Chip::Channel(i)));
    }
    for (chip, id, label, on) in [
        (Chip::Rgb, "textures.channel.rgb", "RGB", false),
        (Chip::Luma, "textures.channel.lum", "Lum", state.luminance),
        (Chip::Checker, "textures.checker", "Checker", state.checker),
        (Chip::Tile, "textures.tile", "Tile", state.tile),
    ] {
        let c = spawn_chip_button(commands, theme, bar, id, label, None, on);
        commands.entity(c).insert(chip);
        chips.push((c, chip));
    }
    let zoom = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(4.0),
                ..row(4.0)
            },
            ChildOf(parent),
        ))
        .id();
    for (tool, id, icon, label) in [
        (Tool::ZoomOut, "textures.zoom_out", Icon::ZoomOut, ""),
        (Tool::ZoomIn, "textures.zoom_in", Icon::ZoomIn, ""),
        (Tool::Fit, "textures.fit", Icon::Frame, "Fit"),
        (Tool::Actual, "textures.actual", Icon::Focus, "1:1"),
    ] {
        let b = spawn_button(
            commands,
            theme,
            zoom,
            id,
            label,
            Some(icon),
            None,
            ButtonKind::Ghost,
            PILLAR,
        );
        commands.entity(b).insert(tool);
    }
    let zoom_label = commands
        .spawn((
            Text::new("100%"),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                min_width: Val::Px(44.0),
                ..default()
            },
            tid("textures.zoom"),
            ChildOf(zoom),
        ))
        .id();
    commands.spawn((
        small(theme, "exposure", token::TEXT_SECONDARY),
        ChildOf(zoom),
    ));
    let exposure = spawn_number_field(
        commands,
        theme,
        zoom,
        "textures.exposure",
        NumberSpec {
            min: Some(-12.0),
            max: Some(12.0),
            step: Some(0.25),
            precision: 2,
            unit: Some("EV"),
            default: Some(0.0),
            pillar: PILLAR,
            ..default()
        },
        state.exposure,
    );
    commands.entity(exposure).insert(ViewControl(5));
    commands.queue(move |w: &mut World| {
        if let Some(mut n) = w.get_mut::<Node>(exposure) {
            n.width = Val::Px(96.0);
            n.flex_grow = 0.0;
            n.flex_basis = Val::Auto;
        }
    });
    let fit_ev = spawn_button(
        commands,
        theme,
        zoom,
        "textures.fit_exposure",
        "Fit EV",
        None,
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    commands.entity(fit_ev).insert(Tool::FitExposure);
    let mut mip = None;
    if t.mips > 1 {
        commands.spawn((small(theme, "mip", token::TEXT_SECONDARY), ChildOf(zoom)));
        let e = if t.mips <= 4 {
            let e = spawn_enum_field(
                commands,
                theme,
                zoom,
                "textures.mip",
                EnumSpec::new((0..t.mips).map(|m| m.to_string())),
                state.mip.min(t.mips - 1) as usize,
            );
            commands.entity(e).insert(MipPick);
            e
        } else {
            let e = spawn_number_field(
                commands,
                theme,
                zoom,
                "textures.mip",
                NumberSpec {
                    min: Some(0.0),
                    max: Some((t.mips - 1) as f32),
                    step: Some(1.0),
                    precision: 0,
                    integer: true,
                    default: Some(0.0),
                    pillar: PILLAR,
                    ..default()
                },
                state.mip as f32,
            );
            commands.queue(move |w: &mut World| {
                if let Some(mut n) = w.get_mut::<Node>(e) {
                    n.width = Val::Px(72.0);
                    n.flex_grow = 0.0;
                    n.flex_basis = Val::Auto;
                }
            });
            e
        };
        commands.entity(e).insert(ViewControl(4));
        mip = Some(e);
    }
    let mut layer = None;
    if matches!(kind, ViewKind::Array | ViewKind::Volume) {
        commands.spawn((
            small(
                theme,
                if kind == ViewKind::Array {
                    "layer"
                } else {
                    "slice"
                },
                token::TEXT_SECONDARY,
            ),
            ChildOf(zoom),
        ));
        let e = spawn_number_field(
            commands,
            theme,
            zoom,
            "textures.layer",
            NumberSpec {
                min: Some(0.0),
                max: Some(t.size.z.saturating_sub(1) as f32),
                step: Some(1.0),
                precision: 0,
                integer: true,
                default: Some(0.0),
                pillar: PILLAR,
                ..default()
            },
            state.layer as f32,
        );
        commands.entity(e).insert(ViewControl(6));
        commands.queue(move |w: &mut World| {
            if let Some(mut n) = w.get_mut::<Node>(e) {
                n.width = Val::Px(72.0);
                n.flex_grow = 0.0;
                n.flex_basis = Val::Auto;
            }
        });
        layer = Some(e);
    }

    // ---- the viewer and the pixel context, side by side --------------------------------------
    let body = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::FlexStart,
                ..row(8.0)
            },
            ChildOf(parent),
        ))
        .id();
    let tex = Vec2::new(t.size.x as f32, t.size.y as f32);
    let mut view = TextureView::new(handle.clone()).with_kind(kind, t.channels);
    view.layer = state.layer;
    view.mip = state.mip;
    view.exposure = state.exposure;
    view.channels = state.channels;
    view.checker = state.checker;
    let viewer = commands
        .spawn((
            view,
            TexViewer { image: t.id, tex },
            Node {
                flex_grow: 1.0,
                flex_basis: Val::Px(240.0),
                min_width: Val::Px(200.0),
                height: Val::Px(VIEW_H),
                overflow: Overflow::clip(),
                border_radius: BorderRadius::all(Val::Px(4.0)),
                ..default()
            },
            // An outline does not take part in the layout: the box is the picture's, to the px.
            Outline::new(Val::Px(1.0), Val::ZERO, theme.color(token::BORDER_DEFAULT)),
            Pickable::default(),
            bevy::picking::hover::Hovered::default(),
            tid("textures.viewer"),
            Name::new("texture viewer"),
            ChildOf(body),
        ))
        .id();
    let context = build_context(commands, theme, body, t, kind, handle, &state);
    Controls {
        texture: t.id,
        viewer,
        chips,
        zoom_label,
        exposure,
        mip,
        layer,
        context: Some(context),
    }
}

const CONTEXT_PX: f32 = 120.0;

fn build_context(
    commands: &mut Commands,
    theme: &PrismTheme,
    parent: Entity,
    t: &TextureEntry,
    kind: ViewKind,
    handle: Handle<Image>,
    state: &TexView,
) -> ContextCard {
    let card = commands
        .spawn((
            Node {
                width: Val::Px(CONTEXT_PX + 20.0),
                flex_shrink: 0.0,
                padding: UiRect::all(Val::Px(10.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..column(6.0)
            },
            BackgroundColor(theme.color(token::SURFACE_FLOAT)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            tid("textures.context"),
            ChildOf(parent),
        ))
        .id();
    let head = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                justify_content: JustifyContent::SpaceBetween,
                ..row(6.0)
            },
            ChildOf(card),
        ))
        .id();
    commands.spawn((small(theme, "Pixel", token::TEXT_SECONDARY), ChildOf(head)));
    let source = commands
        .spawn((
            Text::new("idle"),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            tid("textures.context.source"),
            ChildOf(head),
        ))
        .id();
    let mut mini = TextureView::new(handle).with_kind(kind, t.channels);
    mini.layer = state.layer;
    mini.mip = state.mip;
    mini.exposure = state.exposure;
    mini.channels = state.channels;
    mini.checker = state.checker;
    mini.nearest = true;
    // Five texels across the box, the first texel's center in the middle.
    let mini_e = commands
        .spawn((
            mini,
            ContextViewer { image: t.id },
            Node {
                width: Val::Px(CONTEXT_PX),
                height: Val::Px(CONTEXT_PX),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(3.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            Pickable::IGNORE,
            tid("textures.context.image"),
            ChildOf(card),
        ))
        .id();
    // The frame around the middle texel.
    let cell = CONTEXT_PX / 5.0;
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(2.0 * cell - 1.0),
            top: Val::Px(2.0 * cell - 1.0),
            width: Val::Px(cell),
            height: Val::Px(cell),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BorderColor::all(theme.color(token::ACCENT_TOOLS)),
        Pickable::IGNORE,
        ChildOf(mini_e),
    ));
    let coord = commands
        .spawn((
            Text::new("x -  y -"),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            tid("textures.context.coord"),
            ChildOf(card),
        ))
        .id();
    let values = commands
        .spawn((
            Text::new("hover over the image"),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            tid("textures.context.values"),
            ChildOf(card),
        ))
        .id();
    let copy = spawn_button(
        commands,
        theme,
        card,
        "textures.copy_pixel",
        "Copy",
        Some(Icon::Copy),
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    commands.entity(copy).insert(Tool::CopyPixel);
    ContextCard {
        mini: mini_e,
        coord,
        values,
        source,
    }
}

/// The manual readout: x, y, layer (or slice), mip and a Read button.
fn build_probe_row(commands: &mut Commands, theme: &PrismTheme, parent: Entity, t: &TextureEntry) {
    let r = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(4.0),
                width: Val::Percent(100.0),
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    commands.spawn((small(theme, "texel", token::TEXT_SECONDARY), ChildOf(r)));
    let mut labels = vec![("x", 0, t.size.x), ("y", 1, t.size.y)];
    if t.size.z > 1 {
        labels.push((
            if t.view == ViewDimension::D3 {
                "slice"
            } else {
                "layer"
            },
            2,
            t.size.z,
        ));
    }
    labels.push(("mip", 3, t.mips));
    for (label, i, n) in labels {
        commands.spawn((small(theme, label, token::TEXT_SECONDARY), ChildOf(r)));
        let f = spawn_number_field(
            commands,
            theme,
            r,
            format!("textures.probe.{label}"),
            NumberSpec {
                min: Some(0.0),
                max: Some(n.saturating_sub(1) as f32),
                step: Some(1.0),
                precision: 0,
                integer: true,
                default: Some(0.0),
                pillar: PILLAR,
                ..default()
            },
            0.0,
        );
        commands.entity(f).insert(ProbeField(i));
        commands.queue(move |w: &mut World| {
            if let Some(mut n) = w.get_mut::<Node>(f) {
                n.width = Val::Px(72.0);
                n.flex_grow = 0.0;
                n.flex_basis = Val::Auto;
            }
        });
    }
    let read = spawn_button(
        commands,
        theme,
        r,
        "textures.probe.read",
        "Read",
        None,
        None,
        ButtonKind::Secondary,
        PILLAR,
    );
    commands.entity(read).insert(ProbeButton);
}

// ---- observers -------------------------------------------------------------------------------

fn on_probe_field(ev: On<ValueChange<f32>>, fields: Query<&ProbeField>, mut pos: ResMut<ProbePos>) {
    if let Ok(f) = fields.get(ev.source) {
        pos.v[f.0.min(3)] = ev.value.max(0.0) as u32;
    }
}

fn on_probe_read(
    ev: On<Activate>,
    buttons: Query<(), With<ProbeButton>>,
    ui: Res<InspectorUi>,
    pos: Res<ProbePos>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if !buttons.contains(ev.entity) {
        return;
    }
    if let Some(image) = ui.texture {
        out.write(InspectorCommand::ReadTexel {
            image,
            pos: UVec2::new(pos.v[0], pos.v[1]),
            mip: pos.v[3],
            layer: pos.v[2],
        });
    }
}

/// A chip of the toolbar was clicked (the chip flipped itself; the page's state is what counts and
/// the sync puts the chip back in step).
fn on_chip(
    ev: On<ValueChange<bool>>,
    chips: Query<&Chip>,
    ui: Res<InspectorUi>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut panel: ResMut<TexturesPanel>,
) {
    let Ok(chip) = chips.get(ev.source) else {
        return;
    };
    let shift = keys.is_some_and(|k| k.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    apply_chip(&mut panel, ui.texture, *chip, shift);
}

fn apply_chip(panel: &mut TexturesPanel, texture: Option<AssetId<Image>>, chip: Chip, shift: bool) {
    if chip == Chip::Atlases {
        panel.show_atlas = !panel.show_atlas;
        return;
    }
    let Some(id) = texture else { return };
    let v = panel.view_mut(id);
    match chip {
        Chip::Channel(i) => v.toggle_channel(i, shift),
        Chip::Rgb => v.rgb_only(),
        Chip::Luma => v.luminance = !v.luminance,
        Chip::Checker => v.checker = !v.checker,
        Chip::Tile => v.tile = !v.tile,
        Chip::Atlases => {}
    }
}

fn on_number(
    ev: On<ValueChange<f32>>,
    controls: Query<&ViewControl>,
    ui: Res<InspectorUi>,
    mut panel: ResMut<TexturesPanel>,
) {
    let (Ok(c), Some(id)) = (controls.get(ev.source), ui.texture) else {
        return;
    };
    let v = panel.view_mut(id);
    match c.0 {
        4 => v.mip = ev.value.max(0.0) as u32,
        5 => v.exposure = ev.value,
        6 => v.layer = ev.value.max(0.0) as u32,
        _ => {}
    }
}

fn on_mip_pick(
    ev: On<ValueChange<usize>>,
    picks: Query<(), With<MipPick>>,
    ui: Res<InspectorUi>,
    mut panel: ResMut<TexturesPanel>,
) {
    if let (true, Some(id)) = (picks.contains(ev.source), ui.texture) {
        panel.view_mut(id).mip = ev.value as u32;
    }
}

fn on_tool(ev: On<Activate>, tools: Query<&Tool>, mut commands: Commands) {
    let Ok(tool) = tools.get(ev.entity) else {
        return;
    };
    let tool = *tool;
    commands.queue(move |w: &mut World| run_tool(w, tool));
}

/// What a toolbar button and the palette command of the same name do.
pub(crate) fn run_tool(world: &mut World, tool: Tool) {
    let Some(id) = world.resource::<InspectorUi>().texture else {
        return;
    };
    let geo = geometry_of(world, id);
    match tool {
        Tool::Fit => world.resource_mut::<TexturesPanel>().view_mut(id).fit(),
        Tool::Actual => {
            if let Some(g) = geo {
                g.zoom_to(world.resource_mut::<TexturesPanel>().view_mut(id), 1.0);
            }
        }
        Tool::ZoomIn | Tool::ZoomOut => {
            if let Some(g) = geo {
                let f = if tool == Tool::ZoomIn { 1.0 } else { -1.0 };
                let step = WHEEL_STEP.powf(3.0 * f);
                g.zoom_at(
                    world.resource_mut::<TexturesPanel>().view_mut(id),
                    Vec2::splat(0.5),
                    step,
                );
            }
        }
        Tool::FitExposure => {
            let ev = {
                let images = world.resource::<Assets<Image>>();
                images.get(id).and_then(fit_exposure)
            };
            if let Some(ev) = ev {
                world.resource_mut::<TexturesPanel>().view_mut(id).exposure = ev;
            }
        }
        Tool::CopyPixel => copy_pixel(world),
    }
}

/// The viewer's geometry for texture `id` (from the viewer node's last layout).
fn geometry_of(world: &mut World, id: AssetId<Image>) -> Option<Geometry> {
    let mut q = world.query::<(&TexViewer, &ComputedNode)>();
    q.iter(world)
        .find(|(v, _)| v.image == id)
        .map(|(v, n)| geometry(n, v))
}

fn geometry(node: &ComputedNode, v: &TexViewer) -> Geometry {
    let inner = node.size() * node.inverse_scale_factor()
        - Vec2::new(
            node.border().min_inset.x + node.border().max_inset.x,
            node.border().min_inset.y + node.border().max_inset.y,
        ) * node.inverse_scale_factor();
    Geometry {
        box_px: inner.max(Vec2::ONE),
        tex: v.tex,
    }
}

/// The exposure (EV) that brings the brightest texel of a float image to 1, from a grid of its
/// CPU copy; `None` when the image has no readable copy or is all black.
pub fn fit_exposure(img: &Image) -> Option<f32> {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || img.data.is_none() {
        return None;
    }
    let (nx, ny) = (w.min(64), h.min(64));
    let mut max = 0.0f32;
    for j in 0..ny {
        for i in 0..nx {
            let c = img.get_color_at(i * w / nx, j * h / ny).ok()?.to_linear();
            max = max.max(c.red).max(c.green).max(c.blue);
        }
    }
    (max > 1e-6 && max.is_finite()).then(|| (-max.log2()).clamp(-12.0, 12.0))
}

/// The texel under the cursor (or the pinned one) of the selected texture, as text.
fn copy_pixel(world: &mut World) {
    let text = {
        let Some(id) = world.resource::<InspectorUi>().texture else {
            return;
        };
        let model = world.resource::<InspectorModel>();
        let Some(t) = model.textures.iter().find(|t| t.id == id) else {
            return;
        };
        let state = world.resource::<prism_inspector_core::InspectorState>();
        state
            .texel()
            .filter(|v| v.image == id)
            .map(|v| format!("{} ({})", v.describe(), t.format))
    };
    let Some(text) = text else { return };
    let mut system = world.remove_resource::<bevy::clipboard::Clipboard>();
    world
        .resource_mut::<KitClipboard>()
        .copy(&text, system.as_mut());
    if let Some(s) = system {
        world.insert_resource(s);
    }
    world.trigger(ShowToast::success("Copied the texel", text));
}

/// The pointer moved over the viewer: the texel under it.
fn on_move(
    ev: On<PointerMove>,
    viewers: Query<(&TexViewer, &ComputedNode)>,
    ui: Res<InspectorUi>,
    mut panel: ResMut<TexturesPanel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok((viewer, node)) = viewers.get(ev.entity) else {
        return;
    };
    let Some(pos) = ev.hit.position else { return };
    let geo = geometry(node, viewer);
    let rel = pos.xy() + Vec2::splat(0.5);
    let v = panel.view(viewer.image);
    let uv = geo.uv_at(&v, rel);
    panel.over = true;
    let size = mip_size(geo.tex, v.mip);
    let inside = uv.x >= 0.0 && uv.y >= 0.0 && uv.x < 1.0 && uv.y < 1.0;
    let texel = inside.then(|| UVec2::new((uv.x * size.x) as u32, (uv.y * size.y) as u32));
    panel.hover = texel;
    let _ = ui;
    if let Some(t) = texel {
        request(&mut panel, &mut out, viewer.image, t);
    }
}

fn request(
    panel: &mut TexturesPanel,
    out: &mut MessageWriter<InspectorCommand>,
    image: AssetId<Image>,
    pos: UVec2,
) {
    let v = panel.view(image);
    let key = (image, pos, v.mip, v.layer);
    if panel.last_read != Some(key) {
        panel.last_read = Some(key);
        out.write(InspectorCommand::ReadTexel {
            image,
            pos,
            mip: v.mip,
            layer: v.layer,
        });
    }
}

fn on_out(
    ev: On<PointerOut>,
    viewers: Query<(), With<TexViewer>>,
    mut panel: ResMut<TexturesPanel>,
) {
    if viewers.contains(ev.entity) {
        panel.over = false;
        panel.hover = None;
    }
}

fn on_press(
    ev: On<PointerPress>,
    viewers: Query<(), With<TexViewer>>,
    mut panel: ResMut<TexturesPanel>,
) {
    if viewers.contains(ev.entity) {
        panel.dragging = false;
    }
}

/// A drag pans the image (`delta` is in the pointer's px; the UI scale turns it into UI px).
fn on_drag(
    ev: On<PointerDrag>,
    viewers: Query<(&TexViewer, &ComputedNode)>,
    scale: Res<UiScale>,
    mut panel: ResMut<TexturesPanel>,
) {
    let Ok((viewer, node)) = viewers.get(ev.entity) else {
        return;
    };
    if ev.button != PointerButton::Primary {
        return;
    }
    if ev.distance.length() > 3.0 {
        panel.dragging = true;
    }
    let geo = geometry(node, viewer);
    let delta = ev.delta / scale.0.max(0.01);
    geo.pan_by(panel.view_mut(viewer.image), delta);
}

/// The wheel zooms at the cursor.
fn on_scroll(
    mut ev: On<PointerScroll>,
    viewers: Query<(&TexViewer, &ComputedNode)>,
    mut panel: ResMut<TexturesPanel>,
) {
    let Ok((viewer, node)) = viewers.get(ev.entity) else {
        return;
    };
    ev.propagate(false);
    let Some(pos) = ev.hit.position else { return };
    let lines = match ev.unit {
        bevy::input::mouse::MouseScrollUnit::Line => ev.y,
        bevy::input::mouse::MouseScrollUnit::Pixel => ev.y / 40.0,
    };
    if lines == 0.0 {
        return;
    }
    let geo = geometry(node, viewer);
    let rel = pos.xy() + Vec2::splat(0.5);
    geo.zoom_at(panel.view_mut(viewer.image), rel, WHEEL_STEP.powf(lines));
}

/// A click that did not drag pins the texel under it (a second click on it lets go).
fn on_click(
    ev: On<PointerClick>,
    viewers: Query<&TexViewer>,
    mut panel: ResMut<TexturesPanel>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok(viewer) = viewers.get(ev.entity) else {
        return;
    };
    if ev.button != PointerButton::Primary || panel.dragging {
        return;
    }
    let hover = panel.hover;
    let v = panel.view_mut(viewer.image);
    v.pinned = if v.pinned == hover { None } else { hover };
    if let Some(p) = v.pinned {
        request(&mut panel, &mut out, viewer.image, p);
    }
}

// ---- per frame -------------------------------------------------------------------------------

/// Pushes the state into the viewer, the controls and the pixel context; reads the page's keys.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn sync(
    ui: Res<InspectorUi>,
    mut panel: ResMut<TexturesPanel>,
    model: Res<InspectorModel>,
    inspector: Inspector,
    mut viewers: Query<(&TexViewer, &ComputedNode, &mut TextureView), Without<ContextViewer>>,
    mut minis: Query<(&ContextViewer, &mut TextureView), Without<TexViewer>>,
    mut chips: Query<&mut ChipButton>,
    mut numbers: Query<&mut NumberField>,
    mut enums: Query<&mut EnumField>,
    mut texts: Query<&mut Text>,
    mut text_colors: Query<&mut TextColor>,
    theme: Res<PrismTheme>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if ui.panel != Panel::Textures {
        return;
    }
    let Some(c) = panel.controls.clone() else {
        return;
    };
    let Some(t) = model.textures.iter().find(|t| t.id == c.texture) else {
        return;
    };
    let state = panel.view(c.texture);
    // The viewer.
    let mut zoom_text = None;
    if let Ok((viewer, node, mut view)) = viewers.get_mut(c.viewer) {
        let geo = geometry(node, viewer);
        let span = geo.span(&state);
        let scale = geo.scale(&state);
        let mut want = view.clone();
        want.center = state.center;
        want.span = span;
        want.nearest = scale >= NEAREST_FROM;
        want.channels = state.channels;
        want.luminance = state.luminance;
        want.alpha_only = state.alpha_only();
        want.tile = state.tile;
        want.checker = state.checker;
        want.exposure = state.exposure;
        want.mip = state.mip.min(t.mips.saturating_sub(1));
        want.layer = state.layer.min(t.size.z.saturating_sub(1));
        // Written only when something differs: a changed `TextureView` re-uploads its material.
        if want.center != view.center
            || want.span != view.span
            || want.nearest != view.nearest
            || want.channels != view.channels
            || want.luminance != view.luminance
            || want.alpha_only != view.alpha_only
            || want.tile != view.tile
            || want.checker != view.checker
            || want.exposure != view.exposure
            || want.mip != view.mip
            || want.layer != view.layer
        {
            *view = want;
        }
        zoom_text = Some(format!("{:.0}%", scale * 100.0));
    }
    if let (Some(s), Ok(mut txt)) = (zoom_text, texts.get_mut(c.zoom_label))
        && txt.0 != s
    {
        txt.0 = s;
    }
    // The controls.
    for (e, chip) in &c.chips {
        let on = match chip {
            Chip::Channel(i) => state.channels[*i],
            Chip::Rgb => state.channels == [true, true, true, false] && !state.luminance,
            Chip::Luma => state.luminance,
            Chip::Checker => state.checker,
            Chip::Tile => state.tile,
            Chip::Atlases => panel.show_atlas,
        };
        if let Ok(mut b) = chips.get_mut(*e)
            && b.on != on
        {
            b.on = on;
        }
    }
    if let Ok(mut n) = numbers.get_mut(c.exposure) {
        n.sync(state.exposure);
    }
    if let Some(e) = c.mip {
        if let Ok(mut n) = numbers.get_mut(e) {
            n.sync(state.mip as f32);
        }
        if let Ok(mut f) = enums.get_mut(e) {
            f.sync(state.mip as usize);
        }
    }
    if let Some(e) = c.layer
        && let Ok(mut n) = numbers.get_mut(e)
    {
        n.sync(state.layer as f32);
    }
    // The pixel context: the hovered texel, else the pinned one.
    let texel = panel.hover.or(state.pinned);
    if let Some(p) = texel {
        request(&mut panel, &mut out, c.texture, p);
    }
    if let Some(ctx) = c.context {
        let size = mip_size(Vec2::new(t.size.x as f32, t.size.y as f32), state.mip);
        if let Some(p) = texel
            && let Ok((_, mut mini)) = minis.get_mut(ctx.mini)
        {
            let want_center = (p.as_vec2() + Vec2::splat(0.5)) / size;
            let want_span = Vec2::splat(5.0) / size;
            let layer = state.layer.min(t.size.z.saturating_sub(1));
            if mini.center != want_center
                || mini.span != want_span
                || mini.channels != state.channels
                || mini.luminance != state.luminance
                || mini.alpha_only != state.alpha_only()
                || mini.exposure != state.exposure
                || mini.mip != state.mip
                || mini.layer != layer
                || mini.checker != state.checker
            {
                mini.center = want_center;
                mini.span = want_span;
                mini.channels = state.channels;
                mini.luminance = state.luminance;
                mini.alpha_only = state.alpha_only();
                mini.exposure = state.exposure;
                mini.mip = state.mip;
                mini.layer = layer;
                mini.checker = state.checker;
            }
        }
        let value = inspector.texel().filter(|v| v.image == c.texture);
        let (coord, lines, src) = match (texel, value) {
            (Some(p), Some(v)) if v.pos == p => (
                format!("x {}  y {}", p.x, p.y),
                channel_lines(v, &t.format),
                source_label(&v.source),
            ),
            (Some(p), _) => (
                format!("x {}  y {}", p.x, p.y),
                "reading…".to_string(),
                ("reading…", ChipTone::Neutral),
            ),
            _ => (
                "x -  y -".to_string(),
                "hover over the image".to_string(),
                ("idle", ChipTone::Neutral),
            ),
        };
        for (e, s) in [(ctx.coord, coord), (ctx.values, lines)] {
            if let Ok(mut txt) = texts.get_mut(e)
                && txt.0 != s
            {
                txt.0 = s;
            }
        }
        if let Ok(mut txt) = texts.get_mut(ctx.source)
            && txt.0 != src.0
        {
            txt.0 = src.0.to_string();
        }
        if let Ok(mut col) = text_colors.get_mut(ctx.source) {
            let want = theme.color(match src.1 {
                ChipTone::Info => token::STATUS_INFO,
                ChipTone::Warn => token::STATUS_WARNING,
                _ => token::TEXT_TERTIARY,
            });
            if col.0 != want {
                col.0 = want;
            }
        }
    }
}

fn source_label(s: &TexelSource) -> (&'static str, ChipTone) {
    match s {
        TexelSource::Cpu => ("CPU", ChipTone::Neutral),
        TexelSource::Gpu => ("GPU", ChipTone::Info),
        TexelSource::Pending => ("reading…", ChipTone::Neutral),
        TexelSource::Unavailable(_) => ("unavailable", ChipTone::Warn),
    }
}

/// The value of each channel of a texel in the format's own terms, one line per channel
/// (`R 0.2500 · 64`): floats with four decimals, integers as integers, and the byte of an 8-bit
/// Unorm format after a dot.
pub fn channel_lines(v: &TexelValue, format: &str) -> String {
    match (&v.source, v.value) {
        (TexelSource::Unavailable(why), _) => return why.clone(),
        (TexelSource::Pending, _) | (_, None) => return "reading…".to_string(),
        _ => {}
    }
    let c = v.value.unwrap_or(LinearRgba::NONE);
    let all = [c.red, c.green, c.blue, c.alpha];
    let n = usize::from(v.channels).clamp(1, 4);
    let names = ["R", "G", "B", "A"];
    let byte = if format.contains("8Unorm") {
        let srgb = format.contains("Srgb");
        Some(move |x: f32, alpha: bool| {
            let s = if srgb && !alpha {
                Srgba::from(LinearRgba::new(x, x, x, 1.0)).red
            } else {
                x
            };
            (s.clamp(0.0, 1.0) * 255.0).round() as u32
        })
    } else {
        None
    };
    (0..n)
        .map(|i| {
            let x = all[i];
            if v.integer {
                format!("{} {x:.0}", names[i])
            } else {
                match byte {
                    Some(f) => format!("{} {x:.4} · {}", names[i], f(x, i == 3)),
                    None => format!("{} {x:.4}", names[i]),
                }
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The line under the pixel context: `(x, y) = r g b a`, what `TexelValue::describe` says. Written
/// when the value changes (the tests and the palette read it).
pub(crate) fn texel_line(
    ui: Res<InspectorUi>,
    inspector: Inspector,
    mut texel: Query<&mut Text, With<TexelText>>,
) {
    if ui.panel != Panel::Textures {
        return;
    }
    if let (Ok(mut txt), Some(v), Some(id)) = (texel.single_mut(), inspector.texel(), ui.texture)
        && v.image == id
    {
        let s = v.describe();
        if txt.0 != s {
            txt.0 = s;
        }
    }
}

/// The page's keys, while the cursor is over the viewer: `+` `-` zoom, `0` and `F` fit, `1` to `4`
/// the zoom in whole texels, `[` `]` the mip, `,` `.` the layer. Not while a text is being edited.
#[allow(clippy::too_many_arguments)]
pub(crate) fn keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    ui: Res<InspectorUi>,
    panel: Res<TexturesPanel>,
    model: Res<InspectorModel>,
    focus: Option<Res<InputFocus>>,
    editables: Query<(), With<EditableText>>,
    mut commands: Commands,
) {
    let Some(keys) = keys else { return };
    if !ui.open
        || ui.panel != Panel::Textures
        || !panel.over
        || focus
            .as_ref()
            .and_then(|f| f.get())
            .is_some_and(|e| editables.contains(e))
        || keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
            KeyCode::AltLeft,
            KeyCode::AltRight,
        ])
    {
        return;
    }
    let Some(id) = ui.texture else { return };
    let Some(t) = model.textures.iter().find(|t| t.id == id) else {
        return;
    };
    let (mips, layers) = (t.mips.max(1), t.size.z.max(1));
    let pressed = |k| keys.just_pressed(k);
    if pressed(KeyCode::Equal) || pressed(KeyCode::NumpadAdd) {
        commands.queue(|w: &mut World| run_tool(w, Tool::ZoomIn));
    }
    if pressed(KeyCode::Minus) || pressed(KeyCode::NumpadSubtract) {
        commands.queue(|w: &mut World| run_tool(w, Tool::ZoomOut));
    }
    if pressed(KeyCode::Digit0) || pressed(KeyCode::KeyF) {
        commands.queue(|w: &mut World| run_tool(w, Tool::Fit));
    }
    for (k, scale) in [
        (KeyCode::Digit1, 1.0),
        (KeyCode::Digit2, 2.0),
        (KeyCode::Digit3, 3.0),
        (KeyCode::Digit4, 4.0),
    ] {
        if pressed(k) {
            commands.queue(move |w: &mut World| {
                if let Some(g) = geometry_of(w, id) {
                    g.zoom_to(w.resource_mut::<TexturesPanel>().view_mut(id), scale);
                }
            });
        }
    }
    let step = move |panel: &mut TexturesPanel, mip: i32, layer: i32| {
        let v = panel.view_mut(id);
        v.mip = (v.mip as i32 + mip).clamp(0, mips as i32 - 1) as u32;
        v.layer = (v.layer as i32 + layer).clamp(0, layers as i32 - 1) as u32;
    };
    for (k, mip, layer) in [
        (KeyCode::BracketLeft, -1, 0),
        (KeyCode::BracketRight, 1, 0),
        (KeyCode::Comma, 0, -1),
        (KeyCode::Period, 0, 1),
    ] {
        if pressed(k) {
            commands.queue(move |w: &mut World| {
                step(&mut w.resource_mut::<TexturesPanel>(), mip, layer)
            });
        }
    }
}

/// The page's palette commands (prism-az1.51): the same functions the toolbar calls.
pub(crate) fn commands() -> Vec<crate::shell::commands::Command> {
    use crate::shell::Group;
    use crate::shell::commands::{Command, Scope};
    let on = |w: &World| w.resource::<InspectorUi>().panel == Panel::Textures;
    let mut out = Vec::new();
    for (id, title, tool, icon) in [
        (
            "textures.fit",
            "Texture: Fit in the view",
            Tool::Fit,
            Icon::Frame,
        ),
        (
            "textures.actual",
            "Texture: Zoom to 1:1",
            Tool::Actual,
            Icon::Focus,
        ),
        (
            "textures.zoom_in",
            "Texture: Zoom in",
            Tool::ZoomIn,
            Icon::ZoomIn,
        ),
        (
            "textures.zoom_out",
            "Texture: Zoom out",
            Tool::ZoomOut,
            Icon::ZoomOut,
        ),
        (
            "textures.fit_exposure",
            "Texture: Fit the exposure",
            Tool::FitExposure,
            Icon::Sliders,
        ),
        (
            "textures.copy_pixel",
            "Texture: Copy the pixel",
            Tool::CopyPixel,
            Icon::Copy,
        ),
    ] {
        out.push(
            Command::new(id, title, move |w: &mut World| run_tool(w, tool))
                .scope(Scope::Panel(Group::Textures))
                .icon(icon)
                .pillar(Pillar::Tools)
                .keywords("view,zoom,image")
                .enabled_if(on),
        );
    }
    for (id, title, chip) in [
        (
            "textures.channel.r",
            "Texture: Toggle the red channel",
            Chip::Channel(0),
        ),
        (
            "textures.channel.g",
            "Texture: Toggle the green channel",
            Chip::Channel(1),
        ),
        (
            "textures.channel.b",
            "Texture: Toggle the blue channel",
            Chip::Channel(2),
        ),
        (
            "textures.channel.a",
            "Texture: Toggle the alpha channel",
            Chip::Channel(3),
        ),
        ("textures.channel.rgb", "Texture: Colors only", Chip::Rgb),
        ("textures.channel.lum", "Texture: Luminance", Chip::Luma),
        (
            "textures.checker",
            "Texture: Toggle the checkerboard",
            Chip::Checker,
        ),
        ("textures.tile", "Texture: Toggle tiling", Chip::Tile),
        (
            "textures.atlases",
            "Texture: Show or hide the font atlases",
            Chip::Atlases,
        ),
    ] {
        out.push(
            Command::new(id, title, move |w: &mut World| {
                let tex = w.resource::<InspectorUi>().texture;
                apply_chip(&mut w.resource_mut::<TexturesPanel>(), tex, chip, false);
            })
            .scope(Scope::Panel(Group::Textures))
            .icon(Icon::Layers)
            .pillar(Pillar::Tools)
            .keywords("channel,solo,view,image")
            .enabled_if(on),
        );
    }
    for (id, title, mip, layer) in [
        ("textures.next_mip", "Texture: Next mip level", 1, 0),
        (
            "textures.previous_mip",
            "Texture: Previous mip level",
            -1,
            0,
        ),
        ("textures.next_layer", "Texture: Next layer", 0, 1),
        ("textures.previous_layer", "Texture: Previous layer", 0, -1),
    ] {
        out.push(
            Command::new(id, title, move |w: &mut World| {
                let Some(tex) = w.resource::<InspectorUi>().texture else {
                    return;
                };
                let (mips, layers) = w
                    .resource::<InspectorModel>()
                    .textures
                    .iter()
                    .find(|t| t.id == tex)
                    .map_or((1, 1), |t| (t.mips.max(1), t.size.z.max(1)));
                let mut p = w.resource_mut::<TexturesPanel>();
                let v = p.view_mut(tex);
                v.mip = (v.mip as i32 + mip).clamp(0, mips as i32 - 1) as u32;
                v.layer = (v.layer as i32 + layer).clamp(0, layers as i32 - 1) as u32;
            })
            .scope(Scope::Panel(Group::Textures))
            .icon(Icon::Layers)
            .pillar(Pillar::Tools)
            .keywords("level,slice,array")
            .enabled_if(on),
        );
    }
    out
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ProbePos>()
        .init_resource::<TexturesPanel>()
        .add_observer(on_probe_field)
        .add_observer(on_probe_read)
        .add_observer(on_chip)
        .add_observer(on_number)
        .add_observer(on_mip_pick)
        .add_observer(on_tool)
        .add_observer(on_move)
        .add_observer(on_out)
        .add_observer(on_press)
        .add_observer(on_drag)
        .add_observer(on_scroll)
        .add_observer(on_click)
        .add_systems(
            Update,
            (sync, texel_line, keys)
                .chain()
                .in_set(crate::shell::UiSpan::Systems)
                .after(update)
                .run_if(|ui: Res<InspectorUi>| ui.open && ui.ui.is_some()),
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::uuid::Uuid;

    fn entry(n: u128, name: &str, size: UVec3, format: &str, font_atlas: bool) -> TextureEntry {
        TextureEntry {
            id: AssetId::from(Uuid::from_u128(n)),
            name: name.into(),
            size,
            format: format.into(),
            mips: 1,
            cpu_data: true,
            gpu_written: false,
            font_atlas,
            view: if size.z > 1 {
                ViewDimension::D3
            } else {
                ViewDimension::D2
            },
            sample: SampleKind::FilterableFloat,
            channels: 4,
            consumers: Vec::new(),
        }
    }

    /// As in `grass`: 3D LUTs, font atlas pages and a 2D target. The default choice prefers the
    /// plain 2D texture, then a 3D one (it has a viewer now), then the atlas (almost all
    /// transparent).
    #[test]
    fn default_texture_prefers_plain_2d_then_3d_then_atlases() {
        let lut = entry(1, "Image#0", UVec3::splat(64), "Rgba16Float", false);
        let atlas = entry(
            2,
            "Image#10",
            UVec3::new(512, 512, 1),
            "Rgba8UnormSrgb",
            true,
        );
        let scene = entry(3, "Image#8", UVec3::new(64, 32, 1), "Rgba8UnormSrgb", false);
        let all = [lut.clone(), atlas.clone(), scene.clone()];
        assert_eq!(default_texture(&all), Some(scene.id));
        // No plain 2D one: the 3D LUT before the atlas.
        assert_eq!(default_texture(&[atlas.clone(), lut.clone()]), Some(lut.id));
        // Only the atlas: the atlas itself.
        assert_eq!(
            default_texture(std::slice::from_ref(&atlas)),
            Some(atlas.id)
        );
        // Nothing viewable (a cube map): the first one.
        let mut cube = lut.clone();
        cube.view = ViewDimension::Cube;
        assert_eq!(default_texture(std::slice::from_ref(&cube)), Some(cube.id));
        assert_eq!(default_texture(&[]), None);
    }

    /// Which viewer draws what (prism-0cz.24): 3D, arrays and non-filterable formats have one;
    /// integer, depth and cube textures do not.
    #[test]
    fn viewer_kind_by_dimension_and_sampling() {
        let mut t = entry(1, "t", UVec3::new(8, 8, 1), "Rgba8Unorm", false);
        assert_eq!(viewer_kind(&t), Some(ViewKind::Filtered2d));
        t.sample = SampleKind::UnfilterableFloat;
        assert_eq!(viewer_kind(&t), Some(ViewKind::Load2d));
        t.view = ViewDimension::D2Array;
        assert_eq!(viewer_kind(&t), Some(ViewKind::Array));
        t.view = ViewDimension::D3;
        assert_eq!(viewer_kind(&t), Some(ViewKind::Volume));
        for (view, sample) in [
            (ViewDimension::D2, SampleKind::Uint),
            (ViewDimension::D2, SampleKind::Sint),
            (ViewDimension::D2, SampleKind::Depth),
            (ViewDimension::Cube, SampleKind::FilterableFloat),
            (ViewDimension::D1, SampleKind::FilterableFloat),
            (ViewDimension::D2, SampleKind::Other),
        ] {
            t.view = view;
            t.sample = sample;
            assert_eq!(viewer_kind(&t), None, "{view:?} {sample:?}");
        }
    }

    /// Fit, zoom at the cursor and pan: the texel under the cursor stays under it.
    #[test]
    fn zoom_keeps_the_texel_under_the_cursor_and_pan_follows_the_drag() {
        let geo = Geometry {
            box_px: Vec2::new(400.0, 280.0),
            tex: Vec2::new(512.0, 512.0),
        };
        let mut v = TexView::default();
        // Fit: the height is the limit.
        assert!((geo.scale(&v) - 280.0 / 512.0).abs() < 1e-6);
        // The whole texture spans a box that is wider than the image.
        let span = geo.span(&v);
        assert!((span.y - 1.0).abs() < 1e-5 && span.x > 1.0);
        let rel = Vec2::new(0.7, 0.4);
        let before = geo.uv_at(&v, rel);
        geo.zoom_at(&mut v, rel, 4.0);
        let after = geo.uv_at(&v, rel);
        assert!((before - after).length() < 1e-5, "{before} {after}");
        assert!((geo.scale(&v) - 4.0 * 280.0 / 512.0).abs() < 1e-5);
        // A drag of 50 px to the right moves the image right: the center goes left by 50 px.
        let c = v.center;
        geo.pan_by(&mut v, Vec2::new(50.0, 0.0));
        let moved = (c.x - v.center.x) * 512.0 * geo.scale(&v);
        assert!((moved - 50.0).abs() < 1e-3, "{moved}");
        // 1:1 is one texel per px.
        geo.zoom_to(&mut v, 1.0);
        assert!((geo.span(&v).x - 400.0 / 512.0).abs() < 1e-6);
        v.fit();
        assert_eq!(v, TexView::default());
    }

    #[test]
    fn channels_toggle_solo_and_restore() {
        let mut v = TexView::default();
        v.toggle_channel(0, false);
        assert_eq!(v.channels, [false, true, true, true]);
        v.toggle_channel(1, true);
        assert_eq!(v.channels, [false, true, false, false]);
        // Solo of the only channel on shows all again.
        v.toggle_channel(1, true);
        assert_eq!(v.channels, [true; 4]);
        v.toggle_channel(3, true);
        assert!(v.alpha_only());
        v.rgb_only();
        assert_eq!(v.channels, [true, true, true, false]);
        assert!(!v.alpha_only());
    }

    #[test]
    fn channel_lines_use_the_formats_own_terms() {
        let v = |value, channels, integer, source| TexelValue {
            image: AssetId::from(Uuid::from_u128(1)),
            pos: UVec2::new(1, 2),
            mip: 0,
            layer: 0,
            value: Some(value),
            source,
            channels,
            integer,
        };
        // A float: four decimals.
        let f = v(
            LinearRgba::new(0.25, 0.5, 1.0, 1.0),
            4,
            false,
            TexelSource::Cpu,
        );
        assert_eq!(
            channel_lines(&f, "Rgba16Float"),
            "R 0.2500\nG 0.5000\nB 1.0000\nA 1.0000"
        );
        // An 8-bit Unorm format: the byte after the value.
        let u = v(
            LinearRgba::new(0.25, 0.5, 1.0, 0.5),
            4,
            false,
            TexelSource::Cpu,
        );
        assert_eq!(
            channel_lines(&u, "Rgba8Unorm"),
            "R 0.2500 · 64\nG 0.5000 · 128\nB 1.0000 · 255\nA 0.5000 · 128"
        );
        // sRGB: the byte is the encoded one (linear 0.25 is 137), alpha stays linear.
        let s = channel_lines(&u, "Rgba8UnormSrgb");
        assert!(s.starts_with("R 0.2500 · 137"), "{s}");
        assert!(s.ends_with("A 0.5000 · 128"), "{s}");
        // An integer format: integers, only the channels it has.
        let i = v(
            LinearRgba::new(3007.0, 0.0, 0.0, 1.0),
            1,
            true,
            TexelSource::Gpu,
        );
        assert_eq!(channel_lines(&i, "R32Uint"), "R 3007");
        assert_eq!(
            channel_lines(
                &v(LinearRgba::NONE, 4, false, TexelSource::Pending),
                "R8Unorm"
            ),
            "reading…"
        );
    }
}
