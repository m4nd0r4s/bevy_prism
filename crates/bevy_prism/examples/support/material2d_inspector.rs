//! Inspector script in `material2d` (prism-0cz.43): with `--features 2d,inspector` and
//! `PRISM_INSPECTOR_CHECK=1`, after the normal check's captures, opens the Materials panel and
//! checks that it lists the example's 2D materials (typed from code, typed from a `.mat.ron`, the
//! sprite and the **dynamic** banner) as 2D, selects the banner, moves a **real** slider (a
//! `ValueChange` on the R channel of its `left` color) and checks that the banner's pixels follow it.
//!
//! `PRISM_INSPECTOR_SHOTS=<folder>` saves a PNG of the panel with the banner and with the water
//! (from the presentation image, which has the scene and the UI; works with the screen locked).

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::window::PrimaryWindow;
use bevy_prism::asset::DynamicSurfaceMaterial2d;
use bevy_prism::example::{ExampleCaptureCamera, ExampleCaptures, mean_color, world_to_capture};
use bevy_prism::inspector::panels::materials::{Part, param_widget};
use bevy_prism::inspector::widgets::ColorChange;
use bevy_prism::inspector::{InspectorUi, InspectorUiCommand, Panel};
use bevy_prism::inspector_core::InspectorModel;
use bevy_prism::material::MaterialKind;

use super::{BANNER, BANNER_LEFT, BANNER_RIGHT, BANNER_SIZE, VIEW_WIDTH};

