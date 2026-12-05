//! `prism_vfx` criteria (`docs/phase-5-design.md` §5.3): rate-based count, a burst that dies,
//! sub-emitter, ordering and depth collision.
#![allow(deprecated)] // these tests drive the `ParticleEffect` wrapper

use std::time::Duration;

use bevy::camera::RenderTarget;
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_gpu::TextureFormat;
use prism_instances::InstanceTransform;
use prism_test::{GpuTestContext, prism_test};
use prism_vfx::VfxRuntime;
use prism_vfx::prelude::*;
use prism_vfx::types::ParticleCore;

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/steady.wesl", capacity = 4096)]
struct Steady {
    #[param]
    life: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/shell.wesl", capacity = 2048)]
struct Shell {
    #[param]
    life: f32,
    #[param]
    speed: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/rain.wesl", capacity = 8192, collide = Depth)]
struct Rain {
    #[param]
    gravity: f32,
}

/// The rain with an `on_collide` hook for the depth collision.
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/rain_hook.wesl", capacity = 8192, collide = Depth, on_collide)]
struct RainHook {
    #[param]
    gravity: f32,
}

/// The same module, without collision (control).
#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/rain_free.wesl", capacity = 8192)]
struct RainFree {
    #[param]
    gravity: f32,
}

const DT: f32 = 1.0 / 60.0;

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
            DT,
        )))
        .add_plugins((
            prism_std::PrismStdPlugin,
            prism_instances::PrismInstancesPlugin,
            prism_material::PrismMaterialPlugin,
            prism_vfx::PrismVfxPlugin,
        ))
        .add_vfx_module::<Steady>()
        .add_vfx_module::<Shell>()
        .add_vfx_module::<Rain>()
        .add_vfx_module::<RainHook>()
        .add_vfx_module::<RainFree>();
    gpu.set_frame_budget(2000);
}

fn stats(gpu: &GpuTestContext, e: Entity) -> ParticleEffectStats {
    *gpu.world().get::<ParticleEffectStats>(e).expect("stats")
}

/// Waits for the first readbacks (shaders loaded and the first frame run).
fn warm(gpu: &mut GpuTestContext, e: Entity) {
    gpu.update_until("first readback of the effect", 1200, |w: &mut World| {
        w.get::<ParticleEffectStats>(e)
            .is_some_and(|s| s.updates > 0 && s.alive > 0)
    });
}

#[prism_test]
fn vfx_spawn_count(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life: 1000.0 });
    let e = gpu.spawn(ParticleEffect::new(h).spawn_rate(600.0).with_stats());
    warm(gpu, e);
    let mut checked = 0;
    let mut last = 0;
    for _ in 0..120 {
        gpu.update();
        let s = stats(gpu, e);
        if s.updates == last {
            continue;
        }
        last = s.updates;
        let rt = gpu.world().get::<VfxRuntime>(e).expect("runtime");
        let want = rt.spawned_until(s.frame).expect("history");
        // rate × time = alive, ±1 frame (10 particles at 600/s and 60 fps).
        assert!(
            (i64::from(s.alive) - want as i64).abs() <= 10,
            "frame {}: alive {} vs requested {want}",
            s.frame,
            s.alive
        );
        checked += 1;
    }
    assert!(checked > 50, "only {checked} readbacks");
    let s = stats(gpu, e);
    assert!(s.alive > 1000, "alive {}", s.alive);
    println!(
        "vfx_spawn_count: {checked} readbacks, alive at the end {}",
        s.alive
    );
}

#[prism_test]
fn vfx_burst_death(gpu: &mut GpuTestContext) {
    setup(gpu);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life: 0.5 });
    let e = gpu.spawn(ParticleEffect::new(h).burst(500).with_stats());
    warm(gpu, e);
    assert_eq!(stats(gpu, e).alive, 500);
    gpu.update_until("the burst to die", 200, |w: &mut World| {
        w.get::<ParticleEffectStats>(e)
            .is_some_and(|s| s.alive == 0)
    });
    let after = stats(gpu, e).frame;
    // Stays at 0 and the slots went back to the dead list (a full-capacity burst fits entirely).
    gpu.update_n(10);
    assert_eq!(stats(gpu, e).alive, 0);
    gpu.world_mut().get_mut::<ParticleEffect>(e).unwrap().burst = 4096;
    gpu.update_until("second burst", 200, |w: &mut World| {
        w.get::<ParticleEffectStats>(e).is_some_and(|s| s.alive > 0)
    });
    assert_eq!(stats(gpu, e).alive, 4096, "full capacity back");
    println!("vfx_burst_death: 500 → 0 at frame {after}; second burst 4096");
}

