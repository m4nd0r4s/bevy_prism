//! `DynamicSurfaceMaterial` (prism-sjr.3) e o spike P4a (prism-sjr.18): o caminho apagado com
//! layout por asset desenha **exatamente** o mesmo que os materiais tipados equivalentes, em
//! forward, prepass (normal + SSAO), sombras (as duas luzes do preview têm sombra) e deferred,
//! com dois layouts diferentes no mesmo frame (`Pebble`: 1 param; `Rock`: 3 params + textura +
//! variante).
//!
//!   cargo test -p prism_asset --test dynamic_material

mod common;

use bevy::prelude::*;
use common::{Pebble, Rock, pebble_def, rock_def, rock_dynamic};
use prism_asset::MatType;
use prism_asset::prelude::*;
use prism_bevy_compat::pipelines;
use prism_bevy_compat::schedule::RenderApp;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

fn rock(moss: Option<Handle<Image>>) -> Rock {
    Rock {
        moss_amount: 0.6,
        tint: LinearRgba::new(0.55, 0.5, 0.45, 1.0),
        uv_scale: Vec2::new(3.0, 2.0),
        moss,
        triplanar: true,
        blend: Blend::Opaque,
    }
}

fn pebble() -> Pebble {
    Pebble {
        tint: LinearRgba::new(0.2, 0.3, 0.8, 1.0),
    }
}

/// Pebble na âncora 0, Rock (com textura) nas âncoras 1 e 2.
fn render(gpu: &mut GpuTestContext, s: &PreviewSettings, dynamic: bool) -> Rgba8Image {
    gpu.render_preview_with(PreviewScene::SpheresRow, s, |world, anchors| {
        let r = rock(Some(anchors.checker.clone()));
        let mesh = || Mesh3d(anchors.sphere.clone());
        let t = &anchors.transforms;
        if dynamic {
            let mut assets = world.resource_mut::<Assets<DynamicSurfaceMaterial>>();
            let mut p = DynamicSurfaceMaterial::new(pebble_def()).unwrap();
            p.set("tint", pebble().tint).unwrap();
            let p = assets.add(p);
            let r = assets.add(rock_dynamic(&r));
            world.spawn((mesh(), DynamicMaterial3d(p), t[0]));
            world.spawn((mesh(), DynamicMaterial3d(r.clone()), t[1]));
            world.spawn((mesh(), DynamicMaterial3d(r), t[2]));
        } else {
            let p = world.resource_mut::<Assets<Pebble>>().add(pebble());
            let r = world.resource_mut::<Assets<Rock>>().add(r);
            world.spawn((mesh(), MeshMaterial3d(p), t[0]));
            world.spawn((mesh(), MeshMaterial3d(r.clone()), t[1]));
            world.spawn((mesh(), MeshMaterial3d(r), t[2]));
        }
    })
}

fn check(gpu: &mut GpuTestContext, label: &str, s: &PreviewSettings) {
    let typed = render(gpu, s, false);
    let dynamic = render(gpu, s, true);
    gpu.assert_images_match(label, &typed, &dynamic, Tolerance::Exact);
    gpu.assert_golden(label, &typed, Tolerance::Exact);
}

#[prism_test]
fn dynamic_equals_typed_forward_and_shadows(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    check(gpu, "dynamic_forward", &PreviewSettings::default());
}

#[prism_test]
fn dynamic_equals_typed_prepass_ssao(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let s = PreviewSettings {
        prepass: PrepassSet::DEPTH_NORMAL_SSAO,
        ..default()
    };
    check(gpu, "dynamic_prepass_ssao", &s);
}

#[prism_test]
fn dynamic_equals_typed_deferred(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let s = PreviewSettings {
        deferred: true,
        ..default()
    };
    check(gpu, "dynamic_deferred", &s);
}

fn material_pipelines(gpu: &mut GpuTestContext, prefix: &str) -> usize {
    let render = gpu.app().get_sub_app(RenderApp).expect("render world");
    pipelines::snapshot(render.world()).count(prefix)
}

/// `set` em runtime muda os pixels sem criar pipeline; o controle (`set_variant`) cria.
#[prism_test]
fn dynamic_set_changes_pixels_without_new_pipeline(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let handle = gpu
        .world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .add(rock_dynamic(&rock(None)));
    let h = handle.clone();
    let mut counts = (0, 0);
    let (before, after) = gpu.render_preview_twice(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        |world, anchors| {
            world.spawn((
                Mesh3d(anchors.sphere.clone()),
                DynamicMaterial3d(h),
                anchors.transforms[0],
            ));
        },
        |gpu| {
            counts.0 = material_pipelines(gpu, "prism_material_rock_");
            let mut assets = gpu
                .world_mut()
                .resource_mut::<Assets<DynamicSurfaceMaterial>>();
            let mut m = assets.get_mut(&handle).unwrap();
            assert_eq!(
                m.set("moss_amount", 0.95).unwrap(),
                prism_asset::Changed::Yes
            );
        },
    );
    counts.1 = material_pipelines(gpu, "prism_material_rock_");
    gpu.assert_images_differ("dynamic_set_moss", &before, &after);
    println!(
        "pipelines prism_material_rock_: antes {}, depois {}",
        counts.0, counts.1
    );
    assert!(counts.0 > 0, "o contador deveria ver os pipelines do rock");
    assert_eq!(counts.0, counts.1, "set de param não pode criar pipeline");
}

