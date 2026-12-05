//! Full hot reload (prism-sjr.5) and the validation gate with rollback (prism-sjr.20),
//! `docs/phase-4-design.md` §3.1-3.2: one test per table row, on the in-memory harness
//! (prism-sjr.19), with `+N`/`+0` pipeline counts by label prefix.
//!
//!   cargo test -p prism_asset --test hot_reload

mod common;

use bevy::asset::LoadState;
use bevy::prelude::*;
use common::{Pebble, Rock};
use prism_bevy_compat::pipelines::{self, PipelineSnapshot, PipelineState};
use prism_bevy_compat::schedule::RenderApp;
use prism_shader::{ShaderError, ShaderGate};
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSession, PreviewSettings,
    Rgba8Image,
};

/// Context with the in-memory source; `None` (SKIP) without a GPU.
fn hot(name: &str) -> Option<(GpuTestContext, HotAssets)> {
    hot_with(name, |_| {})
}

/// Like [`hot`], with `prep` writing files **before** the materials are registered (which already
/// loads the user modules).
fn hot_with(name: &str, prep: impl FnOnce(&HotAssets)) -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name} (no GPU adapter)");
        return None;
    };
    prep(gpu.hot_assets().expect("hot_reload"));
    common::setup(gpu.app());
    gpu.app()
        .init_resource::<Errors>()
        .init_resource::<ImageEvents>()
        .add_systems(Last, (collect_errors, collect_images));
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    Some((gpu, fs))
}

#[derive(Resource, Default)]
struct Errors(Vec<prism_shader::ShaderDiagnostic>);

fn collect_errors(mut ev: MessageReader<ShaderError>, mut out: ResMut<Errors>) {
    out.0.extend(ev.read().map(|e| e.0.clone()));
}

/// Images with `AssetEvent::Modified`.
#[derive(Resource, Default)]
struct ImageEvents(Vec<AssetId<Image>>);

fn collect_images(mut ev: MessageReader<AssetEvent<Image>>, mut out: ResMut<ImageEvents>) {
    for e in ev.read() {
        if let AssetEvent::Modified { id } = e {
            out.0.push(*id);
        }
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

fn snap(gpu: &mut GpuTestContext) -> PipelineSnapshot {
    let render = gpu.app().get_sub_app(RenderApp).expect("render world");
    pipelines::snapshot(render.world())
}

/// Ids of the pipelines with `prefix`, all of them `Ok`.
fn ids_ok(gpu: &mut GpuTestContext, prefix: &str) -> Vec<usize> {
    let s = snap(gpu);
    let v: Vec<_> = s.with_prefix(prefix).collect();
    assert!(
        v.iter().all(|p| p.state == PipelineState::Ok),
        "{prefix} pipelines not Ok: {:?}",
        s.by_label()
    );
    v.iter().map(|p| p.id).collect()
}

/// A sphere with `h` in the center.
fn sphere<M: Material>(gpu: &mut GpuTestContext, h: &Handle<M>) -> (PreviewSession, Rgba8Image) {
    let h = h.clone();
    let s = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((Mesh3d(a.sphere.clone()), MeshMaterial3d(h), a.transforms[0]));
        },
    );
    let img = gpu.preview_capture(&s);
    (s, img)
}

fn gate(gpu: &GpuTestContext) -> &ShaderGate {
    gpu.world().resource::<ShaderGate>()
}

// ---------------------------------------------------------------------------
// `.wesl` body (gate, prism-sjr.20)
// ---------------------------------------------------------------------------

#[test]
fn hot_body_valid() {
    let Some((mut gpu, fs)) = hot("hot_body_valid") else {
        return;
    };
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, before) = sphere(&mut gpu, &rock);
    let ids = ids_ok(&mut gpu, "prism_material_rock_");
    let src = fs.read("materials/rock.wesl").unwrap();
    fs.modify(
        "materials/rock.wesl",
        &src.replace(
            "s.roughness = 0.6;",
            "s.roughness = 0.6;\n    s.base_color = vec3<f32>(0.9, 0.1, 0.1);",
        ),
    );
    gpu.update_until("the gate to accept the .wesl", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    let after = gpu.preview_capture(&s);
    let r = gate(&gpu).reports().last().unwrap().clone();
    println!(
        "hot_body_valid: {} compositions validated, pipelines {:?}",
        r.compositions, r.pipelines
    );
    assert!(r.accepted);
    assert_ne!(before, after, "the new body should change the pixels");
    assert_eq!(
        ids_ok(&mut gpu, "prism_material_rock_"),
        ids,
        "Bevy recompiles under the same id (B2): +0 pipelines"
    );
    assert!(gpu.world().resource::<Errors>().0.is_empty());
    gpu.preview_end(s);
}

