//! `inspector_core_*` (prism-sjr.13, `docs/phase-4-design.md` §5.1): the inspector model without UI
//! and without a window, in a "reduced grass" scenario (a file material with inheritance, one
//! from code, and two kernels sharing a blade buffer).
//!
//!   cargo test -p prism_inspector_core --test inspector_core

use std::sync::Arc;

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use prism_asset::prelude::*;
use prism_asset::{MatSaveStore, MatStore};
use prism_compute::prelude::*;
use prism_gpu::{GpuBuffer, gpu_type};
use prism_inspector_core::*;
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSettings};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/rock.wesl")]
struct Rock {
    /// How much moss grows on the upward faces.
    #[param(range = 0.0..=1.0, ui = "slider", group = "Moss")]
    moss_amount: f32,
    #[param]
    tint: LinearRgba,
    #[param]
    uv_scale: Vec2,
    #[texture]
    moss: Option<Handle<Image>>,
    #[variant]
    triplanar: bool,
    #[blend]
    blend: Blend,
}

impl Default for Rock {
    fn default() -> Self {
        Self {
            moss_amount: 0.0,
            tint: LinearRgba::new(0.5, 0.5, 0.5, 1.0),
            uv_scale: Vec2::ONE,
            moss: None,
            triplanar: false,
            blend: Blend::Opaque,
        }
    }
}

#[gpu_type(module = "inspector_test::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Blade {
    position: Vec3,
    height: f32,
    facing: f32,
    lean: f32,
    width: f32,
    sway: f32,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/blades.wesl")]
struct SwayBlades {
    #[storage(read_write)]
    blades: GpuBuffer<Blade>,
}

#[derive(Kernel, Clone)]
#[kernel(shader = "shaders/count.wesl")]
struct CountBlades {
    #[storage(read)]
    blades: GpuBuffer<Blade>,
    #[storage(read_write, atomic)]
    total: GpuBuffer<u32>,
}

const N: u32 = 4096;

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

fn setup(name: &str) -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    let fs = gpu.hot_assets().expect("hot_reload").clone();
    gpu.app()
        .add_surface_material_asset::<Rock>()
        .add_plugins(InspectorCorePlugin);
    gpu.add_kernel::<SwayBlades>().add_kernel::<CountBlades>();
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    Some((gpu, fs))
}

fn load<A: Asset>(gpu: &mut GpuTestContext, path: &str) -> Handle<A> {
    let h: Handle<A> = gpu.world().resource::<AssetServer>().load(path.to_string());
    let id = h.id().untyped();
    gpu.update_until(&format!("load {path}"), 600, |w| {
        let s = w.resource::<AssetServer>();
        if let LoadState::Failed(e) = s.load_state(id) {
            panic!("{path}: {e}");
        }
        s.is_loaded_with_dependencies(id)
    });
    h
}

fn blades() -> Vec<Blade> {
    (0..N)
        .map(|i| Blade {
            position: Vec3::new(i as f32, 0.0, -(i as f32)),
            height: 1.0 + i as f32 * 0.001,
            ..default()
        })
        .collect()
}

/// Spawns the two kernels over the same buffer; returns the buffer.
fn spawn_jobs(gpu: &mut GpuTestContext) -> GpuBuffer<Blade> {
    let b = gpu.buffer(blades());
    let total = gpu.buffer(vec![0u32]);
    gpu.spawn((SwayBlades { blades: b.clone() }, Dispatch::per_element(&b)));
    gpu.spawn((
        CountBlades {
            blades: b.clone(),
            total,
        },
        Dispatch::per_element(&b),
    ));
    b
}

fn model(gpu: &mut GpuTestContext) -> InspectorModel {
    refresh_now(gpu.world_mut());
    gpu.world().resource::<InspectorModel>().clone()
}

fn send(gpu: &mut GpuTestContext, c: InspectorCommand) {
    gpu.world_mut().write_message(c);
    gpu.update();
}

