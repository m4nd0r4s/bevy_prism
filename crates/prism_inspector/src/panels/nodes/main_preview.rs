//! The **main preview** (§4.6, §7.1): the graph's material on a mesh, in the Nodes page of the zone,
//! over the selection inspector.
//!
//! It shares the Materials panel's preview scene and camera (`MaterialPreview`): a drag orbits, the
//! wheel dollies, the chips pick the mesh, the light preset and the background, a chip sets the size
//! (S, M, L), and "Previewing Material" says what it shows (a pinned node says so, with a button that
//! clears it). The light that the light nodes' previews use is two number fields under the picture.
//!
//! **Render on demand** (§7.1): the camera is on for 24 frames after anything changed (the orbit,
//! the mesh, a value, a rebuilt graph) and off otherwise; the preview costs nothing while it is idle.
//!
//! **Saved state** (M5): the mesh, the light preset, the background and the pinned node are the
//! graph's `preview: (..)` in the file. They are applied to the shared scene when a graph first
//! shows, and recorded (`PreviewCommand::SetMain`) when they change, so the next save writes them.
//!
//! Every value in the fields follows the model **every frame** (the U4 rule): dragging the light
//! changes the number under the pointer while the pointer is down (prism-az1.79: the old sliders
//! were not controlled, and showed the value only after a tab switch).

use bevy::prelude::*;
use bevy::ui::widget::ViewportNode;
use bevy::ui_widgets::ValueChange;
use prism_inspector_core::graph::{GraphEditor, GraphPreviews, MainPrefs, PreviewCommand};
use prism_inspector_core::{
    DISTANCE_RANGE, InspectorCommand, MaterialPreview, PreviewBackground, PreviewStatus,
};

use super::graphs::NodesPage;
use super::{NodesUi, graph_title};
use crate::fonts::Icon;
use crate::panels::materials::{GlassChip, PreviewNode, glass_chip, mesh_icon};
use crate::panels::{InspectorUi, Panel};
use crate::theme::{Pillar, PrismTheme, TextRole, token};
use crate::widgets::kit::common::{inert, tid};
use crate::widgets::kit::number::{NumberField, NumberSpec, spawn_number_field};
use crate::widgets::kit::{Tooltip, spawn_skeleton};

/// The size of the preview (the chip over its corner cycles them).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewSize {
    /// 180 px.
    Small,
    /// 240 px (§4.6).
    #[default]
    Medium,
    /// 320 px.
    Large,
}

impl PreviewSize {
    /// The side, logical px.
    pub fn px(self) -> f32 {
        match self {
            Self::Small => 180.0,
            Self::Medium => 240.0,
            Self::Large => 320.0,
        }
    }

    /// The letter on the chip.
    pub fn letter(self) -> &'static str {
        match self {
            Self::Small => "S",
            Self::Medium => "M",
            Self::Large => "L",
        }
    }

    /// The next size.
    pub fn next(self) -> Self {
        match self {
            Self::Small => Self::Medium,
            Self::Medium => Self::Large,
            Self::Large => Self::Small,
        }
    }
}

/// The main preview's state.
#[derive(Resource, Debug, Default)]
pub struct MainPreviewState {
    /// The side of the picture.
    pub size: PreviewSize,
    /// The graph the saved state was applied for, and the values it applied.
    applied: Option<(String, Target)>,
    /// The values last seen on the shared scene (a change is recorded in the graph).
    seen: Option<Target>,
    /// What the box was last built for.
    built: Option<BoxKey>,
    epoch: u32,
}

/// The mesh, the light preset, the background and the pinned node.
#[derive(Clone, Debug, PartialEq)]
struct Target {
    scene: prism_inspector_core::PreviewScene,
    light: prism_inspector_core::PreviewLight,
    background: PreviewBackground,
    pin: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct BoxKey {
    camera: Option<Entity>,
    status: u8,
    target: Target,
    size: PreviewSize,
    path: Option<String>,
    caption: String,
}

/// The holder of the picture (a square, with the chips over it).
#[derive(Component)]
pub struct MainPreviewBox;

/// The line under the picture: what it shows.
#[derive(Component)]
pub struct MainPreviewCaption;

/// The azimuth and elevation fields of the light under the picture.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightField {
    /// Around the vertical axis.
    Azimuth,
    /// Above the horizon.
    Elevation,
}

