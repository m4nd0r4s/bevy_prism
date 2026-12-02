// prism_particles, per-view build: starts a camera's list. The build kernel appends to the work cell of
// the draw count, so each camera's build begins from zero.
import prism_generated::particle_clear_work::{count};

@compute @workgroup_size(1)
fn main() {
    atomicStore(&count[0], 0u);
}
