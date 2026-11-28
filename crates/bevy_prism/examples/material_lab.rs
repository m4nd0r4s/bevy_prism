//! Demo de aceitação da Fase 4 (prism-sjr.16, `docs/phase-4-design.md` §7, leva 5): o laboratório
//! de materiais. Três coisas, na ordem do roteiro:
//!
//! 1. **Editar ao vivo e salvar.** A rocha da esquerda é um `Rock` (tipo Rust) carregado de
//!    `materials/lab/rock.mat.ron`. No inspector (F12 → Materials) o slider `moss_amount` muda o
//!    musgo no frame seguinte; o **Save** grava o `.mat.ron` mudando só a linha do campo (os
//!    comentários ficam), e recarregar o arquivo dá o mesmo frame.
//! 2. **Importar um glTF.** `models/rocks.glb` (gerado pelo teste `rocks_glb_versioned` do
//!    `prism_asset`) com as regras de `models/gltf_material_map.ron`: os materiais `rock*` viram
//!    `Rock` com o albedo tirado da textura base do glTF; o `grass` fica com o `StandardMaterial`.
//! 3. **Depurar um NaN.** A esfera da direita é a `lava`, um material dinâmico (sem tipo Rust,
//!    `materials/lab/lava.mat.ron`) com um NaN plantado na variante `broken`. F6 liga o detector
//!    (N pixels), F7 leva o inspetor de pixel ao primeiro, e a barra Debug mostra `emissive` como
//!    o campo com NaN. Desligar a variante `broken` no inspector zera o detector.
//!
//!   cargo run -p bevy_prism --example material_lab --features inspector
//!
//! Verificação (`PRISM_EXIT_AFTER`, a mesma sequência feita por código, com os eventos reais dos
//! widgets e das teclas): imprime `PASS`/`FAIL`/`SKIP`. Para não mexer no arquivo versionado, o
//! roteiro trabalha numa cópia (`materials/lab/rock_check.mat.ron`, apagada no fim).
//! `PRISM_INSPECTOR_SHOTS=<pasta>` grava um PNG de cada momento (cena + UI).
//!
//!   BEVY_ASSET_ROOT=crates/bevy_prism PRISM_EXIT_AFTER=600 \
//!     cargo run -p bevy_prism --example material_lab --features inspector

use std::path::{Path, PathBuf};

use bevy::gltf::{GltfAssetLabel, GltfMaterialName};
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::light::CascadeShadowConfigBuilder;
use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui_widgets::{Activate, ValueChange};
use bevy_prism::asset::gltf::{GltfRemap, GltfRemapAppExt, GltfRemapped};
use bevy_prism::asset::save::SavedHashes;
use bevy_prism::asset::{DynamicMaterial3d, DynamicSurfaceMaterial};
use bevy_prism::debug::{DebugReports, DebugView};
use bevy_prism::example::{
    ExampleCaptureCamera, ExampleCaptures, ExampleCheck, PrismExamplePlugin,
};
use bevy_prism::inspector::panels::materials::{ParamWidget, Part, SaveButton};
use bevy_prism::inspector::{InspectorUiCommand, Panel, ViewCommand, ViewSelection};
use bevy_prism::inspector_core::{InspectorCommand, InspectorState};
use bevy_prism::material::fields::MatValue;
use bevy_prism::prelude::*;

/// A rocha da demo (o `.mat.ron` tem `type: "rock"`).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/lab/rock.wesl")]
struct Rock {
    #[param]
    tint: LinearRgba,
    #[param]
    moss_tint: LinearRgba,
    #[param(range = 0.0..=1.0, ui = "slider")]
    moss_amount: f32,
    /// Repetições do albedo por UV.
    #[param]
    scale: f32,
    #[texture]
    albedo: Option<Handle<Image>>,
}

impl Default for Rock {
    fn default() -> Self {
        Self {
            tint: LinearRgba::gray(0.5),
            moss_tint: LinearRgba::rgb(0.05, 0.2, 0.02),
            moss_amount: 0.0,
            scale: 1.0,
            albedo: None,
        }
    }
}

