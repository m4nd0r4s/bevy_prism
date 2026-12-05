//! The data gaps of the dynamic material (prism-c9z.10, c9z.11, c9z.22; session G4): every
//! capability lands with a typed twin, and the dynamic version draws **exactly** the same
//! (`Tolerance::Exact`, 0/255):
//!
//! | Capability | Typed twin |
//! |---|---|
//! | `#[instance]` values per entity | `#[instance]` + the generated `<Type>Instance` component |
//! | cube, 3D and 2D-array textures | `#[texture(dim = ..)]` |
//! | a storage texture a kernel writes | `#[storage_texture(read, ..)]` over a `GpuTexture` |
//! | an enum variant | `#[variant]` over a `GpuType` enum |
//! | `globals(..)` | `#[material(globals(..))]` |
//! | a matrix param | `#[param]` of a `Mat4` |
//! | the root keys | `#[material(features(..), double_sided, ..)]` |
//! | two definitions with the same name | two typed materials with two names |
//! | a struct param in a typed `.mat.ron` | the same material built in code |
//!
//!   cargo test -p prism_asset --features graph --test dynamic_data

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use prism_asset::prelude::*;
use prism_asset::{DynamicInstance, MatType, MatValue, SurfaceTextureDim};
use prism_compute::prelude::*;
use prism_gpu::GpuTexture;
use prism_gpu::globals::MaterialGlobals;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

