//! The lake's shore, shared by `water` and `graph_water`: a basin with sand and grass (vertex colors),
//! a half-submerged red buoy, stone posts and rocks, and a wooden pier. The water itself is the
//! example's own.
#![allow(dead_code)]

use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;

pub const SKY: Color = Color::srgb(0.6, 0.74, 0.9);
/// Red buoy, half submerged (center at the waterline).
pub const BUOY: Vec3 = Vec3::new(-2.6, 0.0, 5.2);
pub const BUOY_R: f32 = 0.9;

/// Lake bottom: a basin that rises above the water ~13 m from the center.
pub fn ground_height(x: f32, z: f32) -> f32 {
    let r = (x * x + z * z * 1.4).sqrt();
    let t = ((r - 3.0) / 14.0).clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    -3.2 + 4.4 * s + 0.25 * (x * 0.7).sin() * (z * 0.5).cos() + 0.12 * (x * 1.9 + z * 1.3).sin()
}

/// Spawns the shore (everything but the water, the light and the camera).
pub fn spawn_shore(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    standard: &mut Assets<StandardMaterial>,
) {
    let mut mat = |c: Color, rough: f32| {
        standard.add(StandardMaterial { base_color: c, perceptual_roughness: rough, ..default() })
    };
    // Bottom and shores.
    let mut ground = Plane3d::default().mesh().size(90.0, 90.0).subdivisions(180).build();
    if let Some(VertexAttributeValues::Float32x3(pos)) =
        ground.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        for p in pos.iter_mut() {
            p[1] = ground_height(p[0], p[2]);
        }
    }
    // Color by height (vertex color): bottom, shore sand and grass above.
    let colors: Vec<[f32; 4]> = match ground.attribute(Mesh::ATTRIBUTE_POSITION) {
        Some(VertexAttributeValues::Float32x3(pos)) => pos
            .iter()
            .map(|p| {
                let y = p[1];
                let bottom = Vec3::new(0.42, 0.36, 0.26);
                let sand = Vec3::new(0.8, 0.7, 0.5);
                let grass = Vec3::new(0.2, 0.32, 0.09);
                let t = ((y + 0.6) / 0.6).clamp(0.0, 1.0);
                let g = ((y - 0.45) / 0.35).clamp(0.0, 1.0);
                let c = bottom.lerp(sand, t).lerp(grass, g);
                [c.x, c.y, c.z, 1.0]
            })
            .collect(),
        _ => unreachable!(),
    };
    ground.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    ground.compute_normals();
    commands.spawn((Mesh3d(meshes.add(ground)), MeshMaterial3d(mat(Color::WHITE, 0.95))));

    // Partially submerged objects.
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(BUOY_R).mesh().uv(48, 24))),
        MeshMaterial3d(mat(Color::srgb(0.85, 0.1, 0.06), 0.35)),
        Transform::from_translation(BUOY),
    ));
    let stone = mat(Color::srgb(0.55, 0.52, 0.47), 0.85);
    for (x, z, h, r) in [(3.2, 2.0, 2.2, 0.55), (5.0, 3.6, 1.4, 0.45), (1.2, -2.5, 3.0, 0.7)] {
        commands.spawn((
            Mesh3d(meshes.add(Cylinder::new(r, 6.0))),
            MeshMaterial3d(stone.clone()),
            Transform::from_xyz(x, h - 3.0, z),
        ));
    }
    let rock = meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap());
    for (x, z, y, s) in [(-5.5, 1.0, -0.6, 1.2), (0.4, 6.4, -0.9, 1.1), (-0.8, 2.6, -1.7, 1.0)] {
        commands.spawn((
            Mesh3d(rock.clone()),
            MeshMaterial3d(stone.clone()),
            Transform::from_xyz(x, y, z).with_scale(Vec3::new(s * 1.4, s, s)),
        ));
    }
    // A wooden pier sticking out from the shore.
    let wood = mat(Color::srgb(0.38, 0.25, 0.15), 0.7);
    commands.spawn((
        Mesh3d(meshes.add(Cuboid::new(1.6, 0.15, 7.0))),
        MeshMaterial3d(wood.clone()),
        Transform::from_xyz(8.0, 0.55, 3.0).with_rotation(Quat::from_rotation_y(-0.5)),
    ));
    for k in 0..4 {
        let along = Quat::from_rotation_y(-0.5) * Vec3::new(0.0, 0.0, -3.0 + 2.0 * k as f32);
        for side in [-0.7, 0.7] {
            let off = Quat::from_rotation_y(-0.5) * Vec3::new(side, 0.0, 0.0);
            let p = Vec3::new(8.0, -1.0, 3.0) + along + off;
            commands.spawn((
                Mesh3d(meshes.add(Cylinder::new(0.09, 3.2))),
                MeshMaterial3d(wood.clone()),
                Transform::from_translation(p),
            ));
        }
    }
}
