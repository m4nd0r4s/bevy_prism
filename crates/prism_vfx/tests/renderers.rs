//! The particle renderers (VFX session V3), checked by pixels: stretched quads follow the velocity,
//! oriented quads face their `axis`, mesh particles are turned to it, a ribbon joins the points that
//! share an id (and not two ribbons), lit particles respond to the light, and a sorted type draws
//! its own order in each camera. Offscreen, no tone mapping, time frozen for the captures.

use std::time::Duration;

use bevy::camera::RenderTarget;
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use prism_gpu::TextureFormat;
use prism_particles::{Bounds, DefineError, Spawn};
use prism_test::{GpuTestContext, Rgba8Image, prism_test};
use prism_vfx::prelude::*;

#[derive(ParticleLayout, Clone, Copy)]
struct ShapesLayout {
    #[particle(position)]
    pos: Vec3,
    #[particle(velocity)]
    vel: Vec3,
    #[particle(age)]
    age: f32,
    #[particle(lifetime)]
    life: f32,
    #[particle(size)]
    size: f32,
    #[particle(color)]
    color: Vec4,
    #[particle(rotation)]
    rotation: f32,
    #[particle(axis)]
    axis: Vec3,
    #[particle(frame)]
    frame: f32,
    #[particle(mesh_index)]
    mesh_index: u32,
    #[particle(ribbon_id)]
    trail: u32,
    #[particle(ribbon_order)]
    seq: u32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(layout = ShapesLayout, shader = "vfx/shapes.wesl", capacity = 16, integrate = false)]
struct Shapes {
    #[param]
    mode: f32,
}

#[derive(ParticleModule, Asset, TypePath, Clone)]
#[particles(shader = "vfx/steady.wesl", capacity = 16)]
struct Steady {
    #[param]
    life: f32,
}

const DT: f32 = 1.0 / 60.0;
const SIZE: u32 = 256;
/// Pixels per meter at the origin (the camera is 6 m away, 45° vertical FOV).
const PX_PER_M: f32 = SIZE as f32 / (2.0 * 6.0 * 0.414_213_57);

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
        .add_vfx_module::<Shapes>()
        .add_vfx_module::<Steady>();
    gpu.set_frame_budget(3000);
}

/// An offscreen camera looking at the origin from `position`, no tone mapping.
fn camera(gpu: &mut GpuTestContext, position: Vec3, order: isize) -> (Entity, Handle<Image>) {
    let target = gpu
        .world_mut()
        .resource_mut::<Assets<Image>>()
        .add(Image::new_target_texture(
            SIZE,
            SIZE,
            TextureFormat::Rgba8UnormSrgb,
            None,
        ));
    let e = gpu
        .world_mut()
        .spawn((
            Camera3d::default(),
            Camera {
                order,
                clear_color: ClearColorConfig::Custom(Color::BLACK),
                ..default()
            },
            RenderTarget::Image(target.clone().into()),
            Msaa::Off,
            Tonemapping::None,
            DebandDither::Disabled,
            Transform::from_translation(position).looking_at(Vec3::ZERO, Vec3::Y),
        ))
        .id();
    (e, target)
}

/// Defines the type `name` (the `Shapes` module in scene `mode`, `n` particles in one burst) with
/// the renderer, and plays it.
fn play(
    gpu: &mut GpuTestContext,
    name: &'static str,
    mode: f32,
    n: u32,
    sort: ParticleSort,
    render: ParticleRender,
) -> EmitterType {
    play_with(gpu, name, mode, n, sort, render, |e| e)
}

/// [`play`], with a say in the emitter.
fn play_with(
    gpu: &mut GpuTestContext,
    name: &'static str,
    mode: f32,
    n: u32,
    sort: ParticleSort,
    render: ParticleRender,
    tune: impl FnOnce(Emitter) -> Emitter,
) -> EmitterType {
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<Shapes>>()
        .add(Shapes { mode });
    let ty = EmitterType::new(name);
    let defined = gpu.world_mut().resource_mut::<ParticleTypes>().define(
        &ty,
        tune(
            Emitter::new(module)
                .capacity(16)
                .spawn(Spawn::burst(n))
                .render(render)
                .sort(sort)
                .with_stats(),
        ),
    );
    defined.expect("the renderer fits the layout");
    let set = gpu
        .world_mut()
        .resource_mut::<Assets<EmitterSet>>()
        .add(EmitterSet::single_of(ty));
    gpu.spawn((VfxPlayer::new(set), Transform::IDENTITY));
    ty
}