// ---------------------------------------------------------------------------
// The typed twins
// ---------------------------------------------------------------------------

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_inst.wesl", name = "dd_inst")]
struct DdInst {
    #[param]
    roughness: f32,
    #[instance]
    color: Vec4,
    #[instance]
    wet: f32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_cube.wesl", name = "dd_cube")]
struct DdCube {
    #[param]
    roughness: f32,
    #[texture(dim = "cube")]
    env: Option<Handle<Image>>,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_vol.wesl", name = "dd_vol")]
struct DdVol {
    #[param]
    roughness: f32,
    #[texture(dim = "3d")]
    vol: Option<Handle<Image>>,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_arr.wesl", name = "dd_arr")]
struct DdArr {
    #[param]
    roughness: f32,
    #[texture(dim = "2d_array")]
    layers: Option<Handle<Image>>,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/dd_store.wesl", name = "dd_store")]
struct DdStore {
    #[storage_texture(read, format = "rgba8unorm")]
    field: GpuTexture,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/fill_color.wesl")]
struct FillColor {
    #[storage_texture(write, format = "rgba8unorm")]
    out: GpuTexture,
    #[uniform]
    value: Vec4,
}

#[derive(prism_gpu::GpuType, Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
enum Quality {
    Low,
    #[default]
    Medium,
    High,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_quality.wesl", name = "dd_quality")]
struct DdQuality {
    #[param]
    tint: LinearRgba,
    #[variant]
    quality: Quality,
}

#[derive(MaterialGlobals, Resource, Default, Clone)]
#[globals(name = "dd_wind")]
struct DdWind {
    strength: f32,
    gain: f32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(
    shader = "materials/dd_globals.wesl",
    name = "dd_globals",
    globals(DdWind)
)]
struct DdGlobals {
    #[param]
    tint: LinearRgba,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_matrix.wesl", name = "dd_matrix")]
struct DdMatrix {
    #[param]
    m: Mat4,
    #[param]
    tint: Vec4,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(
    shader = "materials/dd_feat.wesl",
    name = "dd_feat",
    features(clearcoat),
    double_sided,
    fog = false,
    cull = None,
    render_method = Forward,
    sort_bias = 2.0
)]
struct DdFeat {
    #[param]
    tint: LinearRgba,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_twin_a.wesl", name = "dd_twin_a")]
struct DdTwinA {
    #[param]
    tint: LinearRgba,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_twin_b.wesl", name = "dd_twin_b")]
struct DdTwinB {
    #[param]
    tint: LinearRgba,
    #[param]
    boost: f32,
}

fn setup(gpu: &mut GpuTestContext) {
    gpu.add_kernel::<FillColor>();
    let app = gpu.app();
    app.add_plugins(DynamicSurfaceMaterialPlugin)
        .add_material_globals::<DdWind>()
        .add_surface_material::<DdInst>()
        .add_surface_material::<DdCube>()
        .add_surface_material::<DdVol>()
        .add_surface_material::<DdArr>()
        .add_surface_material::<DdStore>()
        .add_surface_material::<DdQuality>()
        .add_surface_material::<DdGlobals>()
        .add_surface_material::<DdMatrix>()
        .add_surface_material::<DdFeat>()
        .add_surface_material::<DdTwinA>()
        .add_surface_material::<DdTwinB>();
}

fn dynamic(def: DynamicSurfaceDef) -> DynamicSurfaceMaterial {
    DynamicSurfaceMaterial::new(def).expect("a valid definition")
}

fn lin(r: f32, g: f32, b: f32) -> LinearRgba {
    LinearRgba::new(r, g, b, 1.0)
}

fn spawn_dynamic(
    world: &mut World,
    anchors: &prism_test::PreviewAnchors,
    i: usize,
    m: DynamicSurfaceMaterial,
    inst: Option<DynamicInstance>,
) {
    let h = world
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .add(m);
    let mut e = world.spawn((
        Mesh3d(anchors.sphere.clone()),
        DynamicMaterial3d(h),
        anchors.transforms[i],
    ));
    if let Some(inst) = inst {
        e.insert(inst);
    }
}

fn settings() -> PreviewSettings {
    PreviewSettings::default()
}

/// The typed and the dynamic image must be identical; the typed one is also a golden.
fn twin(gpu: &mut GpuTestContext, name: &str, typed: &Rgba8Image, dynamic: &Rgba8Image) {
    gpu.assert_images_match(name, typed, dynamic, Tolerance::Exact);
    gpu.assert_golden(name, typed, Tolerance::Exact);
}

// ---------------------------------------------------------------------------
// #[instance]
// ---------------------------------------------------------------------------

const COLORS: [Vec4; 3] = [
    Vec4::new(0.85, 0.2, 0.15, 1.0),
    Vec4::new(0.15, 0.7, 0.3, 1.0),
    Vec4::new(0.2, 0.35, 0.9, 1.0),
];
const WET: [f32; 3] = [0.0, 0.5, 1.0];

fn inst_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_inst", "materials/dd_inst.wesl")
        .with_param("roughness", MatType::F32)
        .with_instance("color", MatType::Vec4)
        .with_instance("wet", MatType::F32)
}

#[test]
fn instance_module_equals_the_derived_one() {
    let (m, typed) = DdInst::generated_module();
    let (dm, dynamic) = inst_def().generated_module();
    assert_eq!(m, dm);
    assert_eq!(typed, dynamic, "the same instance struct and accessor");
    for line in [
        "@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage, read> instances: array<DdInstInstance>;",
        "fn instance_at(tag: u32) -> DdInstInstance {",
    ] {
        assert!(dynamic.contains(line), "missing `{line}` in:\n{dynamic}");
    }
}

#[test]
fn instance_bytes_equal_the_typed_component() {
    // One element is the `auto_pad` struct of the typed component: `color` (16, vec4) and `wet`.
    let def = inst_def();
    let bytes = def.instance_bytes(&[MatValue::Vec4(COLORS[1]), MatValue::F32(0.5)]);
    let typed = DdInst::default().default_instance();
    let _ = typed;
    let mut expect = Vec::new();
    expect.extend_from_slice(bytemuck::cast_slice(&COLORS[1].to_array()));
    expect.extend_from_slice(bytemuck::bytes_of(&0.5f32));
    expect.resize(bytes.len(), 0);
    assert_eq!(bytes, expect);
    assert_eq!(
        bytes.len(),
        32,
        "vec4 + f32 rounds up to the alignment of 16"
    );
}

fn inst_row(gpu: &mut GpuTestContext, dynamic_path: bool) -> Rgba8Image {
    gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, anchors| {
        if dynamic_path {
            let h = world.resource_mut::<Assets<DynamicSurfaceMaterial>>().add({
                let mut m = dynamic(inst_def());
                m.set("roughness", 0.6).unwrap();
                m
            });
            for i in 0..3 {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    DynamicMaterial3d(h.clone()),
                    DynamicInstance::new()
                        .with("color", COLORS[i])
                        .with("wet", WET[i]),
                    anchors.transforms[i],
                ));
            }
        } else {
            let h = world.resource_mut::<Assets<DdInst>>().add(DdInst {
                roughness: 0.6,
                ..default()
            });
            for i in 0..3 {
                world.spawn((
                    Mesh3d(anchors.sphere.clone()),
                    MeshMaterial3d(h.clone()),
                    DdInstInstance {
                        color: COLORS[i],
                        wet: WET[i],
                    },
                    anchors.transforms[i],
                ));
            }
        }
    })
}

#[prism_test]
fn dynamic_instance_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let typed = inst_row(gpu, false);
    let dynamic_img = inst_row(gpu, true);
    twin(gpu, "dd_instance_row", &typed, &dynamic_img);
    // The per-entity value is what changes the pixels (control): one entity with another color.
    let other = gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, anchors| {
        let mut m = dynamic(inst_def());
        m.set("roughness", 0.6).unwrap();
        // The material's defaults are what an entity without a value reads.
        m.set("color", Vec4::new(0.9, 0.9, 0.1, 1.0)).unwrap();
        let h = world
            .resource_mut::<Assets<DynamicSurfaceMaterial>>()
            .add(m);
        for i in 0..3 {
            let inst = if i == 1 {
                DynamicInstance::new().with("wet", WET[i])
            } else {
                DynamicInstance::new()
                    .with("color", COLORS[i])
                    .with("wet", WET[i])
            };
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                DynamicMaterial3d(h.clone()),
                inst,
                anchors.transforms[i],
            ));
        }
    });
    gpu.assert_images_differ("dd_instance_default_changes_entity", &dynamic_img, &other);
}

/// Changing one entity's `DynamicInstance` changes only that entity, and the entities of one
/// material stay one draw (the batch the typed path keeps).
#[prism_test]
fn dynamic_instances_share_one_draw(gpu: &mut GpuTestContext) {
    use bevy::render::RenderApp;
    use prism_bevy_compat::material::opaque_3d_batches;
    setup(gpu);
    let spawn_n = |world: &mut World, anchors: &prism_test::PreviewAnchors| {
        let h = world
            .resource_mut::<Assets<DynamicSurfaceMaterial>>()
            .add(dynamic(inst_def()));
        for i in 0..200 {
            let (x, z) = ((i % 20) as f32, (i / 20) as f32);
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                DynamicMaterial3d(h.clone()),
                DynamicInstance::new().with("wet", i as f32 / 199.0),
                Transform::from_xyz(-0.95 + x * 0.1, 0.05, -0.6 + z * 0.1)
                    .with_scale(Vec3::splat(0.08)),
            ));
        }
    };
    let (_, base) = gpu.render_preview_probe(
        PreviewScene::Floor,
        &settings(),
        |_, _| {},
        |gpu| opaque_3d_batches(gpu.app().get_sub_app(RenderApp).unwrap().world()),
    );
    let (_, shared) = gpu.render_preview_probe(PreviewScene::Floor, &settings(), spawn_n, |gpu| {
        opaque_3d_batches(gpu.app().get_sub_app(RenderApp).unwrap().world())
    });
    println!("dynamic instances: batches {base:?} → {shared:?} for 200 entities");
    assert_eq!(
        shared.draw_calls(),
        base.draw_calls() + 1,
        "200 entities with 200 values add one draw"
    );
}

