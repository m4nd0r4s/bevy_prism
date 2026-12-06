//! Textures panel: the live `Image`s (size, format, users) and, for the selected one, the
//! viewer (channels, mip, exposure; a layer or slice for arrays and 3D) and the value under the
//! cursor (`InspectorCommand::ReadTexel`: the CPU copy when it is valid, otherwise a one-texel GPU
//! readback, prism-0cz.24). Formats with no viewer (integer, depth, cube maps) have the manual
//! readout row (x, y, layer, mip + Read).

use bevy::picking::events::PointerMove;
use bevy::prelude::*;
use bevy::ui::{Checked, ComputedNode, UiGlobalTransform};
use bevy::ui_widgets::{Activate, ValueChange};
use prism_inspector_core::{
    Inspector, InspectorCommand, InspectorModel, SampleKind, TextureEntry, ViewDimension,
};

use super::{InspectorUi, Panel, clear, fill_list, kv};
use crate::widgets::controls::{button, checkbox, number, slider};
use crate::widgets::style::{InspectorFonts, TextStyle, row, text};
use crate::widgets::texture_view::{TextureView, ViewKind, spawn_texture_view, texel_at};
use crate::widgets::{VirtualTable, VirtualTableData};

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

#[allow(clippy::too_many_arguments)]
pub(crate) fn update(
    mut commands: Commands,
    mut ui: ResMut<InspectorUi>,
    model: Res<InspectorModel>,
    fonts: Res<InspectorFonts>,
    mut images: ResMut<Assets<Image>>,
    mut tables: Query<(&mut VirtualTable, &mut VirtualTableData)>,
    children: Query<&Children>,
    mut texel: Query<&mut Text, With<TexelText>>,
    inspector: Inspector,
    mut probe: ResMut<ProbePos>,
    mut built: Local<Option<AssetId<Image>>>,
    mut epoch: Local<u32>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Textures), ui.details(Panel::Textures)) else {
        return;
    };
    if ui.rebuilt(Panel::Textures, &mut epoch) {
        *built = None;
    }
    let rows = model
        .textures
        .iter()
        .map(|t| {
            vec![
                if t.font_atlas {
                    format!("{} (font)", t.name)
                } else {
                    t.name.clone()
                },
                if t.size.z > 1 {
                    format!("{}×{}×{}", t.size.x, t.size.y, t.size.z)
                } else {
                    format!("{}×{}", t.size.x, t.size.y)
                },
                t.format.clone(),
            ]
        })
        .collect();
    fill_list(&mut tables, list, rows);
    if ui
        .texture
        .is_none_or(|id| !model.textures.iter().any(|t| t.id == id))
    {
        ui.texture = default_texture(&model.textures);
    }
    let Some(t) = ui
        .texture
        .and_then(|id| model.textures.iter().find(|t| t.id == id))
    else {
        return;
    };
    if *built != Some(t.id) {
        clear(&mut commands, &children, detail);
        let handle = images.get_strong_handle(t.id);
        build_detail(&mut commands, &fonts, detail, t, handle);
        *probe = ProbePos::default();
        *built = Some(t.id);
        return;
    }
    if let (Ok(mut txt), Some(v)) = (texel.single_mut(), inspector.texel())
        && v.image == t.id
    {
        let s = v.describe();
        if txt.0 != s {
            txt.0 = s;
        }
    }
}

