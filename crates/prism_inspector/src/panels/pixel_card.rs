//! The **pixel inspector card** and the **eyedropper** (`docs/ux-overhaul-proposal.md` §5.8 and
//! §5.1, session U10, prism-az1.12 and prism-az1.39).
//!
//! A click on the scene selects a pixel ([`super::pixel`]); the card opens near it:
//!
//! - the position, a **swatch** (a drag source: drop it on a color field to copy the color) with the
//!   color as linear, sRGB (hex) and HSV;
//! - the visible fragment's depth, normal, material (name, id, variant), pass and instance, the
//!   number of fragments, and a warning with the fields that hold NaN or Inf;
//! - the **history**: the last eight pixels, a click on one selects it again.
//!
//! The card is draggable (by its header), collapsible and closable; a new click opens it again.
//! It is a root node above the scene and below the zone, built when a pixel is selected and
//! despawned with the inspector.
//!
//! **The eyedropper.** The pipette of a `ColorField` triggers `EyedropperRequested`; the next click
//! on the scene selects its pixel as usual, and when the report arrives the field takes the
//! fragment's final color through [`ColorChange`], the message every edit of the field sends.
//! `Esc` cancels.

use std::collections::VecDeque;

use bevy::input::keyboard::KeyCode;
use bevy::picking::events::PointerDrag;
use bevy::prelude::*;
use bevy::ui::{ComputedNode, UiGlobalTransform};
use bevy::ui_widgets::Activate;
use prism_debug::PixelReport;
use prism_inspector_core::{Inspector, InspectorCommand};

use super::InspectorUi;
use crate::fonts::Icon;
use crate::shell::ShellMetrics;
use crate::theme::{Elevation, Pillar, PrismTheme, TextRole, box_shadow, layer, token};
use crate::widgets::color_picker::{ColorChange, to_hex};
use crate::widgets::kit::common::{inert, tid};
use crate::widgets::kit::{
    ButtonKind, ChipTone, ColorDragSource, ColorField, EyedropperRequested, ShowToast,
    spawn_button, spawn_chip,
};

const PILLAR: Pillar = Pillar::Tools;
/// The card's width (logical px).
pub const WIDTH: f32 = 300.0;
/// How many pixels the history keeps.
pub const HISTORY: usize = 8;

/// A click on the scene: the pixel of the camera's target, and where the cursor was (UI px).
#[derive(Message, Clone, Copy, Debug, PartialEq)]
pub struct ScenePixelClicked {
    /// The camera.
    pub camera: Entity,
    /// The pixel.
    pub pos: UVec2,
    /// The cursor in logical UI px (the card opens near it).
    pub ui: Vec2,
}

/// A pixel of the history.
#[derive(Clone, Debug, PartialEq)]
pub struct PixelPin {
    /// The camera.
    pub camera: Entity,
    /// The pixel.
    pub pos: UVec2,
    /// The color it had (linear).
    pub color: LinearRgba,
    /// The visible material.
    pub material: String,
}

/// What the card keeps between frames.
#[derive(Resource, Default, Debug)]
pub struct PixelCardState {
    /// The card shows (a click opens it, the close button hides it).
    pub open: bool,
    /// Only the header shows.
    pub collapsed: bool,
    /// Where the last click was, UI px.
    pub anchor: Vec2,
    /// How far the card was dragged from its place beside the click.
    pub offset: Vec2,
    /// The last pixels, newest first.
    pub history: VecDeque<PixelPin>,
    /// What the card shows now.
    pub data: Option<CardData>,
    last_key: Option<(Entity, UVec2)>,
}

/// The eyedropper: which color field waits for a pixel.
#[derive(Resource, Default, Debug)]
pub struct Eyedropper {
    /// The field that asked.
    pub target: Option<Entity>,
    /// The pixel the next click selected.
    pub pending: Option<UVec2>,
}

