// Dynamic kernel (ComputeJob) for the debug tests (tests/debug_thread.rs): `out = in * 2 + 1`,
// with `debug::watch_*` on the selected thread (no-op without the `debug` feature).
import bevy_prism::debug;

@group(0) @binding(0) var<storage, read> input: array<f32>;
@group(0) @binding(1) var<storage, read_write> output: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= arrayLength(&input) {
        return;
    }
    let v = input[i];
    if debug::select_thread(gid) {
        debug::watch_f32(0u, v);
    }
    // Outside the `if`: only records on the selected thread.
    debug::watch_u32(1u, i);
    output[i] = v * 2.0 + 1.0;
}
