// Recovery: zera o contador do frame e grava o tick.
import prism_generated::rec_clear::{stats, tick};

@compute @workgroup_size(1)
fn main() {
    stats[0] = tick;
    stats[1] = 0u;
}
