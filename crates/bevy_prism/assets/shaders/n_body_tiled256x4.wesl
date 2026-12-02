// N-Body: 64 threads por workgroup, 256 fontes por tile e 4 alvos por thread.
// Cada lane acumula 4 acelerações enquanto reutiliza o mesmo tile de fontes.
import prism_generated::n_body_tiled256x4_step::{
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

const SOURCE_TILE_SIZE: u32 = 256u;
const TARGETS_PER_THREAD: u32 = 4u;
const LOADS_PER_THREAD: u32 = 4u;

var<workgroup> position_tile: array<vec4<f32>, 256>;

@compute @workgroup_size(64)
fn main(
    @builtin(global_invocation_id) global_id: vec3<u32>,
    @builtin(local_invocation_index) local_id: u32,
) {
    let target_base = global_id.x * TARGETS_PER_THREAD;

    var target_positions: array<vec4<f32>, 4>;
    var target_velocities: array<vec3<f32>, 4>;
    var accelerations: array<vec3<f32>, 4>;
    var target_valid: array<bool, 4>;

    // Cada thread carrega seus alvos uma única vez antes de percorrer as fontes.
    for (var t = 0u; t < TARGETS_PER_THREAD; t += 1u) {
        let i = target_base + t;
        let valid = i < body_count;
        target_valid[t] = valid;
        accelerations[t] = vec3<f32>(0.0);
        if valid {
            target_positions[t] = positions_in[i];
            target_velocities[t] = velocities_in[i].xyz;
        } else {
            target_positions[t] = vec4<f32>(0.0);
            target_velocities[t] = vec3<f32>(0.0);
        }
    }

    let tile_count = (body_count + SOURCE_TILE_SIZE - 1u) / SOURCE_TILE_SIZE;

    for (var tile = 0u; tile < tile_count; tile += 1u) {
        // 64 lanes x 4 loads = 256 posições por tile.
        for (var load = 0u; load < LOADS_PER_THREAD; load += 1u) {
            let local_source = local_id * LOADS_PER_THREAD + load;
            let source_index = tile * SOURCE_TILE_SIZE + local_source;
            if source_index < body_count {
                position_tile[local_source] = positions_in[source_index];
            } else {
                position_tile[local_source] = vec4<f32>(0.0);
            }
        }

        workgroupBarrier();

        for (var t = 0u; t < TARGETS_PER_THREAD; t += 1u) {
            if target_valid[t] {
                let i = target_base + t;
                let p = target_positions[t].xyz;
                for (var k = 0u; k < SOURCE_TILE_SIZE; k += 1u) {
                    let j = tile * SOURCE_TILE_SIZE + k;
                    if j < body_count && j != i {
                        let other = position_tile[k];
                        let direction = other.xyz - p;
                        let distance_squared = dot(direction, direction)
                            + softening * softening;
                        let inverse_distance = inverseSqrt(distance_squared);
                        let inverse_distance_cubed =
                            inverse_distance * inverse_distance * inverse_distance;

                        accelerations[t] += gravitational_constant
                            * other.w
                            * direction
                            * inverse_distance_cubed;
                    }
                }
            }
        }

        // Todas as lanes terminaram de ler antes de substituir o tile.
        workgroupBarrier();
    }

    // Grava os alvos calculados por esta lane.
    for (var t = 0u; t < TARGETS_PER_THREAD; t += 1u) {
        if target_valid[t] {
            let i = target_base + t;
            let old_position = target_positions[t];
            let mass = old_position.w;
            let new_velocity = target_velocities[t] + accelerations[t] * dt;
            let new_position = old_position.xyz + new_velocity * dt;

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
}
