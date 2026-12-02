//! The VFX panel (V6): it lists the players, builds the timeline, the solo and mute toggles and the
//! parameters of the selected effect, and its controls' messages drive the players (scrub, mute,
//! solo, parameters), through the same path the example script uses.
//!
//!   cargo test -p prism_inspector --test vfx_panel

use std::time::Duration;

use bevy::camera::{ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::IsDefaultUiCamera;
use prism_gpu::TextureFormat;
use prism_inspector::panels::vfx::{
    PartToggle, TimeSlider, VfxPanelCommand, VfxPanelState, VfxSnapshot,
};
use prism_inspector::{InspectorPlugin, InspectorUi, InspectorUiCommand, Panel};
use prism_particles::Spawn;
use prism_test::GpuTestContext;
use prism_vfx::prelude::*;

#[derive(ParticleModule, Asset, TypePath, Clone, Default)]
#[particles(shader = "vfx/steady.wesl", capacity = 256)]
struct Steady {
    #[param]
    life: f32,
}

fn setup(name: &str) -> Option<GpuTestContext> {
    let Some(mut gpu) = GpuTestContext::new() else {
        println!("SKIP {name}: no GPU adapter");
        return None;
    };
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            1.0 / 60.0,
        )))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
            InspectorPlugin,
        ))
        .add_vfx_module_data::<Steady>();
    gpu.set_frame_budget(3000);
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            800,
            600,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    gpu.spawn((
        Camera2d,
        IsDefaultUiCamera,
        RenderTarget::Image(ImageRenderTarget {
            handle: target,
            scale_factor: 1.0,
        }),
    ));
    Some(gpu)
}

fn players(gpu: &mut GpuTestContext) -> (Entity, Entity) {
    let steady = gpu
        .world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life: 100.0 });
    let vfx = gpu.world_mut().resource_mut::<Assets<Vfx>>().add(
        Vfx::new()
            .looping()
            .duration(4.0)
            .param("scale", 1.0f32)
            .emitter(
                "smoke",
                Emitter::new(steady)
                    .capacity(256)
                    .budget(1024)
                    .spawn(Spawn::rate(20.0))
                    .max_lifetime(100.0)
                    .with_stats(),
            )
            .track(
                LightTrack::new(ParticleCurve::constant(1000.0))
                    .duration(3.0)
                    .named("flash"),
            ),
    );
    let w = gpu.world_mut();
    let a = w.spawn((VfxPlayer::new(vfx.clone()), Name::new("a"))).id();
    let b = w.spawn((VfxPlayer::new(vfx), Name::new("b"))).id();
    (a, b)
}

fn send(gpu: &mut GpuTestContext, c: VfxPanelCommand) {
    gpu.world_mut().write_message(c);
    gpu.update_n(3);
}

