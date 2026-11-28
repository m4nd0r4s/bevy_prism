//! `SpriteSurface` (Phase 5 §4.3–4.4, prism-0cz.6; `2d` feature) on top of Bevy's
//! `SpriteMaterial<M>`, against the 2D preview.
//!
//! - `sprite_dissolve`: like spike P5 (b), with a noise texture (horizontal gradient): threshold
//!   0 = the whole sprite (0/255 against the `Sprite` without a material), threshold above 1 =
//!   nothing (0/255 against the background), golden in the middle (left half cut away); the
//!   `GLOW` variant paints the edge.
//! - `sprite_atlas_flip`: a `sprite()` that only calls `sprite_final(in, sprite_texture(in))`
//!   with the 2×2 atlas, `flip_x` and tint = Bevy's `Sprite` without a material (0/255): the
//!   atlas, the flip and the tint still apply inside `sprite()`.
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

/// No fields: the uniform gets a padding field.
#[derive(SpriteSurface, Asset, TypePath, Clone, Debug)]
#[sprite(shader = "sprites/passthrough.wesl")]
struct Passthrough;

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(PrismMaterialPlugin)
        .add_sprite_surface::<Dissolve>()
        .add_sprite_surface::<Passthrough>();
}

/// 16×1, value = (x + 0.5) / 16 in red (linear, nearest): the noise is the x coordinate.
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

/// Pixels that differ from the preview background.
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
    assert_eq!(covered(&plain, bg), 64 * 64, "the sprite covers 64×64");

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
    // Left half cut away: 32 columns × 64 rows, only sprite or background pixels.
    assert_eq!(covered(&half, bg), 32 * 64);
    for y in 32..96 {
        for x in 32..96 {
            let want = if x < 64 { bg } else { plain.pixel(x, y) };
            assert_eq!(half.pixel(x, y), want, "({x}, {y})");
        }
    }

    // GLOW variant (another pipeline): the band right after the cut in the `edge` color.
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
    // Frame 1 (green) with the white corner texel on the right side (flip_x).
    let corner = prism.pixel(32 + 60, 34);
    let body = prism.pixel(64, 64);
    assert!(
        corner[0] > 180 && body[1] > body[0] + 60,
        "corner {corner:?}, frame {body:?}"
    );
}
