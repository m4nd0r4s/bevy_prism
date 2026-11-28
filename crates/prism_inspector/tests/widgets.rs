//! Widgets próprios do inspector (prism-sjr.21, `docs/fase-4-design.md` §5.2): cada um spawnado
//! headless, conferido por query; o `plot` e o `texture_view` também renderizados (UI numa
//! imagem) para provar que os shaders compilam e desenham.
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
        println!("SKIP {name}: sem adapter de GPU");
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
        spawn_virtual_table(c, f, r, &["#", "valor"], &[80.0], 1_000_000, 20)
    });
    gpu.world_mut()
        .entity_mut(table)
        .observe(|ev: On<RowActivated>, mut seen: ResMut<Seen>| {
            seen.0.push(format!("linha {}", ev.row))
        });
    gpu.update_n(2);
    let (rows, cells) = {
        let w = gpu.world_mut();
        let rows = w.query::<&TableRow>().iter(w).count();
        let cells = w.query::<&TableCell>().iter(w).count();
        (rows, cells)
    };
    // Só as linhas visíveis existem.
    assert_eq!((rows, cells), (20, 40));
    virtual_table::scroll_to(gpu.world_mut(), table, 500_000);
    let t = gpu.world().get::<VirtualTable>(table).unwrap().clone();
    assert_eq!(t.window(), 500_000..500_020);
    // O dono preenche a janela.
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
    // Fim da tabela: corta em max_first.
    virtual_table::scroll_to(gpu.world_mut(), table, 5_000_000);
    assert_eq!(
        gpu.world().get::<VirtualTable>(table).unwrap().first,
        999_980
    );
    // Clique numa linha: índice absoluto.
    let row3 = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &TableRow)>();
        q.iter(w).find(|(_, r)| r.slot == 3).unwrap().0
    };
    gpu.world_mut().trigger(Activate { entity: row3 });
    gpu.update();
    assert_eq!(gpu.world().resource::<Seen>().0, ["linha 999983"]);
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
    // Barra cheia (verde) à esquerda; textura vermelha à direita.
    let p = img.pixel(5, 64);
    assert!(p[1] > 200 && p[0] < 40, "plot: {p:?}");
    let t = img.pixel(192, 64);
    assert!(t[0] > 200 && t[1] < 40, "texture_view: {t:?}");
}