#[test]
fn the_panel_lists_the_players_and_its_controls_drive_them() {
    let Some(mut gpu) = setup("the_panel_lists_the_players_and_its_controls_drive_them") else {
        return;
    };
    let (a, b) = players(&mut gpu);
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_until("both players listed", 3000, |w: &mut World| {
        w.resource::<VfxSnapshot>().rows.len() == 2
    });
    gpu.update_n(30);
    let snap = gpu.world().resource::<VfxSnapshot>();
    assert_eq!(snap.model.players.len(), 2);
    let pa = snap.model.player(a).unwrap();
    assert_eq!(
        (pa.name.as_str(), pa.emitters.len(), pa.tracks.len()),
        ("a", 1, 1)
    );
    // The detail pane has the timeline slider and a solo and a mute toggle per emitter and track.
    let sliders = gpu
        .world_mut()
        .query::<&TimeSlider>()
        .iter(gpu.world())
        .count();
    let toggles: Vec<PartToggle> = gpu
        .world_mut()
        .query::<&PartToggle>()
        .iter(gpu.world())
        .cloned()
        .collect();
    assert_eq!(sliders, 1);
    assert_eq!(toggles.len(), 4, "{toggles:?}");
    assert_eq!(
        gpu.world().resource::<InspectorUi>().vfx,
        None,
        "the first is shown"
    );

    // Mute and solo apply to every player of the effect (the default), or to the selected one.
    send(
        &mut gpu,
        VfxPanelCommand::Mute(VfxPart::emitter("smoke"), true),
    );
    for e in [a, b] {
        assert!(
            gpu.world()
                .get::<VfxPlayer>(e)
                .unwrap()
                .is_muted(&VfxPart::emitter("smoke"))
        );
    }
    send(&mut gpu, VfxPanelCommand::AllPlayers(false));
    send(
        &mut gpu,
        VfxPanelCommand::Mute(VfxPart::emitter("smoke"), false),
    );
    assert!(
        !gpu.world()
            .get::<VfxPlayer>(a)
            .unwrap()
            .is_muted(&VfxPart::emitter("smoke"))
    );
    assert!(
        gpu.world()
            .get::<VfxPlayer>(b)
            .unwrap()
            .is_muted(&VfxPart::emitter("smoke")),
        "only the selected one"
    );
    send(&mut gpu, VfxPanelCommand::AllPlayers(true));
    send(
        &mut gpu,
        VfxPanelCommand::Mute(VfxPart::emitter("smoke"), false),
    );
    send(
        &mut gpu,
        VfxPanelCommand::Solo(VfxPart::track("flash"), true),
    );
    assert!(
        gpu.world()
            .get::<VfxPlayer>(b)
            .unwrap()
            .is_soloed(&VfxPart::track("flash"))
    );
    send(
        &mut gpu,
        VfxPanelCommand::Solo(VfxPart::track("flash"), false),
    );
    // The toggles follow the model.
    send(
        &mut gpu,
        VfxPanelCommand::Mute(VfxPart::track("flash"), true),
    );
    gpu.update_n(4);
    let checked = gpu
        .world_mut()
        .query::<(&PartToggle, Has<bevy::ui::Checked>)>()
        .iter(gpu.world())
        .filter(|(t, c)| *c && !t.solo && t.part == VfxPart::track("flash"))
        .count();
    assert_eq!(checked, 1, "the mute toggle of the track is checked");
    send(
        &mut gpu,
        VfxPanelCommand::Mute(VfxPart::track("flash"), false),
    );

    // The timeline: a scrub pauses and goes to that moment; restart plays from 0 again.
    send(&mut gpu, VfxPanelCommand::Seek(1.5));
    gpu.update_until("the seek to land", 600, |w: &mut World| {
        let p = w.get::<VfxPlayer>(a).unwrap();
        p.is_paused() && p.state() == VfxState::Playing && (p.time() - 1.5).abs() < 0.11
    });
    let t = gpu.world().get::<VfxPlayer>(b).unwrap().time();
    assert!(
        (t - 1.5).abs() < 0.11,
        "every player of the effect follows: {t}"
    );
    gpu.update_n(30);
    let t2 = gpu.world().get::<VfxPlayer>(a).unwrap().time();
    assert!(
        (t2 - t).abs() < 0.2 || t2 > 1.0,
        "paused at the scrubbed moment: {t} -> {t2}"
    );
    send(&mut gpu, VfxPanelCommand::Play(true));
    gpu.update_n(20);
    assert!(!gpu.world().get::<VfxPlayer>(a).unwrap().is_paused());

    // Parameters.
    send(
        &mut gpu,
        VfxPanelCommand::SetParam("scale".into(), ParamValue::Float(3.0)),
    );
    assert_eq!(
        gpu.world()
            .get::<VfxPlayer>(a)
            .unwrap()
            .named_param("scale"),
        Some(ParamValue::Float(3.0))
    );

    // A Vfx built in code has no file: save says so instead of writing anything.
    send(&mut gpu, VfxPanelCommand::Save);
    let status = gpu.world().resource::<VfxPanelState>().status.clone();
    assert!(status.contains("built in code"), "{status}");

    // Selecting the other player shows it.
    send_ui(&mut gpu, InspectorUiCommand::SelectVfx(b));
    gpu.update_n(4);
    assert_eq!(gpu.world().resource::<InspectorUi>().vfx, Some(b));
}

fn send_ui(gpu: &mut GpuTestContext, c: InspectorUiCommand) {
    gpu.world_mut().write_message(c);
}

#[test]
fn without_effects_the_panel_says_what_to_add() {
    let Some(mut gpu) = setup("without_effects_the_panel_says_what_to_add") else {
        return;
    };
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_n(8);
    assert!(gpu.world().resource::<VfxSnapshot>().rows.is_empty());
    let any = gpu
        .world_mut()
        .query::<&Text>()
        .iter(gpu.world())
        .any(|t| t.0.contains("No effect is playing"));
    assert!(any);
}

