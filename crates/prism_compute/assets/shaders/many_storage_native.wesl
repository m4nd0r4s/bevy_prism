// Kernel with 9 storage buffers (tests/storage_limit.rs, R5): runs with the device limit.
import prism_generated::many_storage_native;

@compute @workgroup_size(1)
fn main() {
    many_storage_native::out[0] = many_storage_native::a0[0] + many_storage_native::a1[0] + many_storage_native::a2[0]
        + many_storage_native::a3[0] + many_storage_native::a4[0] + many_storage_native::a5[0] + many_storage_native::a6[0]
        + many_storage_native::a7[0];
}