fn build_detail(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    t: &TextureEntry,
    handle: Option<Handle<Image>>,
) {
    commands.spawn((
        text(fonts, t.name.clone(), TextStyle::Header),
        ChildOf(parent),
    ));
    kv(
        commands,
        fonts,
        parent,
        "format",
        format!(
            "{} · {} mip(s){}{}",
            t.format,
            t.mips,
            if t.cpu_data {
                " · CPU copy"
            } else {
                " · read from the GPU"
            },
            if t.gpu_written {
                " · written on the GPU"
            } else {
                ""
            }
        ),
    );
    kv(commands, fonts, parent, "view", view_text(t));
    if !t.consumers.is_empty() {
        kv(commands, fonts, parent, "used by", t.consumers.join(", "));
    }
    if t.font_atlas {
        kv(
            commands,
            fonts,
            parent,
            "font atlas",
            "white glyphs in alpha, the rest transparent (uncheck A to see opaque RGB)",
        );
    }
    match (viewer_kind(t), handle) {
        (Some(kind), Some(handle)) => build_viewer(commands, fonts, parent, t, kind, handle),
        _ => {
            commands.spawn((
                text(
                    fonts,
                    format!(
                        "(no viewer: {}; the readout below still works)",
                        no_viewer_reason(t)
                    ),
                    TextStyle::Dim,
                ),
                ChildOf(parent),
            ));
        }
    }
    build_probe_row(commands, fonts, parent, t);
    commands.spawn((
        text(
            fonts,
            "(hover over the image or press Read)",
            TextStyle::Mono,
        ),
        TexelText,
        ChildOf(parent),
    ));
}

/// The "view" line: dimension, layers and how the viewer draws it.
fn view_text(t: &TextureEntry) -> String {
    let dim = match t.view {
        ViewDimension::D1 => "1D".to_string(),
        ViewDimension::D2 => "2D".to_string(),
        ViewDimension::D2Array => format!("2D array ({} layers)", t.size.z),
        ViewDimension::D3 => format!("3D ({} slices)", t.size.z),
        ViewDimension::Cube => "cube".to_string(),
        ViewDimension::CubeArray => "cube array".to_string(),
    };
    let sample = match t.sample {
        SampleKind::FilterableFloat => "float, filterable",
        SampleKind::UnfilterableFloat => "float, not filterable (textureLoad)",
        SampleKind::Uint => "unsigned integer",
        SampleKind::Sint => "signed integer",
        SampleKind::Depth => "depth",
        SampleKind::Other => "compressed or planar",
    };
    format!("{dim} · {sample}")
}

/// Channels, mip, exposure, layer/slice and the image.
fn build_viewer(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    t: &TextureEntry,
    kind: ViewKind,
    handle: Handle<Image>,
) {
    let controls = commands.spawn((row(6.0), ChildOf(parent))).id();
    for (i, ch) in ["R", "G", "B", "A"].iter().enumerate() {
        checkbox(commands, controls, ch, true)
            .insert(ViewControl(i))
            .observe(on_channel);
    }
    commands.spawn((text(fonts, "mip", TextStyle::Dim), ChildOf(controls)));
    number(commands, controls, 0.0)
        .insert(ViewControl(4))
        .observe(on_mip);
    if matches!(kind, ViewKind::Array | ViewKind::Volume) {
        let label = if kind == ViewKind::Array {
            "layer"
        } else {
            "slice"
        };
        commands.spawn((text(fonts, label, TextStyle::Dim), ChildOf(controls)));
        number(commands, controls, 0.0)
            .insert(ViewControl(6))
            .observe(on_layer);
    }
    let exp = commands.spawn((row(6.0), ChildOf(parent))).id();
    commands.spawn((text(fonts, "exposure (EV)", TextStyle::Dim), ChildOf(exp)));
    slider(commands, exp, -8.0, 8.0, 0.0)
        .insert(ViewControl(5))
        .observe(on_exposure);
    let aspect = t.size.y as f32 / t.size.x.max(1) as f32;
    let (w, h) = if aspect > 0.75 {
        (330.0 / aspect, 330.0)
    } else {
        (440.0, 440.0 * aspect)
    };
    let view = TextureView::new(handle).with_kind(kind, t.channels);
    let view = spawn_texture_view(commands, parent, view, w, h);
    commands.entity(view).observe(on_hover);
}