/// What the card says, as text: compared before it is written, so an unchanged report writes
/// nothing.
#[derive(Clone, Debug, PartialEq)]
pub struct CardData {
    /// `x, y`.
    pub pos: String,
    /// The final color, linear.
    pub color: LinearRgba,
    /// `0.123 0.456 0.789`.
    pub linear: String,
    /// `#RRGGBB`.
    pub srgb: String,
    /// `120°  50%  70%`.
    pub hsv: String,
    /// The fragment's depth.
    pub depth: String,
    /// The final normal.
    pub normal: String,
    /// The material's name and id.
    pub material: String,
    /// The variant, the pass.
    pub shader: String,
    /// The instance and tag.
    pub instance: String,
    /// How many fragments, and which one is visible.
    pub fragments: String,
    /// The fields that hold NaN or Inf (empty: none).
    pub nan: String,
}

/// The card's text for a report (`None`: no Prism fragment under the pixel).
pub fn card_data(p: &PixelReport, nan_count: Option<u32>) -> CardData {
    let pos = format!("{}, {}", p.pos.x, p.pos.y);
    let Some(r) = p.visible_record() else {
        return CardData {
            pos,
            color: LinearRgba::NONE,
            linear: "-".into(),
            srgb: "-".into(),
            hsv: "-".into(),
            depth: "-".into(),
            normal: "-".into(),
            material: "no visible Prism fragment".into(),
            shader: String::new(),
            instance: String::new(),
            fragments: format!("{} (none is Prism)", p.fragments),
            nan: String::new(),
        };
    };
    // The color the pixel was drawn with: the output, else the lit color, else the base color.
    let color = r
        .out
        .or(r.lit)
        .map(|v| LinearRgba::new(v.x, v.y, v.z, if v.w.is_finite() { v.w } else { 1.0 }))
        .unwrap_or_else(|| {
            LinearRgba::new(
                r.surface.base_color.x,
                r.surface.base_color.y,
                r.surface.base_color.z,
                r.surface.alpha,
            )
        });
    let srgb = Srgba::from(color);
    let hsv = Hsva::from(srgb);
    let bad = r.surface.bad_fields();
    let mut nan = if bad.is_empty() {
        String::new()
    } else {
        format!("NaN or Inf in {}", bad.join(", "))
    };
    if let Some(n) = nan_count.filter(|n| *n > 0) {
        if !nan.is_empty() {
            nan.push_str(" · ");
        }
        nan.push_str(&format!("{n} fragment(s) on screen"));
    }
    CardData {
        pos,
        color,
        linear: format!("{:.3} {:.3} {:.3}", color.red, color.green, color.blue),
        srgb: to_hex(LinearRgba::new(color.red, color.green, color.blue, 1.0)),
        hsv: format!(
            "{:.0}°  {:.0}%  {:.0}%",
            hsv.hue,
            hsv.saturation * 100.0,
            hsv.value * 100.0
        ),
        depth: format!("{:.5}", r.frag_coord.z),
        normal: format!("{:.3} {:.3} {:.3}", r.n.x, r.n.y, r.n.z),
        material: format!(
            "{} · id {:08x}",
            r.material_name.as_deref().unwrap_or("?"),
            r.material
        ),
        shader: format!(
            "variant {:08x} · {}",
            r.variant,
            match r.pass {
                prism_debug::pixel::RecordPass::Forward => "forward",
                prism_debug::pixel::RecordPass::Deferred => "deferred",
                prism_debug::pixel::RecordPass::Mesh2d => "2D mesh",
                prism_debug::pixel::RecordPass::Sprite => "sprite",
            }
        ),
        instance: format!("instance {} · tag {}", r.input.instance_index, r.input.tag),
        fragments: format!(
            "{} · visible {} of {}",
            p.fragments,
            p.visible.map_or(0, |v| v + 1),
            p.records.len()
        ),
        nan,
    }
}

// ---- the parts -------------------------------------------------------------------------------

