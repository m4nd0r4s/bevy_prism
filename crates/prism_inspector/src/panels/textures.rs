//! Textures panel: the live `Image`s (size, format, users) and, for the selected one, the
//! viewer (channels, mip, exposure) and the value under the cursor (`InspectorCommand::ReadTexel`,
//! from the CPU copy; GPU-only textures show "GPU only").

use bevy::picking::events::PointerMove;
use bevy::prelude::*;
use bevy::ui::{Checked, ComputedNode, UiGlobalTransform};
use bevy::ui_widgets::ValueChange;
use prism_gpu::TextureFormat;
use prism_inspector_core::{Inspector, InspectorCommand, InspectorModel, TextureEntry};

use super::{InspectorUi, Panel, clear, fill_list, kv};
use crate::widgets::controls::{checkbox, number, slider};
use crate::widgets::style::{InspectorFonts, TextStyle, row, text};
use crate::widgets::texture_view::{TextureView, spawn_texture_view, texel_at};
use crate::widgets::{VirtualTable, VirtualTableData};

/// The text of the value under the cursor.
#[derive(Component)]
pub struct TexelText;

/// A viewer control (`0..4` channels, `4` mip, `5` exposure).
#[derive(Component, Clone, Copy)]
pub struct ViewControl(pub usize);

/// Formats the viewer samples (2D, filterable, `texture_2d<f32>`).
pub fn viewable(t: &TextureEntry) -> bool {
    use TextureFormat as F;
    let ok = [
        F::Rgba8Unorm,
        F::Rgba8UnormSrgb,
        F::Bgra8Unorm,
        F::Bgra8UnormSrgb,
        F::Rgba16Float,
        F::R8Unorm,
        F::Rg8Unorm,
    ]
    .iter()
    .any(|f| format!("{f:?}") == t.format);
    ok && t.size.z == 1
}

/// The texture shown when nothing was selected: the first viewable one that is not a font atlas
/// (the atlas is almost all transparent: in the viewer it becomes a checkerboard with glyphs in a
/// corner), then any viewable one, then the first.
pub fn default_texture(textures: &[TextureEntry]) -> Option<AssetId<Image>> {
    textures
        .iter()
        .find(|t| viewable(t) && !t.font_atlas)
        .or_else(|| textures.iter().find(|t| viewable(t)))
        .or(textures.first())
        .map(|t| t.id)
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
    mut built: Local<Option<AssetId<Image>>>,
) {
    let (Some(list), Some(detail)) = (ui.list(Panel::Textures), ui.details(Panel::Textures)) else {
        return;
    };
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
        *built = Some(t.id);
        return;
    }
    if let (Ok(mut txt), Some(v)) = (texel.single_mut(), inspector.texel())
        && v.image == t.id
    {
        let s = match v.value {
            Some(c) => format!(
                "({}, {}) = {:.4} {:.4} {:.4} {:.4}",
                v.pos.x, v.pos.y, c.red, c.green, c.blue, c.alpha
            ),
            None => format!("({}, {}) = GPU only (no CPU copy)", v.pos.x, v.pos.y),
        };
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
                " · CPU"
            } else {
                " · GPU only"
            },
            if t.gpu_written {
                " · written on the GPU"
            } else {
                ""
            }
        ),
    );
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
    let Some(handle) = handle.filter(|_| viewable(t)) else {
        commands.spawn((
            text(
                fonts,
                "(no viewer for this format/dimension: filterable 2D only)",
                TextStyle::Dim,
            ),
            ChildOf(parent),
        ));
        return;
    };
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
    let view = spawn_texture_view(commands, parent, TextureView::new(handle), w, h);
    commands.entity(view).observe(on_hover);
    commands.spawn((
        text(fonts, "(hover over the image)", TextStyle::Mono),
        TexelText,
        ChildOf(parent),
    ));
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
        layer: 0,
    });
}

pub(crate) fn build(_app: &mut App) {}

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
            consumers: Vec::new(),
        }
    }

    /// As in `grass`: 3D LUTs, font atlas pages and a 2D target. The default choice skips
    /// the 3D one (no viewer) and the atlas (almost all transparent).
    #[test]
    fn default_texture_skips_3d_and_font_atlases() {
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
        // Only the atlas: the atlas itself (it is viewable).
        assert_eq!(
            default_texture(&[lut.clone(), atlas.clone()]),
            Some(atlas.id)
        );
        // Nothing viewable: the first one.
        assert_eq!(default_texture(std::slice::from_ref(&lut)), Some(lut.id));
        assert_eq!(default_texture(&[]), None);
    }
}