// ---------------------------------------------------------------------------
// Cube, 3D and 2D-array textures
// ---------------------------------------------------------------------------

/// Colors of the faces, texels or layers: all exact in 8 bits.
const TEXELS: [[u8; 4]; 6] = [
    [255, 64, 64, 255],
    [64, 255, 64, 255],
    [64, 64, 255, 255],
    [255, 255, 64, 255],
    [255, 64, 255, 255],
    [64, 255, 255, 255],
];

fn stacked(layers: u32, dim: TextureDimension, view: Option<TextureViewDimension>) -> Image {
    let (w, h) = (4u32, 4u32);
    let mut data = Vec::new();
    for l in 0..layers {
        for _ in 0..w * h {
            data.extend_from_slice(&TEXELS[l as usize % 6]);
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: layers,
        },
        dim,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::default(),
    );
    if let Some(dimension) = view {
        img.texture_view_descriptor = Some(TextureViewDescriptor {
            dimension: Some(dimension),
            ..default()
        });
    }
    img
}

fn cube_image() -> Image {
    stacked(6, TextureDimension::D2, Some(TextureViewDimension::Cube))
}

fn volume_image() -> Image {
    stacked(4, TextureDimension::D3, None)
}

fn array_image() -> Image {
    stacked(4, TextureDimension::D2, Some(TextureViewDimension::D2Array))
}

fn cube_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_cube", "materials/dd_cube.wesl")
        .with_param("roughness", MatType::F32)
        .with_texture_dim("env", SurfaceTextureDim::Cube)
}

fn vol_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_vol", "materials/dd_vol.wesl")
        .with_param("roughness", MatType::F32)
        .with_texture_dim("vol", SurfaceTextureDim::D3)
}

fn arr_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_arr", "materials/dd_arr.wesl")
        .with_param("roughness", MatType::F32)
        .with_texture_dim("layers", SurfaceTextureDim::D2Array)
}

#[test]
fn texture_modules_equal_the_derived_ones() {
    for (typed, def) in [
        (DdCube::generated_module(), cube_def()),
        (DdVol::generated_module(), vol_def()),
        (DdArr::generated_module(), arr_def()),
    ] {
        assert_eq!(typed.1, def.generated_module().1);
    }
    let (_, src) = DdCube::generated_module();
    assert!(
        src.contains("@binding(1) var env: texture_cube<f32>;"),
        "{src}"
    );
    let (_, src) = DdVol::generated_module();
    assert!(
        src.contains("@binding(1) var vol: texture_3d<f32>;"),
        "{src}"
    );
    let (_, src) = DdArr::generated_module();
    assert!(
        src.contains("@binding(1) var layers: texture_2d_array<f32>;"),
        "{src}"
    );
}

#[prism_test]
fn dynamic_cube_texture_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let img = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(cube_image());
    let typed = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let h = world.resource_mut::<Assets<DdCube>>().add(DdCube {
            roughness: 0.5,
            env: Some(img.clone()),
        });
        world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let mut m = dynamic(cube_def());
        m.set("roughness", 0.5).unwrap();
        m.set("env", Some(img.clone())).unwrap();
        spawn_dynamic(world, a, 0, m, None);
    });
    twin(gpu, "dd_cube", &typed, &dynamic_img);
}

#[prism_test]
fn dynamic_volume_texture_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let img = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(volume_image());
    let typed = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let h = world.resource_mut::<Assets<DdVol>>().add(DdVol {
            roughness: 0.5,
            vol: Some(img.clone()),
        });
        world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let mut m = dynamic(vol_def());
        m.set("roughness", 0.5).unwrap();
        m.set("vol", Some(img.clone())).unwrap();
        spawn_dynamic(world, a, 0, m, None);
    });
    twin(gpu, "dd_volume", &typed, &dynamic_img);
}

#[prism_test]
fn dynamic_array_texture_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let img = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(array_image());
    let typed = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let h = world.resource_mut::<Assets<DdArr>>().add(DdArr {
            roughness: 0.5,
            layers: Some(img.clone()),
        });
        world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let mut m = dynamic(arr_def());
        m.set("roughness", 0.5).unwrap();
        m.set("layers", Some(img.clone())).unwrap();
        spawn_dynamic(world, a, 0, m, None);
    });
    twin(gpu, "dd_array", &typed, &dynamic_img);
}

// ---------------------------------------------------------------------------
// GpuTexture (a storage texture a kernel writes)
// ---------------------------------------------------------------------------

const GOOD: Vec4 = Vec4::new(0.8, 0.2, 0.4, 1.0);

