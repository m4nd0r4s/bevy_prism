//! The thumbnails and "Preview this node" of the graph editor (session G7, proposal §4.2),
//! against the pixels and the pipelines: a texture-effect chain where every step's tile differs
//! from the previous one and matches a reference render of that step, one pipeline for the whole
//! graph, one compile per structural edit and none for a value or a move, nothing while the canvas
//! is closed, the reasons a node has none, and the node on the material's sphere. Time is a manual
//! 50 ms per frame, so the debounce counts frames and never the wall clock.
//!
//!   cargo test -p prism_inspector_core --test graph_preview

use std::sync::Arc;
use std::time::Duration;

use bevy::asset::{AssetPath, LoadState, RenderAssetUsages};
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, ImageRenderTarget, RenderTarget, ScalingMode};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::material::descriptor::PipelineDescriptor;
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::render_resource::{
    CachedPipelineState, Extent3d, Pipeline, PipelineCache, TextureDimension, TextureFormat,
};
use bevy::render::view::{DebandDither, Msaa};
use bevy::time::TimeUpdateStrategy;
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore, MatValue};
use prism_inspector_core::InspectorCorePlugin;
use prism_inspector_core::graph::{
    GraphClipboard, GraphPreviews, NodeSlot, NodesPanelCommand as C, PreviewCommand, ThumbShape,
    ThumbSize, ThumbStatus,
};
use prism_nodes::Lit;
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSettings, Rgba8Image,
};

const PATH: &str = "materials/texture_chain.pgraph";

fn golden(rel: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../prism_nodes/tests/golden")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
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

/// The nodes of the chain, in the order of the tiles: the UV, then each step.
const NODES: [&str; 8] = [
    "uv", "tiling", "sample", "blend", "lum", "post", "ncomb", "normal",
];

/// The node that shows each step in a reference graph (a vec3 in `[0, 1]`).
const REFERENCE: [(&str, &str); 8] = [
    ("uv", "show_uv"),
    ("tiling", "show_tiling"),
    ("sample", "rgb"),
    ("blend", "blend"),
    ("lum", "show_lum"),
    ("post", "show_post"),
    ("ncomb", "ncomb"),
    ("normal", "normal"),
];

/// A 64 by 64 texture with something to look at: a gradient, a checker and a disc.
fn texture() -> Image {
    let n = 64usize;
    let mut data = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / 63.0, y as f32 / 63.0);
            let checker = ((x / 8) + (y / 8)) % 2 == 0;
            let disc = (fx - 0.5).powi(2) + (fy - 0.5).powi(2) < 0.09;
            let (r, g, b) = if disc {
                (0.95, 0.85, 0.2)
            } else if checker {
                (fx * 0.8 + 0.1, fy * 0.8 + 0.1, 0.85)
            } else {
                (0.15, fy * 0.5 + 0.2, fx * 0.5 + 0.2)
            };
            data.extend_from_slice(&[(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 255]);
        }
    }
    Image::new(
        Extent3d {
            width: n as u32,
            height: n as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

struct Rig {
    gpu: GpuTestContext,
    fs: HotAssets,
    h: Handle<DynamicSurfaceMaterial>,
    tex: Handle<Image>,
}

fn rig(name: &str, files: &[(&str, String)], path: &str) -> Option<Rig> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    for (p, t) in files {
        fs.write(p, t);
    }
    gpu.app()
        .add_plugins((DynamicSurfaceMaterialPlugin, InspectorCorePlugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            50,
        )))
        .insert_resource(GraphClipboard { system: false })
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    let h: Handle<DynamicSurfaceMaterial> =
        gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until("loading the graph", 900, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    let tex = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(texture());
    {
        let t = tex.clone();
        let mut a = gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        if let Some(mut m) = a.get_mut(&h) {
            let _ = m.set("albedo", Some(t));
        }
    }
    gpu.update_n(2);
    Some(Rig { gpu, fs, h, tex })
}

impl Rig {
    fn send(&mut self, c: C) {
        self.gpu.world_mut().write_message(c);
        self.gpu.update_n(1);
    }

    fn cmd(&mut self, c: PreviewCommand) {
        self.gpu.world_mut().write_message(c);
    }

    fn open(&mut self, path: &str, text: &str) {
        self.send(C::OpenGraph {
            path: path.into(),
            graph: Box::new(prism_nodes::parse(text).unwrap()),
        });
        self.gpu.update_n(2);
    }

    fn previews(&self) -> &GraphPreviews {
        self.gpu.world().resource::<GraphPreviews>()
    }

    /// The canvas shows these nodes of `path`.
    fn view(&mut self, path: &str, nodes: &[&str]) {
        self.cmd(PreviewCommand::SetActive(true));
        self.cmd(PreviewCommand::SetView {
            path: path.into(),
            nodes: nodes.iter().map(|s| s.to_string()).collect(),
        });
    }

    /// Frames until every wanted node has a tile or a reason, and the atlas stopped drawing.
    fn settle(&mut self, nodes: usize) {
        self.gpu.update_until("the tiles", 400, |w| {
            let p = w.resource::<GraphPreviews>();
            !p.previews().is_empty()
                && p.tiles().len() + p.previews().iter().filter(|x| !x.ready()).count() >= nodes
        });
        self.gpu.update_n(12);
    }

    /// The atlas image as pixels.
    fn atlas(&mut self) -> Rgba8Image {
        // A screenshot only sees what a camera draws while it is taken.
        self.cmd(PreviewCommand::SetContinuous(true));
        self.gpu.update_n(2);
        let image = self.previews().image().expect("an atlas").clone();
        self.gpu.capture_target(&image)
    }

    fn tile(&self, atlas: &Rgba8Image, tag: u32) -> Vec<[u8; 4]> {
        let r = self.previews().tile_rect(tag);
        let (x0, y0, x1, y1) = (
            r.min.x as usize,
            r.min.y as usize,
            r.max.x as usize,
            r.max.y as usize,
        );
        let mut out = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * atlas.width as usize + x) * 4;
                out.push([
                    atlas.data[i],
                    atlas.data[i + 1],
                    atlas.data[i + 2],
                    atlas.data[i + 3],
                ]);
            }
        }
        out
    }

    fn tag_of(&self, node: &str) -> u32 {
        self.previews()
            .tiles()
            .into_iter()
            .find(|(n, _)| n == node)
            .unwrap_or_else(|| panic!("`{node}` has no tile: {:?}", self.previews().previews()))
            .1
    }

    /// The generation of every pipeline whose label starts with `prefix`.
    fn gens(&mut self, prefix: &str) -> Vec<(usize, String, String)> {
        let render = self.gpu.app().get_sub_app(RenderApp).expect("render world");
        let cache = render.world().resource::<PipelineCache>();
        cache
            .pipelines()
            .enumerate()
            .filter_map(|(i, p)| {
                let label = match &p.descriptor {
                    PipelineDescriptor::RenderPipelineDescriptor(d) => d.label.as_deref(),
                    PipelineDescriptor::ComputePipelineDescriptor(d) => d.label.as_deref(),
                    PipelineDescriptor::MeshPipelineDescriptor(d) => d.label.as_deref(),
                }
                .unwrap_or_default();
                if !label.starts_with(prefix) {
                    return None;
                }
                let g = match &p.state {
                    CachedPipelineState::Ok(
                        Pipeline::RenderPipeline(r) | Pipeline::MeshPipeline(r),
                    ) => format!("{:?}", r.id()),
                    CachedPipelineState::Ok(_) => "compute".into(),
                    CachedPipelineState::Err(e) => format!("ERR {e}"),
                    _ => "pending".into(),
                };
                Some((i, label.to_string(), g))
            })
            .collect()
    }
}

