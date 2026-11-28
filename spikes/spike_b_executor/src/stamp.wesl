// Spike B: order "stamp" on the GPU. trace[0] is an atomic counter; each dispatch
// takes a ticket and writes its STAGE to trace[1 + ticket]. The sequence read back is
// the REAL execution order on the GPU.

@group(0) @binding(0) var<storage, read_write> trace: array<atomic<u32>>;

override STAGE: u32 = 0u;

@compute @workgroup_size(1)
fn stamp() {
    let t = atomicAdd(&trace[0], 1u);
    atomicStore(&trace[1u + t], STAGE);
}
