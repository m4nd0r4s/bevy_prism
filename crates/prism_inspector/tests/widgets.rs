//! The inspector's custom widgets (prism-sjr.21, `docs/phase-4-design.md` §5.2): each one spawned
//! headless, checked by query; `plot` and `texture_view` are also rendered (UI into an
//! image) to prove that the shaders compile and draw.
//!
//!   cargo test -p prism_inspector --test widgets

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::feathers::FeathersPlugins;
use bevy::feathers::controls::FeathersNumberInput;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_gpu::TextureFormat;
use prism_inspector::widgets::*;
use prism_inspector_core::{GraphNodeInfo, GraphSnapshot};
use prism_test::GpuTestContext;

fn ctx(name: &str) -> Option<GpuTestContext> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    gpu.app()
        .add_plugins((FeathersPlugins, InspectorWidgetsPlugin))
        .insert_resource(UiTheme(create_dark_theme()));
    Some(gpu)
}

fn root(gpu: &mut GpuTestContext) -> Entity {
    gpu.spawn(Node {
        width: Val::Px(800.0),
        height: Val::Px(600.0),
        flex_direction: FlexDirection::Column,
        ..default()
    })
}

fn with_commands<R>(
    gpu: &mut GpuTestContext,
    f: impl FnOnce(&mut Commands, &InspectorFonts) -> R,
) -> R {
    let fonts = gpu.world().resource::<InspectorFonts>().clone();
    let w = gpu.world_mut();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let r = {
        let mut c = Commands::new(&mut q, w);
        f(&mut c, &fonts)
    };
    q.apply(w);
    r
}

#[derive(Resource, Default)]
struct Seen(Vec<String>);

#[test]
fn widget_tabs() {
    let Some(mut gpu) = ctx("widget_tabs") else {
        return;
    };
    gpu.app().init_resource::<Seen>();
    let r = root(&mut gpu);
    let bar = with_commands(&mut gpu, |c, f| spawn_tabs(c, f, r, &["A", "B", "C"], 0));
    gpu.world_mut()
        .entity_mut(bar)
        .observe(|ev: On<TabChanged>, mut seen: ResMut<Seen>| {
            seen.0.push(format!("tab {}", ev.index))
        });
    gpu.update_n(2);
    let tabs: Vec<(Entity, Tab)> = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &Tab)>();
        q.iter(w).map(|(e, t)| (e, *t)).collect()
    };
    assert_eq!(tabs.len(), 3);
    let c = tabs.iter().find(|(_, t)| t.index == 2).unwrap().0;
    gpu.world_mut().trigger(Activate { entity: c });
    gpu.update();
    assert_eq!(gpu.world().get::<TabBar>(bar).unwrap().selected, 2);
    assert_eq!(gpu.world().resource::<Seen>().0, ["tab 2"]);
}

#[test]
fn widget_vec_input() {
    let Some(mut gpu) = ctx("widget_vec_input") else {
        return;
    };
    gpu.app().init_resource::<Seen>();
    let r = root(&mut gpu);
    let row = with_commands(&mut gpu, |c, _| {
        spawn_vec_input(c, r, Vec4::new(1.0, 2.0, 3.0, 0.0), 3)
    });
    gpu.world_mut()
        .entity_mut(row)
        .observe(|ev: On<VecChange>, mut seen: ResMut<Seen>| {
            seen.0.push(format!("{:?}", ev.value))
        });
    gpu.update_n(3);
    let comps: Vec<(Entity, VecComponent)> = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &VecComponent)>();
        q.iter(w).map(|(e, c)| (e, *c)).collect()
    };
    assert_eq!(comps.len(), 3);
    let inputs = {
        let w = gpu.world_mut();
        w.query::<&FeathersNumberInput>().iter(w).count()
    };
    assert_eq!(inputs, 3);
    let y = comps.iter().find(|(_, c)| c.index == 1).unwrap().0;
    gpu.world_mut().trigger(ValueChange {
        source: y,
        value: 5.0f32,
        is_final: true,
    });
    gpu.update();
    assert_eq!(
        gpu.world().get::<VecInput>(row).unwrap().value,
        Vec4::new(1.0, 5.0, 3.0, 0.0)
    );
    assert_eq!(gpu.world().resource::<Seen>().0.len(), 1);
}