/// How many pipelines of `b` are new or were rebuilt since `a`.
fn changed(a: &[(usize, String, String)], b: &[(usize, String, String)]) -> usize {
    b.iter()
        .filter(|(i, _, g)| !a.iter().any(|(j, _, h)| i == j && g == h))
        .count()
}

/// A reference graph: the chain with only `show` wired to `emissive`, `Unlit`.
fn reference_graph(show: &str) -> String {
    let text = golden("g7/texture_chain.pgraph");
    let out = text
        .lines()
        .find(|l| l.contains("id: \"out\""))
        .expect("the output node")
        .to_string();
    let new = format!(
        "        (id: \"out\", op: SurfaceOutput, in: (base_color: Const((0.0, 0.0, 0.0)), emissive: From(\"{show}\")), at: (1800, 0)),"
    );
    let text = text
        .replace(&out, &new)
        .replace("model: Lit", "model: Unlit");
    // A different name per reference: each is its own module.
    text.replace("name: \"texture_chain\"", &format!("name: \"ref_{show}\""))
}

/// The pixels of a reference graph on a quad that covers a 64 px target exactly.
fn render_reference(rig: &mut Rig, show: &str) -> Vec<[u8; 4]> {
    let path = format!("materials/ref_{show}.pgraph");
    rig.fs.write(&path, &reference_graph(show));
    let h: Handle<DynamicSurfaceMaterial> =
        rig.gpu.world().resource::<AssetServer>().load(path.clone());
    let id = h.id().untyped();
    rig.gpu.update_until("loading the reference", 600, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    let tex = rig.tex.clone();
    {
        let mut a = rig
            .gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&h).unwrap().set("albedo", Some(tex)).unwrap();
    }
    let layer = RenderLayers::layer(27);
    let target =
        rig.gpu
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(Image::new_target_texture(
                64,
                64,
                TextureFormat::Rgba8UnormSrgb,
                None,
            ));
    let quad = rig
        .gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(1.0, 1.0).mesh().build());
    let cam = rig
        .gpu
        .world_mut()
        .spawn((
            Camera3d::default(),
            Camera {
                order: -200,
                clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.1, 0.12)),
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget {
                handle: target.clone(),
                scale_factor: 1.0,
            }),
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::Fixed {
                    width: 1.0,
                    height: 1.0,
                },
                ..OrthographicProjection::default_3d()
            }),
            Msaa::Off,
            DebandDither::Disabled,
            Tonemapping::None,
            layer.clone(),
            Transform::from_xyz(0.0, 0.0, 10.0),
        ))
        .id();
    let mesh = rig
        .gpu
        .world_mut()
        .spawn((
            Mesh3d(quad),
            DynamicMaterial3d(h.clone()),
            layer,
            Transform::IDENTITY,
        ))
        .id();
    rig.gpu.update_n(4);
    let img = rig.gpu.capture_target(&target);
    rig.gpu.world_mut().entity_mut(cam).despawn();
    rig.gpu.world_mut().entity_mut(mesh).despawn();
    (0..4096)
        .map(|i| {
            let o = i * 4;
            [
                img.data[o],
                img.data[o + 1],
                img.data[o + 2],
                img.data[o + 3],
            ]
        })
        .collect()
}

fn differing(a: &[[u8; 4]], b: &[[u8; 4]], tolerance: i32) -> usize {
    a.iter()
        .zip(b)
        .filter(|(p, q)| (0..3).any(|c| (p[c] as i32 - q[c] as i32).abs() > tolerance))
        .count()
}

