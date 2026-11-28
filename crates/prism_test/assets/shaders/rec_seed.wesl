// Recovery: seeds the particles (GPU-only buffer). `RunOnce` + `RerunOnRecovery`.
import prism_generated::rec_seed::particles;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&particles) { return; }
    let h = f32((i * 2654435761u) >> 8u) / 16777216.0;
    particles[i].pos = vec2<f32>(h, fract(h * 7.0));
    particles[i].vel = vec2<f32>(0.001, -0.0007);
    particles[i].magic = 0xB01D5u;
}
