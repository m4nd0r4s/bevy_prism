//! Modos de visualização e detector de NaN/Inf (prism-sjr.12, `docs/fase-4-design.md` §4.5).
//! Exige a feature `debug`:
//!
//!   cargo test -p prism_material --features debug --test debug_views
//!
//! - `view_mode_goldens`: um golden por modo (1–11) na cena `SpheresRow`; o modo `Lit` com a
//!   variante de debug ligada = o render sem debug, 0/255 (a variante não muda a imagem).
//! - `nan_detector_quadrant`: um quad com NaN (`sqrt` de negativo) no quadrante `u < 0,5, v < 0,5`
//!   do UV: `nan_count` = os pixels do quadrante projetado na CPU (± a borda) e = os pixels
//!   magenta do modo `NanInf`; `nan_first` = o primeiro deles (menor y, depois menor x); sem
//!   NaN, `nan_count = 0`.
//! - `debug_keys`: F5 cicla o modo, F6 liga o detector, F7 seleciona o primeiro NaN no inspetor
//!   de pixel, que mostra `roughness` como o campo com NaN.

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use prism_debug::{DebugReports, DebugSelection, DebugSettings, DebugView};
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, PreviewScene, PreviewSettings, Rgba8Image, Tolerance, prism_test,
};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/dbg.wesl")]
struct DbgMat {
    #[param]
    tint: Vec4,
    #[param]
    emissive: Vec4,
    #[param]
    normal_ts: Vec3,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    mode: u32,
}

fn material(mode: u32) -> DbgMat {
    DbgMat {
        tint: Vec4::new(0.8, 0.35, 0.1, 1.0),
        emissive: Vec4::new(0.0, 0.05, 0.1, 0.0),
        normal_ts: Vec3::new(0.25, 0.1, 0.96).normalize(),
        metallic: 0.25,
        roughness: 0.65,
        mode,
    }
}

fn set_view(gpu: &mut GpuTestContext, view: DebugView, keep: bool) {
    let mut s = gpu.world_mut().resource_mut::<DebugSettings>();
    s.view = view;
    s.keep_variant = keep;
}

#[prism_test]
fn view_mode_goldens(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let plain = gpu.render_material_preview(material(0), PreviewScene::SpheresRow);
    // Variante ligada, modo Lit: a mesma imagem.
    set_view(gpu, DebugView::Lit, true);
    let lit = gpu.render_material_preview(material(0), PreviewScene::SpheresRow);
    assert!(prism_debug::debug_state().0, "variante ligada");
    let d = gpu.assert_images_match("debug_lit_equals_plain", &plain, &lit, Tolerance::Exact);
    println!("Lit com a variante de debug vs sem: max {} / 255", d.max);
    let mut images: Vec<(DebugView, Rgba8Image)> = Vec::new();
    for view in DebugView::ALL.into_iter().skip(1) {
        set_view(gpu, view, false);
        let img = gpu.render_material_preview(material(0), PreviewScene::SpheresRow);
        gpu.assert_golden(
            &format!("debug_view_{}", view.name()),
            &img,
            Tolerance::GOLDEN_FILE,
        );
        // Cada modo muda a imagem em relação ao Lit.
        gpu.assert_images_differ(&format!("debug_view_{}_vs_lit", view.name()), &lit, &img);
        images.push((view, img));
    }
    // BaseColor: as esferas saem com a cor do material (sem luz), exata no centro da do meio.
    let base = &images[0].1;
    let px = base.pixel(128, 150);
    println!("BaseColor no centro: {px:?}");
    set_view(gpu, DebugView::Lit, false);
}

/// Quad de 2×2 de frente para a câmera, com NaN no quadrante `u < 0,5, v < 0,5` (`mode = 1`).
fn quad_transform() -> Transform {
    Transform::from_xyz(0.0, 0.8, 1.0).looking_at(Vec3::new(0.0, 2.6, 6.0), Vec3::Y)
        * Transform::from_rotation(Quat::from_rotation_y(std::f32::consts::PI))
}

fn spawn_quad(mode: u32) -> impl FnOnce(&mut World, &prism_test::PreviewAnchors) {
    move |world, _| {
        let quad = world
            .resource_mut::<Assets<Mesh>>()
            .add(Rectangle::new(2.0, 2.0));
        let h = world.resource_mut::<Assets<DbgMat>>().add(material(mode));
        world.spawn((Mesh3d(quad), MeshMaterial3d(h), quad_transform()));
    }
}

/// Pixels (centros) dentro do quadrante projetado e o comprimento da borda em pixels.
fn quadrant_on_screen(camera: &Camera, gt: &GlobalTransform) -> (u32, f32, Vec<Vec2>) {
    // `Rectangle`: posição (x, y) com uv = (x / 2 + 0,5, 0,5 - y / 2) para lado 2.
    let t = quad_transform();
    let local = |u: f32, v: f32| Vec3::new(u * 2.0 - 1.0, 1.0 - v * 2.0, 0.0);
    let corners: Vec<Vec2> = [(0.0, 0.0), (0.5, 0.0), (0.5, 0.5), (0.0, 0.5)]
        .into_iter()
        .map(|(u, v)| {
            camera
                .world_to_viewport(gt, t.transform_point(local(u, v)))
                .unwrap()
        })
        .collect();
    let inside = |p: Vec2| {
        let mut sign = 0.0f32;
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            let c = (b - a).perp_dot(p - a);
            if c != 0.0 {
                if sign != 0.0 && c.signum() != sign {
                    return false;
                }
                sign = c.signum();
            }
        }
        true
    };
    let mut n = 0;
    for y in 0..256 {
        for x in 0..256 {
            if inside(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)) {
                n += 1;
            }
        }
    }
    let perimeter: f32 = (0..4)
        .map(|i| corners[i].distance(corners[(i + 1) % 4]))
        .sum();
    (n, perimeter, corners)
}