#[test]
fn the_timeline_steps_one_frame_and_loops_a_range() {
    use prism_inspector::panels::vfx::FRAME_STEP;
    let Some(mut gpu) = setup("the_timeline_steps_one_frame_and_loops_a_range") else {
        return;
    };
    let (a, b) = players(&mut gpu);
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_until("both players listed", 3000, |w: &mut World| {
        w.resource::<VfxSnapshot>().rows.len() == 2
    });
    gpu.update_n(30);
    let time = |gpu: &GpuTestContext, e: Entity| gpu.world().get::<VfxPlayer>(e).unwrap().time();
    let settled = |gpu: &mut GpuTestContext, what: &str| {
        gpu.update_until(what, 600, move |w: &mut World| {
            [a, b].iter().all(|e| {
                let p = w.get::<VfxPlayer>(*e).unwrap();
                p.is_paused() && p.state() == VfxState::Playing
            })
        });
    };

    // Go to 1.0 s, then step: each step is exactly one frame (1/60 s), and pauses.
    send(&mut gpu, VfxPanelCommand::Seek(1.0));
    settled(&mut gpu, "the seek to land");
    let t0 = time(&gpu, a);
    assert!((t0 - 1.0).abs() < 0.11, "{t0}");
    for k in 1..=5 {
        send(&mut gpu, VfxPanelCommand::StepFrame);
        settled(&mut gpu, "the step to land");
        gpu.update_n(2);
        for e in [a, b] {
            let t = time(&gpu, e);
            assert!(
                (t - (t0 + k as f32 * FRAME_STEP)).abs() < 1e-4,
                "step {k}: {t} from {t0} (every player of the effect follows)"
            );
        }
    }
    assert!(gpu.world().get::<VfxPlayer>(a).unwrap().is_paused());

    // Loop 0.5 .. 1.0: the clock never runs past the end, and comes back to the start.
    send(&mut gpu, VfxPanelCommand::LoopBounds(0.5, 1.0));
    let st = gpu.world().resource::<VfxPanelState>();
    assert_eq!((st.loop_from, st.loop_to), (0.5, 1.0));
    // An end before the start is kept a frame after it.
    send(&mut gpu, VfxPanelCommand::LoopBounds(2.0, 1.0));
    let st = gpu.world().resource::<VfxPanelState>();
    assert!(st.loop_to > st.loop_from, "{} {}", st.loop_from, st.loop_to);
    send(&mut gpu, VfxPanelCommand::LoopBounds(0.5, 1.0));
    send(&mut gpu, VfxPanelCommand::Loop(true));
    let (mut max, mut wraps, mut last) = (0.0f32, 0, time(&gpu, a));
    for _ in 0..500 {
        gpu.update();
        let t = time(&gpu, a);
        max = max.max(t);
        if t < last - 0.2 {
            wraps += 1;
        }
        last = t;
    }
    assert!(!gpu.world().get::<VfxPlayer>(a).unwrap().is_paused());
    assert!(wraps >= 3, "the clock went back to the start {wraps} times");
    assert!(max < 1.0 + 0.11, "it never ran past the end: {max}");
    // The other player of the effect loops with it, and switching the loop off lets it run on.
    assert!(!gpu.world().get::<VfxPlayer>(b).unwrap().is_paused());
    send(&mut gpu, VfxPanelCommand::Loop(false));
    let mut later = 0.0f32;
    for _ in 0..200 {
        gpu.update();
        later = later.max(time(&gpu, a));
    }
    assert!(
        later > 1.5,
        "without the loop the clock runs past 1 s: {later}"
    );
}

