//! Inspector script in `grass` (prism-sjr.14, prism-sjr.15; `docs/phase-4-design.md` §6.3):
//! with `--features inspector` and `PRISM_INSPECTOR_CHECK=1`, after the normal check's captures,
//! opens the six panels and checks they were populated, edits a **real** control (a `ColorChange`
//! on the `ColorField` of the grass `tip` color, the message the field sends) and checks that the
//! pixels change, scrolls the table
//! of the 1M blades (only the visible rows are read), selects a pixel on the grass in the pixel
//! inspector and, with the inspector closed, saves an invalid `grass.wesl`: the overlay shows the
//! warning with file:line, the grass stays visible (gate) and the app does not close.
//!
//! `PRISM_INSPECTOR_SHOTS=<folder>` saves a PNG of each panel (from the presentation image, which
//! has the scene and the UI; works with the screen locked).

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy_prism::debug::DebugReports;
use bevy_prism::example::{ExampleCaptureCamera, ExampleCaptures};
use bevy_prism::inspector::panels::materials::{Part, param_widget};
use bevy_prism::inspector::widgets::ColorChange;
use bevy_prism::inspector::widgets::kit::Toasts;
use bevy_prism::inspector::widgets::virtual_table;
use bevy_prism::inspector::widgets::{TableCell, VirtualTable};
use bevy_prism::inspector::{InspectorUi, InspectorUiCommand, Panel};
use bevy_prism::inspector_core::{InspectorCommand, InspectorModel, PipelineStatus};
use bevy_prism::shader::ShaderGate;

/// First frame of the script (after `verify`'s captures).
pub const START: u32 = 240;

/// The shell phase (U3): keys, the palette, a real pointer on the splitter, ten commands, the
/// pictures of the shell. It runs from this frame of the script (the inspector is open and the
/// panels are checked) and the script's later frames are shifted by its length.
#[path = "shell_check.rs"]
mod shell_check;
const SHELL_START: u32 = 251;

/// The script's result.
#[derive(Resource, Default, Debug)]
pub struct InspectorScript {
    pub enabled: bool,
    pub notes: Vec<String>,
    pub failures: Vec<String>,
    pub done: bool,
    baseline_ms: Vec<f32>,
    scroll_ms: Vec<f32>,
    /// The grass `tip` color before the script edits it.
    tip_before: Option<LinearRgba>,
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

    /// `(passed, text)` for the `ExampleCheck`.
    pub fn verdict(&self) -> (bool, String) {
        if !self.done {
            return (false, "inspector script did not finish".into());
        }
        let ok = self.failures.is_empty();
        let mut s = format!("inspector: {}", self.notes.join("; "));
        if !ok {
            s.push_str(&format!(" | FAILURES: {}", self.failures.join("; ")));
        }
        (ok, s)
    }
}

/// What the script needs from the example.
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