/// Waits for the shaders and the burst, then freezes time.
fn settle(gpu: &mut GpuTestContext, name: &'static str, alive: u32) {
    gpu.update_until("the burst", 2400, move |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get(name)
            .is_some_and(|t| t.drawn == alive)
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(6);
}

fn std_material(gpu: &mut GpuTestContext) -> Handle<StdParticleMaterial> {
    gpu.world_mut()
        .resource_mut::<Assets<StdParticleMaterial>>()
        .add(StdParticleMaterial::default())
}

/// Bounding box `(x0, y0, x1, y1)` and count of the bright pixels (red above 128) in the columns
/// `cols`; `None` if there are none.
fn bright(img: &Rgba8Image, cols: std::ops::Range<u32>) -> Option<(u32, u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32, u32)> = None;
    for y in 0..SIZE {
        for x in cols.clone() {
            if img.pixel(x, y)[0] > 128 {
                b = Some(match b {
                    None => (x, y, x, y, 1),
                    Some((x0, y0, x1, y1, n)) => {
                        (x0.min(x), y0.min(y), x1.max(x), y1.max(y), n + 1)
                    }
                });
            }
        }
    }
    b
}

fn extent(b: (u32, u32, u32, u32, u32)) -> (u32, u32) {
    (b.2 - b.0 + 1, b.3 - b.1 + 1)
}

fn px(x_m: f32) -> u32 {
    (SIZE as f32 / 2.0 + x_m * PX_PER_M) as u32
}

#[prism_test]
fn stretched_quads_follow_the_velocity(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    let stretch = Stretch {
        velocity_scale: 0.1,
        min_length: 0.0,
        max_length: 5.0,
    };
    play(
        gpu,
        "stretched",
        0.0,
        2,
        ParticleSort::None,
        ParticleRender::stretched(mat, stretch),
    );
    settle(gpu, "stretched", 2);
    let img = gpu.capture_target(&target);
    let left = extent(bright(&img, 0..SIZE / 2).expect("the horizontal particle is drawn"));
    let right = extent(bright(&img, SIZE / 2..SIZE).expect("the vertical particle is drawn"));
    println!("horizontal mover {left:?}, vertical mover {right:?}");
    // Speed 8 m/s * 0.1 s = 0.8 m long, 0.2 m wide.
    assert!(left.0 > 3 * left.1, "elongated along X: {left:?}");
    assert!(right.1 > 3 * right.0, "elongated along Y: {right:?}");
    // About 0.8 m of length, less the soft edge.
    let len = left.0 as f32 / PX_PER_M;
    assert!((0.45..0.85).contains(&len), "length {len} m");
}

#[prism_test]
fn oriented_quads_face_their_axis(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    play(
        gpu,
        "oriented",
        1.0,
        2,
        ParticleSort::None,
        ParticleRender::oriented(mat),
    );
    settle(gpu, "oriented", 2);
    let img = gpu.capture_target(&target);
    let facing = bright(&img, 0..SIZE / 2).expect("the quad facing the camera is drawn");
    let edge_on = bright(&img, SIZE / 2..SIZE);
    println!("facing {facing:?}, edge-on {edge_on:?}");
    assert!(facing.4 > 600, "{facing:?}");
    assert!(
        edge_on.is_none_or(|b| b.4 < 40),
        "a quad seen edge-on has no area: {edge_on:?}"
    );
}

/// Lit pixels (red above 128) of image column `x`: how thick the strip is there, in pixels.
fn thickness(img: &Rgba8Image, x: u32) -> u32 {
    (0..SIZE).filter(|y| img.pixel(x, *y)[0] > 128).count() as u32
}

/// A ribbon with a sharp turn keeps its width through the join (mitered), instead of pinching to a
/// hairline where the direction changes (prism-9g0.37).
#[prism_test]
fn a_sharp_turn_does_not_pinch_the_ribbon(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    play(
        gpu,
        "zigzag",
        7.0,
        3,
        ParticleSort::None,
        ParticleRender::ribbon(mat),
    );
    settle(gpu, "zigzag", 3);
    let img = gpu.capture_target(&target);
    // The V's tip is at x = 0. A strip 0.3 m wide, slanted 53 degrees, is 0.5 m tall in a column
    // (the soft edges take a little of it); pinched at the join it would be about 0.3 m.
    let (at_join, beside) = (thickness(&img, px(0.0)), thickness(&img, px(0.25)));
    println!("column at the join {at_join} px, a quarter meter beside {beside} px");
    assert!(
        at_join as f32 / PX_PER_M > 0.38,
        "the join keeps the width: {at_join} px at it, {beside} px beside it"
    );
    assert!(
        beside as f32 / PX_PER_M > 0.38,
        "and so does the segment: {beside} px"
    );
}

