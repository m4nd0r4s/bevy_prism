//! Preview 2D (feature `2d`, Fase 5 §6.1, prism-0cz.35): cenas fixas numa `Camera2d` offscreen
//! para os goldens de `SurfaceMaterial2d`, `SpriteSurface` e do pós no `Core2d`.
//!
//! Como o [`preview`](crate::preview) 3D: [`GpuTestContext::render_preview_2d`] monta a cena,
//! chama o `spawn` do teste com as [`PreviewAnchors2d`], espera os pipelines, captura até duas
//! capturas seguidas serem iguais e despawna tudo. A câmera é ortográfica com 1 unidade de mundo
//! = 1 pixel do alvo, centrada na origem, `Tonemapping::None`, `Msaa::Off` e
//! `DebandDither::Disabled`; o fundo é [`PreviewSettings2d::clear_color`].

use bevy::asset::RenderAssetUsages;
use bevy::camera::{ClearColorConfig, RenderTarget};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::ImageSampler;
use bevy::prelude::*;
use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};

use crate::GpuTestContext;
use crate::golden::Rgba8Image;
use crate::preview::{PreviewEntity, PreviewPost, new_entities};

/// Cenas fixas do preview 2D. O alvo é quadrado ([`PreviewSettings2d::size`]); as âncoras estão
/// em pixels, com a origem no centro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PreviewScene2d {
    /// Uma âncora no centro (o teste desenha um quad de [`PreviewAnchors2d::quad_size`]).
    Quad,
    /// Três âncoras lado a lado (`x = -size/3, 0, size/3`), para sprites ou quads.
    SpriteRow,
    /// Uma âncora no centro; o teste usa [`PreviewAnchors2d::atlas`] (2×2 quadros de cores
    /// diferentes) com [`PreviewAnchors2d::atlas_layout`].
    Atlas,
}

impl PreviewScene2d {
    fn anchors(self, size: f32) -> Vec<Transform> {
        match self {
            Self::Quad | Self::Atlas => vec![Transform::IDENTITY],
            Self::SpriteRow => [-1.0, 0.0, 1.0]
                .iter()
                .map(|k| Transform::from_xyz(k * size / 3.0, 0.0, 0.0))
                .collect(),
        }
    }
}

/// Configuração do preview 2D.
#[derive(Clone, Debug)]
pub struct PreviewSettings2d {
    /// Tamanho do alvo (padrão 128×128).
    pub size: UVec2,
    /// Cor de fundo (padrão cinza-escuro `srgb(0.1, 0.1, 0.12)`).
    pub clear_color: Color,
    /// Tonemapping (padrão `None`).
    pub tonemapping: Tonemapping,
    /// Frames extras depois de os pipelines estarem prontos.
    pub frames: u32,
    /// Componentes de pós-processamento na `Camera2d` ([`Self::post`]).
    pub post: PreviewPost,
}

impl Default for PreviewSettings2d {
    fn default() -> Self {
        Self {
            size: UVec2::new(128, 128),
            clear_color: Color::srgb(0.1, 0.1, 0.12),
            tonemapping: Tonemapping::None,
            frames: 2,
            post: PreviewPost::default(),
        }
    }
}

impl PreviewSettings2d {
    /// Acrescenta `bundle` à câmera 2D do preview (efeitos de pós-processamento).
    pub fn post<B: Bundle + Clone>(mut self, bundle: B) -> Self {
        self.post.push(bundle);
        self
    }
}

/// O que o `spawn` de [`GpuTestContext::render_preview_2d_with`] recebe.
#[derive(Clone, Debug)]
pub struct PreviewAnchors2d {
    /// Onde pôr os objetos de teste (dependem da [`PreviewScene2d`]).
    pub transforms: Vec<Transform>,
    /// Lado sugerido de um quad/sprite (um quarto do alvo).
    pub quad_size: f32,
    /// `Rectangle` de lado [`Self::quad_size`] para `Mesh2d` (com UVs).
    pub quad: Handle<Mesh>,
    /// Imagem branca 4×4 (sRGB, nearest), para sprites tingidos.
    pub white: Handle<Image>,
    /// Atlas 32×32 com 2×2 quadros de 16×16 (nearest): 0 vermelho, 1 verde, 2 azul, 3 amarelo
    /// (ordem de leitura, de cima para baixo); cada quadro tem o texel do canto superior
    /// esquerdo branco, para o `flip` ser visível.
    pub atlas: Handle<Image>,
    /// Layout 2×2 de [`Self::atlas`].
    pub atlas_layout: Handle<TextureAtlasLayout>,
}

