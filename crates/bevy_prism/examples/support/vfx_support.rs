//! Shared by the `vfx`, `vfx_impacts` and `vfx_trails` examples (`#[path = "support/vfx_support.rs"]`): the
//! billboard material of the sparks and a smoke flipbook generated in code, so the examples ship
//! no art.
#![allow(dead_code)] // each example uses some of these
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy_prism::prelude::*;

/// Particle billboards: a soft disc with the particle's color (`assets/materials/vfx_spark.wesl`,
/// also used by the `particles` example).
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/vfx_spark.wesl",
    model = Unlit,
    blend = AlphaBlend,
    prepass = false,
    shadows = false,
    depth_write = false
)]
pub struct Spark {
    #[param]
    pub intensity: f32,
    #[storage(read)]
    pub instances: GpuBuffer<InstanceTransform>,
}

impl ParticleMaterial for Spark {
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }
}

/// The sparks' material: the particle hook `stretched` and an own `surface()`.
#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(
    shader = "materials/vfx_streak.wesl",
    model = Unlit,
    blend = Additive,
    prepass = false,
    shadows = false,
    depth_write = false,
    cull = None
)]
pub struct Streak {
    #[param]
    pub intensity: f32,
    /// `(velocity_scale, min_length, max_length, 0)`.
    #[param]
    pub stretch: Vec4,
    #[storage(read)]
    pub instances: GpuBuffer<InstanceTransform>,
    #[storage(read)]
    pub extras: GpuBuffer<Vec4>,
}

impl ParticleMaterial for Streak {
    const ATTRS: bool = true;
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>) {
        self.instances = instances;
    }
    fn set_extras(&mut self, extras: GpuBuffer<Vec4>) {
        self.extras = extras;
    }
}

/// A 4×4 flipbook of one smoke puff swelling and thinning out, made of value noise: the texture
/// of the plumes is generated here, so the examples ship no art.
pub fn smoke_flipbook() -> Image {
    const CELL: u32 = 32;
    const GRID: u32 = 4;
    let hash = |x: i32, y: i32| {
        let h = (x as u32).wrapping_mul(0x27d4_eb2f) ^ (y as u32).wrapping_mul(0x1656_67b1);
        let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        (h ^ (h >> 12)) as f32 / u32::MAX as f32
    };
    let noise = |p: Vec2| {
        let (i, f) = (p.floor(), p - p.floor());
        let f = f * f * (3.0 - 2.0 * f);
        let at = |dx: i32, dy: i32| hash(i.x as i32 + dx, i.y as i32 + dy);
        at(0, 0).lerp(at(1, 0), f.x).lerp(at(0, 1).lerp(at(1, 1), f.x), f.y)
    };
    let mut data = Vec::new();
    for y in 0..GRID * CELL {
        for x in 0..GRID * CELL {
            let (frame, cell) = ((y / CELL) * GRID + x / CELL, UVec2::new(x % CELL, y % CELL));
            let t = frame as f32 / (GRID * GRID - 1) as f32;
            let uv = (cell.as_vec2() + 0.5) / CELL as f32 * 2.0 - 1.0;
            // A ragged disc: noise (a different slice per frame) eats into the radius.
            let n = noise(uv * 3.0 + Vec2::splat(frame as f32 * 1.7)) * 0.6
                + noise(uv * 7.0 - Vec2::splat(frame as f32 * 0.9)) * 0.4;
            let edge = 1.0 - uv.length() - (n - 0.5) * (0.5 + 0.6 * t);
            let alpha = (edge * 2.5).clamp(0.0, 1.0) * (1.0 - t * t);
            let shade = 0.78 + 0.22 * n;
            data.extend_from_slice(&[(shade * 255.0) as u8; 3]);
            data.push((alpha * 255.0) as u8);
        }
    }
    Image::new(
        Extent3d { width: GRID * CELL, height: GRID * CELL, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}
