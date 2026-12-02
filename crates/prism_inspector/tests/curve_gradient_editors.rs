//! The curve and gradient editors (`widgets::curve_editor`, `widgets::gradient_editor`), driven the
//! way a user does it: real widget and pointer events on the spawned entities, and the shaders
//! rendered into an image.
//!
//!   cargo test -p prism_inspector --test curve_gradient_editors

use bevy::camera::{ImageRenderTarget, NormalizedRenderTarget, RenderTarget};
use bevy::feathers::FeathersPlugins;
use bevy::feathers::dark_theme::create_dark_theme;
use bevy::feathers::theme::UiTheme;
use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::{FocusedInput, InputFocus};
use bevy::picking::backend::HitData;
use bevy::picking::events::{
    Pointer, PointerClick, PointerDrag, PointerDragEnd, PointerDragStart, PointerPress,
};
use bevy::picking::pointer::{Location, PointerButton, PointerId};
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use prism_gpu::TextureFormat;
use prism_inspector::widgets::curve_editor::{CurveEditorIds, KeyHandle};
use prism_inspector::widgets::gradient_editor::StopHandle;
use prism_inspector::widgets::*;
use prism_particles::{Interpolation, ParticleCurve, ParticleGradient};
use prism_test::GpuTestContext;

fn ctx(name: &str) -> Option<GpuTestContext> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    gpu.app()
        .add_plugins((FeathersPlugins, InspectorWidgetsPlugin))
        .insert_resource(UiTheme(create_dark_theme()))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<Changes>();
    Some(gpu)
}

#[derive(Resource, Default)]
struct Changes {
    curves: Vec<(ParticleCurve<f32>, bool)>,
    gradients: Vec<(ParticleGradient, bool)>,
}

fn with_commands<R>(
    gpu: &mut GpuTestContext,
    f: impl FnOnce(&mut Commands, &InspectorFonts) -> R,
) -> R {
    let fonts = gpu.world().resource::<InspectorFonts>().clone();
    let w = gpu.world_mut();
    let mut q = bevy::ecs::world::CommandQueue::default();
    let r = {
        let mut c = Commands::new(&mut q, w);
        f(&mut c, &fonts)
    };
    q.apply(w);
    r
}

fn pointer() -> Pointer {
    Pointer::new(
        PointerId::Mouse,
        Location {
            target: NormalizedRenderTarget::None {
                width: 1,
                height: 1,
            },
            position: Vec2::ZERO,
        },
    )
}

fn hit(position: Option<Vec3>) -> HitData {
    HitData::new(Entity::PLACEHOLDER, 0.0, position, None)
}

fn press(w: &mut World, entity: Entity) {
    w.trigger(PointerPress {
        entity,
        pointer: pointer(),
        button: PointerButton::Primary,
        hit: hit(None),
        count: 1,
    });
}

fn click(w: &mut World, entity: Entity, button: PointerButton, count: u8, at: Option<Vec3>) {
    w.trigger(PointerClick {
        entity,
        pointer: pointer(),
        button,
        hit: hit(at),
        duration: std::time::Duration::from_millis(80),
        count,
    });
}

/// Press, drag by `distance` px in two steps, release.
fn drag(w: &mut World, entity: Entity, distance: Vec2) {
    press(w, entity);
    w.trigger(PointerDragStart {
        entity,
        pointer: pointer(),
        button: PointerButton::Primary,
        hit: hit(None),
    });
    for k in [0.5, 1.0] {
        w.trigger(PointerDrag {
            entity,
            pointer: pointer(),
            button: PointerButton::Primary,
            distance: distance * k,
            delta: distance * 0.5,
        });
    }
    w.trigger(PointerDragEnd {
        entity,
        pointer: pointer(),
        button: PointerButton::Primary,
        distance,
    });
}

fn key(w: &mut World, focused: Entity, code: KeyCode, logical: Key) {
    let window = w
        .query_filtered::<Entity, With<Window>>()
        .iter(w)
        .next()
        .unwrap_or(Entity::PLACEHOLDER);
    w.trigger(FocusedInput::new(
        focused,
        KeyboardInput {
            key_code: code,
            logical_key: logical,
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window,
        },
        window,
    ));
}

fn handles(w: &mut World, plot: Entity) -> Vec<Entity> {
    let mut v: Vec<(usize, Entity)> = w
        .query::<(Entity, &KeyHandle, &ChildOf)>()
        .iter(w)
        .filter(|(_, _, c)| c.parent() == plot)
        .map(|(e, h, _)| (h.index, e))
        .collect();
    v.sort();
    v.into_iter().map(|(_, e)| e).collect()
}

fn curve_of(w: &World, root: Entity) -> ParticleCurve<f32> {
    w.get::<CurveEditor>(root).unwrap().curve.clone()
}

