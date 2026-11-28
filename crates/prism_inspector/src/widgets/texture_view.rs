//! `texture_view`: mostra uma textura 2D num `UiMaterial` com canais, mip (`textureSampleLevel`)
//! e exposição; o valor sob o cursor vem do `InspectorCommand::ReadTexel` (do core).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

#[derive(Clone, Copy, Debug, ShaderType)]
struct ViewParams {
    channels: Vec4,
    settings: Vec4,
}

/// O material do visualizador.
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

/// O visualizador (componente do nó). Mude os campos e o material acompanha.
#[derive(Component, Clone, Debug)]
pub struct TextureView {
    /// A imagem (2D).
    pub image: Handle<Image>,
    /// Canais (r, g, b, a).
    pub channels: [bool; 4],
    /// Mip.
    pub mip: u32,
    /// Exposição em EV (0 = como está).
    pub exposure: f32,
    /// Mostra o alfa em cinza.
    pub alpha_only: bool,
}

impl TextureView {
    /// Visualizador de `image` com todos os canais, mip 0, exposição 0.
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

/// Spawna um visualizador `w`×`h` px como filho de `parent`.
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

/// Pixel da textura sob uma posição relativa ao nó (`rel` em 0..1).
pub fn texel_at(image: &Image, rel: Vec2, mip: u32) -> UVec2 {
    let w = (image.width() >> mip).max(1);
    let h = (image.height() >> mip).max(1);
    UVec2::new(
        ((rel.x.clamp(0.0, 0.9999)) * w as f32) as u32,
        ((rel.y.clamp(0.0, 0.9999)) * h as f32) as u32,
    )
}

/// Cria/atualiza o material de cada [`TextureView`] mudado.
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
