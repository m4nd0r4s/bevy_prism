//! Custom lighting (`light@1`, prism-0cz.1, `docs/phase-5-design.md` §2): `#[material(model = Custom)]`.
//!
//! - `light_custom_equals_standard` (the P5b spike test in the suite): `light = light_std::standard`
//!   and `ambient = light_std::standard_ambient` = `StandardMaterial` within ≤ 1/255 (0 px > 2) in
//!   `SpheresRow` (directional + point with shadow), plus a `SpotLight` with shadow, a
//!   `GeneratedEnvironmentMapLight` and (with the `area_lights` feature, finding C12) a `RectLight`.
//!   Controls inherited from P5b: shadow ignored (≥ 0.5 % > 8), without `ambient()` and without
//!   the rect (`assert_images_differ`).
//! - `rect_radiance_approximation` (`area_lights` feature): the rect's `l.radiance` approximated
//!   from its center against Bevy's exact diffuse (LTC); prints the error (recorded in the doc).
//! - `light_ambient_user`: a constant `ambient()` changes only the indirect term (no lights:
//!   color = ambient × exposure; with lights: the difference to `ambient() = 0` is ambient × exposure).
//!
//!   cargo test -p prism_material --test light_custom
//!   cargo test -p prism_material --features area_lights --test light_custom

use std::cell::Cell;

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::light::GeneratedEnvironmentMapLight;
#[cfg(feature = "area_lights")]
use bevy::light::RectLight;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
    row_materials,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/light_std_ref.wesl", model = Custom)]
struct LightStdRef {
    #[param]
    base_color: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    reflectance: f32,
    /// See `light_std_ref.wesl`.
    #[param]
    mode: u32,
}

