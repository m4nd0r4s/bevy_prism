// Lê `a` (escrito pelo `produce` no mesmo estágio) e grava junto o próprio tick.
import prism_generated::consume;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&consume::a);
    if id.x < n {
        consume::out[id.x] = consume::a[id.x];
        consume::out[n + id.x] = consume::tick.x;
    }
}