#[test]
fn hot_body_invalid() {
    let Some((mut gpu, fs)) = hot("hot_body_invalid") else {
        return;
    };
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, before) = sphere(&mut gpu, &rock);
    let ids = ids_ok(&mut gpu, "prism_material_rock_");
    let src = fs.read("materials/rock.wesl").unwrap();
    let bad_line = src
        .lines()
        .position(|l| l.contains("s.roughness = 0.6;"))
        .unwrap() as u32
        + 1;
    fs.modify(
        "materials/rock.wesl",
        &src.replace("s.roughness = 0.6;", "s.roughness = ;"),
    );
    // One capture per frame from the modify until the gate rejects, plus 8 more frames.
    let frames = gpu.preview_capture_until(&s, 300, 8, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(
            *f, before,
            "frame {i} after the modify changed (or drew nothing)"
        );
    }
    let errors = gpu.world().resource::<Errors>().0.clone();
    println!(
        "hot_body_invalid: {} frames captured; error: {}",
        frames.len(),
        errors.first().map(|e| e.to_string()).unwrap_or_default()
    );
    assert_eq!(errors.len(), 1, "one ShaderError: {errors:#?}");
    assert_eq!(errors[0].file.as_deref(), Some("materials/rock.wesl"));
    assert_eq!(errors[0].line, Some(bad_line), "{}", errors[0]);
    assert_eq!(ids_ok(&mut gpu, "prism_material_rock_"), ids);
    let wesl = gpu
        .world()
        .resource::<AssetServer>()
        .get_handle::<Shader>("materials/rock.wesl")
        .unwrap();
    assert!(gate(&gpu).has_rejected(&wesl));

    // Fixing the file applies the new version.
    fs.modify(
        "materials/rock.wesl",
        &src.replace(
            "s.roughness = 0.6;",
            "s.roughness = 0.6;\n    s.base_color = vec3<f32>(0.1, 0.1, 0.9);",
        ),
    );
    gpu.update_until("the gate to accept the fix", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    let fixed = gpu.preview_capture(&s);
    assert_ne!(fixed, before);
    assert_eq!(ids_ok(&mut gpu, "prism_material_rock_"), ids);
    gpu.preview_end(s);
}

#[test]
fn hot_import() {
    // `rock.wesl` imports `materials/common.wesl`; `pebble.wesl` does not.
    let Some((mut gpu, fs)) = hot_with("hot_import", |fs| {
        fs.write(
            "materials/common.wesl",
            "fn tint_boost() -> f32 { return 1.0; }\n",
        );
        let src = fs.read("materials/rock.wesl").unwrap();
        fs.write(
            "materials/rock.wesl",
            &src.replace(
                "import prism_generated::rock;",
                "import prism_generated::rock;\nimport package::materials::common;",
            )
            .replace(
                "s.roughness = 0.6;",
                "s.roughness = 0.6;\n    s.base_color = s.base_color * common::tint_boost();",
            ),
        );
    }) else {
        return;
    };
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let pebble = gpu
        .world_mut()
        .resource_mut::<Assets<Pebble>>()
        .add(Pebble {
            tint: LinearRgba::new(0.2, 0.4, 0.8, 1.0),
        });
    let s = gpu.preview_begin(
        PreviewScene::SpheresRow,
        &PreviewSettings::default(),
        move |w, a| {
            w.spawn((
                Mesh3d(a.sphere.clone()),
                MeshMaterial3d(rock),
                a.transforms[0],
            ));
            w.spawn((
                Mesh3d(a.sphere.clone()),
                MeshMaterial3d(pebble),
                a.transforms[2],
            ));
        },
    );
    let before = gpu.preview_capture(&s);
    let rock_ids = ids_ok(&mut gpu, "prism_material_rock_");
    let pebble_ids = ids_ok(&mut gpu, "prism_material_pebble_");
    fs.modify(
        "materials/common.wesl",
        "fn tint_boost() -> f32 { return 0.25; }\n",
    );
    gpu.update_until("the gate to accept common", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    let after = gpu.preview_capture(&s);
    let r = gate(&gpu).reports().last().unwrap().clone();
    println!(
        "hot_import: common.wesl → {} compositions, pipelines {:?}",
        r.compositions, r.pipelines
    );
    assert!(r.accepted);
    assert_ne!(
        before, after,
        "the material that imports common should change"
    );
    assert!(!r.pipelines.is_empty());
    assert!(
        r.pipelines
            .iter()
            .all(|l| l.starts_with("prism_material_rock_")),
        "only the dependents are recomposed: {:?}",
        r.pipelines
    );
    assert_eq!(ids_ok(&mut gpu, "prism_material_rock_"), rock_ids);
    assert_eq!(
        ids_ok(&mut gpu, "prism_material_pebble_"),
        pebble_ids,
        "the material that does not import it keeps the same ids, Ok"
    );
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// Parameters, textures, variants, inheritance (prism-sjr.5)
// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
struct RockEvents(Vec<AssetEvent<Rock>>);

fn collect_rock(mut ev: MessageReader<AssetEvent<Rock>>, mut out: ResMut<RockEvents>) {
    out.0.extend(ev.read().cloned());
}

fn rock_value(gpu: &GpuTestContext, h: &Handle<Rock>) -> Rock {
    gpu.world()
        .resource::<Assets<Rock>>()
        .get(h)
        .expect("rock")
        .clone()
}

#[test]
fn hot_param() {
    let Some((mut gpu, fs)) = hot("hot_param") else {
        return;
    };
    gpu.app().init_resource::<RockEvents>().add_systems(
        PostUpdate,
        collect_rock.after(bevy::asset::AssetEventSystems),
    );
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, before) = sphere(&mut gpu, &rock);
    let n = snap(&mut gpu).count("prism_material_rock_");
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("moss_amount: 0.6", "moss_amount: 0.1"),
    );
    gpu.update_until("the new moss_amount", 300, |w| {
        w.resource::<Assets<Rock>>().get(&rock).unwrap().moss_amount == 0.1
    });
    let after = gpu.preview_capture(&s);
    assert_ne!(before, after, "the new param should change the pixels");
    let m = snap(&mut gpu).count("prism_material_rock_");
    println!("hot_param: rock pipelines {n} → {m}");
    assert_eq!(m, n, "+0 pipelines");

    // `set` with the same value: nothing changes, no Modified.
    gpu.update_n(2);
    gpu.world_mut().resource_mut::<RockEvents>().0.clear();
    let entry = gpu
        .world()
        .resource::<prism_asset::SurfaceMaterialRegistry>()
        .by_id(rock.id().untyped())
        .unwrap()
        .clone();
    let changed = (entry.set)(
        gpu.world_mut(),
        rock.id().untyped(),
        "moss_amount",
        &prism_asset::MatValue::F32(0.1),
    )
    .unwrap();
    assert_eq!(changed, prism_asset::Changed::No);
    gpu.update_n(2);
    assert!(
        !gpu.world()
            .resource::<RockEvents>()
            .0
            .contains(&AssetEvent::Modified { id: rock.id() }),
        "set with the same value does not emit Modified"
    );
    gpu.preview_end(s);
}