const ROCK_FILE: &str = "materials/lab/rock.mat.ron";
/// A cópia do roteiro (não versionada).
const ROCK_CHECK_FILE: &str = "materials/lab/rock_check.mat.ron";
const LAVA_FILE: &str = "materials/lab/lava.mat.ron";
/// Valor do `moss_amount` que o roteiro põe pelo slider.
const EDITED_MOSS: f32 = 0.85;

#[derive(Resource)]
struct Lab {
    rock: Handle<Rock>,
    rock_path: String,
    lava: Handle<DynamicSurfaceMaterial>,
}

#[derive(Component)]
struct HeroRock;

fn main() -> AppExit {
    let check = std::env::var_os("PRISM_EXIT_AFTER").is_some();
    let rock_path = if check { prepare_check_copy() } else { ROCK_FILE.to_string() };
    App::new()
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Prism — material_lab".into(),
                    resolution: (1280, 720).into(),
                    resizable: false,
                    ..default()
                }),
                ..default()
            }),
            PrismPlugins,
            PrismExamplePlugin,
        ))
        .add_surface_material_asset::<Rock>()
        .add_plugins(DynamicSurfaceMaterialPlugin)
        .add_gltf_material_remap(GltfRemap::new().file("models/gltf_material_map.ron"))
        .insert_resource(ClearColor(Color::srgb(0.32, 0.36, 0.42)))
        .insert_resource(GlobalAmbientLight {
            color: Color::srgb(0.8, 0.85, 1.0),
            brightness: 400.0,
            ..default()
        })
        .insert_resource(Script::new(check, rock_path))
        .add_systems(Startup, setup)
        .add_systems(Update, script)
        .run()
}

/// A pasta de assets do exemplo (a mesma base do `AssetServer`).
fn assets_dir() -> PathBuf {
    bevy::asset::io::file::FileAssetReader::get_base_path().join("assets")
}

/// Copia o `rock.mat.ron` versionado para a cópia do roteiro (o save mexe só nela).
fn prepare_check_copy() -> String {
    let dir = assets_dir();
    let (src, dst) = (dir.join(ROCK_FILE), dir.join(ROCK_CHECK_FILE));
    if let Err(e) = std::fs::copy(&src, &dst) {
        eprintln!(
            "material_lab: não foi possível copiar {} → {}: {e}",
            src.display(),
            dst.display()
        );
    }
    ROCK_CHECK_FILE.to_string()
}

fn setup(
    mut commands: Commands,
    server: Res<AssetServer>,
    script: Res<Script>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut std_mats: ResMut<Assets<StandardMaterial>>,
) {
    let rock: Handle<Rock> = server.load(script.rock_path.clone());
    let lava: Handle<DynamicSurfaceMaterial> = server.load(LAVA_FILE);
    commands.insert_resource(Lab {
        rock: rock.clone(),
        rock_path: script.rock_path.clone(),
        lava: lava.clone(),
    });

    commands.spawn((
        Camera3d::default(),
        ExampleCaptureCamera,
        // Olha um pouco à direita do centro: o painel do inspector ocupa o lado direito.
        Transform::from_xyz(1.1, 3.0, 7.4).looking_at(Vec3::new(1.1, 0.55, -0.6), Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight { illuminance: 9_000.0, shadow_maps_enabled: true, ..default() },
        Transform::from_xyz(4.0, 8.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder { maximum_distance: 20.0, ..default() }.build(),
    ));
    // Chão.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(14.0, 10.0))),
        MeshMaterial3d(std_mats.add(StandardMaterial {
            base_color: Color::srgb(0.42, 0.4, 0.37),
            perceptual_roughness: 0.95,
            ..default()
        })),
    ));
    // (1) A rocha do `.mat.ron`: uma icosfera deformada.
    commands.spawn((
        Mesh3d(meshes.add(rock_mesh())),
        MeshMaterial3d(rock),
        Transform::from_xyz(-2.7, 0.72, 0.6),
        HeroRock,
    ));
    // (2) O glTF (3 esferas: rock_a, rock_b e grass), no fundo.
    commands.spawn((
        WorldAssetRoot(server.load(GltfAssetLabel::Scene(0).from_asset("models/rocks.glb"))),
        Transform::from_xyz(0.0, 0.0, -1.6),
    ));
    // (3) A lava (material dinâmico).
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(0.8).mesh().ico(5).unwrap())),
        DynamicMaterial3d(lava),
        Transform::from_xyz(2.7, 0.8, 0.6),
    ));
    if !script.check {
        info!(
            "material_lab: F12 abre o inspector (Materials: rock → moss_amount → Save); F6 liga o \
             detector de NaN, F7 vai ao primeiro NaN; F5 cicla os modos de visualização"
        );
    }
}