/// **The texture-effect chain (the author's wish, prism-c9z.19).** Every node of
/// uv, tiling, sample, overlay blend, luminance, posterize, a normal made from them shows its own
/// output on the texture's real UVs. Each tile differs from the one before by pixels, and each
/// equals a reference render of that sub-expression (a graph that draws just it).
#[test]
fn every_step_of_a_texture_chain_differs_from_the_one_before_and_matches_its_reference() {
    let Some(mut r) = rig(
        "preview_chain",
        &[(PATH, golden("g7/texture_chain.pgraph"))],
        PATH,
    ) else {
        return;
    };
    r.open(PATH, &golden("g7/texture_chain.pgraph"));
    r.view(PATH, &NODES);
    r.settle(NODES.len());
    assert_eq!(r.previews().status(), &ThumbStatus::On);
    assert_eq!(
        r.previews().tiles().len(),
        NODES.len(),
        "{:?}",
        r.previews().previews()
    );
    let atlas = r.atlas();
    if let Ok(dir) = std::env::var("PRISM_DUMP_ATLAS") {
        let mut ppm = format!("P6\n{} {}\n255\n", atlas.width, atlas.height).into_bytes();
        for px in atlas.data.chunks(4) {
            ppm.extend_from_slice(&px[..3]);
        }
        std::fs::write(format!("{dir}/atlas.ppm"), ppm).unwrap();
    }
    let tiles: Vec<Vec<[u8; 4]>> = NODES.iter().map(|n| r.tile(&atlas, r.tag_of(n))).collect();
    // Each step differs from the one before it by pixels.
    for k in 1..NODES.len() {
        let d = differing(&tiles[k - 1], &tiles[k], 3);
        println!(
            "step {} -> {}: {d} of 4096 pixels differ",
            NODES[k - 1],
            NODES[k]
        );
        assert!(
            d > 700,
            "`{}` looks like `{}` ({d} pixels differ)",
            NODES[k],
            NODES[k - 1]
        );
    }
    // Each step is the reference render of that sub-expression.
    for (k, (node, show)) in REFERENCE.iter().enumerate() {
        assert_eq!(*node, NODES[k]);
        let want = render_reference(&mut r, show);
        let d = differing(&tiles[k], &want, 0);
        println!(
            "tile of `{node}` against the reference `{show}`: {d} pixels differ (Exact); mid pixel {:?} vs {:?}",
            tiles[k][2080], want[2080]
        );
        assert!(
            d == 0,
            "the tile of `{node}` is not what its reference draws ({d} of 4096 pixels differ at all)"
        );
    }
}

/// One pipeline for the whole graph; one compile for a structural edit; none for a value, a move, a
/// size or the light; nothing at all while the canvas is closed.
#[test]
fn one_pipeline_per_graph_one_compile_per_structural_edit_and_nothing_when_closed() {
    let Some(mut r) = rig(
        "preview_cost",
        &[(PATH, golden("g7/texture_chain.pgraph"))],
        PATH,
    ) else {
        return;
    };
    r.open(PATH, &golden("g7/texture_chain.pgraph"));
    r.view(PATH, &NODES);
    r.settle(NODES.len());
    let prefix = "prism_material_texture_chain__preview_";
    let g0 = r.gens(prefix);
    assert!(!g0.is_empty(), "the atlas has a pipeline");
    assert!(
        g0.iter()
            .all(|(_, _, g)| !g.starts_with("ERR") && g != "pending"),
        "{g0:?}"
    );
    // However many nodes are in view, a mesh kind has one pipeline (a quad and a sphere mesh
    // share the shader).
    let per_node = g0.len();
    assert!(per_node <= 4, "the atlas made {per_node} pipelines: {g0:?}");
    let s0 = r.previews().stats;
    assert_eq!(s0.text_changes, 1, "one text for eight nodes");

    // A value edit: a uniform write.
    {
        let mut a = r
            .gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&r.h)
            .unwrap()
            .set("steps", MatValue::F32(7.0))
            .unwrap();
    }
    r.gpu.update_n(12);
    let g1 = r.gens(prefix);
    assert_eq!(changed(&g0, &g1), 0, "a value is a uniform write: {g1:?}");
    assert_eq!(r.previews().stats.text_changes, s0.text_changes);
    assert_eq!(r.previews().stats.compiles, s0.compiles, "and no compile");

    // Moving a node: the text is the same, so no pipeline.
    r.send(C::Move {
        nodes: vec![("blend".into(), (840.0, 40.0))],
        is_final: true,
    });
    r.gpu.update_n(14);
    let g2 = r.gens(prefix);
    assert_eq!(changed(&g0, &g2), 0, "a move rebuilds nothing: {g2:?}");
    assert_eq!(r.previews().stats.text_changes, s0.text_changes);

    // A size and a shape change redraw the tiles, with no compile.
    let c = r.previews().stats.compiles;
    r.cmd(PreviewCommand::SetNodeSize {
        path: PATH.into(),
        node: "sample".into(),
        size: ThumbSize::Large,
    });
    r.cmd(PreviewCommand::SetNodeShape {
        path: PATH.into(),
        node: "normal".into(),
        shape: ThumbShape::Sphere,
    });
    r.gpu.update_n(14);
    assert_eq!(
        r.previews().tile_px(),
        128,
        "a large thumbnail wants 128 px tiles"
    );
    assert_eq!(r.previews().stats.compiles, c);
    let g_shape = r.gens(prefix);
    assert!(
        changed(&g0, &g_shape) <= 1,
        "a new mesh kind may add a pipeline, never one per node: {g_shape:?}"
    );

    // A structural edit (a `Const`): one compile, after the debounce, one new text.
    let t = r.previews().stats.text_changes;
    r.send(C::SetConst {
        node: "blend".into(),
        port: Some("blend".into()),
        value: Lit::Vec(vec![0.2, 0.9, 0.4]),
        is_final: true,
    });
    r.gpu.update_n(2);
    assert_eq!(
        r.previews().stats.text_changes,
        t,
        "the debounce is still counting"
    );
    r.gpu.update_n(14);
    assert_eq!(
        r.previews().stats.text_changes,
        t + 1,
        "one new text for the edit"
    );
    let g3 = r.gens(prefix);
    assert!(
        changed(&g_shape, &g3) <= per_node.max(2),
        "one compile of the module, not one per node: {g3:?}"
    );
    assert!(g3.iter().all(|(_, _, g)| !g.starts_with("ERR")), "{g3:?}");

    // A burst of edits is one compile.
    let t = r.previews().stats.text_changes;
    for v in [0.3, 0.5, 0.7, 0.9] {
        r.send(C::SetConst {
            node: "blend".into(),
            port: Some("blend".into()),
            value: Lit::Vec(vec![v, 0.5, 0.5]),
            is_final: true,
        });
    }
    r.gpu.update_n(16);
    assert_eq!(
        r.previews().stats.text_changes,
        t + 1,
        "a burst is one text"
    );

    // The canvas closes: the camera off and nothing counts. The tiles stay (the atlas keeps its
    // pixels): coming back must not redraw them (prism-az1.81).
    r.cmd(PreviewCommand::SetActive(false));
    r.gpu.update_n(3);
    let (compiles, draws) = (r.previews().stats.compiles, r.previews().stats.draws);
    assert_eq!(r.previews().tiles().len(), NODES.len(), "the tiles stay");
    let camera = r.previews().camera().expect("the camera exists");
    assert!(!r.gpu.world().get::<Camera>(camera).unwrap().is_active);
    // Edits while closed cost nothing either.
    r.send(C::SetConst {
        node: "blend".into(),
        port: Some("blend".into()),
        value: Lit::Vec(vec![0.1, 0.1, 0.9]),
        is_final: true,
    });
    r.gpu.update_n(30);
    assert_eq!(
        r.previews().stats.compiles,
        compiles,
        "no compile while closed"
    );
    assert_eq!(r.previews().stats.draws, draws, "no draw while closed");
    assert!(!r.gpu.world().get::<Camera>(camera).unwrap().is_active);
    assert_eq!(r.previews().status(), &ThumbStatus::Off);
}

