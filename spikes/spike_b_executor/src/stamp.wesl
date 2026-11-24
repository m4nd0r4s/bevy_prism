// Spike B: "carimbo" de ordem na GPU. trace[0] é um contador atômico; cada dispatch
// pega um ticket e grava o seu STAGE em trace[1 + ticket]. A sequência lida de volta é
// a ordem REAL de execução na GPU.

@group(0) @binding(0) var<storage, read_write> trace: array<atomic<u32>>;

override STAGE: u32 = 0u;

@compute @workgroup_size(1)
fn stamp() {
    let t = atomicAdd(&trace[0], 1u);
    atomicStore(&trace[1u + t], STAGE);
}
