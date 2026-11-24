import prism_generated::count_views::counter;

@compute @workgroup_size(1)
fn main() {
    atomicAdd(&counter[0], 1u);
}
