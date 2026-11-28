// Spike B: executor test kernels.

@group(0) @binding(0) var<storage, read_write> a: array<u32>;
@group(0) @binding(1) var<storage, read_write> b: array<u32>;

// A: a[i] = 2i
@compute @workgroup_size(64)
fn kernel_a(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&a) {
        a[id.x] = id.x * 2u;
    }
}

// B: b[i] = a[i] + 1  (depends on A in the SAME frame; a and b are zeroed at FrameStart)
@compute @workgroup_size(64)
fn kernel_b(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&b) {
        b[id.x] = a[id.x] + 1u;
    }
}