/// prism-az1.81: closing the canvas (or leaving the tab) and coming back shows the same pictures
/// at once: no compile, no draw, every box a tile in the first frame, and the atlas holds the same
/// pixels. Only an edit made meanwhile costs a compile, and the pictures are dimmed (stale) until
/// it is drawn.
#[test]
fn coming_back_to_the_canvas_redraws_nothing_and_an_edit_meanwhile_marks_the_pictures_stale() {
    let text = golden("g7/texture_chain.pgraph");
    let Some(mut r) = rig("preview_switch_back", &[(PATH, text.clone())], PATH) else {
        return;
    };
    r.open(PATH, &text);
    r.view(PATH, &NODES);
    r.settle(NODES.len());
    let graph = prism_nodes::parse(&text).unwrap();
    let slots = |r: &Rig| -> Vec<NodeSlot> {
        NODES
            .iter()
            .map(|n| r.previews().slot(PATH, &graph, graph.node(n).unwrap()))
            .collect()
    };
    assert!(
        slots(&r)
            .iter()
            .all(|s| matches!(s, NodeSlot::Tile { stale: false, .. })),
        "{:?}",
        slots(&r)
    );
    let before = r.atlas();
    r.cmd(PreviewCommand::SetContinuous(false));
    r.gpu.update_n(8);
    let (compiles, draws) = (r.previews().stats.compiles, r.previews().stats.draws);
    // Away: the tab, the canvas.
    r.cmd(PreviewCommand::SetActive(false));
    r.gpu.update_n(20);
    assert_eq!(r.previews().stats.draws, draws);
    // Back: the first frame already has every tile, and nothing was compiled or drawn.
    r.cmd(PreviewCommand::SetActive(true));
    r.gpu.update_n(1);
    assert!(
        slots(&r)
            .iter()
            .all(|s| matches!(s, NodeSlot::Tile { stale: false, .. })),
        "every box is a picture in the first frame back: {:?}",
        slots(&r)
    );
    r.gpu.update_n(30);
    assert_eq!(r.previews().stats.compiles, compiles, "no compile");
    assert_eq!(r.previews().stats.draws, draws, "no draw");
    assert_eq!(r.previews().status(), &ThumbStatus::On);
    // The same pixels (the atlas image was not touched).
    let after = r.atlas();
    let tags: Vec<u32> = NODES.iter().map(|n| r.tag_of(n)).collect();
    for t in tags {
        assert_eq!(
            r.tile(&before, t),
            r.tile(&after, t),
            "tile {t} is the same picture"
        );
    }
    r.cmd(PreviewCommand::SetContinuous(false));
    r.gpu.update_n(8);

    // An edit while away: back, the pictures are the old ones, dimmed, until the new text is
    // compiled and drawn.
    r.cmd(PreviewCommand::SetActive(false));
    r.gpu.update_n(3);
    r.send(C::SetConst {
        node: "blend".into(),
        port: Some("blend".into()),
        value: Lit::Vec(vec![0.9, 0.1, 0.1]),
        is_final: true,
    });
    r.gpu.update_n(10);
    r.cmd(PreviewCommand::SetActive(true));
    r.gpu.update_n(2);
    assert!(
        slots(&r)
            .iter()
            .all(|s| matches!(s, NodeSlot::Tile { stale: true, .. })),
        "the old pictures, dimmed: {:?}",
        slots(&r)
    );
    r.gpu.update_n(30);
    assert_eq!(r.previews().stats.compiles, compiles + 1, "one compile");
    assert!(
        slots(&r)
            .iter()
            .all(|s| matches!(s, NodeSlot::Tile { stale: false, .. })),
        "fresh again: {:?}",
        slots(&r)
    );
}