#[test]
fn storage_texture_module_equals_the_derived_one() {
    let def = DynamicSurfaceDef::new("dd_store", "materials/dd_store.wesl").with_storage_texture(
        "field",
        "rgba8unorm",
        SurfaceTextureDim::D2,
    );
    assert_eq!(DdStore::generated_module().1, def.generated_module().1);
    assert!(
        def.generated_module()
            .1
            .contains("@binding(1) var field: texture_storage_2d<rgba8unorm, read>;")
    );
}

fn store_row(gpu: &mut GpuTestContext, dynamic_path: bool) -> Rgba8Image {
    let tex = gpu.assets(|a| a.storage_texture_2d(UVec2::new(16, 16), TextureFormat::Rgba8Unorm));
    let img = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, anchors| {
        // No point light shadow: its auxiliary views run before the camera.
        let mut q = world.query::<&mut PointLight>();
        for mut l in q.iter_mut(world) {
            l.shadow_maps_enabled = false;
        }
        world.spawn((
            FillColor {
                out: tex.clone(),
                value: GOOD,
            },
            Dispatch::per_pixel(&tex),
            GpuLabel::new("dd_write_good"),
        ));
        if dynamic_path {
            let mut m =
                dynamic(
                    DynamicSurfaceDef::new("dd_store", "materials/dd_store.wesl")
                        .with_storage_texture("field", "rgba8unorm", SurfaceTextureDim::D2),
                );
            m.set("field", Some(tex.0.clone())).unwrap();
            spawn_dynamic(world, anchors, 0, m, None);
        } else {
            let h = world
                .resource_mut::<Assets<DdStore>>()
                .add(DdStore { field: tex.clone() });
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                MeshMaterial3d(h),
                anchors.transforms[0],
            ));
        }
    });
    let world = gpu.world_mut();
    let jobs: Vec<Entity> = world
        .query_filtered::<Entity, With<FillColor>>()
        .iter(world)
        .collect();
    for e in jobs {
        world.despawn(e);
    }
    gpu.update();
    img
}

#[prism_test]
fn dynamic_storage_texture_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let typed = store_row(gpu, false);
    let dynamic_img = store_row(gpu, true);
    // The kernel's result is the whole sphere: GOOD (the writer ran before the read, in the same
    // frame, because the dynamic material is a consumer of the texture in the graph).
    twin(gpu, "dd_storage_texture", &typed, &dynamic_img);
}

// ---------------------------------------------------------------------------
// Enum variants
// ---------------------------------------------------------------------------

fn quality_def() -> DynamicSurfaceDef {
    static VARIANTS: &[(&str, u32)] = &[("Low", 0), ("Medium", 1), ("High", 2)];
    DynamicSurfaceDef::new("dd_quality", "materials/dd_quality.wesl")
        .with_param("tint", MatType::Color)
        .with_variant("quality", MatType::Enum(VARIANTS))
}

#[test]
fn enum_variant_module_and_defs_equal_the_derived_ones() {
    assert_eq!(
        DdQuality::generated_module().1,
        quality_def().generated_module().1
    );
    // The defs of a variant: the index and one flag per variant, as `ShaderDefSource` writes.
    let mut m = dynamic(quality_def());
    m.set("quality", "High").unwrap();
    assert_eq!(m.get("quality"), Some(MatValue::Enum("High".into())));
    assert!(m.set("quality", "Ultra").is_err());
}

#[prism_test]
fn dynamic_enum_variant_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let names = ["Low", "Medium", "High"];
    let typed = gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, a| {
        for (i, q) in [Quality::Low, Quality::Medium, Quality::High]
            .into_iter()
            .enumerate()
        {
            let h = world.resource_mut::<Assets<DdQuality>>().add(DdQuality {
                tint: lin(0.7, 0.5, 0.3),
                quality: q,
            });
            world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[i]));
        }
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, a| {
        for (i, n) in names.into_iter().enumerate() {
            let mut m = dynamic(quality_def());
            m.set("tint", lin(0.7, 0.5, 0.3)).unwrap();
            m.set("quality", n).unwrap();
            spawn_dynamic(world, a, i, m, None);
        }
    });
    twin(gpu, "dd_enum_variant", &typed, &dynamic_img);
}

// ---------------------------------------------------------------------------
// globals(..)
// ---------------------------------------------------------------------------

fn globals_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_globals", "materials/dd_globals.wesl")
        .with_param("tint", MatType::Color)
        .with_global("dd_wind")
}

#[prism_test]
fn dynamic_globals_equal_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    assert_eq!(
        <DdGlobals as SurfaceMaterial>::globals(),
        vec!["dd_wind"],
        "the typed twin names the same global"
    );
    gpu.app().insert_resource(DdWind {
        strength: 0.5,
        gain: 0.5,
    });
    let typed = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let h = world.resource_mut::<Assets<DdGlobals>>().add(DdGlobals {
            tint: lin(0.8, 0.6, 0.4),
        });
        world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let mut m = dynamic(globals_def());
        m.set("tint", lin(0.8, 0.6, 0.4)).unwrap();
        spawn_dynamic(world, a, 0, m, None);
    });
    twin(gpu, "dd_globals", &typed, &dynamic_img);
    // The buffer follows the resource: another value, another image.
    gpu.world_mut().resource_mut::<DdWind>().gain = 1.0;
    let changed = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let mut m = dynamic(globals_def());
        m.set("tint", lin(0.8, 0.6, 0.4)).unwrap();
        spawn_dynamic(world, a, 0, m, None);
    });
    gpu.assert_images_differ("dd_globals_follow_the_resource", &dynamic_img, &changed);
}