#[test]
fn widget_virtual_table_million_rows() {
    let Some(mut gpu) = ctx("widget_virtual_table_million_rows") else {
        return;
    };
    gpu.app().init_resource::<Seen>();
    let r = root(&mut gpu);
    let table = with_commands(&mut gpu, |c, f| {
        spawn_virtual_table(c, f, r, &["#", "value"], &[80.0], 1_000_000, 20)
    });
    gpu.world_mut()
        .entity_mut(table)
        .observe(|ev: On<RowActivated>, mut seen: ResMut<Seen>| {
            seen.0.push(format!("row {}", ev.row))
        });
    gpu.update_n(2);
    let (rows, cells) = {
        let w = gpu.world_mut();
        let rows = w.query::<&TableRow>().iter(w).count();
        let cells = w.query::<&TableCell>().iter(w).count();
        (rows, cells)
    };
    // Only the visible rows exist.
    assert_eq!((rows, cells), (20, 40));
    virtual_table::scroll_to(gpu.world_mut(), table, 500_000);
    let t = gpu.world().get::<VirtualTable>(table).unwrap().clone();
    assert_eq!(t.window(), 500_000..500_020);
    // The owner fills the window.
    let cells: Vec<Vec<String>> = t
        .window()
        .map(|i| vec![i.to_string(), format!("{}", i * 2)])
        .collect();
    gpu.world_mut().entity_mut(table).insert(VirtualTableData {
        first: 500_000,
        cells,
    });
    gpu.update();
    let texts: Vec<(usize, usize, String)> = {
        let w = gpu.world_mut();
        let mut q = w.query::<(&TableCell, &Text)>();
        q.iter(w)
            .map(|(c, t)| (c.slot, c.column, t.0.clone()))
            .collect()
    };
    let get = |s, c| {
        texts
            .iter()
            .find(|t| t.0 == s && t.1 == c)
            .unwrap()
            .2
            .clone()
    };
    assert_eq!(get(0, 0), "500000");
    assert_eq!(get(19, 1), "1000038");
    // End of the table: clamps at max_first.
    virtual_table::scroll_to(gpu.world_mut(), table, 5_000_000);
    assert_eq!(
        gpu.world().get::<VirtualTable>(table).unwrap().first,
        999_980
    );
    // Click on a row: absolute index.
    let row3 = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &TableRow)>();
        q.iter(w).find(|(_, r)| r.slot == 3).unwrap().0
    };
    gpu.world_mut().trigger(Activate { entity: row3 });
    gpu.update();
    assert_eq!(gpu.world().resource::<Seen>().0, ["row 999983"]);
}

#[test]
fn widget_tree() {
    let Some(mut gpu) = ctx("widget_tree") else {
        return;
    };
    let r = root(&mut gpu);
    let items = vec![
        TreeItem::node(
            "surface",
            vec![
                TreeItem::leaf("base_color", "0.5, 0.5, 0.5"),
                TreeItem::leaf("roughness", "0.6"),
            ],
        ),
        TreeItem::leaf("lit", "0.2, 0.3, 0.1"),
    ];
    with_commands(&mut gpu, |c, f| spawn_tree(c, f, r, &items, false));
    gpu.update_n(2);
    let (e, node) = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &TreeNode)>();
        let v: Vec<_> = q.iter(w).map(|(e, n)| (e, *n)).collect();
        assert_eq!(v.len(), 1);
        v[0]
    };
    assert_eq!(
        gpu.world().get::<Node>(node.children).unwrap().display,
        Display::None
    );
    gpu.world_mut().trigger(Activate { entity: e });
    gpu.update();
    assert_eq!(
        gpu.world().get::<Node>(node.children).unwrap().display,
        Display::Flex
    );
    assert!(gpu.world().get::<TreeNode>(e).unwrap().expanded);
}

#[test]
fn widget_graph_view_layers() {
    let Some(mut gpu) = ctx("widget_graph_view_layers") else {
        return;
    };
    let r = root(&mut gpu);
    let view = with_commands(&mut gpu, |c, _| {
        spawn_graph_view(c, r, Val::Px(600.0), Val::Px(300.0))
    });
    let node = |name: &str, rank| GraphNodeInfo {
        name: name.into(),
        kind: "dispatch".into(),
        stage: prism_graph::GpuStage::FrameStart,
        rank,
        batch: 0,
        inferred: false,
    };
    let g = GraphSnapshot {
        nodes: vec![
            node("reset", 0),
            node("cull", 1),
            node("audit", 2),
            node("grass", 3),
        ],
        edges: vec![
            (0, 1, "RAW counts".into()),
            (1, 2, "RAW visible".into()),
            (1, 3, "RAW visible".into()),
        ],
        diagnostics: vec![],
    };
    gpu.world_mut().get_mut::<GraphView>(view).unwrap().graph = g;
    gpu.update_n(2);
    let boxes: Vec<GraphBox> = {
        let w = gpu.world_mut();
        w.query::<&GraphBox>().iter(w).copied().collect()
    };
    let lines = {
        let w = gpu.world_mut();
        w.query::<&GraphLine>().iter(w).count()
    };
    assert_eq!((boxes.len(), lines), (4, 3));
    let layer = |i| boxes.iter().find(|b| b.node == i).unwrap().layer;
    assert_eq!([layer(0), layer(1), layer(2), layer(3)], [0, 1, 2, 2]);
}