/// prism-az1.81: a node that has no picture by design does not take a tile of the budget, one that
/// could have a picture and has no tile says so, and neither is a skeleton forever.
#[test]
fn nodes_without_a_picture_by_design_do_not_use_the_budget_and_the_rest_say_why() {
    let text = golden("g7/texture_chain.pgraph");
    let Some(mut r) = rig("preview_budget", &[(PATH, text.clone())], PATH) else {
        return;
    };
    r.open(PATH, &text);
    // `ddx` cannot be drawn. Open its eye, list it first, and give the budget two tiles.
    r.cmd(PreviewCommand::SetNodeVisible {
        path: PATH.into(),
        node: "ddx".into(),
        visible: true,
    });
    r.cmd(PreviewCommand::SetCap(2));
    r.view(PATH, &["ddx", "blend", "lum", "post", "normal"]);
    // (Two tiles and `ddx`'s reason: the other two are over the budget.)
    r.settle(3);
    let graph = prism_nodes::parse(&text).unwrap();
    let slot = |r: &Rig, id: &str| r.previews().slot(PATH, &graph, graph.node(id).unwrap());
    assert!(
        matches!(slot(&r, "ddx"), NodeSlot::Unavailable(w) if w.contains("derivatives")),
        "{:?}",
        slot(&r, "ddx")
    );
    // The two tiles are the first two nodes that can be drawn, not `ddx` and `blend`.
    assert!(matches!(slot(&r, "blend"), NodeSlot::Tile { .. }));
    assert!(matches!(slot(&r, "lum"), NodeSlot::Tile { .. }));
    for n in ["post", "normal"] {
        assert!(
            matches!(slot(&r, n), NodeSlot::Unavailable(w) if w == prism_inspector_core::graph::OVER_BUDGET),
            "{n}: {:?}",
            slot(&r, n)
        );
    }
    assert_eq!(r.previews().tiles().len(), 2);
}

/// The global switch and the eye: a node whose eye is closed has no tile and no slot, the global
/// off has none for anyone, and the cap holds.
#[test]
fn the_eye_the_global_switch_and_the_cap() {
    let Some(mut r) = rig(
        "preview_eye",
        &[(PATH, golden("g7/texture_chain.pgraph"))],
        PATH,
    ) else {
        return;
    };
    r.open(PATH, &golden("g7/texture_chain.pgraph"));
    r.view(PATH, &NODES);
    r.settle(NODES.len());
    let graph = prism_nodes::parse(&golden("g7/texture_chain.pgraph")).unwrap();
    let node = |id: &str| graph.node(id).unwrap().clone();
    let slot = |r: &Rig, id: &str| r.previews().slot(PATH, &graph, &node(id));
    assert!(matches!(slot(&r, "blend"), NodeSlot::Tile { .. }));
    // The eye of one node.
    r.cmd(PreviewCommand::SetNodeVisible {
        path: PATH.into(),
        node: "blend".into(),
        visible: false,
    });
    r.gpu.update_n(14);
    assert_eq!(slot(&r, "blend"), NodeSlot::Off);
    assert!(matches!(slot(&r, "lum"), NodeSlot::Tile { .. }));
    assert_eq!(r.previews().tiles().len(), NODES.len() - 1);
    // Outputs default to no thumbnail.
    assert_eq!(slot(&r, "out"), NodeSlot::Off);
    // The global off.
    r.cmd(PreviewCommand::SetEnabled(false));
    r.gpu.update_n(4);
    assert!(r.previews().tiles().is_empty());
    assert_eq!(slot(&r, "lum"), NodeSlot::Off);
    r.cmd(PreviewCommand::SetEnabled(true));
    r.gpu.update_n(14);
    assert!(matches!(slot(&r, "lum"), NodeSlot::Tile { .. }));
    // The cap: three nodes of eight.
    r.cmd(PreviewCommand::SetCap(3));
    r.cmd(PreviewCommand::SetNodeVisible {
        path: PATH.into(),
        node: "blend".into(),
        visible: true,
    });
    r.gpu.update_n(20);
    assert_eq!(r.previews().tiles().len(), 3, "{:?}", r.previews().tiles());
}

/// What cannot be drawn says why, and does not take the others with it.
#[test]
fn a_node_that_cannot_be_drawn_says_why_and_the_graph_without_thumbnails_says_so() {
    let text = golden("g7/texture_chain.pgraph");
    let Some(mut r) = rig("preview_why", &[(PATH, text.clone())], PATH) else {
        return;
    };
    r.open(PATH, &text);
    // `ddx` uses a derivative, `out` has no value, `wet` is an instance (its default shows).
    // The eye of an output node and of a property is closed by default: open them.
    for node in ["out", "wet", "ddx"] {
        r.cmd(PreviewCommand::SetNodeVisible {
            path: PATH.into(),
            node: node.into(),
            visible: true,
        });
    }
    r.view(PATH, &["blend", "ddx", "out", "wet"]);
    r.settle(4);
    let why = |r: &Rig, n: &str| {
        r.previews()
            .previews()
            .iter()
            .find(|p| p.node == n)
            .map(|p| p.state.clone())
    };
    assert!(matches!(
        why(&r, "ddx"),
        Some(prism_nodes::PreviewState::Unavailable(w)) if w.contains("derivatives")
    ));
    assert!(matches!(
        why(&r, "out"),
        Some(prism_nodes::PreviewState::Unavailable(_))
    ));
    assert!(matches!(
        why(&r, "blend"),
        Some(prism_nodes::PreviewState::Ready { .. })
    ));
    assert_eq!(
        r.previews().tiles().len(),
        2,
        "blend and wet: {:?}",
        r.previews().tiles()
    );

    // A `Post` graph has no thumbnails at all, and the status says why.
    let post = r#"Graph(
    version: 1, kind: Post, name: "p",
    nodes: [
        (id: "c", op: Const(0.5), at: (0, 0)),
    ],
)"#;
    r.open("materials/post.pgraph", post);
    r.view("materials/post.pgraph", &["c"]);
    r.gpu.update_n(20);
    assert!(
        matches!(r.previews().status(), ThumbStatus::Unsupported(w) if w.contains("post graph")),
        "{:?}",
        r.previews().status()
    );
    assert!(r.previews().tiles().is_empty());
}

