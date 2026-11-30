//! `.mat.ron` for the 2D types (prism-0cz.43; `2d` feature): `SurfaceMaterial2d` and
//! `SpriteSurface` load from files (typed, with `parent` inheritance), draw exactly what the same
//! material built in Rust draws, show up in `SurfaceMaterialTypes` / `SurfaceMaterialRegistry`
//! (the inspector's tables) and save back to the file like a 3D material. And the dynamic 2D
//! material (`shader:` instead of `type:`): the same pixels as the typed twin (0/255) with a
//! variant, `blend`, `depth_bias` and a `vertex2d()` hook, `set` without a new pipeline, two
//! layouts in one frame, save-back, and the errors of the 3D-only keys.
//!
//!   cargo test -p prism_asset --features 2d,prism_test/2d --test mat2d

use std::sync::Arc;

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use bevy::sprite_render::SpriteMaterial;
use prism_asset::chain::ChainFile;
use prism_asset::dynamic::build_dynamic_for;
use prism_asset::prelude::*;
use prism_asset::{
    DynamicDefs2d, MatSaveStore, MatStore, MatValue, SurfaceMaterialRegistry, save_material,
    strong_handle,
};
use prism_bevy_compat::pipelines;
use prism_bevy_compat::schedule::RenderApp;
use prism_material::prelude::*;
use prism_material::{MaterialKind, SurfaceMaterialTypes};
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene2d, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/paint2d.wesl")]
struct Paint2d {
    #[param]
    tint: LinearRgba,
    #[texture]
    pattern: Option<Handle<Image>>,
    #[variant]
    stripes: bool,
}

impl Default for Paint2d {
    fn default() -> Self {
        Self {
            tint: LinearRgba::WHITE,
            pattern: None,
            stripes: false,
        }
    }
}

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

impl Default for Dissolve {
    fn default() -> Self {
        Self {
            amount: 0.0,
            edge: LinearRgba::BLACK,
            noise: Handle::default(),
            glow: false,
        }
    }
}

/// Typed twin of `grad2d_dyn.mat.ron`.
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/grad2d.wesl", depth_bias = 2.0)]
struct Grad2d {
    #[param]
    tint: LinearRgba,
    #[blend]
    blend: Blend,
}

/// Typed twin of `shift2d.mat.ron`.
#[derive(SurfaceMaterial2d, Asset, TypePath, Clone, Debug)]
#[material2d(shader = "materials/shift2d.wesl")]
struct Shift2d {
    #[param]
    tint: LinearRgba,
    #[param]
    offset: Vec2,
}

fn setup(app: &mut App) {
    app.add_plugins(PrismMaterialPlugin)
        .add_surface_material_2d_asset::<Paint2d>()
        .add_sprite_surface_asset::<Dissolve>()
        .add_surface_material_2d::<Grad2d>()
        .add_surface_material_2d::<Shift2d>()
        .add_plugins(DynamicSurfaceMaterial2dPlugin);
}

fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(path, 600, |w| {
        let s = w.resource::<AssetServer>();
        if let LoadState::Failed(e) = s.load_state(id) {
            panic!("{path}: {e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    h
}

fn orange() -> Paint2d {
    Paint2d {
        tint: Color::srgb(0.9, 0.5, 0.2).into(),
        pattern: None,
        stripes: true,
    }
}

fn quad(gpu: &mut GpuTestContext, handle: Handle<Paint2d>) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        world.spawn((
            Mesh2d(a.quad.clone()),
            MeshMaterial2d(handle),
            a.transforms[0],
        ));
    })
}

#[prism_test]
fn mat2d_file_equals_code_and_inherits(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let file: Handle<Paint2d> = load(gpu, "materials/paint2d.mat.ron");
    let child: Handle<Paint2d> = load(gpu, "materials/paint2d_blue.mat.ron");
    let code = gpu
        .world_mut()
        .resource_mut::<Assets<Paint2d>>()
        .add(orange());
    let from_file = quad(gpu, file);
    let from_code = quad(gpu, code);
    gpu.assert_images_match(
        "mat2d_file_vs_code",
        &from_code,
        &from_file,
        Tolerance::Exact,
    );
    gpu.assert_golden("mat2d_paint_file", &from_file, Tolerance::Exact);
    // The child inherits `stripes: true` and changes the color.
    let blue = quad(gpu, child.clone());
    gpu.assert_images_differ("mat2d_child_control", &from_file, &blue);
    let c = gpu
        .world()
        .resource::<Assets<Paint2d>>()
        .get(&child)
        .unwrap()
        .clone();
    assert!(c.stripes, "inherited from the parent");
    assert_eq!(c.tint, LinearRgba::from(Srgba::new(0.2, 0.4, 0.9, 1.0)));
    let logs = gpu.logs_containing("unresolved import");
    assert!(logs.is_empty(), "{logs:?}");
}