impl GpuTestContext {
    /// Renderiza `scene` com [`PreviewSettings2d::default`]; `spawn` põe os objetos de teste.
    pub fn render_preview_2d(
        &mut self,
        scene: PreviewScene2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> Rgba8Image {
        self.render_preview_2d_with(scene, &PreviewSettings2d::default(), spawn)
    }

    /// Renderiza `scene` com `settings`; tudo o que `spawn` criar é despawnado no fim. Entra em
    /// pânico se algum pipeline falhar ou se a cena não estabilizar.
    pub fn render_preview_2d_with(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> Rgba8Image {
        let target = self.setup_preview_2d(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        self.teardown_preview();
        image
    }

    /// Como [`Self::render_preview_2d_with`], e roda `probe` com a cena ainda montada (para ler
    /// o render world, por exemplo os lotes da fase 2D).
    pub fn render_preview_2d_probe<R>(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
        probe: impl FnOnce(&mut GpuTestContext) -> R,
    ) -> (Rgba8Image, R) {
        let target = self.setup_preview_2d(scene, settings, spawn);
        let image = self.capture_stable(&target, settings.frames);
        let r = probe(self);
        self.teardown_preview();
        (image, r)
    }

    fn setup_preview_2d(
        &mut self,
        scene: PreviewScene2d,
        settings: &PreviewSettings2d,
        spawn: impl FnOnce(&mut World, &PreviewAnchors2d),
    ) -> Handle<Image> {
        let world = self.world_mut();
        let size = settings.size.x.min(settings.size.y) as f32;
        let quad_size = size / 4.0;
        let (target, white, atlas) = {
            let mut images = world.resource_mut::<Assets<Image>>();
            (
                images.add(Image::new_target_texture(
                    settings.size.x,
                    settings.size.y,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                )),
                images.add(solid_image(4, [255, 255, 255, 255])),
                images.add(atlas_image()),
            )
        };
        let atlas_layout =
            world
                .resource_mut::<Assets<TextureAtlasLayout>>()
                .add(TextureAtlasLayout::from_grid(
                    UVec2::splat(16),
                    2,
                    2,
                    None,
                    None,
                ));
        let quad = world
            .resource_mut::<Assets<Mesh>>()
            .add(Rectangle::new(quad_size, quad_size));
        let mut cam = world.spawn((
            PreviewEntity,
            Camera2d,
            Camera {
                clear_color: ClearColorConfig::Custom(settings.clear_color),
                ..default()
            },
            RenderTarget::Image(target.clone().into()),
            settings.tonemapping,
            DebandDither::Disabled,
            Msaa::Off,
        ));
        settings.post.apply(&mut cam);

        let anchors = PreviewAnchors2d {
            transforms: scene.anchors(size),
            quad_size,
            quad,
            white,
            atlas,
            atlas_layout,
        };
        let before: std::collections::HashSet<Entity> =
            world.iter_entities().map(|e| e.id()).collect();
        spawn(world, &anchors);
        world.flush();
        for e in new_entities(world, &before) {
            world.entity_mut(e).insert(PreviewEntity);
        }
        target
    }
}

fn rgba_image(w: u32, h: u32, texels: Vec<u8>) -> Image {
    let mut img = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    img
}

fn solid_image(n: u32, rgba: [u8; 4]) -> Image {
    rgba_image(n, n, rgba.repeat((n * n) as usize))
}

/// 32×32, quadros 16×16: vermelho, verde / azul, amarelo; o texel (0,0) de cada quadro é branco.
fn atlas_image() -> Image {
    const COLORS: [[u8; 4]; 4] = [
        [220, 40, 40, 255],
        [40, 200, 60, 255],
        [40, 70, 220, 255],
        [230, 210, 40, 255],
    ];
    let mut texels = Vec::with_capacity(32 * 32 * 4);
    for y in 0..32u32 {
        for x in 0..32u32 {
            let frame = (y / 16) * 2 + x / 16;
            let corner = x % 16 == 0 && y % 16 == 0;
            let c = if corner {
                [255, 255, 255, 255]
            } else {
                COLORS[frame as usize]
            };
            texels.extend_from_slice(&c);
        }
    }
    rgba_image(32, 32, texels)
}