#[test]
fn curve_editor_edits_through_real_events() {
    let Some(mut gpu) = ctx("curve_editor_edits_through_real_events") else {
        return;
    };
    let r = gpu.spawn(Node {
        width: Val::Px(480.0),
        height: Val::Px(600.0),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let ids = with_commands(&mut gpu, |c, f| {
        spawn_curve_editor(
            c,
            f,
            r,
            ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]),
        )
    });
    let root = ids.root;
    gpu.world_mut()
        .entity_mut(root)
        .observe(|ev: On<CurveChange>, mut c: ResMut<Changes>| {
            c.curves.push((ev.curve.clone(), ev.is_final))
        });
    gpu.world_mut().get_mut::<CurveEditor>(root).unwrap().open = true;
    gpu.update_n(3);

    // One handle per key, as children of the plot.
    let hs = handles(gpu.world_mut(), ids.plot);
    assert_eq!(hs.len(), 3);

    // Selecting by pressing a handle; the numeric fields edit the selected key.
    press(gpu.world_mut(), hs[1]);
    assert_eq!(gpu.world().get::<CurveEditor>(root).unwrap().selected, 1);
    gpu.world_mut().trigger(ValueChange {
        source: ids.key_value,
        value: 2.0f32,
        is_final: true,
    });
    assert_eq!(curve_of(gpu.world(), root).key_list()[1], (0.5, 2.0));
    gpu.world_mut().trigger(ValueChange {
        source: ids.key_t,
        value: 9.0f32, // past the last key: clamped just before it
        is_final: true,
    });
    let k = curve_of(gpu.world(), root).key_list()[1];
    assert!(k.0 < 1.0 && k.0 > 0.99, "{k:?}");
    gpu.world_mut().trigger(ValueChange {
        source: ids.key_t,
        value: 0.5f32,
        is_final: true,
    });
    gpu.update_n(2);

    // Drag the middle handle left: t drops, the value is kept, the drag ends with a final change.
    let before = gpu.world().resource::<Changes>().curves.len();
    drag(gpu.world_mut(), hs[1], Vec2::new(-60.0, 0.0));
    gpu.update(); // the observers' own commands (`CurveChange`) run at the next flush
    let k = curve_of(gpu.world(), root).key_list()[1];
    assert!(k.0 < 0.5 && k.0 > 0.2, "dragged left: {k:?}");
    assert!((k.1 - 2.0).abs() < 1e-3, "{k:?}");
    let ch = &gpu.world().resource::<Changes>().curves[before..];
    assert!(ch.len() >= 3 && ch.iter().rev().skip(1).take(2).all(|(_, f)| !f));
    assert!(ch.last().unwrap().1, "released: final");
    assert!(!gpu.world().get::<CurveEditor>(root).unwrap().is_dragging());

    // Dragging far past the neighbours clamps: the keys stay sorted and inside [0, 1].
    drag(gpu.world_mut(), hs[1], Vec2::new(4000.0, -50.0));
    let c = curve_of(gpu.world(), root);
    let ts: Vec<f32> = c.key_list().iter().map(|k| k.0).collect();
    assert!(ts.windows(2).all(|w| w[0] < w[1]) && ts[2] <= 1.0, "{ts:?}");
    drag(gpu.world_mut(), hs[0], Vec2::new(-4000.0, 0.0));
    assert_eq!(curve_of(gpu.world(), root).key_list()[0].0, 0.0);

    // Shift snaps `t` to the 0.05 grid.
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);
    drag(gpu.world_mut(), hs[1], Vec2::new(-37.0, 0.0));
    let t = curve_of(gpu.world(), root).key_list()[1].0;
    assert!(((t / 0.05).round() * 0.05 - t).abs() < 1e-5, "snapped: {t}");
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::ShiftLeft);

    // Double-click on the plot background adds a key ON the curve at that t.
    let before = curve_of(gpu.world(), root);
    click(
        gpu.world_mut(),
        ids.plot,
        PointerButton::Primary,
        2,
        Some(Vec3::new(0.15, 0.0, 0.0)), // t = 0.65
    );
    let after = curve_of(gpu.world(), root);
    assert_eq!(after.key_list().len(), before.key_list().len() + 1);
    let added = after
        .key_list()
        .iter()
        .find(|k| (k.0 - 0.65).abs() < 1e-4)
        .expect("a key at t = 0.65");
    assert!((added.1 - before.sample(0.65)).abs() < 1e-4, "on the curve");
    for t in [0.0, 0.3, 0.65, 0.9, 1.0] {
        assert!(
            (after.sample(t) - before.sample(t)).abs() < 1e-4,
            "same shape at {t}"
        );
    }
    // A single click does not add anything.
    let n = after.key_list().len();
    click(
        gpu.world_mut(),
        ids.plot,
        PointerButton::Primary,
        1,
        Some(Vec3::ZERO),
    );
    assert_eq!(curve_of(gpu.world(), root).key_list().len(), n);
    gpu.update_n(3);
    assert_eq!(
        handles(gpu.world_mut(), ids.plot).len(),
        n,
        "a handle per key"
    );

    // Right-click removes; Delete (plot focused) removes the selected key; never the last.
    let hs = handles(gpu.world_mut(), ids.plot);
    click(gpu.world_mut(), hs[0], PointerButton::Secondary, 1, None);
    assert_eq!(curve_of(gpu.world(), root).key_list().len(), n - 1);
    press(gpu.world_mut(), ids.plot);
    assert_eq!(gpu.world().resource::<InputFocus>().get(), Some(ids.plot));
    while curve_of(gpu.world(), root).key_list().len() > 1 {
        key(gpu.world_mut(), ids.plot, KeyCode::Delete, Key::Delete);
    }
    key(gpu.world_mut(), ids.plot, KeyCode::Delete, Key::Delete);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::Backspace,
        Key::Backspace,
    );
    gpu.world_mut().trigger(Activate { entity: ids.delete });
    assert_eq!(
        curve_of(gpu.world(), root).key_list().len(),
        1,
        "the last key stays"
    );
    gpu.update_n(3);
    assert_eq!(handles(gpu.world_mut(), ids.plot).len(), 1);

    // Presets and interpolation.
    let preset = |gpu: &mut GpuTestContext, label: &str| -> Entity {
        let w = gpu.world_mut();
        let mut q = w.query::<(Entity, &Text, &ChildOf)>();
        let text = q
            .iter(w)
            .find(|(_, t, _)| t.0 == label)
            .map(|(e, _, _)| e)
            .unwrap();
        // The button is an ancestor of its caption.
        let mut e = text;
        while let Some(p) = w.get::<ChildOf>(e) {
            e = p.parent();
            if w.get::<bevy::ui_widgets::Button>(e).is_some() {
                return e;
            }
        }
        panic!("no button for {label}");
    };
    let bell = preset(&mut gpu, "Bell");
    gpu.world_mut().trigger(Activate { entity: bell });
    assert_eq!(curve_of(gpu.world(), root), CurvePreset::Bell.curve());
    let ramp = preset(&mut gpu, "Ramp up");
    gpu.world_mut().trigger(Activate { entity: ramp });
    assert_eq!(curve_of(gpu.world(), root), CurvePreset::RampUp.curve());
    gpu.world_mut().trigger(ValueChange {
        source: ids.smooth,
        value: true,
        is_final: true,
    });
    assert_eq!(
        curve_of(gpu.world(), root).interpolation(),
        Interpolation::Smooth
    );
    // Manual range, then Auto.
    gpu.world_mut().trigger(ValueChange {
        source: ids.range_max,
        value: 4.0f32,
        is_final: true,
    });
    assert_eq!(
        gpu.world().get::<CurveEditor>(root).unwrap().view_range().1,
        4.0
    );
    gpu.world_mut().trigger(Activate {
        entity: ids.range_auto,
    });
    assert!(
        gpu.world()
            .get::<CurveEditor>(root)
            .unwrap()
            .range
            .is_none()
    );

    // The model follows: `sync` shows another curve once the edit's hold-off has passed.
    let other = ParticleCurve::constant(7.0);
    for _ in 0..12 {
        gpu.world_mut()
            .get_mut::<CurveEditor>(root)
            .unwrap()
            .sync(&other);
    }
    assert_eq!(curve_of(gpu.world(), root), other);
    gpu.update_n(3);
}

