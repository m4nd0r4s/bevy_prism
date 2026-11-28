//! Built-in shading models (prism-0cz.2, `docs/phase-5-design.md` §2.4): one golden per model
//! (`Toon`, `Foliage`, `Cloth`) in `SpheresRow` (directional + point with shadow), with the
//! `row_materials` colors and `Surface.custom = 0` (the defaults), plus `Toon` with a shadowed
//! `SpotLight` (acceptance of prism-0cz.1). Each golden is exact on rerun and differs from
//! `StandardMaterial` (the model really is on).
//!
//!   cargo test -p prism_material --test shading_models
//!   PRISM_UPDATE_GOLDEN=1 cargo test -p prism_material --test shading_models   # new goldens

use bevy::prelude::*;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test, row_materials,
};

macro_rules! shading_material {
    ($ty:ident, $shader:literal, $model:ident) => {
        #[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
        #[material(shader = $shader, model = $model)]
        struct $ty {
            #[param]
            base_color: Vec4,
            #[param]
            metallic: f32,
            #[param]
            roughness: f32,
            #[param]
            custom: Vec4,
        }

        impl $ty {
            fn from_standard(m: &StandardMaterial) -> Self {
                Self {
                    base_color: LinearRgba::from(m.base_color).to_vec4(),
                    metallic: m.metallic,
                    roughness: m.perceptual_roughness,
                    custom: Vec4::ZERO,
                }
            }
        }
    };
}

shading_material!(ShadingToon, "materials/shading_toon.wesl", Toon);
shading_material!(ShadingFoliage, "materials/shading_foliage.wesl", Foliage);
shading_material!(ShadingCloth, "materials/shading_cloth.wesl", Cloth);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Standard,
    Toon,
    Foliage,
    Cloth,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_surface_material::<ShadingToon>()
        .add_surface_material::<ShadingFoliage>()
        .add_surface_material::<ShadingCloth>();
}

fn render(gpu: &mut GpuTestContext, model: Model, spot: bool) -> Rgba8Image {
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let mesh = Mesh3d(anchors.sphere.clone());
                let mut e = world.spawn((mesh, *t));
                match model {
                    Model::Standard => {
                        let h =
                            e.world_scope(|w| w.resource_mut::<Assets<StandardMaterial>>().add(m));
                        e.insert(MeshMaterial3d(h));
                    }
                    Model::Toon => {
                        let h = e.world_scope(|w| {
                            w.resource_mut::<Assets<ShadingToon>>()
                                .add(ShadingToon::from_standard(&m))
                        });
                        e.insert(MeshMaterial3d(h));
                    }
                    Model::Foliage => {
                        let h = e.world_scope(|w| {
                            w.resource_mut::<Assets<ShadingFoliage>>()
                                .add(ShadingFoliage::from_standard(&m))
                        });
                        e.insert(MeshMaterial3d(h));
                    }
                    Model::Cloth => {
                        let h = e.world_scope(|w| {
                            w.resource_mut::<Assets<ShadingCloth>>()
                                .add(ShadingCloth::from_standard(&m))
                        });
                        e.insert(MeshMaterial3d(h));
                    }
                }
            }
            if spot {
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
                    Transform::from_xyz(2.5, 3.0, 2.5)
                        .looking_at(Vec3::new(0.0, 0.5, 0.3), Vec3::Y),
                ));
            }
        },
    )
}

#[prism_test]
fn shading_model_goldens(gpu: &mut GpuTestContext) {
    setup(gpu);
    let standard = render(gpu, Model::Standard, false);
    for (name, model, spot) in [
        ("shading_toon", Model::Toon, false),
        ("shading_foliage", Model::Foliage, false),
        ("shading_cloth", Model::Cloth, false),
        ("shading_toon_spot", Model::Toon, true),
    ] {
        let img = render(gpu, model, spot);
        let again = render(gpu, model, spot);
        gpu.assert_images_match(&format!("{name}_rerun"), &img, &again, Tolerance::Exact);
        gpu.assert_golden(name, &img, Tolerance::Exact);
        if !spot {
            gpu.assert_images_differ(&format!("{name}_vs_standard"), &standard, &img);
        }
    }
}
