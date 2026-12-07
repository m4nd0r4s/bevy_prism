//! **No black thumbnail** (session U6, `docs/ux-overhaul-proposal.md` §7.2 "Preview invariants",
//! the regression test of the class of prism-c9z.82): a node's box shows a hatched skeleton until
//! its tile has really been drawn, and a tile it shows is never the atlas's clear color.
//!
//! The canvas is the real one, over the real previews (the atlas camera, the compile, the
//! pipeline): the graph opens, the skeletons are there, the first picture appears, and **at that
//! very frame** the atlas, read back the way a node box sees it, has pixels in every tile that a
//! box shows. A texture that arrives late (the pipeline is not ready for a while) keeps the
//! skeletons up and no picture until it is.
//!
//!   cargo test -p prism_inspector --test preview_tiles

use std::sync::Arc;
use std::time::Duration;

use bevy::asset::{AssetPath, LoadState, RenderAssetUsages};
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, ImageRenderTarget, RenderTarget, ScalingMode};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::feathers::FeathersPlugins;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::{DebandDither, Msaa};
use bevy::time::TimeUpdateStrategy;
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore};
use prism_inspector::widgets::node_canvas::{ThumbPicture, ThumbSkeleton};
use prism_inspector::widgets::*;
use prism_inspector_core::InspectorCorePlugin;
use prism_inspector_core::graph::{GraphClipboard, GraphPreviews, NodesPanelCommand as C};
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets, Rgba8Image};

const PATH: &str = "materials/texture_chain.pgraph";
const SIZE: Vec2 = Vec2::new(1400.0, 900.0);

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

/// A 64 by 64 texture with something to look at.
fn texture() -> Image {
    let n = 64usize;
    let mut data = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / 63.0, y as f32 / 63.0);
            let checker = ((x / 8) + (y / 8)) % 2 == 0;
            let (r, g, b) = if checker {
                (fx * 0.8 + 0.1, fy * 0.8 + 0.1, 0.85)
            } else {
                (0.95, 0.85, 0.2)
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
    viewport: Entity,
    h: Handle<DynamicSurfaceMaterial>,
}

