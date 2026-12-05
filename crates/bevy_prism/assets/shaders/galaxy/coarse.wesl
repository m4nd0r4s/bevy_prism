// Galaxy coarse sources: every `stride`-th star with the mass of its stride, the field the tracers
// (massless) feel. One thread per coarse source.
import prism_generated::coarse::{stars, coarse, stride};

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&coarse) { return; }
    let s = stars[i * stride];
    coarse[i] = vec4<f32>(s.xyz, s.w * f32(stride));
}