#[test]
fn inspector_core_model() {
    let Some((mut gpu, _fs)) = setup("inspector_core_model") else {
        return;
    };
    gpu.world_mut().insert_resource(InspectorEnabled(true));
    let rock = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let mossy = load::<Rock>(&mut gpu, "materials/rock_mossy.mat.ron");
    let code = gpu
        .world_mut()
        .resource_mut::<Assets<Rock>>()
        .add(Rock::default());
    let buf = spawn_jobs(&mut gpu);
    // A camera (the preview) so the material pipelines exist.
    let hs = [rock.clone(), mossy.clone(), code.clone()];
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, an| {
            for h in hs {
                w.spawn((
                    Mesh3d(an.sphere.clone()),
                    MeshMaterial3d(h),
                    an.transforms[0],
                ));
            }
        },
    );
    gpu.preview_capture(&session);
    gpu.update_until("jobs ready and with timings", 300, |w| {
        let m = w.resource::<InspectorModel>();
        m.jobs.len() == 2
            && m.jobs.iter().all(|j| j.status.is_ready())
            && (m.jobs.iter().all(|j| j.gpu_ms.is_some())
                || w.get_resource::<PrismTimings>()
                    .is_some_and(|t| t.supported == Some(false)))
    });
    let m = model(&mut gpu);

    // Prism materials: the file one, the child (inheritance) and the code one (the preview
    // scene's `StandardMaterial`s also show up, as Bevy materials).
    let prism = m
        .materials
        .iter()
        .filter(|e| e.type_name != "StandardMaterial")
        .count();
    assert_eq!(prism, 3, "{:#?}", m.materials);
    assert!(
        m.materials
            .iter()
            .any(|e| e.type_name == "StandardMaterial")
    );
    let by = |id: AssetId<Rock>| {
        m.materials
            .iter()
            .find(|e| e.id == id.untyped())
            .expect("material in the model")
    };
    let r = by(rock.id());
    assert_eq!(r.name, "rock");
    assert_eq!(
        r.path.as_ref().map(ToString::to_string).as_deref(),
        Some("materials/rock.mat.ron")
    );
    assert_eq!(r.field("tint").unwrap().source, ValueSource::File);
    assert_eq!(r.field("blend").unwrap().source, ValueSource::Default);
    let moss = r.field("moss_amount").unwrap();
    assert_eq!(moss.range, Some((0.0, 1.0)));
    assert_eq!(moss.ui, UiHint::Slider);
    assert_eq!(r.textures.len(), 1);
    assert!(r.variants.iter().any(|v| v.name == "triplanar"));
    let mo = by(mossy.id());
    assert_eq!(mo.field("moss_amount").unwrap().source, ValueSource::File);
    assert_eq!(
        mo.field("tint").unwrap().source,
        ValueSource::Inherited("materials/rock.mat.ron".into())
    );
    let c = by(code.id());
    assert!(c.path.is_none());
    assert_eq!(c.field("tint").unwrap().source, ValueSource::Code);
    assert!(
        r.pipelines
            .iter()
            .any(|p| p.label == "prism_material_rock_main" && p.state == PipelineStatus::Ok),
        "{:?}",
        r.pipelines
    );

    // Jobs.
    let names: Vec<&str> = m.jobs.iter().map(|j| j.name.as_str()).collect();
    assert!(
        names.iter().any(|n| n.starts_with("sway_blades")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|n| n.starts_with("count_blades")),
        "{names:?}"
    );
    for j in &m.jobs {
        assert!(j.stage.is_some() && !j.paused && !j.quarantined, "{j:?}");
    }
    if m.jobs.iter().all(|j| j.gpu_ms.is_some()) {
        println!(
            "timings: {:?}",
            m.jobs
                .iter()
                .map(|j| (&j.name, j.gpu_ms))
                .collect::<Vec<_>>()
        );
    } else {
        println!("no timestamp queries: timings not checked");
    }

    // Buffers: the blade buffer, per field.
    let b = m
        .buffers
        .iter()
        .find(|b| b.id == buf.id())
        .expect("blade buffer");
    assert_eq!(b.len, u64::from(N));
    let fields: Vec<&str> = b.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        fields,
        ["position", "height", "facing", "lean", "width", "sway"]
    );
    assert_eq!(b.consumers.len(), 2, "{:?}", b.consumers);

    // Reading a range (the visible rows of the table).
    send(
        &mut gpu,
        InspectorCommand::ReadBuffer {
            buffer: buf.id(),
            rows: 10..20,
        },
    );
    gpu.update_until("range read", 60, |w| {
        refresh_now(w);
        w.resource::<InspectorModel>()
            .buffers
            .iter()
            .any(|b| b.id == buf.id() && b.view.as_ref().is_some_and(|v| v.bytes.is_some()))
    });
    let m = model(&mut gpu);
    let b = m.buffers.iter().find(|b| b.id == buf.id()).unwrap();
    let v = b.view.as_ref().unwrap();
    let bytes = v.bytes.as_ref().unwrap();
    let stride = b.element.as_ref().unwrap().size as usize;
    assert!(bytes.len() >= 10 * stride, "{} bytes", bytes.len());
    let row = |i: usize, f: &str| {
        let f = b.fields.iter().find(|x| x.name == f).unwrap();
        prism_inspector_core::layout::format_field(bytes, i * stride, f)
    };
    // Row 0 of the range = blade 10.
    assert_eq!(row(0, "position"), "10, 0, -10");
    assert_eq!(row(0, "sway"), "5");
    assert_eq!(row(9, "sway"), "9.5");
    assert_eq!(v.nan_count, 0);

    // Graph: the two nodes and the RAW edge through the buffer.
    let g = &m.graph;
    let sway = g
        .nodes
        .iter()
        .position(|n| n.name.starts_with("sway_blades"))
        .unwrap();
    let count = g
        .nodes
        .iter()
        .position(|n| n.name.starts_with("count_blades"))
        .unwrap();
    assert!(
        g.edges
            .iter()
            .any(|(a, b, why)| *a == sway && *b == count && why.starts_with("RAW")),
        "{:?}",
        g.edges
    );
    assert!(m.errors.is_empty(), "{:#?}", m.errors);
    gpu.preview_end(session);
}

