// Kernel de teste da bevy_prism::scene::math (tests/lib_scene_math.rs): 13 saídas por entrada.
// `mats` = [world_from_clip (4 colunas), clip_from_world (4), clip_from_view (4)].
import prism_generated::lib_scene_math::{input, mats, out};
import bevy_prism::scene::math::{
    ndc_from_uv, uv_from_ndc, perspective_near, linear_depth, world_position, project,
};

const K: u32 = 13u;

fn mat(c: u32) -> mat4x4<f32> {
    return mat4x4<f32>(mats[c], mats[c + 1u], mats[c + 2u], mats[c + 3u]);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let v = input[i];          // xy = uv, z = ndc_z
    let o = i * K;
    let ndc = ndc_from_uv(v.xy);
    out[o] = ndc.x;
    out[o + 1u] = ndc.y;
    let back = uv_from_ndc(v.xy * 2.0 - 1.0);
    out[o + 2u] = back.x;
    out[o + 3u] = back.y;
    let near = perspective_near(mat(8u));
    out[o + 4u] = near;
    out[o + 5u] = linear_depth(v.z, near);
    let p = world_position(mat(0u), v.xy, v.z);
    out[o + 6u] = p.x;
    out[o + 7u] = p.y;
    out[o + 8u] = p.z;
    let q = project(mat(4u), p);
    out[o + 9u] = q.x;
    out[o + 10u] = q.y;
    out[o + 11u] = q.z;
    out[o + 12u] = linear_depth(-v.z, near);
}
