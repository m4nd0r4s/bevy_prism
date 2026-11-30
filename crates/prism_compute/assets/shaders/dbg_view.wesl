// Per-view kernel (`#[view(info)]`) for the thread-inspector scope tests
// (tests/debug_thread_scope.rs): `out[slot] = 100 + slot`, recording the slot in watch slot 0 on
// the selected thread (one invocation per view runs, so every view calls `select_thread`).
import bevy_prism::debug;
import prism_generated::dbg_view::{out, info};

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if debug::select_thread(gid) {
        debug::watch_u32(0u, info.slot);
    }
    if info.slot < arrayLength(&out) {
        out[info.slot] = 100u + info.slot;
    }
}
