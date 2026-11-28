//! Hot reload completo (prism-sjr.5) e portão de validação com rollback (prism-sjr.20),
//! `docs/phase-4-design.md` §3.1-3.2: um teste por linha da tabela, no harness em memória
//! (prism-sjr.19), com contagem de pipelines `+N`/`+0` por prefixo de label.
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

/// Contexto com a fonte em memória; `None` (SKIP) sem GPU.
fn hot(name: &str) -> Option<(GpuTestContext, HotAssets)> {
    hot_with(name, |_| {})
}

/// Como [`hot`], com `prep` gravando arquivos **antes** do registro dos materiais (que já
/// carrega os módulos do usuário).
fn hot_with(name: &str, prep: impl FnOnce(&HotAssets)) -> Option<(GpuTestContext, HotAssets)> {
    let Some(mut gpu) = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    }) else {
        println!("SKIP {name}: sem adapter de GPU");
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

/// Imagens com `AssetEvent::Modified`.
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
    gpu.update_until(&format!("carregar {path}"), 600, |w| {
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

/// `(id, estado)` dos pipelines com `prefix`, todos `Ok`.
fn ids_ok(gpu: &mut GpuTestContext, prefix: &str) -> Vec<usize> {
    let s = snap(gpu);
    let v: Vec<_> = s.with_prefix(prefix).collect();
    assert!(
        v.iter().all(|p| p.state == PipelineState::Ok),
        "pipelines {prefix} fora de Ok: {:?}",
        s.by_label()
    );
    v.iter().map(|p| p.id).collect()
}

/// Uma esfera com `h` no centro.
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
// Corpo do `.wesl` (portão, prism-sjr.20)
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
    gpu.update_until("o portão aceitar o .wesl", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    let after = gpu.preview_capture(&s);
    let r = gate(&gpu).reports().last().unwrap().clone();
    println!(
        "hot_body_valid: {} composições validadas, pipelines {:?}",
        r.compositions, r.pipelines
    );
    assert!(r.accepted);
    assert_ne!(before, after, "o corpo novo deveria mudar os pixels");
    assert_eq!(
        ids_ok(&mut gpu, "prism_material_rock_"),
        ids,
        "o Bevy recompila no mesmo id (B2): +0 pipelines"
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
    // Uma captura por frame desde o modify até o portão rejeitar, e mais 8 frames.
    let frames = gpu.preview_capture_until(&s, 300, 8, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(
            *f, before,
            "frame {i} depois do modify mudou (ou ficou sem desenho)"
        );
    }
    let errors = gpu.world().resource::<Errors>().0.clone();
    println!(
        "hot_body_invalid: {} frames capturados; erro: {}",
        frames.len(),
        errors.first().map(|e| e.to_string()).unwrap_or_default()
    );
    assert_eq!(errors.len(), 1, "um ShaderError: {errors:#?}");
    assert_eq!(errors[0].file.as_deref(), Some("materials/rock.wesl"));
    assert_eq!(errors[0].line, Some(bad_line), "{}", errors[0]);
    assert_eq!(ids_ok(&mut gpu, "prism_material_rock_"), ids);
    let wesl = gpu
        .world()
        .resource::<AssetServer>()
        .get_handle::<Shader>("materials/rock.wesl")
        .unwrap();
    assert!(gate(&gpu).has_rejected(&wesl));

    // Corrigir o arquivo aplica a versão nova.
    fs.modify(
        "materials/rock.wesl",
        &src.replace(
            "s.roughness = 0.6;",
            "s.roughness = 0.6;\n    s.base_color = vec3<f32>(0.1, 0.1, 0.9);",
        ),
    );
    gpu.update_until("o portão aceitar a correção", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    let fixed = gpu.preview_capture(&s);
    assert_ne!(fixed, before);
    assert_eq!(ids_ok(&mut gpu, "prism_material_rock_"), ids);
    gpu.preview_end(s);
}

#[test]
fn hot_import() {
    // `rock.wesl` importa `materials/common.wesl`; `pebble.wesl` não.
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
    gpu.update_until("o portão aceitar o common", 300, |w| {
        w.resource::<ShaderGate>().stats().accepted >= 1
    });
    let after = gpu.preview_capture(&s);
    let r = gate(&gpu).reports().last().unwrap().clone();
    println!(
        "hot_import: common.wesl → {} composições, pipelines {:?}",
        r.compositions, r.pipelines
    );
    assert!(r.accepted);
    assert_ne!(before, after, "o material que importa common deveria mudar");
    assert!(!r.pipelines.is_empty());
    assert!(
        r.pipelines
            .iter()
            .all(|l| l.starts_with("prism_material_rock_")),
        "só os dependentes são recompostos: {:?}",
        r.pipelines
    );
    assert_eq!(ids_ok(&mut gpu, "prism_material_rock_"), rock_ids);
    assert_eq!(
        ids_ok(&mut gpu, "prism_material_pebble_"),
        pebble_ids,
        "o material que não importa mantém os mesmos ids, Ok"
    );
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// Parâmetros, texturas, variantes, herança (prism-sjr.5)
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
    gpu.update_until("o moss_amount novo", 300, |w| {
        w.resource::<Assets<Rock>>().get(&rock).unwrap().moss_amount == 0.1
    });
    let after = gpu.preview_capture(&s);
    assert_ne!(before, after, "o param novo deveria mudar os pixels");
    let m = snap(&mut gpu).count("prism_material_rock_");
    println!("hot_param: pipelines rock {n} → {m}");
    assert_eq!(m, n, "+0 pipelines");

    // `set` com o mesmo valor: nada muda, nenhum Modified.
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
        "set com o mesmo valor não emite Modified"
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
    gpu.update_until("as imagens", 300, |w| {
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
        "as duas texturas deveriam dar pixels diferentes"
    );
    let n = snap(&mut gpu).count("prism_material_rock_");
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("textures/moss.png", "textures/moss_b.png"),
    );
    gpu.update_until("a textura nova", 300, |w| {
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
        "hot_texture_path: diferença para o Rock montado com moss_b.png: máx {} (>2: {} px)",
        d.max, d.over_2
    );
    assert_eq!(after, want, "pixels = os do material com a textura nova");
    assert_eq!(
        snap(&mut gpu).count("prism_material_rock_"),
        n,
        "+0 pipelines"
    );
    gpu.preview_end(s);
}

/// `hot_texture_content` (com o toque) e os controles (sem): troca o conteúdo de
/// `textures/moss.png` pelo de `new` e devolve `(antes, depois, esperado)`.
fn texture_content(
    name: &str,
    touch: bool,
    new: &str,
) -> Option<(Rgba8Image, Rgba8Image, Rgba8Image)> {
    let (mut gpu, fs) = hot(name)?;
    gpu.world_mut()
        .resource_mut::<prism_asset::HotReloadSettings>()
        .touch_materials_on_image_change = touch;
    // O esperado: o mesmo Rock com o conteúdo novo por outro caminho.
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
    gpu.update_until("o Modified da imagem", 300, |w| {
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
        "{name}: toque {touch}, materiais tocados {}",
        stats.touched_by_images
    );
    gpu.preview_end(s);
    Some((before, after, want))
}

/// O conteúdo muda **e o tamanho também** (16×16 → 32×32): o `GpuImage` ganha uma textura nova e
/// o bind group do material ficaria com a antiga (B10); o toque refaz o bind group.
#[test]
fn hot_texture_content() {
    let Some((before, after, want)) =
        texture_content("hot_texture_content", true, "textures/moss_c.png")
    else {
        return;
    };
    assert_ne!(before, want);
    assert_eq!(after, want, "com o toque, o bind group usa a imagem nova");
}

/// Controle do B10: sem o toque e com o tamanho mudando, o material continua com a textura
/// antiga.
#[test]
fn hot_texture_content_control() {
    let Some((before, after, want)) =
        texture_content("hot_texture_content_control", false, "textures/moss_c.png")
    else {
        return;
    };
    assert_ne!(before, want);
    println!(
        "hot_texture_content_control: depois == antigo: {}, depois == novo: {}",
        after == before,
        after == want
    );
    assert_eq!(
        after, before,
        "sem o toque o material deveria continuar com a textura antiga (B10)"
    );
}

/// Controle do B10 com o **mesmo** tamanho (16×16 → 16×16): o Bevy 0.20.1 reaproveita a
/// textura (`GpuImage::prepare_asset` faz `write_texture` na anterior,
/// `bevy_render/texture/gpu_image.rs:70-101`) e o material mostra o conteúdo novo mesmo sem o
/// toque.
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
        "mesmo tamanho: o Bevy já atualiza a textura no lugar"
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
    gpu.update_until("a variante nova", 300, |w| {
        !w.resource::<Assets<Rock>>().get(&rock).unwrap().triplanar
    });
    let off = gpu.preview_capture(&s);
    let n1 = snap(&mut gpu).count("prism_material_rock_");
    fs.modify("materials/rock.mat.ron", &src);
    gpu.update_until("a variante de volta", 300, |w| {
        w.resource::<Assets<Rock>>().get(&rock).unwrap().triplanar
    });
    let back = gpu.preview_capture(&s);
    let n2 = snap(&mut gpu).count("prism_material_rock_");
    println!("hot_variant: pipelines rock {n0} → {n1} (1ª troca) → {n2} (volta)");
    assert_ne!(on, off);
    assert_eq!(back, on, "voltar à variante antiga dá os mesmos pixels");
    assert_eq!(n1, 2 * n0, "1ª troca: +N, um por pass do material ({n0})");
    assert_eq!(n2, n1, "voltar: +0 (pipeline em cache)");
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
    gpu.update_until("o filho herdar a cor nova", 300, |w| {
        w.resource::<Assets<Rock>>().get(&mossy).unwrap().tint == want
    });
    let after = gpu.preview_capture(&s);
    assert_ne!(before, after, "editar o pai muda os pixels do filho");
    assert_eq!(
        rock_value(&gpu, &mossy).moss_amount,
        0.9,
        "o valor do filho fica"
    );
    assert_eq!(
        snap(&mut gpu).count("prism_material_rock_"),
        n,
        "+0 pipelines"
    );
    gpu.preview_end(s);
}

// ---------------------------------------------------------------------------
// Layout: material dinâmico e kernel dinâmico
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

    // (1) O `.wesl` passa a usar `boost` antes de o `.mat.ron` declarar: o portão rejeita e
    // guarda a fonte; os pixels não mudam.
    let uses_boost = GLOW_WESL.replace(
        "glow::params.tint.rgb;",
        "glow::params.tint.rgb * glow::params.boost;",
    );
    fs.modify("materials/glow.wesl", &uses_boost);
    let frames = gpu.preview_capture_until(&s, 300, 4, |w| {
        w.resource::<ShaderGate>().stats().rejected >= 1
    });
    assert!(
        frames.iter().all(|f| *f == before),
        "rejeitado: pixels iguais"
    );

    // (2) O `.mat.ron` declara `boost`: def novo (layout novo), módulo gerado novo; o portão
    // aceita o módulo e re-tenta o `.wesl` guardado.
    fs.modify(
        "materials/glow.mat.ron",
        &GLOW_MAT.replace(
            "tint: Rgba(0.8, 0.5, 0.2, 1.0)",
            "tint: Rgba(0.8, 0.5, 0.2, 1.0), boost: 0.25",
        ),
    );
    gpu.update_until("o .wesl re-tentado ser aceito", 600, |w| {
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
        "hot_layout_dynamic: params {names:?}; pipelines glow {n0} → {n1}; gate {:?}",
        gpu.world().resource::<ShaderGate>().stats()
    );
    assert_eq!(
        names,
        ["tint", "boost"],
        "o param acrescentado aparece no esquema"
    );
    assert_ne!(after, before, "e nos pixels");
    assert!(n1 > n0, "layout novo: pipelines novos");
    let _ = ids_ok(&mut gpu, "prism_material_glow_");
    assert!(
        gpu.world()
            .resource::<prism_asset::DynamicDefs>()
            .conflicts()
            .is_empty(),
        "trocar o layout do mesmo arquivo não é conflito (prism-sjr.22)"
    );
    gpu.preview_end(s);
}

/// Dois dinâmicos vivos com o mesmo nome e layouts diferentes no mesmo frame (prism-sjr.22):
/// aviso com os dois arquivos em `DynamicDefs::conflicts` (e no log).
#[test]
fn dynamic_same_name_conflict() {
    use prism_asset::{DynamicDefs, DynamicMaterial3d, DynamicSurfaceMaterial};
    let Some((mut gpu, _fs)) = hot_with("dynamic_same_name_conflict", |fs| {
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
    gpu.update_until("os dois dinâmicos", 600, |w| {
        let m = w.resource::<Assets<DynamicSurfaceMaterial>>();
        m.contains(&a) && m.contains(&b)
    });
    let _ = gpu.preview_capture(&s);
    let conflicts = gpu.world().resource::<DynamicDefs>().conflicts().to_vec();
    println!("dynamic_same_name_conflict: {conflicts:?}");
    assert_eq!(conflicts.len(), 1, "{conflicts:?}");
    let c = &conflicts[0];
    assert_eq!(c.name, "glow");
    let mut files = [c.active.clone(), c.ignored.clone()];
    files.sort();
    assert_eq!(
        files,
        [
            "materials/glow.mat.ron".to_string(),
            "materials/glow_boost.mat.ron".to_string()
        ]
    );
    // Estável: a definição registrada antes continua valendo nos frames seguintes.
    let registered = gpu.world().resource::<DynamicDefs>().get("glow").unwrap();
    gpu.update_n(10);
    assert_eq!(
        gpu.world().resource::<DynamicDefs>().get("glow"),
        Some(registered)
    );
    assert_eq!(gpu.world().resource::<DynamicDefs>().conflicts().len(), 1);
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

    // Shader novo com um binding a mais: o job re-resolve pela reflection nova e acusa o nome
    // que falta; ligar `extra` por nome resolve.
    fs.modify("shaders/hot_k.wesl", KERNEL_V2);
    gpu.update_until("o job acusar o binding novo", 300, |w| {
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
    gpu.update_until("o job rodar com o binding novo", 300, |w| {
        w.entity(job)
            .get::<JobStatus>()
            .is_some_and(|s| !s.is_error())
    });
    gpu.update_n(5);
    assert_eq!(gpu.read(&out), vec![2u32; 256]);
    assert_eq!(gpu.read(&extra), vec![7u32; 256]);
    let n1 = snap(&mut gpu).count("prism_kernel_");
    println!("hot_layout_kernel: pipelines de kernel {n0} → {n1}");
    assert!(n1 > n0, "layout novo: pipeline novo");
}

/// Kernel da edição `i`: escreve `i` em `out`; `extra` fica no binding `binding` (lido só para o
/// layout existir).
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

/// 50 edições de um `ComputeJob` (prism-3xc.12): 25 só de corpo (mesmo layout) e 25 que mudam o
/// layout (o binding de `extra` muda). Corpo: o pipeline é recompilado no lugar (`+0`). Layout:
/// cada uma cria uma cópia do shader e um núcleo de pipelines; os sem uso por `keep_frames` são
/// soltos, e no fim sobra 1 de cada, com 1 pipeline `Ok` (os soltos voltam à fila do Bevy sem
/// pipeline do wgpu).
/// `(pipelines antes, depois das 25 de corpo, no fim, Ok no fim, cópias, núcleos)`.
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
        assert!(ok, "{name}: edição {i}: o job não passou a escrever {i}");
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
        "{name}: pipelines {n0} → {after_body} (25 edições de corpo) → {total} (25 de layout), \
         {ok_now} Ok; cópias {copies}; núcleos {cores}"
    );
    assert_eq!(gpu.read(&out), vec![50u32; 256]);
    assert!(gpu.world().resource::<Errors>().0.is_empty());
    Some((n0, after_body, total, ok_now, copies, cores))
}

/// 50 edições de um `ComputeJob` (prism-3xc.12): 25 só de corpo (mesmo layout) e 25 que mudam o
/// layout (o binding de `extra` muda). Corpo: o pipeline é recompilado no lugar (`+0`). Layout:
/// cada uma cria uma cópia do shader e um núcleo de pipelines; os sem uso por `keep_frames` são
/// soltos, e no fim sobra 1 de cada, com 1 pipeline `Ok` (os soltos voltam à fila do Bevy sem
/// pipeline do wgpu). Controle com `keep_frames` infinito: 26 de cada.
#[test]
fn hot_kernel_edits_free_copies() {
    let Some((n0, body, _, ok, copies, cores)) = kernel_edits("hot_kernel_edits_free_copies", 4)
    else {
        return;
    };
    assert_eq!(body, n0, "edições de corpo: +0 pipelines");
    assert_eq!(copies, 1, "só a cópia do layout em uso fica");
    assert_eq!(cores, 1, "só o núcleo do layout em uso fica");
    assert_eq!(
        ok, 1,
        "os pipelines das cópias soltas voltaram à fila (sem wgpu)"
    );
    let Some((_, _, _, ok, copies, cores)) = kernel_edits("controle (sem soltar)", u64::MAX) else {
        return;
    };
    assert_eq!((copies, cores, ok), (26, 26, 26), "controle: tudo fica");
}

// ---------------------------------------------------------------------------
// O próprio save (§2.5, R9)
// ---------------------------------------------------------------------------

struct MemStore(HotAssets);

impl prism_asset::MatStore for MemStore {
    fn read(&self, path: &bevy::asset::AssetPath<'_>) -> Result<String, String> {
        self.0
            .read(&path.path().to_string_lossy())
            .ok_or_else(|| format!("{path}: não existe"))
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

    // (1) Salva 0.3, edita para 0.7 antes do reload: o reload do próprio save é ignorado.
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
    gpu.update_until("o reload do próprio save", 300, |w| {
        w.resource::<HotReloadStats>().own_saves_ignored >= 1
    });
    gpu.update_n(3);
    assert_eq!(
        rock_value(&gpu, &rock).moss_amount,
        0.7,
        "a edição depois do save fica"
    );

    // (2) Controle: salva e, antes do reload, outro editor grava outro texto: reload normal.
    save_material(gpu.world_mut(), id).unwrap();
    let src = fs.read("materials/rock.mat.ron").unwrap();
    fs.modify(
        "materials/rock.mat.ron",
        &src.replace("moss_amount: 0.7", "moss_amount: 0.1"),
    );
    gpu.update_until("o reload externo", 300, |w| {
        w.resource::<Assets<Rock>>().get(&rock).unwrap().moss_amount == 0.1
    });
    let st = stats(&gpu);
    println!("hot_save_ignored: {st:?}");
    assert_eq!(st.own_saves_ignored, 1);
    assert_eq!(st.external_after_save, 1);
}

// ---------------------------------------------------------------------------
// Hook `vertex()`/`Varyings` removido no hot reload (prism-sjr.23)
// ---------------------------------------------------------------------------

/// `rock.wesl` com `vertex()` (esfera 15 % maior) e `Varyings` (um fator na cor).
const ROCK_WITH_VERTEX: &str = r#"// rock.wesl com hook vertex() e Varyings (tests/hot_reload.rs, hot_vertex_hook_removed).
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

/// Remover o `vertex()` e os `Varyings` é validado contra os templates regenerados (não contra os
/// antigos, que chamam `user::vertex`): o portão aceita, sem `ShaderError`, e os pixels ficam
/// iguais aos do `rock.wesl` sem hook; pôr o hook de volta dá os pixels do começo.
#[test]
fn hot_vertex_hook_removed() {
    // Referência: o `rock.wesl` do crate (sem hook).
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
    assert_ne!(hooked, plain, "o hook muda os pixels");

    // Remove `vertex()` e `Varyings`.
    fs.modify("materials/rock.wesl", &plain_src);
    gpu.update_until("o portão decidir", 300, |w| {
        let st = w.resource::<ShaderGate>().stats();
        st.accepted + st.rejected >= 1
    });
    let st = gate(&gpu).stats();
    let r = gate(&gpu).reports().first().unwrap().clone();
    println!(
        "hot_vertex_hook_removed: remoção {} ({} composições, pipelines {:?}); {:?}",
        if r.accepted { "aceita" } else { "rejeitada" },
        r.compositions,
        r.pipelines,
        r.diagnostics.first().map(|d| d.to_string())
    );
    assert!(
        r.accepted,
        "remover o vertex() foi rejeitado: {:?}",
        r.diagnostics
    );
    assert_eq!(st.rejected, 0);
    // Os templates novos entram no frame do aceite (sync_vertex_hooks); alguns frames para o
    // Bevy recompilar.
    gpu.update_n(5);
    let removed = gpu.preview_capture(&s);
    assert_eq!(removed, plain, "sem o hook = o rock.wesl sem hook (Exact)");
    assert!(ids_ok(&mut gpu, "prism_material_rock_").len() >= 3);

    // Pôr o hook de volta.
    fs.modify("materials/rock.wesl", ROCK_WITH_VERTEX);
    gpu.update_until("o portão aceitar o hook de volta", 300, |w| {
        w.resource::<ShaderGate>()
            .reports()
            .iter()
            .filter(|r| r.path == "materials/rock.wesl" && r.accepted)
            .count()
            >= 2
    });
    gpu.update_n(5);
    let again = gpu.preview_capture(&s);
    assert_eq!(again, hooked, "o hook de volta = o começo (Exact)");
    assert_eq!(gate(&gpu).stats().rejected, 0);
    assert!(
        gpu.world().resource::<Errors>().0.is_empty(),
        "{:?}",
        gpu.world().resource::<Errors>().0
    );
    gpu.preview_end(s);
}