/// `ribbon_flat`: the strip lies in the plane of the points' `axis`, so the one with `+Z` faces
/// the camera and the one with `+Y` is a line from where it looks.
#[prism_test]
fn a_flat_ribbon_keeps_its_plane(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    play(
        gpu,
        "flat_ribbons",
        8.0,
        6,
        ParticleSort::None,
        ParticleRender::ribbon_flat(mat),
    );
    settle(gpu, "flat_ribbons", 6);
    let img = gpu.capture_target(&target);
    let row_of = |y_m: f32| (SIZE as f32 / 2.0 - y_m * PX_PER_M) as u32;
    let band = |y_m: f32| -> u32 {
        // Lit pixels in the column at x = 0, within 0.5 m of the ribbon's height.
        (row_of(y_m + 0.5)..row_of(y_m - 0.5))
            .filter(|y| img.pixel(px(0.0), *y)[0] > 128)
            .count() as u32
    };
    let (facing, edge_on) = (band(0.9), band(-0.9));
    println!("facing the camera {facing} px thick, edge-on {edge_on} px");
    assert!(facing as f32 / PX_PER_M > 0.28, "0.4 m wide: {facing} px");
    assert!(edge_on <= 3, "a line seen edge-on: {edge_on} px");
}

#[prism_test]
fn a_mesh_particle_is_turned_to_its_axis(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    let mesh = gpu
        .world_mut()
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(0.2, 1.0, 0.2));
    play(
        gpu,
        "meshes",
        2.0,
        2,
        ParticleSort::None,
        ParticleRender::mesh(mesh, mat),
    );
    settle(gpu, "meshes", 2);
    let img = gpu.capture_target(&target);
    let along_x = extent(bright(&img, 0..SIZE / 2).expect("the first mesh is drawn"));
    let along_y = extent(bright(&img, SIZE / 2..SIZE).expect("the second mesh is drawn"));
    println!("axis +X: {along_x:?}, axis +Y: {along_y:?}");
    assert!(along_x.0 > 3 * along_x.1, "lies along X: {along_x:?}");
    assert!(along_y.1 > 3 * along_y.0, "stands along Y: {along_y:?}");
    // 1.2 m long.
    let len = along_x.0 as f32 / PX_PER_M;
    assert!((1.0..1.35).contains(&len), "length {len} m");
}

/// Several meshes in one draw: three particles of one type, each picks its mesh through
/// `mesh_index` (a tall bar, a wide bar, a cube), and the other meshes of the merged draw do not
/// show (prism-9g0.36).
#[prism_test]
fn one_draw_can_hold_several_meshes(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    let (tall, wide, cube) = {
        let mut meshes = gpu.world_mut().resource_mut::<Assets<Mesh>>();
        (
            meshes.add(Cuboid::new(0.2, 1.0, 0.2)),
            meshes.add(Cuboid::new(1.0, 0.2, 0.2)),
            meshes.add(Cuboid::new(0.4, 0.4, 0.4)),
        )
    };
    play(
        gpu,
        "merged_meshes",
        6.0,
        3,
        ParticleSort::None,
        ParticleRender::meshes([tall, wide, cube], mat),
    );
    settle(gpu, "merged_meshes", 3);
    let img = gpu.capture_target(&target);
    // Particles at x = -1.2, 0 and +1.2 m.
    let third = |x_m: f32| px(x_m - 0.6)..px(x_m + 0.6);
    let first = extent(bright(&img, third(-1.2)).expect("mesh 0 is drawn"));
    let second = extent(bright(&img, third(0.0)).expect("mesh 1 is drawn"));
    let last = extent(bright(&img, third(1.2)).expect("mesh 2 is drawn"));
    println!("mesh 0 {first:?}, mesh 1 {second:?}, mesh 2 {last:?}");
    assert!(first.1 > 3 * first.0, "mesh 0 is the tall bar: {first:?}");
    assert!(
        second.0 > 3 * second.1,
        "mesh 1 is the wide bar: {second:?}"
    );
    let ratio = last.0 as f32 / last.1 as f32;
    assert!((0.8..1.25).contains(&ratio), "mesh 2 is the cube: {last:?}");
    // Nothing of the other pieces shows next to each: the tall bar is as wide as one bar.
    assert!(first.0 as f32 / PX_PER_M < 0.35, "{first:?}");
}