fn rock_code(gpu: &GpuTestContext, moss: &str) -> Rock {
    Rock {
        tint: Srgba::new(0.62, 0.58, 0.52, 1.0).into(),
        moss_amount: 0.6,
        uv_scale: Vec2::new(3.0, 2.0),
        moss: Some(gpu.world().resource::<AssetServer>().load(moss.to_string())),
        triplanar: true,
        blend: prism_material::prelude::Blend::Opaque,
    }
}

fn wait_images(gpu: &mut GpuTestContext) {
    gpu.update_until("the images", 300, |w| {
        let s = w.resource::<AssetServer>();
        w.resource::<Assets<Rock>>().iter().all(|(_, r)| {
            r.moss
                .as_ref()
                .is_none_or(|h| s.is_loaded_with_dependencies(h.id()))
        })
    });
}

#[test]
fn hot_texture_path() {
    let Some((mut gpu, fs)) = hot("hot_texture_path") else {
        return;
    };
    let want_mat = rock_code(&gpu, "textures/moss_b.png");
    let want_h = gpu.world_mut().resource_mut::<Assets<Rock>>().add(want_mat);
    wait_images(&mut gpu);
    let (s, want) = sphere(&mut gpu, &want_h);
    gpu.preview_end(s);

    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, before) = sphere(&mut gpu, &rock);
    assert_ne!(
        before, want,
        "the two textures should produce different pixels"
    );
    let n = snap(&mut gpu).count("prism_material_rock_");
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("textures/moss.png", "textures/moss_b.png"),
    );
    gpu.update_until("the new texture", 300, |w| {
        let m = w.resource::<Assets<Rock>>().get(&rock).unwrap();
        let s = w.resource::<AssetServer>();
        m.moss
            .as_ref()
            .and_then(|h| s.get_path(h.id()))
            .is_some_and(|p| p.path().ends_with("moss_b.png"))
    });
    wait_images(&mut gpu);
    let after = gpu.preview_capture(&s);
    let d = prism_test::ImageDiff::compute(&after, &want);
    println!(
        "hot_texture_path: difference from the Rock built with moss_b.png: max {} (>2: {} px)",
        d.max, d.over_2
    );
    assert_eq!(
        after, want,
        "pixels = those of the material with the new texture"
    );
    assert_eq!(
        snap(&mut gpu).count("prism_material_rock_"),
        n,
        "+0 pipelines"
    );
    gpu.preview_end(s);
}

/// `hot_texture_content` (with the touch) and the controls (without): replaces the content of
/// `textures/moss.png` with that of `new` and returns `(before, after, expected)`.
fn texture_content(
    name: &str,
    touch: bool,
    new: &str,
) -> Option<(Rgba8Image, Rgba8Image, Rgba8Image)> {
    let (mut gpu, fs) = hot(name)?;
    gpu.world_mut()
        .resource_mut::<prism_asset::HotReloadSettings>()
        .touch_materials_on_image_change = touch;
    // The expected result: the same Rock with the new content through another path.
    let want_mat = rock_code(&gpu, new);
    let want_h = gpu.world_mut().resource_mut::<Assets<Rock>>().add(want_mat);
    wait_images(&mut gpu);
    let (s, want) = sphere(&mut gpu, &want_h);
    gpu.preview_end(s);

    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, before) = sphere(&mut gpu, &rock);
    let n = snap(&mut gpu).count("prism_material_rock_");
    let moss = rock_value(&gpu, &rock).moss.unwrap();
    let new_bytes = fs.dir().get_asset(std::path::Path::new(new));
    let new_bytes = new_bytes.unwrap().value().to_vec();
    fs.modify_bytes("textures/moss.png", new_bytes);
    gpu.update_until("the image's Modified", 300, |w| {
        w.resource::<ImageEvents>().0.contains(&moss.id())
    });
    let after = gpu.preview_capture(&s);
    assert_eq!(
        snap(&mut gpu).count("prism_material_rock_"),
        n,
        "+0 pipelines"
    );
    let stats = *gpu.world().resource::<prism_asset::HotReloadStats>();
    println!(
        "{name}: touch {touch}, materials touched {}",
        stats.touched_by_images
    );
    gpu.preview_end(s);
    Some((before, after, want))
}