fn gradient(world: &mut World) -> Handle<Image> {
    use bevy::asset::RenderAssetUsages;
    use bevy::image::ImageSampler;
    use prism_bevy_compat::render::{Extent3d, TextureDimension, TextureFormat};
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

#[prism_test]
fn mat2d_sprite_file_equals_code(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let file: Handle<Dissolve> = load(gpu, "sprites/dissolve.mat.ron");
    let render = |gpu: &mut GpuTestContext, from_file: bool| {
        let file = file.clone();
        gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
            let noise = gradient(world);
            let m = if from_file {
                // The noise texture is the only field the file does not hold.
                let mut assets = world.resource_mut::<Assets<Dissolve>>();
                let mut d = assets.get(&file).unwrap().clone();
                d.noise = noise;
                assets.add(d)
            } else {
                world.resource_mut::<Assets<Dissolve>>().add(Dissolve {
                    amount: 0.5,
                    edge: LinearRgba::rgb(0.0, 1.0, 1.0),
                    noise,
                    glow: true,
                })
            };
            world.spawn((
                Sprite {
                    image: a.white.clone(),
                    color: Color::srgb(1.0, 0.5, 0.25),
                    custom_size: Some(Vec2::splat(64.0)),
                    ..default()
                },
                SpriteMaterial(m),
                a.transforms[0],
            ));
        })
    };
    let code = render(gpu, false);
    let from_file = render(gpu, true);
    gpu.assert_images_match(
        "mat2d_sprite_file_vs_code",
        &code,
        &from_file,
        Tolerance::Exact,
    );
    gpu.assert_golden("mat2d_sprite_file", &from_file, Tolerance::Exact);
    // The `glow: true` variant came from the file: the edge band right after the cut.
    assert_eq!(&from_file.pixel(65, 64)[..3], &[0, 255, 255]);
}

#[prism_test]
fn mat2d_types_are_registered_for_the_inspector(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let types = gpu.world().resource::<SurfaceMaterialTypes>().clone();
    let paint = types.by_name("paint2d").expect("2D material registered");
    let sprite = types.by_name("dissolve").expect("sprite registered");
    assert_eq!(paint.kind, MaterialKind::Mesh2d);
    assert_eq!(sprite.kind, MaterialKind::Sprite);
    assert!(paint.kind.is_2d() && sprite.kind.is_2d());
    let reg = gpu.world().resource::<SurfaceMaterialRegistry>().clone();
    assert_eq!(
        reg.by_name("paint2d").map(|e| e.kind),
        Some(MaterialKind::Mesh2d)
    );
    // `type:` accepts the Rust path as well as the name (decision P1).
    assert!(reg.by_name(<Paint2d as TypePath>::type_path()).is_some());

    // The inspector's read/write by name and the users of an asset.
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Paint2d>>()
        .add(orange());
    let id = h.id().untyped();
    let e = gpu
        .world_mut()
        .spawn((Mesh2d::default(), MeshMaterial2d(h.clone())))
        .id();
    assert_eq!((paint.users)(gpu.world_mut(), id), vec![e]);
    let changed = (paint.set)(
        gpu.world_mut(),
        id,
        "tint",
        &MatValue::Color(LinearRgba::RED),
    );
    assert_eq!(changed.unwrap(), prism_asset::Changed::Yes);
    let snap = (paint.snapshot)(gpu.world(), id).unwrap();
    assert!(snap.contains(&("tint", MatValue::Color(LinearRgba::RED))));
    // A strong handle to the live asset (the inspector's preview and swaps).
    assert!(strong_handle(gpu.world_mut(), id).is_some());

    let s = gpu
        .world_mut()
        .resource_mut::<Assets<Dissolve>>()
        .add(Dissolve::default());
    let se = gpu
        .world_mut()
        .spawn((Sprite::default(), SpriteMaterial(s.clone())))
        .id();
    assert_eq!((sprite.users)(gpu.world_mut(), s.id().untyped()), vec![se]);
}

