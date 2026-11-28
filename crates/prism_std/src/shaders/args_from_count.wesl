// prism_std: indirect dispatch arguments from a count on the GPU.
// args[p.z..p.z+3] = (ceil(count[p.y] / p.x) folded into Y if it exceeds 65535, y, 1).
import {{K}}::{count, args, p};
import prism_std::common::ceil_div;

@compute @workgroup_size(1)
fn main() {
    let w = ceil_div(count[p.y], p.x);
    let y = max(ceil_div(w, 65535u), 1u);
    args[p.z] = ceil_div(w, y);
    args[p.z + 1u] = y;
    args[p.z + 2u] = 1u;
}
