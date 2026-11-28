// Resets x of the indirect arguments to zero (y = z = 1).
import prism_generated::args_reset::args;

@compute @workgroup_size(1)
fn main() {
    atomicStore(&args[0], 0u);
    atomicStore(&args[1], 1u);
    atomicStore(&args[2], 1u);
}