#[prism_test]
fn a_ribbon_joins_its_points_and_only_its_own(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    play(
        gpu,
        "ribbons",
        3.0,
        6,
        ParticleSort::None,
        ParticleRender::ribbon(mat),
    );
    settle(gpu, "ribbons", 6);
    let img = gpu.capture_target(&target);
    let row = SIZE / 2;
    let lit = |x_m: f32| img.pixel(px(x_m), row)[0] > 100;
    // Ribbon 0: points at -2.0, -1.4, -0.8; ribbon 1: 0.8, 1.4, 2.0. Between the points of one
    // ribbon the strip is continuous.
    for x in [-1.7, -1.4, -1.1, 1.1, 1.4, 1.7] {
        assert!(lit(x), "the strip is continuous at x = {x}");
    }
    // Between the ribbons there is nothing (the last point of one is not joined to the first of
    // the other).
    for x in [-0.4, 0.0, 0.4] {
        assert!(!lit(x), "the ribbons are not joined at x = {x}");
    }
    // The first point of a ribbon draws nothing by itself: left of it is empty.
    assert!(!lit(-2.35), "nothing before the first point");
}

#[prism_test]
fn a_ribbon_needs_its_roles_and_a_stretched_one_a_velocity(gpu: &mut GpuTestContext) {
    setup(gpu);
    let mat = std_material(gpu);
    let steady = gpu
        .world_mut()
        .resource_mut::<Assets<Steady>>()
        .add(Steady { life: 1.0 });
    let mut types = gpu.world_mut().resource_mut::<ParticleTypes>();
    let err = types
        .define(
            &EmitterType::new("bad_ribbon"),
            Emitter::new(steady).render(ParticleRender::ribbon(mat.clone())),
        )
        .expect_err("the standard layout has no ribbon roles");
    println!("{err}");
    assert!(matches!(
        err,
        DefineError::MissingRole {
            renderer: "ribbon",
            role: "ribbon_id",
            ..
        }
    ));
    assert!(err.to_string().contains("#[particle(ribbon_id)]"), "{err}");
}

#[prism_test]
fn lit_particles_respond_to_the_light_direction(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let light = gpu
        .world_mut()
        .spawn((
            DirectionalLight {
                shadow_maps_enabled: false,
                ..default()
            },
            // The light travels toward +X and a little into the screen: it shines from the left.
            Transform::default().looking_to(Vec3::new(1.0, 0.0, -0.3), Vec3::Y),
        ))
        .id();
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<StdParticleMaterial>>()
        .add(
            StdParticleMaterial::default().with_lighting(ParticleLighting::Lit {
                ambient: LinearRgba::gray(0.1),
                light: 1.0,
                wrap: 0.0,
                normal: ParticleNormal::Spherical,
            }),
        );
    play(
        gpu,
        "lit",
        5.0,
        1,
        ParticleSort::None,
        ParticleRender::billboard(mat),
    );
    settle(gpu, "lit", 1);
    let mean = |img: &Rgba8Image, cols: std::ops::Range<u32>| -> f32 {
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in SIZE / 2 - 20..SIZE / 2 + 20 {
            for x in cols.clone() {
                sum += f32::from(img.pixel(x, y)[0]);
                n += 1.0;
            }
        }
        sum / n
    };
    let c = SIZE / 2;
    let img = gpu.capture_target(&target);
    let (l1, r1) = (mean(&img, c - 60..c - 20), mean(&img, c + 20..c + 60));
    // Now from the right.
    *gpu.world_mut().get_mut::<Transform>(light).unwrap() =
        Transform::default().looking_to(Vec3::new(-1.0, 0.0, -0.3), Vec3::Y);
    gpu.update_n(4);
    let img = gpu.capture_target(&target);
    let (l2, r2) = (mean(&img, c - 60..c - 20), mean(&img, c + 20..c + 60));
    println!(
        "light from the left: left {l1:.0} right {r1:.0}; from the right: left {l2:.0} right {r2:.0}"
    );
    assert!(l1 > r1 + 40.0, "lit side faces the light: {l1} vs {r1}");
    assert!(r2 > l2 + 40.0, "and follows it: {l2} vs {r2}");
}

