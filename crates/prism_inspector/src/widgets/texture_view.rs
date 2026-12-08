//! `texture_view`: shows a texture in a `UiMaterial` with channels, mip and exposure; the value
//! under the cursor comes from `InspectorCommand::ReadTexel` (in core).
//!
//! Four materials, by [`ViewKind`] (prism-0cz.24): the filterable 2D one (`textureSampleLevel`),
//! and three with `textureLoad` and no sampler: 2D that a sampler cannot filter (`R32Float`,
//! `Rgba32Float`), 2D arrays (one layer at a time) and 3D textures (one slice at a time).

use bevy::prelude::*;
use bevy::shader::ShaderRef;
use bevy::ui_render::prelude::{MaterialNode, UiMaterial};
use prism_bevy_compat::material::{AsBindGroup, ShaderType};

#[derive(Clone, Copy, Debug, ShaderType)]
pub(crate) struct ViewParams {
    channels: Vec4,
    settings: Vec4,
    /// x = layer or slice, y = channels the format has.
    extra: Vec4,
    /// xy = the texture's uv at the middle of the box, zw = the uv span of the box.
    xform: Vec4,
    /// x = luminance, y = repeat, z = nearest texel.
    mode: Vec4,
}

/// How a texture is drawn (the material and its texture binding).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ViewKind {
    /// `texture_2d<f32>` with a filtering sampler (`Rgba8`, `Rgba16Float`, `R8`, ..).
    #[default]
    Filtered2d,
    /// `texture_2d<f32>` with `textureLoad` (`R32Float`, `Rgba32Float`: not filterable).
    Load2d,
    /// `texture_2d_array<f32>`: one layer at a time.
    Array,
    /// `texture_3d<f32>`: one slice at a time.
    Volume,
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

/// The viewer of a 2D texture that cannot be filtered ([`ViewKind::Load2d`]).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct TextureViewLoadMaterial {
    #[uniform(0)]
    params: ViewParams,
    #[texture(1, sample_type = "float", filterable = false)]
    image: Handle<Image>,
}

impl UiMaterial for TextureViewLoadMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/texture_view_load.wesl".into()
    }
}

/// The viewer of a 2D array texture ([`ViewKind::Array`]).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct TextureViewArrayMaterial {
    #[uniform(0)]
    params: ViewParams,
    #[texture(1, dimension = "2d_array", sample_type = "float", filterable = false)]
    image: Handle<Image>,
}

impl UiMaterial for TextureViewArrayMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/texture_view_array.wesl".into()
    }
}

/// The viewer of a 3D texture ([`ViewKind::Volume`]).
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct TextureViewVolumeMaterial {
    #[uniform(0)]
    params: ViewParams,
    #[texture(1, dimension = "3d", sample_type = "float", filterable = false)]
    image: Handle<Image>,
}

impl UiMaterial for TextureViewVolumeMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://prism_inspector/widgets/shaders/texture_view_volume.wesl".into()
    }
}

/// The viewer (node component). Change the fields and the material follows.
#[derive(Component, Clone, Debug)]
pub struct TextureView {
    /// The image.
    pub image: Handle<Image>,
    /// Which material draws it (fixed when the viewer is spawned).
    pub kind: ViewKind,
    /// Layer (array texture) or slice (3D texture).
    pub layer: u32,
    /// Channels the format has (1 shows gray).
    pub format_channels: u8,
    /// Channels (r, g, b, a).
    pub channels: [bool; 4],
    /// Mip.
    pub mip: u32,
    /// Exposure in EV (0 = as is).
    pub exposure: f32,
    /// Shows alpha in gray.
    pub alpha_only: bool,
    /// The texture's uv at the middle of the box (`0.5, 0.5`: centered): the pan.
    pub center: Vec2,
    /// How much texture uv the box spans (`1, 1`: the whole texture): the zoom.
    pub span: Vec2,
    /// Shows the luminance of the color channels in gray.
    pub luminance: bool,
    /// Repeats the texture outside its edges (otherwise the surround is flat).
    pub tile: bool,
    /// Reads the nearest texel (crisp texels when zoomed in) instead of filtering.
    pub nearest: bool,
    /// A checkerboard behind the transparent texels (otherwise black).
    pub checker: bool,
}

impl TextureView {
    /// Viewer of `image` with all channels, mip 0, exposure 0 (the filterable 2D kind; see
    /// [`Self::with_kind`]).
    pub fn new(image: Handle<Image>) -> Self {
        Self {
            image,
            kind: ViewKind::Filtered2d,
            layer: 0,
            format_channels: 4,
            channels: [true; 4],
            mip: 0,
            exposure: 0.0,
            alpha_only: false,
            center: Vec2::splat(0.5),
            span: Vec2::ONE,
            luminance: false,
            tile: false,
            nearest: false,
            checker: true,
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
            settings: Vec4::new(
                self.mip as f32,
                self.exposure,
                f(self.alpha_only),
                f(self.checker),
            ),
            extra: Vec4::new(self.layer as f32, f32::from(self.format_channels), 0.0, 0.0),
            xform: Vec4::new(self.center.x, self.center.y, self.span.x, self.span.y),
            mode: Vec4::new(f(self.luminance), f(self.tile), f(self.nearest), 0.0),
        }
    }

    /// The same viewer drawn with `kind`, for a format with `channels` channels.
    pub fn with_kind(mut self, kind: ViewKind, channels: u8) -> Self {
        self.kind = kind;
        self.format_channels = channels.clamp(1, 4);
        self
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

/// A viewer material: made from the viewer's parameters and image, updated in place.
pub(crate) trait ViewMaterial: UiMaterial + Asset {
    /// The kind of [`TextureView`] this material draws.
    const KIND: ViewKind;
    fn make(params: ViewParams, image: Handle<Image>) -> Self;
    fn set(&mut self, params: ViewParams, image: Handle<Image>);
}

macro_rules! view_material {
    ($t:ty, $kind:expr) => {
        impl ViewMaterial for $t {
            const KIND: ViewKind = $kind;
            fn make(params: ViewParams, image: Handle<Image>) -> Self {
                Self { params, image }
            }
            fn set(&mut self, params: ViewParams, image: Handle<Image>) {
                self.params = params;
                self.image = image;
            }
        }
    };
}

view_material!(TextureViewMaterial, ViewKind::Filtered2d);
view_material!(TextureViewLoadMaterial, ViewKind::Load2d);
view_material!(TextureViewArrayMaterial, ViewKind::Array);
view_material!(TextureViewVolumeMaterial, ViewKind::Volume);

/// Creates/updates the material of each changed [`TextureView`] of kind `M::KIND`.
pub(crate) fn sync_view_materials<M: ViewMaterial>(
    mut commands: Commands,
    views: Query<(Entity, &TextureView, Option<&MaterialNode<M>>), Changed<TextureView>>,
    mut materials: ResMut<Assets<M>>,
) {
    for (e, v, node) in &views {
        if v.kind != M::KIND {
            continue;
        }
        let params = v.params();
        if let Some(n) = node
            && let Some(mut m) = materials.get_mut(&n.0)
        {
            m.set(params, v.image.clone());
            continue;
        }
        let h = materials.add(M::make(params, v.image.clone()));
        commands.entity(e).insert(MaterialNode(h));
    }
}