/// The content changes **and so does the size** (16×16 → 32×32): the `GpuImage` gets a new
/// texture and the material's bind group would keep the old one (B10); the touch rebuilds the
/// bind group.
#[test]
fn hot_texture_content() {
    let Some((before, after, want)) =
        texture_content("hot_texture_content", true, "textures/moss_c.png")
    else {
        return;
    };
    assert_ne!(before, want);
    assert_eq!(
        after, want,
        "with the touch, the bind group uses the new image"
    );
}

/// B10 control: without the touch and with the size changing, the material keeps the old
/// texture.
#[test]
fn hot_texture_content_control() {
    let Some((before, after, want)) =
        texture_content("hot_texture_content_control", false, "textures/moss_c.png")
    else {
        return;
    };
    assert_ne!(before, want);
    println!(
        "hot_texture_content_control: after == old: {}, after == new: {}",
        after == before,
        after == want
    );
    assert_eq!(
        after, before,
        "without the touch the material should keep the old texture (B10)"
    );
}

/// B10 control with the **same** size (16×16 → 16×16): Bevy 0.20.1 reuses the texture
/// (`GpuImage::prepare_asset` does a `write_texture` into the previous one,
/// `bevy_render/texture/gpu_image.rs:70-101`) and the material shows the new content even without
/// the touch.
#[test]
fn hot_texture_content_same_size() {
    let Some((before, after, want)) = texture_content(
        "hot_texture_content_same_size",
        false,
        "textures/moss_b.png",
    ) else {
        return;
    };
    assert_ne!(before, want);
    assert_eq!(
        after, want,
        "same size: Bevy already updates the texture in place"
    );
}

#[test]
fn hot_variant() {
    let Some((mut gpu, fs)) = hot("hot_variant") else {
        return;
    };
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, on) = sphere(&mut gpu, &rock);
    let n0 = snap(&mut gpu).count("prism_material_rock_");
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("triplanar: true", "triplanar: false"),
    );
    gpu.update_until("the new variant", 300, |w| {
        !w.resource::<Assets<Rock>>().get(&rock).unwrap().triplanar
    });
    let off = gpu.preview_capture(&s);
    let n1 = snap(&mut gpu).count("prism_material_rock_");
    fs.modify("materials/rock.mat.ron", &src);
    gpu.update_until("the variant back", 300, |w| {
        w.resource::<Assets<Rock>>().get(&rock).unwrap().triplanar
    });
    let back = gpu.preview_capture(&s);
    let n2 = snap(&mut gpu).count("prism_material_rock_");
    println!("hot_variant: rock pipelines {n0} → {n1} (1st swap) → {n2} (back)");
    assert_ne!(on, off);
    assert_eq!(
        back, on,
        "going back to the old variant gives the same pixels"
    );
    assert_eq!(n1, 2 * n0, "1st swap: +N, one per material pass ({n0})");
    assert_eq!(n2, n1, "going back: +0 (cached pipeline)");
    let _ = ids_ok(&mut gpu, "prism_material_rock_");
    gpu.preview_end(s);
}

#[test]
fn hot_parent() {
    let Some((mut gpu, fs)) = hot("hot_parent") else {
        return;
    };
    let mossy = load::<Rock>(&mut gpu, "materials/rock_mossy.mat.ron");
    let (s, before) = sphere(&mut gpu, &mossy);
    let n = snap(&mut gpu).count("prism_material_rock_");
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("Srgba(0.62, 0.58, 0.52, 1.0)", "Srgba(0.2, 0.3, 0.9, 1.0)"),
    );
    let want: LinearRgba = Srgba::new(0.2, 0.3, 0.9, 1.0).into();
    gpu.update_until("the child to inherit the new color", 300, |w| {
        w.resource::<Assets<Rock>>().get(&mossy).unwrap().tint == want
    });
    let after = gpu.preview_capture(&s);
    assert_ne!(
        before, after,
        "editing the parent changes the child's pixels"
    );
    assert_eq!(
        rock_value(&gpu, &mossy).moss_amount,
        0.9,
        "the child's value is kept"
    );
    assert_eq!(
        snap(&mut gpu).count("prism_material_rock_"),
        n,
        "+0 pipelines"
    );
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// Layout: dynamic material and dynamic kernel
// ---------------------------------------------------------------------------