#[test]
fn inspector_core_set_param_changes_pixels() {
    let Some((mut gpu, _fs)) = setup("inspector_core_set_param_changes_pixels") else {
        return;
    };
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Rock>>()
        .add(Rock::default());
    let s = PreviewSettings::default();
    let h2 = h.clone();
    let session = gpu.preview_begin(PreviewScene::Sphere, &s, move |w, an| {
        w.spawn((
            Mesh3d(an.sphere.clone()),
            MeshMaterial3d(h2.clone()),
            an.transforms[0],
        ));
    });
    let before = gpu.preview_capture(&session);
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: h.id().untyped(),
            name: "tint".into(),
            value: LinearRgba::new(0.9, 0.1, 0.1, 1.0).into(),
        },
    );
    let after = gpu.preview_capture(&session);
    gpu.preview_end(session);
    gpu.assert_images_differ("set_param", &before, &after);
    let m = model(&mut gpu);
    let e = m
        .materials
        .iter()
        .find(|e| e.id == h.id().untyped())
        .unwrap();
    assert!(e.unsaved);
    assert_eq!(
        e.field("tint").unwrap().value,
        LinearRgba::new(0.9, 0.1, 0.1, 1.0).into()
    );
    // Nonexistent field: error with "did you mean", no panic.
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: h.id().untyped(),
            name: "tnt".into(),
            value: 1.0f32.into(),
        },
    );
    let out = gpu
        .world()
        .resource::<InspectorState>()
        .last_outcome()
        .cloned();
    let out = out.expect("outcome");
    assert!(!out.ok && out.message.contains("tint"), "{out:?}");
}