#[test]
fn the_curve_editor_folds_and_the_summary_follows() {
    let Some(mut gpu) = ctx("the_curve_editor_folds_and_the_summary_follows") else {
        return;
    };
    let r = gpu.spawn(Node::default());
    let ids: CurveEditorIds = with_commands(&mut gpu, |c, f| {
        spawn_curve_editor(c, f, r, ParticleCurve::linear(0.0, 1.0))
    });
    gpu.update_n(2);
    let body = |gpu: &GpuTestContext| gpu.world().get::<Node>(ids.body).unwrap().display;
    assert_eq!(body(&gpu), Display::None, "folded at first");
    click(gpu.world_mut(), ids.header, PointerButton::Primary, 1, None);
    gpu.update_n(2);
    assert_eq!(body(&gpu), Display::Flex);
    let summary = {
        let w = gpu.world_mut();
        let mut q = w.query::<&Text>();
        q.iter(w)
            .map(|t| t.0.clone())
            .find(|s| s.contains("keys"))
            .unwrap()
    };
    assert!(
        summary.contains("2 keys") && summary.contains("linear"),
        "{summary}"
    );
    click(gpu.world_mut(), ids.header, PointerButton::Primary, 1, None);
    gpu.update_n(2);
    assert_eq!(body(&gpu), Display::None);
}