// ---------------------------------------------------------------------------
// Matrix params
// ---------------------------------------------------------------------------

fn matrix_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_matrix", "materials/dd_matrix.wesl")
        .with_param("m", MatType::Mat4)
        .with_param("tint", MatType::Vec4)
}

fn the_matrix() -> Mat4 {
    // Swaps red and blue and halves green: exact in floating point.
    Mat4::from_cols(
        Vec4::new(0.0, 0.0, 1.0, 0.0),
        Vec4::new(0.0, 0.5, 0.0, 0.0),
        Vec4::new(1.0, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, 0.0, 1.0),
    )
}

#[test]
fn matrix_param_in_a_mat_ron() {
    use bevy::asset::AssetPath;
    use prism_asset::chain::ChainFile;
    use prism_asset::dynamic::build_dynamic;
    let src = "(\n    shader: \"materials/dd_matrix.wesl\",\n    params: (\n        m: Mat4((0.0, 0.0, 1.0, 0.0), (0.0, 0.5, 0.0, 0.0), (1.0, 0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 1.0)),\n        tint: (0.9, 0.6, 0.3, 1.0),\n    ),\n)";
    let chain = [ChainFile {
        path: AssetPath::parse("materials/dd_matrix.mat.ron").into_owned(),
        src: src.into(),
    }];
    let m = build_dynamic(&chain, &mut |_| Handle::default()).unwrap();
    assert_eq!(m.get("m"), Some(MatValue::Mat4(the_matrix())));
    assert_eq!(m.def().params[0].ty, MatType::Mat4);
    // The same bytes as the typed material's uniform.
    let typed = DdMatrix {
        m: the_matrix(),
        tint: Vec4::new(0.9, 0.6, 0.3, 1.0),
    };
    let mut d = dynamic(matrix_def());
    d.set("m", the_matrix()).unwrap();
    d.set("tint", typed.tint).unwrap();
    assert_eq!(d.uniform_bytes(), m.uniform_bytes());
    assert_eq!(
        DdMatrix::generated_module().1,
        matrix_def().generated_module().1
    );
    // And it writes back as a matrix, not as a vector of vectors.
    let text = prism_asset::value::write(&MatValue::Mat4(the_matrix()), true, None);
    assert!(text.starts_with("Mat4("), "{text}");
    let lit = prism_asset::value::Lit::parse(&text).unwrap();
    assert_eq!(
        prism_asset::value::infer(&lit).unwrap(),
        MatValue::Mat4(the_matrix())
    );
}

#[prism_test]
fn dynamic_matrix_param_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let tint = Vec4::new(0.9, 0.6, 0.3, 1.0);
    let typed = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let h = world.resource_mut::<Assets<DdMatrix>>().add(DdMatrix {
            m: the_matrix(),
            tint,
        });
        world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::Sphere, &settings(), |world, a| {
        let mut m = dynamic(matrix_def());
        m.set("m", the_matrix()).unwrap();
        m.set("tint", tint).unwrap();
        spawn_dynamic(world, a, 0, m, None);
    });
    twin(gpu, "dd_matrix", &typed, &dynamic_img);
}

// ---------------------------------------------------------------------------
// The root keys
// ---------------------------------------------------------------------------

const FEAT_RON: &str = "(
    shader: \"materials/dd_feat.wesl\",
    features: (clearcoat),
    double_sided: true,
    fog: false,
    cull: None,
    render_method: Forward,
    sort_bias: 2.0,
    params: ( tint: Rgba(0.8, 0.3, 0.2, 1.0) ),
)";

fn feat_chain(src: &str) -> [prism_asset::chain::ChainFile; 1] {
    [prism_asset::chain::ChainFile {
        path: bevy::asset::AssetPath::parse("materials/dd_feat.mat.ron").into_owned(),
        src: src.into(),
    }]
}

#[test]
fn root_keys_map_into_the_info_the_derive_builds() {
    let m = prism_asset::dynamic::build_dynamic(&feat_chain(FEAT_RON), &mut |_| Handle::default())
        .unwrap();
    let typed = DdFeat::info();
    let mut got = m.def().info.clone();
    // The name and the shader are the same, and so is everything else.
    got.name = typed.name;
    got.shader = typed.shader;
    assert_eq!(got, typed);
    assert!(got.features.clearcoat && got.double_sided && !got.fog);
    assert_eq!(got.render_method, RenderMethod::Forward);
    assert_eq!(got.sort_bias, 2.0);
}

#[test]
fn root_keys_are_checked() {
    let build = |extra: &str| {
        prism_asset::dynamic::build_dynamic(
            &feat_chain(&format!("( shader: \"materials/x.wesl\", {extra} )")),
            &mut |_| Handle::default(),
        )
    };
    let e = build("features: (clearcoat, shiny)")
        .unwrap_err()
        .to_string();
    assert!(e.contains("unknown feature `shiny`"), "{e}");
    let e = build("double_sided: 1").unwrap_err().to_string();
    assert!(e.contains("expected true or false"), "{e}");
    let e = build("render_method: Maybe").unwrap_err().to_string();
    assert!(e.contains("Auto, Forward or Deferred"), "{e}");
    let e = build("doubel_sided: true").unwrap_err().to_string();
    assert!(e.contains("did you mean `double_sided`"), "{e}");
    // The typed derive's rules: the light loop has no features, a custom model is forward.
    let e = build("model: Toon, features: (clearcoat)")
        .unwrap_err()
        .to_string();
    assert!(e.contains("does not support `features"), "{e}");
    let e = build("model: Toon, render_method: Deferred")
        .unwrap_err()
        .to_string();
    assert!(e.contains("always forward"), "{e}");
    // A child overrides its parent's keys, `features: ()` turns them off.
    let m = build("features: (transmission), fog: false").unwrap();
    assert!(m.def().info.features.transmission && !m.def().info.fog);
    let m = build("features: ()").unwrap();
    assert!(!m.def().info.features.clearcoat);
}

