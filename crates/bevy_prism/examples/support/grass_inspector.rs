//! Roteiro do inspector no `grass` (prism-sjr.14, prism-sjr.15; `docs/phase-4-design.md` §6.3):
//! com `--features inspector` e `PRISM_INSPECTOR_CHECK=1`, depois das capturas da verificação
//! normal, abre os seis painéis e confere que foram populados, move um slider **real** (um
//! `ValueChange` no slider R da cor `tip` da grama) e confere que os pixels mudam, navega a tabela
//! das 1M lâminas (só as linhas visíveis são lidas), seleciona um pixel sobre a grama no inspetor
//! de pixel e, com o inspector fechado, salva um `grass.wesl` inválido: o overlay mostra o aviso
//! com arquivo:linha, a grama continua visível (portão) e o app não fecha.
//!
//! `PRISM_INSPECTOR_SHOTS=<pasta>` grava um PNG de cada painel (da imagem de apresentação, que
//! tem a cena e a UI; funciona com a tela bloqueada).

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::ui_widgets::ValueChange;
use bevy_prism::debug::DebugReports;
use bevy_prism::example::{ExampleCaptureCamera, ExampleCaptures};
use bevy_prism::inspector::overlay::{ErrorToast, OverlayState};
use bevy_prism::inspector::panels::materials::{ParamWidget, Part};
use bevy_prism::inspector::widgets::virtual_table;
use bevy_prism::inspector::widgets::{TableCell, VirtualTable};
use bevy_prism::inspector::{InspectorUi, InspectorUiCommand, Panel};
use bevy_prism::inspector_core::{InspectorCommand, InspectorModel, PipelineStatus};
use bevy_prism::shader::ShaderGate;

/// Primeiro frame do roteiro (depois das capturas de `verify`).
pub const START: u32 = 240;

/// Resultado do roteiro.
#[derive(Resource, Default, Debug)]
pub struct InspectorScript {
    pub enabled: bool,
    pub notes: Vec<String>,
    pub failures: Vec<String>,
    pub done: bool,
    baseline_ms: Vec<f32>,
    scroll_ms: Vec<f32>,
}

impl InspectorScript {
    pub fn from_env() -> Self {
        Self {
            enabled: std::env::var("PRISM_INSPECTOR_CHECK").is_ok_and(|v| v == "1"),
            ..default()
        }
    }

    fn ok(&mut self, cond: bool, what: impl Into<String>) {
        let w = what.into();
        if cond {
            self.notes.push(w);
        } else {
            self.failures.push(w);
        }
    }

    /// `(passou, texto)` para o `ExampleCheck`.
    pub fn verdict(&self) -> (bool, String) {
        if !self.done {
            return (false, "roteiro do inspector não terminou".into());
        }
        let ok = self.failures.is_empty();
        let mut s = format!("inspector: {}", self.notes.join("; "));
        if !ok {
            s.push_str(&format!(" | FALHAS: {}", self.failures.join("; ")));
        }
        (ok, s)
    }
}

/// O que o roteiro precisa do exemplo.
pub struct GrassRefs {
    pub blades: AssetId<bevy::render::storage::ShaderBuffer>,
}

fn shot(commands: &mut Commands, caps: &ExampleCaptures, name: &str) {
    let (Ok(dir), Some(present)) = (std::env::var("PRISM_INSPECTOR_SHOTS"), caps.presentation())
    else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    commands.spawn(Screenshot::image(present.clone())).observe(save_to_disk(path));
}

/// Linhas da lista do painel `p` com algum texto.
fn filled_rows(world: &mut World, p: Panel) -> usize {
    let Some(list) = world.resource::<InspectorUi>().list(p) else { return 0 };
    let mut q = world.query::<(&TableCell, &Text)>();
    let mut slots: Vec<usize> = q
        .iter(world)
        .filter(|(c, t)| c.table == list && !t.0.is_empty())
        .map(|(c, _)| c.slot)
        .collect();
    slots.sort_unstable();
    slots.dedup();
    slots.len()
}

