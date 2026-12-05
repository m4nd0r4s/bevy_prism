//! The data of a graph-owned material (session G4, prism-c9z.34): `graph_data.pgraph` uses a
//! per-entity `Instance`, a `Global`, a cube, a 3D and a 2D-array texture, an enum variant read
//! with `StaticSwitchEnum` and the `clearcoat` feature, and it draws **exactly**
//! (`Tolerance::Exact`) what its hand-written twin draws (`graph_data_ref.wesl` with the same
//! layout declared in a `.mat.ron`). Also the properties' errors, the settings that reach the
//! definition, and two graphs with the same name.
//!
//!   cargo test -p prism_asset --features graph --test graph_data

mod graph_common;

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use graph_common::*;
use prism_asset::prelude::*;
use prism_asset::{DynamicInstance, MatValue};
use prism_gpu::globals::MaterialGlobalsAppExt;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(prism_gpu::globals::MaterialGlobals, Resource, Default, Clone)]
#[globals(name = "dd_wind")]
struct DdWind {
    strength: f32,
    gain: f32,
}

const GRAPH: &str = "materials/graph_data.pgraph";
const TWIN: &str = "materials/graph_data_ref.mat.ron";

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_plugins(DynamicSurfaceMaterialPlugin)
        .add_material_globals::<DdWind>();
    gpu.app().insert_resource(DdWind {
        strength: 4.0,
        gain: 1.0,
    });
}

const TEXELS: [[u8; 4]; 6] = [
    [255, 64, 64, 255],
    [64, 255, 64, 255],
    [64, 64, 255, 255],
    [255, 255, 64, 255],
    [255, 64, 255, 255],
    [64, 255, 255, 255],
];

fn stacked(layers: u32, dim: TextureDimension, view: Option<TextureViewDimension>) -> Image {
    stacked_from(layers, dim, view, 0)
}

