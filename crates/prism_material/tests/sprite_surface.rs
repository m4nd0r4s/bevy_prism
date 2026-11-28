//! `SpriteSurface` (Fase 5 §4.3–4.4, prism-0cz.6; feature `2d`) sobre o `SpriteMaterial<M>` do
//! Bevy, contra o preview 2D.
//!
//! - `sprite_dissolve`: como o spike P5 (b), com textura de ruído (gradiente horizontal): limiar
//!   0 = o sprite inteiro (0/255 contra o `Sprite` sem material), limiar acima de 1 = nada (0/255
//!   contra o fundo), golden no meio (metade esquerda cortada); a variante `GLOW` pinta a borda.
//! - `sprite_atlas_flip`: um `sprite()` que só chama `sprite_final(in, sprite_texture(in))` com
//!   o atlas 2×2, `flip_x` e tint = o `Sprite` do Bevy sem material (0/255): o atlas, o flip e o
//!   tint continuam valendo dentro do `sprite()`.
//!
//!   cargo test -p prism_material --features 2d,prism_test/2d --test sprite_surface

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::sprite_render::SpriteMaterial;
use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewAnchors2d, PreviewScene2d, Rgba8Image, Tolerance, prism_test,
};

#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/dissolve.wesl")]
struct Dissolve {
    #[param]
    amount: f32,
    #[param]
    edge: LinearRgba,
    #[texture]
    noise: Handle<Image>,
    #[variant]
    glow: bool,
}

/// Sem campos: o uniform ganha um campo de enchimento.
#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/passthrough.wesl")]
struct Passthrough;

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_sprite_surface::<Dissolve>()
        .add_sprite_surface::<Passthrough>();
}

/// 16×1, valor = (x + 0,5) / 16 no vermelho (linear, nearest): o ruído é a coordenada x.
fn gradient(world: &mut World) -> Handle<Image> {
    let mut texels = Vec::new();
    for x in 0..16u32 {
        let v = ((x as f32 + 0.5) / 16.0 * 255.0).round() as u8;
        texels.extend_from_slice(&[v, v, v, 255]);
    }
    let mut img = Image::new(
        Extent3d {
            width: 16,
            height: 1,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    img.sampler = ImageSampler::nearest();
    world.resource_mut::<Assets<Image>>().add(img)
}

fn tinted(a: &PreviewAnchors2d) -> Sprite {
    Sprite {
        image: a.white.clone(),
        color: Color::srgb(1.0, 0.5, 0.25),
        custom_size: Some(Vec2::splat(64.0)),
        ..default()
    }
}

fn dissolve(gpu: &mut GpuTestContext, amount: f32, glow: bool) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        let noise = gradient(world);
        let m = world.resource_mut::<Assets<Dissolve>>().add(Dissolve {
            amount,
            edge: LinearRgba::rgb(0.0, 1.0, 1.0),
            noise,
            glow,
        });
        world.spawn((tinted(a), SpriteMaterial(m), a.transforms[0]));
    })
}

/// Pixels diferentes do fundo do preview.
fn covered(img: &Rgba8Image, bg: [u8; 4]) -> usize {
    let mut n = 0;
    for y in 0..img.height {
        for x in 0..img.width {
            if img.pixel(x, y) != bg {
                n += 1;
            }
        }
    }
    n
}

#[prism_test]
fn sprite_dissolve(gpu: &mut GpuTestContext) {
    setup(gpu);
    let plain = gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        world.spawn((tinted(a), a.transforms[0]));
    });
    let empty = gpu.render_preview_2d(PreviewScene2d::Quad, |_, _| {});
    let bg = empty.pixel(0, 0);
    assert_eq!(covered(&plain, bg), 64 * 64, "o sprite cobre 64×64");

    let whole = dissolve(gpu, 0.0, false);
    gpu.assert_images_match("sprite_dissolve_0", &plain, &whole, Tolerance::Exact);
    let gone = dissolve(gpu, 1.01, false);
    gpu.assert_images_match("sprite_dissolve_1", &empty, &gone, Tolerance::Exact);

    let half = dissolve(gpu, 0.5, false);
    gpu.assert_golden("sprite_dissolve_half", &half, Tolerance::Exact);
    let again = dissolve(gpu, 0.5, false);
    gpu.assert_images_match(
        "sprite_dissolve_half_repeat",
        &half,
        &again,
        Tolerance::Exact,
    );
    // Metade esquerda cortada: 32 colunas × 64 linhas, só pixels do sprite ou do fundo.
    assert_eq!(covered(&half, bg), 32 * 64);
    for y in 32..96 {
        for x in 32..96 {
            let want = if x < 64 { bg } else { plain.pixel(x, y) };
            assert_eq!(half.pixel(x, y), want, "({x}, {y})");
        }
    }

    // Variante GLOW (outro pipeline): a faixa logo depois do corte na cor `edge`.
    let glow = dissolve(gpu, 0.5, true);
    assert_eq!(covered(&glow, bg), 32 * 64);
    assert_eq!(&glow.pixel(65, 64)[..3], &[0, 255, 255]);
    assert_eq!(glow.pixel(90, 64), plain.pixel(90, 64));
    let logs = gpu.logs_containing("unresolved import");
    assert!(logs.is_empty(), "{logs:?}");
}

fn atlas(gpu: &mut GpuTestContext, with_material: bool) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Atlas, |world, a| {
        let mut sprite = Sprite::from_atlas_image(
            a.atlas.clone(),
            TextureAtlas {
                layout: a.atlas_layout.clone(),
                index: 1,
            },
        );
        sprite.custom_size = Some(Vec2::splat(64.0));
        sprite.flip_x = true;
        sprite.color = Color::srgb(0.8, 0.9, 1.0);
        let m = with_material.then(|| world.resource_mut::<Assets<Passthrough>>().add(Passthrough));
        let mut e = world.spawn((sprite, a.transforms[0]));
        if let Some(m) = m {
            e.insert(SpriteMaterial(m));
        }
    })
}

#[prism_test]
fn sprite_atlas_flip(gpu: &mut GpuTestContext) {
    setup(gpu);
    let bevy = atlas(gpu, false);
    let prism = atlas(gpu, true);
    gpu.assert_images_match("sprite_atlas_flip", &bevy, &prism, Tolerance::Exact);
    // O quadro 1 (verde) com o texel branco do canto no lado direito (flip_x).
    let corner = prism.pixel(32 + 60, 34);
    let body = prism.pixel(64, 64);
    assert!(
        corner[0] > 180 && body[1] > body[0] + 60,
        "canto {corner:?}, quadro {body:?}"
    );
}
