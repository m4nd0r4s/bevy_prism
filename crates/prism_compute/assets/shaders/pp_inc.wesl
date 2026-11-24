// Ping-pong: c_out = c_in + 1; conta as execuções em runs[0].
import prism_generated::pp_inc::{c_in, c_out, runs};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&c_in);
    if id.x < n {
        c_out[id.x] = c_in[id.x] + 1u;
    }
    if id.x == 0u {
        atomicAdd(&runs[0], 1u);
    }
}
