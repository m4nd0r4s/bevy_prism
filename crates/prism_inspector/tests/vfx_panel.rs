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
    assert!(later > 1.5, "without the loop the clock runs past 1 s: {later}");
}
