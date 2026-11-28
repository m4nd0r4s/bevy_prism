// prism_vfx, por câmera (AfterPrepass): colisão com a depth da cena (prepass) e chave de
// ordenação. A partícula é projetada na tela (bevy_prism::scene::math); se está atrás da
// superfície da depth até `thickness` metros (que cresce com o deslocamento do frame), volta
// para a superfície e quica pela normal do prepass (`bounce` na normal, `1 − friction` na
// tangente). Com um chão (`floor`), a partícula que desce abaixo dele onde a depth não sabe nada
// (fora da tela, atrás de um objeto) morre, e `counters[5]` conta as que ficaram abaixo do chão
// num pixel em que a depth mostra o chão (atravessaram o que a câmera vê).
import prism_generated::vfx_collide::{particles, pairs, flags, counters, settings, view, depth, normal};
import bevy_prism::vfx::types::KeyId;
import bevy_prism::scene::math;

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
            seen = d == 0.0; // céu: nada para colidir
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
                    atomicAdd(&counters[5], 1u);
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