/// prism-0cz.25: a layer with many nodes no longer runs past the view: the graph is fitted by an
/// automatic zoom until the user pans, and `refit` goes back to it.
#[test]
fn widget_graph_view_fits_a_wide_layer() {
    let Some(mut gpu) = ctx("widget_graph_view_fits_a_wide_layer") else {
        return;
    };
    let r = root(&mut gpu);
    let view = with_commands(&mut gpu, |c, _| {
        spawn_graph_view(c, r, Val::Px(440.0), Val::Px(300.0))
    });
    let node = |i: u32| GraphNodeInfo {
        name: format!("node_{i}"),
        kind: "dispatch".into(),
        stage: prism_graph::GpuStage::FrameStart,
        rank: i,
        batch: 0,
        inferred: false,
    };
    // 14 independent nodes: all in layer 0, 14 * 150 px wide at zoom 1.
    let g = GraphSnapshot {
        nodes: (0..14).map(node).collect(),
        edges: vec![],
        diagnostics: vec![],
    };
    let content = graph_view::content_size(&g);
    assert!(content.x > 2000.0, "{content:?}");
    gpu.world_mut().get_mut::<GraphView>(view).unwrap().graph = g;
    gpu.update_n(4);
    let (zoom, offset) = {
        let v = gpu.world().get::<GraphView>(view).unwrap();
        (v.zoom, v.offset)
    };
    assert!(
        (graph_view::MIN_FIT_ZOOM..0.25).contains(&zoom),
        "zoom {zoom}"
    );
    assert!(
        content.x * zoom + offset.x <= 440.5,
        "the layer runs past the view: {} px",
        content.x * zoom + offset.x
    );
    // The canvas transform maps the origin to `offset` (zoom around the origin).
    let t = gpu
        .world()
        .get::<UiTransform>(gpu.world().get::<Children>(view).unwrap()[0])
        .copied()
        .unwrap();
    assert_eq!(t, graph_view::canvas_transform(offset, zoom));

    // The user pans: the fit is left alone (a new graph size does not move the view).
    {
        let mut v = gpu.world_mut().get_mut::<GraphView>(view).unwrap();
        v.user = true;
        v.zoom = 1.0;
        v.offset = Vec2::new(-30.0, 5.0);
    }
    gpu.update_n(3);
    assert_eq!(gpu.world().get::<GraphView>(view).unwrap().zoom, 1.0);
    // Fit again.
    gpu.world_mut().get_mut::<GraphView>(view).unwrap().refit();
    gpu.update_n(3);
    let v = gpu.world().get::<GraphView>(view).unwrap();
    assert!(v.zoom < 0.25 && !v.user, "zoom {}", v.zoom);

    // A small graph keeps its natural size (never zoomed in).
    let small = GraphSnapshot {
        nodes: (0..2).map(node).collect(),
        edges: vec![(0, 1, "RAW x".into())],
        diagnostics: vec![],
    };
    gpu.world_mut().get_mut::<GraphView>(view).unwrap().graph = small;
    gpu.update_n(3);
    assert_eq!(gpu.world().get::<GraphView>(view).unwrap().zoom, 1.0);
}