/// The model carries what the Details panel needs (prism-az1.6): the field's doc comment and
/// group from the derive, and the value a reset goes back to, so "modified" is a comparison.
#[test]
fn inspector_core_default_doc_and_group() {
    let Some((mut gpu, _fs)) = setup("inspector_core_default_doc_and_group") else {
        return;
    };
    let h = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    let id = h.id().untyped();
    let field = |gpu: &mut GpuTestContext, name: &str| {
        model(gpu)
            .materials
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.field(name).cloned())
            .unwrap()
    };
    let moss = field(&mut gpu, "moss_amount");
    assert_eq!(moss.doc, "How much moss grows on the upward faces.");
    assert_eq!(moss.group, Some("Moss"));
    assert_eq!(moss.default, Some(0.0f32.into()));
    assert_eq!(moss.is_modified(), moss.value != 0.0f32.into());
    let tint = field(&mut gpu, "tint");
    assert_eq!((tint.doc, tint.group), ("", None));

    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: id,
            name: "moss_amount".into(),
            value: 0.7f32.into(),
        },
    );
    let moss = field(&mut gpu, "moss_amount");
    assert!(moss.is_modified(), "{moss:?}");
    assert_eq!(moss.default, Some(0.0f32.into()));
    send(
        &mut gpu,
        InspectorCommand::ResetParam {
            material: id,
            name: "moss_amount".into(),
        },
    );
    assert!(!field(&mut gpu, "moss_amount").is_modified());
}

#[test]
fn inspector_core_save() {
    let Some((mut gpu, fs)) = setup("inspector_core_save") else {
        return;
    };
    let path = "materials/rock.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<Rock>(&mut gpu, path);
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: h.id().untyped(),
            name: "moss_amount".into(),
            value: 0.85f32.into(),
        },
    );
    assert!(
        model(&mut gpu)
            .materials
            .iter()
            .any(|e| e.id == h.id().untyped() && e.unsaved)
    );
    send(
        &mut gpu,
        InspectorCommand::Save {
            material: h.id().untyped(),
        },
    );
    let saved = fs.read(path).unwrap();
    let changed = original
        .lines()
        .zip(saved.lines())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 1, "{saved}");
    assert!(saved.contains("moss_amount: 0.85,"), "{saved}");
    assert!(saved.contains("// stone color"), "{saved}");
    let out = gpu
        .world()
        .resource::<InspectorState>()
        .last_outcome()
        .cloned()
        .unwrap();
    assert!(out.ok, "{out:?}");
    assert!(
        !model(&mut gpu)
            .materials
            .iter()
            .any(|e| e.id == h.id().untyped() && e.unsaved)
    );

    // Back to inherited/default (the file has no parent: the type's `Default`).
    send(
        &mut gpu,
        InspectorCommand::ResetParam {
            material: h.id().untyped(),
            name: "moss_amount".into(),
        },
    );
    let m = model(&mut gpu);
    let e = m
        .materials
        .iter()
        .find(|e| e.id == h.id().untyped())
        .unwrap();
    assert_eq!(e.field("moss_amount").unwrap().value, 0.0f32.into());

    // Material from code: "Save as" (decision P2).
    let code = gpu.world_mut().resource_mut::<Assets<Rock>>().add(Rock {
        moss_amount: 0.25,
        ..default()
    });
    send(
        &mut gpu,
        InspectorCommand::SaveAs {
            material: code.id().untyped(),
            path: "materials/new.mat.ron".into(),
        },
    );
    let new_file = fs.read("materials/new.mat.ron").expect("new file");
    assert!(new_file.contains("moss_amount: 0.25"), "{new_file}");
    assert!(new_file.contains("type:"), "{new_file}");
}

