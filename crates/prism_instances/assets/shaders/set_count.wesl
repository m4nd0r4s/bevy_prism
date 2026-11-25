// Escreve o instance_count (args[1]) do desenho indireto na GPU.
import prism_generated::set_count::{args, count};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x == 0u {
        args[1] = count.x;
    }
}
