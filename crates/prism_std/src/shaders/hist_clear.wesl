// prism_std: zera os bins do histograma.
import {{K}}::bins;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) nwg: vec3<u32>) {
    let i = gid.x + gid.y * nwg.x * 256u;
    if i < arrayLength(&bins) {
        bins[i] = 0u;
    }
}
