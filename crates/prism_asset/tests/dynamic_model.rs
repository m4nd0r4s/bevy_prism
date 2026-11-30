//! `DynamicSurfaceMaterial` from a `.mat.ron` with `model: ..` and `reads_scene_color: true`
//! (prism-0cz.38 and prism-0cz.36, `docs/phase-5-design.md` "Deviations (v0.5.1 session 2)").
//!
//! - `dynamic_builtin_models_equal_typed_goldens`: `model: Toon | Foliage | Cloth` from a file
//!   draws exactly (0/255) the golden of the typed derive (`prism_material`'s `shading_*`).
//! - `dynamic_custom_light_equals_standard`: `model: Custom` with `light = standard` and
//!   `ambient = standard_ambient` is `StandardMaterial` (the typed `light_custom` criterion).
//! - `dynamic_custom_wrong_light_signature_is_reported`: a `light()` with the wrong signature is
//!   the `prism::light` error with `file:line` (the typed case's), in `SurfaceDiagnostics`.
//! - `dynamic_scene_color_water`: `reads_scene_color: true` + `prepass: false` draws in
//!   `Transmissive3d` and reads `bevy_prism::scene::color` (the typed `scene_color_water`'s
//!   golden, 0/255); the control without `ScreenSpaceTransmission` differs.
//! - Pure parsing tests of the new root keys (no GPU).
//!
//!   cargo test -p prism_asset --test dynamic_model

use std::path::PathBuf;

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use prism_asset::chain::ChainFile;
use prism_asset::dynamic::build_dynamic;
use prism_asset::prelude::*;
use prism_material::plugin::SurfaceDiagnostics;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    golden::golden_dir, prism_test, row_materials,
};

fn setup(gpu: &mut GpuTestContext) {
    gpu.app().add_plugins(DynamicSurfaceMaterialPlugin);
}

fn load(gpu: &mut GpuTestContext, path: &str) -> Handle<DynamicSurfaceMaterial> {
    let h: Handle<DynamicSurfaceMaterial> =
        gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id();
    gpu.update_until(path, 600, |w| {
        let s = w.resource::<AssetServer>();
        if let LoadState::Failed(e) = s.load_state(id) {
            panic!("{e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    h
}

fn linear(c: Color) -> LinearRgba {
    LinearRgba::from(c)
}

/// The loaded asset, cloned and with the `row_materials` values `m` (the typed tests'
/// `from_standard`).
fn shading_from(
    base: &Handle<DynamicSurfaceMaterial>,
    world: &World,
    m: &StandardMaterial,
) -> DynamicSurfaceMaterial {
    let mut d = world
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(base)
        .unwrap()
        .clone();
    d.set("base_color", linear(m.base_color)).unwrap();
    d.set("metallic", m.metallic).unwrap();
    d.set("roughness", m.perceptual_roughness).unwrap();
    d
}

fn render_row(gpu: &mut GpuTestContext, base: &Handle<DynamicSurfaceMaterial>) -> Rgba8Image {
    let base = base.clone();
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        move |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let d = shading_from(&base, world, &m);
                let h = world
                    .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                    .add(d);
                world.spawn((Mesh3d(anchors.sphere.clone()), DynamicMaterial3d(h), *t));
            }
        },
    )
}

/// The typed derive's golden (`prism_material/tests/golden/<adapter>/<name>.png`), if this
/// adapter has one.
fn typed_golden(gpu: &GpuTestContext, name: &str) -> Option<Rgba8Image> {
    let dir = golden_dir(gpu.adapter_name());
    let path: PathBuf = dir
        .join("../../../../prism_material/tests/golden")
        .join(dir.file_name().unwrap())
        .join(format!("{name}.png"));
    path.exists().then(|| Rgba8Image::load_png(&path).unwrap())
}

#[prism_test]
fn dynamic_builtin_models_equal_typed_goldens(gpu: &mut GpuTestContext) {
    setup(gpu);
    let standard = gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
            }
        },
    );
    for (name, model) in [
        ("shading_toon", "Toon"),
        ("shading_foliage", "Foliage"),
        ("shading_cloth", "Cloth"),
    ] {
        let h = load(gpu, &format!("materials/{name}.mat.ron"));
        let info = gpu
            .world()
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(&h)
            .unwrap()
            .def()
            .info
            .model;
        assert_eq!(info.name(), model);
        let img = render_row(gpu, &h);
        let again = render_row(gpu, &h);
        gpu.assert_images_match(&format!("{name}_rerun"), &img, &again, Tolerance::Exact);
        gpu.assert_golden(&format!("dynamic_{name}"), &img, Tolerance::Exact);
        match typed_golden(gpu, name) {
            Some(typed) => {
                gpu.assert_images_match(
                    &format!("dynamic_{name}_vs_typed"),
                    &typed,
                    &img,
                    Tolerance::Exact,
                );
            }
            None => println!("SKIP the typed golden of {name} (not for this adapter)"),
        }
        // The model really is on: the image is not StandardMaterial's.
        gpu.assert_images_differ(&format!("dynamic_{name}_vs_standard"), &standard, &img);
    }
}