/// "Preview this node": the material's sphere shows one node's value, with the material's own
/// textures, until it is cleared.
#[test]
fn preview_this_node_puts_the_node_on_the_sphere_until_it_is_cleared() {
    let Some(mut r) = rig(
        "preview_sphere",
        &[(PATH, golden("g7/texture_chain.pgraph"))],
        PATH,
    ) else {
        return;
    };
    r.open(PATH, &golden("g7/texture_chain.pgraph"));
    r.cmd(PreviewCommand::SetSphere(true));
    r.gpu.update_n(4);
    let live = r.h.id().untyped();
    assert_eq!(
        r.previews().sphere_target(),
        Some(live),
        "the graph's own material"
    );

    r.cmd(PreviewCommand::PreviewNode {
        node: Some("post".into()),
    });
    r.gpu.update_n(8);
    let node = r.previews().sphere_target().expect("a target");
    assert_ne!(node, live, "the node preview is another material");
    assert!(r.previews().sphere_error().is_none());
    let node_id = node.typed::<DynamicSurfaceMaterial>();
    let m = {
        let a = r.gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        a.get(node_id).unwrap().clone()
    };
    assert_eq!(m.def().module, "texture_chain__node");
    // Its texture is the material's.
    assert!(matches!(m.get("albedo"), Some(MatValue::Texture(Some(_)))));

    // Draw it on a sphere: a scalar is gray, and it is not what the material looks like.
    let h = prism_asset::strong_handle(r.gpu.world_mut(), node)
        .expect("a strong handle")
        .typed::<DynamicSurfaceMaterial>();
    let session = r.gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                DynamicMaterial3d(h),
                a.transforms[0],
            ));
        },
    );
    r.gpu.update_n(6);
    let shot: Rgba8Image = r.gpu.preview_capture(&session);
    let center = ((shot.height / 2) * shot.width + shot.width / 2) as usize * 4;
    let px = &shot.data[center..center + 3];
    assert!(
        px[0] == px[1] && px[1] == px[2],
        "a scalar node is gray on the sphere: {px:?}"
    );
    r.gpu.preview_end(session);

    // Clearing it gives the material back.
    r.cmd(PreviewCommand::PreviewNode { node: None });
    r.gpu.update_n(4);
    assert_eq!(r.previews().sphere_target(), Some(live));

    // A node that has no value says why instead of showing nothing.
    r.cmd(PreviewCommand::PreviewNode {
        node: Some("out".into()),
    });
    r.gpu.update_n(8);
    assert!(r.previews().sphere_error().is_some());
    assert_eq!(r.previews().sphere_target(), Some(live));
}

/// A light node's thumbnail is lit by the synthesised light, and rotating the light is a uniform
/// write: the tile changes, nothing is compiled, no pipeline is rebuilt.
#[test]
fn a_light_node_has_a_rotatable_light() {
    let path = "materials/toon_chain.pgraph";
    let text = golden("g3/toon_chain.pgraph");
    let Some(mut r) = rig("preview_light", &[(path, text.clone())], path) else {
        return;
    };
    r.open(path, &text);
    r.cmd(PreviewCommand::SetNodeVisible {
        path: path.into(),
        node: "tint".into(),
        visible: true,
    });
    r.view(path, &["ndl", "steps", "tint"]);
    r.settle(3);
    assert_eq!(
        r.previews().status(),
        &ThumbStatus::On,
        "{:?}",
        r.previews().previews()
    );
    let prefix = "prism_material_toon_chain__preview_";
    let g0 = r.gens(prefix);
    assert!(!g0.is_empty());
    let a0 = r.atlas();
    let ndl0 = r.tile(&a0, r.tag_of("ndl"));
    let tint0 = r.tile(&a0, r.tag_of("tint"));
    // N . L over a sphere: bright toward the light, dark away from it.
    let lit = ndl0.iter().filter(|p| p[0] > 200).count();
    let dark = ndl0.iter().filter(|p| p[0] < 40).count();
    assert!(
        lit > 100 && dark > 100,
        "a lit sphere: {lit} bright, {dark} dark"
    );
    let (t, c) = (r.previews().stats.text_changes, r.previews().stats.compiles);
    r.cmd(PreviewCommand::SetLight {
        azimuth: -130.0,
        elevation: 15.0,
    });
    r.gpu.update_n(30);
    let a1 = r.atlas();
    let ndl1 = r.tile(&a1, r.tag_of("ndl"));
    assert!(
        differing(&ndl0, &ndl1, 8) > 600,
        "the light moved: {} pixels differ",
        differing(&ndl0, &ndl1, 8)
    );
    // The surface node does not depend on the light.
    assert_eq!(differing(&tint0, &r.tile(&a1, r.tag_of("tint")), 0), 0);
    assert_eq!(r.previews().stats.text_changes, t, "the light is a uniform");
    assert_eq!(r.previews().stats.compiles, c);
    assert_eq!(
        changed(&g0, &r.gens(prefix)),
        0,
        "no pipeline for a rotation"
    );
}