/// Lit particles sum every directional light: one from the left lights the left side, a second one
/// from the right lights the right side as much (prism-9g0.39).
#[prism_test]
fn lit_particles_sum_the_directional_lights(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let sun = |to: Vec3| {
        (
            DirectionalLight {
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::default().looking_to(to, Vec3::Y),
        )
    };
    // Shines from the left (travels toward +X) and a little into the screen.
    let left = gpu.world_mut().spawn(sun(Vec3::new(1.0, 0.0, -0.3))).id();
    let mat = gpu
        .world_mut()
        .resource_mut::<Assets<StdParticleMaterial>>()
        .add(
            StdParticleMaterial::default().with_lighting(ParticleLighting::Lit {
                ambient: LinearRgba::gray(0.05),
                light: 1.0,
                wrap: 0.0,
                normal: ParticleNormal::Spherical,
            }),
        );
    play(
        gpu,
        "lit_two",
        5.0,
        1,
        ParticleSort::None,
        ParticleRender::billboard(mat),
    );
    settle(gpu, "lit_two", 1);
    let mean = |img: &Rgba8Image, cols: std::ops::Range<u32>| -> f32 {
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in SIZE / 2 - 20..SIZE / 2 + 20 {
            for x in cols.clone() {
                sum += f32::from(img.pixel(x, y)[0]);
                n += 1.0;
            }
        }
        sum / n
    };
    let c = SIZE / 2;
    let sides = |gpu: &mut GpuTestContext| {
        let img = gpu.capture_target(&target);
        (mean(&img, c - 60..c - 20), mean(&img, c + 20..c + 60))
    };
    let (l1, r1) = sides(gpu);
    // A second, equal light from the right.
    gpu.world_mut().spawn(sun(Vec3::new(-1.0, 0.0, -0.3)));
    gpu.update_n(4);
    let (l2, r2) = sides(gpu);
    println!("one light: left {l1:.0} right {r1:.0}; two: left {l2:.0} right {r2:.0}");
    assert!(l1 > r1 + 40.0, "one light from the left: {l1} vs {r1}");
    assert!(
        (l2 - r2).abs() < 0.15 * l2.max(r2),
        "two equal lights light both sides alike: {l2} vs {r2}"
    );
    assert!(
        r2 > r1 + 40.0,
        "the second light lights the right side: {r1} -> {r2}"
    );
    let _ = left;
}

#[prism_test]
fn each_camera_sorts_for_itself(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, front) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let (_, back) = camera(gpu, Vec3::new(0.0, 0.0, -6.0), 1);
    let mat = std_material(gpu);
    play(
        gpu,
        "overlap",
        4.0,
        2,
        ParticleSort::BackToFront,
        ParticleRender::billboard(mat),
    );
    settle(gpu, "overlap", 2);
    let (a, b) = (gpu.capture_target(&front), gpu.capture_target(&back));
    let (pa, pb) = (a.pixel(SIZE / 2, SIZE / 2), b.pixel(SIZE / 2, SIZE / 2));
    println!("front camera {pa:?}, back camera {pb:?}");
    // Blue (z = +0.5) is the nearer one for the camera at +Z, red for the camera at -Z: the nearer
    // is drawn last, so it dominates.
    assert!(
        pa[2] > pa[0] + 40,
        "the front camera sees blue on top: {pa:?}"
    );
    assert!(
        pb[0] > pb[2] + 40,
        "the back camera sees red on top: {pb:?}"
    );
}

#[prism_test]
fn culling_is_per_view(gpu: &mut GpuTestContext) {
    setup(gpu);
    // Camera 0 sees the particles. Camera 1, which runs last, looks away from them: the type's
    // bounds are outside its frustum, so its own pass draws none of them (the type's `drawn`
    // counter is the one of the last view), though the instance is visible to camera 0.
    let (_, seen) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let (away, looking_away) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 1);
    *gpu.world_mut().get_mut::<Transform>(away).unwrap() =
        Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::new(0.0, 0.0, 12.0), Vec3::Y);
    let mat = std_material(gpu);
    play_with(
        gpu,
        "per_view",
        4.0,
        2,
        ParticleSort::BackToFront,
        ParticleRender::billboard(mat),
        |e| e.bounds(Bounds::radius(2.5)).max_lifetime(1.0),
    );
    gpu.update_until("the burst", 2400, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get("per_view")
            .is_some_and(|t| t.alive == 2)
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    // The counters come back a few frames late: give them time.
    gpu.update_n(24);
    let drawn = gpu
        .world()
        .resource::<ParticleDiagnostics>()
        .get("per_view")
        .map(|t| t.drawn);
    let (a, b) = (gpu.capture_target(&seen), gpu.capture_target(&looking_away));
    let lit = |img: &Rgba8Image| bright_any(img);
    println!(
        "last view drew {drawn:?}; camera 0 sees {}, camera 1 sees {}",
        lit(&a),
        lit(&b)
    );
    assert!(lit(&a), "camera 0 sees the particles");
    assert!(!lit(&b), "camera 1 looks away");
    assert_eq!(
        drawn,
        Some(0),
        "the last view (camera 1) culled the instance"
    );
    // Swap which camera runs last: now the last view sees the particles.
    gpu.world_mut().get_mut::<Camera>(away).unwrap().order = -1;
    gpu.update_n(24);
    let drawn = gpu
        .world()
        .resource::<ParticleDiagnostics>()
        .get("per_view")
        .map(|t| t.drawn);
    assert_eq!(drawn, Some(2), "the last view (camera 0) draws both");
}

