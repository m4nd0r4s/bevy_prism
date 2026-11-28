//! Save-back do `.mat.ron` (prism-sjr.6, `docs/phase-4-design.md` §2.5 a–e), na fonte de assets
//! em memória do harness de hot reload (o `MatStore` do teste grava na mesma `Dir`).
//!
//! (a) salvar sem edição = bytes idênticos; (b) editar um valor muda exatamente uma linha;
//! (c) comentários e ordem preservados; (d) um campo novo acrescenta uma linha; (e) o arquivo
//! salvo recarregado = o material editado (golden `Exact`). Também: herança (só o que difere do
//! pai é gravado), "salvar como" de um material criado em código (decisão P2), o material
//! dinâmico e o `type:` pelo caminho Rust (decisão P1).
//!
//!   cargo test -p prism_asset --test mat_save

mod common;

use std::sync::Arc;

use bevy::asset::{AssetPath, LoadState};
use bevy::prelude::*;
use common::{Rock, changed_lines};
use prism_asset::{
    DynamicSurfaceMaterial, MatFields, MatSaveStore, MatStore, MatValue, SurfaceMaterialRegistry,
    save_material, save_material_as,
};
use prism_material::prelude::*;
use prism_test::{
    GpuTestConfig, GpuTestContext, HotAssets, PreviewScene, PreviewSettings, Tolerance,
};

struct MemStore(HotAssets);

impl MatStore for MemStore {
    fn read(&self, path: &AssetPath<'_>) -> Result<String, String> {
        self.0
            .read(&path.path().to_string_lossy())
            .ok_or_else(|| format!("{path}: não existe"))
    }
    fn write(&self, path: &AssetPath<'_>, text: &str) -> Result<(), String> {
        self.0.write(&path.path().to_string_lossy(), text);
        Ok(())
    }
}

fn hot() -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP: sem adapter de GPU");
        return None;
    };
    common::setup(gpu.app());
    let fs = gpu.hot_assets().unwrap().clone();
    gpu.world_mut()
        .insert_resource(MatSaveStore(Arc::new(MemStore(fs.clone()))));
    Some((gpu, fs))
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

fn set(
    gpu: &mut GpuTestContext,
    id: impl Into<bevy::asset::UntypedAssetId>,
    name: &str,
    v: MatValue,
) {
    let id = id.into();
    let entry = gpu
        .world()
        .resource::<SurfaceMaterialRegistry>()
        .by_id(id)
        .cloned()
        .expect("registrado");
    (entry.set)(gpu.world_mut(), id, name, &v).unwrap();
}

#[test]
fn ron_doc_save_round_trip_and_one_line() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/rock.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<Rock>(&mut gpu, path);

    // (a) sem edição: nada escrito, bytes idênticos.
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "{:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);

    // (b)(c) um valor: uma linha; comentários e ordem ficam.
    set(&mut gpu, h.id(), "moss_amount", MatValue::F32(0.85));
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let saved = fs.read(path).unwrap();
    assert_eq!(r.written, ["moss_amount"]);
    assert_eq!(changed_lines(&original, &saved), 1, "{saved}");
    assert!(saved.contains("moss_amount: 0.85,"), "{saved}");
    for c in [
        "// Rocha base",
        "// o nome do material (ou o caminho Rust do tipo)",
        "// cor da pedra",
    ] {
        assert!(saved.contains(c), "comentário `{c}` perdido:\n{saved}");
    }
    let order =
        |t: &str| ["tint", "moss_amount", "uv_scale"].map(|k| t.find(&format!("{k}:")).unwrap());
    let o = order(&saved);
    assert!(
        o[0] < o[1] && o[1] < o[2],
        "ordem dos campos mudou:\n{saved}"
    );

    // (d) campo novo (o blend, ausente no arquivo): uma linha a mais.
    set(
        &mut gpu,
        h.id(),
        "blend",
        MatValue::Blend(Blend::Masked(0.5)),
    );
    save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let with_blend = fs.read(path).unwrap();
    assert_eq!(
        with_blend.lines().count(),
        saved.lines().count() + 1,
        "{with_blend}"
    );
    assert!(
        with_blend.contains("    blend: Masked(0.5),\n"),
        "{with_blend}"
    );
    // Voltar ao herdado mantém a linha (não apaga intenção), com o valor novo.
    set(&mut gpu, h.id(), "blend", MatValue::Blend(Blend::Opaque));
    save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let back = fs.read(path).unwrap();
    assert!(back.contains("    blend: Opaque,\n"), "{back}");
    assert_eq!(changed_lines(&with_blend, &back), 1);
}