#[test]
fn gradient_editor_edits_through_real_events() {
    let Some(mut gpu) = ctx("gradient_editor_edits_through_real_events") else {
        return;
    };
    let r = gpu.spawn(Node {
        width: Val::Px(480.0),
        height: Val::Px(600.0),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let red = LinearRgba::new(1.0, 0.0, 0.0, 1.0);
    let blue = LinearRgba::new(0.0, 0.0, 1.0, 1.0);
    let ids = with_commands(&mut gpu, |c, f| {
        spawn_gradient_editor(c, f, r, ParticleGradient::linear(red, blue))
    });
    let root = ids.root;
    gpu.world_mut()
        .entity_mut(root)
        .observe(|ev: On<GradientChange>, mut c: ResMut<Changes>| {
            c.gradients.push((ev.gradient.clone(), ev.is_final))
        });
    let gradient = |gpu: &GpuTestContext| {
        gpu.world()
            .get::<GradientEditor>(root)
            .unwrap()
            .gradient
            .clone()
    };
    gpu.update_n(3);

    // A click on the folded strip unfolds it; on an unfolded one it adds a stop there.
    click(
        gpu.world_mut(),
        ids.strip,
        PointerButton::Primary,
        1,
        Some(Vec3::ZERO),
    );
    assert!(gpu.world().get::<GradientEditor>(root).unwrap().open);
    assert_eq!(
        gradient(&gpu).key_list().len(),
        2,
        "the first click only unfolds"
    );
    let before = gradient(&gpu);
    click(
        gpu.world_mut(),
        ids.strip,
        PointerButton::Primary,
        1,
        Some(Vec3::new(-0.25, 0.0, 0.0)), // t = 0.25
    );
    let g = gradient(&gpu);
    assert_eq!(g.key_list().len(), 3);
    assert_eq!(g.key_list()[1].0, 0.25);
    assert_eq!(gpu.world().get::<GradientEditor>(root).unwrap().selected, 1);
    for t in [0.0, 0.1, 0.25, 0.7, 1.0] {
        assert!(
            (g.sample(t).red - before.sample(t).red).abs() < 1e-5,
            "look unchanged at {t}"
        );
    }
    gpu.update_n(3);

    // Recolor the new stop through the color picker (its ColorChange, as the popup or the hex
    // field would send): the strip's baked table follows.
    let green = LinearRgba::new(0.0, 1.0, 0.0, 0.5);
    gpu.world_mut().trigger(ColorChange {
        entity: ids.picker,
        value: green,
        is_final: true,
    });
    assert_eq!(gradient(&gpu).key_list()[1], (0.25, green));
    assert_eq!(gradient(&gpu).sample(0.25), green);
    gpu.update_n(3);
    // ... and the picker shows the selected stop's color again after a selection change.
    let hs = {
        let w = gpu.world_mut();
        let mut v: Vec<(usize, Entity)> = w
            .query::<(Entity, &StopHandle)>()
            .iter(w)
            .map(|(e, h)| (h.index, e))
            .collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect::<Vec<_>>()
    };
    assert_eq!(hs.len(), 3);
    press(gpu.world_mut(), hs[2]);
    gpu.update_n(3);
    assert_eq!(
        gpu.world().get::<ColorPicker>(ids.picker).unwrap().value,
        blue
    );

    // Drag the first stop past the green one: they reorder and the selection follows.
    drag(gpu.world_mut(), hs[0], Vec2::new(250.0, 0.0));
    let g = gradient(&gpu);
    let ts: Vec<f32> = g.key_list().iter().map(|s| s.0).collect();
    assert!(ts.windows(2).all(|w| w[0] <= w[1]), "{ts:?}");
    assert_eq!(g.key_list()[0].1, green, "green is first now");
    assert_eq!(g.key_list()[1].1, red);
    assert_eq!(gpu.world().get::<GradientEditor>(root).unwrap().selected, 1);
    assert!(
        !gpu.world()
            .get::<GradientEditor>(root)
            .unwrap()
            .is_dragging()
    );

    // Position field.
    gpu.world_mut().trigger(ValueChange {
        source: ids.position,
        value: 0.9f32,
        is_final: true,
    });
    assert_eq!(
        gradient(&gpu)
            .key_list()
            .iter()
            .find(|s| s.1 == red)
            .unwrap()
            .0,
        0.9
    );

    // Reverse and presets.
    let first = gradient(&gpu).key_list()[0];
    gpu.world_mut().trigger(Activate {
        entity: ids.reverse,
    });
    let last = gradient(&gpu).key_list()[2];
    assert_eq!(last.1, first.1);
    assert!((last.0 - (1.0 - first.0)).abs() < 1e-6);

    // Delete: right-click a handle, the key, the button; never the last stop.
    press(gpu.world_mut(), ids.strip);
    click(gpu.world_mut(), hs[2], PointerButton::Secondary, 1, None);
    assert_eq!(gradient(&gpu).key_list().len(), 2);
    key(gpu.world_mut(), ids.strip, KeyCode::Delete, Key::Delete);
    assert_eq!(gradient(&gpu).key_list().len(), 1);
    key(gpu.world_mut(), ids.strip, KeyCode::Delete, Key::Delete);
    gpu.world_mut().trigger(Activate { entity: ids.delete });
    assert_eq!(gradient(&gpu).key_list().len(), 1, "the last stop stays");
    gpu.update();
    let finals: Vec<bool> = gpu
        .world()
        .resource::<Changes>()
        .gradients
        .iter()
        .map(|c| c.1)
        .collect();
    assert!(
        finals.len() >= 9 && finals.iter().filter(|f| !**f).count() == 2,
        "{finals:?}"
    );
}

/// Both shaders draw: the sparkline's polyline in the accent color, and the strip as the gradient
/// over a checkerboard (transparent end: gray checker; opaque end: the color).
#[test]
fn the_plot_and_the_strip_render() {
    let Some(mut gpu) = ctx("the_plot_and_the_strip_render") else {
        return;
    };
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            320,
            160,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let cam = gpu.spawn((
        Camera2d,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    let r = gpu.spawn((
        Node {
            width: Val::Px(320.0),
            height: Val::Px(160.0),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        UiTargetCamera(cam),
    ));
    let curve = with_commands(&mut gpu, |c, f| {
        spawn_curve_editor(c, f, r, ParticleCurve::linear(0.0, 1.0))
    });
    let strip = with_commands(&mut gpu, |c, f| {
        spawn_gradient_editor(
            c,
            f,
            r,
            ParticleGradient::linear(
                LinearRgba::new(1.0, 1.0, 1.0, 1.0),
                LinearRgba::new(1.0, 1.0, 1.0, 0.0),
            ),
        )
    });
    let _ = (curve, strip);
    let img = gpu.capture_target(&target);
    let px = |x: u32, y: u32| img.pixel(x, y);
    // The gradient strip is the second row of the column (below the 26 px sparkline header, plus
    // padding): find a row that has both the opaque white end and the checkered end.
    let mut found_white = false;
    let mut found_checker = false;
    for y in 0..160 {
        let left = px(4, y);
        let right = px(314, y);
        if left[0] > 235 && left[1] > 235 && left[2] > 235 {
            found_white = true;
            // The transparent end shows the checkerboard: dim, neutral gray, not white.
            let neutral = right[0].abs_diff(right[1]) < 4 && right[1].abs_diff(right[2]) < 4;
            if neutral && (50..170).contains(&right[0]) {
                found_checker = true;
            }
        }
    }
    assert!(found_white, "the strip's opaque end is white");
    assert!(
        found_checker,
        "the strip's transparent end shows the checkerboard"
    );
    // The sparkline: a rising line, in the accent color (blue-ish), crossing the header's middle.
    let mut accent = 0;
    for y in 0..40 {
        for x in 0..160 {
            let p = px(x, y);
            if p[2] > 220 && p[1] > 150 && p[0] < 180 && p[2] > p[0] + 60 {
                accent += 1;
            }
        }
    }
    assert!(
        accent > 60,
        "the sparkline draws the line ({accent} accent pixels)"
    );
}

// ---- segments, tangents, undo, clipboard, keyboard and hover (prism-9g0.20, .21, .22, .23) ------

fn spawn_open_curve(gpu: &mut GpuTestContext, curve: ParticleCurve<f32>) -> CurveEditorIds {
    let r = gpu.spawn(Node {
        width: Val::Px(480.0),
        height: Val::Px(700.0),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let ids = with_commands(gpu, |c, f| spawn_curve_editor(c, f, r, curve));
    gpu.world_mut()
        .get_mut::<CurveEditor>(ids.root)
        .unwrap()
        .open = true;
    gpu.update_n(3);
    ids
}

fn display(gpu: &GpuTestContext, e: Entity) -> Display {
    gpu.world().get::<Node>(e).unwrap().display
}

#[test]
fn a_segment_can_be_stepped_or_splined_and_a_key_has_tangents() {
    let Some(mut gpu) = ctx("a_segment_can_be_stepped_or_splined_and_a_key_has_tangents") else {
        return;
    };
    let ids = spawn_open_curve(
        &mut gpu,
        ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]),
    );
    let root = ids.root;
    let hs = handles(gpu.world_mut(), ids.plot);
    let [default, _linear, _smooth, step, hermite] = ids.segments;

    // The segment after key 1 becomes a step: the curve holds 1 until the last key.
    press(gpu.world_mut(), hs[1]);
    gpu.world_mut().trigger(Activate { entity: step });
    let c = curve_of(gpu.world(), root);
    assert_eq!(c.segment_override(1), Some(Interpolation::Step));
    assert_eq!(c.sample(0.9), 1.0);
    assert_eq!(c.sample(0.25), 0.5, "the first segment is still linear");
    assert!(
        gpu.world()
            .get::<CurveEditor>(root)
            .unwrap()
            .history()
            .can_undo(),
        "the change is one undo step"
    );

    // Key 0 starts a Hermite segment: its out tangent handle shows, its in handle does not.
    press(gpu.world_mut(), hs[0]);
    gpu.world_mut().trigger(Activate { entity: hermite });
    gpu.update_n(3);
    let [tin, tout] = ids.tangent_handles;
    assert_eq!(display(&gpu, tout), Display::Flex);
    assert_eq!(display(&gpu, tin), Display::None);
    // Key 1 ends it: now the in handle shows, and the out one does not (a Step follows).
    press(gpu.world_mut(), hs[1]);
    gpu.update_n(3);
    assert_eq!(display(&gpu, tin), Display::Flex);
    assert_eq!(display(&gpu, tout), Display::None);
    let c = curve_of(gpu.world(), root);
    assert_eq!(c.explicit_tangents(1), None, "auto until edited");
    let auto = c.tangents_at(1).0;

    // Dragging the in handle up makes the arrival steeper: both slopes of the key move together
    // (they were equal), and the tangent is now explicit.
    drag(gpu.world_mut(), tin, Vec2::new(0.0, -30.0));
    let c = curve_of(gpu.world(), root);
    let (a, b) = c.explicit_tangents(1).expect("an explicit tangent");
    assert!(a != auto && (a - b).abs() < 1e-5, "{a} {b} (auto {auto})");
    // The in handle sits left of the key, so pulling it up means the curve arrives from higher
    // up: a steeper descent.
    assert!(
        a < auto,
        "pulling the in handle up lowers the slope: {a} vs {auto}"
    );
    assert!(
        gpu.world()
            .get::<CurveEditor>(root)
            .unwrap()
            .history()
            .can_undo()
            && !gpu.world().get::<CurveEditor>(root).unwrap().is_dragging()
    );

    // The numeric fields set them apart; Auto goes back.
    gpu.world_mut().trigger(ValueChange {
        source: ids.tangent_out,
        value: -3.0f32,
        is_final: true,
    });
    let c = curve_of(gpu.world(), root);
    assert_eq!(c.explicit_tangents(1), Some((a, -3.0)));
    gpu.world_mut().trigger(ValueChange {
        source: ids.tangent_in,
        value: 2.5f32,
        is_final: true,
    });
    assert_eq!(
        curve_of(gpu.world(), root).explicit_tangents(1),
        Some((2.5, -3.0))
    );
    gpu.update_n(3);
    gpu.world_mut().trigger(Activate {
        entity: ids.tangent_auto,
    });
    assert_eq!(curve_of(gpu.world(), root).explicit_tangents(1), None);

    // Default gives the segment back to the curve.
    press(gpu.world_mut(), hs[1]);
    gpu.world_mut().trigger(Activate { entity: default });
    assert_eq!(curve_of(gpu.world(), root).segment_override(1), None);

    // The last key has no segment: a segment button changes nothing.
    press(gpu.world_mut(), hs[2]);
    let before = curve_of(gpu.world(), root);
    gpu.world_mut().trigger(Activate { entity: step });
    assert_eq!(curve_of(gpu.world(), root), before);
    gpu.update_n(3);

    // The summary mentions the custom segments.
    let w = gpu.world_mut();
    let summary = w
        .query::<&Text>()
        .iter(w)
        .map(|t| t.0.clone())
        .find(|s| s.contains("keys"))
        .unwrap();
    assert!(summary.contains("custom"), "{summary}");
}

#[test]
fn undo_redo_and_copy_paste_work_from_the_keyboard_and_the_buttons() {
    let Some(mut gpu) = ctx("undo_redo_and_copy_paste_work_from_the_keyboard_and_the_buttons")
    else {
        return;
    };
    let original = ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
    let ids = spawn_open_curve(&mut gpu, original.clone());
    let root = ids.root;
    let hs = handles(gpu.world_mut(), ids.plot);
    press(gpu.world_mut(), ids.plot);
    let ctrl = |gpu: &mut GpuTestContext, down: bool| {
        let mut k = gpu.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        if down {
            k.press(KeyCode::ControlLeft);
        } else {
            k.release(KeyCode::ControlLeft);
        }
    };
    let shift = |gpu: &mut GpuTestContext, down: bool| {
        let mut k = gpu.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        if down {
            k.press(KeyCode::ShiftLeft);
        } else {
            k.release(KeyCode::ShiftLeft);
        }
    };

    // A drag is one step, however many changes it sent.
    drag(gpu.world_mut(), hs[1], Vec2::new(0.0, -40.0));
    let dragged = curve_of(gpu.world(), root);
    assert_ne!(dragged, original);
    assert_eq!(
        gpu.world()
            .get::<CurveEditor>(root)
            .unwrap()
            .history()
            .depth(),
        (1, 0)
    );

    ctrl(&mut gpu, true);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::KeyZ,
        Key::Character("z".into()),
    );
    assert_eq!(
        curve_of(gpu.world(), root),
        original,
        "Ctrl+Z undoes the whole drag"
    );
    shift(&mut gpu, true);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::KeyZ,
        Key::Character("Z".into()),
    );
    assert_eq!(
        curve_of(gpu.world(), root),
        dragged,
        "Ctrl+Shift+Z redoes it"
    );
    shift(&mut gpu, false);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::KeyZ,
        Key::Character("z".into()),
    );
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::KeyY,
        Key::Character("y".into()),
    );
    assert_eq!(curve_of(gpu.world(), root), dragged, "Ctrl+Y redoes too");
    // The buttons do the same.
    gpu.world_mut().trigger(Activate { entity: ids.undo });
    assert_eq!(curve_of(gpu.world(), root), original);
    gpu.world_mut().trigger(Activate { entity: ids.redo });
    assert_eq!(curve_of(gpu.world(), root), dragged);

    // Copy, then paste into another editor.
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::KeyC,
        Key::Character("c".into()),
    );
    assert_eq!(
        gpu.world().resource::<EditorClipboard>().curve,
        Some(dragged.clone())
    );
    let other = spawn_open_curve(&mut gpu, ParticleCurve::constant(3.0));
    press(gpu.world_mut(), other.plot);
    key(
        gpu.world_mut(),
        other.plot,
        KeyCode::KeyV,
        Key::Character("v".into()),
    );
    assert_eq!(curve_of(gpu.world(), other.root), dragged);
    ctrl(&mut gpu, false);
    // ... and the paste is an undo step there.
    gpu.world_mut().trigger(Activate { entity: other.undo });
    assert_eq!(
        curve_of(gpu.world(), other.root),
        ParticleCurve::constant(3.0)
    );
    gpu.world_mut().trigger(Activate {
        entity: other.paste,
    });
    assert_eq!(curve_of(gpu.world(), other.root), dragged);
    // The Copy button copies the editor's curve.
    gpu.world_mut().trigger(Activate { entity: other.copy });
    gpu.world_mut().trigger(Activate { entity: ids.paste });
    assert_eq!(curve_of(gpu.world(), root), dragged);

    // Without the command key the letters do nothing.
    let before = curve_of(gpu.world(), root);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::KeyZ,
        Key::Character("z".into()),
    );
    assert_eq!(curve_of(gpu.world(), root), before);

    // The model changing under the widget is not an undo step.
    let depth = gpu
        .world()
        .get::<CurveEditor>(root)
        .unwrap()
        .history()
        .depth();
    let elsewhere = ParticleCurve::constant(9.0);
    for _ in 0..12 {
        gpu.world_mut()
            .get_mut::<CurveEditor>(root)
            .unwrap()
            .sync(&elsewhere);
    }
    assert_eq!(curve_of(gpu.world(), root), elsewhere);
    assert_eq!(
        gpu.world()
            .get::<CurveEditor>(root)
            .unwrap()
            .history()
            .depth(),
        depth
    );
}