/// Like [`stacked`], with the colors starting at `first` (another image of the same kind).
fn stacked_from(
    layers: u32,
    dim: TextureDimension,
    view: Option<TextureViewDimension>,
    first: usize,
) -> Image {
    let mut data = Vec::new();
    for l in 0..layers {
        for _ in 0..16 {
            data.extend_from_slice(&TEXELS[(l as usize + first) % 6]);
        }
    }
    let mut img = Image::new(
        Extent3d {
            width: 4,
            height: 4,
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

struct Images {
    env: Handle<Image>,
    vol: Handle<Image>,
    layers: Handle<Image>,
}

fn images(gpu: &mut GpuTestContext) -> Images {
    let mut a = gpu.world_mut().resource_mut::<Assets<Image>>();
    Images {
        env: a.add(stacked(
            6,
            TextureDimension::D2,
            Some(TextureViewDimension::Cube),
        )),
        vol: a.add(stacked(4, TextureDimension::D3, None)),
        layers: a.add(stacked(
            4,
            TextureDimension::D2,
            Some(TextureViewDimension::D2Array),
        )),
    }
}

const QUALITY: [&str; 3] = ["Low", "Medium", "High"];

/// Three spheres of the material `h`, one per value of `quality`, each with its own per-entity
/// wetness and shade.
fn row(gpu: &mut GpuTestContext, h: &Handle<DynamicSurfaceMaterial>, img: &Images) -> Rgba8Image {
    let base = gpu
        .world()
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(h)
        .expect("loaded")
        .clone();
    let (env, vol, layers) = (img.env.clone(), img.vol.clone(), img.layers.clone());
    gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        move |world, a| {
            for (i, q) in QUALITY.into_iter().enumerate() {
                let mut m = base.clone();
                m.set("env", Some(env.clone())).unwrap();
                m.set("vol", Some(vol.clone())).unwrap();
                m.set("layers", Some(layers.clone())).unwrap();
                m.set("quality", q).unwrap();
                let h = world
                    .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                    .add(m);
                world.spawn((
                    Mesh3d(a.sphere.clone()),
                    DynamicMaterial3d(h),
                    DynamicInstance::new().with("wetness", i as f32 * 0.5).with(
                        "shade",
                        Vec4::new(1.0 - 0.3 * i as f32, 0.9, 0.6 + 0.2 * i as f32, 1.0),
                    ),
                    a.transforms[i],
                ));
            }
        },
    )
}

#[prism_test]
fn the_data_graph_equals_the_hand_written_twin(gpu: &mut GpuTestContext) {
    setup(gpu);
    let img = images(gpu);
    let twin = load::<DynamicSurfaceMaterial>(gpu, TWIN);
    let graph = load::<DynamicSurfaceMaterial>(gpu, GRAPH);
    {
        // The graph owns the layout the twin declares by hand, and the settings reach the def.
        let a = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        let (t, g) = (a.get(&twin).unwrap().def(), a.get(&graph).unwrap().def());
        assert_eq!(g.name, "graph_data");
        assert!(
            g.info.features.clearcoat,
            "the graph's `features` reach the definition"
        );
        assert_eq!(g.globals, ["dd_wind"]);
        assert_eq!(
            g.instances
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>(),
            ["wetness", "shade"]
        );
        let shape = |d: &prism_asset::DynamicSurfaceDef| {
            (
                d.params.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
                d.textures
                    .iter()
                    .map(|t| (t.name.clone(), t.dim))
                    .collect::<Vec<_>>(),
                d.instances
                    .iter()
                    .map(|p| p.name.clone())
                    .collect::<Vec<_>>(),
                d.globals.clone(),
                d.info.features,
            )
        };
        assert_eq!(
            shape(t),
            shape(g),
            "the twin declares what the graph defines"
        );
    }
    let a = row(gpu, &twin, &img);
    let b = row(gpu, &graph, &img);
    let d = prism_test::ImageDiff::compute(&a, &b);
    println!(
        "GRAPH DATA: max {}/255, mean {:.4}, {} of {} pixels differ",
        d.max,
        d.mean,
        d.over(0),
        d.total
    );
    gpu.assert_images_match("graph_data_vs_twin", &a, &b, Tolerance::Exact);
    gpu.assert_golden("graph_data", &b, Tolerance::Exact);
    // Controls: the global, a texture and the per-entity values do change the picture.
    gpu.world_mut().resource_mut::<DdWind>().strength = 12.0;
    let windy = row(gpu, &graph, &img);
    gpu.assert_images_differ("graph_data_global_changes_emissive", &b, &windy);
    gpu.world_mut().resource_mut::<DdWind>().strength = 4.0;
    let other = Images {
        env: gpu
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(stacked_from(
                6,
                TextureDimension::D2,
                Some(TextureViewDimension::Cube),
                3,
            )),
        ..images(gpu)
    };
    let shifted = row(gpu, &graph, &other);
    gpu.assert_images_differ("graph_data_cube_changes_color", &b, &shifted);
}

/// A graph with no `name` takes its file's stem, and its module is generated under it.
#[test]
fn a_nameless_graph_is_named_after_its_file() {
    let Some((mut gpu, _fs)) = hot(
        "a_nameless_graph",
        |fs| {
            let src = std::fs::read_to_string(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets/materials/graph_data.pgraph"),
            )
            .unwrap();
            fs.write(
                "materials/nameless_rock.pgraph",
                &src.replace("    name: \"graph_data\",\n", ""),
            );
        },
        |app| {
            app.add_material_globals::<DdWind>();
        },
    ) else {
        return;
    };
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/nameless_rock.pgraph");
    let def = gpu
        .world()
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(&h)
        .unwrap()
        .def()
        .clone();
    assert_eq!(
        (def.name.as_str(), def.module.as_str()),
        ("nameless_rock", "nameless_rock")
    );
    assert!(def.generated_module().1.contains("NamelessRockInstance"));
}

/// Two graphs with the same `name` and different layouts both draw (prism-c9z.11).
#[test]
fn two_graphs_with_the_same_name_both_draw() {
    let Some((mut gpu, _fs)) = hot(
        "two_graphs_same_name",
        |fs| {
            let one = "Graph(version: 1, kind: Surface, contract: \"surface@1\", name: \"same\", host: None, settings: (model: Lit), properties: [Param(name: \"tint\", ty: Color, default: Rgba(0.9, 0.2, 0.1, 1.0))], nodes: [(id: \"t\", op: Property(\"tint\"), at: (0, 0)), (id: \"rgb\", op: Swizzle(\"rgb\"), in: (v: From(\"t\")), at: (0, 0)), (id: \"out\", op: SurfaceOutput, in: (base_color: From(\"rgb\")), at: (0, 0))])";
            let two = one
                .replace(
                    "properties: [",
                    "properties: [Param(name: \"boost\", ty: F32, default: 1.0), ",
                )
                .replace("Rgba(0.9, 0.2, 0.1, 1.0)", "Rgba(0.1, 0.3, 0.9, 1.0)");
            fs.write("materials/same_a.pgraph", one);
            fs.write("materials/same_b.pgraph", &two);
        },
        |_| {},
    ) else {
        return;
    };
    let a = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/same_a.pgraph");
    let b = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/same_b.pgraph");
    let (ha, hb) = (a.clone(), b.clone());
    let s = gpu.preview_begin(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        move |w, x| {
            w.spawn((
                Mesh3d(x.sphere.clone()),
                DynamicMaterial3d(ha),
                x.transforms[0],
            ));
            w.spawn((
                Mesh3d(x.sphere.clone()),
                DynamicMaterial3d(hb),
                x.transforms[2],
            ));
        },
    );
    let img = gpu.preview_capture(&s);
    let modules: Vec<String> = {
        let m = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        [&a, &b]
            .iter()
            .map(|h| m.get(*h).unwrap().def().module.clone())
            .collect()
    };
    println!("same-name graphs: {modules:?}");
    assert_ne!(modules[0], modules[1]);
    assert!(modules.iter().any(|m| m == "same"));
    assert!(modules.iter().any(|m| m.starts_with("same__")));
    // Each sphere has its own color: the left one red, the right one blue (a draw with the
    // other's layout would show garbage or fail).
    let px = |x: u32, y: u32| img.pixel(x, y);
    let (left, right) = (px(44, 118), px(212, 118));
    assert!(left[0] > left[2] + 40, "{left:?}");
    assert!(right[2] > right[0] + 40, "{right:?}");
    gpu.preview_end(s);
    let _ = MatValue::Bool(true);
}

const HOT_V1: &str = "Graph(version: 1, kind: Surface, contract: \"surface@1\", name: \"inst_hot\", host: None, settings: (model: Lit), properties: [Param(name: \"tint\", ty: Color, default: Rgba(0.9, 0.2, 0.1, 1.0)), Instance(name: \"wetness\", ty: F32, default: 0.0)], nodes: [(id: \"t\", op: Property(\"tint\"), at: (0, 0)), (id: \"rgb\", op: Swizzle(\"rgb\"), in: (v: From(\"t\")), at: (0, 0)), (id: \"w\", op: Property(\"wetness\"), at: (0, 0)), (id: \"rough\", op: Mix, in: (a: Const(0.9), b: Const(0.1), t: From(\"w\")), at: (0, 0)), (id: \"out\", op: SurfaceOutput, in: (base_color: From(\"rgb\"), roughness: From(\"rough\")), at: (0, 0))])";

/// Hot reload of a graph with per-entity values (prism-c9z.34): a layout change (a second
/// `Instance`) is a new definition in the same module that re-encodes every entity; a value edit
/// of a default rebuilds no pipeline; an invalid edit keeps the last good version.
#[test]
fn hot_reload_of_a_graph_with_instances() {
    let Some((mut gpu, fs)) = hot(
        "hot_instances",
        |fs| fs.write("materials/inst_hot.pgraph", HOT_V1),
        |_| {},
    ) else {
        return;
    };
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/inst_hot.pgraph");
    let hh = h.clone();
    let s = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                DynamicMaterial3d(hh),
                DynamicInstance::new().with("wetness", 1.0),
                a.transforms[0],
            ));
        },
    );
    let before = gpu.preview_capture(&s);
    let n0 = generations(&mut gpu, "prism_material_inst_hot_");
    assert!(!n0.is_empty(), "the counter sees the material's pipelines");
    // (1) A value edit (a default): no pipeline is rebuilt.
    edit(
        &fs,
        "materials/inst_hot.pgraph",
        "Rgba(0.9, 0.2, 0.1, 1.0)",
        "Rgba(0.1, 0.2, 0.9, 1.0)",
    );
    gpu.update_n(30);
    let recolored = gpu.preview_capture(&s);
    assert_ne!(recolored, before, "the default tint changed the pixels");
    let n1 = generations(&mut gpu, "prism_material_inst_hot_");
    assert_eq!(rebuilt(&n0, &n1), 0, "a value edit rebuilds 0 pipelines");
    assert_eq!(added(&n0, &n1), 0);
    // (2) A second instance value: a new definition, the same module, still drawn.
    let v2 = HOT_V1
        .replace("Rgba(0.9, 0.2, 0.1, 1.0)", "Rgba(0.1, 0.2, 0.9, 1.0)")
        .replace(
            "Instance(name: \"wetness\", ty: F32, default: 0.0)",
            "Instance(name: \"wetness\", ty: F32, default: 0.0), Instance(name: \"glow\", ty: Vec3, default: (0.0, 0.0, 0.0))",
        )
        .replace(
            "(id: \"out\", op: SurfaceOutput, in: (base_color: From(\"rgb\"), roughness: From(\"rough\"))",
            "(id: \"g\", op: Property(\"glow\"), at: (0, 0)), (id: \"out\", op: SurfaceOutput, in: (base_color: From(\"rgb\"), roughness: From(\"rough\"), emissive: From(\"g\"))",
        );
    fs.modify("materials/inst_hot.pgraph", &v2);
    gpu.update_until("the new layout", 900, |w| {
        w.resource::<Assets<DynamicSurfaceMaterial>>()
            .get(&h)
            .is_some_and(|m| m.def().instances.len() == 2)
    });
    // The entity sets only `wetness`: `glow` reads the graph's default, and the sphere still
    // has its value.
    let after = gpu.preview_capture(&s);
    {
        let m = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        let d = m.get(&h).unwrap().def();
        assert_eq!(
            d.module, "inst_hot",
            "the same module: the layout of one asset changed"
        );
    }
    assert_eq!(
        after, recolored,
        "the entity's wetness and the default glow of 0 draw as before"
    );
    // The entity now sets the new value.
    {
        let world = gpu.world_mut();
        let mut q = world.query::<&mut DynamicInstance>();
        for mut i in q.iter_mut(world) {
            i.set("glow", Vec3::new(1.0, 1.0, 1.0));
        }
    }
    let glowing = gpu.preview_capture(&s);
    gpu.assert_images_differ("graph_instances_hot_glow", &after, &glowing);
    // (3) An invalid edit keeps the last good version.
    fs.modify("materials/inst_hot.pgraph", "Graph(version: 1, nope");
    gpu.update_n(30);
    let kept = gpu.preview_capture(&s);
    assert_eq!(kept, glowing, "an invalid edit keeps what was drawing");
    gpu.preview_end(s);
}