struct MemStore(HotAssets);

impl MatStore for MemStore {
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String> {
        self.0
            .read(&path.path().to_string_lossy())
            .ok_or_else(|| format!("{path}: does not exist"))
    }
    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String> {
        self.0.write(&path.path().to_string_lossy(), text);
        Ok(())
    }
}

/// Save-back works for the 2D types too: one edited value is one changed line and comments are
/// kept.
#[test]
fn mat2d_save_back_changes_one_line() {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    setup(gpu.app());
    let fs = gpu.hot_assets().unwrap().clone();
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    let path = "materials/paint2d.mat.ron";
    let original = fs.read(path).unwrap();
    let h: Handle<Paint2d> = load(&mut gpu, path);
    // No edits: nothing written.
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "{:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);

    let id = h.id().untyped();
    let entry = gpu
        .world()
        .resource::<SurfaceMaterialRegistry>()
        .by_id(id)
        .cloned()
        .unwrap();
    let red = MatValue::Color(LinearRgba::rgb(1.0, 0.0, 0.0));
    (entry.set)(gpu.world_mut(), id, "tint", &red).unwrap();
    let r = save_material(gpu.world_mut(), id).unwrap();
    assert_eq!(r.written, ["tint"]);
    let saved = fs.read(path).unwrap();
    let changed = original
        .lines()
        .zip(saved.lines())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 1, "{saved}");
    assert!(saved.contains("// orange"), "comment lost:\n{saved}");
}

// ---------------------------------------------------------------------------
// Dynamic 2D material
// ---------------------------------------------------------------------------

fn dyn_quad(gpu: &mut GpuTestContext, handle: Handle<DynamicSurfaceMaterial2d>) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        world.spawn((
            Mesh2d(a.quad.clone()),
            DynamicMaterial2d(handle),
            a.transforms[0],
        ));
    })
}

#[prism_test]
fn dynamic_2d_file_equals_typed(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let file: Handle<DynamicSurfaceMaterial2d> = load(gpu, "materials/paint2d_dyn.mat.ron");
    {
        let d = gpu
            .world()
            .resource::<Assets<DynamicSurfaceMaterial2d>>()
            .get(&file)
            .unwrap();
        assert_eq!(d.def().name, "paint2d");
        assert_eq!(d.def().ui, vec![("tint".to_string(), (0.0, 1.0))]);
    }
    let typed = gpu
        .world_mut()
        .resource_mut::<Assets<Paint2d>>()
        .add(orange());
    let from_typed = quad(gpu, typed);
    let from_file = dyn_quad(gpu, file.clone());
    gpu.assert_images_match(
        "dynamic_2d_vs_typed",
        &from_typed,
        &from_file,
        Tolerance::Exact,
    );
    // The same golden as the typed file (same scene, same material).
    gpu.assert_golden("mat2d_paint_file", &from_file, Tolerance::Exact);
    // The definition registry has it, apart from the 3D one.
    let defs = gpu.world().resource::<DynamicDefs2d>();
    assert!(defs.get("paint2d").is_some());
    let logs = gpu.logs_containing("unresolved import");
    assert!(logs.is_empty(), "{logs:?}");

    // A runtime `set` changes the pixels without a new pipeline; the control (`set_variant`)
    // does create one.
    let count = |gpu: &mut GpuTestContext| {
        let render = gpu.app().get_sub_app(RenderApp).expect("render world");
        pipelines::snapshot(render.world()).count("prism_material_paint2d_2d")
    };
    let before = count(gpu);
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial2d>>()
        .get_mut(&file)
        .unwrap()
        .set("tint", LinearRgba::rgb(0.1, 0.9, 0.2))
        .unwrap();
    let green = dyn_quad(gpu, file.clone());
    gpu.assert_images_differ("dynamic_2d_set_control", &from_file, &green);
    assert_eq!(count(gpu), before, "a `set` is not a new pipeline");
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial2d>>()
        .get_mut(&file)
        .unwrap()
        .set_variant("stripes", false)
        .unwrap();
    let plain = dyn_quad(gpu, file);
    gpu.assert_images_differ("dynamic_2d_variant_control", &green, &plain);
    assert!(count(gpu) > before, "a new variant is a new pipeline");
}

fn grad_typed(gpu: &mut GpuTestContext, blend: Blend) -> Rgba8Image {
    gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        let h = world.resource_mut::<Assets<Grad2d>>().add(Grad2d {
            tint: Color::srgb(0.9, 0.5, 0.2).into(),
            blend,
        });
        world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(h), a.transforms[0]));
    })
}