/// The card.
#[derive(Component, Clone, Debug)]
pub struct PixelCard {
    values: [Entity; 11],
    title: Entity,
    swatch: Entity,
    body: Entity,
    nan: Entity,
    history: Entity,
    collapse: Entity,
}

/// The header of the card (the drag handle).
#[derive(Component)]
struct CardHeader;

/// A button of the header.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum CardButton {
    Collapse,
    Close,
}

/// An entry of the history.
#[derive(Component, Clone, Copy)]
pub struct HistoryEntry(pub usize);

const ROWS: [(&str, &str); 11] = [
    ("linear", "pixel.linear"),
    ("sRGB", "pixel.srgb"),
    ("HSV", "pixel.hsv"),
    ("depth", "pixel.depth"),
    ("normal", "pixel.normal"),
    ("material", "pixel.material"),
    ("shader", "pixel.shader"),
    ("instance", "pixel.instance"),
    ("fragments", "pixel.fragments"),
    ("", "pixel.unused_a"),
    ("", "pixel.unused_b"),
];

fn spawn_card(commands: &mut Commands, theme: &PrismTheme) -> Entity {
    let mut root = commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Px(WIDTH),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        BackgroundColor(theme.color_a(token::SURFACE_FLOAT, 0.97)),
        BorderColor::all(theme.color(token::BORDER_DEFAULT)),
        // Under the zone (its own layer), above the legend.
        GlobalZIndex(layer::SHELL - 1),
        tid("pixel.card"),
        Name::new("prism_inspector: pixel card"),
    ));
    if let Some(shadow) = box_shadow(Elevation::Popover, theme.color(token::SHADOW_POPOVER)) {
        root.insert(shadow);
    }
    let root = root.id();
    let header = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::axes(Val::Px(10.0), Val::Px(2.0)),
                align_items: AlignItems::Center,
                column_gap: Val::Px(6.0),
                ..default()
            },
            CardHeader,
            ChildOf(root),
        ))
        .observe(on_drag)
        .id();
    commands.spawn((
        Text::new(Icon::Pin.glyph().to_string()),
        theme.icon(14.0),
        crate::fonts::ICON_LINE_HEIGHT,
        TextColor(theme.color(token::ACCENT_TOOLS)),
        inert(),
        ChildOf(header),
    ));
    let title = commands
        .spawn((
            Text::new("Pixel"),
            theme.text(TextRole::Title),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            Node {
                flex_grow: 1.0,
                ..default()
            },
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            inert(),
            tid("pixel.pos"),
            ChildOf(header),
        ))
        .id();
    let collapse = spawn_button(
        commands,
        theme,
        header,
        "pixel.collapse",
        "",
        Some(Icon::ChevronUp),
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    commands.entity(collapse).insert(CardButton::Collapse);
    let close = spawn_button(
        commands,
        theme,
        header,
        "pixel.close",
        "",
        Some(Icon::Close),
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    commands.entity(close).insert(CardButton::Close);
    let body = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::new(Val::Px(10.0), Val::Px(10.0), Val::Px(2.0), Val::Px(10.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(5.0),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    // The swatch with the three color lines beside it.
    let top = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                column_gap: Val::Px(10.0),
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let swatch = commands
        .spawn((
            Node {
                width: Val::Px(56.0),
                height: Val::Px(56.0),
                flex_shrink: 0.0,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(6.0)),
                ..default()
            },
            BackgroundColor(Color::BLACK),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            ColorDragSource(LinearRgba::NONE),
            bevy::picking::hover::Hovered::default(),
            tid("pixel.swatch"),
            ChildOf(top),
        ))
        .id();
    let colors = commands
        .spawn((
            Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(3.0),
                ..default()
            },
            ChildOf(top),
        ))
        .id();
    let mut values = [Entity::PLACEHOLDER; 11];
    for (i, (label, id)) in ROWS.into_iter().enumerate() {
        if label.is_empty() {
            continue;
        }
        let parent = if i < 3 { colors } else { body };
        let r = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    column_gap: Val::Px(8.0),
                    ..default()
                },
                ChildOf(parent),
            ))
            .id();
        commands.spawn((
            Text::new(label),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            Node {
                width: Val::Px(62.0),
                flex_shrink: 0.0,
                ..default()
            },
            ChildOf(r),
        ));
        values[i] = commands
            .spawn((
                Text::new("-"),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_PRIMARY)),
                Node {
                    min_width: Val::Px(0.0),
                    flex_shrink: 1.0,
                    ..default()
                },
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                crate::widgets::kit::Ellipsis::new(""),
                tid(id),
                ChildOf(r),
            ))
            .id();
    }
    let nan = commands
        .spawn((
            Node {
                display: Display::None,
                ..default()
            },
            ChildOf(body),
        ))
        .id();
    let history = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                ..default()
            },
            tid("pixel.history"),
            ChildOf(body),
        ))
        .id();
    commands.entity(root).insert(PixelCard {
        values,
        title,
        swatch,
        body,
        nan,
        history,
        collapse,
    });
    root
}