const GLOW_MAT: &str = "\
(
    shader: \"materials/glow.wesl\",
    params: ( tint: Rgba(0.8, 0.5, 0.2, 1.0) ),
)
";

const GLOW_WESL: &str = "\
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::glow;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = glow::params.tint.rgb;
    return s;
}
";

#[test]
fn hot_layout_dynamic() {
    use prism_asset::{DynamicMaterial3d, DynamicSurfaceMaterial};
    let Some((mut gpu, fs)) = hot_with("hot_layout_dynamic", |fs| {
        fs.write("materials/glow.mat.ron", GLOW_MAT);
        fs.write("materials/glow.wesl", GLOW_WESL);
    }) else {
        return;
    };
    let glow = load::<DynamicSurfaceMaterial>(&mut gpu, "materials/glow.mat.ron");
    let h = glow.clone();
    let s = gpu.preview_begin(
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
    let before = gpu.preview_capture(&s);
    let n0 = snap(&mut gpu).count("prism_material_glow_");

    // (1) The `.wesl` starts using `boost` before the `.mat.ron` declares it: the gate rejects
    // and keeps the source; the pixels do not change.
    let uses_boost = GLOW_WESL.replace(
        "glow::params.tint.rgb;",
        "glow::params.tint.rgb * glow::params.boost;",
    );
    fs.modify("materials/glow.wesl", &uses_boost);
    let frames = gpu.preview_capture_until(&s, 300, 4, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    assert!(frames.iter().all(|f| *f == before), "rejected: same pixels");

    // (2) The `.mat.ron` declares `boost`: new def (new layout), new generated module; the gate
    // accepts the module and retries the kept `.wesl`.
    fs.modify(
        "materials/glow.mat.ron",
        &GLOW_MAT.replace(
            "tint: Rgba(0.8, 0.5, 0.2, 1.0)",
            "tint: Rgba(0.8, 0.5, 0.2, 1.0), boost: 0.25",
        ),
    );
    gpu.update_until("the retried .wesl to be accepted", 600, |w| {
        let g = w.resource::<ShaderGate>();
        g.stats().retried >= 1
            && g.reports()
                .last()
                .is_some_and(|r| r.accepted && r.path == "materials/glow.wesl")
    });
    let after = gpu.preview_capture(&s);
    let def = gpu
        .world()
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .get(&glow)
        .unwrap()
        .def()
        .clone();
    let names: Vec<&str> = def.params.iter().map(|p| p.name.as_str()).collect();
    let n1 = snap(&mut gpu).count("prism_material_glow_");
    println!(
        "hot_layout_dynamic: params {names:?}; glow pipelines {n0} → {n1}; gate {:?}",
        gpu.world().resource::<ShaderGate>().stats()
    );
    assert_eq!(
        names,
        ["tint", "boost"],
        "the added param shows up in the schema"
    );
    assert_ne!(after, before, "and in the pixels");
    assert!(n1 > n0, "new layout: new pipelines");
    let _ = ids_ok(&mut gpu, "prism_material_glow_");
    assert_eq!(
        def.module, def.name,
        "changing the layout of the same file keeps the module (prism-sjr.22)"
    );
    gpu.preview_end(s);
}

/// Two live dynamic materials with the same name and different layouts in the same frame
/// (prism-sjr.22, prism-c9z.11): each draws from a module of its own. The first keeps
/// `prism_generated::glow`, the second gets `prism_generated::glow__<id>` and a copy of the user
/// module; the pixel comparison with the typed twins is `dynamic_modules.rs`.
#[test]
fn dynamic_same_name_both_draw() {
    use prism_asset::{DynamicDefs, DynamicMaterial3d, DynamicSurfaceMaterial};
    let Some((mut gpu, _fs)) = hot_with("dynamic_same_name_both_draw", |fs| {
        fs.write("materials/glow.mat.ron", GLOW_MAT);
        fs.write(
            "materials/glow_boost.mat.ron",
            &GLOW_MAT.replace(
                "tint: Rgba(0.8, 0.5, 0.2, 1.0)",
                "tint: Rgba(0.8, 0.5, 0.2, 1.0), boost: 0.25",
            ),
        );
        fs.write("materials/glow.wesl", GLOW_WESL);
    }) else {
        return;
    };
    let (a, b): (
        Handle<DynamicSurfaceMaterial>,
        Handle<DynamicSurfaceMaterial>,
    ) = {
        let server = gpu.world().resource::<AssetServer>();
        (
            server.load("materials/glow.mat.ron"),
            server.load("materials/glow_boost.mat.ron"),
        )
    };
    let (ha, hb) = (a.clone(), b.clone());
    let s = gpu.preview_begin(
        PreviewScene::Sphere,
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
                x.transforms[0].with_translation(x.transforms[0].translation + Vec3::X * 1.5),
            ));
        },
    );
    gpu.update_until("both dynamic materials", 600, |w| {
        let m = w.resource::<Assets<DynamicSurfaceMaterial>>();
        m.contains(&a) && m.contains(&b)
    });
    let _ = gpu.preview_capture(&s);
    let modules: Vec<String> = {
        let m = gpu.world().resource::<Assets<DynamicSurfaceMaterial>>();
        [&a, &b]
            .iter()
            .map(|h| m.get(*h).unwrap().def().module.clone())
            .collect()
    };
    println!("dynamic_same_name_both_draw: modules {modules:?}");
    assert_ne!(modules[0], modules[1], "one module per definition");
    let plain = modules.iter().filter(|m| *m == "glow").count();
    let renamed = modules.iter().filter(|m| m.starts_with("glow__")).count();
    assert_eq!((plain, renamed), (1, 1), "{modules:?}");
    // Both are registered, and stay so in the following frames.
    for m in &modules {
        assert!(
            gpu.world().resource::<DynamicDefs>().get(m).is_some(),
            "{m}"
        );
    }
    let registered: Vec<_> = modules
        .iter()
        .map(|m| gpu.world().resource::<DynamicDefs>().get(m))
        .collect();
    gpu.update_n(10);
    let again: Vec<_> = modules
        .iter()
        .map(|m| gpu.world().resource::<DynamicDefs>().get(m))
        .collect();
    assert_eq!(registered, again);
    gpu.preview_end(s);
}