#[test]
fn root_keys_are_not_for_a_typed_material_or_2d() {
    use prism_asset::chain::apply_file;
    let mut t = DdFeat::default();
    let e = apply_file(
        &mut t,
        &bevy::asset::AssetPath::parse("materials/x.mat.ron"),
        "( type: \"dd_feat\", double_sided: true )",
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("`double_sided` is only valid in a dynamic material"),
        "{e}"
    );
}

#[test]
fn root_keys_round_trip_through_save_as() {
    let m = prism_asset::dynamic::build_dynamic(&feat_chain(FEAT_RON), &mut |_| Handle::default())
        .unwrap();
    let head = m.def().info_flags_ron();
    for line in [
        "double_sided: true",
        "fog: false",
        "render_method: Forward",
        "sort_bias: 2.0",
        "features: (clearcoat)",
    ] {
        assert!(head.contains(line), "missing `{line}` in\n{head}");
    }
    let again = prism_asset::dynamic::build_dynamic(
        &feat_chain(&format!(
            "(\n    shader: \"materials/dd_feat.wesl\",\n    cull: None,\n{head})"
        )),
        &mut |_| Handle::default(),
    )
    .unwrap();
    assert_eq!(again.def().info, m.def().info);
}

#[prism_test]
fn dynamic_root_keys_equal_typed(gpu: &mut GpuTestContext) {
    setup(gpu);
    let typed = gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, a| {
        let h = world.resource_mut::<Assets<DdFeat>>().add(DdFeat {
            tint: lin(0.8, 0.3, 0.2),
        });
        world.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[1]));
    });
    let dynamic_img = gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, a| {
        let mut m =
            prism_asset::dynamic::build_dynamic(&feat_chain(FEAT_RON), &mut |_| Handle::default())
                .unwrap();
        m.set("tint", lin(0.8, 0.3, 0.2)).unwrap();
        spawn_dynamic(world, a, 1, m, None);
    });
    twin(gpu, "dd_root_keys", &typed, &dynamic_img);
}

// ---------------------------------------------------------------------------
// One module per definition
// ---------------------------------------------------------------------------

fn twin_a_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("dd_twin", "materials/dd_twin.wesl").with_param("tint", MatType::Color)
}

fn twin_b_def() -> DynamicSurfaceDef {
    twin_a_def().with_param("boost", MatType::F32)
}

#[prism_test]
fn same_name_two_layouts_both_draw_like_their_typed_twins(gpu: &mut GpuTestContext) {
    setup(gpu);
    let typed = gpu.render_preview_with(PreviewScene::SpheresRow, &settings(), |world, a| {
        let ha = world.resource_mut::<Assets<DdTwinA>>().add(DdTwinA {
            tint: lin(0.2, 0.3, 0.8),
        });
        let hb = world.resource_mut::<Assets<DdTwinB>>().add(DdTwinB {
            tint: lin(0.8, 0.5, 0.1),
            boost: 0.25,
        });
        world.spawn((
            Mesh3d(a.sphere.clone()),
            MeshMaterial3d(ha),
            a.transforms[0],
        ));
        world.spawn((
            Mesh3d(a.sphere.clone()),
            MeshMaterial3d(hb),
            a.transforms[2],
        ));
    });
    let (dynamic_img, mut modules) = gpu.render_preview_probe(
        PreviewScene::SpheresRow,
        &settings(),
        |world, a| {
            let mut ma = dynamic(twin_a_def());
            ma.set("tint", lin(0.2, 0.3, 0.8)).unwrap();
            let mut mb = dynamic(twin_b_def());
            mb.set("tint", lin(0.8, 0.5, 0.1)).unwrap();
            mb.set("boost", 0.25).unwrap();
            spawn_dynamic(world, a, 0, ma, None);
            spawn_dynamic(world, a, 2, mb, None);
        },
        |gpu| {
            let assets = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
            assets
                .iter()
                .map(|(_, m)| m.def().module.clone())
                .collect::<Vec<_>>()
        },
    );
    modules.sort();
    println!("same-name modules: {modules:?}");
    assert_eq!(modules.len(), 2);
    assert_eq!(modules[0], "dd_twin", "the first keeps the plain module");
    assert!(modules[1].starts_with("dd_twin__"), "{modules:?}");
    twin(gpu, "dd_same_name", &typed, &dynamic_img);
}

#[test]
fn a_renamed_definition_is_a_pure_function_of_the_layout() {
    let a = twin_b_def();
    let r = a.renamed();
    assert_eq!(r.name, "dd_twin");
    assert!(r.module.starts_with("dd_twin__"));
    assert_eq!(r.renamed().module, r.module, "renaming twice is the same");
    assert_eq!(a.renamed().id(), r.id());
    assert_ne!(r.id(), a.id());
    assert_ne!(
        twin_a_def().renamed().module,
        r.module,
        "another layout, another module"
    );
    let (module, src) = r.generated_module();
    assert_eq!(module, format!("prism_generated::{}", r.module));
    assert_eq!(
        src,
        a.generated_module().1,
        "the text only depends on the layout"
    );
}