// ---- observers -------------------------------------------------------------------------------

fn on_drag(
    ev: On<PointerDrag>,
    headers: Query<(), With<CardHeader>>,
    scale: Res<UiScale>,
    mut state: ResMut<PixelCardState>,
) {
    if headers.contains(ev.entity) && ev.button == PointerButton::Primary {
        state.offset += ev.delta / scale.0.max(0.01);
    }
}

fn on_button(ev: On<Activate>, buttons: Query<&CardButton>, mut state: ResMut<PixelCardState>) {
    match buttons.get(ev.entity) {
        Ok(CardButton::Collapse) => state.collapsed = !state.collapsed,
        Ok(CardButton::Close) => state.open = false,
        Err(_) => {}
    }
}

fn on_history(
    ev: On<Activate>,
    entries: Query<&HistoryEntry>,
    state: Res<PixelCardState>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if let Ok(e) = entries.get(ev.entity)
        && let Some(p) = state.history.get(e.0)
    {
        out.write(InspectorCommand::SelectPixel {
            camera: p.camera,
            pos: p.pos,
        });
    }
}

/// The pipette of a color field was pressed: the next click on the scene is for it.
fn on_eyedropper(ev: On<EyedropperRequested>, mut eye: ResMut<Eyedropper>, mut commands: Commands) {
    eye.target = Some(ev.entity);
    eye.pending = None;
    commands.trigger(ShowToast::info(
        "Pick a color",
        "Click a pixel of the scene. Esc cancels.",
    ));
}

// ---- per frame -------------------------------------------------------------------------------

/// Opens the card at the click and feeds the eyedropper.
fn on_clicks(
    mut clicks: MessageReader<ScenePixelClicked>,
    mut state: ResMut<PixelCardState>,
    mut eye: ResMut<Eyedropper>,
) {
    for c in clicks.read() {
        state.anchor = c.ui;
        state.open = true;
        if eye.target.is_some() {
            eye.pending = Some(c.pos);
        }
    }
}

/// The eyedropper applies the color of the pixel it asked for, once the report arrives; `Esc`
/// cancels.
#[allow(clippy::too_many_arguments)]
fn eyedropper(
    mut eye: ResMut<Eyedropper>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    inspector: Inspector,
    mut fields: Query<&mut ColorField>,
    mut commands: Commands,
) {
    let Some(target) = eye.target else { return };
    if keys.is_some_and(|k| k.just_pressed(KeyCode::Escape)) {
        eye.target = None;
        eye.pending = None;
        return;
    }
    let Some(pos) = eye.pending else { return };
    let Some(p) = inspector.pixel().filter(|p| p.pos == pos) else {
        return;
    };
    eye.target = None;
    eye.pending = None;
    let data = card_data(p, None);
    if p.visible_record().is_none() {
        commands.trigger(ShowToast::warning(
            "No color there",
            "That pixel has no Prism fragment: pick another one.",
        ));
        return;
    }
    // The field shows the new value at once; the host hears the edit as for any other.
    if let Ok(mut f) = fields.get_mut(target) {
        f.sync(data.color);
    }
    commands.trigger(ColorChange {
        entity: target,
        value: data.color,
        is_final: true,
    });
    commands.trigger(ShowToast::success(
        "Picked a color",
        format!("{} at {}", data.srgb, data.pos),
    ));
}