const KERNEL_V1: &str = "\
@group(0) @binding(0) var<storage, read_write> out: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = 1u;
    }
}
";

const KERNEL_V2: &str = "\
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@group(0) @binding(1) var<storage, read_write> extra: array<u32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = 2u;
        extra[id.x] = 7u;
    }
}
";

#[test]
fn hot_layout_kernel() {
    use prism_compute::prelude::*;
    let Some((mut gpu, fs)) = hot_with("hot_layout_kernel", |fs| {
        fs.write("shaders/hot_k.wesl", KERNEL_V1);
    }) else {
        return;
    };
    let k = prism_compute::load_kernel_asset(gpu.world_mut(), "shaders/hot_k.wesl#main");
    let out = gpu.buffer(vec![0u32; 256]);
    let extra = gpu.buffer(vec![0u32; 256]);
    let job = gpu.spawn((
        ComputeJob::new(k.clone()).bind("out", &out),
        Dispatch::per_element(&out),
        RunEvery::Frame,
    ));
    gpu.update_n(5);
    assert_eq!(gpu.read(&out), vec![1u32; 256]);
    let n0 = snap(&mut gpu).count("prism_kernel_");

    // New shader with one more binding: the job re-resolves through the new reflection and
    // reports the missing name; binding `extra` by name fixes it.
    fs.modify("shaders/hot_k.wesl", KERNEL_V2);
    gpu.update_until("the job to report the new binding", 300, |w| {
        w.entity(job)
            .get::<JobStatus>()
            .is_some_and(|s| s.is_error())
    });
    let msg = format!("{:?}", gpu.world().entity(job).get::<JobStatus>());
    println!("hot_layout_kernel: {msg}");
    assert!(msg.contains("extra"), "{msg}");
    gpu.world_mut()
        .entity_mut(job)
        .insert(ComputeJob::new(k).bind("out", &out).bind("extra", &extra));
    gpu.update_until("the job to run with the new binding", 300, |w| {
        w.entity(job)
            .get::<JobStatus>()
            .is_some_and(|s| !s.is_error())
    });
    gpu.update_n(5);
    assert_eq!(gpu.read(&out), vec![2u32; 256]);
    assert_eq!(gpu.read(&extra), vec![7u32; 256]);
    let n1 = snap(&mut gpu).count("prism_kernel_");
    println!("hot_layout_kernel: kernel pipelines {n0} → {n1}");
    assert!(n1 > n0, "new layout: new pipeline");
}

/// Kernel for edit `i`: writes `i` to `out`; `extra` sits at binding `binding` (read only so that
/// the layout exists).
fn kernel_edit(i: u32, binding: u32) -> String {
    format!(
        "@group(0) @binding(0) var<storage, read_write> out: array<u32>;\n\
         @group(0) @binding({binding}) var<storage, read_write> extra: array<u32>;\n\n\
         @compute @workgroup_size(64)\n\
         fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
         \x20   if id.x < arrayLength(&out) {{\n\
         \x20       out[id.x] = {i}u + extra[id.x] * 0u;\n\
         \x20   }}\n\
         }}\n"
    )
}

/// 50 edits of a `ComputeJob` (prism-3xc.12): 25 body-only (same layout) and 25 that change the
/// layout (the binding of `extra` changes). Body: the pipeline is recompiled in place (`+0`).
/// Layout: each one creates a shader copy and a pipeline core; those unused for `keep_frames`
/// are released, and at the end 1 of each remains, with 1 `Ok` pipeline (the released ones go
/// back to Bevy's queue without a wgpu pipeline).
/// `(pipelines before, after the 25 body edits, at the end, Ok at the end, copies, cores)`.
type EditStats = (usize, usize, usize, usize, usize, usize);