/// O roteiro (sistema exclusivo, `Update`, depois do `verify`).
pub fn run(world: &mut World, frame: u32, refs: &GrassRefs) {
    if !world.resource::<InspectorScript>().enabled || world.resource::<InspectorScript>().done {
        return;
    }
    let dt = world.resource::<Time<Real>>().delta_secs() * 1000.0;
    let f = frame.saturating_sub(START);
    if frame < START {
        return;
    }
    match f {
        0 => {
            world.write_message(InspectorUiCommand::Open(true));
        }
        5 => {
            let grass = world
                .resource::<InspectorModel>()
                .materials
                .iter()
                .find(|m| m.type_name.ends_with("Grass"))
                .map(|m| m.id);
            if let Some(id) = grass {
                world.write_message(InspectorUiCommand::SelectMaterial(id));
            }
            world.write_message(InspectorUiCommand::Show(Panel::Materials));
        }
        20 => {
            let n = world.resource::<InspectorModel>().materials.len();
            let rows = filled_rows(world, Panel::Materials);
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "materials")
            });
            world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
                let mut cmd = w.commands();
                caps.request(&mut cmd, "insp_before");
            });
            // prism-0cz.26: os passes do `Grass` (caminho instanciado) com estado.
            let passes: Vec<(String, PipelineStatus)> = world
                .resource::<InspectorModel>()
                .materials
                .iter()
                .find(|m| m.type_name.ends_with("Grass"))
                .map(|m| m.pipelines.iter().map(|p| (p.label.clone(), p.state.clone())).collect())
                .unwrap_or_default();
            let main_ok = passes
                .iter()
                .any(|(l, st)| l.ends_with("_instanced_main") && *st == PipelineStatus::Ok);
            let all_ok = passes.iter().all(|(_, st)| *st == PipelineStatus::Ok);
            let labels: Vec<&str> = passes.iter().map(|(l, _)| l.as_str()).collect();
            let mut s = world.resource_mut::<InspectorScript>();
            s.ok(n >= 2 && rows >= 2, format!("Materials: {n} materiais, {rows} linhas"));
            s.ok(
                main_ok && all_ok,
                format!("Materials: passes do Grass {labels:?} (todos Ok: {all_ok})"),
            );
        }
        26 => {
            world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
                let mut cmd = w.commands();
                caps.request(&mut cmd, "insp_before2");
            });
        }
        30 => {
            // Um `ValueChange` real no slider R da cor `tip` da grama.
            let mut q = world.query::<(Entity, &ParamWidget)>();
            let slider = q
                .iter(world)
                .find(|(_, w)| w.name == "tip" && w.part == Part::Channel(0))
                .map(|(e, _)| e);
            match slider {
                Some(e) => {
                    world.trigger(ValueChange { source: e, value: 1.0f32, is_final: true });
                }
                None => world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("slider `tip.R` não encontrado no painel Materials".into()),
            }
        }
        45 => world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
            let mut cmd = w.commands();
            caps.request(&mut cmd, "insp_after");
        }),
        50 => {
            // Devolve o R da ponta ao valor de antes (o mesmo slider, outro `ValueChange`).
            let mut q = world.query::<(Entity, &ParamWidget)>();
            let slider = q
                .iter(world)
                .find(|(_, w)| w.name == "tip" && w.part == Part::Channel(0))
                .map(|(e, _)| e);
            if let Some(e) = slider {
                world.trigger(ValueChange { source: e, value: 0.16f32, is_final: true });
            }
        }
        55 => {
            world.write_message(InspectorUiCommand::Show(Panel::Compute));
        }
        70 => {
            let m = world.resource::<InspectorModel>();
            let timed = m.jobs.iter().filter(|j| j.gpu_ms.is_some()).count();
            let n = m.jobs.len();
            let rows = filled_rows(world, Panel::Compute);
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "compute")
            });
            world.resource_mut::<InspectorScript>().ok(
                n >= 2 && timed >= 2 && rows >= 2,
                format!("Compute: {n} jobs, {timed} com tempo de GPU"),
            );
            world.write_message(InspectorUiCommand::SelectBuffer(refs.blades));
            world.write_message(InspectorUiCommand::Show(Panel::Buffers));
        }
        71..=99 => world.resource_mut::<InspectorScript>().baseline_ms.push(dt),
        100 => {
            let m = world.resource::<InspectorModel>();
            let b = m.buffers.iter().find(|b| b.id == refs.blades);
            let len = b.map_or(0, |b| b.len);
            let read =
                b.and_then(|b| b.view.as_ref()).and_then(|v| v.bytes.as_ref()).map_or(0, Vec::len);
            let fields = b.map_or(0, |b| b.fields.len());
            // A tabela do buffer (não a lista) com células preenchidas.
            let mut q = world.query::<(Entity, &VirtualTable)>();
            let table = q.iter(world).find(|(_, t)| t.rows == len && len > 0).map(|(e, _)| e);
            let cells = table.map_or(0, |t| {
                let mut q = world.query::<(&TableCell, &Text)>();
                q.iter(world).filter(|(c, x)| c.table == t && !x.0.is_empty()).count()
            });
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "buffers")
            });
            let mut s = world.resource_mut::<InspectorScript>();
            s.ok(
                len >= 1_000_000 && fields >= 6 && read > 0 && cells > 0,
                format!(
                    "Buffers: {len} lâminas, {fields} campos, {cells} células, {read} bytes lidos"
                ),
            );
            if let Some(t) = table {
                world.insert_resource(ScrollTable(t));
            }
        }
        101..=160 => {
            // Navega a tabela de 1M linhas (uma posição nova por frame).
            if let Some(t) = world.get_resource::<ScrollTable>().map(|t| t.0) {
                let pos = (u64::from(f) * 7_919_993) % 999_000;
                virtual_table::scroll_to(world, t, pos);
            }
            world.resource_mut::<InspectorScript>().scroll_ms.push(dt);
        }
        161 => {
            let s = world.resource::<InspectorScript>();
            let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
            let (b, sc) = (mean(&s.baseline_ms), mean(&s.scroll_ms));
            let note = format!("tabela de 1M: {sc:.2} ms/frame rolando vs {b:.2} ms parada");
            let ok = sc <= b * 1.5 + 2.0;
            world.resource_mut::<InspectorScript>().ok(ok, note);
            world.write_message(InspectorUiCommand::Show(Panel::Textures));
        }
        165 => {
            // A escolha padrão não cai num atlas de fonte (quase todo transparente: no
            // visualizador só o xadrez e glifos num canto). Depois o roteiro escolhe a imagem
            // offscreen da cena, para a captura mostrar uma textura com conteúdo.
            let model = world.resource::<InspectorModel>();
            let atlases = model.textures.iter().filter(|t| t.font_atlas).count();
            let chosen = world.resource::<InspectorUi>().texture;
            let default_atlas = chosen
                .and_then(|id| model.textures.iter().find(|t| t.id == id))
                .is_some_and(|t| t.font_atlas);
            world.resource_mut::<InspectorScript>().ok(
                atlases >= 1 && chosen.is_some() && !default_atlas,
                format!("Textures: {atlases} atlas de fonte marcados, padrão fora deles"),
            );
            let scene = world.resource::<ExampleCaptures>().offscreen_image().map(Handle::id);
            if let Some(id) = scene {
                world.write_message(InspectorUiCommand::SelectTexture(id));
            }
        }
        175 => {
            let n = world.resource::<InspectorModel>().textures.len();
            let rows = filled_rows(world, Panel::Textures);
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "textures")
            });
            world
                .resource_mut::<InspectorScript>()
                .ok(n >= 1 && rows >= 1, format!("Textures: {n} texturas"));
            world.write_message(InspectorUiCommand::Show(Panel::Graph));
        }
        190 => {
            let g = world.resource::<InspectorModel>().graph.clone();
            let cull = g.nodes.iter().any(|n| n.name.starts_with("cull_grass"));
            let mat = g.nodes.iter().any(|n| n.kind == "consumer" && n.name.contains("grass"));
            let names: Vec<String> = g.nodes.iter().map(|n| n.name.clone()).collect();
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "graph")
            });
            world
                .resource_mut::<InspectorScript>()
                .ok(cull && mat, format!("Graph: {} nós ({})", names.len(), names.join(", ")));
            world.write_message(InspectorUiCommand::Show(Panel::Errors));
        }
        205 => {
            let n = world.resource::<InspectorModel>().errors.len();
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "errors")
            });
            world.resource_mut::<InspectorScript>().ok(n == 0, format!("Errors: {n} erros"));
            // Inspetor de pixel sobre a grama (primeiro plano).
            let cam = {
                let mut q = world.query_filtered::<(Entity, &Camera), With<ExampleCaptureCamera>>();
                q.iter(world).next().map(|(e, c)| (e, c.physical_target_size()))
            };
            if let Some((camera, Some(size))) = cam {
                let pos = UVec2::new(size.x / 2, size.y * 85 / 100);
                world.write_message(InspectorCommand::SelectPixel { camera, pos });
            }
        }
        206..=250 => {
            let rec = world.get_resource::<DebugReports>().and_then(|r| r.pixel.clone());
            if let Some(p) = rec
                && let Some(r) = p.visible_record()
                && r.material_name.as_deref() == Some("grass")
                && !world.resource::<InspectorScript>().notes.iter().any(|n| n.starts_with("pixel"))
            {
                let note = format!(
                    "pixel {:?}: {} fragmento(s), grama instância {}",
                    p.pos, p.fragments, r.input.instance_index
                );
                world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                    shot(&mut w.commands(), &caps, "pixel")
                });
                world.resource_mut::<InspectorScript>().notes.push(note);
            }
        }
        251 => {
            if !world.resource::<InspectorScript>().notes.iter().any(|n| n.starts_with("pixel")) {
                world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("SelectPixel sem registro da grama".into());
            }
            world.write_message(InspectorCommand::ClearSelection);
            // Fecha o inspector: o overlay de erros só aparece com ele fechado.
            world.write_message(InspectorUiCommand::Open(false));
            world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
                let mut cmd = w.commands();
                caps.request(&mut cmd, "wesl_before");
            });
        }
        260 => {
            // Um `.wesl` inválido "salvo" (o mesmo `AssetEvent::Modified` do watcher).
            let h: Handle<Shader> = world.resource::<AssetServer>().load("materials/grass.wesl");
            let mut shaders = world.resource_mut::<Assets<Shader>>();
            let src = shaders.get(&h).map(|s| s.source.as_str().to_string());
            match src {
                Some(src) if src.contains("fn surface") => {
                    let bad =
                        src.replacen("fn surface", "fn surface_quebrada_por_teste", 1).replacen(
                            "var s = default_surface();",
                            "var s = default_surface();\n    s.roughness = rugosidade_inexistente;",
                            1,
                        );
                    let _ = shaders.insert(&h, Shader::from_wesl(bad, "materials/grass.wesl"));
                }
                _ => world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("grass.wesl sem `fn surface`".into()),
            }
            world.insert_resource(BrokenWesl(h));
        }
        275 => {
            let toasts: Vec<String> = {
                let shown = world.resource::<OverlayState>().shown();
                let log = world.resource::<bevy_prism::inspector_core::ErrorLog>();
                shown
                    .iter()
                    .filter_map(|i| log.entries().get(*i))
                    .map(|e| format!("{} · {}", e.owner, e.location().unwrap_or_default()))
                    .collect()
            };
            let n_toasts = world.query::<&ErrorToast>().iter(world).count();
            let rejected = world.resource::<ShaderGate>().stats().rejected;
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "error_overlay")
            });
            world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
                let mut cmd = w.commands();
                caps.request(&mut cmd, "wesl_after");
            });
            let ok =
                n_toasts >= 1 && toasts.iter().any(|t| t.contains("grass.wesl:")) && rejected >= 1;
            world.resource_mut::<InspectorScript>().ok(
                ok,
                format!("overlay: {n_toasts} aviso(s) {toasts:?}, portão rejeitou {rejected}"),
            );
        }
        300..=360
            if {
                let c = world.resource::<ExampleCaptures>();
                (c.get("wesl_after").is_some() && c.get("insp_after").is_some()) || f == 360
            } =>
        {
            // Fonte boa de volta (o que o portão já guardou; reenvia para limpar o estado).
            let caps = world.resource::<ExampleCaptures>();
            let pix =
                match (caps.get("insp_before"), caps.get("insp_before2"), caps.get("insp_after")) {
                    (Some(a), Some(a2), Some(b)) => {
                        Some((super::lower_half_diff(a, b), super::lower_half_diff(a, a2)))
                    }
                    _ => None,
                };
            let vis = match (caps.get("wesl_before"), caps.get("wesl_after")) {
                (Some(a), Some(b)) => {
                    Some((super::lower_half_diff(a, b), super::lower_half_luma(b)))
                }
                _ => None,
            };
            let mut s = world.resource_mut::<InspectorScript>();
            match pix {
                Some((d, ctl)) => s.ok(
                    d > 4.0 * ctl.max(1e-4) && d > 0.002,
                    format!("slider tip.R muda os pixels {d:.4} (controle {ctl:.5})"),
                ),
                None => s.failures.push("capturas do slider não chegaram".into()),
            }
            match vis {
                Some((d, luma)) => s.ok(
                    d < 0.01 && luma > 0.01,
                    format!("grama com .wesl inválido: muda {d:.5}, luma {luma:.3}"),
                ),
                None => s.failures.push("capturas do .wesl inválido não chegaram".into()),
            }
            s.done = true;
        }
        _ => {}
    }
    world.flush();
}

/// A tabela do buffer das lâminas (para rolar).
#[derive(Resource)]
struct ScrollTable(Entity);

/// O shader quebrado de propósito.
#[derive(Resource)]
struct BrokenWesl(#[allow(dead_code)] Handle<Shader>);