/// Builds the card on first use, keeps its texts and place current, and records the history.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn sync(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    theme: Res<PrismTheme>,
    metrics: Res<ShellMetrics>,
    inspector: Inspector,
    mut state: ResMut<PixelCardState>,
    cards: Query<(Entity, &PixelCard)>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<&mut Text>,
    mut backgrounds: Query<&mut BackgroundColor>,
    mut sources: Query<&mut ColorDragSource>,
    mut ellipses: Query<&mut crate::widgets::kit::Ellipsis>,
    computed: Query<(&ComputedNode, &UiGlobalTransform)>,
    children: Query<&Children>,
) {
    let open = ui.open && ui.ui.is_some();
    let report = inspector.pixel();
    let existing = cards.iter().next();
    if !open || !state.open || report.is_none() {
        if let Some((e, _)) = existing {
            commands.entity(e).despawn();
        }
        if !open {
            state.data = None;
        }
        if report.is_none() {
            state.last_key = None;
        }
        return;
    }
    let Some(p) = report else { return };
    let Some((card_e, card)) = existing else {
        spawn_card(&mut commands, &theme);
        return;
    };
    let nan_count = inspector.nan().map(|n| n.count);
    let data = card_data(p, nan_count);
    // The history: a new pixel goes in front.
    let key = (p.camera, p.pos);
    if state.last_key != Some(key) {
        state.last_key = Some(key);
        state
            .history
            .retain(|h| !(h.camera == p.camera && h.pos == p.pos));
        state.history.push_front(PixelPin {
            camera: p.camera,
            pos: p.pos,
            color: data.color,
            material: p
                .visible_record()
                .and_then(|r| r.material_name.clone())
                .unwrap_or_else(|| "?".into()),
        });
        state.history.truncate(HISTORY);
        state.data = None;
    }
    if state.data.as_ref() != Some(&data) {
        let set = |texts: &mut Query<&mut Text>, e: Entity, s: &str| {
            if let Ok(mut t) = texts.get_mut(e)
                && t.0 != s
            {
                t.0 = s.to_string();
            }
        };
        set(&mut texts, card.title, &format!("Pixel {}", data.pos));
        let rows = [
            &data.linear,
            &data.srgb,
            &data.hsv,
            &data.depth,
            &data.normal,
            &data.material,
            &data.shader,
            &data.instance,
            &data.fragments,
        ];
        for (i, s) in rows.into_iter().enumerate() {
            let e = card.values[i];
            if e != Entity::PLACEHOLDER
                && let Ok(mut el) = ellipses.get_mut(e)
            {
                // The text shortens itself to the card: the `Ellipsis` writes it.
                el.set(s);
            }
        }
        if let Ok(mut bg) = backgrounds.get_mut(card.swatch) {
            let want = Color::from(LinearRgba::new(
                data.color.red,
                data.color.green,
                data.color.blue,
                1.0,
            ));
            if bg.0 != want {
                bg.0 = want;
            }
        }
        if let Ok(mut s) = sources.get_mut(card.swatch) {
            s.0 = data.color;
        }
        // The warning, rebuilt only when it changes.
        if let Ok(kids) = children.get(card.nan) {
            for k in kids.iter() {
                commands.entity(k).despawn();
            }
        }
        if let Ok(mut n) = nodes.get_mut(card.nan) {
            n.display = if data.nan.is_empty() {
                Display::None
            } else {
                Display::Flex
            };
        }
        if !data.nan.is_empty() {
            let c = spawn_chip(
                &mut commands,
                &theme,
                card.nan,
                &data.nan,
                ChipTone::Err,
                Some(Icon::Warning),
            );
            commands.entity(c).insert(tid("pixel.nan"));
        }
        // The history list.
        if let Ok(kids) = children.get(card.history) {
            for k in kids.iter() {
                commands.entity(k).despawn();
            }
        }
        if state.history.len() > 1 {
            commands.spawn((
                Text::new("History"),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                ChildOf(card.history),
            ));
        }
        for (i, h) in state.history.iter().enumerate().skip(1) {
            let r = commands
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(theme.metrics().hit),
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        padding: UiRect::horizontal(Val::Px(4.0)),
                        border_radius: BorderRadius::all(Val::Px(4.0)),
                        ..default()
                    },
                    HistoryEntry(i),
                    bevy::ui_widgets::Button,
                    crate::widgets::kit::common::focusable(),
                    tid(format!("pixel.history.{i}")),
                    ChildOf(card.history),
                ))
                .id();
            commands.spawn((
                Node {
                    width: Val::Px(14.0),
                    height: Val::Px(14.0),
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    flex_shrink: 0.0,
                    ..default()
                },
                BackgroundColor(Color::from(LinearRgba::new(
                    h.color.red,
                    h.color.green,
                    h.color.blue,
                    1.0,
                ))),
                inert(),
                ChildOf(r),
            ));
            commands.spawn((
                Text::new(format!("{}, {} · {}", h.pos.x, h.pos.y, h.material)),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_SECONDARY)),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                inert(),
                ChildOf(r),
            ));
        }
        state.data = Some(data);
    }
    // Collapsed: only the header.
    if let Ok(mut n) = nodes.get_mut(card.body) {
        let want = if state.collapsed {
            Display::None
        } else {
            Display::Flex
        };
        if n.display != want {
            n.display = want;
        }
    }
    // The place: beside the click, kept inside what the zone leaves of the window.
    let zone = ui.root().and_then(|z| computed.get(z).ok()).map(|(n, t)| {
        let s = n.inverse_scale_factor;
        let size = n.size() * s;
        let c = t.translation * s;
        (c - size / 2.0, c + size / 2.0)
    });
    let (card_size, _) = computed
        .get(card_e)
        .map(|(n, t)| (n.size() * n.inverse_scale_factor, t.translation))
        .unwrap_or((Vec2::new(WIDTH, 240.0), Vec2::ZERO));
    let free_right = zone.map_or(f32::MAX, |(min, _)| min.x);
    let free_bottom = zone.map_or(f32::MAX, |(_, max)| max.y - crate::shell::STATUS_H);
    let want = state.anchor + Vec2::new(18.0, 18.0) + state.offset;
    let x = want.x.min(free_right - card_size.x - 8.0).max(8.0);
    let y = want.y.min(free_bottom - card_size.y - 8.0).max(8.0);
    if let Ok(mut n) = nodes.get_mut(card_e) {
        let (l, t) = (Val::Px(x.round()), Val::Px(y.round()));
        if n.left != l {
            n.left = l;
        }
        if n.top != t {
            n.top = t;
        }
    }
    let _ = metrics;
    // The collapse button shows the way it will go.
    let _ = card.collapse;
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<PixelCardState>()
        .init_resource::<Eyedropper>()
        .add_message::<ScenePixelClicked>()
        .add_observer(on_button)
        .add_observer(on_history)
        .add_observer(on_eyedropper)
        .add_systems(
            Update,
            (on_clicks, eyedropper, sync)
                .chain()
                .in_set(crate::shell::UiSpan::Systems)
                .run_if(|ui: Res<InspectorUi>, cards: Query<(), With<PixelCard>>| {
                    ui.open || !cards.is_empty()
                }),
        );
}