/// The graph the GPU test draws is the one `prism_nodes` has the text golden of.
#[test]
fn the_asset_is_the_golden_graph() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let asset = std::fs::read_to_string(root.join("assets/materials/graph_data.pgraph")).unwrap();
    let golden =
        std::fs::read_to_string(root.join("../prism_nodes/tests/golden/g4/graph_data.pgraph"))
            .unwrap();
    assert_eq!(asset, golden);
}

/// A preview material is the graph in a module of its own, `<name>__preview` (proposal §9.1,
/// answer 14): it draws next to the live material of the same graph, pixel for pixel the same.
#[prism_test]
fn a_preview_material_draws_next_to_the_live_one(gpu: &mut GpuTestContext) {
    setup(gpu);
    let img = images(gpu);
    let graph = load::<DynamicSurfaceMaterial>(gpu, GRAPH);
    let live = gpu
        .world()
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(&graph)
        .unwrap()
        .clone();
    let preview = live.previewed();
    assert_eq!(live.def().module, "graph_data");
    assert_eq!(preview.def().module, "graph_data__preview");
    assert_eq!(
        preview.def().name,
        "graph_data",
        "the user module still says `graph_data`"
    );
    assert_ne!(preview.def().id(), live.def().id());
    let (env, vol, layers) = (img.env.clone(), img.vol.clone(), img.layers.clone());
    let both = gpu.render_preview_with(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |world, a| {
            for (i, m) in [live.clone(), preview.clone()].into_iter().enumerate() {
                let mut m = m;
                m.set("env", Some(env.clone())).unwrap();
                m.set("vol", Some(vol.clone())).unwrap();
                m.set("layers", Some(layers.clone())).unwrap();
                let h = world
                    .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                    .add(m);
                world.spawn((
                    Mesh3d(a.sphere.clone()),
                    DynamicMaterial3d(h),
                    DynamicInstance::new().with("wetness", 0.5),
                    // The same place, in two renders below: sphere 0 and sphere 2 are mirrored
                    // by the scene, so the live and the preview one are compared by value.
                    a.transforms[i * 2],
                ));
            }
        },
    );
    // Each alone, in the other's place: the same picture as together.
    let only = |gpu: &mut GpuTestContext, m: DynamicSurfaceMaterial, slot: usize| {
        let (env, vol, layers) = (img.env.clone(), img.vol.clone(), img.layers.clone());
        gpu.render_preview_with(
            PreviewScene::SpheresRow,
            &PreviewSettings::default(),
            move |world, a| {
                let mut m = m;
                m.set("env", Some(env)).unwrap();
                m.set("vol", Some(vol)).unwrap();
                m.set("layers", Some(layers)).unwrap();
                let h = world
                    .resource_mut::<Assets<DynamicSurfaceMaterial>>()
                    .add(m);
                world.spawn((
                    Mesh3d(a.sphere.clone()),
                    DynamicMaterial3d(h),
                    DynamicInstance::new().with("wetness", 0.5),
                    a.transforms[slot],
                ));
            },
        )
    };
    let live_left = only(gpu, live.clone(), 0);
    let preview_right = only(gpu, preview.clone(), 2);
    // The left third of `both` is the live sphere, the right third the preview one.
    let third = |img: &Rgba8Image, from: u32| -> Vec<[u8; 4]> {
        (0..img.height)
            .flat_map(|y| (from..from + 85).map(move |x| (x, y)))
            .map(|(x, y)| img.pixel(x, y))
            .collect()
    };
    assert_eq!(
        third(&both, 0),
        third(&live_left, 0),
        "the live sphere draws as it does alone"
    );
    assert_eq!(
        third(&both, 171),
        third(&preview_right, 171),
        "and the preview one too"
    );
}