fn rig(name: &str) -> Option<Rig> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    fs.write(PATH, &golden("g7/texture_chain.pgraph"));
    gpu.app()
        .add_plugins((
            FeathersPlugins,
            InspectorWidgetsPlugin,
            DynamicSurfaceMaterialPlugin,
            InspectorCorePlugin,
        ))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            50,
        )))
        .insert_resource(GraphClipboard { system: false })
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    let h: Handle<DynamicSurfaceMaterial> =
        gpu.world().resource::<AssetServer>().load(PATH.to_string());
    let id = h.id().untyped();
    gpu.update_until("loading the graph", 900, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    let root = gpu.spawn(Node {
        width: Val::Px(SIZE.x),
        height: Val::Px(SIZE.y),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let theme = gpu.world().resource::<InspectorFonts>().clone();
    let ids = {
        let w = gpu.world_mut();
        let mut q = bevy::ecs::world::CommandQueue::default();
        let ids = {
            let mut c = Commands::new(&mut q, w);
            spawn_node_canvas(&mut c, &theme, root)
        };
        q.apply(w);
        ids
    };
    {
        let mut c = gpu
            .world_mut()
            .get_mut::<NodeCanvas>(ids.viewport)
            .expect("the canvas");
        c.active = true;
        c.size = SIZE;
    }
    Some(Rig {
        gpu,
        viewport: ids.viewport,
        h,
    })
}

impl Rig {
    fn canvas(&mut self) -> Mut<'_, NodeCanvas> {
        self.gpu
            .world_mut()
            .get_mut::<NodeCanvas>(self.viewport)
            .unwrap()
    }

    fn open(&mut self) {
        self.gpu.world_mut().write_message(C::OpenGraph {
            path: PATH.into(),
            graph: Box::new(prism_nodes::parse(&golden("g7/texture_chain.pgraph")).unwrap()),
        });
        self.gpu.update_n(3);
        self.canvas().cancel_frame_all();
        // The nodes of the chain, at zoom 0.45 in the top left of the canvas.
        self.canvas().set_view(0.45, Vec2::new(10.0, 10.0));
        self.gpu.update_n(2);
    }

    fn pictures(&mut self) -> Vec<String> {
        let w = self.gpu.world_mut();
        let mut v: Vec<String> = w
            .query::<&ThumbPicture>()
            .iter(w)
            .map(|p| p.node.clone())
            .collect();
        v.sort();
        v
    }

    fn skeletons(&mut self) -> usize {
        let w = self.gpu.world_mut();
        w.query::<&ThumbSkeleton>().iter(w).count()
    }

    /// The atlas image as a node box sees it: a quad with the atlas as an unlit texture drawn by
    /// another camera (it does not need the atlas camera to be on while it is taken).
    fn atlas(&mut self) -> Rgba8Image {
        let atlas = self
            .gpu
            .world()
            .resource::<GraphPreviews>()
            .image()
            .expect("an atlas")
            .clone();
        let world = self.gpu.world_mut();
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
        self.gpu.update_n(4);
        let img = self.gpu.capture_target(&target);
        self.gpu.world_mut().entity_mut(cam).despawn();
        self.gpu.world_mut().entity_mut(quad).despawn();
        img
    }

    /// How many of a tile's pixels are not the atlas's clear color, and how many distinct colors
    /// it has: a drawn tile has both.
    fn tile_stats(&self, atlas: &Rgba8Image, node: &str) -> (usize, usize, usize) {
        let p = self.gpu.world().resource::<GraphPreviews>();
        let tag = p
            .tiles()
            .into_iter()
            .find(|(n, _)| n == node)
            .unwrap_or_else(|| panic!("`{node}` has no tile"))
            .1;
        let r = p.tile_rect(tag);
        let mut drawn = 0;
        let mut total = 0;
        let mut colors = std::collections::HashSet::new();
        for y in r.min.y as usize..r.max.y as usize {
            for x in r.min.x as usize..r.max.x as usize {
                let i = (y * atlas.width as usize + x) * 4;
                let px = [atlas.data[i], atlas.data[i + 1], atlas.data[i + 2]];
                total += 1;
                if !is_background(&px) {
                    drawn += 1;
                }
                colors.insert(px);
            }
        }
        (drawn, total, colors.len())
    }
}

/// The atlas's clear color (what an undrawn tile holds), give or take rounding.
fn is_background(p: &[u8; 3]) -> bool {
    let bg = [26i32, 26, 31];
    (0..3).all(|c| (p[c] as i32 - bg[c]).abs() <= 4)
}

#[test]
fn a_box_shows_a_skeleton_until_its_tile_is_drawn_and_a_picture_is_never_black() {
    let Some(mut r) = rig("tiles_never_black") else {
        return;
    };
    // The material's texture is a handle with no image yet (a texture still loading): no pipeline
    // can be specialized for the tiles, so nothing can be drawn until it arrives.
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
    r.open();
    // Right after the graph opened: skeletons, no picture.
    r.gpu.update_n(2);
    let skeletons = r.skeletons();
    assert!(
        skeletons > 0,
        "the boxes that want a picture show a skeleton"
    );
    assert!(
        r.pictures().is_empty(),
        "no picture before a tile exists: {:?}",
        r.pictures()
    );
    // The texture takes a while: the boxes stay skeletons, never a picture, never black.
    for _ in 0..40 {
        r.gpu.update_n(1);
        assert!(
            r.pictures().is_empty(),
            "a box showed a picture while its pipeline was not ready: {:?}",
            r.pictures()
        );
    }
    assert!(r.skeletons() > 0, "still skeletons");
    // prism-az1.73: a skeleton shimmers (its highlight moves) and holds still, with no highlight,
    // under reduced motion.
    let sweep = |r: &mut Rig| -> String {
        let w = r.gpu.world_mut();
        let mut q = w.query_filtered::<&bevy::ui::BackgroundGradient, With<ThumbSkeleton>>();
        q.iter(w)
            .next()
            .map(|g| format!("{:?}", g.0.get(1)))
            .expect("a skeleton")
    };
    let a = sweep(&mut r);
    r.gpu.update_n(3);
    let b = sweep(&mut r);
    assert_ne!(a, b, "the highlight of a skeleton moves");
    r.gpu
        .world_mut()
        .resource_mut::<prism_inspector::theme::PrismTheme>()
        .reduce_motion = true;
    r.gpu.update_n(2);
    let (c, d) = (sweep(&mut r), {
        r.gpu.update_n(3);
        sweep(&mut r)
    });
    assert_eq!(c, d, "under reduced motion the shimmer is still");
    r.gpu
        .world_mut()
        .resource_mut::<prism_inspector::theme::PrismTheme>()
        .reduce_motion = false;
    r.gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .insert(&late, texture())
        .expect("the late texture");
    // The first frame that has a picture: at that very frame the tiles it shows are drawn.
    let mut first = None;
    for frame in 0..400 {
        r.gpu.update_n(1);
        if !r.pictures().is_empty() {
            first = Some(frame);
            break;
        }
    }
    let frame = first.expect("pictures appear once the texture is there");
    let shown = r.pictures();
    // The read-back takes frames of its own: the atlas camera has to be on for it to have
    // anything to show, as it is while the pictures are new.
    r.gpu
        .world_mut()
        .write_message(prism_inspector_core::graph::PreviewCommand::SetContinuous(
            true,
        ));
    r.gpu.update_n(2);
    let atlas = r.atlas();
    for node in &shown {
        let (drawn, total, colors) = r.tile_stats(&atlas, node);
        assert!(
            drawn * 10 > total * 6 && colors > 2,
            "the picture of `{node}` (first shown at frame {frame}) is the atlas background: \
             {drawn} of {total} pixels drawn, {colors} colors"
        );
    }
    // Settled: every box that wants a picture has one, and each is a drawn tile.
    r.gpu.update_n(30);
    let atlas = r.atlas();
    let shown = r.pictures();
    assert!(shown.len() >= 5, "{shown:?}");
    for node in &shown {
        let (drawn, total, colors) = r.tile_stats(&atlas, node);
        assert!(
            drawn * 10 > total * 6 && colors > 2,
            "settled: the picture of `{node}` is black or empty: {drawn} of {total}, {colors} colors"
        );
    }
    // Each picture is an image node of the atlas, not a black fill.
    let w = r.gpu.world_mut();
    let mut q = w.query::<(&ThumbPicture, &ImageNode)>();
    assert_eq!(q.iter(w).count(), shown.len());
    assert!(q.iter(w).all(|(_, i)| i.rect.is_some()));
}