/// The manual readout: x, y, layer (or slice), mip and a Read button.
fn build_probe_row(
    commands: &mut Commands,
    fonts: &InspectorFonts,
    parent: Entity,
    t: &TextureEntry,
) {
    let r = commands
        .spawn((
            Node {
                flex_wrap: FlexWrap::Wrap,
                row_gap: Val::Px(4.0),
                ..row(6.0)
            },
            ChildOf(parent),
        ))
        .id();
    commands.spawn((text(fonts, "texel", TextStyle::Dim), ChildOf(r)));
    let mut labels = vec![("x", 0), ("y", 1)];
    if t.size.z > 1 {
        labels.push((
            if t.view == ViewDimension::D3 {
                "slice"
            } else {
                "layer"
            },
            2,
        ));
    }
    labels.push(("mip", 3));
    for (label, i) in labels {
        commands.spawn((text(fonts, label, TextStyle::Dim), ChildOf(r)));
        number(commands, r, 0.0)
            .insert(ProbeField(i))
            .observe(on_probe_field);
    }
    button(commands, r, "Read", false)
        .insert(ProbeButton)
        .observe(on_probe_read);
}

fn on_probe_field(ev: On<ValueChange<f32>>, fields: Query<&ProbeField>, mut pos: ResMut<ProbePos>) {
    if let Ok(f) = fields.get(ev.source) {
        pos.v[f.0.min(3)] = ev.value.max(0.0) as u32;
    }
}

fn on_probe_read(
    _: On<Activate>,
    ui: Res<InspectorUi>,
    pos: Res<ProbePos>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if let Some(image) = ui.texture {
        out.write(InspectorCommand::ReadTexel {
            image,
            pos: UVec2::new(pos.v[0], pos.v[1]),
            mip: pos.v[3],
            layer: pos.v[2],
        });
    }
}

fn on_channel(
    ev: On<ValueChange<bool>>,
    controls: Query<&ViewControl>,
    mut q: Query<&mut TextureView>,
    mut commands: Commands,
) {
    let Ok(c) = controls.get(ev.source) else {
        return;
    };
    if ev.value {
        commands.entity(ev.source).insert(Checked);
    } else {
        commands.entity(ev.source).remove::<Checked>();
    }
    for mut v in &mut q {
        v.channels[c.0.min(3)] = ev.value;
    }
}

fn on_mip(ev: On<ValueChange<f32>>, mut q: Query<&mut TextureView>) {
    for mut v in &mut q {
        v.mip = ev.value.max(0.0) as u32;
    }
}

fn on_layer(ev: On<ValueChange<f32>>, mut q: Query<&mut TextureView>) {
    for mut v in &mut q {
        v.layer = ev.value.max(0.0) as u32;
    }
}

fn on_exposure(ev: On<ValueChange<f32>>, mut q: Query<&mut TextureView>, mut commands: Commands) {
    commands
        .entity(ev.source)
        .insert(bevy::ui_widgets::SliderValue(ev.value));
    for mut v in &mut q {
        v.exposure = ev.value;
    }
}

/// Cursor over the viewer: requests the texel (position relative to the node, in physical pixels).
fn on_hover(
    ev: On<PointerMove>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform, &TextureView)>,
    images: Res<Assets<Image>>,
    mut out: MessageWriter<InspectorCommand>,
) {
    let Ok((node, tf, view)) = nodes.get(ev.entity) else {
        return;
    };
    let Some(img) = images.get(&view.image) else {
        return;
    };
    let physical = ev.pointer.position / node.inverse_scale_factor();
    let Some(local) = tf.try_inverse().map(|inv| inv.transform_point2(physical)) else {
        return;
    };
    let rel = local / node.size() + Vec2::splat(0.5);
    out.write(InspectorCommand::ReadTexel {
        image: view.image.id(),
        pos: texel_at(img, rel, view.mip),
        mip: view.mip,
        layer: view.layer,
    });
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<ProbePos>();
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
}
