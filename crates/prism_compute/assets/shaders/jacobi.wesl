// Uma iteração de Jacobi 1D: x'[i] = 0.5 * (x[i-1] + x[i+1] + b[i]), com x[-1] = x[n] = 0.
import prism_generated::jacobi::{x_in, x_out, b};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&b);
    let i = id.x;
    if i >= n {
        return;
    }
    var left = 0.0;
    var right = 0.0;
    if i > 0u {
        left = x_in[i - 1u];
    }
    if i + 1u < n {
        right = x_in[i + 1u];
    }
    x_out[i] = 0.5 * (left + right + b[i]);
}