#[prism_test]
fn dynamic_custom_light_equals_standard(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = load(gpu, "materials/light_std_ref.mat.ron");
    let render = |gpu: &mut GpuTestContext, mode: u32| {
        let h = h.clone();
        gpu.render_preview_with(
            PreviewScene::SpheresRow,
            &PreviewSettings::default(),
            move |world, anchors| {
                for (t, m) in
                    anchors
                        .transforms
                        .iter()
                        .zip(row_materials(AlphaMode::Opaque, 1.0, None))
                {
                    let mut d = world
                        .resource::<Assets<DynamicSurfaceMaterial>>()
                        .get(&h)
                        .unwrap()
                        .clone();
                    d.set("base_color", linear(m.base_color)).unwrap();
                    d.set("emissive", m.emissive.to_vec4()).unwrap();
                    d.set("metallic", m.metallic).unwrap();
                    d.set("roughness", m.perceptual_roughness).unwrap();
                    d.set("reflectance", m.reflectance).unwrap();
                    d.set("mode", MatValue::U32(mode)).unwrap();
                    let h = world
                        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                        .add(d);
                    world.spawn((Mesh3d(anchors.sphere.clone()), DynamicMaterial3d(h), *t));
                }
            },
        )
    };
    let standard = gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, anchors| {
            for (t, m) in anchors
                .transforms
                .iter()
                .zip(row_materials(AlphaMode::Opaque, 1.0, None))
            {
                let h = world.resource_mut::<Assets<StandardMaterial>>().add(m);
                world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t));
            }
        },
    );
    let custom = render(gpu, 0);
    let d = gpu.assert_images_match(
        "dynamic_custom_vs_standard",
        &standard,
        &custom,
        Tolerance::MaxDiff { max: 1, mean: 0.05 },
    );
    assert_eq!(d.over_2, 0, "pixels > 2/255");
    // Control: the shadow reaches `light()` (ignoring it changes the image).
    let control = render(gpu, 1);
    gpu.assert_images_differ("dynamic_custom_shadow_ignored", &standard, &control);
}

#[prism_test]
fn dynamic_custom_wrong_light_signature_is_reported(gpu: &mut GpuTestContext) {
    setup(gpu);
    let _h = load(gpu, "materials/light_bad.mat.ron");
    gpu.update_until("the light() validation", 600, |w| {
        w.resource::<SurfaceDiagnostics>()
            .0
            .get("light_bad")
            .is_some_and(|d| !d.is_empty())
    });
    let diags = gpu.world().resource::<SurfaceDiagnostics>().0["light_bad"].clone();
    for d in &diags {
        println!("{d}");
    }
    assert_eq!(diags.len(), 1, "{diags:#?}");
    let d = &diags[0];
    assert_eq!(d.file.as_deref(), Some("materials/light_bad.wesl"));
    assert_eq!(d.line, Some(10));
    assert_eq!(
        d.code.as_deref(),
        Some(prism_material::codegen::validate::LIGHT_SIGNATURE)
    );
    assert!(
        d.message
            .contains("fn light(l: LightInput, s: Surface) -> vec3<f32>"),
        "{d}"
    );
}

fn water(
    gpu: &mut GpuTestContext,
    h: &Handle<DynamicSurfaceMaterial>,
    transmission: bool,
) -> Rgba8Image {
    let s = PreviewSettings {
        transmission,
        prepass: PrepassSet {
            depth: true,
            ..PrepassSet::NONE
        },
        ..default()
    };
    let h = h.clone();
    gpu.render_preview_with(PreviewScene::SpheresRow, &s, move |world, anchors| {
        use bevy::light::NotShadowCaster;
        for (t, m) in anchors
            .transforms
            .iter()
            .zip(row_materials(AlphaMode::Opaque, 1.0, None))
        {
            let sm = world.resource_mut::<Assets<StandardMaterial>>().add(m);
            world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(sm), *t));
        }
        let plane = world
            .resource_mut::<Assets<Mesh>>()
            .add(Plane3d::default().mesh().size(5.0, 3.0));
        world.spawn((
            Mesh3d(plane),
            DynamicMaterial3d(h),
            Transform::from_xyz(0.0, 0.75, 0.2),
            NotShadowCaster,
        ));
    })
}