/// The "clear" button beside the caption of a pinned preview.
#[derive(Component)]
pub struct ClearPin;

/// Builds the card's static parts (once, with the page).
pub(crate) fn attach(world: &mut World) {
    let Some(detail) = world.resource::<InspectorUi>().details(Panel::Nodes) else {
        return;
    };
    let Some(page) = world.get::<NodesPage>(detail).copied() else {
        return;
    };
    let theme = world.resource::<PrismTheme>().clone();
    let light = world.resource::<GraphPreviews>().light;
    let mut q = bevy::ecs::world::CommandQueue::default();
    {
        let mut c = Commands::new(&mut q, world);
        let card = c
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(10.0), Val::Px(8.0)),
                    width: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(theme.color(token::SURFACE_BASE)),
                tid("nodes.preview"),
                ChildOf(page.side),
                Name::new("prism_inspector: main preview"),
            ))
            .id();
        c.spawn((
            Node {
                width: Val::Px(PreviewSize::default().px()),
                height: Val::Px(PreviewSize::default().px()),
                flex_shrink: 0.0,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(theme.color(token::PREVIEW_BG)),
            BorderColor::all(theme.color(token::BORDER_DEFAULT)),
            MainPreviewBox,
            tid("nodes.preview.box"),
            ChildOf(card),
            Name::new("main preview box"),
        ));
        // The caption row.
        let cap = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    ..default()
                },
                ChildOf(card),
            ))
            .id();
        c.spawn((
            Text::new("Previewing"),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            ChildOf(cap),
        ));
        c.spawn((
            Text::new("Material"),
            theme.text(TextRole::SmallStrong),
            TextColor(theme.color(token::TEXT_PRIMARY)),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            MainPreviewCaption,
            tid("nodes.preview.caption"),
            ChildOf(cap),
        ));
        c.spawn((
            Node {
                flex_grow: 1.0,
                ..default()
            },
            inert(),
            ChildOf(cap),
        ));
        c.spawn((
            Text::new("drag to orbit · wheel to zoom"),
            theme.text(TextRole::Caption),
            TextColor(theme.color(token::TEXT_TERTIARY)),
            inert(),
            ChildOf(cap),
        ));
        // The light of the light nodes' thumbnails and previews.
        let row = c
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(8.0),
                    ..default()
                },
                ChildOf(card),
            ))
            .id();
        c.spawn((
            Text::new("Light direction"),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_SECONDARY)),
            Node {
                width: Val::Px(104.0),
                flex_shrink: 0.0,
                ..default()
            },
            Tooltip::new("Light direction")
                .body("The light the light nodes' thumbnails and the preview are lit by."),
            ChildOf(row),
        ));
        for (kind, id, v) in [
            (LightField::Azimuth, "nodes.preview.light.azimuth", light.x),
            (
                LightField::Elevation,
                "nodes.preview.light.elevation",
                light.y,
            ),
        ] {
            let spec = match kind {
                LightField::Azimuth => NumberSpec::new()
                    .bounded(-180.0, 180.0)
                    .unit("°")
                    .precision(0)
                    .step(1.0)
                    .default_value(51.3)
                    .pillar(Pillar::Graph),
                LightField::Elevation => NumberSpec::new()
                    .bounded(-10.0, 90.0)
                    .unit("°")
                    .precision(0)
                    .step(1.0)
                    .default_value(51.3)
                    .pillar(Pillar::Graph),
            };
            let f = spawn_number_field(&mut c, &theme, row, id, spec, v);
            c.entity(f).try_insert((
                kind,
                Node {
                    flex_grow: 1.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    ..default()
                },
            ));
        }
    }
    q.apply(world);
}

