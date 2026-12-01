// prism_particles, per camera (AfterPrepass): collision against the scene depth (prepass) and the sort
// key. The particle is projected onto the screen (bevy_prism::scene::math); if it is behind the
// depth surface by up to `thickness` meters (which grows with the frame's displacement), it moves
// back to the surface and bounces off the prepass normal (`bounce` along the normal,
// `1 − friction` along the tangent). With a floor (`floor`), a particle that drops below it where
// the depth knows nothing (off screen, behind an object) dies, and the type's `TUNNEL` counter counts the ones
// that ended up below the floor at a pixel where the depth shows the floor (they passed through
// what the camera sees).
import prism_generated::particle_collide::{particles, pairs, flags, counters, instances, settings, view, depth, normal};
import bevy_prism::particles::types::KeyId;
import bevy_prism::scene::math;

const F_ACTIVE: u32 = 1u;
const F_VISIBLE: u32 = 8u;
const T_TUNNEL: u32 = 1u;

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
    var pos = particles[i].pos;
    let vel = particles[i].vel;
    let has_floor = settings.has_floor != 0u;
    let thickness = settings.thickness + 4.0 * length(vel) * settings.dt;
    let clip = view.clip_from_world * vec4<f32>(pos, 1.0);
    let dp = -(view.view_from_world * vec4<f32>(pos, 1.0)).z;
    var seen = false;
    if clip.w > 0.0 {
        let uv = math::uv_from_ndc(clip.xy / clip.w);
        let size = vec2<f32>(textureDimensions(depth));
        let px = vec2<i32>(uv * size);
        if all(px >= vec2<i32>(0)) && all(px < vec2<i32>(size)) {
            let d = textureLoad(depth, px, 0);
            seen = d == 0.0; // sky: nothing to collide with
            if d > 0.0 {
                let ds = math::linear_depth(d, math::perspective_near(view.clip_from_view));
                let n = normalize(textureLoad(normal, px, 0).xyz * 2.0 - 1.0);
                let cam = view.world_position;
                let surface = cam + (pos - cam) * (ds / dp);
                seen = dp - ds < thickness;
                if dp > ds && dp - ds < thickness {
                    pos = surface + n * 0.01;
                    var v = vel;
                    let vn = dot(v, n);
                    if vn < 0.0 {
                        let tangent = v - vn * n;
                        v = tangent * (1.0 - settings.friction) - vn * n * settings.bounce;
                    }
                    particles[i].pos = pos;
                    particles[i].vel = v;
                }
                let ground = has_floor && n.y > 0.9 && abs(surface.y - settings.floor) < 0.05;
                if ground && pos.y < settings.floor - 0.05 {
                    atomicAdd(&counters[T_TUNNEL], 1u);
                }
            }
        }
    }
    if has_floor && !seen && pos.y < settings.floor {
        particles[i].life = 0.0;
        flags[i] = 0u;
        pairs[i] = KeyId(0xffffffffu, i);
        return;
    }
    pairs[i] = KeyId(~bitcast<u32>(max(dp, 0.0)), i);
}