#[prism_test]
fn dynamic_2d_blend_depth_bias_and_inheritance(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let alpha: Handle<DynamicSurfaceMaterial2d> = load(gpu, "materials/grad2d_dyn.mat.ron");
    let masked: Handle<DynamicSurfaceMaterial2d> = load(gpu, "materials/grad2d_masked.mat.ron");
    {
        let assets = gpu.world().resource::<Assets<DynamicSurfaceMaterial2d>>();
        let a = assets.get(&alpha).unwrap();
        assert_eq!(a.blend(), Blend::AlphaBlend);
        assert_eq!(a.depth_bias(), 2.0);
        let m = assets.get(&masked).unwrap();
        assert_eq!(m.blend(), Blend::Masked(0.5));
        assert_eq!(m.depth_bias(), 2.0, "inherited from the parent");
    }
    let t_alpha = grad_typed(gpu, Blend::AlphaBlend);
    let d_alpha = dyn_quad(gpu, alpha);
    gpu.assert_images_match(
        "dynamic_2d_alpha_blend",
        &t_alpha,
        &d_alpha,
        Tolerance::Exact,
    );
    let t_masked = grad_typed(gpu, Blend::Masked(0.5));
    let d_masked = dyn_quad(gpu, masked);
    gpu.assert_images_match("dynamic_2d_masked", &t_masked, &d_masked, Tolerance::Exact);
    gpu.assert_images_differ("dynamic_2d_blend_control", &d_alpha, &d_masked);
}

#[prism_test]
fn dynamic_2d_vertex_hook_and_two_layouts_in_one_frame(gpu: &mut GpuTestContext) {
    setup(gpu.app());
    let shift: Handle<DynamicSurfaceMaterial2d> = load(gpu, "materials/shift2d.mat.ron");
    let paint: Handle<DynamicSurfaceMaterial2d> = load(gpu, "materials/paint2d_dyn.mat.ron");
    // `vertex2d()` moves the quad by (16, -8): the same as moving it by its transform.
    let hooked = dyn_quad(gpu, shift.clone());
    let moved = gpu.render_preview_2d(PreviewScene2d::Quad, |world, a| {
        let h = world.resource_mut::<Assets<Shift2d>>().add(Shift2d {
            tint: Color::srgb(0.9, 0.5, 0.2).into(),
            offset: Vec2::ZERO,
        });
        world.spawn((
            Mesh2d(a.quad.clone()),
            MeshMaterial2d(h),
            a.transforms[0].with_translation(Vec3::new(16.0, -8.0, 0.0)),
        ));
    });
    gpu.assert_images_match("dynamic_2d_vertex_hook", &moved, &hooked, Tolerance::Exact);
    // Two dynamic layouts (`shift2d`: 2 params; `paint2d`: 1 param + texture + variant) in the
    // same frame = the typed twins.
    let row = |gpu: &mut GpuTestContext, dynamic: bool| {
        let (shift, paint) = (shift.clone(), paint.clone());
        gpu.render_preview_2d(PreviewScene2d::SpriteRow, move |world, a| {
            if dynamic {
                world.spawn((
                    Mesh2d(a.quad.clone()),
                    DynamicMaterial2d(shift),
                    a.transforms[0],
                ));
                world.spawn((
                    Mesh2d(a.quad.clone()),
                    DynamicMaterial2d(paint),
                    a.transforms[2],
                ));
            } else {
                let s = world.resource_mut::<Assets<Shift2d>>().add(Shift2d {
                    tint: Color::srgb(0.9, 0.5, 0.2).into(),
                    offset: Vec2::new(16.0, -8.0),
                });
                let p = world.resource_mut::<Assets<Paint2d>>().add(orange());
                world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(s), a.transforms[0]));
                world.spawn((Mesh2d(a.quad.clone()), MeshMaterial2d(p), a.transforms[2]));
            }
        })
    };
    let typed = row(gpu, false);
    let dynamic = row(gpu, true);
    gpu.assert_images_match("dynamic_2d_two_layouts", &typed, &dynamic, Tolerance::Exact);
}

fn chain(files: &[(&str, &str)]) -> Vec<ChainFile> {
    files
        .iter()
        .map(|(p, s)| ChainFile {
            path: AssetPath::parse(p).into_owned(),
            src: (*s).into(),
        })
        .collect()
}