#[test]
fn ron_doc_saved_file_reloads_equal() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/rock.mat.ron";
    let h = load::<Rock>(&mut gpu, path);
    set(&mut gpu, h.id(), "moss_amount", MatValue::F32(0.95));
    set(
        &mut gpu,
        h.id(),
        "tint",
        MatValue::Color(LinearRgba::new(0.3, 0.33, 0.6, 1.0)),
    );
    let edited = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&h)
        .unwrap()
        .clone();
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["moss_amount", "tint"]);

    // (e) recarregar o arquivo salvo (como o watcher faria) = o material editado.
    fs.modify(path, &r.text);
    let reloaded: Handle<Rock> = gpu.world().resource::<AssetServer>().load(path);
    assert_eq!(reloaded.id(), h.id());
    // Estraga o valor em memória: só o reload o traz de volta.
    set(&mut gpu, h.id(), "moss_amount", MatValue::F32(0.0));
    gpu.update_until("o reload do arquivo salvo", 300, |w| {
        w.resource::<Assets<Rock>>().get(&h).unwrap().moss_amount == 0.95
    });
    let from_file = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&h)
        .unwrap()
        .clone();
    assert_eq!(from_file.mat_read(), edited.mat_read());
    let s = PreviewSettings::default();
    let a = gpu.render_preview_with(PreviewScene::Sphere, &s, |w, an| {
        w.spawn((
            Mesh3d(an.sphere.clone()),
            MeshMaterial3d(h.clone()),
            an.transforms[0],
        ));
    });
    let b = gpu.render_material_preview(edited, PreviewScene::Sphere);
    gpu.assert_images_match("save_reload", &a, &b, Tolerance::Exact);
    gpu.assert_golden("save_reload", &a, Tolerance::Exact);
}

#[test]
fn save_writes_only_what_differs_from_parent() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/rock_mossy.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<Rock>(&mut gpu, path);
    // Igual ao herdado: nada a gravar.
    let parent_tint = gpu.world().resource::<Assets<Rock>>().get(&h).unwrap().tint;
    set(&mut gpu, h.id(), "tint", MatValue::Color(parent_tint));
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty());
    assert_eq!(fs.read(path).unwrap(), original);
    // Diferente do pai: entra na seção do arquivo.
    set(
        &mut gpu,
        h.id(),
        "uv_scale",
        MatValue::Vec2(Vec2::splat(5.0)),
    );
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert_eq!(r.written, ["uv_scale"]);
    let saved = fs.read(path).unwrap();
    assert!(
        saved.contains("params: ( moss_amount: 0.9, uv_scale: (5.0, 5.0) )"),
        "{saved}"
    );
    assert!(saved.starts_with("// Herda de rock.mat.ron"));
}

#[test]
fn save_as_new_file_for_code_material() {
    let Some((mut gpu, fs)) = hot() else { return };
    let server = gpu.world().resource::<AssetServer>().clone();
    let code = Rock {
        moss_amount: 0.33,
        tint: LinearRgba::new(0.1, 0.2, 0.3, 1.0),
        uv_scale: Vec2::new(2.0, 4.0),
        moss: Some(server.load("textures/moss.png")),
        triplanar: true,
        blend: Blend::Masked(0.4),
    };
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Rock>>()
        .add(code.clone());
    // Sem arquivo, `save_material` recusa e indica o "salvar como".
    let e = save_material(gpu.world_mut(), h.id().untyped()).unwrap_err();
    assert!(e.to_string().contains("save_material_as"), "{e}");
    let r = save_material_as(
        gpu.world_mut(),
        h.id().untyped(),
        "materials/new_rock.mat.ron",
    )
    .unwrap();
    println!("{}", r.text);
    assert!(r.text.contains(&format!("type: {:?}", Rock::type_path())));
    assert!(fs.read("materials/new_rock.mat.ron").is_some());
    // O arquivo novo carrega como o mesmo material (o `type:` é o caminho Rust, decisão P1).
    let loaded = load::<Rock>(&mut gpu, "materials/new_rock.mat.ron");
    let m = gpu
        .world()
        .resource::<Assets<Rock>>()
        .get(&loaded)
        .unwrap()
        .clone();
    assert_eq!(m.mat_read(), code.mat_read());
}

#[test]
fn mat_type_wrong_type_is_an_error() {
    let Some((mut gpu, fs)) = hot() else { return };
    fs.write("materials/wrong.mat.ron", "(\n    type: \"pebble\",\n)\n");
    let h: Handle<Rock> = gpu
        .world()
        .resource::<AssetServer>()
        .load("materials/wrong.mat.ron");
    let mut msg = String::new();
    gpu.update_until("a falha", 300, |w| {
        if let LoadState::Failed(e) = w.resource::<AssetServer>().load_state(&h) {
            msg = e.to_string();
            true
        } else {
            false
        }
    });
    assert!(msg.contains("wrong.mat.ron:2:11"), "{msg}");
    assert!(msg.contains("\"rock\""), "{msg}");
}

#[test]
fn dynamic_save_round_trip() {
    let Some((mut gpu, fs)) = hot() else { return };
    let path = "materials/lava.mat.ron";
    let original = fs.read(path).unwrap();
    let h = load::<DynamicSurfaceMaterial>(&mut gpu, path);
    let r = save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    assert!(r.written.is_empty(), "{:?}", r.written);
    assert_eq!(fs.read(path).unwrap(), original);
    gpu.world_mut()
        .resource_mut::<Assets<DynamicSurfaceMaterial>>()
        .get_mut(&h)
        .unwrap()
        .set("moss_amount", 0.1)
        .unwrap();
    save_material(gpu.world_mut(), h.id().untyped()).unwrap();
    let saved = fs.read(path).unwrap();
    assert_eq!(changed_lines(&original, &saved), 1, "{saved}");
    assert!(saved.contains("moss_amount: 0.1,"));
}
