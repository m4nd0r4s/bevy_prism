// prism_particles: splits the compacted (key, id) pairs into keys and values for the RadixSort; after
// the `count[0]` live ones, maximum key (they go to the end).
import prism_generated::particle_split::{alive, count, keys, vals};

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k >= arrayLength(&keys) { return; }
    if k < count[0] {
        keys[k] = alive[k].key;
        vals[k] = alive[k].id;
    } else {
        keys[k] = 0xffffffffu;
        vals[k] = 0u;
    }
}