#[prism_test]
fn dynamic_scene_color_water(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = load(gpu, "materials/scene_water.mat.ron");
    {
        let d = gpu
            .world()
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(&h)
            .unwrap();
        let i = &d.def().info;
        assert!(i.reads_scene_color && !i.prepass && !i.shadows);
        assert!(i.reads_view_transmission_texture());
    }
    let with = water(gpu, &h, true);
    let again = water(gpu, &h, true);
    gpu.assert_images_match("dynamic_water_repeat", &with, &again, Tolerance::Exact);
    gpu.assert_golden("dynamic_scene_color_water", &with, Tolerance::Exact);
    // The same scene, the same material as the typed `scene_color_water` golden: 0/255.
    match typed_golden(gpu, "scene_color_water") {
        Some(typed) => {
            gpu.assert_images_match("dynamic_water_vs_typed", &typed, &with, Tolerance::Exact);
        }
        None => println!("SKIP the typed golden of scene_color_water (not for this adapter)"),
    }
    // Control: without ScreenSpaceTransmission, `has_color()` is false and the water is the tint.
    let without = water(gpu, &h, false);
    gpu.assert_images_differ("dynamic_water_control", &with, &without);
    let c = without.pixel(128, 150);
    let fallback = Color::LinearRgba(LinearRgba::rgb(0.05, 0.2, 0.35)).to_srgba();
    let near = |a: u8, b: f32| (a as f32 - b * 255.0).abs() <= 1.5;
    assert!(
        near(c[0], fallback.red) && near(c[1], fallback.green) && near(c[2], fallback.blue),
        "{c:?}"
    );
    assert_ne!(with.pixel(128, 150)[..3], c[..3]);
}

// ---------------------------------------------------------------------------
// Parsing (no GPU)
// ---------------------------------------------------------------------------

fn chain(files: &[(&str, &str)]) -> Vec<ChainFile> {
    files
        .iter()
        .map(|(p, s)| ChainFile {
            path: AssetPath::parse(p).into_owned(),
            src: (*s).into(),
        })
        .collect()
}

fn build(files: &[(&str, &str)]) -> Result<DynamicSurfaceMaterial, String> {
    build_dynamic(&chain(files), &mut |_| Handle::default()).map_err(|e| e.to_string())
}

#[test]
fn info_flags_default_and_override() {
    let m = build(&[("materials/a.mat.ron", "( shader: \"materials/a.wesl\" )")]).unwrap();
    let i = &m.def().info;
    assert!(!i.reads_scene_color && i.prepass && i.shadows && i.oit);
    let m = build(&[(
        "materials/a.mat.ron",
        "( shader: \"materials/a.wesl\", model: Toon, reads_scene_color: true, prepass: false, \
         shadows: false, oit: false )",
    )])
    .unwrap();
    let i = &m.def().info;
    assert!(i.reads_scene_color && !i.prepass && !i.shadows && !i.oit);
    assert_eq!(i.model.name(), "Toon");
    // The flags are part of the definition: a different one is another `def_id`.
    let plain = build(&[(
        "materials/a.mat.ron",
        "( shader: \"materials/a.wesl\", model: Toon )",
    )])
    .unwrap();
    assert_ne!(plain.def().id(), m.def().id());
}

#[test]
fn info_flags_inherit_from_the_parent() {
    let files = [
        (
            "materials/c.mat.ron",
            "( parent: \"materials/p.mat.ron\", prepass: true )",
        ),
        (
            "materials/p.mat.ron",
            "( shader: \"materials/a.wesl\", reads_scene_color: true, prepass: false )",
        ),
    ];
    let m = build(&files).unwrap();
    let i = &m.def().info;
    assert!(i.reads_scene_color, "inherited from the parent");
    assert!(i.prepass, "the child overrides the parent");
}

#[test]
fn info_flags_must_be_booleans() {
    let e = build(&[(
        "materials/a.mat.ron",
        "(\n    shader: \"materials/a.wesl\",\n    reads_scene_color: 1,\n)",
    )])
    .unwrap_err();
    assert!(e.contains("materials/a.mat.ron:3:24"), "{e}");
    assert!(e.contains("expected true or false"), "{e}");
}

#[test]
fn model_must_be_a_known_name() {
    let e = build(&[(
        "materials/a.mat.ron",
        "( shader: \"materials/a.wesl\", model: Toonn )",
    )])
    .unwrap_err();
    assert!(
        e.contains("expected Lit, Unlit, Custom, Toon, Foliage or Cloth"),
        "{e}"
    );
}

#[test]
fn save_as_writes_the_non_default_flags() {
    let m = build(&[(
        "materials/a.mat.ron",
        "( shader: \"materials/a.wesl\", reads_scene_color: true, prepass: false )",
    )])
    .unwrap();
    let ron = m.def().info_flags_ron();
    assert_eq!(ron, "    reads_scene_color: true,\n    prepass: false,\n");
    let plain = build(&[("materials/a.mat.ron", "( shader: \"materials/a.wesl\" )")]).unwrap();
    assert_eq!(plain.def().info_flags_ron(), "");
}