/// Icosfera de raio ~0,75 deformada por ondas (uma rocha arredondada).
fn rock_mesh() -> Mesh {
    let mut mesh = Sphere::new(0.75).mesh().ico(5).unwrap();
    if let Some(bevy::mesh::VertexAttributeValues::Float32x3(pos)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in pos.iter_mut() {
            let v = Vec3::from(*p);
            let d = v.normalize();
            let bump = 1.0
                + 0.12 * (d.x * 5.1 + d.y * 2.3).sin() * (d.z * 4.7).cos()
                + 0.07 * (d.y * 9.0 + d.z * 3.0).sin()
                - 0.18 * d.y.min(0.0).abs();
            *p = (d * 0.75 * bump * Vec3::new(1.15, 0.85, 1.0)).into();
        }
    }
    mesh.compute_smooth_normals();
    mesh
}

// ---------------------------------------------------------------------------
// Roteiro (sob PRISM_EXIT_AFTER)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Load,
    OpenInspector,
    Slide,
    WaitEdited,
    Save,
    WaitSaved,
    Revert,
    Reload,
    WaitReloaded,
    Gltf,
    F6,
    WaitNan,
    F7,
    WaitPixel,
    Fix,
    WaitFixed,
    Done,
}

#[derive(Resource)]
struct Script {
    check: bool,
    rock_path: String,
    step: Step,
    /// Frames no passo atual.
    t: u32,
    original: String,
    notes: Vec<String>,
    failures: Vec<String>,
    nan_pixels: u32,
    /// Frame (do passo) em que o valor recarregado chegou.
    mark: u32,
}

impl Script {
    fn new(check: bool, rock_path: String) -> Self {
        Self {
            check,
            rock_path,
            step: Step::Load,
            t: 0,
            original: String::new(),
            notes: Vec::new(),
            failures: Vec::new(),
            nan_pixels: 0,
            mark: 0,
        }
    }

    fn ok(&mut self, cond: bool, what: impl Into<String>) {
        let w = what.into();
        if cond {
            info!("material_lab: ok: {w}");
            self.notes.push(w);
        } else {
            error!("material_lab: FALHA: {w}");
            self.failures.push(w);
        }
    }

    fn go(&mut self, s: Step) {
        self.step = s;
        self.t = 0;
    }
}

fn shot(world: &mut World, name: &str) {
    let Ok(dir) = std::env::var("PRISM_INSPECTOR_SHOTS") else {
        return;
    };
    let Some(present) = world.resource::<ExampleCaptures>().presentation().cloned() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = Path::new(&dir).join(format!("{name}.png"));
    world.commands().spawn(Screenshot::image(present)).observe(save_to_disk(path));
}

fn capture(world: &mut World, name: &str) {
    world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
        let mut cmd = w.commands();
        caps.request(&mut cmd, name);
    });
}

fn key(world: &mut World, code: KeyCode, logical: Key, state: ButtonState) {
    world.write_message(KeyboardInput {
        key_code: code,
        logical_key: logical,
        state,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
}

fn moss(world: &World) -> Option<f32> {
    let lab = world.resource::<Lab>();
    world.resource::<Assets<Rock>>().get(&lab.rock).map(|r| r.moss_amount)
}

/// Bytes diferentes entre duas capturas (`None` se faltar alguma).
fn diff(world: &World, a: &str, b: &str) -> Option<(usize, u8)> {
    let caps = world.resource::<ExampleCaptures>();
    let (a, b) = (caps.get(a)?.data.as_ref()?, caps.get(b)?.data.as_ref()?);
    if a.len() != b.len() {
        return Some((usize::MAX, 255));
    }
    let mut n = 0;
    let mut max = 0u8;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y);
        if d > 0 {
            n += 1;
            max = max.max(d);
        }
    }
    Some((n, max))
}