/// An unsorted type is built once per camera when several cameras see it and it has bounds, so
/// each camera culls the instances its own view cannot see (prism-9g0.35).
#[prism_test]
fn an_unsorted_type_culls_per_view_too(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, seen) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let (away, looking_away) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 1);
    *gpu.world_mut().get_mut::<Transform>(away).unwrap() =
        Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::new(0.0, 0.0, 12.0), Vec3::Y);
    let mat = std_material(gpu);
    play_with(
        gpu,
        "per_view_unsorted",
        4.0,
        2,
        ParticleSort::None,
        ParticleRender::billboard(mat),
        |e| e.bounds(Bounds::radius(2.5)).max_lifetime(1.0),
    );
    gpu.update_until("the burst", 2400, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get("per_view_unsorted")
            .is_some_and(|t| t.alive == 2)
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(24);
    let (drawn, dispatches) = {
        let t = gpu
            .world()
            .resource::<ParticleDiagnostics>()
            .get("per_view_unsorted")
            .unwrap();
        (t.drawn, t.dispatches)
    };
    let (a, b) = (gpu.capture_target(&seen), gpu.capture_target(&looking_away));
    println!(
        "last view drew {drawn}; camera 0 sees {}, camera 1 sees {}; {dispatches} dispatches",
        bright_any(&a),
        bright_any(&b)
    );
    assert!(bright_any(&a), "camera 0 sees the particles");
    assert!(
        !bright_any(&b),
        "camera 1 looks away: its own build culled the instance"
    );
    assert_eq!(drawn, 0, "the last view (camera 1) drew nothing");
    // Swap which camera runs last: now the last view sees the particles.
    gpu.world_mut().get_mut::<Camera>(away).unwrap().order = -1;
    gpu.update_n(24);
    let drawn = gpu
        .world()
        .resource::<ParticleDiagnostics>()
        .get("per_view_unsorted")
        .map(|t| t.drawn);
    assert_eq!(drawn, Some(2), "the last view (camera 0) draws both");
}