#[test]
fn the_curve_plot_is_focusable_nudged_and_selected_from_the_keyboard() {
    let Some(mut gpu) = ctx("the_curve_plot_is_focusable_nudged_and_selected_from_the_keyboard")
    else {
        return;
    };
    let ids = spawn_open_curve(
        &mut gpu,
        ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]),
    );
    let root = ids.root;
    // Tab reaches the plot.
    assert!(
        gpu.world()
            .get::<bevy::input_focus::tab_navigation::TabIndex>(ids.plot)
            .is_some()
    );
    press(gpu.world_mut(), ids.plot);
    let sel = |gpu: &GpuTestContext| gpu.world().get::<CurveEditor>(root).unwrap().selected;
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::BracketRight,
        Key::Character("]".into()),
    );
    assert_eq!(sel(&gpu), 1);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::BracketRight,
        Key::Character("]".into()),
    );
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::BracketRight,
        Key::Character("]".into()),
    );
    assert_eq!(sel(&gpu), 2, "stops at the last key");
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::BracketLeft,
        Key::Character("[".into()),
    );
    assert_eq!(sel(&gpu), 1);

    // Arrows nudge the selected key: a tenth of the grid step, or a whole one with Shift.
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::ArrowRight,
        Key::ArrowRight,
    );
    let k = curve_of(gpu.world(), root).key_list()[1];
    assert!((k.0 - 0.505).abs() < 1e-5 && k.1 == 1.0, "{k:?}");
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::ArrowLeft,
        Key::ArrowLeft,
    );
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::ArrowLeft,
        Key::ArrowLeft,
    );
    let k = curve_of(gpu.world(), root).key_list()[1];
    assert!((k.0 - 0.495).abs() < 1e-5, "{k:?}");
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::ArrowRight,
        Key::ArrowRight,
    );
    let k = curve_of(gpu.world(), root).key_list()[1];
    assert!(
        (k.0 - 0.545).abs() < 1e-5,
        "Shift: the 0.05 grid step: {k:?}"
    );
    let v0 = k.1;
    key(
        gpu.world_mut(),
        ids.plot,
        KeyCode::ArrowDown,
        Key::ArrowDown,
    );
    let v1 = curve_of(gpu.world(), root).key_list()[1].1;
    assert!(v1 < v0, "down lowers the value: {v0} -> {v1}");
    key(gpu.world_mut(), ids.plot, KeyCode::ArrowUp, Key::ArrowUp);
    key(gpu.world_mut(), ids.plot, KeyCode::ArrowUp, Key::ArrowUp);
    assert!(curve_of(gpu.world(), root).key_list()[1].1 > v0);
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::ShiftLeft);
    // A nudge never crosses a neighbour.
    for _ in 0..40 {
        key(
            gpu.world_mut(),
            ids.plot,
            KeyCode::ArrowRight,
            Key::ArrowRight,
        );
    }
    let c = curve_of(gpu.world(), root);
    assert!(c.key_list()[1].0 < c.key_list()[2].0);
    // The focus ring: the plot's border follows the keyboard focus.
    gpu.update_n(3);
    assert!(
        gpu.world()
            .get::<bevy::feathers::theme::ThemeBorderColor>(ids.plot)
            .is_some()
    );
}