/// Rows of panel `p`'s list with some text.
fn filled_rows(world: &mut World, p: Panel) -> usize {
    let Some(list) = world.resource::<InspectorUi>().list(p) else { return 0 };
    // The Materials and Particles lists are filterable item lists (U4), the others tables.
    if let Some(l) = world.get::<bevy_prism::inspector::widgets::kit::ItemList>(list) {
        return l.shown().iter().flatten().count();
    }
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

/// The grass material's asset.
fn grass_id(world: &World) -> Option<bevy::asset::UntypedAssetId> {
    world
        .resource::<InspectorModel>()
        .materials
        .iter()
        .find(|m| m.type_name.ends_with("Grass"))
        .map(|m| m.id)
}

/// The grass `tip` color in the model.
fn model_tip(world: &World, id: bevy::asset::UntypedAssetId) -> Option<LinearRgba> {
    world
        .resource::<InspectorModel>()
        .materials
        .iter()
        .find(|m| m.id == id)
        .and_then(|m| m.field("tip"))
        .and_then(|p| match p.value {
            bevy_prism::material::fields::MatValue::Color(c) => Some(c),
            _ => None,
        })
}

/// The script (exclusive system, `Update`, after `verify`).
pub fn run(world: &mut World, frame: u32, refs: &GrassRefs) {
    if !world.resource::<InspectorScript>().enabled || world.resource::<InspectorScript>().done {
        return;
    }
    let dt = world.resource::<Time<Real>>().delta_secs() * 1000.0;
    let f = frame.saturating_sub(START);
    if frame < START {
        return;
    }
    if (SHELL_START..SHELL_START + shell_check::len()).contains(&f) {
        shell_check::run(world, f - SHELL_START);
        world.flush();
        return;
    }
    let f = if f >= SHELL_START + shell_check::len() { f - shell_check::len() } else { f };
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
            // prism-0cz.26: the passes of `Grass` (instanced path) with their status.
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
            s.ok(n >= 2 && rows >= 2, format!("Materials: {n} materials, {rows} rows"));
            s.ok(
                main_ok && all_ok,
                format!("Materials: Grass passes {labels:?} (all Ok: {all_ok})"),
            );
        }
        26 => {
            world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
                let mut cmd = w.commands();
                caps.request(&mut cmd, "insp_before2");
            });
        }
        25 => {
            // The categories of the grass material are closed until asked for: this opens them
            // (`param_widget` answers `None` once and asks the panel to open every category).
            let id = grass_id(world);
            if let Some(id) = id {
                let _ = param_widget(world, id, "tip", Part::Whole);
            }
        }
        30 => {
            // A real `ColorChange` on the color field of the grass `tip` color: R goes to 1.
            let id = grass_id(world);
            let field = id.and_then(|id| param_widget(world, id, "tip", Part::Whole));
            let before = id.and_then(|id| model_tip(world, id));
            match (field, before) {
                (Some(e), Some(c)) => {
                    world.resource_mut::<InspectorScript>().tip_before = Some(c);
                    world.trigger(ColorChange {
                        entity: e,
                        value: LinearRgba { red: 1.0, ..c },
                        is_final: true,
                    });
                }
                _ => world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("color field `tip` not found in the Materials panel".into()),
            }
        }
        45 => world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
            let mut cmd = w.commands();
            caps.request(&mut cmd, "insp_after");
        }),
        50 => {
            // Returns the tip to its previous color (the same field, another `ColorChange`).
            let id = grass_id(world);
            let field = id.and_then(|id| param_widget(world, id, "tip", Part::Whole));
            let before = world.resource::<InspectorScript>().tip_before;
            if let (Some(e), Some(c)) = (field, before) {
                world.trigger(ColorChange { entity: e, value: c, is_final: true });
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
                format!("Compute: {n} jobs, {timed} with GPU time"),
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
            // The buffer's table (not the list) with filled cells.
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
                format!("Buffers: {len} blades, {fields} fields, {cells} cells, {read} bytes read"),
            );
            if let Some(t) = table {
                world.insert_resource(ScrollTable(t));
            }
        }
        101..=160 => {
            // Scrolls the 1M-row table (a new position every frame).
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
            let note = format!("1M table: {sc:.2} ms/frame scrolling vs {b:.2} ms still");
            let ok = sc <= b * 1.5 + 2.0;
            world.resource_mut::<InspectorScript>().ok(ok, note);
            world.write_message(InspectorUiCommand::Show(Panel::Textures));
        }
        165 => {
            // The default choice does not land on a font atlas (almost all transparent: in the
            // viewer only the checkerboard and glyphs in a corner). Then the script picks the
            // scene's offscreen image, so the capture shows a texture with content.
            let model = world.resource::<InspectorModel>();
            let atlases = model.textures.iter().filter(|t| t.font_atlas).count();
            let chosen = world.resource::<InspectorUi>().texture;
            let default_atlas = chosen
                .and_then(|id| model.textures.iter().find(|t| t.id == id))
                .is_some_and(|t| t.font_atlas);
            world.resource_mut::<InspectorScript>().ok(
                atlases >= 1 && chosen.is_some() && !default_atlas,
                format!("Textures: {atlases} font atlases flagged, default outside them"),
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
                .ok(n >= 1 && rows >= 1, format!("Textures: {n} textures"));
            // prism-0cz.24: the scene's offscreen image is a render target with no CPU copy: its
            // texel comes from a one-texel GPU readback (a pixel of the grass, near the bottom).
            let scene = world.resource::<ExampleCaptures>().offscreen_image().map(Handle::id);
            if let Some(image) = scene {
                let size = world.resource::<Assets<Image>>().get(image).map(|i| i.size());
                if let Some(size) = size {
                    world.write_message(InspectorCommand::ReadTexel {
                        image,
                        pos: UVec2::new(size.x / 2, size.y * 85 / 100),
                        mip: 0,
                        layer: 0,
                    });
                }
            }
        }
        181 => {
            let t = world.resource::<bevy_prism::inspector_core::InspectorState>().texel().cloned();
            let (ok, text) = match &t {
                Some(t) => (
                    t.source == bevy_prism::inspector_core::TexelSource::Gpu
                        && t.value.is_some_and(|c| c.red + c.green + c.blue > 0.0),
                    format!("Textures: render target texel {}", t.describe()),
                ),
                None => (false, "Textures: no texel readout for the render target".into()),
            };
            world.resource_mut::<InspectorScript>().ok(ok, text);
            // A 3D texture (Bevy's tonemapping LUT): the volume viewer, one slice at a time.
            let lut = world
                .resource::<InspectorModel>()
                .textures
                .iter()
                .find(|t| t.view == bevy_prism::inspector_core::ViewDimension::D3)
                .map(|t| t.id);
            match lut {
                Some(id) => {
                    world.write_message(InspectorUiCommand::SelectTexture(id));
                }
                None => world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("Textures: no 3D texture in the list".into()),
            }
        }
        185 => {
            let kinds: Vec<_> = {
                // The viewer, not the magnified neighborhood of the pixel context beside it.
                let mut q = world.query_filtered::<
                    &bevy_prism::inspector::widgets::TextureView,
                    Without<bevy_prism::inspector::panels::textures::ContextViewer>,
                >();
                q.iter(world).map(|v| v.kind).collect()
            };
            world.resource_mut::<InspectorScript>().ok(
                kinds == [bevy_prism::inspector::widgets::ViewKind::Volume],
                format!("Textures: 3D texture drawn with {kinds:?}"),
            );
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "textures_3d")
            });
            let id = world.resource::<InspectorUi>().texture;
            if let Some(image) = id {
                world.write_message(InspectorCommand::ReadTexel {
                    image,
                    pos: UVec2::new(3, 3),
                    mip: 0,
                    layer: 2,
                });
            }
        }
        189 => {
            let t = world.resource::<bevy_prism::inspector_core::InspectorState>().texel().cloned();
            let (ok, text) = match &t {
                Some(t) => (
                    t.layer == 2 && t.value.is_some() && t.describe().contains("layer 2"),
                    format!("Textures: 3D slice texel {}", t.describe()),
                ),
                None => (false, "Textures: no 3D texel".into()),
            };
            world.resource_mut::<InspectorScript>().ok(ok, text);
        }
        190 => {
            world.write_message(InspectorUiCommand::Show(Panel::Graph));
        }
        198 => {
            let g = world.resource::<InspectorModel>().graph.clone();
            let cull = g.nodes.iter().any(|n| n.name.starts_with("cull_grass"));
            let mat = g.nodes.iter().any(|n| n.kind == "consumer" && n.name.contains("grass"));
            let names: Vec<String> = g.nodes.iter().map(|n| n.name.clone()).collect();
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "graph")
            });
            world
                .resource_mut::<InspectorScript>()
                .ok(cull && mat, format!("Graph: {} nodes ({})", names.len(), names.join(", ")));
            // U9: the graph is drawn by the node canvas in read-only mode: a box per node, a wire
            // per edge, at a readable zoom with the first nodes in view (the page frames it when it opens).
            let canvas = {
                let mut q = world.query::<&bevy_prism::inspector::widgets::NodeCanvas>();
                q.iter(world).find(|c| c.read_only).map(|c| {
                    let r = bevy_prism::inspector::widgets::node_canvas::geom::bounds_of(
                        c.boxes.iter(),
                        false,
                    );
                    let view = bevy_prism::inspector::widgets::node_canvas::geom::visible(
                        c.size, c.zoom, c.offset,
                    );
                    (
                        c.boxes.len(),
                        c.wire_list.len(),
                        c.size,
                        // Readable (text at 11 px or more) and starting in view: the whole graph
                        // when it fits, else its first nodes (the rest is a pan away).
                        c.zoom >= 0.89
                            && r.is_some_and(|r| {
                                r.min.x >= view.min.x - 0.5 && r.min.y >= view.min.y - 0.5
                            }),
                    )
                })
            };
            let text = format!(
                "Dependencies canvas: {canvas:?} (boxes, wires, size, readable) for {} nodes and {} edges",
                g.nodes.len(),
                g.edges.len()
            );
            world.resource_mut::<InspectorScript>().ok(
                canvas.is_some_and(|(b, w, size, fits)| {
                    b == g.nodes.len() && w == g.edges.len() && size.x > 100.0 && fits
                }),
                text,
            );
            world.write_message(InspectorUiCommand::Show(Panel::Errors));
        }
        205 => {
            let n = world.resource::<InspectorModel>().errors.len();
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "errors")
            });
            world.resource_mut::<InspectorScript>().ok(n == 0, format!("Errors: {n} errors"));
            // Pixel inspector on the grass (foreground).
            // The click the scene gets: selects the pixel and opens the pixel card (U10).
            shell_check::click_scene_pixel(world, 0.5, 0.85);
        }
        206..=250 => {
            let rec = world.get_resource::<DebugReports>().and_then(|r| r.pixel.clone());
            if let Some(p) = rec
                && let Some(r) = p.visible_record()
                && r.material_name.as_deref() == Some("grass")
                && !world.resource::<InspectorScript>().notes.iter().any(|n| n.starts_with("pixel"))
            {
                let note = format!(
                    "pixel {:?}: {} fragment(s), grass instance {}",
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
                    .push("SelectPixel without a grass record".into());
            }
            world.write_message(InspectorCommand::ClearSelection);
            // Closes the inspector: the error toasts show with it closed too.
            world.write_message(InspectorUiCommand::Open(false));
            world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
                let mut cmd = w.commands();
                caps.request(&mut cmd, "wesl_before");
            });
        }
        260 => {
            // An invalid `.wesl` "saved" (the same `AssetEvent::Modified` as the watcher's).
            let h: Handle<Shader> = world.resource::<AssetServer>().load("materials/grass.wesl");
            let mut shaders = world.resource_mut::<Assets<Shader>>();
            let src = shaders.get(&h).map(|s| s.source.as_str().to_string());
            match src {
                Some(src) if src.contains("fn surface") => {
                    let bad = src.replacen("fn surface", "fn surface_broken_by_test", 1).replacen(
                        "var s = default_surface();",
                        "var s = default_surface();\n    s.roughness = nonexistent_roughness;",
                        1,
                    );
                    let _ = shaders.insert(&h, Shader::from_wesl(bad, "materials/grass.wesl"));
                }
                _ => world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("grass.wesl without `fn surface`".into()),
            }
            world.insert_resource(BrokenWesl(h));
        }
        275 => {
            let toasts: Vec<String> = {
                let log = world.resource::<bevy_prism::inspector_core::ErrorLog>();
                log.entries()
                    .iter()
                    .map(|e| format!("{} · {}", e.owner, e.location().unwrap_or_default()))
                    .collect()
            };
            let n_toasts = world.resource::<Toasts>().visible().len();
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
                format!("overlay: {n_toasts} warning(s) {toasts:?}, gate rejected {rejected}"),
            );
        }
        300..=360
            if {
                let c = world.resource::<ExampleCaptures>();
                (c.get("wesl_after").is_some() && c.get("insp_after").is_some()) || f == 360
            } =>
        {
            // Good source back (what the gate already kept; resend to clear the state).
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
            let shell = shell_check::result(world);
            let mut s = world.resource_mut::<InspectorScript>();
            s.notes.extend(shell.0);
            s.notes.push(format!("the shell phase takes {} frames", shell_check::len()));
            s.failures.extend(shell.1);
            match pix {
                Some((d, ctl)) => s.ok(
                    d > 4.0 * ctl.max(1e-4) && d > 0.002,
                    format!("slider tip.R changes the pixels {d:.4} (control {ctl:.5})"),
                ),
                None => s.failures.push("slider captures did not arrive".into()),
            }
            match vis {
                Some((d, luma)) => s.ok(
                    d < 0.01 && luma > 0.01,
                    format!("grass with invalid .wesl: changes {d:.5}, luma {luma:.3}"),
                ),
                None => s.failures.push("invalid .wesl captures did not arrive".into()),
            }
            s.done = true;
        }
        _ => {}
    }
    world.flush();
}

/// The blades buffer's table (for scrolling).
#[derive(Resource)]
struct ScrollTable(Entity);

/// The shader broken on purpose.
#[derive(Resource)]
struct BrokenWesl(#[allow(dead_code)] Handle<Shader>);
