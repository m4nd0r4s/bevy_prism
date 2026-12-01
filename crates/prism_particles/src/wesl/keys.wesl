// prism_particles, per camera (AfterPrepass): sort key (back to front) and alive flag for the
// Compact, without collision. A slot is drawn when it is alive and its instance is active and
// visible (a culled or hidden instance is simulated but not drawn).
import prism_generated::particle_keys::{particles, pairs, flags, instances, settings, view};
import bevy_prism::particles::types::KeyId;

const F_ACTIVE: u32 = 1u;
const F_VISIBLE: u32 = 8u;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&particles) { return; }
    let f = instances[i / settings.stride].flags;
    let drawable = (f & (F_ACTIVE | F_VISIBLE)) == (F_ACTIVE | F_VISIBLE);
    let alive = particles[i].life > 0.0 && drawable;
    flags[i] = select(0u, 1u, alive);
    if !alive {
        pairs[i] = KeyId(0xffffffffu, i);
        return;
    }
    let dp = -(view.view_from_world * vec4<f32>(particles[i].pos, 1.0)).z;
    pairs[i] = KeyId(~bitcast<u32>(max(dp, 0.0)), i);
}