#[test]
fn handles_light_up_under_the_pointer_and_show_a_hand() {
    use bevy::picking::cursor::EntityCursor;
    use bevy::picking::hover::Hovered;
    let Some(mut gpu) = ctx("handles_light_up_under_the_pointer_and_show_a_hand") else {
        return;
    };
    let ids = spawn_open_curve(
        &mut gpu,
        ParticleCurve::keys([(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]),
    );
    let hs = handles(gpu.world_mut(), ids.plot);
    // No real pointer here: a system after the picking one says what is hovered.
    #[derive(Resource, Default)]
    struct Over(Option<(Entity, bool)>);
    gpu.world_mut().init_resource::<Over>();
    gpu.app()
        .add_systems(Update, |over: Res<Over>, mut commands: Commands| {
            if let Some((e, on)) = over.0 {
                commands.entity(e).insert(Hovered(on));
            }
        });
    let fill = |gpu: &GpuTestContext, e: Entity| gpu.world().get::<BackgroundColor>(e).unwrap().0;
    assert!(
        gpu.world().get::<EntityCursor>(hs[2]).is_some(),
        "a cursor for the pointer over a handle"
    );
    let rest = fill(&gpu, hs[2]);
    gpu.world_mut().resource_mut::<Over>().0 = Some((hs[2], true));
    gpu.update_n(2);
    let lit = fill(&gpu, hs[2]);
    assert_ne!(lit, rest, "hovered: lighter");
    assert!(lit.to_linear().red > rest.to_linear().red);
    // The hovered one keeps its look when the editor redraws (a selection change).
    press(gpu.world_mut(), hs[0]);
    gpu.update_n(2);
    assert_eq!(fill(&gpu, hs[2]), lit);
    gpu.world_mut().resource_mut::<Over>().0 = Some((hs[2], false));
    gpu.update_n(2);
    assert_eq!(fill(&gpu, hs[2]), rest);
}

fn spawn_open_gradient(
    gpu: &mut GpuTestContext,
    parent: Entity,
    g: ParticleGradient,
) -> GradientEditorIds {
    let ids = with_commands(gpu, |c, f| spawn_gradient_editor(c, f, parent, g));
    gpu.world_mut()
        .get_mut::<GradientEditor>(ids.root)
        .unwrap()
        .open = true;
    gpu.update_n(3);
    ids
}

#[test]
fn the_gradient_editor_undoes_copies_pastes_and_is_driven_from_the_keyboard() {
    let Some(mut gpu) =
        ctx("the_gradient_editor_undoes_copies_pastes_and_is_driven_from_the_keyboard")
    else {
        return;
    };
    let r = gpu.spawn(Node {
        width: Val::Px(480.0),
        height: Val::Px(700.0),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let red = LinearRgba::new(1.0, 0.0, 0.0, 1.0);
    let blue = LinearRgba::new(0.0, 0.0, 1.0, 1.0);
    let original = ParticleGradient::keys([(0.0, red), (0.5, LinearRgba::GREEN), (1.0, blue)]);
    let ids = spawn_open_gradient(&mut gpu, r, original.clone());
    let root = ids.root;
    let gradient = |gpu: &GpuTestContext, root: Entity| {
        gpu.world()
            .get::<GradientEditor>(root)
            .unwrap()
            .gradient
            .clone()
    };
    press(gpu.world_mut(), ids.strip);
    assert!(
        gpu.world()
            .get::<bevy::input_focus::tab_navigation::TabIndex>(ids.strip)
            .is_some()
    );

    // Selecting and nudging from the keyboard.
    key(
        gpu.world_mut(),
        ids.strip,
        KeyCode::BracketRight,
        Key::Character("]".into()),
    );
    assert_eq!(gpu.world().get::<GradientEditor>(root).unwrap().selected, 1);
    key(
        gpu.world_mut(),
        ids.strip,
        KeyCode::ArrowRight,
        Key::ArrowRight,
    );
    let t = gradient(&gpu, root).key_list()[1].0;
    assert!((t - 0.505).abs() < 1e-5, "{t}");
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ShiftLeft);
    key(
        gpu.world_mut(),
        ids.strip,
        KeyCode::ArrowLeft,
        Key::ArrowLeft,
    );
    let t = gradient(&gpu, root).key_list()[1].0;
    assert!((t - 0.455).abs() < 1e-5, "Shift: the 0.05 grid step: {t}");
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::ShiftLeft);
    let edited = gradient(&gpu, root);

    // Undo and redo, from the keys and the buttons; a recolor dragged in the picker is one step.
    gpu.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::SuperLeft);
    key(
        gpu.world_mut(),
        ids.strip,
        KeyCode::KeyZ,
        Key::Character("z".into()),
    );
    key(
        gpu.world_mut(),
        ids.strip,
        KeyCode::KeyZ,
        Key::Character("z".into()),
    );
    assert_eq!(
        gradient(&gpu, root),
        original,
        "Cmd+Z twice undoes both nudges"
    );
    gpu.world_mut().trigger(Activate { entity: ids.redo });
    gpu.world_mut().trigger(Activate { entity: ids.redo });
    assert_eq!(gradient(&gpu, root), edited);
    let h = gpu
        .world()
        .get::<GradientEditor>(root)
        .unwrap()
        .history()
        .depth();
    for (v, fin) in [(0.2, false), (0.5, false), (0.8, true)] {
        gpu.world_mut().trigger(ColorChange {
            entity: ids.picker,
            value: LinearRgba::new(v, 0.0, 0.0, 1.0),
            is_final: fin,
        });
    }
    assert_eq!(
        gpu.world()
            .get::<GradientEditor>(root)
            .unwrap()
            .history()
            .depth(),
        (h.0 + 1, 0)
    );
    gpu.world_mut().trigger(Activate { entity: ids.undo });
    assert_eq!(gradient(&gpu, root), edited);

    // Copy and paste into another editor.
    key(
        gpu.world_mut(),
        ids.strip,
        KeyCode::KeyC,
        Key::Character("c".into()),
    );
    assert_eq!(
        gpu.world().resource::<EditorClipboard>().gradient,
        Some(edited.clone())
    );
    let other = spawn_open_gradient(&mut gpu, r, ParticleGradient::constant(LinearRgba::BLACK));
    press(gpu.world_mut(), other.strip);
    key(
        gpu.world_mut(),
        other.strip,
        KeyCode::KeyV,
        Key::Character("v".into()),
    );
    assert_eq!(gradient(&gpu, other.root), edited);
    gpu.world_mut().trigger(Activate { entity: other.undo });
    assert_eq!(
        gradient(&gpu, other.root),
        ParticleGradient::constant(LinearRgba::BLACK)
    );
    gpu.world_mut().trigger(Activate {
        entity: other.paste,
    });
    assert_eq!(gradient(&gpu, other.root), edited);
    gpu.world_mut().trigger(Activate { entity: other.copy });
    assert_eq!(
        gpu.world().resource::<EditorClipboard>().gradient,
        Some(edited)
    );
}

