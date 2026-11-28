// prism_vfx, por câmera (AfterPrepass): chave de ordenação (de trás para frente) e flag de viva
// para o Compact, sem colisão.
import prism_generated::vfx_keys::{particles, pairs, flags, view};
import bevy_prism::vfx::types::KeyId;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&particles) { return; }
    let alive = particles[i].life > 0.0;
    flags[i] = select(0u, 1u, alive);
    if !alive {
        pairs[i] = KeyId(0xffffffffu, i);
        return;
    }
    let dp = -(view.view_from_world * vec4<f32>(particles[i].pos, 1.0)).z;
    pairs[i] = KeyId(~bitcast<u32>(max(dp, 0.0)), i);
}