impl LightStdRef {
    fn from_standard(m: &StandardMaterial, mode: u32) -> Self {
        Self {
            base_color: LinearRgba::from(m.base_color).to_vec4(),
            emissive: m.emissive.to_vec4(),
            metallic: m.metallic,
            roughness: m.perceptual_roughness,
            reflectance: m.reflectance,
            mode,
        }
    }
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/light_ambient_user.wesl", model = Custom)]
struct AmbientUser {
    #[param]
    base_color: Vec4,
    /// `ambient()` returns this (before exposure).
    #[param]
    ambient: Vec4,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_surface_material::<LightStdRef>()
        .add_surface_material::<AmbientUser>();
}

/// Procedural 64×64×6 cubemap (one color per face + gradient), for the
/// `GeneratedEnvironmentMapLight` (the same as in the P5b spike).
fn sky_cubemap() -> Image {
    let n = 64u32;
    let faces: [[f32; 3]; 6] = [
        [0.9, 0.5, 0.3],
        [0.3, 0.6, 0.9],
        [0.8, 0.9, 1.0],
        [0.25, 0.2, 0.15],
        [0.4, 0.9, 0.4],
        [0.9, 0.3, 0.7],
    ];
    let mut data = Vec::with_capacity((n * n * 6 * 4) as usize);
    for f in faces {
        for y in 0..n {
            for x in 0..n {
                let g = 0.6 + 0.4 * (x + y) as f32 / (2 * n) as f32;
                for c in f {
                    data.push((c * g * 255.0) as u8);
                }
                data.push(255);
            }
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    img.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    img
}

/// `None` = `StandardMaterial`; `Some(mode)` = `LightStdRef` with that `mode`.
type Variant = Option<u32>;

#[derive(Clone, Copy, Debug)]
struct Extras {
    spot: bool,
    rect: bool,
    env: bool,
}

fn render(gpu: &mut GpuTestContext, v: Variant, x: Extras) -> Rgba8Image {
    let s = PreviewSettings::default();
    gpu.render_preview_with(PreviewScene::SpheresRow, &s, |world, anchors| {
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(AlphaMode::Opaque, 1.0, None))
        {
            let mesh = Mesh3d(anchors.sphere.clone());
            match v {
                None => {
                    let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                    world.spawn((mesh, MeshMaterial3d(h), *t));
                }
                Some(mode) => {
                    let h = world
                        .resource_mut::<Assets<LightStdRef>>()
                        .add(LightStdRef::from_standard(&m, mode));
                    world.spawn((mesh, MeshMaterial3d(h), *t));
                }
            }
        }
        if x.spot {
            world.spawn((
                SpotLight {
                    intensity: 900_000.0,
                    color: Color::srgb(0.6, 1.0, 0.6),
                    range: 20.0,
                    shadow_maps_enabled: true,
                    outer_angle: 0.6,
                    inner_angle: 0.3,
                    ..default()
                },
                Transform::from_xyz(2.5, 3.0, 2.5).looking_at(Vec3::new(0.0, 0.5, 0.3), Vec3::Y),
            ));
        }
        #[cfg(feature = "area_lights")]
        if x.rect {
            world.spawn((
                RectLight {
                    color: Color::srgb(0.5, 0.7, 1.0),
                    intensity: 400_000.0,
                    width: 1.6,
                    height: 0.8,
                    range: 20.0,
                },
                Transform::from_xyz(0.0, 2.2, 2.2).looking_at(Vec3::new(0.0, 0.6, 0.3), Vec3::Y),
            ));
        }
        if x.env {
            let cube = world.resource_mut::<Assets<Image>>().add(sky_cubemap());
            let cams: Vec<Entity> = world
                .query_filtered::<Entity, With<Camera3d>>()
                .iter(world)
                .collect();
            for c in cams {
                world.entity_mut(c).insert(GeneratedEnvironmentMapLight {
                    environment_map: cube.clone(),
                    intensity: 1500.0,
                    ..default()
                });
            }
        }
    })
}

fn case(gpu: &mut GpuTestContext, name: &str, x: Extras) {
    let std = render(gpu, None, x);
    let custom = render(gpu, Some(0), x);
    let d = gpu.assert_images_match(
        &format!("light_custom_{name}"),
        &std,
        &custom,
        Tolerance::MaxDiff { max: 1, mean: 0.05 },
    );
    println!("light {name}: Custom(standard) vs StandardMaterial: {d}");
    assert_eq!(d.over_2, 0, "{name}: pixels > 2/255");
    // Control: the shadow reaches light() (ignoring it changes the image).
    let control = render(gpu, Some(1), x);
    let c = ImageDiff::compute(&std, &control);
    println!("light {name}: control (shadow ignored): {c}");
    assert!(
        c.fraction_over(8) >= 0.005,
        "shadow control for {name} does not differ: {c}"
    );
    if x.env {
        let na = render(gpu, Some(2), x);
        gpu.assert_images_differ(&format!("light_custom_{name}_noambient"), &std, &na);
    }
    if x.rect {
        let nr = render(gpu, Some(3), x);
        gpu.assert_images_differ(&format!("light_custom_{name}_norect"), &std, &nr);
    }
}

const NONE: Extras = Extras {
    spot: false,
    rect: false,
    env: false,
};

#[prism_test]
fn light_custom_equals_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mut cases = vec![
        ("base", NONE),
        ("spot", Extras { spot: true, ..NONE }),
        ("env", Extras { env: true, ..NONE }),
    ];
    // C12: without `area_light_luts` Bevy does not draw `RectLight` (not even StandardMaterial).
    if cfg!(feature = "area_lights") {
        cases.push(("rect", Extras { rect: true, ..NONE }));
        cases.push((
            "full",
            Extras {
                spot: true,
                rect: true,
                env: true,
            },
        ));
    } else {
        println!("light: rect/full cases skipped (no `area_lights` feature)");
        cases.push((
            "spot_env",
            Extras {
                spot: true,
                env: true,
                ..NONE
            },
        ));
    }
    for (name, x) in cases {
        case(gpu, name, x);
    }
}

/// The rect's `l.radiance` (small-source approximation from its center) against Bevy's exact
/// diffuse (Lambert integrated via LTC). Only the rect's diffuse changes between the two images.
#[cfg(feature = "area_lights")]
#[prism_test]
fn rect_radiance_approximation(gpu: &mut GpuTestContext) {
    setup(gpu);
    let x = Extras { rect: true, ..NONE };
    let exact = render(gpu, Some(4), x);
    let approx = render(gpu, Some(5), x);
    let d = ImageDiff::compute(&exact, &approx);
    println!(
        "rect: center radiance vs LTC (diffuse only): max {} / 255, mean {:.4}, > 2: {:.2} %, \
         > 8: {:.2} %",
        d.max,
        d.mean,
        100.0 * d.fraction_over(2),
        100.0 * d.fraction_over(8)
    );
    // Sanity: the approximation lights the scene (without the rect the image differs) and stays
    // close to the exact one.
    let none = render(gpu, Some(3), x);
    let c = ImageDiff::compute(&exact, &none);
    println!("rect: exact vs no rect: {c}");
    assert!(
        c.fraction_over(8) > d.fraction_over(8),
        "the approximation does not light: {d} / {c}"
    );
    assert!(
        d.mean < 1.0 && d.fraction_over(8) < 0.01,
        "approximation far from LTC: {d}"
    );
}

fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    255.0
        * if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
}