#[test]
fn hdr_stops_are_marked_and_the_exposure_is_display_only() {
    let Some(mut gpu) = ctx("hdr_stops_are_marked_and_the_exposure_is_display_only") else {
        return;
    };
    let r = gpu.spawn(Node {
        width: Val::Px(480.0),
        height: Val::Px(700.0),
        flex_direction: FlexDirection::Column,
        ..default()
    });
    let hdr = ParticleGradient::keys([
        (0.0, LinearRgba::new(5.0, 2.0, 0.5, 1.0)),
        (1.0, LinearRgba::new(0.2, 0.1, 0.0, 1.0)),
    ]);
    let ids = spawn_open_gradient(&mut gpu, r, hdr.clone());
    let root = ids.root;
    let text_of = |gpu: &mut GpuTestContext, needle: &str| -> Option<String> {
        let w = gpu.world_mut();
        w.query::<&Text>()
            .iter(w)
            .map(|t| t.0.clone())
            .find(|s| s.contains(needle))
    };
    assert!(
        text_of(&mut gpu, "HDR peak 5").is_some(),
        "the summary names the peak"
    );
    assert!(
        text_of(&mut gpu, "1 stop").is_some() && text_of(&mut gpu, "clipped").is_some(),
        "the panel says how many stops the strip clips"
    );
    // The clipped stop's handle has an orange edge; the other one does not.
    let hs: Vec<Entity> = {
        let w = gpu.world_mut();
        let mut v: Vec<(usize, Entity)> = w
            .query::<(Entity, &StopHandle)>()
            .iter(w)
            .map(|(e, h)| (h.index, e))
            .collect();
        v.sort();
        v.into_iter().map(|x| x.1).collect()
    };
    let border_of =
        |gpu: &GpuTestContext, i: usize| gpu.world().get::<BorderColor>(hs[i]).unwrap().top;
    assert_eq!(border_of(&gpu, 0).to_srgba().red, 1.0);
    assert!(
        border_of(&gpu, 0).to_srgba().blue < 0.2 && border_of(&gpu, 0).to_srgba().green > 0.4,
        "orange: {:?}",
        border_of(&gpu, 0)
    );
    assert_ne!(border_of(&gpu, 0), border_of(&gpu, 1));

    // Fit: exposure = -log2(peak); the gradient itself is untouched.
    gpu.world_mut().trigger(Activate { entity: ids.fit });
    let e = gpu.world().get::<GradientEditor>(root).unwrap().exposure;
    assert!((e + 5f32.log2()).abs() < 0.01, "{e}");
    assert_eq!(
        gpu.world().get::<GradientEditor>(root).unwrap().gradient,
        hdr,
        "the stops keep their values"
    );
    gpu.update_n(3);
    assert!(
        text_of(&mut gpu, "fits").is_some(),
        "nothing is clipped at the fitted exposure"
    );
    // The field sets it too.
    gpu.world_mut().trigger(ValueChange {
        source: ids.exposure,
        value: -1.0f32,
        is_final: true,
    });
    assert_eq!(
        gpu.world().get::<GradientEditor>(root).unwrap().exposure,
        -1.0
    );
    assert!(
        !gpu.world()
            .get::<GradientEditor>(root)
            .unwrap()
            .history()
            .can_undo(),
        "the exposure is not an edit of the gradient"
    );
}

