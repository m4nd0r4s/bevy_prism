// Spike B: per-view kernel. Reads the current camera's View uniform (dynamic offset) and
// stamps 1000 + viewport width into the trace.
import bevy_render::view::View;

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage, read_write> trace: array<atomic<u32>>;

@compute @workgroup_size(1)
fn per_view() {
    let t = atomicAdd(&trace[0], 1u);
    atomicStore(&trace[1u + t], 1000u + u32(view.viewport.z));
}