/// Ambient target in linear space after exposure.
const TARGET: Vec3 = Vec3::new(0.3, 0.2, 0.1);

fn render_ambient(gpu: &mut GpuTestContext, ambient_on: bool, lights: bool) -> (Rgba8Image, f32) {
    let exposure = Cell::new(0.0f32);
    let img = gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            let e = world
                .query_filtered::<Option<&Exposure>, With<Camera3d>>()
                .iter(world)
                .next()
                .map(|e| e.copied().unwrap_or_default().exposure())
                .expect("preview camera");
            exposure.set(e);
            if !lights {
                let ids: Vec<Entity> = world
                    .query_filtered::<Entity, Or<(With<DirectionalLight>, With<PointLight>)>>()
                    .iter(world)
                    .collect();
                for id in ids {
                    world.despawn(id);
                }
            }
            let ambient = if ambient_on { TARGET / e } else { Vec3::ZERO };
            let h = world
                .resource_mut::<Assets<AmbientUser>>()
                .add(AmbientUser {
                    base_color: Vec4::new(0.7, 0.5, 0.3, 1.0),
                    ambient: ambient.extend(0.0),
                });
            for t in &anchors.transforms {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(h.clone()),
                    *t,
                ));
            }
        },
    );
    (img, exposure.get())
}

#[prism_test]
fn light_ambient_user(gpu: &mut GpuTestContext) {
    setup(gpu);
    // No lights: the spheres (the pixels the ambient changes) are exactly ambient × exposure.
    let (dark, e) = render_ambient(gpu, false, false);
    let (lit_by_ambient, _) = render_ambient(gpu, true, false);
    println!("preview camera exposure: {e}");
    let expected = TARGET.to_array().map(linear_to_srgb);
    let mut sphere_px = 0;
    let mut worst = 0.0f32;
    for y in 0..dark.height {
        for x in 0..dark.width {
            let (a, b) = (dark.pixel(x, y), lit_by_ambient.pixel(x, y));
            if a[..3] == b[..3] {
                continue;
            }
            sphere_px += 1;
            for ch in 0..3 {
                worst = worst.max((b[ch] as f32 - expected[ch]).abs());
            }
        }
    }
    println!(
        "no lights: {sphere_px} sphere px; worst channel vs ambient × exposure: {worst:.2} / 255"
    );
    assert!(sphere_px > 3000, "too few sphere pixels: {sphere_px}");
    assert!(
        worst <= 1.0,
        "color without lights ≠ ambient × exposure ({worst} / 255)"
    );
    // With lights: the ambient adds ambient × exposure to the direct term, which does not change.
    let (direct, _) = render_ambient(gpu, false, true);
    let (both, _) = render_ambient(gpu, true, true);
    let mut checked = 0;
    let mut bad = 0;
    for y in 0..direct.height {
        for x in 0..direct.width {
            let (d, b) = (direct.pixel(x, y), both.pixel(x, y));
            // Only the sphere pixels (the set is StandardMaterial and does not change).
            if dark.pixel(x, y)[..3] == lit_by_ambient.pixel(x, y)[..3] {
                assert_eq!(d, b, "pixel outside the spheres changed at ({x}, {y})");
                continue;
            }
            for ch in 0..3 {
                let want = linear_to_srgb(srgb_to_linear(d[ch]) + TARGET[ch]);
                if want >= 250.0 {
                    continue;
                }
                checked += 1;
                if (b[ch] as f32 - want).abs() > 2.0 {
                    bad += 1;
                }
            }
        }
    }
    println!("with lights: {checked} channels checked, {bad} outside ±2/255");
    assert!(checked > 3000);
    assert!(
        (bad as f32) <= 0.001 * checked as f32,
        "the ambient changed the direct term: {bad} of {checked}"
    );
}