#[prism_test]
fn vfx_sub_emitter(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (hp, hc) = {
        let mut a = gpu.world_mut().resource_mut::<Assets<Shell>>();
        (
            a.add(Shell {
                life: 0.5,
                speed: 1.0,
            }),
            a.add(Shell {
                life: 1000.0,
                speed: 0.5,
            }),
        )
    };
    let parent = gpu.spawn(ParticleEffect::new(hp).burst(100).with_stats());
    let child = gpu.spawn(ParticleEffect::new(hc).on_death_of(parent, 3).with_stats());
    warm(gpu, parent);
    let mut parent_zero = None;
    let mut child_full = None;
    // The readbacks sample the simulation and how many frames pass between two of them depends
    // on the machine (an asynchronous GPU map), so the frame in which a count is *seen* can lag
    // the frame in which it *happened*. Remember the last sample before each change: the death
    // happened after the last sample with a live parent and no later than the first sample
    // without, and the children enter the count in the first child sample after the death.
    let (mut parent_last_alive, mut child_last_empty) = (0u32, 0u32);
    for _ in 0..200 {
        gpu.update();
        let (p, c) = (stats(gpu, parent), stats(gpu, child));
        assert!(
            c.alive == 0 || c.alive == 300,
            "children {} (frame {})",
            c.alive,
            c.frame
        );
        if p.updates > 0 && p.alive == 0 && parent_zero.is_none() {
            parent_zero = Some(p.frame);
        } else if p.alive > 0 && parent_zero.is_none() {
            parent_last_alive = p.frame;
        }
        if c.alive == 300 && child_full.is_none() {
            child_full = Some(c.frame);
        } else if c.alive == 0 && child_full.is_none() {
            child_last_empty = c.frame;
        }
        if parent_zero.is_some() && child_full.is_some() {
            break;
        }
    }
    let (pz, cf) = (
        parent_zero.expect("parent died"),
        child_full.expect("children"),
    );
    // Children spawn in the frame of the death D (after update) and a child sample shows them
    // from frame V = D or D + 1 (the old `pz <= cf <= pz + 1` with a readback every frame). The
    // death D lies in (parent_last_alive, pz] and the first full child sample cf is the first one
    // at or after V, so child_last_empty < V <= cf. Any V that fits all of this is consistent.
    let lo = (parent_last_alive + 1).max(child_last_empty + 1);
    let hi = (pz + 1).min(cf);
    assert!(
        lo <= hi,
        "parent alive at frame {parent_last_alive}, 0 at {pz}; children empty at \
         {child_last_empty}, 300 at {cf}"
    );
    gpu.update_n(20);
    let (p, c) = (stats(gpu, parent), stats(gpu, child));
    assert_eq!(c.alive, 300);
    // Exact count from the cumulative counters: 3 spawns per parent death.
    assert_eq!(
        (p.deaths, c.born),
        (100, 300),
        "parent deaths and child spawns"
    );
    println!(
        "vfx_sub_emitter: 100 deaths → 300 children (parent 0 at frame {pz}, children at {cf})"
    );
}

/// Offscreen camera looking at the floor from above and at an angle.
fn camera(gpu: &mut GpuTestContext, prepass: bool) -> Entity {
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            256,
            256,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let mut e = gpu.world_mut().spawn((
        Camera3d::default(),
        RenderTarget::Image(target.into()),
        Msaa::Off,
        Transform::from_xyz(0.0, 3.0, 6.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y),
    ));
    if prepass {
        e.insert((DepthPrepass, NormalPrepass));
    }
    e.id()
}

fn floor(gpu: &mut GpuTestContext) {
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Plane3d::default().mesh().size(40.0, 40.0));
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial::default());
    gpu.spawn((Mesh3d(mesh), MeshMaterial3d(mat)));
}

#[prism_test]
fn vfx_sort(gpu: &mut GpuTestContext) {
    setup(gpu);
    let cam = camera(gpu, false);
    let h = gpu.world_mut().resource_mut::<Assets<Shell>>().add(Shell {
        life: 3.0,
        speed: 2.0,
    });
    let e = gpu.spawn((
        ParticleEffect::new(h)
            .spawn_rate(3000.0)
            .sort(ParticleSort::BackToFront)
            .with_stats(),
        Transform::from_xyz(0.0, 1.0, 0.0),
    ));
    warm(gpu, e);
    let draw = gpu
        .world()
        .get::<ParticleBuffers>(e)
        .unwrap()
        .draw()
        .clone();
    let mut frames = 0;
    let mut last = 0;
    for _ in 0..90 {
        gpu.update();
        let s = stats(gpu, e);
        if s.updates != last {
            last = s.updates;
            assert_eq!(s.inversions, 0, "inversions at frame {}", s.frame);
            frames += 1;
        }
    }
    assert!(frames > 30, "{frames} readbacks");
    // The drawn list, read back: depth along the camera axis does not increase.
    let alive = stats(gpu, e).alive as usize;
    let xf = *gpu.world().get::<Transform>(cam).unwrap();
    let v: Vec<InstanceTransform> = gpu.read(&draw);
    let z: Vec<f32> = v[..alive.min(v.len())]
        .iter()
        .map(|i| (i.position_scale.truncate() - xf.translation).dot(*xf.forward()))
        .collect();
    assert!(z.len() > 1000, "{} drawn", z.len());
    let inv = z.windows(2).filter(|w| w[1] > w[0] + 1e-3).count();
    assert_eq!(inv, 0, "depth inversions in the drawn list");
    println!(
        "vfx_sort: {frames} readbacks with 0 inversions; {} drawn in order",
        z.len()
    );
}