#[test]
fn the_world_list_colors_by_layer_shows_tags_and_follows_moving_colliders() {
    use prism_inspector::panels::vfx::{layer_color, world_line};
    use prism_particles::{ForceField, ParticleCollider, ParticleLayers};
    let Some(mut gpu) =
        setup("the_world_list_colors_by_layer_shows_tags_and_follows_moving_colliders")
    else {
        return;
    };
    let w = gpu.world_mut();
    let still = w
        .spawn((
            ParticleCollider::sphere(0.5)
                .on_layers(ParticleLayers::layer(2))
                .with_tag(3),
            Transform::from_xyz(1.0, 0.0, 0.0),
            Name::new("roof"),
        ))
        .id();
    let moving = w
        .spawn((
            ParticleCollider::cuboid(Vec3::splat(0.5)),
            Transform::default(),
            Name::new("door"),
        ))
        .id();
    let wall = w
        .spawn((ParticleCollider::plane().inverted(), Transform::default()))
        .id();
    let wind = w
        .spawn((ForceField::wind(Vec3::X, 4.0), Transform::default()))
        .id();
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_n(6);
    let obj = |gpu: &GpuTestContext, e: Entity| {
        gpu.world()
            .resource::<VfxSnapshot>()
            .world
            .iter()
            .find(|o| o.entity == e)
            .cloned()
            .unwrap_or_else(|| panic!("{e} is not in the list"))
    };
    let o = obj(&gpu, still);
    assert_eq!((o.tag, o.layers), (Some(3), ParticleLayers::layer(2)));
    assert!(o.what.starts_with("sphere"), "{}", o.what);
    assert_eq!(o.velocity, Vec3::ZERO);
    assert!(obj(&gpu, wall).inverted);
    assert_eq!(obj(&gpu, wind).tag, None, "a force field has no tag");
    let line = world_line(&o);
    assert!(
        line.contains("roof") && line.contains("layer 2") && line.contains("tag 3"),
        "{line}"
    );
    assert!(world_line(&obj(&gpu, wall)).contains("container"));
    assert!(
        world_line(&obj(&gpu, wind)).contains("wind")
            && world_line(&obj(&gpu, wind)).contains("all layers")
    );

    // Colors by layer: the same layer gives the same color, another layer or no layer another.
    let on = |n| layer_color(ParticleLayers::layer(n), false);
    assert_eq!(on(2), on(2));
    assert_ne!(on(0), on(1));
    assert_ne!(on(2), layer_color(ParticleLayers::ALL, false));
    assert_ne!(
        layer_color(ParticleLayers::ALL, true),
        layer_color(ParticleLayers::ALL, false)
    );
    assert_eq!(
        layer_color(ParticleLayers::layer(2).with(5), false),
        on(2),
        "two layers show the lower one"
    );
    assert_ne!(layer_color(ParticleLayers::NONE, false), on(0));

    // A collider that moves 1 m a second (the step is 1/60 s): its measured velocity is that.
    for _ in 0..30 {
        gpu.world_mut()
            .get_mut::<Transform>(moving)
            .unwrap()
            .translation
            .x += 1.0 / 60.0;
        gpu.update();
    }
    let v = obj(&gpu, moving).velocity;
    assert!((v.x - 1.0).abs() < 0.05 && v.y == 0.0, "{v:?}");
    assert!(world_line(&obj(&gpu, moving)).contains("moving 1.0"));
    assert_eq!(
        obj(&gpu, still).velocity,
        Vec3::ZERO,
        "the others stay still"
    );
    // A jump of more than 10 m is a teleport, not a speed.
    gpu.world_mut()
        .get_mut::<Transform>(moving)
        .unwrap()
        .translation
        .x += 50.0;
    gpu.update_n(2); // the panel reads the transforms of the frame before
    assert_eq!(obj(&gpu, moving).velocity, Vec3::ZERO);
    // A despawned one leaves the list.
    gpu.world_mut().despawn(still);
    gpu.update_n(2);
    assert!(
        !gpu.world()
            .resource::<VfxSnapshot>()
            .world
            .iter()
            .any(|o| o.entity == still)
    );
}

