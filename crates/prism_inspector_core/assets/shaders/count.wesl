// Counts the blades with gust > 0: reads what `blades.wesl` wrote (RAW edge in the graph).
import prism_generated::count_blades::{blades, total};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&blades) {
        return;
    }
    if blades[i].sway > 0.0 {
        atomicAdd(&total[0], 1u);
    }
}
