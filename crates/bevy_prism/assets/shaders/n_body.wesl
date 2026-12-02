
import prism_generated::n_body_step::{
    positions_in,
    positions_out,
    velocities_in,
    velocities_out,
    instances,
    dt,
    gravitational_constant,
    softening,
    body_count,
};

import bevy_prism::instances::InstanceTransform;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;

    if i >= body_count {
        return;
    }

    let position = positions_in[i];
    let velocity = velocities_in[i];

    let p = position.xyz;

    var acceleration = vec3<f32>(0.0);

    // Calcula a contribuição gravitacional de todos os outros corpos.
    for (var j = 0u; j < body_count; j += 1u) {
        if i == j {
            continue;
        }

        let other = positions_in[j];

        let direction = other.xyz - p;
        let distance_squared = dot(direction, direction)
            + softening * softening;

        let inverse_distance = inverseSqrt(distance_squared);
        let inverse_distance_cubed =
            inverse_distance * inverse_distance * inverse_distance;

        acceleration +=
            gravitational_constant
            * other.w
            * direction
            * inverse_distance_cubed;
    }

    // Integração semi-implícita de Euler.
    let new_velocity =
        velocity.xyz + acceleration * dt;

    let new_position =
        p + new_velocity * dt;

    positions_out[i] = vec4<f32>(
        new_position,
        position.w
    );

    velocities_out[i] = vec4<f32>(
        new_velocity,
        0.0
    );

    // Renderização: escala proporcional à massa.
    let mass_scale = clamp(
        0.25 + position.w * 0.15,
        0.25,
        2.0
    );

    // Cores baseadas na velocidade.
    let speed = length(new_velocity);
    let heat = clamp(speed / 15.0, 0.0, 1.0);

    let color = mix(
        vec3<f32>(0.15, 0.35, 1.0),
        vec3<f32>(1.0, 0.45, 0.1),
        heat
    );

    instances[i] = InstanceTransform(
        vec4<f32>(
            new_position.x,
            new_position.y,
            new_position.z,
            mass_scale
        ),
        vec4<f32>(color, 1.0)
    );
}