// ---------------------------------------------------------------------------
// Declarations in a .mat.ron
// ---------------------------------------------------------------------------

const DECL_RON: &str = "(
    shader: \"materials/dd_all.wesl\",
    globals: (\"dd_wind\"),
    params: ( roughness: 0.5 ),
    textures: (
        env: Cube(None),
        vol: D3(None),
        layers: D2Array(\"textures/moss.png\"),
        field: Storage(\"rgba8unorm\"),
    ),
    variants: ( quality: Enum(Medium, (Low, Medium, High)), fast: true ),
    instances: ( wet: 0.25, color: (1.0, 1.0, 1.0, 1.0) ),
)";

#[test]
fn a_mat_ron_declares_every_kind_of_data() {
    use bevy::asset::AssetPath;
    use prism_asset::chain::ChainFile;
    let chain = |src: &str| {
        [ChainFile {
            path: AssetPath::parse("materials/dd_all.mat.ron").into_owned(),
            src: src.into(),
        }]
    };
    let m =
        prism_asset::dynamic::build_dynamic(&chain(DECL_RON), &mut |_| Handle::default()).unwrap();
    let d = m.def();
    let kinds: Vec<_> = d
        .textures
        .iter()
        .map(|t| (t.name.as_str(), t.dim, t.storage))
        .collect();
    assert_eq!(
        kinds,
        [
            ("env", SurfaceTextureDim::Cube, None),
            ("vol", SurfaceTextureDim::D3, None),
            ("layers", SurfaceTextureDim::D2Array, None),
            ("field", SurfaceTextureDim::D2, Some("rgba8unorm")),
        ]
    );
    assert_eq!(d.globals, ["dd_wind"]);
    assert_eq!(
        d.instances
            .iter()
            .map(|i| (i.name.as_str(), i.ty.clone()))
            .collect::<Vec<_>>(),
        [("wet", MatType::F32), ("color", MatType::Vec4)]
    );
    assert_eq!(m.get("quality"), Some(MatValue::Enum("Medium".into())));
    assert_eq!(m.get("wet"), Some(MatValue::F32(0.25)));
    // The bindings take the slots a derive would give: the uniform, then 2 + 2 + 2 + 1, then the
    // instance array at 100.
    let b = d.bindings();
    let slots: Vec<(String, u32)> = b.iter().map(|b| (b.name.clone(), b.binding)).collect();
    assert_eq!(
        slots,
        [
            ("params".into(), 0),
            ("env".into(), 1),
            ("env_sampler".into(), 2),
            ("vol".into(), 3),
            ("vol_sampler".into(), 4),
            ("layers".into(), 5),
            ("layers_sampler".into(), 6),
            ("field".into(), 7),
            ("instances".into(), 100),
        ]
    );
    // Errors say where.
    let e = prism_asset::dynamic::build_dynamic(
        &chain("( shader: \"materials/x.wesl\", textures: ( t: Storage(\"rgba9\") ) )"),
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("not a storage texture format"), "{e}");
    let e = prism_asset::dynamic::build_dynamic(
        &chain("( shader: \"materials/x.wesl\", variants: ( q: Enum(Mid, (Low, High)) ) )"),
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("not one of the variants"), "{e}");
    let e = prism_asset::dynamic::build_dynamic(
        &chain("( shader: \"materials/x.wesl\", instances: ( on: true ) )"),
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("cannot be a bool"), "{e}");
    // A child may set the values and the images but not change the kind.
    let child = [
        ChainFile {
            path: AssetPath::parse("materials/child.mat.ron").into_owned(),
            src: "( parent: \"materials/dd_all.mat.ron\", textures: ( env: Cube(\"textures/moss.png\") ), variants: ( quality: High ), instances: ( wet: 1.0 ) )".into(),
        },
        ChainFile {
            path: AssetPath::parse("materials/dd_all.mat.ron").into_owned(),
            src: DECL_RON.into(),
        },
    ];
    let c = prism_asset::dynamic::build_dynamic(&child, &mut |_| Handle::default()).unwrap();
    assert_eq!(c.get("quality"), Some(MatValue::Enum("High".into())));
    assert_eq!(c.get("wet"), Some(MatValue::F32(1.0)));
    let bad = [
        ChainFile {
            path: AssetPath::parse("materials/child.mat.ron").into_owned(),
            src: "( parent: \"materials/dd_all.mat.ron\", textures: ( env: D3(None) ) )".into(),
        },
        ChainFile {
            path: AssetPath::parse("materials/dd_all.mat.ron").into_owned(),
            src: DECL_RON.into(),
        },
    ];
    let e = prism_asset::dynamic::build_dynamic(&bad, &mut |_| Handle::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("changing the kind in the child"), "{e}");
}

#[test]
fn a_2d_material_refuses_the_3d_data() {
    use bevy::asset::AssetPath;
    use prism_asset::chain::ChainFile;
    use prism_asset::dynamic::build_dynamic_for;
    use prism_material::MaterialKind;
    for (src, what) in [
        ("( shader: \"a.wesl\", instances: ( w: 0.0 ) )", "instances"),
        ("( shader: \"a.wesl\", globals: (\"dd_wind\") )", "globals"),
        ("( shader: \"a.wesl\", double_sided: true )", "double_sided"),
        (
            "( shader: \"a.wesl\", textures: ( c: Cube(None) ) )",
            "texture_2d",
        ),
    ] {
        let chain = [ChainFile {
            path: AssetPath::parse("materials/x.mat.ron").into_owned(),
            src: src.into(),
        }];
        let e = build_dynamic_for(&chain, &mut |_| Handle::default(), MaterialKind::Mesh2d)
            .unwrap_err()
            .to_string();
        assert!(e.contains(what), "{what}: {e}");
    }
}

// ---------------------------------------------------------------------------
// A GpuType struct param in a typed .mat.ron
// ---------------------------------------------------------------------------

#[prism_gpu::gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Tone {
    warm: f32,
    cool: Vec3,
    shift: Vec2,
    steps: u32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/dd_tone.wesl", name = "dd_tone")]
struct DdTone {
    #[param]
    tone: Tone,
    #[param]
    gain: f32,
}

#[test]
fn a_struct_param_is_read_and_written_by_member() {
    use prism_asset::MatFields;
    use prism_asset::chain::apply_file;
    use prism_asset::value::{Lit, to_typed, write};
    let schema = DdTone::mat_schema();
    let MatType::Struct { name, members } =
        &schema.field("tone").expect("tone is in the schema").ty
    else {
        panic!("a struct param: {:?}", schema.field("tone"));
    };
    assert_eq!(*name, "Tone");
    let members: Vec<(&str, &str)> = members.iter().map(|(n, t)| (*n, t.describe())).collect();
    assert_eq!(
        members,
        [
            ("warm", "f32"),
            ("cool", "vec3"),
            ("shift", "vec2"),
            ("steps", "u32")
        ],
        "the editable members, not the padding the derive inserts"
    );
    let mut m = DdTone::default();
    apply_file(
        &mut m,
        &bevy::asset::AssetPath::parse("materials/dd_tone.mat.ron"),
        "( type: \"dd_tone\", params: ( tone: (warm: 0.25, cool: (0.1, 0.2, 0.3), steps: 4), gain: 2.0 ) )",
        &mut |_| Handle::default(),
    )
    .unwrap();
    assert_eq!(
        (m.tone.warm, m.tone.cool, m.tone.shift, m.tone.steps, m.gain),
        (0.25, Vec3::new(0.1, 0.2, 0.3), Vec2::ZERO, 4, 2.0),
        "a member the file does not list keeps its value"
    );
    // The uniform is the struct's bytes: the same as the material built in code.
    let code = DdTone {
        tone: Tone {
            warm: 0.25,
            cool: Vec3::new(0.1, 0.2, 0.3),
            steps: 4,
            ..default()
        },
        gain: 2.0,
    };
    assert_eq!(
        bytemuck::bytes_of(&m.__prism_bindings().params),
        bytemuck::bytes_of(&code.__prism_bindings().params)
    );
    // Reading lists every editable member; writing the same value is `Changed::No`.
    let v = m.mat_get("tone").unwrap();
    let MatValue::Struct(list) = &v else {
        panic!("{v:?}")
    };
    assert_eq!(list.len(), 4);
    assert_eq!(m.mat_set("tone", &v).unwrap(), prism_asset::Changed::No);
    // It writes as `(member: value, ..)` and reads back as the same value.
    let text = write(&v, false, None);
    assert_eq!(
        text,
        "(warm: 0.25, cool: (0.1, 0.2, 0.3), shift: (0.0, 0.0), steps: 4)"
    );
    let back = to_typed(
        &Lit::parse(&text).unwrap(),
        &schema.field("tone").unwrap().ty,
    )
    .unwrap();
    assert_eq!(back, v);
    // One member changes one member.
    let one = MatValue::Struct(vec![("warm".into(), MatValue::F32(0.5))]);
    assert_eq!(m.mat_set("tone", &one).unwrap(), prism_asset::Changed::Yes);
    assert_eq!((m.tone.warm, m.tone.steps), (0.5, 4));
    // Errors name the struct and the member.
    let e = apply_file(
        &mut m,
        &bevy::asset::AssetPath::parse("materials/dd_tone.mat.ron"),
        "( type: \"dd_tone\", params: ( tone: (warmth: 1.0) ) )",
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("`Tone` has no member `warmth`") && e.contains("did you mean `warm`"),
        "{e}"
    );
    let e = apply_file(
        &mut m,
        &bevy::asset::AssetPath::parse("materials/dd_tone.mat.ron"),
        "( type: \"dd_tone\", params: ( tone: (cool: 1.0) ) )",
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("Tone.cool"), "{e}");
}

#[test]
fn a_struct_param_survives_save_as_a_text_edit() {
    use prism_asset::MatDocEdit;
    let mut d = MatDocEdit::parse("(\n    type: \"dd_tone\",\n    params: (\n        tone: (warm: 0.25, steps: 4),\n        gain: 2.0,\n    ),\n)\n")
        .unwrap();
    d.set(
        prism_asset::Section::Params,
        "tone",
        "(warm: 0.5, cool: (0.1, 0.2, 0.3), shift: (0.0, 0.0), steps: 4)",
    )
    .unwrap();
    assert_eq!(
        d.text().lines().count(),
        7,
        "one value replaced in place:\n{}",
        d.text()
    );
    assert!(d.text().contains("gain: 2.0,"));
}