#[test]
fn inspector_core_shader_error() {
    let Some((mut gpu, fs)) = setup("inspector_core_shader_error") else {
        return;
    };
    let h = load::<Rock>(&mut gpu, "materials/rock.mat.ron");
    // With a camera: the gate only knows the variants that reached the `PipelineCache`.
    let session = gpu.preview_begin(
        PreviewScene::Sphere,
        &PreviewSettings::default(),
        move |w, an| {
            w.spawn((
                Mesh3d(an.sphere.clone()),
                MeshMaterial3d(h.clone()),
                an.transforms[0],
            ));
        },
    );
    let before = gpu.preview_capture(&session);
    assert!(model(&mut gpu).errors.is_empty());
    let good = fs.read("materials/rock.wesl").unwrap();
    let bad = good.replace("s.roughness = 0.6;", "s.roughness = unknown_roughness;");
    assert_ne!(good, bad);
    fs.modify("materials/rock.wesl", &bad);
    gpu.update_until("shader error in the model", 300, |w| {
        refresh_now(w);
        !w.resource::<InspectorModel>().errors.is_empty()
    });
    // The gate keeps the good source: the rock stays the same.
    let after = gpu.preview_capture(&session);
    gpu.preview_end(session);
    gpu.assert_images_match(
        "shader_error_rollback",
        &before,
        &after,
        prism_test::Tolerance::Exact,
    );
    let m = model(&mut gpu);
    let e = &m.errors[0];
    println!("{}", e.detail);
    assert_eq!(e.source, ErrorSource::Shader);
    assert_eq!(e.owner, "material rock");
    assert_eq!(e.file.as_deref(), Some("materials/rock.wesl"));
    let line = good
        .lines()
        .position(|l| l.contains("s.roughness = 0.6;"))
        .unwrap() as u32
        + 1;
    assert_eq!(e.line, Some(line), "{}", e.detail);
    assert!(e.location().unwrap().starts_with("materials/rock.wesl:"));
}

