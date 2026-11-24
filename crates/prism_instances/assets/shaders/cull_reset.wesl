// Zera o instance_count dos argumentos de desenho (layout DrawIndexedIndirectArgs em u32).
import prism_generated::cull_reset::args;

@compute @workgroup_size(1)
fn main() {
    atomicStore(&args[1], 0u);
}
