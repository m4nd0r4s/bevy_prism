// prism_vfx: as instâncias desenhadas, na ordem de `vals` (ordenada ou não), só as vivas:
// despachado de forma indireta a partir da contagem do Compact.
import prism_generated::vfx_gather::{particles, vals, count, draw};
import bevy_prism::dispatch::linear_index;
import bevy_prism::instances::InstanceTransform;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let k = linear_index(gid, nwg, 256u);
    if k >= count[0] { return; }
    let i = vals[k];
    draw[k] = InstanceTransform(vec4<f32>(particles[i].pos, particles[i].size), particles[i].color);
}
