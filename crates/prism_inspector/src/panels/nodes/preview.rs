//! The Nodes tab's **Preview** section (session G7, proposal §4.2): the material's sphere (the
//! Materials panel's preview scene and camera, reused: it stays inactive whenever it is hidden),
//! "Preview this node", the global switch of the thumbnails, their size, the rotatable light, and
//! the line that says why a graph has no thumbnails.
//!
//! The tab only sends [`PreviewCommand`]s and reads [`GraphPreviews`] (in `prism_inspector_core`);
//! the canvas draws the thumbnails themselves (`widgets::node_canvas`).

use bevy::feathers::tokens;
use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui::widget::ViewportNode;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_inspector_core::graph::{
    GraphEditor, GraphPreviews, PreviewCommand, ThumbSize, ThumbStatus,
};
use prism_inspector_core::{MaterialPreview, PreviewStatus};

use super::NodesSections;
use super::tools::{NodesTools, section_head};
use crate::panels::{InspectorUi, Panel};
use crate::widgets::controls::{button, checkbox, slider};
use crate::widgets::style::{InspectorFonts, TextStyle, border, row, text};

/// Side of the material sphere (logical px).
pub const SPHERE_PX: f32 = 200.0;

/// The "Thumbnails" checkbox (the global switch).
#[derive(Component)]
pub struct ThumbsCheckbox;

/// The caption of the button that sets the default thumbnail size.
#[derive(Component)]
pub struct SizeButtonText;

/// The line that says whether the thumbnails work, and why not.
#[derive(Component)]
pub struct PreviewStatusText;

/// The line that says what the sphere shows.
#[derive(Component)]
pub struct SphereText;

/// The part of the section that folds away, and the place its header (with the fold button) is.
#[derive(Component)]
pub struct PreviewBody;

/// Where the section's title and fold button are built.
#[derive(Component)]
pub struct PreviewHead;

/// The sphere's `ViewportNode`.
#[derive(Component)]
pub struct SphereViewport;

/// What the sphere was built for.
#[derive(Default)]
pub(crate) struct Built {
    /// The preview camera the sphere's viewport shows.
    camera: Option<Entity>,
    /// The graph the section was built for.
    path: Option<String>,
    /// The fold state the header was built for.
    fold: Option<bool>,
}