/// Comentários (o texto depois de `//`) de cada linha.
fn comments(text: &str) -> Vec<&str> {
    text.lines().filter_map(|l| l.find("//").map(|i| l[i..].trim_end())).collect()
}

fn script(world: &mut World) {
    let check = world.resource::<Script>().check;
    {
        let mut s = world.resource_mut::<Script>();
        s.t += 1;
    }
    let (step, t) = {
        let s = world.resource::<Script>();
        (s.step, s.t)
    };
    // Sem roteiro: só abre o inspector na rocha quando tudo carregou.
    if !check {
        if step == Step::Load && loaded(world) {
            open_inspector(world);
            world.resource_mut::<Script>().go(Step::Done);
        }
        return;
    }
    // Passo que não termina em ~5 s de frames vira falha e o roteiro segue.
    if step != Step::Done && step != Step::Load && t > 300 {
        let mut s = world.resource_mut::<Script>();
        s.failures.push(format!("o passo {step:?} não terminou"));
        let next = match step {
            Step::OpenInspector
            | Step::Slide
            | Step::WaitEdited
            | Step::Save
            | Step::WaitSaved
            | Step::Revert
            | Step::Reload
            | Step::WaitReloaded => Step::Gltf,
            Step::Gltf | Step::F6 | Step::WaitNan | Step::F7 | Step::WaitPixel => Step::Fix,
            _ => Step::Done,
        };
        s.go(next);
        return;
    }
    match step {
        Step::Load => {
            if loaded(world) {
                world.resource_mut::<Script>().go(Step::OpenInspector);
            } else if t > 1200 {
                let mut s = world.resource_mut::<Script>();
                s.failures.push("assets não carregaram".into());
                s.go(Step::Done);
            }
        }
        Step::OpenInspector => {
            if t == 1 {
                open_inspector(world);
                let path = assets_dir().join(&world.resource::<Script>().rock_path);
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                world.resource_mut::<Script>().original = text;
            }
            // Alguns frames para a cena estabilizar (sombras, pipelines) antes da 1ª captura.
            if t == 20 {
                capture(world, "before");
                shot(world, "lab_1_inspector");
                world.resource_mut::<Script>().go(Step::Slide);
            }
        }
        Step::Slide => {
            // Um `ValueChange` real no slider `moss_amount` do painel Materials.
            let id = world.resource::<Lab>().rock.id().untyped();
            let mut q = world.query::<(Entity, &ParamWidget)>();
            let slider = q
                .iter(world)
                .find(|(_, w)| w.material == id && w.name == "moss_amount" && w.part == Part::Whole)
                .map(|(e, _)| e);
            if let Some(e) = slider {
                world.trigger(ValueChange { source: e, value: EDITED_MOSS, is_final: true });
                world.resource_mut::<Script>().go(Step::WaitEdited);
            }
        }
        Step::WaitEdited => {
            // Alguns frames depois da mudança, para a imagem já ser a editada.
            if moss(world) == Some(EDITED_MOSS) && t >= 4 {
                capture(world, "edited");
                shot(world, "lab_2_slider");
                world.resource_mut::<Script>().go(Step::Save);
            }
        }
        Step::Save => {
            // Um `Activate` real no botão Save do material.
            let id = world.resource::<Lab>().rock.id().untyped();
            let mut q = world.query::<(Entity, &SaveButton)>();
            let button =
                q.iter(world).find(|(_, b)| b.material == id).map(|(e, b)| (e, b.save_as.clone()));
            match button {
                Some((e, None)) => {
                    world.trigger(Activate { entity: e });
                    world.resource_mut::<Script>().go(Step::WaitSaved);
                }
                Some((_, Some(p))) => {
                    let mut s = world.resource_mut::<Script>();
                    s.failures.push(format!(
                        "o botão é \"salvar como\" ({p}): o material perdeu o arquivo"
                    ));
                    s.go(Step::Gltf);
                }
                None => {}
            }
        }
        Step::WaitSaved => {
            let outcome = world.resource::<InspectorState>().last_outcome().cloned();
            let Some(o) = outcome else { return };
            let path = assets_dir().join(&world.resource::<Script>().rock_path);
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let mut s = world.resource_mut::<Script>();
            let original = s.original.clone();
            let (la, lb): (Vec<_>, Vec<_>) = (original.lines().collect(), text.lines().collect());
            let changed: Vec<String> = (0..la.len().max(lb.len()))
                .filter(|i| la.get(*i) != lb.get(*i))
                .map(|i| lb.get(i).unwrap_or(&"").trim().to_string())
                .collect();
            let kept = comments(&original) == comments(&text);
            let file = s.rock_path.clone();
            s.ok(o.ok, format!("Save: {}", o.message));
            s.ok(
                changed.len() == 1 && changed[0].starts_with("moss_amount: 0.85,") && kept,
                format!(
                    "{file}: {} linha(s) alterada(s) {changed:?}; comentários intactos: {kept}",
                    changed.len()
                ),
            );
            s.go(Step::Revert);
            shot(world, "lab_3_saved");
        }
        Step::Revert => {
            if t == 1 {
                // Volta o valor em memória (como se o editor tivesse sido fechado sem salvar) ...
                let id = world.resource::<Lab>().rock.id().untyped();
                let v = world.resource::<Script>().original.clone();
                let old = v
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("moss_amount:"))
                    .and_then(|r| r.split(',').next())
                    .and_then(|x| x.trim().parse::<f32>().ok())
                    .unwrap_or(0.3);
                world.write_message(InspectorCommand::SetParam {
                    material: id,
                    name: "moss_amount".into(),
                    value: MatValue::F32(old),
                });
            }
            if t == 6 {
                capture(world, "reverted");
                world.resource_mut::<Script>().go(Step::Reload);
            }
        }
        Step::Reload => {
            // ... e recarrega o arquivo salvo do disco. O hot reload ignora o eco do próprio save
            // (pelo hash do texto); aqui o reload é pedido, então o hash sai antes.
            let path = world.resource::<Lab>().rock_path.clone();
            world
                .get_resource_or_init::<SavedHashes>()
                .0
                .retain(|p, _| p.path() != Path::new(&path));
            world.resource::<AssetServer>().reload(path);
            world.resource_mut::<Script>().go(Step::WaitReloaded);
        }
        Step::WaitReloaded => {
            let mark = world.resource::<Script>().mark;
            if mark == 0 && moss(world) == Some(EDITED_MOSS) {
                world.resource_mut::<Script>().mark = t;
            } else if mark > 0 && t == mark + 4 {
                capture(world, "reloaded");
            }
            let caps_ready = {
                let c = world.resource::<ExampleCaptures>();
                ["before", "edited", "reverted", "reloaded"].iter().all(|n| c.get(n).is_some())
            };
            if caps_ready {
                let edit = diff(world, "before", "edited");
                let ctl = diff(world, "edited", "reverted");
                let same = diff(world, "edited", "reloaded");
                let mut s = world.resource_mut::<Script>();
                s.ok(
                    edit.is_some_and(|(n, _)| n > 0),
                    format!("slider moss_amount → {EDITED_MOSS}: {edit:?} bytes da imagem mudam"),
                );
                s.ok(
                    ctl.is_some_and(|(n, _)| n > 0) && same == Some((0, 0)),
                    format!(
                        "recarregar o .mat.ron salvo = o frame editado (Exact): {same:?} bytes \
                         diferentes (controle, valor antigo em memória: {ctl:?})"
                    ),
                );
                s.go(Step::Gltf);
            }
        }
        Step::Gltf => {
            if t == 1 {
                world.write_message(InspectorUiCommand::Show(Panel::Materials));
                // O glTF já entra remapeado desde o início (a cena é a mesma da captura 2): a
                // captura mostra no painel o `Rock` derivado do `rock_a`, com o albedo do glTF.
                let mut q = world.query::<(&GltfMaterialName, &MeshMaterial3d<Rock>)>();
                let rock_a =
                    q.iter(world).find(|(n, _)| n.0 == "rock_a").map(|(_, m)| m.0.id().untyped());
                if let Some(id) = rock_a {
                    world.write_message(InspectorUiCommand::SelectMaterial(id));
                }
            }
            if t == 10 {
                let report = gltf_report(world);
                shot(world, "lab_4_gltf");
                let mut s = world.resource_mut::<Script>();
                let (ok, text) = report;
                s.ok(ok, text);
                s.go(Step::F6);
            }
        }
        Step::F6 => {
            // F6: liga o detector de NaN (tecla real, pelo `KeyboardInput`).
            match t {
                1 => key(world, KeyCode::F6, Key::F6, ButtonState::Pressed),
                2 => {
                    key(world, KeyCode::F6, Key::F6, ButtonState::Released);
                    world.resource_mut::<Script>().go(Step::WaitNan);
                }
                _ => {}
            }
        }
        Step::WaitNan => {
            let n = world.get_resource::<DebugReports>().and_then(|r| r.nan.clone());
            if let Some(n) = n.filter(|n| n.count > 0) {
                if t < 10 {
                    return;
                }
                // O modo NanInf (magenta) para a captura, depois de volta ao Lit.
                world.write_message(ViewCommand::Set(ViewSelection::Prism(DebugView::NanInf)));
                let mut s = world.resource_mut::<Script>();
                s.nan_pixels = n.count;
                s.ok(
                    true,
                    format!(
                        "F6: {} fragmento(s) com NaN/Inf, o primeiro em {:?}",
                        n.count, n.first
                    ),
                );
                s.go(Step::F7);
            }
        }
        Step::F7 => match t {
            6 => shot(world, "lab_5_nan"),
            8 => {
                world.write_message(ViewCommand::Set(ViewSelection::Prism(DebugView::Lit)));
            }
            10 => key(world, KeyCode::F7, Key::F7, ButtonState::Pressed),
            11 => {
                key(world, KeyCode::F7, Key::F7, ButtonState::Released);
                world.resource_mut::<Script>().go(Step::WaitPixel);
            }
            _ => {}
        },
        Step::WaitPixel => {
            let rec = world.get_resource::<DebugReports>().and_then(|r| r.pixel.clone());
            let found = rec.as_ref().and_then(|p| {
                let r = p.visible_record()?;
                let bad: Vec<&str> = r.surface.bad_fields();
                Some((
                    p.pos,
                    r.material_name.clone(),
                    bad.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                ))
            });
            if let Some((pos, name, bad)) = found
                && !bad.is_empty()
            {
                if t < 8 {
                    return;
                }
                shot(world, "lab_6_pixel");
                let mut s = world.resource_mut::<Script>();
                s.ok(
                    name.as_deref() == Some("lava") && bad.iter().any(|b| b == "emissive"),
                    format!("F7: pixel {pos:?}, material {name:?}, NaN/Inf no Surface: {bad:?}"),
                );
                s.go(Step::Fix);
            }
        }
        Step::Fix => {
            // Desliga a variante `broken` da lava pelo checkbox do painel Materials.
            let id = world.resource::<Lab>().lava.id().untyped();
            if t == 1 {
                world.write_message(InspectorUiCommand::SelectMaterial(id));
                world.write_message(InspectorUiCommand::Show(Panel::Materials));
                return;
            }
            let mut q = world.query::<(Entity, &ParamWidget)>();
            let checkbox = q
                .iter(world)
                .find(|(_, w)| w.material == id && w.name == "broken" && w.part == Part::Whole)
                .map(|(e, _)| e);
            if let Some(e) = checkbox {
                world.trigger(ValueChange { source: e, value: false, is_final: true });
                world.resource_mut::<Script>().go(Step::WaitFixed);
            }
        }
        Step::WaitFixed => {
            let n = world.get_resource::<DebugReports>().and_then(|r| r.nan.clone());
            if let Some(n) = n
                && n.count == 0
                && t > 10
            {
                shot(world, "lab_7_fixed");
                let mut s = world.resource_mut::<Script>();
                let before = s.nan_pixels;
                s.ok(true, format!("variante broken desligada: detector {before} → 0"));
                s.go(Step::Done);
            }
        }
        Step::Done => {
            let s = world.resource::<Script>();
            let (ok, text) = verdict(s);
            if t == 1 {
                // A cópia do roteiro sai (o arquivo versionado nunca foi tocado).
                let _ = std::fs::remove_file(assets_dir().join(ROCK_CHECK_FILE));
            }
            world.resource_mut::<ExampleCheck>().set(ok, text);
            return;
        }
    }
    let (_, text) = verdict(world.resource::<Script>());
    world
        .resource_mut::<ExampleCheck>()
        .set(false, format!("roteiro em andamento ({step:?}): {text}"));
}