fn kernel_edits(name: &str, keep: u64) -> Option<EditStats> {
    use prism_compute::prelude::*;
    use prism_compute::{ComputeJobCache, compute_job_pipeline_cores, compute_job_shader_copies};
    let (mut gpu, fs) = hot_with(name, |fs| {
        fs.write("shaders/hot_edits.wesl", &kernel_edit(0, 1));
    })?;
    gpu.world_mut()
        .insert_resource(ComputeJobCache { keep_frames: keep });
    let k = prism_compute::load_kernel_asset(gpu.world_mut(), "shaders/hot_edits.wesl#main");
    let out = gpu.buffer(vec![0u32; 256]);
    let extra = gpu.buffer(vec![0u32; 256]);
    gpu.spawn((
        ComputeJob::new(k).bind("out", &out).bind("extra", &extra),
        Dispatch::per_element(&out),
        RunEvery::Frame,
    ));
    gpu.update_n(5);
    assert_eq!(gpu.read(&out), vec![0u32; 256]);
    let n0 = snap(&mut gpu).count("prism_kernel_");
    let mut after_body = 0;
    for i in 1..=50u32 {
        let binding = if i <= 25 { 1 } else { i - 24 };
        fs.modify("shaders/hot_edits.wesl", &kernel_edit(i, binding));
        let mut ok = false;
        for _ in 0..60 {
            gpu.update();
            if gpu.read(&out)[0] == i {
                ok = true;
                break;
            }
        }
        assert!(ok, "{name}: edit {i}: the job did not start writing {i}");
        if i == 25 {
            after_body = snap(&mut gpu).count("prism_kernel_");
        }
    }
    gpu.update_n(10);
    let s = snap(&mut gpu);
    let total = s.count("prism_kernel_");
    let ok_now = s
        .with_prefix("prism_kernel_")
        .filter(|p| p.state == PipelineState::Ok)
        .count();
    let copies = compute_job_shader_copies(gpu.world());
    let cores = compute_job_pipeline_cores(gpu.app().get_sub_app(RenderApp).unwrap().world());
    println!(
        "{name}: pipelines {n0} → {after_body} (25 body edits) → {total} (25 layout edits), \
         {ok_now} Ok; copies {copies}; cores {cores}"
    );
    assert_eq!(gpu.read(&out), vec![50u32; 256]);
    assert!(gpu.world().resource::<Errors>().0.is_empty());
    Some((n0, after_body, total, ok_now, copies, cores))
}

/// 50 edits of a `ComputeJob` (prism-3xc.12): 25 body-only (same layout) and 25 that change the
/// layout (the binding of `extra` changes). Body: the pipeline is recompiled in place (`+0`).
/// Layout: each one creates a shader copy and a pipeline core; those unused for `keep_frames`
/// are released, and at the end 1 of each remains, with 1 `Ok` pipeline (the released ones go
/// back to Bevy's queue without a wgpu pipeline). Control with infinite `keep_frames`: 26 of
/// each.
#[test]
fn hot_kernel_edits_free_copies() {
    let Some((n0, body, _, ok, copies, cores)) = kernel_edits("hot_kernel_edits_free_copies", 4)
    else {
        return;
    };
    assert_eq!(body, n0, "body edits: +0 pipelines");
    assert_eq!(copies, 1, "only the copy of the layout in use remains");
    assert_eq!(cores, 1, "only the core of the layout in use remains");
    assert_eq!(
        ok, 1,
        "the pipelines of the released copies went back to the queue (no wgpu)"
    );
    let Some((_, _, _, ok, copies, cores)) = kernel_edits("control (no release)", u64::MAX) else {
        return;
    };
    assert_eq!(
        (copies, cores, ok),
        (26, 26, 26),
        "control: everything remains"
    );
}

// ---------------------------------------------------------------------------
// The save itself (§2.5, R9)
// ---------------------------------------------------------------------------

struct MemStore(HotAssets);

impl prism_asset::MatStore for MemStore {
    fn read(&self, path: &bevy::asset::AssetPath<'_>) -> Result<String, String> {
        self.0
            .read(&path.path().to_string_lossy())
            .ok_or_else(|| format!("{path}: does not exist"))
    }
    fn write(&self, path: &bevy::asset::AssetPath<'_>, text: &str) -> Result<(), String> {
        self.0.write(&path.path().to_string_lossy(), text);
        Ok(())
    }
}