/// Textures: a font atlas page is flagged (`font_atlas`); a render target does not claim a
/// CPU copy (it is only the initial fill) and its `ReadTexel` is "GPU only"; a plain image
/// reads the texel from the CPU.
#[test]
fn inspector_core_textures_atlas_and_render_target() {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP inspector_core_textures_atlas_and_render_target: no GPU adapter");
        return;
    };
    gpu.app().add_plugins(InspectorCorePlugin);
    let w = gpu.world_mut();
    let mut images = w.resource_mut::<Assets<Image>>();
    let atlas = bevy::text::FontAtlas::new(
        &mut images,
        UVec2::splat(64),
        bevy::text::FontSmoothing::AntiAliased,
    );
    let atlas_id = atlas.texture.id();
    let target = images.add(Image::new_target_texture(
        8,
        8,
        prism_gpu::TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    let plain = images.add(Image::new_fill(
        bevy::render::render_resource::Extent3d {
            width: 2,
            height: 2,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        &[255, 0, 0, 255],
        prism_gpu::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    ));
    // The `Handle`s stay alive until the end (without them the asset leaves `Assets<Image>`).
    let (target_h, plain_h) = (target, plain);
    let (target, plain) = (target_h.id(), plain_h.id());
    let key = bevy::text::FontAtlasKey {
        id: 0,
        index: 0,
        font_size_bits: 12f32.to_bits(),
        variations_hash: 0,
        hinting: bevy::text::FontHinting::Disabled,
        font_smoothing: bevy::text::FontSmoothing::AntiAliased,
    };
    w.get_resource_or_init::<bevy::text::FontAtlasSet>()
        .insert(key, vec![atlas]);
    let m = model(&mut gpu);
    let by = |id| m.textures.iter().find(|t| t.id == id).expect("texture");
    let (a, t, p) = (by(atlas_id), by(target), by(plain));
    assert!(a.font_atlas && a.cpu_data && !a.gpu_written, "{a:?}");
    assert!(!t.font_atlas && !t.cpu_data && t.gpu_written, "{t:?}");
    assert!(!p.font_atlas && p.cpu_data && !p.gpu_written, "{p:?}");

    let texel = |gpu: &mut GpuTestContext, image| {
        send(
            gpu,
            InspectorCommand::ReadTexel {
                image,
                pos: UVec2::new(1, 1),
                mip: 0,
                layer: 0,
            },
        );
        gpu.world()
            .resource::<InspectorState>()
            .texel()
            .cloned()
            .expect("texel")
    };
    // A render target has no valid CPU copy: the texel comes from a GPU readback (prism-0cz.24),
    // pending for a few frames, then a value (the target was never drawn: zeros).
    let t = texel(&mut gpu, target);
    assert_eq!(t.source, TexelSource::Pending, "{t:?}");
    gpu.update_until("the GPU texel", 240, |w| {
        w.resource::<InspectorState>()
            .texel()
            .is_some_and(|t| t.source == TexelSource::Gpu)
    });
    let t = gpu
        .world()
        .resource::<InspectorState>()
        .texel()
        .cloned()
        .unwrap();
    assert!(
        t.value.is_some_and(|c| c.red == 0.0 && c.alpha == 0.0),
        "{t:?}"
    );
    let v = texel(&mut gpu, plain).value.expect("CPU copy");
    assert!((v.red - 1.0).abs() < 1e-3 && v.green.abs() < 1e-3, "{v:?}");
}

/// prism-0cz.28 (`docs/phase-5-design.md` §5.5): reloading the `.mat.ron` of an edited, unsaved
/// material clears the `*` (the in-memory value matches the file again); reloading **another**
/// file does not.
#[test]
fn inspector_core_unsaved_cleared_on_reload() {
    let Some((mut gpu, fs)) = setup("inspector_core_unsaved_cleared_on_reload") else {
        return;
    };
    let path = "materials/rock.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<Rock>(&mut gpu, path);
    let other = load::<Rock>(&mut gpu, "materials/rock_mossy.mat.ron");
    let id = h.id().untyped();
    let unsaved = |gpu: &mut GpuTestContext| {
        model(gpu)
            .materials
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.unsaved)
    };
    let moss = |gpu: &mut GpuTestContext| {
        gpu.world()
            .resource::<Assets<Rock>>()
            .get(&h)
            .unwrap()
            .moss_amount
    };
    let file_moss = moss(&mut gpu);
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: id,
            name: "moss_amount".into(),
            value: 0.85f32.into(),
        },
    );
    assert_eq!(unsaved(&mut gpu), Some(true));
    // Control: reloading another file does not touch this one's `*`.
    let mossy = fs.read("materials/rock_mossy.mat.ron").unwrap();
    fs.modify("materials/rock_mossy.mat.ron", &mossy);
    gpu.update_n(30);
    assert!(gpu.world().resource::<Assets<Rock>>().get(&other).is_some());
    assert_eq!(unsaved(&mut gpu), Some(true));
    assert_eq!(moss(&mut gpu), 0.85);
    // Reloading the file (same text) restores the value from disk and clears the `*`.
    fs.modify(path, &original);
    gpu.update_until("the rock.mat.ron reload", 600, |w| {
        w.resource::<Assets<Rock>>().get(&h).unwrap().moss_amount == file_moss
    });
    gpu.update_n(2);
    assert_eq!(unsaved(&mut gpu), Some(false));
}