/// The script's result.
#[derive(Resource, Default, Debug)]
pub struct InspectorScript {
    pub enabled: bool,
    pub notes: Vec<String>,
    pub failures: Vec<String>,
    pub done: bool,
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

fn shot(commands: &mut Commands, caps: &ExampleCaptures, name: &str) {
    let (Ok(dir), Some(present)) = (std::env::var("PRISM_INSPECTOR_SHOTS"), caps.presentation())
    else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    commands.spawn(Screenshot::image(present.clone())).observe(save_to_disk(path));
}

/// Rows of the Materials list with some text.
fn filled_rows(world: &mut World) -> usize {
    let Some(list) = world.resource::<InspectorUi>().list(Panel::Materials) else { return 0 };
    // The list of the Materials panel is the kit's filterable `ItemList` (U4): the rows it shows.
    match world.get::<bevy_prism::inspector::widgets::kit::ItemList>(list) {
        Some(l) => l.shown().iter().flatten().count(),
        None => 0,
    }
}

/// Is there a UI text that contains `s`?
fn has_text(world: &mut World, s: &str) -> bool {
    let mut q = world.query::<&Text>();
    q.iter(world).any(|t| t.0.contains(s))
}

fn request(world: &mut World, name: &str) {
    world.resource_scope(|w, mut caps: Mut<ExampleCaptures>| {
        let mut cmd = w.commands();
        caps.request(&mut cmd, name);
    });
}

/// Mean red of the banner at gradient position `t` (0..1) in capture `name`.
fn banner_red(world: &mut World, name: &str, t: f32) -> Option<f32> {
    let (cam, gt) = {
        let mut q =
            world.query_filtered::<(&Camera, &GlobalTransform), With<ExampleCaptureCamera>>();
        let (c, g) = q.single(world).ok()?;
        (c.clone(), *g)
    };
    let window = {
        let mut q = world.query_filtered::<&Window, With<PrimaryWindow>>();
        q.single(world).ok()?.clone()
    };
    let caps = world.resource::<ExampleCaptures>();
    let img = caps.get(name)?;
    let at = Vec3::new(BANNER.x + (t - 0.5) * BANNER_SIZE.x, BANNER.y, 0.0);
    let p = world_to_capture((&cam, &gt), &window, img, at)?;
    let scale = img.width() as f32 / VIEW_WIDTH;
    Some(mean_color(img, p, 6.0 * scale).red)
}

/// The script (exclusive system, `Update`, after `verify`); `start` is its first frame.
pub fn run(world: &mut World, frame: u32, start: u32, _banner: &Handle<DynamicSurfaceMaterial2d>) {
    if !world.resource::<InspectorScript>().enabled || world.resource::<InspectorScript>().done {
        return;
    }
    if frame < start {
        return;
    }
    let banner_id = world
        .resource::<InspectorModel>()
        .materials
        .iter()
        .find(|m| m.type_name == "DynamicSurfaceMaterial2d")
        .map(|m| m.id);
    match frame - start {
        0 => {
            world.write_message(InspectorUiCommand::Open(true));
        }
        5 => {
            if let Some(id) = banner_id {
                world.write_message(InspectorUiCommand::SelectMaterial(id));
            }
            world.write_message(InspectorUiCommand::Show(Panel::Materials));
        }
        25 => {
            let m = world.resource::<InspectorModel>();
            let two_d: Vec<String> = m
                .materials
                .iter()
                .filter(|e| e.kind.is_2d())
                .map(|e| format!("{} ({})", e.name, e.kind.label()))
                .collect();
            let kinds = |k: MaterialKind| m.materials.iter().filter(|e| e.kind == k).count();
            let (meshes, sprites) = (kinds(MaterialKind::Mesh2d), kinds(MaterialKind::Sprite));
            let banner = m.materials.iter().find(|e| e.type_name == "DynamicSurfaceMaterial2d");
            let banner_ok = banner.is_some_and(|b| {
                b.dynamic && b.model.is_none() && b.path.is_some() && b.field("left").is_some()
            });
            let glass_from_file =
                m.materials.iter().find(|e| e.name == "glass2d").is_some_and(|g| {
                    g.path.as_ref().is_some_and(|p| p.to_string().ends_with("glass2d.mat.ron"))
                });
            let rows = filled_rows(world);
            let label = has_text(world, "draws as 2D");
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "materials_2d_banner")
            });
            request(world, "insp_before");
            let mut s = world.resource_mut::<InspectorScript>();
            s.ok(
                meshes >= 3 && sprites >= 1 && banner_ok && glass_from_file && rows >= 4,
                format!("Materials: 2D entries {two_d:?} ({rows} rows, glass from a file, banner dynamic)"),
            );
            s.ok(label, "Materials: the detail pane says it draws as 2D");
        }
        30 => {
            // The categories are closed until asked for: this opens them.
            if let Some(id) = banner_id {
                let _ = param_widget(world, id, "left", Part::Whole);
            }
        }
        35 => {
            // A real `ColorChange` on the color field of the banner's `left` (R 0.9 -> 0).
            let field = banner_id.and_then(|id| param_widget(world, id, "left", Part::Whole));
            let left = banner_id.and_then(|id| {
                world
                    .resource::<InspectorModel>()
                    .materials
                    .iter()
                    .find(|m| m.id == id)
                    .and_then(|m| m.field("left"))
                    .and_then(|p| match p.value {
                        bevy_prism::material::fields::MatValue::Color(c) => Some(c),
                        _ => None,
                    })
            });
            match (field, left) {
                (Some(e), Some(c)) => {
                    world.trigger(ColorChange {
                        entity: e,
                        value: LinearRgba { red: 0.0, ..c },
                        is_final: true,
                    });
                }
                _ => world
                    .resource_mut::<InspectorScript>()
                    .failures
                    .push("color field `left` not found in the Materials panel".into()),
            }
        }
        55 => request(world, "insp_after"),
        // Pixels: the gradient `mix(left, right, t)` follows the edited `left.R` (0.9 → 0): the
        // red at each end moves to what the CPU computes.
        70 => {
            let red = |left: f32, t: f32| BANNER_LEFT.with_x(left).lerp(BANNER_RIGHT, t).x;
            let (b0, a0) =
                (banner_red(world, "insp_before", 0.1), banner_red(world, "insp_after", 0.1));
            let (b1, a1) =
                (banner_red(world, "insp_before", 0.9), banner_red(world, "insp_after", 0.9));
            let near = |got: Option<f32>, want: f32| got.is_some_and(|g| (g - want).abs() < 0.03);
            let ok = near(b0, red(BANNER_LEFT.x, 0.1))
                && near(a0, red(0.0, 0.1))
                && near(b1, red(BANNER_LEFT.x, 0.9))
                && near(a1, red(0.0, 0.9));
            let text = format!(
                "color field: banner red at t = 0.1: {b0:?} -> {a0:?} (want {:.2} -> {:.2}), at t = 0.9: {b1:?} -> {a1:?} \
                 (want {:.2} -> {:.2})",
                red(BANNER_LEFT.x, 0.1),
                red(0.0, 0.1),
                red(BANNER_LEFT.x, 0.9),
                red(0.0, 0.9)
            );
            world.resource_mut::<InspectorScript>().ok(ok, text);
            // The water: a typed 2D material from code, selected in the same panel.
            let water = world
                .resource::<InspectorModel>()
                .materials
                .iter()
                .find(|m| m.name == "water2d")
                .map(|m| m.id);
            if let Some(id) = water {
                world.write_message(InspectorUiCommand::SelectMaterial(id));
            }
        }
        85 => {
            world.resource_scope(|w, caps: Mut<ExampleCaptures>| {
                shot(&mut w.commands(), &caps, "materials_2d_water")
            });
            let water = world
                .resource::<InspectorModel>()
                .materials
                .iter()
                .find(|m| m.name == "water2d")
                .is_some_and(|m| {
                    m.kind == MaterialKind::Mesh2d
                        && m.field("speed").is_some_and(|f| f.range.is_some())
                });
            world
                .resource_mut::<InspectorScript>()
                .ok(water, "Materials: Water2d (2D, from code) with its `speed` slider range");
            world.resource_mut::<InspectorScript>().done = true;
        }
        _ => {}
    }
}