/// The strip's orange band marks the clipped part, and the exposure takes it away.
#[test]
fn the_strip_marks_what_it_clips_and_the_exposure_brings_it_back() {
    let Some(mut gpu) = ctx("the_strip_marks_what_it_clips_and_the_exposure_brings_it_back") else {
        return;
    };
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            320,
            160,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let cam = gpu.spawn((
        Camera2d,
        RenderTarget::Image(ImageRenderTarget {
            handle: target.clone(),
            scale_factor: 1.0,
        }),
    ));
    let r = gpu.spawn((
        Node {
            width: Val::Px(320.0),
            height: Val::Px(160.0),
            flex_direction: FlexDirection::Column,
            ..default()
        },
        UiTargetCamera(cam),
    ));
    let ids = with_commands(&mut gpu, |c, f| {
        spawn_gradient_editor(
            c,
            f,
            r,
            ParticleGradient::constant(LinearRgba::new(5.0, 2.0, 0.5, 1.0)),
        )
    });
    let orange = |p: [u8; 4]| p[0] > 230 && (90..190).contains(&p[1]) && p[2] < 70;
    let count = |gpu: &mut GpuTestContext, f: &dyn Fn([u8; 4]) -> bool| {
        let img = gpu.capture_target(&target);
        let mut n = 0;
        for y in 0..160 {
            for x in 0..320 {
                if f(img.pixel(x, y)) {
                    n += 1;
                }
            }
        }
        n
    };
    // At exposure 0: a band of orange along the top of the clipped strip, and clipped yellow-white
    // under it (the red and green channels clamp to 1; blue 0.5 shows as mid).
    let band = count(&mut gpu, &orange);
    assert!(band > 300, "the orange band is drawn ({band} px)");
    let clipped_yellow = count(&mut gpu, &|p| {
        p[0] > 240 && p[1] > 240 && p[2] > 150 && p[2] < 230
    });
    assert!(
        clipped_yellow > 1000,
        "clamped colour under the band ({clipped_yellow} px)"
    );
    // At the fitted exposure nothing is clipped: no band, and the colour is the real ratio
    // (1.0, 0.4, 0.1 in linear: green well below red).
    gpu.world_mut()
        .get_mut::<GradientEditor>(ids.root)
        .unwrap()
        .exposure = -5f32.log2();
    gpu.update_n(3);
    assert_eq!(
        count(&mut gpu, &orange),
        0,
        "no clipped band at the fitted exposure"
    );
    let ratio = count(&mut gpu, &|p| {
        p[0] > 240 && (140..200).contains(&p[1]) && p[2] < 120
    });
    assert!(ratio > 1000, "the 5 : 2 : 0.5 ratio shows ({ratio} px)");
}