/// The atlas image as a node box sees it: a quad with the atlas as an unlit texture, drawn by
/// another camera into its own 1024 px target. Unlike a screenshot of the atlas image, this does
/// not need the atlas camera to be on while it is taken, so it shows what a camera that has since
/// turned itself off left behind (prism-c9z.82). The tiles are at the same pixels as in the atlas.
fn atlas_as_the_canvas_sees_it(r: &mut Rig) -> Rgba8Image {
    let atlas = r.previews().image().expect("an atlas").clone();
    let world = r.gpu.world_mut();
    let target = world
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            1024,
            1024,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(1024.0, 1024.0).mesh().build());
    let material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color_texture: Some(atlas),
            unlit: true,
            ..default()
        });
    let layer = RenderLayers::layer(26);
    let cam = world
        .spawn((
            Camera3d::default(),
            Camera {
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            RenderTarget::Image(ImageRenderTarget {
                handle: target.clone(),
                scale_factor: 1.0,
            }),
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::Fixed {
                    width: 1024.0,
                    height: 1024.0,
                },
                ..OrthographicProjection::default_3d()
            }),
            Msaa::Off,
            DebandDither::Disabled,
            Tonemapping::None,
            layer.clone(),
            Transform::from_xyz(0.0, 0.0, 10.0),
        ))
        .id();
    let quad = world
        .spawn((
            Mesh3d(quad),
            MeshMaterial3d(material),
            layer,
            Transform::IDENTITY,
        ))
        .id();
    r.gpu.update_n(4);
    let img = r.gpu.capture_target(&target);
    r.gpu.world_mut().entity_mut(cam).despawn();
    r.gpu.world_mut().entity_mut(quad).despawn();
    img
}

/// Whether a pixel is the atlas's clear color (what an undrawn tile holds), give or take rounding.
fn is_atlas_background(p: &[u8; 4]) -> bool {
    let bg = [26i32, 26, 31];
    (0..3).all(|c| (p[c] as i32 - bg[c]).abs() <= 4)
}

/// **The thumbnails are not black in a real window (prism-c9z.82).** The atlas camera used to stay
/// on for a fixed 24 frames after a change; a preview material whose pipeline was not ready by then
/// (a texture still loading, shaders compiling, a debug build) was never drawn, and the atlas held
/// only its clear color. Here the texture of the material arrives 60 frames after the graph is
/// open, and **nothing turns `SetContinuous` on**: the camera has to keep going until the tiles
/// are really drawn with a ready pipeline.
#[test]
fn the_tiles_are_drawn_when_the_pipeline_is_ready_long_after_the_graph_opened() {
    let Some(mut r) = rig(
        "preview_late_pipeline",
        &[(PATH, golden("g7/texture_chain.pgraph"))],
        PATH,
    ) else {
        return;
    };
    // A texture that is still being loaded: a handle with no asset yet, so the material cannot be
    // prepared (and no pipeline specialized) until it arrives.
    let late: Handle<Image> = r
        .gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .reserve_handle();
    {
        let t = late.clone();
        let mut a = r
            .gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&r.h)
            .expect("the material")
            .set("albedo", Some(t))
            .unwrap();
    }
    r.open(PATH, &golden("g7/texture_chain.pgraph"));
    r.view(PATH, &NODES);
    // Three seconds of manual time: far beyond the 24 frames the camera used to be given.
    r.gpu.update_n(60);
    assert_eq!(
        r.previews().tiles().len(),
        NODES.len(),
        "{:?}",
        r.previews().previews()
    );
    r.gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .insert(&late, texture())
        .expect("the late texture");
    // Well under the safety cap and well over a few frames.
    r.gpu.update_n(60);
    // Drawn, settled, and left alone: the camera is off when nothing changes.
    let camera = r.previews().camera().expect("the camera exists");
    assert!(
        !r.gpu.world().get::<Camera>(camera).unwrap().is_active,
        "the atlas camera is off once the tiles were drawn"
    );
    let draws = r.previews().stats.draws;
    r.gpu.update_n(20);
    assert_eq!(r.previews().stats.draws, draws, "no draw while idle");
    assert_eq!(r.previews().stats.timeouts, 0, "the cap did not fire");
    let atlas = atlas_as_the_canvas_sees_it(&mut r);
    for node in NODES {
        let tile = r.tile(&atlas, r.tag_of(node));
        let drawn = tile.iter().filter(|p| !is_atlas_background(p)).count();
        assert!(
            drawn > 4096 * 6 / 10,
            "the thumbnail of `{node}` is still the atlas background ({drawn} of 4096 pixels drawn)"
        );
    }
}

/// A pipeline that never becomes ready (here, a texture that never arrives) does not keep the
/// atlas camera on for ever: after the safety cap it goes off, counted in
/// [`PreviewStats::timeouts`](prism_inspector_core::graph::PreviewStats) (and logged).
#[test]
fn a_pipeline_that_never_gets_ready_turns_the_camera_off_after_the_cap() {
    let Some(mut r) = rig(
        "preview_never_ready",
        &[(PATH, golden("g7/texture_chain.pgraph"))],
        PATH,
    ) else {
        return;
    };
    let never: Handle<Image> = r
        .gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .reserve_handle();
    {
        let mut a = r
            .gpu
            .world_mut()
            .resource_mut::<Assets<DynamicSurfaceMaterial>>();
        a.get_mut(&r.h)
            .expect("the material")
            .set("albedo", Some(never.clone()))
            .unwrap();
    }
    r.open(PATH, &golden("g7/texture_chain.pgraph"));
    r.view(PATH, &NODES);
    let camera = |r: &Rig| r.previews().camera().expect("the camera exists");
    // 50 ms a frame: 100 frames are 5 s, under the cap, and the camera is still trying.
    r.gpu.update_n(100);
    assert!(
        r.gpu.world().get::<Camera>(camera(&r)).unwrap().is_active,
        "the camera keeps trying while the cap has not run out"
    );
    assert_eq!(r.previews().stats.timeouts, 0);
    // Past the cap (8 s = 160 frames).
    r.gpu.update_n(80);
    assert_eq!(r.previews().stats.timeouts, 1, "the cap fired once");
    assert!(!r.gpu.world().get::<Camera>(camera(&r)).unwrap().is_active);
    let draws = r.previews().stats.draws;
    r.gpu.update_n(30);
    assert_eq!(r.previews().stats.draws, draws, "and it stays off");
}

