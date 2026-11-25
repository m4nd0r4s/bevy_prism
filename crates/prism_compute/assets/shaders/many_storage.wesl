// Kernel com 9 storage buffers (tests/storage_limit.rs, R5): acima do limite do WebGPU (8).
import prism_generated::many_storage;

@compute @workgroup_size(1)
fn main() {
    many_storage::out[0] = many_storage::a0[0] + many_storage::a1[0] + many_storage::a2[0]
        + many_storage::a3[0] + many_storage::a4[0] + many_storage::a5[0] + many_storage::a6[0]
        + many_storage::a7[0];
}
