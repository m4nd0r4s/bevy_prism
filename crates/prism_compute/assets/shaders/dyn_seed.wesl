// Passo dinâmico de uma ComputeSequence: escreve o lado de trás de um DoubleBuffer
// (`bind_double("x", ..)` liga `x_in`/`x_out`).
@group(0) @binding(0) var<storage, read> b: array<f32>;
@group(0) @binding(1) var<storage, read> x_in: array<f32>;
@group(0) @binding(2) var<storage, read_write> x_out: array<f32>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&x_out);
    if id.x < n {
        x_out[id.x] = 0.25 * b[id.x] + 0.0 * x_in[0];
    }
}