/// The atlas's GPU cost (proposal §4.6: at most 0.3 ms for 32 visible nodes with an `fbm3`).
/// Metal does not give per-pass timestamps here, so the atlas is drawn by `K` cameras at once
/// (the same 32 tiles into `K` 512 px targets) and the extra wall time per frame, divided by `K`,
/// is an upper bound of one atlas: it includes the CPU a camera costs. Run it in release:
///
///   cargo test --release -p prism_inspector_core --test graph_preview -- --ignored --nocapture
#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn measure_the_gpu_cost_of_the_atlas() {
    use prism_nodes::{Graph, Kind, Node, Op, Wire};
    let path = "materials/bench.pgraph";
    let at = |i: usize| (((i % 3) * 215) as f32, ((i / 3) * 185) as f32);
    let mut g = Graph::new("bench", Kind::Surface);
    g.nodes
        .push(Node::new("pos", Op::Input("world_position".into())).at(0.0, 0.0));
    g.nodes.push(
        Node::new("fbm", Op::Call("bevy_prism::noise::fbm3".into()))
            .at(at(1).0, at(1).1)
            .with("p", Wire::from("pos"))
            .with("octaves", Wire::Const(Lit::I32(5)))
            .with("lacunarity", Wire::Const(Lit::F32(2.0)))
            .with("gain", Wire::Const(Lit::F32(0.5))),
    );
    for i in 0..30 {
        let prev = if i == 0 {
            "fbm".to_string()
        } else {
            format!("m{}", i - 1)
        };
        g.nodes.push(
            Node::new(&format!("m{i}"), Op::Mix)
                .at(at(i + 2).0, at(i + 2).1)
                .with("a", Wire::from(&prev))
                .with("b", Wire::Const(Lit::F32(0.2 + 0.02 * i as f32)))
                .with("t", Wire::Const(Lit::F32(0.5))),
        );
    }
    g.nodes.push(
        Node::new("out", Op::SurfaceOutput)
            .at(at(32).0, at(32).1)
            .with("base_color", Wire::from("m29")),
    );
    let text = prism_nodes::write(&g);
    let Some(mut r) = rig("preview_gpu_cost", &[(path, text.clone())], path) else {
        return;
    };
    r.open(path, &text);
    let ids: Vec<String> = g
        .nodes
        .iter()
        .filter(|n| n.id != "out")
        .map(|n| n.id.clone())
        .collect();
    r.cmd(PreviewCommand::SetActive(true));
    r.cmd(PreviewCommand::SetView {
        path: path.into(),
        nodes: ids,
    });
    r.cmd(PreviewCommand::SetContinuous(true));
    r.gpu.update_until("32 tiles", 600, |w| {
        w.resource::<GraphPreviews>().tiles().len() == 32
    });
    r.gpu.update_n(60);
    assert_eq!(r.previews().tiles().len(), 32);
    // The same atlas camera, K times, each into its own target.
    let k = 60usize;
    let mut cams = Vec::new();
    for i in 0..k {
        let target =
            r.gpu
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    512,
                    512,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ));
        let cam = r
            .gpu
            .world_mut()
            .spawn((
                Camera3d::default(),
                Camera {
                    order: -150 - i as isize,
                    is_active: false,
                    clear_color: ClearColorConfig::Custom(Color::srgb(0.1, 0.1, 0.12)),
                    ..default()
                },
                RenderTarget::Image(ImageRenderTarget {
                    handle: target,
                    scale_factor: 1.0,
                }),
                Projection::Orthographic(OrthographicProjection {
                    scaling_mode: ScalingMode::Fixed {
                        width: 8.0,
                        height: 8.0,
                    },
                    ..OrthographicProjection::default_3d()
                }),
                Msaa::Off,
                DebandDither::Disabled,
                Tonemapping::None,
                RenderLayers::layer(prism_inspector_core::graph::ATLAS_LAYER),
                Transform::from_xyz(4.0, 4.0, 10.0),
            ))
            .id();
        cams.push(cam);
    }
    let time = |gpu: &mut GpuTestContext, frames: u32| {
        gpu.update_n(20);
        let t = std::time::Instant::now();
        gpu.update_n(frames);
        t.elapsed().as_secs_f64() * 1000.0 / frames as f64
    };
    let best = |r: &mut Rig, on: bool| {
        for c in &cams {
            r.gpu.world_mut().get_mut::<Camera>(*c).unwrap().is_active = on;
        }
        (0..3)
            .map(|_| time(&mut r.gpu, 90))
            .fold(f64::MAX, f64::min)
    };
    let off = best(&mut r, false);
    // The same cameras looking at an empty layer: what a camera costs by itself (its CPU and a
    // clear of 512 px), so that the tiles' share can be told apart.
    for c in &cams {
        r.gpu
            .world_mut()
            .entity_mut(*c)
            .insert(RenderLayers::layer(20));
    }
    let empty = best(&mut r, true);
    for c in &cams {
        r.gpu.world_mut().entity_mut(*c).insert(RenderLayers::layer(
            prism_inspector_core::graph::ATLAS_LAYER,
        ));
    }
    let on = best(&mut r, true);
    println!(
        "RESULT atlas gpu: {k} extra atlases (32 tiles, one an fbm3, 512 px each): {off:.3} ms/frame without, {empty:.3} with the cameras on an empty layer, {on:.3} with the tiles: {:.3} ms per atlas with its CPU, {:.3} ms for the tiles (their draw and their pixels) alone",
        (on - off) / k as f64,
        (on - empty) / k as f64
    );
}