fn verdict(s: &Script) -> (bool, String) {
    let ok = s.step == Step::Done && s.failures.is_empty() && !s.notes.is_empty();
    let mut text = s.notes.join("; ");
    if !s.failures.is_empty() {
        text.push_str(&format!(" | FALHAS: {}", s.failures.join("; ")));
    }
    (ok, text)
}

/// A rocha, a lava e o glTF (3 entidades, 2 remapeadas) carregados.
fn loaded(world: &mut World) -> bool {
    let lab = world.resource::<Lab>();
    let (rock, lava) = (lab.rock.id(), lab.lava.id());
    if world.resource::<Assets<Rock>>().get(rock).is_none()
        || world.resource::<Assets<DynamicSurfaceMaterial>>().get(lava).is_none()
    {
        return false;
    }
    let total = world.query::<&GltfMaterialName>().iter(world).count();
    let remapped = world.query::<&GltfRemapped>().iter(world).count();
    total == 3 && remapped == 2
}

fn open_inspector(world: &mut World) {
    let id = world.resource::<Lab>().rock.id().untyped();
    world.write_message(InspectorUiCommand::Open(true));
    world.write_message(InspectorUiCommand::SelectMaterial(id));
    world.write_message(InspectorUiCommand::Show(Panel::Materials));
}