/// Alive count, fraction of them below the floor (y < −0.05) and the max `tunnel` per frame.
fn rain_run<M: ParticleModule>(
    gpu: &mut GpuTestContext,
    module: M,
    prepass: bool,
) -> (u32, f32, u32) {
    camera(gpu, prepass);
    floor(gpu);
    let h = gpu.world_mut().resource_mut::<Assets<M>>().add(module);
    let e = gpu.spawn((
        ParticleEffect::new(h)
            .spawn_rate(2000.0)
            .collision(ParticleCollision {
                floor: Some(0.0),
                ..default()
            })
            .with_stats(),
        Transform::from_xyz(0.0, 2.5, 0.0),
    ));
    warm(gpu, e);
    let mut max_tunnel = 0;
    for _ in 0..150 {
        gpu.update();
        max_tunnel = max_tunnel.max(stats(gpu, e).tunnel);
    }
    let particles = gpu
        .world()
        .get::<ParticleBuffers>(e)
        .unwrap()
        .particles()
        .clone();
    let v: Vec<ParticleCore> = gpu.read(&particles);
    let alive: Vec<&ParticleCore> = v.iter().filter(|p| p.life > 0.0).collect();
    let below = alive.iter().filter(|p| p.pos.y < -0.05).count();
    (
        alive.len() as u32,
        below as f32 / alive.len().max(1) as f32,
        max_tunnel,
    )
}

#[prism_test]
fn vfx_collide_depth(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (alive, below, tunnel) = rain_run(gpu, Rain { gravity: 9.8 }, true);
    println!("vfx_collide_depth: {alive} alive, below floor {below:.4}, max tunnel {tunnel}");
    assert!(alive > 1000, "alive {alive}");
    assert_eq!(tunnel, 0, "particles passed through the visible floor");
    assert_eq!(below, 0.0, "live particles below the floor");
}

#[prism_test]
fn vfx_collide_control(gpu: &mut GpuTestContext) {
    setup(gpu);
    // Control: without collision, the rain passes through the floor.
    let (alive, below, _) = rain_run(gpu, RainFree { gravity: 9.8 }, false);
    println!("vfx_collide_control: {alive} alive, below floor {below:.3}");
    assert!(
        below > 0.3,
        "without collision, they should fall through: {below}"
    );
}

/// `on_collide` for the scene-depth collision (prism-9g0.33.3): the hook runs a frame after the
/// per-camera kernel moved the particle, with the contact's normal and the speed it hit with.
#[prism_test]
fn the_on_collide_hook_runs_for_the_depth_collision(gpu: &mut GpuTestContext) {
    setup(gpu);
    camera(gpu, true);
    floor(gpu);
    let h = gpu
        .world_mut()
        .resource_mut::<Assets<RainHook>>()
        .add(RainHook { gravity: 9.8 });
    let e = gpu.spawn((
        ParticleEffect::new(h)
            .spawn_rate(2000.0)
            .collision(ParticleCollision {
                floor: Some(0.0),
                bounce: 0.4,
                ..default()
            })
            .with_stats(),
        Transform::from_xyz(0.0, 2.5, 0.0),
    ));
    warm(gpu, e);
    gpu.update_n(180);
    let b = gpu.world().get::<ParticleBuffers>(e).unwrap().clone();
    let core: Vec<ParticleCore> = gpu.read(b.particles());
    let look: Vec<prism_vfx::types::ParticleLook> = gpu.read(&b.looks_as::<StdParticle>());
    let live: Vec<usize> = (0..core.len()).filter(|i| core[*i].life > 0.0).collect();
    // The drops that reached the floor (below 0.3 m) have all hit it, and the hook saw it; the
    // ones still in the air have not.
    let low: Vec<usize> = live
        .iter()
        .copied()
        .filter(|i| core[*i].pos.y < 0.3)
        .collect();
    let high: Vec<usize> = live
        .iter()
        .copied()
        .filter(|i| core[*i].pos.y > 1.0)
        .collect();
    let seen = low.iter().filter(|i| look[**i].custom.x >= 1.0).count();
    let early = high.iter().filter(|i| look[**i].custom.x > 0.0).count();
    let fast = low.iter().map(|i| look[*i].custom.y).fold(0.0f32, f32::max);
    let up = low.iter().filter(|i| look[**i].custom.z > 0.9).count();
    println!(
        "{} on the floor, {seen} seen by the hook (fastest hit {fast:.1} m/s, {up} with an up normal); {} in the air, {early} hooked",
        low.len(),
        high.len()
    );
    assert!(low.len() > 100, "{} drops on the floor", low.len());
    assert!(
        seen as f32 > 0.95 * low.len() as f32,
        "{seen} of {} on the floor were hooked",
        low.len()
    );
    assert_eq!(early, 0, "a drop in the air was hooked");
    assert!(fast > 4.0, "the hook sees the impact speed: {fast}");
    assert!(
        up as f32 > 0.9 * seen as f32,
        "the floor's normal points up: {up}"
    );
}
