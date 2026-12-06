//! Typed `.mat.ron` (prism-sjr.1) and inheritance with cycles (prism-sjr.2),
//! `docs/phase-4-design.md` §2.2-2.3.
//!
//! - `mat_typed_equals_code`: `Rock` from `materials/rock.mat.ron` = the same `Rock` built in
//!   Rust: `bind_group_data()`, `params` uniform bytes, the texture's `AssetPath` and an `Exact`
//!   golden.
//! - `mat_unknown_field`: unknown field → error with file:line:column and "did you mean".
//! - `mat_parent_chain`: `rock_mossy` inherits from `rock` and overrides the moss; `+0` pipelines.
//! - `mat_parent_cycle`: `cycle_a → cycle_b → cycle_a` yields an `AssetLoadFailedEvent` with the
//!   chain.
//!
//!   cargo test -p prism_asset --test mat_typed

mod common;

use bevy::asset::{AssetLoadFailedEvent, LoadState};
use bevy::prelude::*;
use common::Rock;
use prism_asset::{MatFields, MatValue};
use prism_bevy_compat::material::AsBindGroup;
use prism_bevy_compat::pipelines::{self, PipelineState};
use prism_bevy_compat::schedule::RenderApp;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, PreviewScene, PreviewSettings, Tolerance, prism_test};

fn rock_code(server: &AssetServer) -> Rock {
    Rock {
        tint: Srgba::new(0.62, 0.58, 0.52, 1.0).into(),
        moss_amount: 0.6,
        uv_scale: Vec2::new(3.0, 2.0),
        moss: Some(server.load("textures/moss.png")),
        triplanar: true,
        blend: Blend::Opaque,
    }
}

fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(&format!("loading {path}"), 600, |w| {
        let s = w.resource::<AssetServer>();
        match s.load_state(id) {
            LoadState::Failed(e) => panic!("{path}: {e}"),
            _ => s.is_loaded_with_dependencies(id),
        }
    });
    h
}

fn load_error(gpu: &mut GpuTestContext, path: &str) -> String {
    let h: Handle<Rock> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let mut msg = String::new();
    gpu.update_until(&format!("the failure of {path}"), 600, |w| {
        match w.resource::<AssetServer>().load_state(&h) {
            LoadState::Failed(e) => {
                msg = e.to_string();
                true
            }
            LoadState::Loaded => panic!("{path} should fail"),
            _ => false,
        }
    });
    msg
}

fn pipelines_with(gpu: &mut GpuTestContext, prefix: &str) -> usize {
    let render = gpu.app().get_sub_app(RenderApp).expect("render world");
    let snap = pipelines::snapshot(render.world());
    assert!(
        snap.with_prefix(prefix)
            .all(|p| p.state == PipelineState::Ok),
        "{prefix} pipelines with errors: {:?}",
        snap.by_label()
    );
    snap.count(prefix)
}

#[prism_test]
fn mat_typed_equals_code(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let h = load::<Rock>(gpu, "materials/rock.mat.ron");
    let server = gpu.world().resource::<AssetServer>().clone();
    let file = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&h)
        .unwrap()
        .clone();
    let code = rock_code(&server);
    // Same pipeline key, same uniform bytes, same texture.
    assert!(
        file.bind_group_data() == code.bind_group_data(),
        "different Key"
    );
    assert_eq!(
        common::rock_uniform_bytes(&file),
        common::rock_uniform_bytes(&code)
    );
    assert_eq!(
        server.get_path(file.moss.as_ref().unwrap().id()),
        server.get_path(code.moss.as_ref().unwrap().id())
    );
    assert_eq!(file.mat_read(), code.mat_read());
    // `Exact` differential golden.
    let s = PreviewSettings::default();
    let from_file = gpu.render_preview_with(PreviewScene::Sphere, &s, |w, a| {
        w.spawn((
            Mesh3d(a.sphere.clone()),
            MeshMaterial3d(h.clone()),
            a.transforms[0],
        ));
    });
    let from_code = gpu.render_material_preview(code, PreviewScene::Sphere);
    gpu.assert_images_match("mat_typed_rock", &from_file, &from_code, Tolerance::Exact);
    gpu.assert_golden("mat_typed_rock", &from_file, Tolerance::Exact);
}

#[prism_test]
fn mat_unknown_field(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let e = load_error(gpu, "materials/bad_field.mat.ron");
    println!("{e}");
    assert!(e.contains("materials/bad_field.mat.ron:3:"), "{e}");
    assert!(e.contains("did you mean `moss_amount`"), "{e}");
}