fn target_of(mp: &MaterialPreview, previews: &GraphPreviews) -> Target {
    Target {
        scene: mp.scene,
        light: mp.light,
        background: mp.background,
        pin: previews.sphere_node.clone(),
    }
}

fn prefs_of(t: &Target) -> MainPrefs {
    MainPrefs {
        mesh: Some(t.scene),
        lighting: Some(t.light),
        background: Some(t.background),
        pin: t.pin.clone(),
    }
}

/// The card's queries (a system takes at most 16 parameters).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct CardParts<'w, 's> {
    texts: Query<'w, 's, &'static mut Text, With<MainPreviewCaption>>,
    fields: Query<'w, 's, (&'static LightField, &'static mut NumberField)>,
    nodes: Query<'w, 's, &'static mut Node, Without<MainPreviewBox>>,
}

/// Keeps the card in step: the picture and its chips, the caption, the fields, the on-demand
/// camera, and the saved state in both directions.
#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    nodes_ui: Res<NodesUi>,
    editor: Res<GraphEditor>,
    previews: Res<GraphPreviews>,
    mp: Res<MaterialPreview>,
    theme: Res<PrismTheme>,
    mut st: ResMut<MainPreviewState>,
    boxes: Query<(Entity, &Node), With<MainPreviewBox>>,
    kids: Query<&Children>,
    mut parts: CardParts,
    mut out: MessageWriter<InspectorCommand>,
    mut pv: MessageWriter<PreviewCommand>,
    mut local: Local<(Option<bool>, (u64, u64))>,
) {
    let (shown_sent, last_gen) = &mut *local;
    let CardParts {
        texts,
        fields,
        nodes,
    } = &mut parts;
    let epoch = ui.epoch(Panel::Nodes);
    if st.epoch != epoch {
        st.epoch = epoch;
        st.built = None;
    }
    let shown = ui.open && ui.panel == Panel::Nodes && nodes_ui.canvas_open;
    // The thumbnails' sphere scene exists only while the page shows it.
    let want_sphere = ui.open && ui.panel == Panel::Nodes;
    if *shown_sent != Some(want_sphere) {
        *shown_sent = Some(want_sphere);
        pv.write(PreviewCommand::SetSphere(want_sphere));
    }
    // (Messages, not `ResMut`s: this system holds nothing the canvas's systems read.)
    if mp.on_demand != shown {
        out.write(InspectorCommand::PreviewOnDemand(shown));
    }
    if !shown {
        return;
    }
    // Anything that can change the picture wakes the on-demand camera.
    // (`editor.generation` counts frames, the revision and the compiled text count edits.)
    let gens = (
        editor
            .current()
            .map_or(0, |s| s.revision ^ s.key.unwrap_or(0).rotate_left(7)),
        previews.generation,
    );
    let animated = editor.current().is_some_and(|s| !s.animated.is_empty());
    if *last_gen != gens || animated {
        *last_gen = gens;
        out.write(InspectorCommand::PreviewWake);
    }
    let Some(s) = editor.current() else { return };
    let path = s.path.clone();
    let live = target_of(&mp, &previews);

    // The saved state: applied when a graph first shows, recorded when it changes.
    // The file's choices are read by the previews (once, whenever the graph is open): wait for them.
    if !previews.imported(&path) {
        return;
    }
    match st.applied.clone() {
        Some((p, _)) if p == path => {}
        _ => {
            let m = previews.main(&path);
            let t = Target {
                scene: m.mesh.unwrap_or_default(),
                light: m.lighting.unwrap_or_default(),
                background: m.background.unwrap_or_default(),
                pin: m.pin.clone(),
            };
            out.write(InspectorCommand::PreviewScene(t.scene));
            out.write(InspectorCommand::PreviewLight(t.light));
            out.write(InspectorCommand::PreviewBackground(t.background));
            pv.write(PreviewCommand::PreviewNode {
                node: t.pin.clone().filter(|n| s.graph.node(n).is_some()),
            });
            st.applied = Some((path.clone(), t.clone()));
            st.seen = None;
            st.built = None;
        }
    }
    if let Some((_, target)) = st.applied.clone() {
        if st.seen.is_none() {
            // Waiting for the commands to reach the scene.
            if live.scene == target.scene
                && live.light == target.light
                && live.background == target.background
                && (live.pin == target.pin
                    || target
                        .pin
                        .as_ref()
                        .is_some_and(|n| s.graph.node(n).is_none()))
            {
                st.seen = Some(live.clone());
            }
        } else if st.seen.as_ref() != Some(&live) {
            st.seen = Some(live.clone());
            pv.write(PreviewCommand::SetMain {
                path: path.clone(),
                prefs: prefs_of(&live),
            });
        }
    }

    // The light fields follow the model every frame (prism-az1.79).
    for (kind, mut f) in fields.iter_mut() {
        let v = match kind {
            LightField::Azimuth => previews.light.x,
            LightField::Elevation => previews.light.y,
        };
        if (f.value - v).abs() > 1e-4 {
            f.sync(v);
        }
    }

    // The box: the picture and the chips, rebuilt when what they show changes.
    let camera = (mp.status == PreviewStatus::Showing)
        .then(|| mp.camera())
        .flatten();
    let status = match &mp.status {
        PreviewStatus::Hidden => 0,
        PreviewStatus::Showing => 1,
        PreviewStatus::Unsupported(_) => 2,
    };
    let caption = match (&previews.sphere_node, previews.sphere_error()) {
        (Some(n), None) => format!("node `{n}`"),
        (Some(n), Some(e)) => format!("node `{n}` has no picture: {e}"),
        (None, _) => "Material".to_string(),
    };
    for mut t in texts.iter_mut() {
        if t.0 != caption {
            t.0.clone_from(&caption);
        }
    }
    let key = BoxKey {
        camera,
        status,
        target: live.clone(),
        size: st.size,
        path: Some(path.clone()),
        caption: previews.sphere_node.clone().unwrap_or_default(),
    };
    if st.built.as_ref() != Some(&key) {
        st.built = Some(key);
        let Ok((box_e, node)) = boxes.single() else {
            st.built = None;
            return;
        };
        let _ = node;
        if let Ok(k) = kids.get(box_e) {
            for e in k.iter() {
                commands.entity(e).despawn();
            }
        }
        if let Ok(mut n) = nodes.get_mut(box_e) {
            n.width = Val::Px(st.size.px());
            n.height = Val::Px(st.size.px());
        } else {
            commands.entity(box_e).insert(Node {
                width: Val::Px(st.size.px()),
                height: Val::Px(st.size.px()),
                flex_shrink: 0.0,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                overflow: Overflow::clip(),
                ..default()
            });
        }
        match (camera, status) {
            (Some(camera), _) => {
                commands.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        top: Val::Px(0.0),
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ViewportNode::new(camera),
                    PreviewNode,
                    tid("nodes.preview.viewport"),
                    Name::new("prism_inspector: main preview viewport"),
                    ChildOf(box_e),
                ));
                glass_chip(
                    &mut commands,
                    &theme,
                    box_e,
                    GlassChip::Mesh,
                    "nodes.preview.mesh",
                    mesh_icon(live.scene),
                    Some(live.scene.label()),
                    (Some(8.0), None, None, Some(8.0)),
                    Tooltip::new("Preview mesh").body("Drag the preview to orbit."),
                );
                glass_chip(
                    &mut commands,
                    &theme,
                    box_e,
                    GlassChip::Light,
                    "nodes.preview.lighting",
                    Icon::Bolt,
                    Some(live.light.label()),
                    (Some(8.0), None, None, Some(96.0)),
                    Tooltip::new("Preview light").body("Studio, Sun, Rim or Flat."),
                );
                glass_chip(
                    &mut commands,
                    &theme,
                    box_e,
                    GlassChip::Size,
                    "nodes.preview.size",
                    Icon::Maximize,
                    Some(st.size.letter()),
                    (Some(8.0), Some(8.0), None, None),
                    Tooltip::new("Preview size").body("Small, medium or large."),
                );
                glass_chip(
                    &mut commands,
                    &theme,
                    box_e,
                    GlassChip::Background,
                    "nodes.preview.background",
                    Icon::Frame,
                    Some(live.background.label()),
                    (None, Some(8.0), Some(8.0), None),
                    Tooltip::new("Background").body("Dark, light, checker or gradient."),
                );
                if live.pin.is_some() {
                    let b = glass_chip(
                        &mut commands,
                        &theme,
                        box_e,
                        GlassChip::Expand,
                        "nodes.preview.clear",
                        Icon::Close,
                        Some("Show material"),
                        (None, None, Some(8.0), Some(8.0)),
                        Tooltip::new("Show the material").body("Stops previewing the pinned node."),
                    );
                    commands.entity(b).remove::<GlassChip>().insert(ClearPin);
                }
            }
            (None, 2) => {
                // Not previewable: a still tile with the reason in the caption.
                commands
                    .spawn((
                        Node {
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        ChildOf(box_e),
                    ))
                    .with_child((
                        Text::new(Icon::EyeOff.glyph().to_string()),
                        theme.icon(24.0),
                        crate::fonts::ICON_LINE_HEIGHT,
                        TextColor(theme.color(token::TEXT_DISABLED)),
                    ));
            }
            _ => {
                spawn_skeleton(
                    &mut commands,
                    &theme,
                    box_e,
                    "nodes.preview.skeleton",
                    Val::Percent(100.0),
                    st.size.px(),
                );
            }
        }
    }
    let _ = graph_title;
}