/// Builds the section's static widgets (once, with the tab).
pub(crate) fn attach(world: &mut World, sections: NodesSections) {
    let fonts = world.resource::<InspectorFonts>().clone();
    let (azimuth, elevation, enabled) = {
        let p = world.resource::<GraphPreviews>();
        (p.light.x, p.light.y, p.enabled)
    };
    let mut q = bevy::ecs::world::CommandQueue::default();
    {
        let mut c = Commands::new(&mut q, world);
        let head = c
            .spawn((PreviewHead, Node::default(), ChildOf(sections.preview)))
            .id();
        let _ = head;
        let parent = c
            .spawn((
                PreviewBody,
                Node {
                    ..crate::widgets::style::column(4.0)
                },
                ChildOf(sections.preview),
            ))
            .id();
        let bar = c
            .spawn((
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    row_gap: Val::Px(4.0),
                    align_items: AlignItems::Center,
                    ..row(6.0)
                },
                ChildOf(parent),
            ))
            .id();
        checkbox(&mut c, bar, "Thumbnails on the nodes", enabled)
            .insert(ThumbsCheckbox)
            .observe(
                |ev: On<ValueChange<bool>>, mut out: MessageWriter<PreviewCommand>| {
                    out.write(PreviewCommand::SetEnabled(ev.value));
                },
            );
        let size = button(&mut c, bar, "Size: small", false)
            .observe(
                |_: On<Activate>,
                 previews: Res<GraphPreviews>,
                 mut out: MessageWriter<PreviewCommand>| {
                    out.write(PreviewCommand::SetDefaultSize(
                        previews.default_size.toggled(),
                    ));
                },
            )
            .id();
        let _ = size;
        c.spawn((
            text(&fonts, "", TextStyle::MonoDim),
            PreviewStatusText,
            ChildOf(parent),
        ));
        // The light of the light nodes' previews.
        let light = c
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    ..row(6.0)
                },
                ChildOf(parent),
            ))
            .id();
        c.spawn((
            Node {
                width: Val::Px(112.0),
                ..default()
            },
            text(&fonts, "Light direction", TextStyle::Normal),
            ChildOf(light),
        ));
        for (label, min, max, value, az) in [
            ("azimuth", -180.0, 180.0, azimuth, true),
            ("elevation", -10.0, 90.0, elevation, false),
        ] {
            c.spawn((text(&fonts, label, TextStyle::Dim), ChildOf(light)));
            slider(&mut c, light, min, max, value).observe(
                move |ev: On<ValueChange<f32>>,
                      previews: Res<GraphPreviews>,
                      mut out: MessageWriter<PreviewCommand>| {
                    let l = previews.light;
                    out.write(PreviewCommand::SetLight {
                        azimuth: if az { ev.value } else { l.x },
                        elevation: if az { l.y } else { ev.value },
                    });
                },
            );
        }
        // "Preview this node".
        let nb = c
            .spawn((
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    row_gap: Val::Px(4.0),
                    ..row(6.0)
                },
                ChildOf(parent),
            ))
            .id();
        button(&mut c, nb, "Preview selected node", true).observe(
            |_: On<Activate>, editor: Res<GraphEditor>, mut out: MessageWriter<PreviewCommand>| {
                if let Some(s) = editor.current()
                    && s.selection.nodes.len() == 1
                    && let Some(id) = s.selection.nodes.iter().next()
                {
                    out.write(PreviewCommand::PreviewNode {
                        node: Some(id.clone()),
                    });
                }
            },
        );
        button(&mut c, nb, "Clear", false).observe(
            |_: On<Activate>, mut out: MessageWriter<PreviewCommand>| {
                out.write(PreviewCommand::PreviewNode { node: None });
            },
        );
        c.spawn((
            text(&fonts, "", TextStyle::Dim),
            SphereText,
            ChildOf(parent),
        ));
    }
    q.apply(world);
}