#[test]
fn hot_save_ignored() {
    use prism_asset::{HotReloadStats, MatSaveStore, MatValue, save_material};
    let Some((mut gpu, fs)) = hot("hot_save_ignored") else {
        return;
    };
    gpu.world_mut()
        .insert_resource(MatSaveStore(std::sync::Arc::new(MemStore(fs.clone()))));
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let id = rock.id().untyped();
    let set = |gpu: &mut GpuTestContext, v: f32| {
        let entry = gpu
            .world()
            .resource::<prism_asset::SurfaceMaterialRegistry>()
            .by_id(id)
            .unwrap()
            .clone();
        (entry.set)(gpu.world_mut(), id, "moss_amount", &MatValue::F32(v)).unwrap();
    };
    let stats = |gpu: &GpuTestContext| *gpu.world().resource::<HotReloadStats>();

    // (1) Save 0.3, edit to 0.7 before the reload: the reload of our own save is ignored.
    set(&mut gpu, 0.3);
    save_material(gpu.world_mut(), id).unwrap();
    assert!(
        fs.read("materials/rock.mat.ron")
            .unwrap()
            .contains("moss_amount: 0.3")
    );
    set(&mut gpu, 0.7);
    gpu.update();
    fs.notify("materials/rock.mat.ron");
    gpu.update_until("the reload of our own save", 300, |w| {
        w.resource::<HotReloadStats>().own_saves_ignored >= 1
    });
    gpu.update_n(3);
    assert_eq!(
        rock_value(&gpu, &rock).moss_amount,
        0.7,
        "the edit after the save is kept"
    );

    // (2) Control: save and, before the reload, another editor writes other text: normal reload.
    save_material(gpu.world_mut(), id).unwrap();
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("moss_amount: 0.7", "moss_amount: 0.1"),
    );
    gpu.update_until("the external reload", 300, |w| {
        w.resource::<Assets<Rock>>().get(&rock).unwrap().moss_amount == 0.1
    });
    let st = stats(&gpu);
    println!("hot_save_ignored: {st:?}");
    assert_eq!(st.own_saves_ignored, 1);
    assert_eq!(st.external_after_save, 1);
}

// ---------------------------------------------------------------------------
// `vertex()`/`Varyings` hook removed during hot reload (prism-sjr.23)
// ---------------------------------------------------------------------------

/// `rock.wesl` with `vertex()` (sphere 15% larger) and `Varyings` (a factor on the color).
const ROCK_WITH_VERTEX: &str = r#"// rock.wesl with a vertex() hook and Varyings (tests/hot_reload.rs, hot_vertex_hook_removed).
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, local_to_world};
import prism_generated::rock;

struct Varyings {
    lift: f32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var out = default_vertex(in);
    out.world_position = local_to_world(in, in.local_position * 1.15);
    (*v).lift = 0.5;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    s.base_color = rock::params.tint.rgb * v.lift;
    s.roughness = 0.6;
    return s;
}
"#;

/// Removing `vertex()` and `Varyings` is validated against the regenerated templates (not
/// against the old ones, which call `user::vertex`): the gate accepts, with no `ShaderError`, and
/// the pixels match those of `rock.wesl` without the hook; putting the hook back gives the
/// original pixels.
#[test]
fn hot_vertex_hook_removed() {
    // Reference: the crate's `rock.wesl` (no hook).
    let Some((mut gpu, fs)) = hot("hot_vertex_hook_removed") else {
        return;
    };
    let plain_src = fs.read("materials/rock.wesl").unwrap();
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, plain) = sphere(&mut gpu, &rock);
    gpu.preview_end(s);
    drop(gpu);

    let Some((mut gpu, fs)) = hot_with("hot_vertex_hook_removed", |fs| {
        fs.write("materials/rock.wesl", ROCK_WITH_VERTEX);
    }) else {
        return;
    };
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let (s, hooked) = sphere(&mut gpu, &rock);
    assert_ne!(hooked, plain, "the hook changes the pixels");

    // Remove `vertex()` and `Varyings`.
    fs.modify("materials/rock.wesl", &plain_src);
    gpu.update_until("the gate to decide", 300, |w| {
        let st = w.resource::<ShaderGate>().stats();
        st.accepted + st.rejected >= 1
    });
    let st = gate(&gpu).stats();
    let r = gate(&gpu).reports().first().unwrap().clone();
    println!(
        "hot_vertex_hook_removed: removal {} ({} compositions, pipelines {:?}); {:?}",
        if r.accepted { "accepted" } else { "rejected" },
        r.compositions,
        r.pipelines,
        r.diagnostics.first().map(|d| d.to_string())
    );
    assert!(
        r.accepted,
        "removing vertex() was rejected: {:?}",
        r.diagnostics
    );
    assert_eq!(st.rejected, 0);
    // The new templates go in on the frame of acceptance (sync_vertex_hooks); a few frames for
    // Bevy to recompile.
    gpu.update_n(5);
    let removed = gpu.preview_capture(&s);
    assert_eq!(
        removed, plain,
        "without the hook = rock.wesl without a hook (Exact)"
    );
    assert!(ids_ok(&mut gpu, "prism_material_rock_").len() >= 3);

    // Put the hook back.
    fs.modify("materials/rock.wesl", ROCK_WITH_VERTEX);
    gpu.update_until("the gate to accept the hook back", 300, |w| {
        w.resource::<ShaderGate>()
            .reports()
            .iter()
            .filter(|r| r.path == "materials/rock.wesl" && r.accepted)
            .count()
            >= 2
    });
    gpu.update_n(5);
    let again = gpu.preview_capture(&s);
    assert_eq!(again, hooked, "hook back = the start (Exact)");
    assert_eq!(gate(&gpu).stats().rejected, 0);
    assert!(
        gpu.world().resource::<Errors>().0.is_empty(),
        "{:?}",
        gpu.world().resource::<Errors>().0
    );
    gpu.preview_end(s);
}
