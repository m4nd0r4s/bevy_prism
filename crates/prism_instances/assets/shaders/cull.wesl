// Culling na GPU: copia para `visible` as instâncias dentro do retângulo `bounds`
// (min.xy, max.xy) e conta-as em args[1] (instance_count do desenho indireto).
import prism_generated::cull::{all, visible, args, bounds};
import bevy_prism::instances::InstanceTransform;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&all) { return; }
    let inst = all[i];
    let p = inst.position_scale.xy;
    if p.x >= bounds.x && p.y >= bounds.y && p.x < bounds.z && p.y < bounds.w {
        let slot = atomicAdd(&args[1], 1u);
        visible[slot] = inst;
    }
}