// ---------------------------------------------------------------------------
// Sem GPU
// ---------------------------------------------------------------------------

#[test]
fn dynamic_module_equals_derived_module() {
    let (m, typed) = Rock::generated_module();
    let (dm, dynamic) = rock_def().generated_module();
    assert_eq!(m, dm);
    assert_eq!(typed, dynamic);
    let (_, typed) = Pebble::generated_module();
    assert_eq!(typed, pebble_def().generated_module().1);
}

#[test]
fn dynamic_uniform_bytes_equal_typed() {
    for blend in [Blend::Opaque, Blend::Masked(0.3)] {
        let mut r = rock(None);
        r.blend = blend;
        assert_eq!(
            common::rock_uniform_bytes(&r),
            rock_dynamic(&r).uniform_bytes(),
            "{blend:?}"
        );
    }
}

#[test]
fn dynamic_set_is_type_checked() {
    let mut d = DynamicSurfaceMaterial::new(rock_def()).unwrap();
    assert_eq!(
        d.set("moss_amount", 0.5).unwrap(),
        prism_asset::Changed::Yes
    );
    assert_eq!(d.set("moss_amount", 0.5).unwrap(), prism_asset::Changed::No);
    assert!(d.set("moss_amount", Vec2::ONE).is_err());
    let e = d.set("mos_amount", 0.5).unwrap_err().to_string();
    assert!(e.contains("você quis dizer `moss_amount`"), "{e}");
    assert_eq!(d.get("moss_amount"), Some(MatValue::F32(0.5)));
    // Layouts diferentes → `def_id` diferentes.
    assert_ne!(rock_def().id(), pebble_def().id());
    assert_ne!(
        rock_def().id(),
        rock_def().with_param("extra", MatType::F32).id()
    );
}

// ---------------------------------------------------------------------------
// `.mat.ron` dinâmico (`shader:` em vez de `type:`)
// ---------------------------------------------------------------------------

fn wait_loaded(gpu: &mut GpuTestContext, id: bevy::asset::UntypedAssetId) {
    gpu.update_until("o material carregar", 600, |w| {
        let s = w.resource::<AssetServer>();
        if let bevy::asset::LoadState::Failed(e) = s.load_state(id) {
            panic!("{e}");
        }
        s.is_loaded_with_dependencies(id)
    });
}

/// `lava.mat.ron` (dinâmico, `shader: "materials/rock.wesl"`) = `rock.mat.ron` (tipado).
#[prism_test]
fn dynamic_from_file_equals_typed_file(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let server = gpu.world().resource::<AssetServer>().clone();
    let typed: Handle<Rock> = server.load("materials/rock.mat.ron");
    let dynamic: Handle<DynamicSurfaceMaterial> = server.load("materials/lava.mat.ron");
    wait_loaded(gpu, typed.id().untyped());
    wait_loaded(gpu, dynamic.id().untyped());
    {
        let d = gpu
            .world()
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(&dynamic)
            .unwrap();
        assert_eq!(d.def().name, "rock");
        assert_eq!(d.def().ui, vec![("moss_amount".to_string(), (0.0, 1.0))]);
        let t = gpu.world().resource::<Assets<Rock>>().get(&typed).unwrap();
        assert_eq!(d.uniform_bytes(), common::rock_uniform_bytes(t));
    }
    let s = PreviewSettings::default();
    let a = gpu.render_preview_with(PreviewScene::Sphere, &s, |w, an| {
        w.spawn((
            Mesh3d(an.sphere.clone()),
            MeshMaterial3d(typed.clone()),
            an.transforms[0],
        ));
    });
    let b = gpu.render_preview_with(PreviewScene::Sphere, &s, |w, an| {
        w.spawn((
            Mesh3d(an.sphere.clone()),
            DynamicMaterial3d(dynamic.clone()),
            an.transforms[0],
        ));
    });
    gpu.assert_images_match("dynamic_file", &a, &b, Tolerance::Exact);
    // O mesmo golden do `mat_typed_equals_code` (mesma cena, mesmo material).
    gpu.assert_golden("mat_typed_rock", &b, Tolerance::Exact);
}

#[test]
fn dynamic_bare_int_is_ambiguous() {
    use bevy::asset::AssetPath;
    use prism_asset::chain::ChainFile;
    use prism_asset::dynamic::build_dynamic;
    let chain = [ChainFile {
        path: AssetPath::parse("materials/x.mat.ron").into_owned(),
        src: "(\n    shader: \"materials/x.wesl\",\n    params: ( steps: 8 ),\n)".into(),
    }];
    let e = build_dynamic(&chain, &mut |_| Handle::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("materials/x.mat.ron:3:22"), "{e}");
    assert!(e.contains("U32(8)"), "{e}");
    // Pai declara, filho só sobrescreve; mudar o tipo no filho é erro.
    let chain = [
        ChainFile {
            path: AssetPath::parse("materials/c.mat.ron").into_owned(),
            src: "( parent: \"materials/p.mat.ron\", params: ( k: (1.0, 2.0) ) )".into(),
        },
        ChainFile {
            path: AssetPath::parse("materials/p.mat.ron").into_owned(),
            src: "( shader: \"materials/x.wesl\", params: ( k: 1.5 ) )".into(),
        },
    ];
    let e = build_dynamic(&chain, &mut |_| Handle::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("mudar o tipo no filho"), "{e}");
}