/// The queries the section reads and writes (a bundle: a system takes 16 parameters at most).
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct Parts<'w, 's> {
    sections: Query<'w, 's, &'static NodesSections>,
    viewports: Query<'w, 's, Entity, With<SphereViewport>>,
    heads: Query<'w, 's, Entity, With<PreviewHead>>,
    bodies: Query<'w, 's, (Entity, &'static mut Node), With<PreviewBody>>,
    kids: Query<'w, 's, &'static Children>,
    checkbox: Query<'w, 's, (Entity, Has<Checked>), With<ThumbsCheckbox>>,
    labels: Query<'w, 's, (Entity, &'static Children), With<bevy::ui_widgets::Button>>,
}

/// Keeps the section in step: the texts, the checkbox, and the sphere's viewport. The material the
/// sphere shows is sent by `materials::preview_sync` (the Materials panel's scene is shared).
#[allow(clippy::too_many_arguments)]
pub(crate) fn update_preview(
    mut commands: Commands,
    ui: Res<InspectorUi>,
    previews: Res<GraphPreviews>,
    editor: Res<GraphEditor>,
    material_preview: Res<MaterialPreview>,
    mut parts: Parts,
    tools: Res<NodesTools>,
    fonts: Res<InspectorFonts>,
    mut texts: ParamSet<(
        Query<&mut Text, With<PreviewStatusText>>,
        Query<&mut Text, With<SphereText>>,
        Query<&mut Text>,
    )>,
    mut built: Local<Built>,
    mut sent_sphere: Local<Option<bool>>,
    mut epoch: Local<u32>,
    mut out: MessageWriter<PreviewCommand>,
) {
    let shown = ui.open && ui.panel == Panel::Nodes;
    if *sent_sphere != Some(shown) {
        *sent_sphere = Some(shown);
        out.write(PreviewCommand::SetSphere(shown));
    }
    if !shown {
        return;
    }
    let Some(detail) = ui.details(Panel::Nodes) else {
        return;
    };
    if ui.rebuilt(Panel::Nodes, &mut epoch) {
        *built = Built::default();
    }
    let Ok(sec) = parts.sections.get(detail) else {
        return;
    };
    // The fold: the body hides, the header is built again with the right caption.
    let fold = tools.collapsed.contains("preview");
    for (_, mut n) in &mut parts.bodies {
        let want = if fold { Display::None } else { Display::Flex };
        if n.display != want {
            n.display = want;
        }
    }
    if built.fold != Some(fold) {
        built.fold = Some(fold);
        for h in &parts.heads {
            crate::panels::clear(&mut commands, &parts.kids, h);
            section_head(&mut commands, &fonts, h, "preview", "Preview", fold);
        }
    }
    for (e, checked) in &parts.checkbox {
        if checked != previews.enabled {
            if previews.enabled {
                commands.entity(e).insert(Checked);
            } else {
                commands.entity(e).remove::<Checked>();
            }
        }
    }
    // The size button's caption (the button is a Feathers button: its caption is a text child).
    let size = match previews.default_size {
        ThumbSize::Small => "Size: small",
        ThumbSize::Large => "Size: large",
    };
    let kids: Vec<Entity> = parts.labels.iter().flat_map(|(_, k)| k.iter()).collect();
    let mut captions = texts.p2();
    for k in kids {
        if let Ok(mut t) = captions.get_mut(k)
            && t.0.starts_with("Size: ")
            && t.0 != size
        {
            t.0 = size.into();
        }
    }
    let status = match previews.status() {
        ThumbStatus::Off => "thumbnails: off (open the canvas)".to_string(),
        ThumbStatus::On => format!(
            "thumbnails: {} tiles (cap {}), {} compiles, {} draws",
            previews.tiles().len(),
            previews.cap,
            previews.stats.compiles,
            previews.stats.draws
        ),
        ThumbStatus::Unsupported(why) => format!("thumbnails: {why}"),
        ThumbStatus::Error(e) => {
            format!("thumbnails: the graph has errors ({e}); the last good ones stay")
        }
    };
    if let Ok(mut t) = texts.p0().single_mut()
        && t.0 != status
    {
        t.0 = status;
    }
    let sphere = match (&previews.sphere_node, previews.sphere_error()) {
        (Some(n), None) => {
            format!("The sphere shows the value of node `{n}`. Clear it to see the material.")
        }
        (Some(n), Some(e)) => format!("Node `{n}` has no preview: {e}"),
        (None, _) => "The sphere shows the material.".to_string(),
    };
    if let Ok(mut t) = texts.p1().single_mut()
        && t.0 != sphere
    {
        t.0 = sphere;
    }
    // The sphere's viewport: the preview camera, once the scene exists and shows something.
    let path = editor.current().map(|s| s.path.clone());
    let camera = (material_preview.status == PreviewStatus::Showing)
        .then(|| material_preview.camera())
        .flatten();
    if built.camera != camera || built.path != path {
        built.camera = camera;
        built.path = path;
        for e in &parts.viewports {
            commands.entity(e).despawn();
        }
        if let Some(camera) = camera {
            commands.spawn((
                Node {
                    width: Val::Px(SPHERE_PX),
                    height: Val::Px(SPHERE_PX),
                    border: UiRect::all(Val::Px(1.0)),
                    ..default()
                },
                ViewportNode::new(camera),
                border(tokens::FOCUS_RING),
                SphereViewport,
                Name::new("prism_inspector: nodes material preview"),
                ChildOf(parts.bodies.iter().next().map_or(sec.preview, |b| b.0)),
            ));
        }
    }
}