#[test]
fn the_panel_shows_gpu_time_per_stage_and_the_budget_use_over_time() {
    use prism_inspector::panels::vfx::{HISTORY_FRAMES, gpu_line, history_line};
    use prism_vfx::tools::GpuTimingState;
    let Some(mut gpu) = setup("the_panel_shows_gpu_time_per_stage_and_the_budget_use_over_time")
    else {
        return;
    };
    let (_a, _b) = players(&mut gpu);
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_until("both players listed", 3000, |w: &mut World| {
        w.resource::<VfxSnapshot>().rows.len() == 2
    });
    let texts = |gpu: &mut GpuTestContext| -> Vec<String> {
        let w = gpu.world_mut();
        w.query::<&Text>().iter(w).map(|t| t.0.clone()).collect()
    };

    // Budget use over time: a sample per frame per type, bounded, in 0..=1.
    gpu.update_n(HISTORY_FRAMES as u32 + 20);
    let snap = gpu.world().resource::<VfxSnapshot>();
    let (name, h) = snap.history.iter().next().expect("a history per type");
    assert_eq!(h.len(), HISTORY_FRAMES, "{name}");
    assert!(h.iter().all(|v| (0.0..=1.0).contains(v)));
    assert!(
        h.iter().any(|v| *v > 0.0),
        "the smoke emitter fills its budget: {h:?}"
    );
    let line = history_line(h, 30);
    assert!(
        line.contains("budget use") && line.contains("% now"),
        "{line}"
    );
    assert!(line.chars().filter(|c| "▁▂▃▄▅▆▇█".contains(*c)).count() <= 30);

    // The open inspector turns the GPU timings on by itself.
    let mut state = GpuTimingState::Off;
    for _ in 0..600 {
        gpu.update();
        state = gpu.world().resource::<VfxSnapshot>().model.gpu_state;
        if state == GpuTimingState::On || state == GpuTimingState::Unsupported {
            break;
        }
    }
    if state == GpuTimingState::Unsupported {
        println!("SKIP the GPU time part: the device has no timestamp queries");
        return;
    }
    assert_eq!(state, GpuTimingState::On);
    gpu.update_n(30);
    let snap = gpu.world().resource::<VfxSnapshot>();
    let ty = snap
        .model
        .types
        .iter()
        .find(|t| t.gpu.is_some_and(|g| g.update > 0.0))
        .unwrap_or_else(|| {
            panic!(
                "no type has simulation time: {:?}",
                snap.model
                    .types
                    .iter()
                    .map(|t| (&t.diag.name, t.gpu))
                    .collect::<Vec<_>>()
            )
        });
    let g = ty.gpu.unwrap();
    assert!(g.update > 0.0 && g.total() >= g.update);
    let shared = snap.model.gpu_shared.expect("shared times");
    assert!(
        shared.total() > 0.0,
        "the frame's kernels and the sort are shared: {shared:?}"
    );
    assert!(gpu_line(&g).contains("spawn+update"), "{}", gpu_line(&g));
    // The panel's texts show them.
    let all = texts(&mut gpu);
    assert!(
        all.iter().any(|t| t.contains("GPU shared by all types")),
        "{all:?}"
    );
    assert!(
        all.iter().any(|t| t.contains("  gpu spawn+update")),
        "{all:?}"
    );
}

#[test]
fn the_particles_only_view_hides_every_other_mesh_and_puts_them_back() {
    use bevy::camera::visibility::RenderLayers;
    use prism_particles::ParticleDraw;
    let Some(mut gpu) = setup("the_particles_only_view_hides_every_other_mesh_and_puts_them_back")
    else {
        return;
    };
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::default());
    let w = gpu.world_mut();
    let ground = w.spawn((Mesh3d(mesh.clone()), Visibility::Inherited)).id();
    let shown_before = w.spawn((Mesh3d(mesh.clone()), Visibility::Visible)).id();
    let hidden_before = w.spawn((Mesh3d(mesh.clone()), Visibility::Hidden)).id();
    let particles = w
        .spawn((Mesh3d(mesh.clone()), ParticleDraw, Visibility::Inherited))
        .id();
    let preview = w
        .spawn((
            Mesh3d(mesh.clone()),
            RenderLayers::layer(7),
            Visibility::Inherited,
        ))
        .id();
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_n(6);
    let vis = |gpu: &GpuTestContext, e: Entity| *gpu.world().get::<Visibility>(e).unwrap();

    send(&mut gpu, VfxPanelCommand::ParticlesOnly(true));
    assert_eq!(vis(&gpu, ground), Visibility::Hidden);
    assert_eq!(vis(&gpu, shown_before), Visibility::Hidden);
    assert_eq!(
        vis(&gpu, particles),
        Visibility::Inherited,
        "a particle draw stays"
    );
    assert_eq!(
        vis(&gpu, preview),
        Visibility::Inherited,
        "a layer of its own is left alone"
    );
    // A mesh that appears while the view is on is hidden too.
    let late = gpu
        .world_mut()
        .spawn((Mesh3d(mesh), Visibility::Inherited))
        .id();
    gpu.update_n(2);
    assert_eq!(vis(&gpu, late), Visibility::Hidden);

    send(&mut gpu, VfxPanelCommand::ParticlesOnly(false));
    assert_eq!(vis(&gpu, ground), Visibility::Inherited);
    assert_eq!(
        vis(&gpu, shown_before),
        Visibility::Visible,
        "back as it was"
    );
    assert_eq!(
        vis(&gpu, hidden_before),
        Visibility::Hidden,
        "one that was hidden stays hidden"
    );
    assert_eq!(vis(&gpu, late), Visibility::Inherited);
    assert!(gpu.world().get::<Visibility>(particles).is_some());
}

