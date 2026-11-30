// Dynamic kernel (ComputeJob) for the thread-inspector scope tests (tests/debug_thread_scope.rs):
// `output[i] *= 10`, recording the value it read in watch slot 0 on the selected thread.
import bevy_prism::debug;

@group(0) @binding(0) var<storage, read_write> output: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= arrayLength(&output) {
        return;
    }
    if debug::select_thread(gid) {
        debug::watch_f32(0u, output[i]);
    }
    output[i] = output[i] * 10.0;
}
