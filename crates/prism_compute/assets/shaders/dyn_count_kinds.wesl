// ComputeJob (reflection) with per-view resources in @group(1) (prism-aov.44): the same counter as
// `count_kinds.wesl` (typed `#[view(info)]` kernel), with the bindings declared in the shader.
// counter[kind] += 1 and seen[slot] = kind + 1; `view` (the view uniform) only checks the viewport.
import bevy_render::view::View;

struct PrismViewInfo {
    slot: u32,
    kind: u32,
    camera_slot: u32,
    view_count: u32,
    camera_position: vec4<f32>,
}

@group(0) @binding(0) var<storage, read_write> counter: array<atomic<u32>>;
@group(0) @binding(1) var<storage, read_write> seen: array<atomic<u32>>;
@group(1) @binding(0) var<uniform> info: PrismViewInfo;
@group(1) @binding(1) var<uniform> view: View;

@compute @workgroup_size(1)
fn main() {
    if view.viewport.z > 0.0 {
        atomicAdd(&counter[info.kind], 1u);
    }
    if info.slot < arrayLength(&seen) {
        atomicStore(&seen[info.slot], info.kind + 1u);
    }
}