/// `Bounds::Gpu` culls by what the particles really cover: the same two particles at the origin,
/// declared as a 2.5 m radius (a camera that looks 45 degrees away still sees its edge) or measured
/// (0.5 m of box and the margin: it does not), and a camera that looks at them sees both
/// (prism-9g0.28).
#[prism_test]
fn gpu_bounds_are_tighter_than_a_declared_radius(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (cam, _) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    // Turned 45 degrees away from the origin: its edge is about 2.3 m from where they are.
    let aside = Transform::from_xyz(0.0, 0.0, 6.0).looking_to(Vec3::new(-1.0, 0.0, -1.0), Vec3::Y);
    *gpu.world_mut().get_mut::<Transform>(cam).unwrap() = aside;
    let mat = std_material(gpu);
    play_with(
        gpu,
        "declared",
        4.0,
        2,
        ParticleSort::None,
        ParticleRender::billboard(mat.clone()),
        |e| e.bounds(Bounds::radius(2.5)).max_lifetime(100.0),
    );
    play_with(
        gpu,
        "measured",
        4.0,
        2,
        ParticleSort::None,
        ParticleRender::billboard(mat),
        |e| e.bounds(Bounds::gpu(0.25)).max_lifetime(100.0),
    );
    gpu.update_until("both bursts", 2400, |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        ["declared", "measured"]
            .iter()
            .all(|n| d.get(n).is_some_and(|t| t.alive == 2))
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(24);
    let culled = |gpu: &GpuTestContext, n: &str| {
        gpu.world()
            .resource::<ParticleDiagnostics>()
            .get(n)
            .map(|t| t.culled)
    };
    println!(
        "looking away: declared culled {:?}, measured culled {:?}",
        culled(gpu, "declared"),
        culled(gpu, "measured")
    );
    assert_eq!(culled(gpu, "declared"), Some(0), "2.5 m reaches the edge");
    assert_eq!(
        culled(gpu, "measured"),
        Some(1),
        "the measured box does not"
    );
    // Facing them: neither is culled.
    *gpu.world_mut().get_mut::<Transform>(cam).unwrap() =
        Transform::from_xyz(0.0, 0.0, 6.0).looking_at(Vec3::ZERO, Vec3::Y);
    gpu.update_n(8);
    assert_eq!(culled(gpu, "measured"), Some(0));
    assert_eq!(culled(gpu, "declared"), Some(0));
}

fn bright_any(img: &Rgba8Image) -> bool {
    (0..SIZE).any(|y| (0..SIZE).any(|x| img.pixel(x, y)[0] > 128 || img.pixel(x, y)[2] > 128))
}

/// prism-3xc.25: two emitter types that hand the same `StdParticleMaterial` handle to their
/// renderers both draw (each pool binds its own buffers into the material, so a shared asset
/// would have had the second pool's buffer under both draws).
#[prism_test]
fn two_types_that_share_one_material_handle_both_draw(gpu: &mut GpuTestContext) {
    setup(gpu);
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), 0);
    let mat = std_material(gpu);
    let mut types = Vec::new();
    for (name, x) in [("left_pool", -1.5f32), ("right_pool", 1.5)] {
        let module = gpu
            .world_mut()
            .resource_mut::<Assets<Steady>>()
            .add(Steady { life: 5.0 });
        let ty = EmitterType::new(name);
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .define(
                &ty,
                Emitter::new(module)
                    .capacity(4)
                    .spawn(Spawn::burst(1))
                    // The same handle in both renderers.
                    .render(ParticleRender::billboard(mat.clone()))
                    .with_stats(),
            )
            .expect("defines");
        let set = gpu
            .world_mut()
            .resource_mut::<Assets<EmitterSet>>()
            .add(EmitterSet::single_of(ty));
        gpu.spawn((VfxPlayer::new(set), Transform::from_xyz(x, 0.0, 0.0)));
        types.push(name);
    }
    gpu.update_until("both bursts", 2400, move |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        types.iter().all(|n| d.get(n).is_some_and(|t| t.drawn == 1))
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(6);
    let img = gpu.capture_target(&target);
    let left = bright(&img, 0..SIZE / 2);
    let right = bright(&img, SIZE / 2..SIZE);
    println!("left pool {left:?}, right pool {right:?}");
    assert!(left.is_some(), "the first type is drawn");
    assert!(right.is_some(), "the second type is drawn");
}

