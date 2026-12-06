//! The Materials panel as it looks now (U2 fixes what U1's pictures showed): a material with a
//! slider param, a color, a vector and an enum, rendered at 1000 x 700, with the layout invariants
//! over the panel (no text clipped, no sibling overlap) and the picture the report links to.
//!
//!   cargo test -p prism_inspector --test materials_look

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use prism_asset::prelude::*;
use prism_gpu::TextureFormat;
use prism_inspector::panels::materials::ParamWidget;
use prism_inspector::testing::layout;
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_material::prelude::*;
use prism_test::{GpuTestConfig, GpuTestContext};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/look.wesl")]
struct Look {
    #[param(range = 0.0..=1.0)]
    moss_amount: f32,
    #[param(range = 0.0..=1.0)]
    roughness: f32,
    #[param]
    tint: LinearRgba,
    #[param]
    scale: Vec3,
}

const SHADER: &str = "import bevy_prism::surface::{SurfaceInput, Surface, default_surface};\n\
fn surface(in: SurfaceInput) -> Surface { return default_surface(); }\n";

fn panel(width: u32, height: u32) -> Option<(GpuTestContext, Entity, Handle<Image>)> {
    let mut gpu = GpuTestContext::with_config(GpuTestConfig {
        hot_reload: true,
        ..Default::default()
    })?;
    gpu.hot_assets()
        .expect("hot_reload")
        .write("materials/look.wesl", SHADER);
    gpu.app()
        .add_surface_material_asset::<Look>()
        .add_plugins(InspectorPlugin);
    // The handle stays alive for the whole test: a dropped handle drops the asset.
    let handle = gpu.world_mut().resource_mut::<Assets<Look>>().add(Look {
        moss_amount: 0.35,
        roughness: 0.6,
        tint: LinearRgba::new(0.5, 0.7, 0.3, 1.0),
        scale: Vec3::ONE,
    });
    let id = handle.id();
    std::mem::forget(handle);
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            width,
            height,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Open(true));
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Materials));
    gpu.world_mut()
        .write_message(InspectorUiCommand::SelectMaterial(id.untyped()));
    gpu.update_until("the params", 120, |w| {
        w.query::<&ParamWidget>()
            .iter(w)
            .filter(|p| p.name == "moss_amount")
            .count()
            >= 1
    });
    gpu.update_n(6);
    let root = gpu.world().resource::<InspectorUi>().root().unwrap();
    Some((gpu, root, target))
}

fn lines_of_params(gpu: &mut GpuTestContext) -> Vec<Entity> {
    let w = gpu.world_mut();
    let widgets: Vec<Entity> = w
        .query_filtered::<Entity, With<ParamWidget>>()
        .iter(w)
        .collect();
    // widget -> its column -> its row (the line with the label on the left).
    let mut lines: Vec<Entity> = widgets
        .into_iter()
        .filter_map(|e| {
            let col = w.get::<ChildOf>(e)?.parent();
            Some(w.get::<ChildOf>(col)?.parent())
        })
        .collect();
    lines.sort();
    lines.dedup();
    lines
}

fn problems(gpu: &mut GpuTestContext, roots: &[Entity]) -> Vec<layout::Violation> {
    roots
        .iter()
        .flat_map(|r| layout::check(gpu.world_mut(), *r, 24.0))
        .filter(|v| v.kind != layout::Kind::HitTarget)
        .collect()
}