#[test]
fn widget_plot_and_texture_view_render() {
    let Some(mut gpu) = ctx("widget_plot_and_texture_view_render") else {
        return;
    };
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            256,
            128,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let red = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_fill(
            bevy::render::render_resource::Extent3d {
                width: 4,
                height: 4,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            &[255, 0, 0, 255],
            TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        ));
    let cam = gpu.spawn((
        Camera2d,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    let r = gpu.spawn((
        Node {
            width: Val::Px(256.0),
            height: Val::Px(128.0),
            flex_direction: FlexDirection::Row,
            ..default()
        },
        UiTargetCamera(cam),
    ));
    with_commands(&mut gpu, |c, _| {
        spawn_plot(
            c,
            r,
            Plot {
                samples: vec![1.0; 16],
                range: Some((0.0, 1.0)),
                mode: PlotMode::Bars,
                color: LinearRgba::rgb(0.0, 1.0, 0.0),
            },
            128.0,
            128.0,
        );
        spawn_texture_view(c, r, TextureView::new(red), 128.0, 128.0);
    });
    let img = gpu.capture_target(&target);
    // Full bar (green) on the left; red texture on the right.
    let p = img.pixel(5, 64);
    assert!(p[1] > 200 && p[0] < 40, "plot: {p:?}");
    let t = img.pixel(192, 64);
    assert!(t[0] > 200 && t[1] < 40, "texture_view: {t:?}");
}

/// sRGB (byte) of a linear value, as the `Rgba8UnormSrgb` target stores it.
fn to_srgb8(l: f32) -> f32 {
    let l = l.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    s * 255.0
}

/// The viewer shows the texture color, with the checkerboard only where alpha < 1, and with the A
/// channel unchecked it ignores alpha (opaque RGB). 2×2 texture (`nearest` sampling): opaque red,
/// opaque green, white with alpha 0 (like a font atlas outside the glyphs) and blue with alpha 128.
/// Each pixel of both viewers is checked against the shader's math, with a tolerance.
#[test]
fn widget_texture_view_color_alpha_and_checker() {
    let Some(mut gpu) = ctx("widget_texture_view_color_alpha_and_checker") else {
        return;
    };
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            256,
            128,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    // Rows top to bottom: [red, green], [white a=0, blue a=128].
    let texels: [[u8; 4]; 4] = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [255, 255, 255, 0],
        [0, 0, 255, 128],
    ];
    let mut image = Image::new(
        bevy::render::render_resource::Extent3d {
            width: 2,
            height: 2,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        texels.concat(),
        TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.sampler = bevy::image::ImageSampler::nearest();
    let quad = gpu.world_mut().resource_mut::<Assets<Image>>().add(image);
    let cam = gpu.spawn((
        Camera2d,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    let r = gpu.spawn((
        Node {
            width: Val::Px(256.0),
            height: Val::Px(128.0),
            flex_direction: FlexDirection::Row,
            ..default()
        },
        UiTargetCamera(cam),
    ));
    with_commands(&mut gpu, |c, _| {
        spawn_texture_view(c, r, TextureView::new(quad.clone()), 128.0, 128.0);
        let mut opaque = TextureView::new(quad.clone());
        opaque.channels[3] = false;
        spawn_texture_view(c, r, opaque, 128.0, 128.0);
    });
    let img = gpu.capture_target(&target);

    // The shader's math (`texture_view.wesl`), in linear: checkerboard 0.18/0.28 in 16 px squares.
    let srgb_to_linear = |b: u8| {
        let s = b as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let expected = |x: u32, y: u32, use_alpha: bool| -> [f32; 3] {
        let t = texels[((y / 64) * 2 + x / 64) as usize];
        let rgb = [t[0], t[1], t[2]].map(srgb_to_linear);
        let a = if use_alpha { t[3] as f32 / 255.0 } else { 1.0 };
        let check = if ((x % 16) < 8) != ((y % 16) < 8) {
            0.28
        } else {
            0.18
        };
        rgb.map(|c| to_srgb8(check * (1.0 - a) + c * a))
    };
    let mut worst = 0.0f32;
    let mut checker_px = [0usize; 2];
    for (ox, use_alpha) in [(0u32, true), (128u32, false)] {
        for y in 0..128u32 {
            for x in 0..128u32 {
                // Away from the edges between texels.
                if (60..68).contains(&x) || (60..68).contains(&y) {
                    continue;
                }
                let p = img.pixel(ox + x, y);
                let e = expected(x, y, use_alpha);
                for k in 0..3 {
                    let d = (p[k] as f32 - e[k]).abs();
                    worst = worst.max(d);
                    assert!(
                        d <= 3.0,
                        "pixel ({}, {y}) with alpha={use_alpha}: {p:?}, expected {e:?}",
                        ox + x
                    );
                }
                // Where alpha is 0 (only with A on) the pixel is the checkerboard: both squares show up.
                if use_alpha && x < 60 && y >= 68 {
                    checker_px[usize::from(p[0] > 130)] += 1;
                }
            }
        }
    }
    assert!(
        checker_px[0] > 500 && checker_px[1] > 500,
        "checkerboard under alpha 0: {checker_px:?}"
    );
    println!(
        "texture_view: largest deviation {worst:.1} (0..255), checkerboard squares {checker_px:?}"
    );
}