/// Particles honour `RenderLayers` (U8s, prism-az1.100; the Studio's Edit World needs it, and so
/// does split screen or a minimap): a camera draws the particles of a player only if it renders
/// one of the player's layers. Before, the draw entities had no layers of their own (layer 0), so a
/// scene on layer 1 lost its sparks to every camera.
#[prism_test]
fn particles_honour_render_layers(gpu: &mut GpuTestContext) {
    use bevy::camera::visibility::RenderLayers;
    setup(gpu);
    let cam = |gpu: &mut GpuTestContext, order: isize, layers: Option<RenderLayers>| {
        let (e, target) = camera(gpu, Vec3::new(0.0, 0.0, 6.0), order);
        if let Some(l) = layers {
            gpu.world_mut().entity_mut(e).insert(l);
        }
        target
    };
    let on_one = cam(gpu, 0, Some(RenderLayers::layer(1)));
    let on_two = cam(gpu, 1, Some(RenderLayers::layer(2)));
    let on_both = cam(gpu, 2, Some(RenderLayers::from_layers(&[1, 2])));
    let on_zero = cam(gpu, 3, None);
    let mat = std_material(gpu);
    let mut names = Vec::new();
    for (name, x, layer) in [("layer_one", -1.5f32, 1usize), ("layer_two", 1.5, 2)] {
        let module = gpu
            .world_mut()
            .resource_mut::<Assets<Steady>>()
            .add(Steady { life: 5.0 });
        let ty = EmitterType::new(name);
        gpu.world_mut()
            .resource_mut::<ParticleTypes>()
            .define(
                &ty,
                Emitter::new(module)
                    .capacity(4)
                    .spawn(Spawn::burst(1))
                    .render(ParticleRender::billboard(mat.clone()))
                    .with_stats(),
            )
            .expect("defines");
        let set = gpu
            .world_mut()
            .resource_mut::<Assets<EmitterSet>>()
            .add(EmitterSet::single_of(ty));
        gpu.spawn((
            VfxPlayer::new(set),
            Transform::from_xyz(x, 0.0, 0.0),
            RenderLayers::layer(layer),
        ));
        names.push(name);
    }
    gpu.update_until("both bursts", 2400, move |w: &mut World| {
        let d = w.resource::<ParticleDiagnostics>();
        names.iter().all(|n| d.get(n).is_some_and(|t| t.alive == 1))
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(24);
    let seen = |gpu: &mut GpuTestContext, t: &Handle<Image>| {
        let img = gpu.capture_target(t);
        (
            bright(&img, 0..SIZE / 2).is_some(),
            bright(&img, SIZE / 2..SIZE).is_some(),
        )
    };
    let (one, two) = (seen(gpu, &on_one), seen(gpu, &on_two));
    let (both, zero) = (seen(gpu, &on_both), seen(gpu, &on_zero));
    println!("layer 1 camera {one:?}, layer 2 {two:?}, layers 1+2 {both:?}, layer 0 {zero:?}");
    assert_eq!(
        one,
        (true, false),
        "the layer 1 camera sees the left player only"
    );
    assert_eq!(
        two,
        (false, true),
        "the layer 2 camera sees the right player only"
    );
    assert_eq!(both, (true, true), "a camera on both layers sees both");
    assert_eq!(zero, (false, false), "a camera on layer 0 sees neither");
}

/// A scene with an effect, run against run (the S0 spike (g) of the Studio measured at most 3/255
/// on a few thousand pixels): the particle pipeline is not bit-deterministic, so a check of such a
/// scene takes `Tolerance::VFX_RUN_TO_RUN` (`with_vfx()`), and the checks of scenes without an
/// effect keep theirs. The scene is a cloud of overlapping translucent particles that the kernels
/// compact with atomics each frame, drawn again with time frozen: every frame is "another run" of
/// the same simulation state.
#[prism_test]
fn an_effects_frames_vary_within_the_vfx_tolerance(gpu: &mut GpuTestContext) {
    use prism_test::{ImageDiff, Tolerance};

    #[derive(ParticleModule, Asset, TypePath, Clone)]
    #[particles(shader = "vfx/scatter.wesl", capacity = 4096)]
    struct Scatter {
        #[param]
        life: f32,
    }
    setup(gpu);
    gpu.app().add_vfx_module::<Scatter>();
    let (_, target) = camera(gpu, Vec3::new(0.0, 0.0, 4.0), 0);
    let mat = std_material(gpu);
    let module = gpu
        .world_mut()
        .resource_mut::<Assets<Scatter>>()
        .add(Scatter { life: 100.0 });
    let ty = EmitterType::new("cloud");
    gpu.world_mut()
        .resource_mut::<ParticleTypes>()
        .define(
            &ty,
            Emitter::new(module)
                .capacity(4096)
                .budget(4096)
                .spawn(Spawn::burst(3000))
                .render(ParticleRender::billboard(mat))
                .with_stats(),
        )
        .expect("defines");
    let set = gpu
        .world_mut()
        .resource_mut::<Assets<EmitterSet>>()
        .add(EmitterSet::single_of(ty));
    gpu.spawn((VfxPlayer::new(set).with_seed(7), Transform::IDENTITY));
    gpu.update_until("the cloud", 2400, |w: &mut World| {
        w.resource::<ParticleDiagnostics>()
            .get("cloud")
            .is_some_and(|t| t.alive > 2000)
    });
    gpu.app()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    gpu.update_n(8);
    let first = gpu.capture_target_once(&target);
    let lit = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
        .filter(|(x, y)| first.pixel(*x, *y)[..3].iter().any(|c| *c > 16))
        .count();
    println!("the cloud lights {lit} pixels");
    assert!(lit > 500, "the cloud is drawn: {lit} pixels");
    let (mut worst, mut differing) = (0u8, 0u32);
    for _ in 0..12 {
        gpu.update_n(2);
        let next = gpu.capture_target_once(&target);
        let d = ImageDiff::compute(&first, &next);
        worst = worst.max(d.max);
        differing = differing.max(d.over(0));
        assert!(
            d.passes(Tolerance::VFX_RUN_TO_RUN),
            "an effect's frames stay within the effect tolerance: {d}"
        );
    }
    println!(
        "an effect against itself: at most {worst}/255 on up to {differing} pixels of {}",
        SIZE * SIZE
    );
}