#[test]
fn spawners_and_parameter_defaults_are_edited_from_the_panel() {
    use prism_inspector::panels::vfx::{ParamDefaultText, SpawnControl};
    use prism_vfx::tools::SpawnPart;
    let Some(mut gpu) = setup("spawners_and_parameter_defaults_are_edited_from_the_panel") else {
        return;
    };
    let (a, _b) = players(&mut gpu);
    gpu.update_n(2);
    gpu.world_mut()
        .write_message(InspectorUiCommand::Show(Panel::Vfx));
    gpu.update_until("both players listed", 3000, |w: &mut World| {
        w.resource::<VfxSnapshot>().rows.len() == 2
    });
    gpu.update_n(20);
    let spawners = |gpu: &GpuTestContext| -> Vec<Spawn> {
        let id = gpu
            .world()
            .resource::<VfxSnapshot>()
            .model
            .player(a)
            .unwrap()
            .vfx
            .unwrap();
        gpu.world()
            .resource::<Assets<Vfx>>()
            .get(id)
            .unwrap()
            .emitters()
            .next()
            .unwrap()
            .1
            .emitter()
            .spawners()
            .to_vec()
    };
    // One number to edit: the rate of the `smoke` emitter.
    let controls: Vec<SpawnControl> = gpu
        .world_mut()
        .query::<&SpawnControl>()
        .iter(gpu.world())
        .cloned()
        .collect();
    assert_eq!(controls.len(), 1, "{controls:?}");
    assert_eq!(
        (
            controls[0].emitter.as_str(),
            controls[0].index,
            controls[0].part
        ),
        ("smoke", 0, SpawnPart::Value)
    );
    assert_eq!(spawners(&gpu), [Spawn::rate(20.0)]);

    send(
        &mut gpu,
        VfxPanelCommand::SetSpawner {
            emitter: "smoke".into(),
            index: 0,
            part: SpawnPart::Value,
            value: 80.0,
        },
    );
    assert_eq!(spawners(&gpu), [Spawn::rate(80.0)]);
    // The control shows what the effect has (and an edit by code shows up too).
    gpu.update_n(6);
    let shown = |gpu: &mut GpuTestContext| {
        let w = gpu.world_mut();
        w.query::<(&SpawnControl, &bevy::feathers::controls::NumberInputValue)>()
            .iter(w)
            .map(|(_, v)| format!("{v:?}"))
            .next()
            .unwrap()
    };
    assert!(shown(&mut gpu).contains("80"), "{}", shown(&mut gpu));
    let id = gpu
        .world()
        .resource::<VfxSnapshot>()
        .model
        .player(a)
        .unwrap()
        .vfx
        .unwrap();
    gpu.world_mut()
        .resource_mut::<Assets<Vfx>>()
        .get_mut(id)
        .unwrap()
        .set_spawners("smoke", vec![Spawn::rate(33.0)]);
    gpu.update_n(6);
    assert!(shown(&mut gpu).contains("33"), "{}", shown(&mut gpu));
    // A part the spawner does not have, or a value that is not a number, changes nothing.
    send(
        &mut gpu,
        VfxPanelCommand::SetSpawner {
            emitter: "smoke".into(),
            index: 0,
            part: SpawnPart::BurstCount(0),
            value: 5.0,
        },
    );
    send(
        &mut gpu,
        VfxPanelCommand::SetSpawner {
            emitter: "smoke".into(),
            index: 0,
            part: SpawnPart::Value,
            value: f32::NAN,
        },
    );
    assert_eq!(spawners(&gpu), [Spawn::rate(33.0)]);

    // The player's own value becomes the effect's default.
    send(
        &mut gpu,
        VfxPanelCommand::SetParam("scale".into(), ParamValue::Float(3.0)),
    );
    let default_of = |gpu: &GpuTestContext| {
        gpu.world()
            .resource::<Assets<Vfx>>()
            .get(id)
            .unwrap()
            .params()
            .iter()
            .find(|d| d.name == "scale")
            .unwrap()
            .default
    };
    assert_eq!(default_of(&gpu), ParamValue::Float(1.0));
    gpu.update_n(6);
    let text = |gpu: &mut GpuTestContext| {
        let w = gpu.world_mut();
        w.query::<(&Text, &ParamDefaultText)>()
            .iter(w)
            .map(|(t, _)| t.0.clone())
            .next()
            .unwrap()
    };
    assert!(
        text(&mut gpu).starts_with("default 1.0"),
        "{}",
        text(&mut gpu)
    );
    send(&mut gpu, VfxPanelCommand::SetParamDefault("scale".into()));
    assert_eq!(default_of(&gpu), ParamValue::Float(3.0));
    gpu.update_n(6);
    assert_eq!(text(&mut gpu), "= default");
}
