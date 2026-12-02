// Direct N-Body com tiling em memória workgroup.
// Cada workgroup calcula até 256 corpos-alvo e percorre todas as posições em blocos de 256.
// As posições de cada bloco são carregadas uma vez e reutilizadas por todas as threads.
import prism_generated::n_body_tiled256_step::{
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

const WG_SIZE: u32 = 256u;
var<workgroup> position_tile: array<vec4<f32>, 256>;

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) global_id: vec3<u32>,
    @builtin(local_invocation_index) local_id: u32,
) {
    let i = global_id.x;
    let target_valid = i < body_count;

    // Threads fora do intervalo ainda participam dos barriers para evitar deadlock.
    var p = vec3<f32>(0.0);
    var velocity = vec3<f32>(0.0);
    var mass = 0.0;
    if target_valid {
        let position = positions_in[i];
        p = position.xyz;
        mass = position.w;
        velocity = velocities_in[i].xyz;
    }

    var acceleration = vec3<f32>(0.0);
    let tile_count = (body_count + WG_SIZE - 1u) / WG_SIZE;

    for (var tile = 0u; tile < tile_count; tile += 1u) {
        let source_index = tile * WG_SIZE + local_id;

        if source_index < body_count {
            position_tile[local_id] = positions_in[source_index];
        } else {
            position_tile[local_id] = vec4<f32>(0.0);
        }

        workgroupBarrier();

        if target_valid {
            for (var k = 0u; k < WG_SIZE; k += 1u) {
                let j = tile * WG_SIZE + k;
                if j < body_count && j != i {
                    let other = position_tile[k];
                    let direction = other.xyz - p;
                    let distance_squared = dot(direction, direction)
                        + softening * softening;
                    let inverse_distance = inverseSqrt(distance_squared);
                    let inverse_distance_cubed =
                        inverse_distance * inverse_distance * inverse_distance;

                    acceleration += gravitational_constant
                        * other.w
                        * direction
                        * inverse_distance_cubed;
                }
            }
        }

        // Nenhuma thread pode sobrescrever o tile antes de todas terminarem de lê-lo.
        workgroupBarrier();
    }

    if target_valid {
        // Mesmo integrador semi-implícito de Euler da versão de referência.
        let new_velocity = velocity + acceleration * dt;
        let new_position = p + new_velocity * dt;

        positions_out[i] = vec4<f32>(new_position, mass);
        velocities_out[i] = vec4<f32>(new_velocity, 0.0);

        let mass_scale = clamp(0.25 + mass * 0.15, 0.25, 2.0);
        let speed = length(new_velocity);
        let heat = clamp(speed / 15.0, 0.0, 1.0);
        let color = mix(
            vec3<f32>(0.15, 0.35, 1.0),
            vec3<f32>(1.0, 0.45, 0.1),
            heat,
        );

        instances[i] = InstanceTransform(
            vec4<f32>(new_position.x, new_position.y, new_position.z, mass_scale),
            vec4<f32>(color, 1.0),
        );
    }
}
