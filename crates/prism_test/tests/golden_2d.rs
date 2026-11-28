//! Preview 2D (Fase 5 §6.1, prism-0cz.35; feature `2d`): goldens exatos de quad (`Mesh2d` +
//! `ColorMaterial`), fileira de sprites, atlas com `flip_x` e pós numa `Camera2d`.
//!
//! `cargo test -p prism_test --features 2d --test golden_2d`.

use bevy::post_process::effect_stack::Vignette;
use bevy::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene2d, PreviewSettings2d, Rgba8Image, Tolerance, prism_test,
};

fn quad(gpu: &mut GpuTestContext, s: &PreviewSettings2d) -> Rgba8Image {
    gpu.render_preview_2d_with(PreviewScene2d::Quad, s, |world, a| {
        let m = world
            .resource_mut::<Assets<ColorMaterial>>()
            .add(ColorMaterial::from_color(Color::srgb(0.9, 0.5, 0.2)));
        world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(m), a.transforms[0]));
    })
}

#[prism_test]
fn preview2d_quad_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings2d::default();
    let a = quad(gpu, &s);
    gpu.assert_golden("preview2d_quad", &a, Tolerance::Exact);
    let b = quad(gpu, &s);
    gpu.assert_images_match("preview2d_quad_repeat", &a, &b, Tolerance::Exact);
    // O quad laranja de 32×32 no centro do alvo 128×128, fundo cinza-escuro.
    let near = |p: [u8; 4], c: [u8; 3]| (0..3).all(|i| p[i].abs_diff(c[i]) <= 1);
    assert!(
        near(a.pixel(64, 64), [230, 128, 51]),
        "{:?}",
        a.pixel(64, 64)
    );
    assert!(near(a.pixel(4, 4), [26, 26, 31]), "{:?}", a.pixel(4, 4));
    assert!(near(a.pixel(64, 47), [26, 26, 31]) && near(a.pixel(64, 48), [230, 128, 51]));
}

#[prism_test]
fn preview2d_sprite_row_golden(gpu: &mut GpuTestContext) {
    let colors = [
        Color::srgb(1.0, 0.3, 0.3),
        Color::srgb(0.3, 1.0, 0.3),
        Color::srgb(0.3, 0.3, 1.0),
    ];
    let img = gpu.render_preview_2d(PreviewScene2d::SpriteRow, |world, a| {
        for (t, c) in a.transforms.iter().zip(colors) {
            world.spawn((
                Sprite {
                    image: a.white.clone(),
                    color: c,
                    custom_size: Some(Vec2::splat(a.quad_size)),
                    ..default()
                },
                *t,
            ));
        }
    });
    gpu.assert_golden("preview2d_sprite_row", &img, Tolerance::Exact);
}

fn atlas(gpu: &mut GpuTestContext, index: usize, flip_x: bool) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Atlas, |world, a| {
        let mut sprite = Sprite::from_atlas_image(
            a.atlas.clone(),
            TextureAtlas {
                layout: a.atlas_layout.clone(),
                index,
            },
        );
        sprite.custom_size = Some(Vec2::splat(64.0));
        sprite.flip_x = flip_x;
        world.spawn((sprite, a.transforms[0]));
    })
}

#[prism_test]
fn preview2d_atlas_flip_golden(gpu: &mut GpuTestContext) {
    let plain = atlas(gpu, 1, false);
    let flipped = atlas(gpu, 1, true);
    gpu.assert_golden("preview2d_atlas_1_flip", &flipped, Tolerance::Exact);
    // Quadro 1 = verde; o texel branco do canto vai da esquerda (sem flip) para a direita.
    assert_eq!(plain.pixel(64, 64)[..3], [40, 200, 60]);
    assert_eq!(plain.pixel(33, 33)[..3], [255, 255, 255]);
    assert_eq!(flipped.pixel(33, 33)[..3], [40, 200, 60]);
    assert_eq!(flipped.pixel(94, 33)[..3], [255, 255, 255]);
    // Controle: só o bloco 4×4 do texel branco muda de lado (16 + 16 pixels).
    let d = prism_test::ImageDiff::compute(&plain, &flipped);
    assert_eq!(d.over_8, 32, "{d}");
}

#[prism_test]
fn preview2d_post_vignette_golden(gpu: &mut GpuTestContext) {
    let s = PreviewSettings2d {
        clear_color: Color::srgb(0.8, 0.8, 0.8),
        ..default()
    }
    .post(Vignette::default());
    let a = quad(gpu, &s);
    gpu.assert_golden("preview2d_post_vignette", &a, Tolerance::Exact);
    let plain = quad(
        gpu,
        &PreviewSettings2d {
            clear_color: Color::srgb(0.8, 0.8, 0.8),
            ..default()
        },
    );
    gpu.assert_images_differ("preview2d_post_vignette_control", &a, &plain);
}