/// `(nome do material do glTF, remapeamento, Rock, ainda com o StandardMaterial)`.
type GltfRow = (String, Option<GltfRemapped>, Option<Handle<Rock>>, bool);

/// Confere o remapeamento: `rock_a`/`rock_b` → `Rock` com o albedo = a textura base do glTF;
/// `grass` → o `StandardMaterial` do glTF.
fn gltf_report(world: &mut World) -> (bool, String) {
    let mut q = world.query::<(
        &GltfMaterialName,
        Option<&GltfRemapped>,
        Option<&MeshMaterial3d<Rock>>,
        Has<MeshMaterial3d<StandardMaterial>>,
    )>();
    let rows: Vec<GltfRow> = q
        .iter(world)
        .map(|(n, r, rock, std)| (n.0.clone(), r.cloned(), rock.map(|m| m.0.clone()), std))
        .collect();
    let mut ok = rows.len() == 3;
    let mut parts = Vec::new();
    for (name, remapped, rock, std) in rows {
        if name.starts_with("rock") {
            let (Some(r), Some(h)) = (remapped, rock) else {
                ok = false;
                parts.push(format!("{name}: não remapeado"));
                continue;
            };
            let albedo = world.resource::<Assets<Rock>>().get(&h).and_then(|m| m.albedo.clone());
            let base = world
                .resource::<Assets<StandardMaterial>>()
                .get(&r.std)
                .and_then(|m| m.base_color_texture.clone());
            let same = albedo.is_some()
                && albedo.as_ref().map(Handle::id) == base.as_ref().map(Handle::id);
            let file = albedo
                .as_ref()
                .and_then(|a| world.resource::<AssetServer>().get_path(a.id()))
                .map(|p| p.to_string())
                .unwrap_or_default();
            ok &= same && !std;
            parts.push(format!("{name} → Rock (albedo = textura base do glTF {file}: {same})"));
        } else {
            ok &= remapped.is_none() && std;
            parts.push(format!("{name} → StandardMaterial"));
        }
    }
    parts.sort();
    (ok, format!("glTF: {}", parts.join(", ")))
}
