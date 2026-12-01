// Test kernel for `bevy_prism::particles::view::sphere_in_view` (tests/view_cull.rs): one sphere
// (center, radius) per input, tested against the matrix in `m` (columns 0..3 in `mat`).
import prism_generated::particles_view::{input, mat, out};
import bevy_prism::particles::view::sphere_in_view;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&input) {
        return;
    }
    let m = mat4x4<f32>(mat[0], mat[1], mat[2], mat[3]);
    out[i] = select(0u, 1u, sphere_in_view(m, input[i]));
}
