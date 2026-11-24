// Ordem dentro do estágio: escreve o tick do frame em `a`.
import prism_generated::produce::{a, tick};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&a) {
        a[id.x] = tick.x;
    }
}
