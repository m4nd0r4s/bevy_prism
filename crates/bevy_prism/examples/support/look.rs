//! The look shared by the showcase examples (`#[path = "support/look.rs"] mod look;`): a procedural
//! sky dome (gradient, sun or moon glow, drifting clouds, stars, a lightning flash) that follows the
//! capture camera, with a few presets. Nothing here is an asset: the sky is a `SurfaceMaterial` whose
//! color is computed in `assets/materials/sky_dome.wesl`.
#![allow(dead_code)] // each example uses some of these

use bevy::prelude::*;
use bevy_prism::example::ExampleCaptureCamera;
use bevy_prism::prelude::*;

/// Radius of the dome (m): inside the camera's far plane (1000 m by default).
pub const SKY_RADIUS: f32 = 900.0;

/// A procedural sky, unlit and not fogged: its color is the horizon the fog fades to.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/sky_dome.wesl",
    name = "sky_dome",
    model = Unlit,
    prepass = false,
    shadows = false,
    depth_write = false,
    cull = None,
    fog = false
)]
pub struct SkyDome {
    /// Color at the horizon (and the fog color to match).
    #[param]
    pub horizon: LinearRgba,
    /// Color straight up.
    #[param]
    pub zenith: LinearRgba,
    /// Color under the horizon (the dome's lower half, mostly hidden by the ground or the sea).
    #[param]
    pub ground: LinearRgba,
    /// Color of the sun's or the moon's glow (rgb is the strength).
    #[param]
    pub glow: LinearRgba,
    /// `xyz`: direction to the sun (unit); `w`: brightness of its disc.
    #[param]
    pub sun: Vec4,
    /// `x` coverage 0..1, `y` darkness of the thick parts 0..1, `z` scale, `w` drift speed.
    #[param]
    pub clouds: Vec4,
    /// `x` stars 0..1, `y` lightning flash >= 0.
    #[param]
    pub extra: Vec4,
    /// `xy`: the clouds' drift direction.
    #[param]
    pub wind: Vec4,
}

impl SkyDome {
    /// Dusk under a storm: a thin amber line at the horizon, a bruised sky, thick dark clouds.
    pub fn storm_dusk() -> Self {
        Self {
            horizon: LinearRgba::rgb(0.30, 0.17, 0.12),
            zenith: LinearRgba::rgb(0.006, 0.011, 0.022),
            ground: LinearRgba::rgb(0.02, 0.03, 0.04),
            glow: LinearRgba::rgb(1.0, 0.46, 0.2),
            sun: Vec4::new(-0.78, 0.05, -0.62, 2.5),
            clouds: Vec4::new(0.86, 0.9, 1.6, 0.03),
            extra: Vec4::new(0.0, 0.0, 0.0, 0.0),
            wind: Vec4::new(0.8, 0.6, 0.0, 0.0),
        }
    }

    /// A clear, deep night: stars, a pale moon glow and a few thin clouds.
    pub fn night() -> Self {
        Self {
            horizon: LinearRgba::rgb(0.02, 0.036, 0.075),
            zenith: LinearRgba::rgb(0.0012, 0.003, 0.011),
            ground: LinearRgba::rgb(0.006, 0.012, 0.02),
            glow: LinearRgba::rgb(0.2, 0.3, 0.55),
            sun: Vec4::new(0.45, 0.42, -0.78, 4.0),
            clouds: Vec4::new(0.3, 0.7, 1.3, 0.012),
            extra: Vec4::new(1.0, 0.0, 0.0, 0.0),
            wind: Vec4::new(1.0, 0.2, 0.0, 0.0),
        }
    }

    /// A sky with `horizon` and `zenith` colors and a `glow` in the direction `sun`, for the scenes
    /// that only need a backdrop (the restyled examples). `stars` 0..1, `clouds` coverage 0..1.
    pub fn backdrop(
        horizon: LinearRgba,
        zenith: LinearRgba,
        glow: LinearRgba,
        sun: Vec3,
        stars: f32,
        clouds: f32,
    ) -> Self {
        Self {
            horizon,
            zenith,
            ground: horizon * 0.25,
            glow,
            sun: sun.normalize().extend(1.5),
            clouds: Vec4::new(clouds, 0.7, 1.4, 0.015),
            extra: Vec4::new(stars, 0.0, 0.0, 0.0),
            wind: Vec4::new(1.0, 0.3, 0.0, 0.0),
        }
    }
}

/// Marks the dome.
#[derive(Component)]
pub struct Sky;

/// Spawns the dome around the origin; `sky_follow` keeps it on the capture camera.
pub fn spawn_sky(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    skies: &mut Assets<SkyDome>,
    sky: SkyDome,
) -> (Entity, Handle<SkyDome>) {
    let handle = skies.add(sky);
    let e = commands
        .spawn((
            Sky,
            Mesh3d(meshes.add(Sphere::new(1.0).mesh().uv(64, 32))),
            MeshMaterial3d(handle.clone()),
            Transform::from_scale(Vec3::splat(SKY_RADIUS)),
            bevy::light::NotShadowCaster,
            bevy::light::NotShadowReceiver,
        ))
        .id();
    (e, handle)
}

/// The dome follows the capture camera (its position, not its rotation).
pub fn sky_follow(
    camera: Single<&GlobalTransform, With<ExampleCaptureCamera>>,
    mut sky: Query<&mut Transform, With<Sky>>,
) {
    for mut t in &mut sky {
        t.translation = camera.translation();
    }
}

/// Paving for the showcase scenes (`assets/materials/ground_flags.wesl`): running-bond flagstones with
/// grout, a color and a tilt per tile, and puddles that go dark and almost mirror-like.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/ground_flags.wesl", name = "ground_flags")]
pub struct Ground {
    /// The two tones the tiles pick between.
    #[param]
    pub tile_a: LinearRgba,
    #[param]
    pub tile_b: LinearRgba,
    #[param]
    pub grout: LinearRgba,
    /// `x` width, `y` depth, `z` grout width (m), `w` bevel (m).
    #[param]
    pub tile: Vec4,
    /// `x` roughness of the dry stone, `y` puddle coverage 0..1, `z` puddle size (m), `w` wetness 0..1.
    #[param]
    pub wet: Vec4,
}

impl Ground {
    /// Paving of two tones (`a`, `b`, linear), with `puddles` coverage (0..1) and a `wetness` of the
    /// whole floor (0..1).
    pub fn paving(a: LinearRgba, b: LinearRgba, puddles: f32, wetness: f32) -> Self {
        Self {
            tile_a: a,
            tile_b: b,
            grout: a * 0.25,
            tile: Vec4::new(2.4, 1.2, 0.07, 0.05),
            wet: Vec4::new(0.72, puddles, 9.0, wetness),
        }
    }
}

/// Spawns a large paved ground at y = 0 (`size` meters a side).
pub fn spawn_ground(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    grounds: &mut Assets<Ground>,
    ground: Ground,
    size: f32,
) -> Entity {
    commands
        .spawn((
            Mesh3d(meshes.add(Plane3d::default().mesh().size(size, size))),
            MeshMaterial3d(grounds.add(ground)),
        ))
        .id()
}