#[test]
fn dynamic_2d_rejects_the_3d_only_keys() {
    for key in [
        "model: Lit",
        "cull: Back",
        "reads_scene_color: true",
        "prepass: false",
        "shadows: false",
        "oit: false",
    ] {
        let src = format!("(\n    shader: \"materials/a.wesl\",\n    {key},\n)");
        let e = build_dynamic_for(
            &chain(&[("materials/a.mat.ron", &src)]),
            &mut |_| Handle::default(),
            MaterialKind::Mesh2d,
        )
        .unwrap_err()
        .to_string();
        assert!(e.contains("materials/a.mat.ron:3:5"), "{key}: {e}");
        assert!(e.contains("is not valid in a 2D material"), "{key}: {e}");
    }
    // 2D only has three blends.
    let e = build_dynamic_for(
        &chain(&[(
            "materials/a.mat.ron",
            "( shader: \"materials/a.wesl\", blend: Additive )",
        )]),
        &mut |_| Handle::default(),
        MaterialKind::Mesh2d,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("Opaque, Masked(c) and AlphaBlend"), "{e}");
    // And `depth_bias` is 2D only.
    let e = build_dynamic_for(
        &chain(&[(
            "materials/a.mat.ron",
            "( shader: \"materials/a.wesl\", depth_bias: 1.0 )",
        )]),
        &mut |_| Handle::default(),
        MaterialKind::Mesh3d,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("only valid in a 2D material"), "{e}");
    // A typed file rejects them too.
    let mut paint = Paint2d::default();
    let e = prism_asset::chain::apply_file(
        &mut paint,
        &AssetPath::parse("materials/p.mat.ron"),
        "( type: \"paint2d\", depth_bias: 1.0 )",
        &mut |_| Handle::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("only valid in a dynamic material"), "{e}");
}

/// Save-back of a dynamic 2D material: one edited value is one changed line, and "Save as" of
/// one made in code writes `shader:`, `depth_bias` and every field.
#[test]
fn dynamic_2d_save_back() {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP (no GPU adapter)");
        return;
    };
    setup(gpu.app());
    let fs = gpu.hot_assets().unwrap().clone();
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    let path = "materials/grad2d_dyn.mat.ron";
    let original = fs.read(path).unwrap();
    let h: Handle<DynamicSurfaceMaterial2d> = load(&mut gpu, path);
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "{:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial2d>>()
        .get_mut(&h)
        .unwrap()
        .set("tint", LinearRgba::rgb(1.0, 0.0, 0.0))
        .unwrap();
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["tint"]);
    let saved = fs.read(path).unwrap();
    let changed = original
        .lines()
        .zip(saved.lines())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 1, "{saved}");
    assert!(
        saved.contains("// A dynamic 2D material"),
        "comment lost:\n{saved}"
    );

    // "Save as" of a material built in code.
    let def = prism_asset::DynamicSurfaceDef::new("grad2d", "materials/grad2d.wesl")
        .with_param("tint", prism_asset::MatType::Color)
        .with_info(|i| i.sort_bias = 2.0);
    let mut m = DynamicSurfaceMaterial2d::new(def).unwrap();
    m.set("tint", LinearRgba::rgb(0.2, 0.4, 0.6)).unwrap();
    m.set_blend(Blend::AlphaBlend);
    let id = gpu
        .world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial2d>>()
        .add(m)
        .id();
    prism_asset::save_material_as(gpu.world_mut(), id.untyped(), "materials/new2d.mat.ron")
        .unwrap();
    let text = fs.read("materials/new2d.mat.ron").unwrap();
    assert!(text.contains("shader: \"materials/grad2d.wesl\""), "{text}");
    assert!(text.contains("depth_bias: 2.0"), "{text}");
    assert!(
        !text.contains("model:") && !text.contains("cull:"),
        "{text}"
    );
    assert!(text.contains("blend: AlphaBlend"), "{text}");
    // And it loads back as the same 2D material.
    let again: Handle<DynamicSurfaceMaterial2d> = load(&mut gpu, "materials/new2d.mat.ron");
    let a = gpu
        .world()
        .resource::<Assets<DynamicSurfaceMaterial2d>>()
        .get(&again)
        .unwrap();
    assert_eq!(a.blend(), Blend::AlphaBlend);
    assert_eq!(a.depth_bias(), 2.0);
}
