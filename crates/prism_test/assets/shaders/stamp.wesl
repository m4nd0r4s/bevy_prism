// Latência do readback: grava o `FrameCount` do main world (uniform `tick`) em todo o buffer.
import prism_generated::stamp::{out, tick};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&out) {
        out[id.x] = tick;
    }
}