fn wait_nan(gpu: &mut GpuTestContext) -> prism_debug::NanReport {
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("o relatório de NaN", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 3 && r.nan.is_some()
    });
    gpu.world().resource::<DebugReports>().nan.clone().unwrap()
}

#[prism_test]
fn nan_detector_quadrant(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    set_view(gpu, DebugView::NanInf, false);
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        spawn_quad(1),
    );
    let img = gpu.preview_capture(&session);
    let nan = wait_nan(gpu);
    let world = gpu.world_mut();
    let (camera, gt) = world
        .query_filtered::<(&Camera, &GlobalTransform), With<Camera3d>>()
        .iter(world)
        .next()
        .unwrap();
    let (expected, perimeter, corners) = quadrant_on_screen(camera, gt);
    // Pixels magenta na imagem do modo NanInf.
    let mut magenta = 0;
    let mut first: Option<UVec2> = None;
    for y in 0..img.height {
        for x in 0..img.width {
            let p = img.pixel(x, y);
            if p[0] > 250 && p[1] < 5 && p[2] > 250 {
                magenta += 1;
                first.get_or_insert(UVec2::new(x, y));
            }
        }
    }
    println!(
        "NaN: nan_count {} (CPU {expected} ± {perimeter:.0}, magenta {magenta}), nan_first {:?} \
         (magenta {first:?}); cantos {corners:?}",
        nan.count, nan.first
    );
    gpu.assert_golden("debug_nan_quadrant", &img, Tolerance::GOLDEN_FILE);
    assert!(expected > 1000, "o quadrante cobre uma área razoável");
    assert!(
        (nan.count as f32 - expected as f32).abs() <= perimeter,
        "nan_count {} longe dos {expected} pixels do quadrante (borda {perimeter})",
        nan.count
    );
    assert_eq!(
        nan.count, magenta,
        "um fragmento por pixel (sem sobreposição)"
    );
    assert_eq!(nan.first, first, "o primeiro pixel com NaN");
    // O canto esperado: o primeiro pixel está perto do canto de menor y do quadrante.
    let top = corners
        .iter()
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .copied()
        .unwrap();
    assert!(nan.first.unwrap().as_vec2().distance(top) < 2.5, "{top}");
    gpu.preview_end(session);

    // Controle: sem NaN, contagem zero.
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        spawn_quad(0),
    );
    gpu.preview_capture(&session);
    let nan = wait_nan(gpu);
    println!("sem NaN: {nan:?}");
    assert_eq!(nan.count, 0);
    assert_eq!(nan.first, None);
    gpu.preview_end(session);
    set_view(gpu, DebugView::Lit, false);
}

fn press(gpu: &mut GpuTestContext, key: KeyCode, logical: Key) {
    for state in [ButtonState::Pressed, ButtonState::Released] {
        gpu.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: logical.clone(),
            state,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        gpu.update();
    }
}

#[prism_test]
fn debug_keys(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<DbgMat>();
    let session = gpu.preview_begin(
        PreviewScene::Floor,
        &PreviewSettings::default(),
        spawn_quad(1),
    );
    gpu.preview_capture(&session);
    // F5: Lit → BaseColor.
    press(gpu, KeyCode::F5, Key::F5);
    assert_eq!(
        gpu.world().resource::<DebugSettings>().view,
        DebugView::BaseColor
    );
    press(gpu, KeyCode::F5, Key::F5);
    assert_eq!(
        gpu.world().resource::<DebugSettings>().view,
        DebugView::Normal
    );
    set_view(gpu, DebugView::Lit, false);
    // F6: detector ligado → relatório com NaN.
    press(gpu, KeyCode::F6, Key::F6);
    assert!(gpu.world().resource::<DebugSettings>().nan_detector);
    let nan = wait_nan(gpu);
    assert!(nan.count > 0);
    // F7: o primeiro NaN vira o pixel do inspetor, que acusa `roughness`.
    press(gpu, KeyCode::F7, Key::F7);
    let sel = gpu.world().resource::<DebugSelection>().clone();
    let DebugSelection::Pixel { pos, .. } = sel else {
        panic!("F7 deveria selecionar um pixel: {sel:?}");
    };
    println!("F7: primeiro NaN {pos} (relatório {:?})", nan.first);
    let start = gpu.world().resource::<DebugReports>().updates;
    gpu.update_until("o pixel do NaN", 120, |w| {
        let r = w.resource::<DebugReports>();
        r.updates > start + 2
            && r.pixel
                .as_ref()
                .is_some_and(|p| p.pos == pos && p.visible.is_some())
    });
    let report = gpu
        .world()
        .resource::<DebugReports>()
        .pixel
        .clone()
        .unwrap();
    let rec = report.visible_record().unwrap();
    let bad = rec.surface.bad_fields();
    println!("campos com NaN no pixel {pos}: {bad:?}");
    assert_eq!(bad, ["roughness"]);
    println!("lit {:?}, out {:?}", rec.lit, rec.out);
    gpu.preview_end(session);
    gpu.world_mut().insert_resource(DebugSelection::None);
    gpu.world_mut().resource_mut::<DebugSettings>().nan_detector = false;
}
