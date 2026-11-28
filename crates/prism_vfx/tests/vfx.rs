//! Critérios do `prism_vfx` (`docs/phase-5-design.md` §5.3): contagem por taxa, burst que morre,
//! sub-emissor, ordem e colisão com a depth.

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

#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/steady.wesl", capacity = 4096)]
struct Steady {
    #[param]
    life: f32,
}

#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/shell.wesl", capacity = 2048)]
struct Shell {
    #[param]
    life: f32,
    #[param]
    speed: f32,
}

#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/rain.wesl", capacity = 8192, collide = Depth)]
struct Rain {
    #[param]
    gravity: f32,
}

/// O mesmo módulo, sem colisão (controle).
#[derive(VfxModule, Asset, TypePath, Clone)]
#[vfx(shader = "vfx/rain_free.wesl", capacity = 8192)]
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
        .add_vfx_module::<RainFree>();
    gpu.set_frame_budget(2000);
}

fn stats(gpu: &GpuTestContext, e: Entity) -> ParticleEffectStats {
    *gpu.world().get::<ParticleEffectStats>(e).expect("stats")
}

/// Espera as primeiras leituras (shaders carregados e o primeiro frame rodado).
fn warm(gpu: &mut GpuTestContext, e: Entity) {
    gpu.update_until("primeira leitura do efeito", 1200, |w: &mut World| {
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
        let want = rt.spawned_until(s.frame).expect("histórico");
        // taxa × tempo = vivas, ±1 frame (10 partículas a 600/s e 60 fps).
        assert!(
            (i64::from(s.alive) - want as i64).abs() <= 10,
            "frame {}: vivas {} vs pedidas {want}",
            s.frame,
            s.alive
        );
        checked += 1;
    }
    assert!(checked > 50, "só {checked} leituras");
    let s = stats(gpu, e);
    assert!(s.alive > 1000, "vivas {}", s.alive);
    println!(
        "vfx_spawn_count: {checked} leituras, vivas no fim {}",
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
    gpu.update_until("o burst morrer", 200, |w: &mut World| {
        w.get::<ParticleEffectStats>(e)
            .is_some_and(|s| s.alive == 0)
    });
    let after = stats(gpu, e).frame;
    // Continua em 0 e os slots voltaram à lista de mortos (um burst da capacidade cabe inteiro).
    gpu.update_n(10);
    assert_eq!(stats(gpu, e).alive, 0);
    gpu.world_mut().get_mut::<ParticleEffect>(e).unwrap().burst = 4096;
    gpu.update_until("segundo burst", 200, |w: &mut World| {
        w.get::<ParticleEffectStats>(e).is_some_and(|s| s.alive > 0)
    });
    assert_eq!(stats(gpu, e).alive, 4096, "capacidade inteira de volta");
    println!("vfx_burst_death: 500 → 0 no frame {after}; segundo burst 4096");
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
    for _ in 0..200 {
        gpu.update();
        let (p, c) = (stats(gpu, parent), stats(gpu, child));
        assert!(
            c.alive == 0 || c.alive == 300,
            "filhos {} (frame {})",
            c.alive,
            c.frame
        );
        if p.updates > 0 && p.alive == 0 && parent_zero.is_none() {
            parent_zero = Some(p.frame);
        }
        if c.alive == 300 && child_full.is_none() {
            child_full = Some(c.frame);
        }
        if parent_zero.is_some() && child_full.is_some() {
            break;
        }
    }
    let (pz, cf) = (
        parent_zero.expect("pai morreu"),
        child_full.expect("filhos"),
    );
    // Os filhos nascem no frame da morte (depois do update) e entram na contagem no seguinte.
    assert!(
        cf >= pz && cf <= pz + 1,
        "pai 0 no frame {pz}, filhos no {cf}"
    );
    gpu.update_n(20);
    let (p, c) = (stats(gpu, parent), stats(gpu, child));
    assert_eq!(c.alive, 300);
    // Contagem exata pelos contadores acumulados: 3 nascimentos por morte do pai.
    assert_eq!(
        (p.deaths, c.born),
        (100, 300),
        "mortes do pai e nascimentos dos filhos"
    );
    println!("vfx_sub_emitter: 100 mortes → 300 filhos (pai 0 no frame {pz}, filhos no {cf})");
}

/// Câmera offscreen olhando o chão de cima e de lado.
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
            .sort(VfxSort::BackToFront)
            .with_stats(),
        Transform::from_xyz(0.0, 1.0, 0.0),
    ));
    warm(gpu, e);
    let draw = gpu.world().get::<VfxBuffers>(e).unwrap().draw().clone();
    let mut frames = 0;
    let mut last = 0;
    for _ in 0..90 {
        gpu.update();
        let s = stats(gpu, e);
        if s.updates != last {
            last = s.updates;
            assert_eq!(s.inversions, 0, "inversões no frame {}", s.frame);
            frames += 1;
        }
    }
    assert!(frames > 30, "{frames} leituras");
    // A lista desenhada, lida de volta: a profundidade ao longo da câmera não cresce.
    let alive = stats(gpu, e).alive as usize;
    let xf = *gpu.world().get::<Transform>(cam).unwrap();
    let v: Vec<InstanceTransform> = gpu.read(&draw);
    let z: Vec<f32> = v[..alive.min(v.len())]
        .iter()
        .map(|i| (i.position_scale.truncate() - xf.translation).dot(*xf.forward()))
        .collect();
    assert!(z.len() > 1000, "{} desenhadas", z.len());
    let inv = z.windows(2).filter(|w| w[1] > w[0] + 1e-3).count();
    assert_eq!(inv, 0, "inversões de profundidade na lista desenhada");
    println!(
        "vfx_sort: {frames} leituras com 0 inversões; {} desenhadas em ordem",
        z.len()
    );
}

/// Vivas, fração delas abaixo do chão (y < −0,05) e o máximo de `tunnel` por frame.
fn rain_run<M: VfxModule>(gpu: &mut GpuTestContext, module: M, prepass: bool) -> (u32, f32, u32) {
    camera(gpu, prepass);
    floor(gpu);
    let h = gpu.world_mut().resource_mut::<Assets<M>>().add(module);
    let e = gpu.spawn((
        ParticleEffect::new(h)
            .spawn_rate(2000.0)
            .collision(VfxCollision {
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
        .get::<VfxBuffers>(e)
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
    println!("vfx_collide_depth: {alive} vivas, abaixo do chão {below:.4}, túnel máx. {tunnel}");
    assert!(alive > 1000, "vivas {alive}");
    assert_eq!(tunnel, 0, "partículas atravessaram o chão visto");
    assert_eq!(below, 0.0, "partículas vivas abaixo do chão");
}

#[prism_test]
fn vfx_collide_control(gpu: &mut GpuTestContext) {
    setup(gpu);
    // Controle: sem colisão, a chuva atravessa o chão.
    let (alive, below, _) = rain_run(gpu, RainFree { gravity: 9.8 }, false);
    println!("vfx_collide_control: {alive} vivas, abaixo do chão {below:.3}");
    assert!(below > 0.3, "sem colisão, deviam cair: {below}");
}