#[prism_test]
fn mat_parent_chain(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    let rock = load::<Rock>(gpu, "materials/rock.mat.ron");
    let mossy = load::<Rock>(gpu, "materials/rock_mossy.mat.ron");
    let (r, m) = {
        let a = gpu.world().resource::<Assets<Rock>>();
        (
            a.get(&rock).unwrap().clone(),
            a.get(&mossy).unwrap().clone(),
        )
    };
    assert_eq!(m.moss_amount, 0.9);
    assert_eq!(m.tint, r.tint, "inherited from the parent");
    assert_eq!(m.uv_scale, r.uv_scale);
    assert_eq!(m.moss, r.moss);
    assert!(
        m.bind_group_data() == r.bind_group_data(),
        "same variants → same key"
    );
    // `rock_mossy` creates no new pipeline: `rock` alone first, then both.
    let mut before = 0;
    let (only_rock, both) = gpu.render_preview_twice(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                MeshMaterial3d(rock.clone()),
                a.transforms[0],
            ));
        },
        |gpu| {
            before = pipelines_with(gpu, "prism_material_rock_");
            let sphere = gpu
                .world_mut()
                .resource_mut::<Assets<Mesh>>()
                .add(Sphere::new(0.6).mesh().uv(64, 40));
            gpu.world_mut().spawn((
                Mesh3d(sphere),
                MeshMaterial3d(mossy.clone()),
                Transform::from_xyz(1.5, 0.6, 0.0),
            ));
        },
    );
    let after = pipelines_with(gpu, "prism_material_rock_");
    println!("pipelines prism_material_rock_: {before} → {after}");
    assert!(before > 0);
    assert_eq!(before, after, "rock_mossy should share rock's pipelines");
    gpu.assert_images_differ("mat_parent_mossy_visible", &only_rock, &both);
}

#[derive(Resource, Default)]
struct Failed(Vec<String>);

fn collect_failed(mut ev: MessageReader<AssetLoadFailedEvent<Rock>>, mut out: ResMut<Failed>) {
    for e in ev.read() {
        out.0.push(format!("{}: {}", e.path, e.error));
    }
}

#[prism_test]
fn mat_parent_cycle(gpu: &mut GpuTestContext) {
    common::setup(gpu.app());
    gpu.app()
        .init_resource::<Failed>()
        .add_systems(Update, collect_failed);
    let e = load_error(gpu, "materials/cycle_a.mat.ron");
    println!("{e}");
    let chain = "materials/cycle_a.mat.ron → materials/cycle_b.mat.ron → materials/cycle_a.mat.ron";
    assert!(e.contains(chain), "{e}");
    gpu.update_until("the AssetLoadFailedEvent", 60, |w| {
        !w.resource::<Failed>().0.is_empty()
    });
    let ev = &gpu.world().resource::<Failed>().0;
    assert!(ev.iter().any(|m| m.contains(chain)), "{ev:?}");
}

#[test]
fn schema_has_ui_metadata() {
    let s = Rock::mat_schema();
    let moss = s.field("moss_amount").unwrap();
    assert_eq!(moss.range, Some((0.0, 1.0)));
    assert_eq!(moss.ui, Some("slider"));
    assert_eq!(s.name, "rock");
    let mut r = Rock::default();
    assert_eq!(
        r.mat_set("moss_amount", &MatValue::F32(0.0)).unwrap(),
        prism_asset::Changed::No
    );
    assert!(r.mat_set("tint", &MatValue::F32(1.0)).is_err());
}

/// `///` comments reach `fields()` (and so the inspector's tooltips) and `#[param(group = "..")]`
/// reaches the category of the Details panel (prism-az1.6); a field without them has an empty
/// doc and no group.
#[test]
fn schema_has_docs_and_groups() {
    let s = Rock::mat_schema();
    let moss = s.field("moss_amount").unwrap();
    assert_eq!(
        moss.doc,
        "How much moss grows on the upward faces.\n\n0 is bare stone."
    );
    assert_eq!(moss.group, Some("Moss"));
    // `group` also works on `#[texture]`.
    let tex = s.field("moss").unwrap();
    assert_eq!(tex.doc, "The moss albedo.");
    assert_eq!(tex.group, Some("Moss"));
    for plain in ["tint", "uv_scale", "triplanar", "blend"] {
        let f = s.field(plain).unwrap();
        assert_eq!((f.doc, f.group), ("", None), "{plain}");
    }
}
