// Conta execuções por elemento. O padrão do override (16) é diferente do valor do kernel (64):
// se o Prism não passar a constante ao pipeline, o dispatch não cobre o buffer inteiro.
import prism_generated::fill::data;

override WG: u32 = 16;

@compute @workgroup_size(WG)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < arrayLength(&data) {
        data[id.x] = data[id.x] + 1u;
    }
}
