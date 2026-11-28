// Counts runs per element. The override default (16) differs from the kernel's value (64):
// if Prism does not pass the constant to the pipeline, the dispatch does not cover the whole buffer.
import prism_generated::fill::data;

override WG: u32 = 16;

@compute @workgroup_size(WG)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&data) {
        data[id.x] = data[id.x] + 1u;
    }
}