/// prism-0cz.22: `PreviewMaterial` draws the material on a sphere on its own render layer, with a
/// camera that is inactive until requested; `SetParam` changes the preview's pixels. The pixels
/// are read from the preview image with the GPU texel readout (prism-0cz.24).
#[test]
fn inspector_core_preview_follows_set_param() {
    let Some((mut gpu, _fs)) = setup("inspector_core_preview_follows_set_param") else {
        return;
    };
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Rock>>()
        .add(Rock::default());
    let id = h.id().untyped();
    gpu.update_n(2);

    // Nothing is built or drawn until the first request.
    assert!(gpu.world().resource::<MaterialPreview>().camera().is_none());
    send(&mut gpu, InspectorCommand::PreviewMaterial(Some(id)));
    let (camera, mesh, target) = {
        let p = gpu.world().resource::<MaterialPreview>();
        assert_eq!(p.status, PreviewStatus::Showing, "{:?}", p.status);
        (
            p.camera().expect("camera"),
            p.mesh().expect("mesh"),
            p.target().expect("target").id(),
        )
    };
    // The scene is on its own layer, the mesh holds the SAME asset, the camera is active.
    let layer = bevy::camera::visibility::RenderLayers::layer(PREVIEW_LAYER);
    assert_eq!(
        gpu.world()
            .get::<bevy::camera::visibility::RenderLayers>(camera),
        Some(&layer)
    );
    assert_eq!(
        gpu.world()
            .get::<bevy::camera::visibility::RenderLayers>(mesh),
        Some(&layer)
    );
    assert_eq!(
        gpu.world()
            .get::<MeshMaterial3d<Rock>>(mesh)
            .map(|m| m.0.id()),
        Some(h.id())
    );
    assert!(gpu.world().get::<Camera>(camera).unwrap().is_active);

    // The center pixel (sphere) and a corner (background), from the GPU.
    let px = |gpu: &mut GpuTestContext, pos: UVec2| -> LinearRgba {
        gpu.world_mut().write_message(InspectorCommand::ReadTexel {
            image: target,
            pos,
            mip: 0,
            layer: 0,
        });
        gpu.update();
        gpu.update_until("the preview texel", 240, |w| {
            w.resource::<InspectorState>()
                .texel()
                .is_some_and(|t| t.source != TexelSource::Pending)
        });
        gpu.world()
            .resource::<InspectorState>()
            .texel()
            .and_then(|t| t.value)
            .expect("texel value")
    };
    let center = UVec2::splat(preview::PREVIEW_SIZE / 2);
    let corner = UVec2::new(2, 2);
    // Pipelines compile over the first frames: wait until the sphere shows (differs from the
    // background).
    let mut drawn = None;
    for _ in 0..120 {
        gpu.update_n(2);
        let (c, bg) = (px(&mut gpu, center), px(&mut gpu, corner));
        if (c.red - bg.red).abs() + (c.green - bg.green).abs() + (c.blue - bg.blue).abs() > 0.05 {
            drawn = Some((c, bg));
            break;
        }
    }
    let (before, bg) = drawn.expect("the sphere never showed in the preview");
    assert!(before.red + before.green + before.blue > 0.0, "{before:?}");

    // SetParam (a red tint) changes the preview; the background does not change.
    send(
        &mut gpu,
        InspectorCommand::SetParam {
            material: id,
            name: "tint".into(),
            value: LinearRgba::new(1.0, 0.05, 0.05, 1.0).into(),
        },
    );
    let mut after = before;
    for _ in 0..60 {
        gpu.update_n(2);
        after = px(&mut gpu, center);
        if (after.red - before.red).abs() > 0.05 {
            break;
        }
    }
    assert!(
        after.red > before.red + 0.05 && after.red > after.green * 2.0,
        "the red tint did not reach the preview: before {before:?}, after {after:?}"
    );
    let bg_after = px(&mut gpu, corner);
    assert!((bg_after.red - bg.red).abs() < 0.01, "{bg:?} {bg_after:?}");

    // Hidden again: the camera goes inactive; a type that is not registered says why.
    send(&mut gpu, InspectorCommand::PreviewMaterial(None));
    assert!(!gpu.world().get::<Camera>(camera).unwrap().is_active);
    assert_eq!(
        gpu.world().resource::<MaterialPreview>().status,
        PreviewStatus::Hidden
    );
    let other = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::default())
        .id()
        .untyped();
    send(&mut gpu, InspectorCommand::PreviewMaterial(Some(other)));
    assert!(
        matches!(
            &gpu.world().resource::<MaterialPreview>().status,
            PreviewStatus::Unsupported(w) if w.contains("no preview")
        ),
        "{:?}",
        gpu.world().resource::<MaterialPreview>().status
    );
    assert!(!gpu.world().get::<Camera>(camera).unwrap().is_active);
}

