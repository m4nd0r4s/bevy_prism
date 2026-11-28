// Recovery: clears the frame counter and writes the tick.
import prism_generated::rec_clear::{stats, tick};

@compute @workgroup_size(1)
fn main() {
    stats[0] = tick;
    stats[1] = 0u;
}
