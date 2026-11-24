// Fluido 2D, passo 2: advecção semi-Lagrangiana da velocidade (volta no tempo e interpola).
import prism_generated::advect::{vel_in, vel_out, params};

const N: u32 = 512u;

fn at(c: vec2<u32>) -> vec2<f32> {
    return vel_in[c.y * N + c.x];
}

/// Velocidade interpolada (bilinear) na posição `q` em células, presa à grade.
fn sample(q0: vec2<f32>) -> vec2<f32> {
    let q = clamp(q0, vec2(0.0), vec2(f32(N - 1u)));
    let a = vec2<u32>(floor(q));
    let b = min(a + 1u, vec2(N - 1u));
    let t = q - floor(q);
    let top = mix(at(a), at(vec2(b.x, a.y)), t.x);
    let bottom = mix(at(vec2(a.x, b.y)), at(b), t.x);
    return mix(top, bottom, t.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= N || id.y >= N { return; }
    let i = id.y * N + id.x;
    let back = vec2<f32>(id.xy) - params[0].dt * vel_in[i];
    vel_out[i] = sample(back) * params[0].vel_decay;
}