/// A resize is a change (prism-az1.101). The viewport node resizes the picture's image whenever its
/// layout changes (`update_viewport_render_target_size`: the size chip, the zone, the window, the
/// scale), and a resized image is empty until the camera draws into it again; the camera of a
/// render-on-demand preview was asleep, so the picture stayed black until a click woke it. A new
/// viewport node counts too: it is a changed layout.
pub(crate) fn wake_on_resize(
    resized: Query<
        (),
        (
            With<PreviewNode>,
            Or<(Changed<ComputedNode>, Changed<ViewportNode>)>,
        ),
    >,
    mp: Res<MaterialPreview>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if mp.on_demand && !resized.is_empty() {
        out.write(InspectorCommand::PreviewWake);
    }
}

/// The light fields send the command.
fn on_light(
    ev: On<ValueChange<f32>>,
    fields: Query<&LightField>,
    previews: Res<GraphPreviews>,
    mut out: MessageWriter<PreviewCommand>,
) {
    let Ok(kind) = fields.get(ev.source) else {
        return;
    };
    let l = previews.light;
    out.write(match kind {
        LightField::Azimuth => PreviewCommand::SetLight {
            azimuth: ev.value,
            elevation: l.y,
        },
        LightField::Elevation => PreviewCommand::SetLight {
            azimuth: l.x,
            elevation: ev.value,
        },
    });
}

/// The wheel over the picture dollies the camera.
fn on_dolly(
    ev: On<bevy::picking::events::PointerScroll>,
    nodes: Query<(), With<PreviewNode>>,
    mp: Res<MaterialPreview>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if !nodes.contains(ev.entity) {
        return;
    }
    let step = match ev.unit {
        bevy::input::mouse::MouseScrollUnit::Line => 0.18,
        bevy::input::mouse::MouseScrollUnit::Pixel => 0.01,
    };
    let d = (mp.distance - ev.y * step).clamp(DISTANCE_RANGE.0, DISTANCE_RANGE.1);
    out.write(InspectorCommand::PreviewDolly(d));
}

/// The clear button.
fn on_clear(
    ev: On<bevy::picking::events::PointerClick>,
    buttons: Query<(), With<ClearPin>>,
    mut out: MessageWriter<PreviewCommand>,
) {
    if buttons.contains(ev.entity) {
        out.write(PreviewCommand::PreviewNode { node: None });
    }
}

pub(crate) fn build_observers(app: &mut App) {
    app.add_observer(on_light)
        .add_observer(on_dolly)
        .add_observer(on_clear);
}

#[allow(unused)]
fn _epoch(st: &MainPreviewState) -> u32 {
    st.epoch
}
