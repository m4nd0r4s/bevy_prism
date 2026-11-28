//! `texture_view`: shows a 2D texture in a `UiMaterial` with channels, mip (`textureSampleLevel`)
//! and exposure; the value under the cursor comes from `InspectorCommand::ReadTexel` (in core).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

#[derive(Clone, Copy, Debug, ShaderType)]
struct ViewParams {
    channels: Vec4,
    settings: Vec4,
}

/// The viewer material.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct TextureViewMaterial {
    #[uniform(0)]
    params: ViewParams,
    #[texture(1)]
    #[sampler(2)]
    image: Handle<Image>,
}

impl UiMaterial for TextureViewMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/texture_view.wesl".into()
    }
}

/// The viewer (node component). Change the fields and the material follows.
#[derive(Component, Clone, Debug)]
pub struct TextureView {
    /// The image (2D).
    pub image: Handle<Image>,
    /// Channels (r, g, b, a).
    pub channels: [bool; 4],
    /// Mip.
    pub mip: u32,
    /// Exposure in EV (0 = as is).
    pub exposure: f32,
    /// Shows alpha in gray.
    pub alpha_only: bool,
}

impl TextureView {
    /// Viewer of `image` with all channels, mip 0, exposure 0.
    pub fn new(image: Handle<Image>) -> Self {
        Self {
            image,
            channels: [true; 4],
            mip: 0,
            exposure: 0.0,
            alpha_only: false,
        }
    }

    fn params(&self) -> ViewParams {
        let f = |b: bool| if b { 1.0 } else { 0.0 };
        ViewParams {
            channels: Vec4::new(
                f(self.channels[0]),
                f(self.channels[1]),
                f(self.channels[2]),
                f(self.channels[3]),
            ),
            settings: Vec4::new(self.mip as f32, self.exposure, f(self.alpha_only), 1.0),
        }
    }
}

/// Spawns a `w`×`h` px viewer as a child of `parent`.
pub fn spawn_texture_view(
    commands: &mut Commands,
    parent: Entity,
    view: TextureView,
    w: f32,
    h: f32,
) -> Entity {
    commands
        .spawn((
            view,
            Node {
                width: Val::Px(w),
                height: Val::Px(h),
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

/// Texture pixel under a position relative to the node (`rel` in 0..1).
pub fn texel_at(image: &Image, rel: Vec2, mip: u32) -> UVec2 {
    let w = (image.width() >> mip).max(1);
    let h = (image.height() >> mip).max(1);
    UVec2::new(
        ((rel.x.clamp(0.0, 0.9999)) * w as f32) as u32,
        ((rel.y.clamp(0.0, 0.9999)) * h as f32) as u32,
    )
}

/// Creates/updates the material of each changed [`TextureView`].
pub(crate) fn sync_texture_views(
    mut commands: Commands,
    views: Query<
        (
            Entity,
            &TextureView,
            Option<&MaterialNode<TextureViewMaterial>>,
        ),
        Changed<TextureView>,
    >,
    mut materials: ResMut<Assets<TextureViewMaterial>>,
) {
    for (e, v, node) in &views {
        let params = v.params();
        if let Some(n) = node
            && let Some(mut m) = materials.get_mut(&n.0)
        {
            m.params = params;
            m.image = v.image.clone();
            continue;
        }
        let h = materials.add(TextureViewMaterial {
            params,
            image: v.image.clone(),
        });
        commands.entity(e).insert(MaterialNode(h));
    }
}