/// The mesh picker, the light presets and the orbit of the preview (prism-az1.6): each is a
/// command on the same scene, the material stays on the mesh, and the pitch never goes over the
/// pole.
#[test]
fn inspector_core_preview_mesh_light_and_orbit() {
    let Some((mut gpu, _fs)) = setup("inspector_core_preview_mesh_light_and_orbit") else {
        return;
    };
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Rock>>()
        .add(Rock::default());
    let id = h.id().untyped();
    gpu.update_n(2);
    // Chosen before the scene exists: remembered, and used when it is built.
    send(
        &mut gpu,
        InspectorCommand::PreviewScene(prism_inspector_core::PreviewScene::Cube),
    );
    assert!(gpu.world().resource::<MaterialPreview>().camera().is_none());
    send(&mut gpu, InspectorCommand::PreviewMaterial(Some(id)));
    let (camera, mesh) = {
        let p = gpu.world().resource::<MaterialPreview>();
        assert_eq!(p.scene, prism_inspector_core::PreviewScene::Cube);
        (p.camera().unwrap(), p.mesh().unwrap())
    };
    let mesh_handle = |gpu: &GpuTestContext| gpu.world().get::<Mesh3d>(mesh).unwrap().0.id();
    let cube = mesh_handle(&gpu);
    for scene in [
        prism_inspector_core::PreviewScene::Torus,
        prism_inspector_core::PreviewScene::Plane,
        prism_inspector_core::PreviewScene::Sphere,
    ] {
        send(&mut gpu, InspectorCommand::PreviewScene(scene));
        assert_eq!(gpu.world().resource::<MaterialPreview>().scene, scene);
        assert_ne!(mesh_handle(&gpu), cube, "{scene:?}");
        // The material is still the one the inspector edits.
        assert_eq!(
            gpu.world()
                .get::<MeshMaterial3d<Rock>>(mesh)
                .map(|m| m.0.id()),
            Some(h.id()),
            "{scene:?}"
        );
        let m = gpu
            .world()
            .resource::<Assets<Mesh>>()
            .get(mesh_handle(&gpu))
            .unwrap();
        assert!(
            m.attribute(Mesh::ATTRIBUTE_TANGENT).is_some(),
            "{scene:?} has tangents"
        );
    }

    // The light: another preset changes the light's strength and the camera's ambient.
    let light_of = |gpu: &mut GpuTestContext| {
        let w = gpu.world_mut();
        let mut q = w.query::<&DirectionalLight>();
        q.iter(w)
            .map(|l| l.illuminance)
            .find(|i| *i != 0.0 && *i != 10_000.0)
            .unwrap()
    };
    let studio = light_of(&mut gpu);
    send(&mut gpu, InspectorCommand::PreviewLight(PreviewLight::Sun));
    assert_eq!(
        gpu.world().resource::<MaterialPreview>().light,
        PreviewLight::Sun
    );
    assert!(light_of(&mut gpu) > studio);
    send(
        &mut gpu,
        InspectorCommand::PreviewLight(PreviewLight::Studio),
    );
    assert_eq!(light_of(&mut gpu), studio);

    // The orbit: the camera keeps its distance and looks at the mesh; the pitch is clamped.
    let position = |gpu: &GpuTestContext| gpu.world().get::<Transform>(camera).unwrap().translation;
    assert!((position(&gpu) - Vec3::new(0.0, 0.0, preview::PREVIEW_DISTANCE)).length() < 1e-4);
    send(
        &mut gpu,
        InspectorCommand::PreviewOrbit {
            yaw: 1.0,
            pitch: 0.4,
        },
    );
    let p = position(&gpu);
    assert!(
        (p.length() - preview::PREVIEW_DISTANCE).abs() < 1e-4,
        "{p:?}"
    );
    assert!(p.x > 0.5 && p.y > 0.3, "{p:?}");
    send(
        &mut gpu,
        InspectorCommand::PreviewOrbit {
            yaw: 0.0,
            pitch: 9.0,
        },
    );
    assert_eq!(gpu.world().resource::<MaterialPreview>().orbit.y, MAX_PITCH);
    let forward = gpu.world().get::<Transform>(camera).unwrap().forward();
    assert!(
        forward.dot((-position(&gpu)).normalize()) > 0.999,
        "looks at the mesh"
    );
}