#[test]
fn the_materials_panel_clips_no_text_and_overlaps_nothing() {
    let Some((mut gpu, root, target)) = panel(1000, 700) else {
        return;
    };
    // The list of materials (its cells used to cut `StandardMateria|l` in Inter), and every
    // param row (the label and the source under it).
    let table = {
        let w = gpu.world_mut();
        w.query_filtered::<Entity, With<prism_inspector::widgets::VirtualTable>>()
            .iter(w)
            .next()
            .expect("the list")
    };
    let mut roots = vec![table];
    roots.extend(lines_of_params(&mut gpu));
    assert!(
        roots.len() >= 5,
        "the list and four params: {}",
        roots.len()
    );
    let violations = problems(&mut gpu, &roots);
    let img = gpu.capture_target(&target);
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/prism/ui");
    let path = dir.join("materials_panel.png");
    img.save_png(&path).expect("write the picture");
    println!("SHOT {}", path.display());
    assert!(
        violations.is_empty(),
        "{} violations in the Materials panel:\n{}",
        violations.len(),
        violations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
    let _ = root;
}

/// Scrolled to the end, the last param row is wholly inside the viewport, label, second line and
/// all: nothing is cut by the edge of the scroll area (a row half hidden at the bottom of the
/// panel was the picture that looked like a clipped label).
#[test]
fn the_last_param_row_is_wholly_visible_at_the_end_of_the_scroll() {
    let Some((mut gpu, _, _)) = panel(1000, 500) else {
        return;
    };
    let area = gpu
        .world()
        .resource::<InspectorUi>()
        .scroll_area(Panel::Materials)
        .unwrap();
    // To the very end.
    gpu.world_mut()
        .get_mut::<bevy::ui::ScrollPosition>(area)
        .unwrap()
        .y = 100_000.0;
    gpu.update_n(4);
    let viewport = {
        let w = gpu.world();
        prism_inspector::testing::node_rect(w, area)
    };
    let rows = lines_of_params(&mut gpu);
    let w = gpu.world();
    let last = rows
        .iter()
        .map(|r| prism_inspector::testing::node_rect(w, *r))
        .max_by(|a, b| a.max.y.total_cmp(&b.max.y))
        .expect("rows");
    // The pipelines section is under the params: the end of the scroll is beyond the last row.
    assert!(
        last.min.y >= viewport.min.y - 0.5 && last.max.y <= viewport.max.y + 0.5,
        "the last param row {last:?} is cut by the viewport {viewport:?}"
    );
}

#[test]
fn a_primary_button_has_a_dark_label_before_anyone_touches_it() {
    use bevy::feathers::theme::InheritableThemeTextColor;
    use bevy::feathers::tokens;
    let Some((mut gpu, _, _)) = panel(1000, 700) else {
        return;
    };
    // `Save as…` (a material made in code) is the primary button of the panel.
    let w = gpu.world_mut();
    let mut q = w.query::<(
        &prism_inspector::panels::materials::SaveButton,
        &InheritableThemeTextColor,
    )>();
    let (_, color) = q.iter(w).next().expect("the save button");
    assert_eq!(color.0, tokens::BUTTON_PRIMARY_TEXT);
}

/// On the rendered pixels of the panel: the `Save as…` button is the accent with a dark label (U1's
/// picture showed light text on it).
#[test]
fn the_save_button_draws_a_dark_label_on_the_light_accent_fill() {
    let Some((mut gpu, _, target)) = panel(1000, 700) else {
        return;
    };
    let rect = {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &prism_inspector::panels::materials::SaveButton)>();
        let (e, _) = q.iter(w).next().expect("the save button");
        prism_inspector::testing::node_rect(w, e)
    };
    let img = gpu.capture_target(&target);
    let lum =
        |p: &[u8]| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
    let mut counts = std::collections::HashMap::new();
    let mut darkest = f32::MAX;
    for y in rect.min.y as u32..rect.max.y as u32 {
        for x in rect.min.x as u32..rect.max.x as u32 {
            let i = ((y * img.width + x) * 4) as usize;
            let p = &img.data[i..i + 4];
            darkest = darkest.min(lum(p));
            *counts.entry([p[0], p[1], p[2]]).or_insert(0usize) += 1;
        }
    }
    let fill = counts.into_iter().max_by_key(|(_, n)| *n).unwrap().0;
    let fill_lum = lum(&fill);
    assert!(fill_lum > 120.0, "a light fill: {fill:?}");
    assert!(
        darkest < fill_lum * 0.4,
        "a dark label on the fill: darkest {darkest}, fill {fill_lum} ({fill:?})"
    );
}
