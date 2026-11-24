// Partículas: separa os pares (chave, id) compactados em chaves e valores para o RadixSort.
// Depois das `count[0]` vivas, chave máxima (vão para o fim da ordenação).
import prism_generated::split::{alive, count, keys, vals};

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k >= arrayLength(&keys) { return; }
    if k < count[0] {
        keys[k] = alive[k].key;
        vals[k] = alive[k].id;
    } else {
        keys[k] = 0xffffffffu;
        vals[k] = 0u;
    }
}
